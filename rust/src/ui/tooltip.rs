use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, ICC_WIN95_CLASSES, INITCOMMONCONTROLSEX, TOOLTIPS_CLASSW, TTF_ABSOLUTE,
    TTF_IDISHWND, TTF_TRACK, TTF_TRANSPARENT, TTM_ADDTOOLW, TTM_GETBUBBLESIZE, TTM_SETMAXTIPWIDTH,
    TTM_TRACKACTIVATE, TTM_TRACKPOSITION, TTM_UPDATETIPTEXTW, TTS_NOPREFIX, TTTOOLINFOW,
};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, IsWindow, SendMessageW, CW_USEDEFAULT, HTTRANSPARENT,
    WM_NCDESTROY, WM_NCHITTEST, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

/// A tracking tooltip for several application-drawn controls in one Win32 window.
/// The caller detects hover targets and schedules the initial display.
pub(super) struct Tooltip {
    owner: HWND,
    window: HWND,
    text: Vec<u16>,
    visible: bool,
}

impl Tooltip {
    pub(super) fn new(owner: HWND) -> Self {
        let mut tip = Self {
            owner,
            window: 0,
            text: vec![0],
            visible: false,
        };
        if owner == 0 {
            return tip;
        }

        let controls = INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_WIN95_CLASSES,
        };
        unsafe {
            if InitCommonControlsEx(&controls) == 0 {
                return tip;
            }
            tip.window = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                TOOLTIPS_CLASSW,
                null(),
                WS_POPUP | TTS_NOPREFIX,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                owner,
                0,
                GetModuleHandleW(null()),
                null(),
            );
            if tip.window != 0 {
                let tool = tip.tool();
                if SetWindowSubclass(tip.window, Some(tooltip_window), 0, 0) == 0
                    || SendMessageW(tip.window, TTM_ADDTOOLW, 0, tool_arg(&tool)) == 0
                {
                    DestroyWindow(tip.window);
                    tip.window = 0;
                } else {
                    SendMessageW(tip.window, TTM_SETMAXTIPWIDTH, 0, 360);
                }
            }
        }
        tip
    }

    /// Display text near the requested screen position without activating the window.
    pub(super) fn show(&mut self, text: &str, cursor: POINT) {
        if self.window == 0 {
            return;
        }
        if text.is_empty() {
            self.hide();
            return;
        }
        let previous = std::mem::replace(&mut self.text, text.encode_utf16().chain([0]).collect());
        let tool = self.tool();
        unsafe {
            // Keep the old UTF-16 buffer alive during replacement as well.
            SendMessageW(self.window, TTM_UPDATETIPTEXTW, 0, tool_arg(&tool));
            let position = self.screen_position(&tool, cursor);
            SendMessageW(self.window, TTM_TRACKPOSITION, 0, position);
            if !self.visible {
                SendMessageW(self.window, TTM_TRACKACTIVATE, 1, tool_arg(&tool));
                self.visible = true;
            }
        }
        drop(previous);
    }

    pub(super) fn hide(&mut self) {
        if self.visible {
            let tool = self.tool();
            unsafe {
                SendMessageW(self.window, TTM_TRACKACTIVATE, 0, tool_arg(&tool));
            }
            self.visible = false;
        }
    }

    pub(super) fn is_visible(&self) -> bool {
        self.visible
    }

    pub(super) fn contains_window(&self, hwnd: HWND) -> bool {
        self.visible && hwnd != 0 && hwnd == self.window
    }

    fn tool(&mut self) -> TTTOOLINFOW {
        TTTOOLINFOW {
            cbSize: size_of::<TTTOOLINFOW>() as u32,
            uFlags: TTF_TRACK | TTF_ABSOLUTE | TTF_IDISHWND | TTF_TRANSPARENT,
            hwnd: self.owner,
            uId: self.owner as usize,
            rect: unsafe { zeroed() },
            hinst: 0,
            lpszText: self.text.as_mut_ptr(),
            lParam: 0,
            lpReserved: null_mut(),
        }
    }

    unsafe fn screen_position(&self, tool: &TTTOOLINFOW, cursor: POINT) -> LPARAM {
        let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
        let mut bounds: MONITORINFO = zeroed();
        bounds.cbSize = size_of::<MONITORINFO>() as u32;
        let (mut x, mut y) = (cursor.x.saturating_add(12), cursor.y.saturating_add(20));
        if GetMonitorInfoW(monitor, &mut bounds) != 0 {
            let work = bounds.rcWork;
            let size = SendMessageW(self.window, TTM_GETBUBBLESIZE, 0, tool_arg(tool)) as u32;
            let width = (size & 0xffff) as i32;
            let height = (size >> 16) as i32;
            x = x.clamp(work.left, (work.right - width).max(work.left));
            if y.saturating_add(height) > work.bottom {
                y = cursor.y.saturating_sub(height + 12);
            }
            y = y.clamp(work.top, (work.bottom - height).max(work.top));
        }
        // This common control message takes two signed 16-bit screen coordinates.
        let short = |n: i32| n.clamp(i16::MIN as i32, i16::MAX as i32) as u16 as u32;
        (short(x) | (short(y) << 16)) as LPARAM
    }
}

unsafe extern "system" fn tooltip_window(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_NCHITTEST {
        return HTTRANSPARENT as LRESULT;
    }
    if message == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(tooltip_window), id);
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

impl Drop for Tooltip {
    fn drop(&mut self) {
        unsafe {
            // DestroyWindow(owner) may have already destroyed this owned popup.
            if self.window != 0 && IsWindow(self.window) != 0 {
                DestroyWindow(self.window);
            }
        }
    }
}

fn tool_arg(tool: &TTTOOLINFOW) -> LPARAM {
    tool as *const TTTOOLINFOW as LPARAM
}
