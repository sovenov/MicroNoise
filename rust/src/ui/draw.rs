use std::collections::HashMap;
use std::ffi::c_void;
use std::mem;
use std::path::Path;
use std::ptr::{self, NonNull};
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{COLORREF, RECT};
use windows_sys::Win32::Graphics::Gdi::*;

pub(super) const WIDTH: i32 = 936;
pub(super) const HEIGHT: i32 = 692;

pub(super) const BG: COLORREF = rgb(7, 9, 12);
pub(super) const PANEL: COLORREF = rgb(15, 18, 24);
pub(super) const BORDER: COLORREF = rgb(33, 38, 48);
pub(super) const TEXT: COLORREF = rgb(244, 247, 251);
pub(super) const MUTED: COLORREF = rgb(156, 167, 181);
pub(super) const GREEN: COLORREF = rgb(49, 223, 120);
pub(super) const BLUE: COLORREF = rgb(75, 146, 255);
pub(super) const ERROR: COLORREF = rgb(255, 117, 125);
pub(super) const BUTTON: COLORREF = rgb(21, 26, 34);
pub(super) const TRACK: COLORREF = rgb(37, 42, 51);
pub(super) const FIELD: COLORREF = rgb(20, 24, 30);
pub(super) const TILE: COLORREF = rgb(24, 29, 37);
pub(super) const SELECTED: COLORREF = rgb(19, 39, 28);
pub(super) const WHITE: COLORREF = rgb(240, 240, 240);
pub(super) const BLACK: COLORREF = rgb(15, 15, 15);

pub(super) const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | ((g as u32) << 8) | ((b as u32) << 16)
}

pub(super) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub(super) fn path_wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain([0]).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn at(self, x: i32, y: i32, w: i32, h: i32) -> Self {
        Self::new(self.x + x, self.y + y, w, h)
    }
    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    pub fn inset(self, m: i32) -> Self {
        Self::new(self.x + m, self.y + m, self.w - 2 * m, self.h - 2 * m)
    }
    pub fn pixels(self, scale: f64) -> RECT {
        let p = |v: i32| (v as f64 * scale).round() as i32;
        RECT {
            left: p(self.x),
            top: p(self.y),
            right: p(self.x + self.w),
            bottom: p(self.y + self.h),
        }
    }
}

pub(super) struct Surface {
    pub dc: HDC,
    bitmap: HBITMAP,
    old_bitmap: HGDIOBJ,
    pub width: i32,
    pub height: i32,
}
impl Surface {
    pub unsafe fn new(screen: HDC, w: i32, h: i32) -> Result<Self, String> {
        let dc = CreateCompatibleDC(screen);
        if dc == 0 {
            return Err("CreateCompatibleDC failed".into());
        }
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        if bitmap == 0 {
            DeleteDC(dc);
            return Err("CreateCompatibleBitmap failed".into());
        }
        let old_bitmap = SelectObject(dc, bitmap);
        if old_bitmap == 0 || old_bitmap == -1 {
            DeleteObject(bitmap);
            DeleteDC(dc);
            return Err("SelectObject failed".into());
        }
        Ok(Self {
            dc,
            bitmap,
            old_bitmap,
            width: w,
            height: h,
        })
    }

    pub fn png(&self, path: &Path) -> Result<(), String> {
        const PNG: GUID = GUID {
            data1: 0x557cf406,
            data2: 0x1a04,
            data3: 0x11d3,
            data4: [0x9a, 0x73, 0x00, 0x00, 0xf8, 0x1e, 0xf3, 0x2e],
        };
        unsafe {
            // GDI+ requires the source HBITMAP be deselected during conversion.
            SelectObject(self.dc, self.old_bitmap);
            let mut image = ptr::null_mut();
            let status = GdipCreateBitmapFromHBITMAP(self.bitmap, 0, &mut image);
            SelectObject(self.dc, self.bitmap);
            if status != 0 {
                return Err(format!(
                    "Could not create PNG bitmap (GDI+ status {status})"
                ));
            }
            let file = path_wide(path);
            let status = GdipSaveImageToFile(image, file.as_ptr(), &PNG, ptr::null());
            GdipDisposeImage(image);
            if status == 0 {
                Ok(())
            } else {
                Err(format!("Could not save PNG (GDI+ status {status})"))
            }
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old_bitmap);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Align {
    Left,
    Center,
    Right,
    Wrap,
}

macro_rules! png_assets {
    ($($name:literal),+ $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../assets/", $name, ".png")))),+]
    };
}

const PNG_ASSETS: &[(&str, &[u8])] = png_assets![
    "brand",
    "power_face_on",
    "power_face_off",
    "power_off",
    "leaf",
    "equalizer",
    "radio_on",
    "radio_off",
    "mic",
    "monitor",
    "gain_thumb",
];

struct Image {
    bitmap: *mut c_void,
    stream: NonNull<c_void>,
}

impl Image {
    fn from_png(bytes: &[u8]) -> Option<Self> {
        let stream =
            NonNull::new(unsafe { SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32) })?;
        let mut image = Self {
            bitmap: ptr::null_mut(),
            stream,
        };
        let status = unsafe { GdipLoadImageFromStream(stream.as_ptr(), &mut image.bitmap) };
        (status == 0 && !image.bitmap.is_null()).then_some(image)
    }
}

#[repr(C)]
struct UnknownTable {
    query_interface: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

impl Drop for Image {
    fn drop(&mut self) {
        unsafe {
            // GDI+ may read the stream again while drawing or disposing of the image.
            if !self.bitmap.is_null() {
                GdipDisposeImage(self.bitmap);
            }
            let stream = self.stream.as_ptr();
            let table = &**stream.cast::<*const UnknownTable>();
            (table.release)(stream);
        }
    }
}

pub(super) struct Painter {
    token: usize,
    images: HashMap<&'static str, Image>,
    fonts: HashMap<(i32, bool), HFONT>,
    pub dc: HDC,
    pub scale: f64,
}
impl Painter {
    pub fn new() -> Self {
        let mut p = Self {
            token: 0,
            images: HashMap::new(),
            fonts: HashMap::new(),
            dc: 0,
            scale: 1.0,
        };
        let data = GdiPlusStartupInput {
            version: 1,
            callback: 0,
            suppress_background: 0,
            suppress_external: 0,
        };
        unsafe {
            if GdiplusStartup(&mut p.token, &data, ptr::null_mut()) != 0 {
                p.token = 0;
            }
        }
        if p.token != 0 {
            p.images.extend(
                PNG_ASSETS
                    .iter()
                    .filter_map(|&(name, bytes)| Image::from_png(bytes).map(|image| (name, image))),
            );
        }
        p
    }

    pub fn verify_images(&self) -> Result<(), String> {
        for &(name, _) in PNG_ASSETS {
            if !self.images.contains_key(name) {
                return Err(format!("Could not load embedded image {name}.png"));
            }
        }
        Ok(())
    }

    pub fn fill(&self, r: Rect, color: COLORREF) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        unsafe {
            let brush = CreateSolidBrush(color);
            FillRect(self.dc, &r.pixels(self.scale), brush);
            DeleteObject(brush);
        }
    }

    pub fn frame(&self, r: Rect, color: COLORREF) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        unsafe {
            let brush = CreateSolidBrush(color);
            FrameRect(self.dc, &r.pixels(self.scale), brush);
            DeleteObject(brush);
        }
    }

    pub fn box_frame(&self, r: Rect, color: COLORREF, border: COLORREF) {
        self.fill(r, color);
        self.frame(r, border);
    }

    pub fn focus(&self, r: Rect) {
        unsafe {
            DrawFocusRect(self.dc, &r.pixels(self.scale));
        }
    }

    pub fn gear(&self, r: Rect, color: COLORREF) {
        if self.token == 0 {
            return;
        }
        let r = r.pixels(self.scale);
        let center_x = (r.left + r.right) as f32 / 2.0;
        let center_y = (r.top + r.bottom) as f32 / 2.0;
        let radius = (r.right - r.left).min(r.bottom - r.top) as f32 * 0.34;
        let hole = radius * 0.37;
        let points: [PointF; 32] = std::array::from_fn(|i| {
            let angle = (i as f64 - 1.5) * std::f64::consts::PI / 16.0;
            let edge = if matches!(i % 4, 1 | 2) {
                radius
            } else {
                radius * 0.76
            };
            let (sin, cos) = angle.sin_cos();
            PointF {
                x: center_x + edge * cos as f32,
                y: center_y + edge * sin as f32,
            }
        });
        let [red, green, blue, _] = color.to_le_bytes();
        let argb = u32::from_be_bytes([255, red, green, blue]);
        unsafe {
            let mut graphics = ptr::null_mut();
            let mut path = ptr::null_mut();
            let mut brush = ptr::null_mut();
            // Alternate fill leaves the center open. Keep the teeth on fractional pixels
            // until GDI+ smooths the outline at the window's current scale.
            if GdipCreatePath(FILL_MODE_ALTERNATE, &mut path) == 0
                && GdipAddPathPolygon(path, points.as_ptr(), points.len() as i32) == 0
                && GdipAddPathEllipse(
                    path,
                    center_x - hole,
                    center_y - hole,
                    hole * 2.0,
                    hole * 2.0,
                ) == 0
                && GdipCreateSolidFill(argb, &mut brush) == 0
                && GdipCreateFromHDC(self.dc, &mut graphics) == 0
                && GdipSetSmoothingMode(graphics, SMOOTHING_MODE_ANTIALIAS) == 0
            {
                GdipFillPath(graphics, brush, path);
            }
            if !graphics.is_null() {
                GdipDeleteGraphics(graphics);
            }
            if !brush.is_null() {
                GdipDeleteBrush(brush);
            }
            if !path.is_null() {
                GdipDeletePath(path);
            }
        }
    }

    pub fn round(&self, r: Rect, color: COLORREF, radius: i32) {
        if r.w <= 0 || r.h <= 0 {
            return;
        }
        if r.w < 2 * radius || r.h < 2 * radius {
            self.fill(r, color);
            return;
        }
        unsafe {
            let brush = CreateSolidBrush(color);
            let prev = SelectObject(self.dc, brush);
            let prevpen = SelectObject(self.dc, GetStockObject(NULL_PEN));
            let rect = r.pixels(self.scale);
            let size = (self.scale * (radius * 2) as f64).round() as i32;
            RoundRect(
                self.dc,
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                size,
                size,
            );
            SelectObject(self.dc, prevpen);
            SelectObject(self.dc, prev);
            DeleteObject(brush);
        }
    }

    fn font(&mut self, size: i32, bold: bool) -> HFONT {
        let px = (size as f64 * self.scale).round() as i32;
        *self.fonts.entry((px, bold)).or_insert_with(|| unsafe {
            CreateFontW(
                -px,
                0,
                0,
                0,
                if bold { 700 } else { 400 },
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
        })
    }

    pub fn text(
        &mut self,
        r: Rect,
        text: &str,
        size: i32,
        bold: bool,
        color: COLORREF,
        align: Align,
    ) {
        let font = self.font(size, bold);
        let mut rect = r.pixels(self.scale);
        let s = wide(text);
        let flags = match align {
            Align::Left => DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            Align::Center => DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            Align::Right => DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            Align::Wrap => DT_LEFT | DT_TOP | DT_WORDBREAK | DT_EDITCONTROL,
        } | DT_NOPREFIX;
        unsafe {
            let old = SelectObject(self.dc, font);
            let old_mode = SetBkMode(self.dc, TRANSPARENT as i32);
            let old_color = SetTextColor(self.dc, color);
            DrawTextW(self.dc, s.as_ptr(), (s.len() - 1) as i32, &mut rect, flags);
            SetTextColor(self.dc, old_color);
            SetBkMode(self.dc, old_mode);
            SelectObject(self.dc, old);
        }
    }

    pub fn icon(&self, r: Rect, key: &str) -> bool {
        let Some(image) = self.images.get(key) else {
            return false;
        };
        unsafe {
            let mut graphics = ptr::null_mut();
            if GdipCreateFromHDC(self.dc, &mut graphics) != 0 {
                return false;
            }
            let r = r.pixels(self.scale);
            let status = GdipDrawImageRectI(
                graphics,
                image.bitmap,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
            );
            GdipDeleteGraphics(graphics);
            status == 0
        }
    }

    pub fn line(&self, x: i32, y: i32, to_x: i32, to_y: i32, color: COLORREF) {
        unsafe {
            let pen = CreatePen(PS_SOLID, 1, color);
            let old = SelectObject(self.dc, pen);
            MoveToEx(
                self.dc,
                (x as f64 * self.scale).round() as i32,
                (y as f64 * self.scale).round() as i32,
                ptr::null_mut(),
            );
            LineTo(
                self.dc,
                (to_x as f64 * self.scale).round() as i32,
                (to_y as f64 * self.scale).round() as i32,
            );
            SelectObject(self.dc, old);
            DeleteObject(pen);
        }
    }

    pub fn circle(&self, r: Rect, c: COLORREF) {
        self.round(r, c, r.w.min(r.h) / 2);
    }
}
impl Drop for Painter {
    fn drop(&mut self) {
        self.images.clear();
        unsafe {
            for (_, font) in self.fonts.drain() {
                DeleteObject(font);
            }
            if self.token != 0 {
                GdiplusShutdown(self.token);
            }
        }
    }
}

#[repr(C)]
struct PointF {
    x: f32,
    y: f32,
}

const FILL_MODE_ALTERNATE: i32 = 0;
const SMOOTHING_MODE_ANTIALIAS: i32 = 4;

#[repr(C)]
struct GdiPlusStartupInput {
    version: u32,
    callback: usize,
    suppress_background: i32,
    suppress_external: i32,
}
#[link(name = "shlwapi")]
extern "system" {
    fn SHCreateMemStream(bytes: *const u8, length: u32) -> *mut c_void;
}

#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiPlusStartupInput,
        output: *mut c_void,
    ) -> i32;
    fn GdiplusShutdown(token: usize);
    fn GdipLoadImageFromStream(stream: *mut c_void, image: *mut *mut c_void) -> i32;
    fn GdipDisposeImage(image: *mut c_void) -> i32;
    fn GdipCreateFromHDC(dc: HDC, graphics: *mut *mut c_void) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    fn GdipSetSmoothingMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipCreatePath(fill_mode: i32, path: *mut *mut c_void) -> i32;
    fn GdipDeletePath(path: *mut c_void) -> i32;
    fn GdipAddPathPolygon(path: *mut c_void, points: *const PointF, count: i32) -> i32;
    fn GdipAddPathEllipse(path: *mut c_void, x: f32, y: f32, w: f32, h: f32) -> i32;
    fn GdipCreateSolidFill(argb: u32, brush: *mut *mut c_void) -> i32;
    fn GdipDeleteBrush(brush: *mut c_void) -> i32;
    fn GdipFillPath(graphics: *mut c_void, brush: *mut c_void, path: *mut c_void) -> i32;
    fn GdipDrawImageRectI(
        graphics: *mut c_void,
        image: *mut c_void,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    ) -> i32;
    fn GdipCreateBitmapFromHBITMAP(
        bitmap: HBITMAP,
        palette: HPALETTE,
        image: *mut *mut c_void,
    ) -> i32;
    fn GdipSaveImageToFile(
        image: *mut c_void,
        filename: *const u16,
        clsid: *const GUID,
        parameters: *const c_void,
    ) -> i32;
}

pub(super) fn clear_rect() -> RECT {
    unsafe { mem::zeroed() }
}
