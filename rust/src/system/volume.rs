use super::core_audio::WindowsVolumeSession;
use std::collections::HashSet;
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum VolumeStatus {
    Off,
    On,
    Error(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VolumeTarget {
    pub endpoint_id: String,
    pub level: u8,
}

pub struct VolumeKeeper {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

struct Shared {
    state: Mutex<State>,
    change: Condvar,
}

struct State {
    stopped: bool,
    generation: u64,
    targets: Arc<[VolumeTarget]>,
    interval: Duration,
    status: VolumeStatus,
}

impl VolumeKeeper {
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    stopped: false,
                    generation: 0,
                    targets: Arc::from([]),
                    interval: Duration::from_secs(5),
                    status: VolumeStatus::Off,
                }),
                change: Condvar::new(),
            }),
            worker: None,
        }
    }

    pub fn configure(
        &mut self,
        targets: Vec<VolumeTarget>,
        interval_seconds: u16,
    ) -> io::Result<()> {
        if !(1..=300).contains(&interval_seconds) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Volume interval must be between 1 and 300 seconds",
            ));
        }
        let targets = validate_targets(targets)?;
        if !targets.is_empty() && self.worker.is_none() {
            let shared = Arc::clone(&self.shared);
            self.worker = Some(
                thread::Builder::new()
                    .name("MicroNoise volume".into())
                    .spawn(move || run(&shared))?,
            );
        }
        let mut state = self.shared.lock();
        let interval = Duration::from_secs(u64::from(interval_seconds));
        if state.targets.as_ref() == targets.as_slice() && state.interval == interval {
            return Ok(());
        }
        state.generation = state.generation.wrapping_add(1);
        state.targets = Arc::from(targets);
        state.interval = interval;
        state.status = if state.targets.is_empty() {
            VolumeStatus::Off
        } else {
            VolumeStatus::On
        };
        self.shared.change.notify_one();
        Ok(())
    }

    pub fn status(&self) -> VolumeStatus {
        self.shared.lock().status.clone()
    }
}

impl Drop for VolumeKeeper {
    fn drop(&mut self) {
        self.shared.lock().stopped = true;
        self.shared.change.notify_one();
        // COM can remain inside a device driver while the application closes.
        // The worker owns its references and will release them on its own thread.
        if self.worker.as_ref().is_some_and(JoinHandle::is_finished) {
            let _ = self.worker.take().unwrap().join();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn validate_targets(targets: Vec<VolumeTarget>) -> io::Result<Vec<VolumeTarget>> {
    let mut ids = HashSet::new();
    let mut validated = Vec::new();
    for target in targets {
        if target.endpoint_id.trim().is_empty()
            || target.endpoint_id.contains('\0')
            || target.level > 100
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid endpoint volume target",
            ));
        }
        if ids.insert(target.endpoint_id.to_ascii_lowercase()) {
            validated.push(target);
        }
    }
    Ok(validated)
}

fn run(shared: &Shared) {
    let mut observed = 0;
    let mut next_check = Instant::now();
    let mut state = shared.lock();
    loop {
        if state.stopped {
            return;
        }
        if state.targets.is_empty() {
            state = shared
                .change
                .wait(state)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            continue;
        }
        let now = Instant::now();
        if observed == state.generation && now < next_check {
            state = shared
                .change
                .wait_timeout(state, next_check - now)
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .0;
            continue;
        }
        observed = state.generation;
        let targets = Arc::clone(&state.targets);
        drop(state);

        let result = check(shared, &targets, observed);
        state = shared.lock();
        if !state.stopped && observed == state.generation {
            if let Some(status) = result {
                state.status = status;
            }
        }
        next_check = Instant::now() + state.interval;
    }
}

fn check(shared: &Shared, targets: &[VolumeTarget], generation: u64) -> Option<VolumeStatus> {
    let session = match WindowsVolumeSession::new() {
        Ok(session) => session,
        Err(error) => return Some(VolumeStatus::Error(error.to_string())),
    };
    let mut errors = Vec::new();
    for target in targets {
        let result = session.open(&target.endpoint_id).and_then(|endpoint| {
            let desired = f32::from(target.level) / 100.0;
            let actual = endpoint.read()?;
            if differs_enough(actual, desired) {
                // A configuration change must invalidate any write queued before it.
                let state = shared.lock();
                if state.stopped || state.generation != generation {
                    return Ok(false);
                }
                endpoint.write(desired)?;
            }
            Ok(true)
        });
        match result {
            Ok(false) => return None,
            Ok(true) => {}
            Err(error) => errors.push(error.to_string()),
        }
    }
    Some(if errors.is_empty() {
        VolumeStatus::On
    } else {
        VolumeStatus::Error(errors.join("\n"))
    })
}

fn differs_enough(actual: f32, desired: f32) -> bool {
    (actual - desired).abs() > 0.005
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_device_wins_and_half_percent_jitter_does_not_trigger_write() {
        let first = VolumeTarget {
            endpoint_id: "Endpoint".into(),
            level: 32,
        };
        let second = VolumeTarget {
            endpoint_id: "endpoint".into(),
            level: 65,
        };
        assert_eq!(
            validate_targets(vec![first.clone(), second]).unwrap(),
            vec![first]
        );
        assert!(!differs_enough(0.999, 1.0));
        assert!(differs_enough(0.989, 1.0));
    }

    #[test]
    fn disabled_lock_stays_off_without_starting_a_worker() {
        let mut keeper = VolumeKeeper::new();
        keeper.configure(vec![], 7).unwrap();
        assert_eq!(keeper.status(), VolumeStatus::Off);
        assert!(keeper.worker.is_none());
        assert!(keeper.configure(vec![], 0).is_err());
    }
}
