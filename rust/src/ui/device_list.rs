use super::draw::{rgb, wide, Surface, FIELD, MUTED, TEXT, TILE, TRACK};
use std::cell::RefCell;
use std::mem::{size_of, zeroed};
use std::ptr::null;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const MAX_ROWS: usize = 14;
const LIST_BORDER: u32 = rgb(219, 220, 227);
const CLASS: &str = "MicroNoise.DeviceList";

#[derive(Clone, Copy)]
struct Bounds {
    frame: RECT,
    row: i32,
    shown: usize,
    rail: i32,
}

impl Bounds {
    fn fit(anchor: RECT, work: RECT, count: usize, scale: f64) -> Option<Self> {
        let work_width = work.right - work.left;
        let work_height = work.bottom - work.top;
        if count == 0 || work_width <= 0 || work_height <= 0 {
            return None;
        }
        let row = (26.0 * scale).round().max(1.0) as i32;
        let desired = count.min(MAX_ROWS);
        let below = (work.bottom - anchor.bottom).max(0);
        let above = (anchor.top - work.top).max(0);
        let opening_up = below < desired as i32 * row + 2 && above > below;
        let space = if opening_up { above } else { below };
        let shown = ((space.saturating_sub(2) / row).max(1) as usize).min(desired);
        let height = shown as i32 * row + 2;
        let width = (anchor.right - anchor.left).clamp(1, work_width);
        if height > work_height {
            return None;
        }
        let ideal_y = if opening_up {
            anchor.top - height
        } else {
            anchor.bottom
        };
        let top = ideal_y.clamp(work.top, work.bottom - height);
        let left = anchor.left.clamp(work.left, work.right - width);
        let rail = if count > shown {
            ((16.0 * scale).round() as i32).clamp(1, (width / 3).max(1))
        } else {
            0
        };
        Some(Self {
            frame: RECT {
                left,
                top,
                right: left + width,
                bottom: top + height,
            },
            row,
            shown,
            rail,
        })
    }

    fn width(self) -> i32 {
        self.frame.right - self.frame.left
    }
    fn height(self) -> i32 {
        self.frame.bottom - self.frame.top
    }
    fn rail_left(self) -> i32 {
        self.width() - 1 - self.rail
    }

    fn contains(self, x: i32, y: i32) -> bool {
        x >= 0 && x < self.width() && y >= 0 && y < self.height()
    }

    fn row_at(self, x: i32, y: i32, first: usize) -> Option<usize> {
        (x > 0 && x < self.rail_left() && y > 0 && y < self.height() - 1)
            .then(|| first + ((y - 1) / self.row) as usize)
    }

    fn thumb(self, first: usize, count: usize) -> Option<RECT> {
        let track = self.height() - 2;
        if self.rail == 0 || self.shown >= count {
            return None;
        }
        let height = ((track as i64 * self.shown as i64) / count as i64)
            .max(i64::from(self.rail / 2))
            .clamp(1, i64::from(track)) as i32;
        let top =
            1 + (i64::from(track - height) * first as i64 / (count - self.shown) as i64) as i32;
        let inset = (self.rail / 3).min(2);
        Some(RECT {
            left: self.rail_left() + inset,
            top,
            right: self.width() - 1 - inset,
            bottom: top + height,
        })
    }
}

struct Popup<'a> {
    items: &'a [(i32, String)],
    captions: Vec<Vec<u16>>,
    bounds: Bounds,
    cursor: Option<usize>,
    first: usize,
    armed: bool,
    drag_offset: Option<i32>,
    remaining_wheel: i32,
    answer: Option<i32>,
    closed: bool,
    typeahead: String,
    last_key: Option<Instant>,
    font: HFONT,
    bitmap: Option<Surface>,
}

impl<'a> Popup<'a> {
    fn new(items: &'a [(i32, String)], current: i32, bounds: Bounds, scale: f64) -> Self {
        let cursor = items.iter().position(|(id, _)| *id == current);
        let first = cursor.unwrap_or(0).saturating_sub(bounds.shown - 1);
        let font = unsafe {
            CreateFontW(
                -(13.0 * scale).round().max(1.0) as i32,
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                wide("Segoe UI").as_ptr(),
            )
        };
        Self {
            items,
            captions: items.iter().map(|(_, label)| wide(label)).collect(),
            bounds,
            cursor,
            first,
            armed: false,
            drag_offset: None,
            remaining_wheel: 0,
            answer: None,
            closed: false,
            typeahead: String::new(),
            last_key: None,
            font,
            bitmap: None,
        }
    }

    fn max_first(&self) -> usize {
        self.items.len() - self.bounds.shown
    }

    fn scroll(&mut self, amount: isize) {
        self.first = self
            .first
            .saturating_add_signed(amount)
            .min(self.max_first());
    }

    fn highlight(&mut self, index: usize) {
        self.cursor = Some(index);
        self.first = self
            .first
            .clamp(index.saturating_sub(self.bounds.shown - 1), index);
        self.first = self.first.min(self.max_first());
    }

    fn select(&mut self, index: usize) {
        self.answer = self.items.get(index).map(|(id, _)| *id);
        self.closed = true;
    }

    fn key(&mut self, key: u16) -> bool {
        let last = self.items.len() - 1;
        let page = self.bounds.shown;
        let row = match key {
            VK_ESCAPE | VK_TAB | VK_F4 => {
                self.closed = true;
                return true;
            }
            VK_RETURN | VK_SPACE => {
                if let Some(index) = self.cursor {
                    self.select(index);
                }
                return true;
            }
            VK_UP => self.cursor.map_or(0, |index| index.saturating_sub(1)),
            VK_DOWN => self.cursor.map_or(0, |index| (index + 1).min(last)),
            VK_PRIOR => self.cursor.map_or(0, |index| index.saturating_sub(page)),
            VK_NEXT => self.cursor.map_or(0, |index| (index + page).min(last)),
            VK_HOME => 0,
            VK_END => last,
            _ => return false,
        };
        self.highlight(row);
        true
    }

    fn character(&mut self, code: u32) {
        let Some(character) = char::from_u32(code) else {
            return;
        };
        if character.is_control() {
            return;
        }
        if !self
            .last_key
            .is_some_and(|last| last.elapsed() < Duration::from_secs(1))
        {
            self.typeahead.clear();
        }
        self.last_key = Some(Instant::now());
        let key = character.to_lowercase().collect::<String>();
        if self.typeahead != key {
            self.typeahead.push_str(&key);
        }
        let length = self.items.len();
        let start = self.cursor.map_or(0, |row| {
            if self.typeahead == key {
                (row + 1) % length
            } else {
                row
            }
        });
        let find = |prefix: &str| {
            (0..length)
                .map(|n| (start + n) % length)
                .find(|&i| self.items[i].1.to_lowercase().starts_with(prefix))
        };
        let matched = find(&self.typeahead);
        if let Some(row) = matched {
            self.highlight(row);
        } else if let Some(row) = find(&key) {
            self.typeahead = key;
            self.highlight(row);
        }
    }

    fn press(&mut self, x: i32, y: i32) {
        if !self.bounds.contains(x, y) {
            self.closed = true;
            return;
        }
        self.armed = self.bounds.row_at(x, y, self.first).is_some();
        if x >= self.bounds.rail_left() {
            if let Some(thumb) = self.bounds.thumb(self.first, self.items.len()) {
                if y >= thumb.top && y < thumb.bottom {
                    self.drag_offset = Some(y - thumb.top);
                } else {
                    let page = self.bounds.shown as isize;
                    self.scroll(if y < thumb.top { -page } else { page });
                }
            }
        }
    }

    fn release(&mut self, x: i32, y: i32) {
        self.drag_offset = None;
        // Ignore the release belonging to the click that opened the popup.
        if std::mem::take(&mut self.armed) {
            if let Some(row) = self.bounds.row_at(x, y, self.first) {
                self.select(row);
            } else if !self.bounds.contains(x, y) {
                self.closed = true;
            }
        }
    }

    fn motion(&mut self, x: i32, y: i32) -> bool {
        if let Some(offset) = self.drag_offset {
            let old = self.first;
            if let Some(thumb) = self.bounds.thumb(old, self.items.len()) {
                let travel = self.bounds.height() - 2 - (thumb.bottom - thumb.top);
                if travel > 0 {
                    let position = (y - offset - 1).clamp(0, travel);
                    self.first = ((i64::from(position) * self.max_first() as i64
                        + i64::from(travel / 2))
                        / i64::from(travel)) as usize;
                }
            }
            return self.first != old;
        }
        if let Some(row) = self.bounds.row_at(x, y, self.first) {
            if self.cursor != Some(row) {
                self.cursor = Some(row);
                return true;
            }
        }
        false
    }

    fn wheel(&mut self, delta: i32) {
        self.remaining_wheel += delta;
        let detents = self.remaining_wheel / 120;
        self.remaining_wheel %= 120;
        self.scroll((-detents as isize) * 3);
    }

    fn paint(&mut self, hwnd: HWND) {
        unsafe {
            let mut ps: PAINTSTRUCT = zeroed();
            let target = BeginPaint(hwnd, &mut ps);
            if target != 0 {
                let (width, height) = (self.bounds.width(), self.bounds.height());
                if self.bitmap.is_none() {
                    self.bitmap = Surface::new(target, width, height).ok();
                }
                let dc = self.bitmap.as_ref().map_or(target, |surface| surface.dc);
                let area = RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: height,
                };
                fill(dc, area, FIELD);
                let brush = CreateSolidBrush(LIST_BORDER);
                FrameRect(dc, &area, brush);
                DeleteObject(brush);
                let previous = if self.font == 0 {
                    0
                } else {
                    SelectObject(dc, self.font)
                };
                SetBkMode(dc, TRANSPARENT as i32);
                SetTextColor(dc, TEXT);
                let inset = (self.bounds.row * 8 / 26).max(1);
                for line in 0..self.bounds.shown {
                    let index = self.first + line;
                    let top = 1 + line as i32 * self.bounds.row;
                    let row = RECT {
                        left: 1,
                        top,
                        right: self.bounds.rail_left(),
                        bottom: top + self.bounds.row,
                    };
                    if self.cursor == Some(index) {
                        fill(dc, row, TILE);
                    }
                    let mut text = RECT {
                        left: row.left + inset,
                        right: row.right - inset,
                        ..row
                    };
                    let words = &self.captions[index];
                    DrawTextW(
                        dc,
                        words.as_ptr(),
                        (words.len() - 1) as i32,
                        &mut text,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
                if previous != 0 {
                    SelectObject(dc, previous);
                }
                if let Some(thumb) = self.bounds.thumb(self.first, self.items.len()) {
                    fill(
                        dc,
                        RECT {
                            left: self.bounds.rail_left(),
                            top: 1,
                            right: width - 1,
                            bottom: height - 1,
                        },
                        TRACK,
                    );
                    fill(dc, thumb, MUTED);
                }
                if self.bitmap.is_some() {
                    BitBlt(target, 0, 0, width, height, dc, 0, 0, SRCCOPY);
                }
            }
            EndPaint(hwnd, &ps);
        }
    }
}

impl Drop for Popup<'_> {
    fn drop(&mut self) {
        if self.font != 0 {
            unsafe {
                DeleteObject(self.font);
            }
        }
    }
}

unsafe fn fill(dc: HDC, rect: RECT, color: u32) {
    let brush = CreateSolidBrush(color);
    FillRect(dc, &rect, brush);
    DeleteObject(brush);
}

fn pointer(value: LPARAM) -> (i32, i32) {
    (i32::from(value as i16), i32::from((value >> 16) as i16))
}

unsafe extern "system" fn wndproc(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let data = (*(l as *const CREATESTRUCTW)).lpCreateParams;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, data as isize);
        return 1;
    }
    let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const RefCell<Popup<'_>>;
    if state.is_null() {
        return DefWindowProcW(hwnd, message, w, l);
    }
    // The owner keeps this box and its borrowed item slice alive until the popup is destroyed.
    let Ok(mut state) = (&*state).try_borrow_mut() else {
        return DefWindowProcW(hwnd, message, w, l);
    };
    match message {
        WM_PAINT => state.paint(hwnd),
        WM_ERASEBKGND => return 1,
        WM_MOUSEACTIVATE => return MA_NOACTIVATE as LRESULT,
        WM_MOUSEMOVE => {
            let (x, y) = pointer(l);
            if state.motion(x, y) {
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_LBUTTONDOWN => {
            let (x, y) = pointer(l);
            state.press(x, y);
            InvalidateRect(hwnd, null(), 0);
        }
        WM_LBUTTONUP => {
            let (x, y) = pointer(l);
            state.release(x, y);
        }
        WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_CANCELMODE | WM_CLOSE => state.closed = true,
        WM_ACTIVATEAPP if w == 0 => state.closed = true,
        WM_CAPTURECHANGED if l != hwnd => state.closed = true,
        WM_NCDESTROY => {
            state.closed = true;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            return DefWindowProcW(hwnd, message, w, l);
        }
        _ => return DefWindowProcW(hwnd, message, w, l),
    }
    if state.closed {
        // An activation or capture notification can arrive inside a blocked GetMessageW.
        PostMessageW(hwnd, WM_NULL, 0, 0);
    }
    0
}

/// Show a dark, owned dropdown and return a device ID only after activation.
/// The anchor uses absolute screen pixels, including monitors with negative positions.
pub(super) fn pick(
    owner: HWND,
    anchor: RECT,
    items: &[(i32, String)],
    current: i32,
    scale: f64,
) -> Option<i32> {
    unsafe {
        let monitor = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
        let bounds = Bounds::fit(anchor, info.rcWork, items.len(), scale)?;
        let instance = GetModuleHandleW(null());
        let class = wide(CLASS);
        if !register_class(instance, &class) {
            return None;
        }
        let state = Box::new(RefCell::new(Popup::new(items, current, bounds, scale)));
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
            class.as_ptr(),
            null(),
            WS_POPUP,
            bounds.frame.left,
            bounds.frame.top,
            bounds.width(),
            bounds.height(),
            owner,
            0,
            instance,
            &*state as *const RefCell<Popup<'_>> as *const _,
        );
        if hwnd == 0 {
            return None;
        }
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetCapture(hwnd);
        if GetCapture() == hwnd {
            popup_loop(owner, hwnd, &state);
            if GetCapture() == hwnd {
                ReleaseCapture();
            }
        }
        DestroyWindow(hwnd);
        let answer = state.borrow().answer;
        answer
    }
}

unsafe fn register_class(instance: isize, class: &[u16]) -> bool {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    *REGISTERED.get_or_init(|| {
        let mut wnd: WNDCLASSEXW = zeroed();
        wnd.cbSize = size_of::<WNDCLASSEXW>() as u32;
        wnd.lpfnWndProc = Some(wndproc);
        wnd.hInstance = instance;
        wnd.lpszClassName = class.as_ptr();
        wnd.hCursor = LoadCursorW(0, IDC_ARROW);
        RegisterClassExW(&wnd) != 0
    })
}

unsafe fn popup_loop(owner: HWND, hwnd: HWND, state: &RefCell<Popup<'_>>) {
    let mut message: MSG = zeroed();
    while !state.borrow().closed {
        match GetMessageW(&mut message, 0, 0, 0) {
            0 => {
                PostQuitMessage(message.wParam as i32);
                break;
            }
            -1 => break,
            _ => {}
        }
        let foreground = GetForegroundWindow();
        if state.borrow().closed || (foreground != owner && foreground != hwnd) {
            break;
        }
        match message.message {
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if state.borrow_mut().key(message.wParam as u16) {
                    InvalidateRect(hwnd, null(), 0);
                } else if message.message == WM_KEYDOWN {
                    TranslateMessage(&message);
                }
            }
            WM_CHAR => {
                state.borrow_mut().character(message.wParam as u32);
                InvalidateRect(hwnd, null(), 0);
            }
            WM_MOUSEWHEEL => {
                let mut state = state.borrow_mut();
                state.wheel(i32::from((message.wParam >> 16) as i16));
                let mut p: POINT = zeroed();
                if GetCursorPos(&mut p) != 0 && ScreenToClient(hwnd, &mut p) != 0 {
                    state.motion(p.x, p.y);
                }
                InvalidateRect(hwnd, null(), 0);
            }
            _ => {
                DispatchMessageW(&message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }

    #[test]
    fn opens_on_the_side_with_space_and_clamps_to_the_monitor() {
        let work = rect(-1000, 0, 1000, 730);
        let low = rect(-830, 629, 350, 32);
        let p = Bounds::fit(low, work, 25, 1.0).unwrap();
        assert_eq!(p.frame.bottom, low.top);
        assert_eq!(p.shown, MAX_ROWS);
        assert!(p.rail > 0);

        let high = rect(-350, 108, 380, 24);
        let p = Bounds::fit(high, work, 5, 1.0).unwrap();
        assert_eq!(p.frame.top, high.bottom);
        assert_eq!(p.frame.right, work.right);
        assert_eq!(p.shown, 5);
        assert_eq!(p.rail, 0);
    }

    #[test]
    fn scroll_thumb_and_item_lookup_respect_client_bounds() {
        let p = Bounds::fit(rect(20, 30, 368, 32), rect(0, 0, 1024, 730), 40, 1.25).unwrap();
        assert_eq!(p.row_at(8, 1, 12), Some(12));
        assert_eq!(p.row_at(8, p.row + 1, 12), Some(13));
        assert_eq!(p.row_at(p.rail_left(), 10, 12), None);
        assert_eq!(p.row_at(8, p.height() - 1, 12), None);
        assert_eq!(p.thumb(0, 40).unwrap().top, 1);
        assert_eq!(p.thumb(40 - p.shown, 40).unwrap().bottom, p.height() - 1);
    }

    #[test]
    fn mouse_chooses_device_id_and_ignores_the_opening_release() {
        let devices = [(12, "Identical name".into()), (37, "Identical name".into())];
        let bounds = Bounds::fit(rect(50, 90, 368, 32), rect(0, 0, 1024, 730), 2, 1.0).unwrap();
        let mut popup = Popup::new(&devices, 12, bounds, 1.0);
        popup.release(4, -5);
        assert!(!popup.closed);
        popup.press(8, bounds.row + 1);
        popup.release(8, bounds.row + 1);
        assert_eq!(popup.answer, Some(37));
        assert!(popup.closed);
    }

    #[test]
    fn keyboard_selects_across_scroll_and_escape_cancels() {
        let devices: Vec<_> = (0..30).map(|n| (50 + n, format!("Device {n}"))).collect();
        let bounds = Bounds::fit(
            rect(50, 90, 368, 32),
            rect(0, 0, 1024, 730),
            devices.len(),
            1.0,
        )
        .unwrap();
        let mut popup = Popup::new(&devices, 52, bounds, 1.0);
        popup.key(VK_END);
        assert_eq!(popup.first, devices.len() - bounds.shown);
        popup.key(VK_RETURN);
        assert_eq!(popup.answer, Some(79));

        let mut popup = Popup::new(&devices, 52, bounds, 1.0);
        popup.key(VK_HOME);
        popup.key(VK_ESCAPE);
        assert!(popup.closed);
        assert_eq!(popup.answer, None);
    }
}
