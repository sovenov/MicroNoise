mod device_list;
mod draw;
mod layout;
mod tooltip;

use crate::audio::{self, AudioEvent, Device, DeviceSelection, Engine};
use crate::system::{
    self, ExtraVolumeOption, Settings, SingleInstance, VolumeKeeper, VolumeStatus, VolumeTarget,
};
use draw::{clear_rect, wide, Painter, Surface, HEIGHT, WIDTH};
use layout::{Action, DevicePicker, Dialog, Model, NumericEdit, PanelKind, VolumeRow, METER_AREA};
use std::cell::RefCell;
use std::mem::{self, size_of};
use std::path::{Path, PathBuf};
use std::ptr::null;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;
use tooltip::Tooltip;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::Dialogs::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TRAY: u32 = WM_APP + 5;
const RESTORE: u32 = WM_APP + 6;
const TIMER: usize = 1;
const TIP_DELAY_MS: u128 = 500;
const WM_MOUSELEAVE: u32 = 0x02a3;
const WM_NCLBUTTONDOWN_: u32 = 0x00a1;
const APP_ICON_RESOURCE: *const u16 = 1 as *const u16; // ICON group in MicroNoise.rc

fn app_icon() -> HICON {
    unsafe { LoadIconW(GetModuleHandleW(null()), APP_ICON_RESOURCE) }
}

struct App {
    hwnd: HWND,
    model: Model,
    engine: Engine,
    events: Receiver<AudioEvent>,
    keeper: VolumeKeeper,
    paint: Painter,
    surface: Option<Surface>,
    scale: f64,
    last_meter: Instant,
    last_schedule: Option<Instant>,
    full_redraw: bool,
    meter_active: bool,
    dragging: bool,
    tracking_mouse: bool,
    hover_since: Option<Instant>,
    tooltip: Tooltip,
    dirty_settings: bool,
    timer_ms: u32,
    icon: isize,
    tray: bool,
    taskbar_created: u32,
    volume_invalid: Option<String>,
}

impl App {
    fn new(scale: f64) -> Self {
        let (send, events) = mpsc::channel();
        let engine = Engine::new(send);
        engine.set_metering(false);
        let mut model = Model::new(Settings::load());
        match audio::list_devices() {
            Ok(devices) => model.devices = devices,
            Err(error) => model.status = Some(error),
        }
        initialize_devices(&mut model);
        Self {
            hwnd: 0,
            model,
            engine,
            events,
            keeper: VolumeKeeper::new(),
            paint: Painter::new(),
            surface: None,
            scale,
            last_meter: Instant::now(),
            last_schedule: None,
            full_redraw: true,
            meter_active: false,
            dragging: false,
            tracking_mouse: false,
            hover_since: None,
            tooltip: Tooltip::new(0),
            dirty_settings: false,
            timer_ms: 0,
            icon: 0,
            tray: false,
            taskbar_created: 0,
            volume_invalid: None,
        }
    }

    fn attach(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
        self.tooltip = Tooltip::new(hwnd);
        unsafe {
            let icon = app_icon();
            self.icon = if icon != 0 {
                icon
            } else {
                LoadIconW(0, IDI_APPLICATION)
            };
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, self.icon);
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, self.icon);
            self.taskbar_created = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        }
        self.add_tray();
    }

    fn notify_data(&self) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { mem::zeroed() };
        data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = self.hwnd;
        data.uID = 1;
        data
    }

    fn add_tray(&mut self) {
        let mut data = self.notify_data();
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = TRAY;
        data.hIcon = self.icon;
        copy_wide(&mut data.szTip, "MicroNoise");
        self.tray = unsafe { Shell_NotifyIconW(NIM_ADD, &data) != 0 };
    }

    fn nudge_tray(&self, error: &str) {
        let mut data = self.notify_data();
        data.uFlags = NIF_INFO;
        copy_wide(&mut data.szInfoTitle, "MicroNoise");
        copy_wide(&mut data.szInfo, error);
        data.dwInfoFlags = NIIF_WARNING;
        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn update_audio(&mut self) {
        let m = &self.model;
        self.engine.set_gain(m.settings.gain_db);
        self.engine.set_mode(m.settings.mode);
        self.engine.set_voice_effect(m.settings.voice_effect);
        let monitor_enabled = m.settings.monitor_enabled && m.monitor >= 0 && m.monitor != m.output;
        self.engine.configure(DeviceSelection {
            input: m.input,
            output: m.output,
            monitor: m.monitor,
            monitor_enabled,
        });
        if !m.settings.power_on || m.input < 0 || m.output < 0 {
            self.engine.stop();
            self.model.running = false;
        } else if !self.engine.is_running() {
            if let Err(error) = self.engine.start() {
                self.model.status = Some(error);
            }
        }
        self.set_meter_activity();
    }

    fn apply_volume(&mut self, draft: &system::VolumeOptions) -> Result<(), String> {
        let mut targets = Vec::new();
        if draft.enabled {
            for (enabled, picker, level) in [
                (draft.input_enabled, DevicePicker::Input, draft.input_level),
                (
                    draft.output_enabled,
                    DevicePicker::Output,
                    draft.output_level,
                ),
            ] {
                if !enabled {
                    continue;
                }
                let device = self.model.device(picker).ok_or_else(|| {
                    self.model
                        .tr("Выберите устройство.", "Select a device.")
                        .to_string()
                })?;
                let endpoint_id = system::resolve_endpoint_id(
                    device,
                    &self.model.devices,
                    picker == DevicePicker::Input,
                )
                .map_err(|error| error.to_string())?;
                targets.push(VolumeTarget { endpoint_id, level });
            }
            for d in draft.extra_inputs.iter().filter(|d| d.enabled) {
                targets.push(VolumeTarget {
                    endpoint_id: d.endpoint_id.clone(),
                    level: d.level,
                });
            }
        }
        self.keeper
            .configure(targets, draft.interval_seconds)
            .map_err(|error| error.to_string())
    }

    fn sync_volume(&mut self) {
        let draft = self.model.settings.volume.clone();
        self.volume_invalid = self.apply_volume(&draft).err();
        if self.volume_invalid.is_some() {
            let _ = self.keeper.configure(Vec::new(), draft.interval_seconds);
        }
        self.update_volume_status();
    }

    fn update_volume_status(&mut self) {
        self.model.volume_status = if let Some(error) = &self.volume_invalid {
            Some(error.clone())
        } else {
            match self.keeper.status() {
                VolumeStatus::Off => None,
                VolumeStatus::On => Some(format!(
                    "{} {} {}",
                    self.model.tr(
                        "Фиксация работает. Проверка каждые",
                        "Volume lock active. Checks every"
                    ),
                    self.model.settings.volume.interval_seconds,
                    self.model.tr("с.", "s.")
                )),
                VolumeStatus::Error(error) => Some(error),
            }
        };
    }

    fn changed(&mut self) {
        self.dirty_settings = true;
        self.last_schedule = Some(Instant::now());
    }

    fn persist(&mut self) {
        if !self.dirty_settings {
            return;
        }
        self.dirty_settings = false;
        if let Err(error) = self.model.settings.save() {
            self.model.status = Some(error.to_string());
        }
    }

    fn set_meter_activity(&mut self) {
        let active = unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 }
            && self.model.running;
        if active != self.meter_active {
            self.meter_active = active;
            self.engine.set_metering(active);
            self.last_meter = Instant::now();
            self.model.levels = (0.0, 0.0);
            self.invalidate();
        }
        let timer_ms = if active { 33 } else { 200 };
        if timer_ms != self.timer_ms {
            unsafe {
                SetTimer(self.hwnd, TIMER, timer_ms, None);
            }
            self.timer_ms = timer_ms;
        }
    }

    fn tick(&mut self) {
        self.update_tooltip();
        let mut changed = false;
        for event in self.events.try_iter() {
            match event {
                AudioEvent::Running(running) => {
                    self.model.running = running;
                    if running {
                        self.model.status = None;
                    } else {
                        self.model.route = None;
                    }
                }
                AudioEvent::Error(error) => {
                    if unsafe { IsWindowVisible(self.hwnd) == 0 } {
                        self.nudge_tray(&error);
                    }
                    self.model.status = Some(error);
                }
                AudioEvent::RecordingCompleted => self.model.recording = false,
                AudioEvent::PlaybackCompleted => self.model.playing = false,
                AudioEvent::Status(route) => self.model.route = Some(route),
            }
            changed = true;
        }
        if let Some(scheduled) = self.last_schedule {
            if scheduled.elapsed().as_millis() >= 600 {
                self.last_schedule = None;
                let successful = self.model.status.is_none();
                self.persist();
                changed |= successful && self.model.status.is_some();
            }
        }
        if matches!(self.model.dialog, Dialog::Volume { .. }) {
            let old = self.model.volume_status.take();
            self.update_volume_status();
            changed |= old != self.model.volume_status;
        }
        if matches!(self.model.dialog, Dialog::Tools) {
            let current = self.engine.recording_progress();
            changed |= (self.model.recording_progress - current).abs() > 0.004;
            self.model.recording_progress = current;
            let recorded = self.engine.has_recording();
            let recording = self.engine.is_recording();
            let playing = self.engine.is_playing();
            changed |= self.model.recorded != recorded
                || self.model.recording != recording
                || self.model.playing != playing;
            self.model.recorded = recorded;
            self.model.recording = recording;
            self.model.playing = playing;
        }
        self.set_meter_activity();
        if changed {
            self.invalidate();
        }
        if self.meter_active {
            let elapsed = self.last_meter.elapsed().as_secs_f64();
            self.last_meter = Instant::now();
            let before = self.model.levels;
            let (input, output, _) = self.engine.levels();
            let after = (
                smooth(before.0, input, elapsed),
                smooth(before.1, output, elapsed),
            );
            self.model.levels = after;
            let pixel = |f: f64| (f.round() as i32, (f * 4.0 * self.scale).round() as i32);
            if pixel(before.0) != pixel(after.0) || pixel(before.1) != pixel(after.1) {
                unsafe {
                    InvalidateRect(self.hwnd, &METER_AREA.pixels(self.scale), 0);
                }
            }
        }
    }

    fn invalidate(&mut self) {
        self.full_redraw = true;
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    fn paint(&mut self) {
        unsafe {
            let mut ps: PAINTSTRUCT = mem::zeroed();
            let dc = BeginPaint(self.hwnd, &mut ps);
            if dc != 0 {
                let mut bounds = clear_rect();
                GetClientRect(self.hwnd, &mut bounds);
                let (width, height) = (bounds.right, bounds.bottom);
                if width > 0 && height > 0 {
                    if self
                        .surface
                        .as_ref()
                        .map_or(true, |b| b.width != width || b.height != height)
                    {
                        self.surface = Surface::new(dc, width, height).ok();
                        self.full_redraw = true;
                    }
                    self.paint.dc = self.surface.as_ref().map_or(dc, |b| b.dc);
                    self.paint.scale = self.scale;
                    if self.full_redraw || self.surface.is_none() {
                        layout::paint(&mut self.paint, &mut self.model);
                        self.full_redraw = false;
                    } else if self.meter_active {
                        if let Some(dialog) = self.model.dialog.bounds() {
                            let dc = self.paint.dc;
                            let saved = SaveDC(dc);
                            if saved != 0 {
                                let clip = dialog.inset(-8).pixels(self.scale);
                                ExcludeClipRect(dc, clip.left, clip.top, clip.right, clip.bottom);
                                layout::meters(&mut self.paint, &self.model);
                                RestoreDC(dc, saved);
                            }
                        } else {
                            layout::meters(&mut self.paint, &self.model);
                        }
                    }
                    if let Some(buffer) = &self.surface {
                        let r = ps.rcPaint;
                        BitBlt(
                            dc,
                            r.left,
                            r.top,
                            r.right - r.left,
                            r.bottom - r.top,
                            buffer.dc,
                            r.left,
                            r.top,
                            SRCCOPY,
                        );
                    }
                }
            }
            EndPaint(self.hwnd, &ps);
        }
    }

    fn show(&mut self) {
        unsafe {
            if IsIconic(self.hwnd) != 0 {
                ShowWindow(self.hwnd, SW_RESTORE);
            } else {
                // A process started in the tray may still have a launcher-supplied
                // first ShowWindow state. Reveal the existing dashboard directly.
                SetWindowPos(
                    self.hwnd,
                    0,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW,
                );
            }
            SetForegroundWindow(self.hwnd);
        }
        self.set_meter_activity();
        self.invalidate();
    }

    fn hide(&mut self) {
        self.clear_pointer();
        if !self.tray {
            self.add_tray();
        }
        unsafe {
            ShowWindow(self.hwnd, if self.tray { SW_HIDE } else { SW_MINIMIZE });
        }
        self.set_meter_activity();
    }

    fn center_window(&mut self) {
        let moved = unsafe {
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut screen: MONITORINFO = mem::zeroed();
            screen.cbSize = size_of::<MONITORINFO>() as u32;
            let mut window = clear_rect();
            if monitor == 0
                || GetMonitorInfoW(monitor, &mut screen) == 0
                || GetWindowRect(self.hwnd, &mut window) == 0
            {
                return;
            }
            let target = centered_window_origin(window, screen.rcMonitor, screen.rcWork);
            if target.x == window.left && target.y == window.top {
                return;
            }
            SetWindowPos(
                self.hwnd,
                0,
                target.x,
                target.y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            ) != 0
        };
        if moved {
            self.clear_pointer();
        }
    }

    fn action(&mut self, action: Action, position: Option<(i32, i32)>) {
        self.hide_tooltip();
        if matches!(action, Action::ModalClose | Action::ModalTitleClose) {
            self.model.number_edit = None;
        } else {
            self.commit_number();
        }
        match action {
            Action::Drag => unsafe {
                ReleaseCapture();
                SendMessageW(self.hwnd, WM_NCLBUTTONDOWN_, HTCAPTION as usize, 0);
            },
            Action::Center => self.center_window(),
            Action::Minimize => {
                self.clear_pointer();
                unsafe {
                    ShowWindow(self.hwnd, SW_MINIMIZE);
                }
                self.set_meter_activity();
            }
            Action::Hide => self.hide(),
            Action::Power => {
                self.model.settings.power_on = !self.model.settings.power_on;
                self.model.status = None;
                self.update_audio();
                self.changed();
            }
            Action::Mode(mode) => {
                self.model.settings.mode = mode;
                self.engine.set_mode(mode);
                self.changed();
            }
            Action::Gain => {
                if let Some((x, _)) = position {
                    self.dragging = true;
                    unsafe {
                        SetCapture(self.hwnd);
                    }
                    self.gain_from_x(x);
                }
            }
            Action::Reset => self.set_gain(0.0),
            Action::Open(kind) => self.open(kind),
            Action::ModalClose | Action::ModalTitleClose => {
                self.update_hover(None);
                self.model.dialog = Dialog::None;
                self.model.modal_status = None;
                self.model.focus = None;
                self.set_meter_activity();
            }
            Action::ModalApply => self.apply(),
            Action::Link => unsafe {
                let _ = ShellExecuteW(
                    self.hwnd,
                    wide("open").as_ptr(),
                    wide("https://github.com/sovenov").as_ptr(),
                    null(),
                    null(),
                    SW_SHOWNORMAL,
                );
            },
            Action::SelectDevice(picker) => self.select_device(picker),
            Action::Voice(effect) => {
                if let Dialog::Voice(selected) = &mut self.model.dialog {
                    *selected = effect;
                }
            }
            Action::Language(selected) => {
                if let Dialog::Settings { language, .. } = &mut self.model.dialog {
                    *language = selected;
                }
            }
            Action::ToggleStartup => {
                if let Dialog::Settings {
                    startup, readable, ..
                } = &mut self.model.dialog
                {
                    if *readable {
                        *startup = !*startup;
                    }
                }
            }
            Action::ToggleVolume => {
                if let Dialog::Volume { draft, .. } = &mut self.model.dialog {
                    draft.enabled = !draft.enabled;
                }
            }
            Action::ToggleVolumeRow(row) => {
                if let Dialog::Volume { draft, .. } = &mut self.model.dialog {
                    match row {
                        VolumeRow::Input => draft.input_enabled = !draft.input_enabled,
                        VolumeRow::Output => draft.output_enabled = !draft.output_enabled,
                        VolumeRow::Extra(n) => {
                            if let Some(d) = draft.extra_inputs.get_mut(n) {
                                d.enabled = !d.enabled;
                            }
                        }
                        VolumeRow::Interval => {}
                    }
                }
            }
            Action::EditRow(row) => {
                if let Dialog::Volume { draft, .. } = &self.model.dialog {
                    self.model.number_edit = row.value(draft).map(|val| NumericEdit {
                        row,
                        value: val.to_string(),
                        select_all: true,
                    });
                }
            }
            Action::Step(row, n) => self.step_row(row, n as i32),
            Action::Scroll(delta) => {
                if let Dialog::Volume { draft, scroll, .. } = &mut self.model.dialog {
                    *scroll = (*scroll as i32 + delta as i32)
                        .clamp(0, draft.extra_inputs.len().saturating_sub(3) as i32)
                        as usize;
                }
            }
            Action::Monitor => {
                self.model.settings.monitor_enabled = !self.model.settings.monitor_enabled;
                self.update_audio();
                self.changed();
            }
            Action::Record => {
                if self.model.recording {
                    self.engine.stop_recording();
                    self.model.recording = false;
                } else {
                    self.engine.stop_playback();
                    self.model.playing = false;
                    self.model.recording = self.engine.start_recording(10);
                    if !self.model.recording {
                        self.alert(
                            self.model
                                .tr("Не удалось начать запись.", "Could not start recording."),
                        );
                    }
                }
            }
            Action::Replay => {
                if self.model.playing {
                    self.engine.stop_playback();
                    self.model.playing = false;
                } else {
                    match self.engine.play_recording(self.model.monitor) {
                        Ok(()) => self.model.playing = true,
                        Err(error) => self.alert(&error),
                    }
                }
            }
            Action::Save => {
                if let Some(path) = self.save_dialog() {
                    if let Err(error) = self.engine.save_recording(&path) {
                        self.alert(&error);
                    }
                }
            }
            Action::Quit => {
                self.persist();
                self.engine.stop_playback();
                self.engine.stop();
                unsafe {
                    KillTimer(self.hwnd, TIMER);
                    if self.tray {
                        Shell_NotifyIconW(NIM_DELETE, &self.notify_data());
                    }
                    DestroyWindow(self.hwnd);
                }
                self.tray = false;
                return;
            }
            Action::Restore => self.show(),
        }
        self.invalidate();
    }

    fn gain_from_x(&mut self, x: i32) {
        self.set_gain(f64::from(x - 546) * 30.0 / 290.0);
    }

    fn set_gain(&mut self, gain: f64) {
        let gain = (gain.clamp(0.0, 30.0) * 2.0).round() / 2.0;
        if self.model.settings.gain_db == gain {
            return;
        }
        self.model.settings.gain_db = gain;
        self.engine.set_gain(gain);
        self.changed();
        self.invalidate();
    }

    fn step_row(&mut self, row: VolumeRow, n: i32) {
        if let Dialog::Volume { draft, .. } = &mut self.model.dialog {
            let volume = |value: u8| (i32::from(value) + n).clamp(0, 100) as u8;
            match row {
                VolumeRow::Input => draft.input_level = volume(draft.input_level),
                VolumeRow::Output => draft.output_level = volume(draft.output_level),
                VolumeRow::Extra(index) => {
                    if let Some(d) = draft.extra_inputs.get_mut(index) {
                        d.level = volume(d.level);
                    }
                }
                VolumeRow::Interval => {
                    draft.interval_seconds =
                        (i32::from(draft.interval_seconds) + n).clamp(1, 300) as u16
                }
            }
        }
    }

    fn commit_number(&mut self) {
        let Some(field) = self.model.number_edit.take() else {
            return;
        };
        let Ok(value) = field.value.parse::<u16>() else {
            return;
        };
        let Dialog::Volume { draft, .. } = &mut self.model.dialog else {
            return;
        };
        let step = value.min(100) as u8;
        match field.row {
            VolumeRow::Input => draft.input_level = step,
            VolumeRow::Output => draft.output_level = step,
            VolumeRow::Extra(index) => {
                if let Some(d) = draft.extra_inputs.get_mut(index) {
                    d.level = step;
                }
            }
            VolumeRow::Interval => draft.interval_seconds = value.clamp(1, 300),
        }
    }

    fn character(&mut self, character: u16) {
        let Some(field) = &mut self.model.number_edit else {
            return;
        };
        if character == 1 {
            field.select_all = true;
            self.invalidate();
            return;
        }
        if character == 8 {
            if field.select_all {
                field.value.clear();
            } else {
                field.value.pop();
            }
        } else if (48..=57).contains(&character) {
            if field.select_all {
                field.value.clear();
            }
            if field.value.len() < 3 {
                field.value.push(char::from(character as u8));
            }
        } else {
            return;
        }
        field.select_all = false;
        self.invalidate();
    }

    fn open(&mut self, kind: PanelKind) {
        self.update_hover(None);
        self.model.modal_status = None;
        self.model.focus = None;
        self.model.dialog = match kind {
            PanelKind::Volume => {
                let mut draft = self.model.settings.volume.clone();
                let mut found = Vec::new();
                match system::list_virtual_capture_endpoints() {
                    Ok(endpoints) => {
                        for endpoint in endpoints {
                            if !draft.extra_inputs.iter().any(|existing| {
                                existing.endpoint_id.eq_ignore_ascii_case(&endpoint.id)
                            }) {
                                draft.extra_inputs.push(ExtraVolumeOption {
                                    endpoint_id: endpoint.id.clone(),
                                    name: endpoint.name,
                                    enabled: true,
                                    level: draft.output_level,
                                });
                            }
                            found.push(endpoint.id);
                        }
                    }
                    Err(error) => self.model.modal_status = Some(error.to_string()),
                }
                self.update_volume_status();
                Dialog::Volume {
                    applied: draft.clone(),
                    draft,
                    scroll: 0,
                    found,
                }
            }
            PanelKind::Voice => Dialog::Voice(self.model.settings.voice_effect),
            PanelKind::Settings => {
                let (startup, readable) = match system::startup_enabled() {
                    Ok(enabled) => (enabled, true),
                    Err(error) => {
                        self.model.modal_status = Some(error.to_string());
                        (false, false)
                    }
                };
                Dialog::Settings {
                    language: self.model.settings.language,
                    startup,
                    original: startup,
                    readable,
                }
            }
            PanelKind::Tools => {
                if unsafe { IsWindowVisible(self.hwnd) == 0 || IsIconic(self.hwnd) != 0 } {
                    self.show();
                }
                self.model.recorded = self.engine.has_recording();
                Dialog::Tools
            }
        };
        self.set_meter_activity();
    }

    fn apply(&mut self) {
        self.model.modal_status = None;
        match self.model.dialog {
            Dialog::Volume {
                ref draft,
                ref applied,
                ..
            } if draft != applied => {
                let draft = draft.clone();
                match self.apply_volume(&draft) {
                    Ok(()) => {
                        self.volume_invalid = None;
                        if let Dialog::Volume { applied, .. } = &mut self.model.dialog {
                            *applied = draft.clone();
                        }
                        self.model.settings.volume = draft;
                        self.update_volume_status();
                        self.changed();
                    }
                    Err(error) => self.model.modal_status = Some(error),
                }
            }
            Dialog::Voice(effect) => {
                self.model.settings.voice_effect = effect;
                self.engine.set_voice_effect(effect);
                self.changed();
            }
            Dialog::Settings {
                language,
                startup,
                original,
                readable,
            } => {
                if readable && startup != original {
                    if let Err(error) = system::set_startup_enabled(startup) {
                        self.model.modal_status = Some(error.to_string());
                        return;
                    }
                }
                self.model.settings.language = language;
                self.model.dialog = Dialog::Settings {
                    language,
                    startup,
                    original: startup,
                    readable,
                };
                self.changed();
            }
            _ => {}
        }
    }

    fn select_device(&mut self, picker: DevicePicker) {
        self.update_hover(None);
        let Some(bounds) = self
            .model
            .hits
            .iter()
            .find(|hit| hit.action == Action::SelectDevice(picker))
            .map(|hit| hit.bounds)
        else {
            return;
        };
        let start = self.screen_point(bounds.x, bounds.y);
        let end = self.screen_point(bounds.x + bounds.w, bounds.y + bounds.h);
        let anchor = RECT {
            left: start.x,
            top: start.y,
            right: end.x,
            bottom: end.y,
        };
        let devices = eligible(&self.model.devices, picker);
        if devices.is_empty() {
            return;
        }
        let entries = devices
            .iter()
            .map(|d| (d.index, layout::device_caption(d)))
            .collect::<Vec<_>>();
        let selected = self.model.device(picker).map_or(-1, |d| d.index);
        let Some(chosen) = device_list::pick(self.hwnd, anchor, &entries, selected, self.scale)
        else {
            return;
        };
        if chosen != selected {
            self.choose_device(picker, chosen);
        }
    }

    fn choose_device(&mut self, picker: DevicePicker, index: i32) {
        let Some(device) = self
            .model
            .devices
            .iter()
            .find(|device| device.index == index)
        else {
            return;
        };
        let key = device_key(device);
        match picker {
            DevicePicker::Input => {
                self.model.input = index;
                self.model.settings.input_device_key = key;
            }
            DevicePicker::Output => {
                self.model.output = index;
                self.model.settings.output_device_key = key;
            }
            DevicePicker::Monitor => {
                self.model.monitor = index;
                self.model.settings.monitor_device_key = key;
            }
        }
        self.model.status = None;
        self.update_audio();
        self.sync_volume();
        self.changed();
    }

    fn screen_point(&self, x: i32, y: i32) -> POINT {
        let mut result = POINT {
            x: (f64::from(x) * self.scale).round() as i32,
            y: (f64::from(y) * self.scale).round() as i32,
        };
        unsafe {
            ClientToScreen(self.hwnd, &mut result);
        }
        result
    }

    fn popup(&self, entry: &[String], active: Option<usize>, position: POINT) -> Option<usize> {
        unsafe {
            let menu = CreatePopupMenu();
            if menu == 0 {
                return None;
            }
            for (i, item) in entry.iter().enumerate() {
                let flags = MF_STRING | if Some(i) == active { MF_CHECKED } else { 0 };
                AppendMenuW(menu, flags, i + 1, wide(&item.replace('&', "&&")).as_ptr());
            }
            SetForegroundWindow(self.hwnd);
            let result = TrackPopupMenuEx(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                position.x,
                position.y,
                self.hwnd,
                null(),
            );
            DestroyMenu(menu);
            PostMessageW(self.hwnd, WM_NULL, 0, 0);
            (result > 0)
                .then_some((result as usize).wrapping_sub(1))
                .filter(|&i| i < entry.len())
        }
    }

    fn context(&mut self, tray: bool, position: POINT) {
        let mut items = Vec::new();
        if tray {
            items.push((self.model.tr("Открыть", "Open"), Action::Restore));
            items.push((
                if self.model.settings.power_on {
                    self.model.tr("Выключить", "Turn off")
                } else {
                    self.model.tr("Включить", "Turn on")
                },
                Action::Power,
            ));
        }
        items.push((
            self.model
                .tr("Мониторинг и запись…", "Monitoring and recording…"),
            Action::Open(PanelKind::Tools),
        ));
        if tray {
            items.push((self.model.tr("Завершить", "Quit"), Action::Quit));
        }
        let strings = items.iter().map(|(s, _)| s.to_string()).collect::<Vec<_>>();
        if let Some(i) = self.popup(&strings, None, position) {
            self.action(items[i].1, None);
        }
    }

    fn update_hover(&mut self, action: Option<Action>) {
        if action == self.model.hovered {
            return;
        }
        self.hide_tooltip();
        self.model.hovered = action;
        if action.is_some() && self.model.pressed.is_none() && !self.dragging {
            self.hover_since = Some(Instant::now());
        }
        self.invalidate();
    }

    fn hide_tooltip(&mut self) {
        self.hover_since = None;
        self.tooltip.hide();
    }

    fn update_tooltip(&mut self) {
        if self.hover_since.is_none() && !self.tooltip.is_visible() {
            return;
        }
        let Some(action) = self.model.hovered else {
            self.hide_tooltip();
            return;
        };
        // Losing eligibility for a tooltip must not clear the button's hover background.
        if unsafe { GetForegroundWindow() } != self.hwnd {
            self.hide_tooltip();
            return;
        }
        let Some((_, point)) = self.cursor_over_dashboard() else {
            self.hide_tooltip();
            return;
        };
        if self.action_at_screen(point) != Some(action) {
            self.hide_tooltip();
            return;
        }
        if !self
            .hover_since
            .is_some_and(|since| since.elapsed().as_millis() >= TIP_DELAY_MS)
        {
            return;
        }
        self.hover_since = None;
        let model = &self.model;
        let text = match action {
            Action::Center => model.tr("По центру экрана", "Center on screen").to_owned(),
            Action::Minimize => model.tr("Свернуть", "Minimize").to_owned(),
            Action::Hide => model
                .tr("Свернуть в трей", "Hide in notification area")
                .to_owned(),
            Action::Power => if model.settings.power_on {
                model.tr("Выключить", "Turn off")
            } else {
                model.tr("Включить", "Turn on")
            }
            .to_owned(),
            Action::Gain => model.tr("Усиление голоса", "Voice gain").to_owned(),
            Action::Reset => model.tr("Сбросить усиление", "Reset gain").to_owned(),
            Action::Open(PanelKind::Settings) => model.tr("Настройки", "Settings").to_owned(),
            Action::Open(PanelKind::Volume) => {
                model.tr("Фиксация громкости…", "Volume lock…").to_owned()
            }
            Action::Open(PanelKind::Tools) => model
                .tr("Мониторинг и запись…", "Monitoring and recording…")
                .to_owned(),
            Action::Open(PanelKind::Voice) => format!(
                "{}{}",
                model.tr("Текущий пресет: ", "Current preset: "),
                layout::preset_name(model.settings.language, model.settings.voice_effect)
            ),
            _ => return,
        };
        self.tooltip.show(&text, point);
    }

    fn clear_pointer(&mut self) {
        self.hide_tooltip();
        self.update_hover(None);
        self.tracking_mouse = false;
        let captured = self.model.pressed.take().is_some() || self.dragging;
        self.dragging = false;
        if captured {
            if unsafe { GetCapture() } == self.hwnd {
                unsafe {
                    ReleaseCapture();
                }
            }
            self.invalidate();
        }
    }

    fn track_mouse(&mut self) {
        if !self.tracking_mouse {
            let mut event = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            self.tracking_mouse = unsafe { TrackMouseEvent(&mut event) } != 0;
        }
    }

    fn cursor_over_dashboard(&self) -> Option<(HWND, POINT)> {
        let mut point = POINT { x: 0, y: 0 };
        unsafe {
            if IsWindowVisible(self.hwnd) == 0
                || IsIconic(self.hwnd) != 0
                || GetCursorPos(&mut point) == 0
            {
                return None;
            }
            let window = WindowFromPoint(point);
            (window == self.hwnd || self.tooltip.contains_window(window)).then_some((window, point))
        }
    }

    fn mouse_leave(&mut self) {
        self.tracking_mouse = false;
        if let Some((window, point)) = self.cursor_over_dashboard() {
            self.update_hover(self.action_at_screen(point));
            if window == self.hwnd {
                self.track_mouse();
            }
        } else {
            self.hide_tooltip();
            self.update_hover(None);
        }
    }

    fn mouse_move(&mut self, lparam: LPARAM) {
        self.track_mouse();
        let (x, y) = self.logical_point(lparam);
        self.update_hover(self.model.hit_at(x, y));
        if self.dragging {
            self.gain_from_x(x);
        }
    }

    fn mouse_down(&mut self, lparam: LPARAM) {
        self.hide_tooltip();
        let (x, y) = self.logical_point(lparam);
        let action = self.model.hit_at(x, y);
        self.model.focus = action.filter(|action| *action != Action::Drag);
        self.model.focus_visible = false;
        match action {
            Some(action @ (Action::Drag | Action::Gain)) => self.action(action, Some((x, y))),
            Some(action) => {
                self.model.pressed = Some(action);
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            None => self.commit_number(),
        }
        self.invalidate();
    }

    fn mouse_up(&mut self, lparam: LPARAM) {
        let pressed = self.model.pressed.take();
        if pressed.is_some() || std::mem::take(&mut self.dragging) {
            unsafe {
                ReleaseCapture();
            }
        }
        let (x, y) = self.logical_point(lparam);
        let hovered = self.model.hit_at(x, y);
        self.update_hover(hovered);
        if let Some(action) = pressed.filter(|action| Some(*action) == hovered) {
            self.action(action, Some((x, y)));
        } else if pressed.is_some() {
            self.invalidate();
        }
    }

    fn action_at_screen(&self, mut point: POINT) -> Option<Action> {
        if unsafe { ScreenToClient(self.hwnd, &mut point) } == 0 {
            return None;
        }
        let coord = |n| (f64::from(n) / self.scale).floor() as i32;
        self.model.hit_at(coord(point.x), coord(point.y))
    }

    fn set_cursor(&self) {
        let mut point = POINT { x: 0, y: 0 };
        let target = if unsafe { GetCursorPos(&mut point) } != 0 {
            self.action_at_screen(point)
        } else {
            None
        };
        let kind = match target {
            _ if self.dragging => IDC_HAND,
            Some(Action::EditRow(_)) => IDC_IBEAM,
            Some(Action::Drag) | None => IDC_ARROW,
            _ => IDC_HAND,
        };
        unsafe {
            SetCursor(LoadCursorW(0, kind));
        }
    }

    fn key(&mut self, vk: u16) {
        self.hide_tooltip();
        if let Some(row) = self.model.number_edit.as_ref().map(|field| field.row) {
            if vk == VK_ESCAPE {
                self.model.number_edit = None;
                self.invalidate();
                return;
            }
            if matches!(vk, VK_UP | VK_DOWN) {
                self.commit_number();
                self.step_row(row, if vk == VK_UP { 1 } else { -1 });
                self.action(Action::EditRow(row), None);
                return;
            }
            if vk == VK_RETURN || vk == VK_TAB {
                self.commit_number();
                self.invalidate();
                if vk == VK_RETURN {
                    return;
                }
            } else {
                return;
            }
        }
        match vk {
            VK_ESCAPE => {
                if matches!(self.model.dialog, Dialog::None) {
                    self.hide();
                } else {
                    self.action(Action::ModalClose, None);
                }
            }
            VK_TAB => {
                self.model.focus_visible = true;
                let targets = self.model.displays();
                if !targets.is_empty() {
                    let reverse = unsafe { GetKeyState(VK_SHIFT as i32) < 0 };
                    let at = targets.iter().position(|&a| Some(a) == self.model.focus);
                    let next = if reverse {
                        at.unwrap_or(0) + targets.len() - 1
                    } else {
                        at.map_or(0, |n| n + 1)
                    };
                    self.model.focus = Some(targets[next % targets.len()]);
                    self.invalidate();
                }
            }
            VK_F4 => {
                if let Some(action @ Action::SelectDevice(_)) = self.model.focus {
                    self.action(action, None);
                }
            }
            VK_RETURN | VK_SPACE => {
                if let Some(action) = self
                    .model
                    .focus
                    .filter(|&action| self.model.hits.iter().any(|hit| hit.action == action))
                {
                    self.action(action, None);
                } else if vk == VK_RETURN
                    && self
                        .model
                        .hits
                        .iter()
                        .any(|h| h.action == Action::ModalApply)
                {
                    self.action(Action::ModalApply, None);
                }
            }
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT => {
                self.model.focus_visible = true;
                let delta = match vk {
                    VK_LEFT | VK_DOWN => -1,
                    VK_PRIOR => 6,
                    VK_NEXT => -6,
                    _ => 1,
                };
                match self.model.focus {
                    Some(Action::Gain) => match vk {
                        VK_HOME => self.set_gain(0.0),
                        VK_END => self.set_gain(30.0),
                        _ => self.set_gain(self.model.settings.gain_db + f64::from(delta) * 0.5),
                    },
                    Some(Action::Step(row, _)) => {
                        self.step_row(row, delta);
                        self.invalidate();
                    }
                    Some(Action::SelectDevice(picker)) => {
                        let devices = eligible(&self.model.devices, picker);
                        let current = self.model.device(picker).and_then(|selected| {
                            devices.iter().position(|d| d.index == selected.index)
                        });
                        let last = devices.len().saturating_sub(1) as i32;
                        let next = match vk {
                            VK_HOME => 0,
                            VK_END => last,
                            _ => (current.unwrap_or(0) as i32
                                + if matches!(vk, VK_UP | VK_LEFT | VK_PRIOR) {
                                    -1
                                } else {
                                    1
                                })
                            .clamp(0, last),
                        };
                        if let Some(device) = devices.get(next as usize) {
                            let index = device.index;
                            if self.model.device(picker).map(|d| d.index) != Some(index) {
                                self.choose_device(picker, index);
                            }
                        }
                        self.invalidate();
                    }
                    Some(focus @ (Action::Mode(_) | Action::Voice(_) | Action::Language(_)))
                        if matches!(vk, VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) =>
                    {
                        let family = std::mem::discriminant(&focus);
                        let choices = self
                            .model
                            .hits
                            .iter()
                            .map(|hit| hit.action)
                            .filter(|action| std::mem::discriminant(action) == family)
                            .collect::<Vec<_>>();
                        if let Some(current) = choices.iter().position(|&action| action == focus) {
                            let step = if matches!(vk, VK_LEFT | VK_UP) {
                                choices.len() - 1
                            } else {
                                1
                            };
                            let next = choices[(current + step) % choices.len()];
                            self.model.focus = Some(next);
                            self.action(next, None);
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn logical_point(&self, value: LPARAM) -> (i32, i32) {
        let coord = |n: i16| (f64::from(n) / self.scale).floor() as i32;
        (coord(value as i16), coord((value >> 16) as i16))
    }

    fn save_dialog(&self) -> Option<PathBuf> {
        let mut name = [0u16; MAX_PATH];
        copy_wide(&mut name, "MicroNoise.wav");
        let filter = wide("WAV (*.wav)\0*.wav\0");
        let mut ofn: OPENFILENAMEW = unsafe { mem::zeroed() };
        ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
        ofn.hwndOwner = self.hwnd;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.lpstrFile = name.as_mut_ptr();
        ofn.nMaxFile = name.len() as u32;
        let extension = wide("wav");
        ofn.lpstrDefExt = extension.as_ptr();
        ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        if unsafe { GetSaveFileNameW(&mut ofn) } == 0 {
            return None;
        }
        use std::os::windows::ffi::OsStringExt;
        let end = name.iter().position(|&s| s == 0).unwrap_or(name.len());
        Some(PathBuf::from(std::ffi::OsString::from_wide(&name[..end])))
    }

    fn alert(&self, error: &str) {
        unsafe {
            MessageBoxW(
                self.hwnd,
                wide(error).as_ptr(),
                wide("MicroNoise").as_ptr(),
                MB_OK | MB_ICONWARNING,
            );
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.persist();
        if self.tray {
            unsafe {
                Shell_NotifyIconW(NIM_DELETE, &self.notify_data());
            }
        }
    }
}

const MAX_PATH: usize = 32768;

fn copy_wide<const N: usize>(destination: &mut [u16; N], source: &str) {
    let mut at = 0;
    for c in source.chars() {
        let mut buffer = [0; 2];
        let units = c.encode_utf16(&mut buffer);
        if at + units.len() >= N {
            break;
        }
        destination[at..at + units.len()].copy_from_slice(units);
        at += units.len();
    }
    destination[at] = 0;
}
fn smooth(current: f64, target: f64, elapsed: f64) -> f64 {
    let time = if target > current { 0.120 } else { 0.400 };
    current + (target - current) * (1.0 - (-elapsed / time).exp())
}

fn device_key(device: &Device) -> String {
    device
        .endpoint_id
        .clone()
        .unwrap_or_else(|| format!("{}|{}", device.host_api, device.name))
}

fn known_cable(d: &Device) -> bool {
    let name = d.name.to_lowercase();
    [
        "cable input",
        "cable output",
        "vb-audio",
        "virtual audio cable",
        "voicemeeter",
    ]
    .iter()
    .any(|word| name.contains(word))
}

fn eligible(devices: &[Device], picker: DevicePicker) -> Vec<&Device> {
    let mut devices = devices
        .iter()
        .filter(|d| match picker {
            DevicePicker::Input => d.input_channels > 0,
            DevicePicker::Output => d.output_channels > 0,
            DevicePicker::Monitor => d.output_channels > 0 && !known_cable(d),
        })
        .collect::<Vec<_>>();
    const ORDER: [&str; 4] = [
        "Windows WASAPI",
        "MME",
        "Windows DirectSound",
        "Windows WDM-KS",
    ];
    devices.sort_by_key(|d| {
        ORDER
            .iter()
            .position(|api| api.eq_ignore_ascii_case(&d.host_api))
            .unwrap_or(ORDER.len())
    });
    devices
}

fn centered_window_origin(window: RECT, screen: RECT, work: RECT) -> POINT {
    let center_axis = |size: i32, start, end, work_start, work_end| {
        let (size, start, end, work_start, work_end) = (
            i64::from(size),
            i64::from(start),
            i64::from(end),
            i64::from(work_start),
            i64::from(work_end),
        );
        let middle = start + (end - start - size) / 2;
        // If the window is wider/taller than the work area, keep its left/top reachable.
        middle.clamp(work_start, work_start.max(work_end - size)) as i32
    };
    POINT {
        x: center_axis(
            window.right - window.left,
            screen.left,
            screen.right,
            work.left,
            work.right,
        ),
        y: center_axis(
            window.bottom - window.top,
            screen.top,
            screen.bottom,
            work.top,
            work.bottom,
        ),
    }
}

#[cfg(test)]
mod center_tests {
    use super::*;

    fn bounds(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn uses_full_monitor_center_with_negative_origin() {
        let window = bounds(-1700, -170, -764, 522);
        let monitor = bounds(-1920, -200, 0, 880);
        let work = bounds(-1920, -160, 0, 840);
        let result = centered_window_origin(window, monitor, work);
        assert_eq!((result.x, result.y), (-1428, -6));
    }

    #[test]
    fn keeps_window_clear_of_the_taskbar_when_center_would_overlap_it() {
        let window = bounds(2500, 700, 3500, 1200);
        let monitor = bounds(1920, 200, 3200, 920);
        let work = bounds(1920, 340, 3000, 920);
        let result = centered_window_origin(window, monitor, work);
        assert_eq!((result.x, result.y), (2000, 340));
    }

    #[test]
    fn leaves_title_reachable_if_window_is_larger_than_the_work_area() {
        let window = bounds(20, 30, 956, 722);
        let monitor = bounds(0, 0, 800, 600);
        let work = bounds(30, 0, 800, 560);
        let result = centered_window_origin(window, monitor, work);
        assert_eq!((result.x, result.y), (30, 0));
    }
}

fn initialize_devices(m: &mut Model) {
    let input = eligible(&m.devices, DevicePicker::Input);
    let output = eligible(&m.devices, DevicePicker::Output);
    let monitor = eligible(&m.devices, DevicePicker::Monitor);
    let find = |devices: &[&Device], key: &str| {
        devices
            .iter()
            .copied()
            .find(|d| device_key(d).eq_ignore_ascii_case(key) || d.name.eq_ignore_ascii_case(key))
            .map(|d| d.index)
    };
    let default_input = audio::default_device(true).unwrap_or(-1);
    let default_output = audio::default_device(false).unwrap_or(-1);
    m.input = find(&input, &m.settings.input_device_key)
        .or_else(|| {
            let real_inputs = input
                .iter()
                .copied()
                .filter(|d| {
                    let name = d.name.to_lowercase();
                    !known_cable(d)
                        && ![
                            "sound mapper",
                            "primary sound capture",
                            "переназначение звуковых",
                            "основной драйвер записи",
                            "первичный драйвер записи",
                        ]
                        .iter()
                        .any(|alias| name.contains(alias))
                })
                .collect::<Vec<_>>();
            real_inputs
                .iter()
                .copied()
                .find(|d| d.index == default_input)
                .or_else(|| real_inputs.first().copied())
                .map(|d| d.index)
        })
        .unwrap_or(-1);
    m.output = find(&output, &m.settings.output_device_key)
        .or_else(|| {
            [
                "cable input",
                "line 1 (virtual audio cable",
                "line 2 (virtual audio cable",
                "vb-audio",
                "virtual audio cable",
                "voicemeeter",
            ]
            .iter()
            .find_map(|pattern| {
                output
                    .iter()
                    .copied()
                    .find(|d| d.name.to_lowercase().contains(pattern))
            })
            .map(|d| d.index)
        })
        .unwrap_or(-1);
    m.monitor = find(&monitor, &m.settings.monitor_device_key)
        .or_else(|| {
            monitor
                .iter()
                .copied()
                .find(|d| d.index == default_output)
                .or_else(|| monitor.first().copied())
                .map(|d| d.index)
        })
        .unwrap_or(-1);
}

pub fn run(mut instance: SingleInstance, autostart: bool) -> Result<(), String> {
    unsafe {
        let hinstance = GetModuleHandleW(null());
        let class = wide("MicroNoise.Rust.Dashboard");
        let mut window_class: WNDCLASSEXW = mem::zeroed();
        window_class.cbSize = size_of::<WNDCLASSEXW>() as u32;
        window_class.lpfnWndProc = Some(window_proc);
        window_class.hInstance = hinstance;
        window_class.lpszClassName = class.as_ptr();
        window_class.hCursor = LoadCursorW(0, IDC_ARROW);
        if RegisterClassExW(&window_class) == 0 {
            return Err(format!(
                "Could not register MicroNoise window: {}",
                std::io::Error::last_os_error()
            ));
        }

        let mut workspace = clear_rect();
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut workspace as *mut _ as *mut _, 0) == 0 {
            workspace = RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            };
        }
        let screen = GetDC(0);
        let dpi = GetDeviceCaps(screen, LOGPIXELSX as i32).max(96);
        ReleaseDC(0, screen);
        let work_w = (workspace.right - workspace.left).max(1);
        let work_h = (workspace.bottom - workspace.top).max(1);
        let scale = (dpi as f64 / 96_f64)
            .min(work_w as f64 / WIDTH as f64)
            .min(work_h as f64 / HEIGHT as f64);
        let (width, height) = (
            (WIDTH as f64 * scale).round() as i32,
            (HEIGHT as f64 * scale).round() as i32,
        );
        let app = Box::new(RefCell::new(App::new(scale)));
        let hwnd = CreateWindowExW(
            WS_EX_APPWINDOW,
            class.as_ptr(),
            wide("MicroNoise").as_ptr(),
            WS_POPUP | WS_SYSMENU | WS_MINIMIZEBOX,
            workspace.left + (work_w - width) / 2,
            workspace.top + (work_h - height) / 2,
            width,
            height,
            0,
            0,
            hinstance,
            &*app as *const RefCell<App> as *const _,
        );
        if hwnd == 0 {
            return Err(format!(
                "Could not create MicroNoise window: {}",
                std::io::Error::last_os_error()
            ));
        }
        if let Err(error) = instance.watch(move || {
            PostMessageW(hwnd, RESTORE, 0, 0);
        }) {
            DestroyWindow(hwnd);
            return Err(error.to_string());
        }
        {
            let mut app = app.borrow_mut();
            app.attach(hwnd);
            if !autostart || !app.tray {
                app.show();
            }
            app.update_audio();
            app.sync_volume();
        }
        UpdateWindow(hwnd);
        let mut message: MSG = mem::zeroed();
        let result = loop {
            match GetMessageW(&mut message, 0, 0, 0) {
                -1 => break Err(std::io::Error::last_os_error().to_string()),
                0 => break Ok(()),
                _ => {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
        };
        // The installer can post WM_QUIT directly to this thread.
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
        drop(app);
        drop(instance);
        result
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = &*(l as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            return DefWindowProcW(hwnd, msg, w, l);
        }
        WM_NCDESTROY => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, msg, w, l);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }
    let route = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<App>;
    if route.is_null() {
        return DefWindowProcW(hwnd, msg, w, l);
    }
    let Ok(mut app) = (&*route).try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, w, l);
    };
    match msg {
        WM_PAINT => app.paint(),
        WM_ERASEBKGND => return 1,
        WM_TIMER if w == TIMER => app.tick(),
        WM_CLOSE => app.hide(),
        WM_ENDSESSION if w != 0 => app.persist(),
        WM_SIZE | WM_SHOWWINDOW => {
            if app.hwnd != 0 {
                if (msg == WM_SIZE && w == SIZE_MINIMIZED as usize)
                    || (msg == WM_SHOWWINDOW && w == 0)
                {
                    app.clear_pointer();
                }
                app.set_meter_activity();
            }
        }
        WM_LBUTTONDOWN => app.mouse_down(l),
        WM_LBUTTONUP => app.mouse_up(l),
        WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS => app.clear_pointer(),
        WM_ACTIVATEAPP if w == 0 => app.clear_pointer(),
        WM_MOUSEMOVE => app.mouse_move(l),
        WM_MOUSELEAVE => app.mouse_leave(),
        WM_SETCURSOR if l as u16 == HTCLIENT as u16 => {
            app.set_cursor();
            return 1;
        }
        WM_MOUSEWHEEL => {
            if matches!(app.model.dialog, Dialog::Volume { .. }) {
                app.action(
                    Action::Scroll(if (w >> 16) as i16 > 0 { -1 } else { 1 }),
                    None,
                );
            }
        }
        WM_KEYDOWN => app.key(w as u16),
        WM_SYSKEYDOWN if w as u16 == VK_DOWN => {
            if let Some(action @ Action::SelectDevice(_)) = app.model.focus {
                app.action(action, None);
            } else {
                return DefWindowProcW(hwnd, msg, w, l);
            }
        }
        WM_CHAR => app.character(w as u16),
        WM_CONTEXTMENU => {
            if matches!(app.model.dialog, Dialog::None) {
                let mut p: POINT = mem::zeroed();
                GetCursorPos(&mut p);
                app.context(false, p);
            }
        }
        TRAY => match l as u32 {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => app.show(),
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                let mut p: POINT = mem::zeroed();
                GetCursorPos(&mut p);
                app.context(true, p);
            }
            _ => {}
        },
        RESTORE => app.show(),
        _ if msg == app.taskbar_created && msg != 0 => app.add_tray(),
        _ => return DefWindowProcW(hwnd, msg, w, l),
    }
    0
}

pub fn preview(path: &Path) -> Result<(), String> {
    preview_panel(path, "main")
}

pub fn preview_panel(path: &Path, panel: &str) -> Result<(), String> {
    let mut model = Model::new(Settings::default());
    model.settings.power_on = true;
    model.settings.gain_db = 5.5;
    model.running = true;
    model.levels = (43.0, 52.0);
    model.preview_names = Some([
        "Головной телефон (EarPods)",
        "CABLE Input (VB-Audio Virtual Cable)",
        "Головной телефон (EarPods)",
    ]);
    model.dialog = match panel {
        "main" => Dialog::None,
        "voice" => Dialog::Voice(model.settings.voice_effect),
        "settings" => Dialog::Settings {
            language: model.settings.language,
            startup: false,
            original: false,
            readable: true,
        },
        "tools" => Dialog::Tools,
        "volume" => {
            let mut draft = model.settings.volume.clone();
            draft.enabled = true;
            draft.input_level = 99;
            draft.output_level = 99;
            draft.interval_seconds = 10;
            let mut found = Vec::new();
            for (id, name) in [
                ("capture-cable", "CABLE Output (VB-Audio Virtual Cable)"),
                ("capture-line", "Line 1 (Virtual Audio Cable)"),
            ] {
                found.push(id.to_string());
                draft.extra_inputs.push(ExtraVolumeOption {
                    endpoint_id: id.into(),
                    name: name.into(),
                    enabled: true,
                    level: 99,
                });
            }
            model.volume_status = Some("Фиксация работает. Проверка каждые 10 с.".into());
            Dialog::Volume {
                applied: draft.clone(),
                draft,
                scroll: 0,
                found,
            }
        }
        _ => return Err("Unknown UI preview panel".into()),
    };
    let mut painter = Painter::new();
    painter.verify_images()?;
    if app_icon() == 0 {
        return Err("Could not load embedded app icon".into());
    }
    let dc = unsafe { GetDC(0) };
    let buffer = unsafe { Surface::new(dc, WIDTH, HEIGHT) };
    unsafe {
        ReleaseDC(0, dc);
    }
    let buffer = buffer?;
    painter.dc = buffer.dc;
    layout::paint(&mut painter, &mut model);
    buffer.png(path)
}
