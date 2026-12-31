// Минимальная обёртка GDI+ (gdiplus.dll) для отрисовки аниме-артов PNG
// с кадрированием «cover» и мягким затемнением. GDI+ инициализируется один раз.

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::HDC;

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *mut c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut c_void) -> i32;
    fn GdipLoadImageFromFile(filename: *const u16, image: *mut *mut c_void) -> i32;
    fn GdipGetImageWidth(image: *mut c_void, width: *mut u32) -> i32;
    fn GdipGetImageHeight(image: *mut c_void, height: *mut u32) -> i32;
    fn GdipCreateFromHDC(hdc: *mut c_void, graphics: *mut *mut c_void) -> i32;
    fn GdipSetInterpolationMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipDrawImageRectRectI(
        graphics: *mut c_void,
        image: *mut c_void,
        dx: i32,
        dy: i32,
        dw: i32,
        dh: i32,
        sx: i32,
        sy: i32,
        sw: i32,
        sh: i32,
        unit: i32,
        attrs: *mut c_void,
        callback: *mut c_void,
        callback_data: *mut c_void,
    ) -> i32;
    fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> i32;
    fn GdipFillRectangleI(graphics: *mut c_void, brush: *mut c_void, x: i32, y: i32, w: i32, h: i32) -> i32;
    fn GdipDeleteBrush(brush: *mut c_void) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
}

// Токен GDI+ и кэш загруженных изображений (указатели GpImage как usize).
static TOKEN: OnceLock<usize> = OnceLock::new();
static IMAGES: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();

fn images() -> &'static Mutex<HashMap<String, usize>> {
    IMAGES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn init() -> bool {
    if let Some(t) = TOKEN.get() {
        return *t != 0;
    }
    let input = GdiplusStartupInput {
        gdiplus_version: 1,
        debug_event_callback: std::ptr::null_mut(),
        suppress_background_thread: 0,
        suppress_external_codecs: 0,
    };
    let mut token: usize = 0;
    let status = unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
    let _ = TOKEN.set(if status == 0 { token } else { 0 });
    status == 0
}

fn load_image(path: &str) -> Option<usize> {
    if !init() {
        return None;
    }
    if let Ok(map) = images().lock() {
        if let Some(ptr) = map.get(path) {
            return Some(*ptr);
        }
    }
    let wpath: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let mut image: *mut c_void = std::ptr::null_mut();
    let status = unsafe { GdipLoadImageFromFile(wpath.as_ptr(), &mut image) };
    if status != 0 || image.is_null() {
        return None;
    }
    if let Ok(mut map) = images().lock() {
        map.insert(path.to_string(), image as usize);
    }
    Some(image as usize)
}

fn fill_argb(graphics: *mut c_void, x: i32, y: i32, w: i32, h: i32, argb: u32) {
    let mut brush: *mut c_void = std::ptr::null_mut();
    unsafe {
        if GdipCreateSolidFill(argb, &mut brush) == 0 && !brush.is_null() {
            let _ = GdipFillRectangleI(graphics, brush, x, y, w, h);
            let _ = GdipDeleteBrush(brush);
        }
    }
}

/// Полупрозрачная заливка области (ARGB), используется для затемнения под модальными окнами.
pub fn overlay(hdc: HDC, r: RECT, argb: u32) -> bool {
    if !init() {
        return false;
    }
    unsafe {
        let mut graphics: *mut c_void = std::ptr::null_mut();
        if GdipCreateFromHDC(hdc.0, &mut graphics) != 0 || graphics.is_null() {
            return false;
        }
        fill_argb(graphics, r.left, r.top, r.right - r.left, r.bottom - r.top, argb);
        let _ = GdipDeleteGraphics(graphics);
        true
    }
}

/// Рисует изображение в прямоугольник `r` (режим cover) с мягким тёмным затемнением.
/// Возвращает true, если картинка успешно отрисована.
pub fn draw_cover(hdc: HDC, r: RECT, path: &str) -> bool {
    let Some(img_addr) = load_image(path) else {
        return false;
    };
    let image = img_addr as *mut c_void;
    let (mut iw, mut ih) = (0u32, 0u32);
    unsafe {
        if GdipGetImageWidth(image, &mut iw) != 0 || GdipGetImageHeight(image, &mut ih) != 0 {
            return false;
        }
    }
    if iw == 0 || ih == 0 {
        return false;
    }
    let dw = r.right - r.left;
    let dh = r.bottom - r.top;
    if dw <= 0 || dh <= 0 {
        return false;
    }
    let src_aspect = iw as f64 / ih as f64;
    let dst_aspect = dw as f64 / dh as f64;
    let (sx, sy, sw, sh) = if src_aspect > dst_aspect {
        let cw = ih as f64 * dst_aspect;
        (((iw as f64 - cw) / 2.0) as i32, 0i32, cw as i32, ih as i32)
    } else {
        let ch = iw as f64 / dst_aspect;
        (0i32, ((ih as f64 - ch) / 2.0) as i32, iw as i32, ch as i32)
    };
    unsafe {
        let mut graphics: *mut c_void = std::ptr::null_mut();
        if GdipCreateFromHDC(hdc.0, &mut graphics) != 0 || graphics.is_null() {
            return false;
        }
        let _ = GdipSetInterpolationMode(graphics, 7); // HighQualityBicubic
        let status = GdipDrawImageRectRectI(
            graphics,
            image,
            r.left,
            r.top,
            dw,
            dh,
            sx,
            sy,
            sw,
            sh,
            2, // UnitPixel
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        );
        if status == 0 {
            // Мягкое затемнение: общая дымка + плавное усиление к низу.
            fill_argb(graphics, r.left, r.top, dw, dh, 0x28090A16);
            let h1 = (dh as f64 * 0.48) as i32;
            fill_argb(graphics, r.left, r.top + dh - h1, dw, h1, 0x7A090A16);
            let h2 = (dh as f64 * 0.20) as i32;
            fill_argb(graphics, r.left, r.top + dh - h2, dw, h2, 0xA6090A16);
        }
        let _ = GdipDeleteGraphics(graphics);
        status == 0
    }
}
