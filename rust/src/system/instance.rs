use super::startup::terminated;
use std::ffi::c_void;
use std::io;
use std::marker::PhantomData;
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::sync::Arc;
use std::thread::{self, JoinHandle};

const INSTANCE_MUTEX: &str = r"Local\MicroNoise.Rust.6F31B482";
const ACQUIRED: u32 = 0;
const ABANDONED: u32 = 0x80;
const TIMEOUT: u32 = 0x102;
const INFINITE: u32 = u32::MAX;

pub struct SingleInstance {
    mutex: Handle,
    announcement: Arc<Handle>,
    watcher: Option<(Arc<Handle>, JoinHandle<()>)>,
    _owner_thread: PhantomData<Rc<()>>,
}

impl SingleInstance {
    /// Acquires UI ownership, or signals the existing UI and returns `None`.
    pub fn acquire(announce: bool) -> io::Result<Option<Self>> {
        Self::acquire_named(INSTANCE_MUTEX, announce)
    }

    fn acquire_named(name: &str, announce: bool) -> io::Result<Option<Self>> {
        let event_name = terminated(&format!("{name}.Restore"));
        let announcement = Arc::new(Handle::event(event_name.as_ptr())?);
        let name = terminated(name);
        let mutex = Handle::new(unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) })?;
        match unsafe { WaitForSingleObject(mutex.raw(), 0) } {
            ACQUIRED | ABANDONED => Ok(Some(Self {
                mutex,
                announcement,
                watcher: None,
                _owner_thread: PhantomData,
            })),
            TIMEOUT => {
                if announce {
                    announcement.signal()?;
                }
                Ok(None)
            }
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub fn watch(&mut self, callback: impl Fn() + Send + 'static) -> io::Result<()> {
        if self.watcher.is_some() {
            return Ok(());
        }
        let stop = Arc::new(Handle::event(ptr::null())?);
        let events = (Arc::clone(&stop), Arc::clone(&self.announcement));
        let thread = thread::Builder::new()
            .name("MicroNoise instance".into())
            .spawn(move || {
                let handles = [events.0.raw(), events.1.raw()];
                while unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, INFINITE) }
                    == ACQUIRED + 1
                {
                    callback();
                }
            })?;
        self.watcher = Some((stop, thread));
        Ok(())
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        if let Some((stop, watcher)) = self.watcher.take() {
            if stop.signal().is_ok() {
                let _ = watcher.join();
            }
        }
        unsafe {
            ReleaseMutex(self.mutex.raw());
        }
    }
}

struct Handle(NonNull<c_void>);

// The event is safe to wait on or signal from any thread. Mutex ownership
// stays in the SingleInstance type, which cannot cross threads.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

impl Handle {
    fn new(raw: *mut c_void) -> io::Result<Self> {
        NonNull::new(raw)
            .map(Self)
            .ok_or_else(io::Error::last_os_error)
    }
    fn raw(&self) -> *mut c_void {
        self.0.as_ptr()
    }
    fn event(name: *const u16) -> io::Result<Self> {
        Self::new(unsafe { CreateEventW(ptr::null(), 0, 0, name) })
    }
    fn signal(&self) -> io::Result<()> {
        if unsafe { SetEvent(self.raw()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.raw());
        }
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(security: *const c_void, initial_owner: i32, name: *const u16) -> *mut c_void;
    fn CreateEventW(
        security: *const c_void,
        manual_reset: i32,
        initial_state: i32,
        name: *const u16,
    ) -> *mut c_void;
    fn WaitForSingleObject(handle: *mut c_void, timeout: u32) -> u32;
    fn WaitForMultipleObjects(
        count: u32,
        handles: *const *mut c_void,
        wait_all: i32,
        timeout: u32,
    ) -> u32;
    fn ReleaseMutex(handle: *mut c_void) -> i32;
    fn SetEvent(handle: *mut c_void) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn local_handoff_announces_only_an_explicit_launch() {
        let name = format!(r"Local\MicroNoise.Rust.Test.{}", std::process::id());
        let mut owner = SingleInstance::acquire_named(&name, false)
            .unwrap()
            .unwrap();
        let (sender, receiver) = mpsc::channel();
        owner
            .watch(move || {
                let _ = sender.send(());
            })
            .unwrap();
        let contender_name = name.clone();
        thread::spawn(move || {
            assert!(SingleInstance::acquire_named(&contender_name, false)
                .unwrap()
                .is_none())
        })
        .join()
        .unwrap();
        assert!(receiver.recv_timeout(Duration::from_millis(30)).is_err());
        let contender_name = name.clone();
        thread::spawn(move || {
            assert!(SingleInstance::acquire_named(&contender_name, true)
                .unwrap()
                .is_none())
        })
        .join()
        .unwrap();
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        drop(owner);
        assert!(SingleInstance::acquire_named(&name, false)
            .unwrap()
            .is_some());
    }
}
