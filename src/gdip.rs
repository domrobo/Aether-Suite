//! Safe, ergonomic RAII wrapper around Windows `gdiplus.dll` Flat API.
//! Provides pixel-identical rendering to C# `System.Drawing` (LinearGradientBrush with ColorBlend,
//! PathGradientBrush, GraphicsPath rounded arcs, ClearType/AntiAliasGridFit Segoe UI typography,
//! PNG/JPEG codecs, ColorMatrix alpha dimming, HBITMAP/HICON interop).

#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::rc::Rc;
use std::sync::Once;

use windows::core::GUID;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDIBits, GetDC, GetObjectW,
    ReleaseDC, SelectObject, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::System::Com::IStream;
use windows::Win32::UI::Shell::SHCreateMemStream;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};

pub type GpStatus = i32;
pub type ARGB = u32;

pub enum GpGraphics {}
pub enum GpImage {}
pub enum GpBitmap {}
pub enum GpPath {}
pub enum GpBrush {}
pub enum GpSolidFill {}
pub enum GpLineGradient {}
pub enum GpPathGradient {}
pub enum GpPen {}
pub enum GpFontFamily {}
pub enum GpFont {}
pub enum GpStringFormat {}
pub enum GpImageAttributes {}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

impl PointF {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }
    pub fn from_rect(r: RectI) -> Self {
        Self {
            x: r.x as f32,
            y: r.y as f32,
            width: r.width as f32,
            height: r.height as f32,
        }
    }
    pub fn right(&self) -> f32 {
        self.x + self.width
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PointI {
    pub x: i32,
    pub y: i32,
}

impl PointI {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RectI {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl RectI {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self { x, y, width, height }
    }
    pub const fn empty() -> Self {
        Self { x: 0, y: 0, width: 0, height: 0 }
    }
    pub fn is_empty(&self) -> bool {
        self.width <= 0 || self.height <= 0
    }
    pub fn left(&self) -> i32 {
        self.x
    }
    pub fn top(&self) -> i32 {
        self.y
    }
    pub fn right(&self) -> i32 {
        self.x + self.width
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }
    pub fn contains(&self, px: i32, py: i32) -> bool {
        !self.is_empty() && px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
    pub fn contains_pt(&self, pt: PointI) -> bool {
        self.contains(pt.x, pt.y)
    }
    pub fn intersects(&self, other: &RectI) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Color(pub ARGB);

impl Color {
    pub const TRANSPARENT: Color = Color(0x0000_0000);
    pub const WHITE: Color = Color(0xFFFF_FFFF);
    pub const BLACK: Color = Color(0xFF00_0000);

    pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> Self {
        Self(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::argb(255, r, g, b)
    }
    pub const fn a(self) -> u8 {
        ((self.0 >> 24) & 0xFF) as u8
    }
    pub const fn r(self) -> u8 {
        ((self.0 >> 16) & 0xFF) as u8
    }
    pub const fn g(self) -> u8 {
        ((self.0 >> 8) & 0xFF) as u8
    }
    pub const fn b(self) -> u8 {
        (self.0 & 0xFF) as u8
    }
}

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *const c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

#[repr(C)]
struct BitmapData {
    width: u32,
    height: u32,
    stride: i32,
    pixel_format: i32,
    scan0: *mut c_void,
    reserved: usize,
}

#[repr(C)]
pub struct ColorMatrix {
    pub m: [[f32; 5]; 5],
}

impl ColorMatrix {
    pub fn identity_with_alpha(alpha: f32) -> Self {
        let mut m = [[0.0f32; 5]; 5];
        m[0][0] = 1.0;
        m[1][1] = 1.0;
        m[2][2] = 1.0;
        m[3][3] = alpha;
        m[4][4] = 1.0;
        Self { m }
    }
}

pub const PIXEL_FORMAT_24BPP_RGB: i32 = 0x0002_1808;
pub const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;
pub const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;

pub const COMPOSITING_SOURCE_OVER: i32 = 0;
pub const COMPOSITING_SOURCE_COPY: i32 = 1;

pub const SMOOTHING_HIGH_QUALITY: i32 = 2;
pub const SMOOTHING_ANTI_ALIAS: i32 = 4;

pub const INTERPOLATION_HIGH_QUALITY_BICUBIC: i32 = 7;

pub const TEXT_HINT_ANTI_ALIAS_GRID_FIT: i32 = 3;

pub const UNIT_PIXEL: i32 = 2;
pub const UNIT_POINT: i32 = 3;

pub const WRAP_MODE_TILE_FLIP_XY: i32 = 3;

pub const COMBINE_MODE_REPLACE: i32 = 0;
pub const COMBINE_MODE_INTERSECT: i32 = 1;

pub const STRING_ALIGN_NEAR: i32 = 0;
pub const STRING_ALIGN_CENTER: i32 = 1;
pub const STRING_ALIGN_FAR: i32 = 2;

pub const STRING_TRIMMING_NONE: i32 = 0;
pub const STRING_TRIMMING_ELLIPSIS_CHARACTER: i32 = 3;

pub const STRING_FORMAT_NO_WRAP: i32 = 0x0000_1000;

pub const LINE_CAP_ROUND: i32 = 2;

const IMAGE_LOCK_MODE_READ: u32 = 0x0001;
const IMAGE_LOCK_MODE_WRITE: u32 = 0x0002;

const CLSID_PNG_ENCODER: GUID = GUID::from_u128(0x557cf406_1a04_11d3_9a73_0000f81ef32e);
const CLSID_JPEG_ENCODER: GUID = GUID::from_u128(0x557cf401_1a04_11d3_9a73_0000f81ef32e);
const FRAME_DIMENSION_TIME: GUID = GUID::from_u128(0x6aedbd6d_3fb5_418a_83a6_7f45229dc872);

#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiplusStartupInput,
        output: *mut c_void,
    ) -> GpStatus;

    // Bitmap / Image
    fn GdipCreateBitmapFromScan0(
        width: i32,
        height: i32,
        stride: i32,
        format: i32,
        scan0: *mut u8,
        bitmap: *mut *mut GpBitmap,
    ) -> GpStatus;
    fn GdipCreateBitmapFromStream(stream: *mut c_void, bitmap: *mut *mut GpBitmap) -> GpStatus;
    fn GdipCreateBitmapFromFile(filename: *const u16, bitmap: *mut *mut GpBitmap) -> GpStatus;
    fn GdipCloneBitmapAreaI(
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        format: i32,
        src_bitmap: *mut GpBitmap,
        dst_bitmap: *mut *mut GpBitmap,
    ) -> GpStatus;
    fn GdipDisposeImage(image: *mut GpImage) -> GpStatus;
    fn GdipGetImageWidth(image: *mut GpImage, width: *mut u32) -> GpStatus;
    fn GdipGetImageHeight(image: *mut GpImage, height: *mut u32) -> GpStatus;
    fn GdipImageGetFrameCount(
        image: *mut GpImage,
        dimension_id: *const GUID,
        count: *mut u32,
    ) -> GpStatus;
    fn GdipImageSelectActiveFrame(
        image: *mut GpImage,
        dimension_id: *const GUID,
        frame_index: u32,
    ) -> GpStatus;
    fn GdipBitmapGetPixel(bitmap: *mut GpBitmap, x: i32, y: i32, color: *mut ARGB) -> GpStatus;
    fn GdipBitmapLockBits(
        bitmap: *mut GpBitmap,
        rect: *const RectI,
        flags: u32,
        format: i32,
        locked_bitmap_data: *mut BitmapData,
    ) -> GpStatus;
    fn GdipBitmapUnlockBits(bitmap: *mut GpBitmap, locked_bitmap_data: *mut BitmapData) -> GpStatus;
    fn GdipCreateHBITMAPFromBitmap(
        bitmap: *mut GpBitmap,
        hbm_return: *mut HBITMAP,
        background: ARGB,
    ) -> GpStatus;
    fn GdipCreateBitmapFromHBITMAP(
        hbm: HBITMAP,
        hpal: *mut c_void,
        bitmap: *mut *mut GpBitmap,
    ) -> GpStatus;
    fn GdipCreateHICONFromBitmap(bitmap: *mut GpBitmap, hbm_return: *mut HICON) -> GpStatus;
    fn GdipSaveImageToFile(
        image: *mut GpImage,
        filename: *const u16,
        clsid_encoder: *const GUID,
        encoder_params: *const c_void,
    ) -> GpStatus;

    // Graphics
    fn GdipGetImageGraphicsContext(image: *mut GpImage, graphics: *mut *mut GpGraphics) -> GpStatus;
    fn GdipDeleteGraphics(graphics: *mut GpGraphics) -> GpStatus;
    fn GdipGraphicsClear(graphics: *mut GpGraphics, color: ARGB) -> GpStatus;
    fn GdipSetCompositingMode(graphics: *mut GpGraphics, mode: i32) -> GpStatus;
    fn GdipSetSmoothingMode(graphics: *mut GpGraphics, mode: i32) -> GpStatus;
    fn GdipSetInterpolationMode(graphics: *mut GpGraphics, mode: i32) -> GpStatus;
    fn GdipSetTextRenderingHint(graphics: *mut GpGraphics, mode: i32) -> GpStatus;
    fn GdipSaveGraphics(graphics: *mut GpGraphics, state: *mut u32) -> GpStatus;
    fn GdipRestoreGraphics(graphics: *mut GpGraphics, state: u32) -> GpStatus;
    fn GdipSetClipPath(graphics: *mut GpGraphics, path: *mut GpPath, combine_mode: i32) -> GpStatus;
    fn GdipSetClipRect(
        graphics: *mut GpGraphics,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        combine_mode: i32,
    ) -> GpStatus;
    fn GdipResetClip(graphics: *mut GpGraphics) -> GpStatus;

    // Path
    fn GdipCreatePath(brush_mode: i32, path: *mut *mut GpPath) -> GpStatus;
    fn GdipDeletePath(path: *mut GpPath) -> GpStatus;
    fn GdipAddPathArc(
        path: *mut GpPath,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        start_angle: f32,
        sweep_angle: f32,
    ) -> GpStatus;
    fn GdipAddPathEllipse(
        path: *mut GpPath,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> GpStatus;
    fn GdipClosePathFigure(path: *mut GpPath) -> GpStatus;

    // Brushes & Pens
    fn GdipCreateSolidFill(color: ARGB, brush: *mut *mut GpSolidFill) -> GpStatus;
    fn GdipCreateLineBrush(
        point1: *const PointF,
        point2: *const PointF,
        color1: ARGB,
        color2: ARGB,
        wrap_mode: i32,
        line_gradient: *mut *mut GpLineGradient,
    ) -> GpStatus;
    fn GdipSetLinePresetBlend(
        brush: *mut GpLineGradient,
        blend: *const ARGB,
        positions: *const f32,
        count: i32,
    ) -> GpStatus;
    fn GdipCreatePathGradientFromPath(
        path: *mut GpPath,
        poly_gradient: *mut *mut GpPathGradient,
    ) -> GpStatus;
    fn GdipSetPathGradientCenterColor(brush: *mut GpPathGradient, colors: ARGB) -> GpStatus;
    fn GdipSetPathGradientSurroundColorsWithCount(
        brush: *mut GpPathGradient,
        color: *const ARGB,
        count: *mut i32,
    ) -> GpStatus;
    fn GdipDeleteBrush(brush: *mut GpBrush) -> GpStatus;

    fn GdipCreatePen1(color: ARGB, width: f32, unit: i32, pen: *mut *mut GpPen) -> GpStatus;
    fn GdipCreatePen2(brush: *mut GpBrush, width: f32, unit: i32, pen: *mut *mut GpPen) -> GpStatus;
    fn GdipSetPenStartCap(pen: *mut GpPen, start_cap: i32) -> GpStatus;
    fn GdipSetPenEndCap(pen: *mut GpPen, end_cap: i32) -> GpStatus;
    fn GdipDeletePen(pen: *mut GpPen) -> GpStatus;

    // Drawing
    fn GdipFillRectangleI(
        graphics: *mut GpGraphics,
        brush: *mut GpBrush,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> GpStatus;
    fn GdipFillRectangle(
        graphics: *mut GpGraphics,
        brush: *mut GpBrush,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> GpStatus;
    fn GdipFillPath(graphics: *mut GpGraphics, brush: *mut GpBrush, path: *mut GpPath) -> GpStatus;
    fn GdipDrawPath(graphics: *mut GpGraphics, pen: *mut GpPen, path: *mut GpPath) -> GpStatus;
    fn GdipFillEllipse(
        graphics: *mut GpGraphics,
        brush: *mut GpBrush,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> GpStatus;
    fn GdipDrawEllipse(
        graphics: *mut GpGraphics,
        pen: *mut GpPen,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> GpStatus;
    fn GdipFillPolygon(
        graphics: *mut GpGraphics,
        brush: *mut GpBrush,
        points: *const PointF,
        count: i32,
        fill_mode: i32,
    ) -> GpStatus;
    fn GdipDrawLine(
        graphics: *mut GpGraphics,
        pen: *mut GpPen,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    ) -> GpStatus;
    fn GdipDrawArc(
        graphics: *mut GpGraphics,
        pen: *mut GpPen,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        start_angle: f32,
        sweep_angle: f32,
    ) -> GpStatus;
    fn GdipDrawImageRectI(
        graphics: *mut GpGraphics,
        image: *mut GpImage,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> GpStatus;
    fn GdipDrawImageRectRectI(
        graphics: *mut GpGraphics,
        image: *mut GpImage,
        dstx: i32,
        dsty: i32,
        dstwidth: i32,
        dstheight: i32,
        srcx: i32,
        srcy: i32,
        srcwidth: i32,
        srcheight: i32,
        src_unit: i32,
        image_attributes: *mut GpImageAttributes,
        callback: *const c_void,
        callback_data: *const c_void,
    ) -> GpStatus;

    // ImageAttributes
    fn GdipCreateImageAttributes(imageattr: *mut *mut GpImageAttributes) -> GpStatus;
    fn GdipDisposeImageAttributes(imageattr: *mut GpImageAttributes) -> GpStatus;
    fn GdipSetImageAttributesColorMatrix(
        imageattr: *mut GpImageAttributes,
        colortype: i32,
        enable_flag: i32,
        color_matrix: *const ColorMatrix,
        gray_matrix: *const ColorMatrix,
        flags: i32,
    ) -> GpStatus;

    // Fonts & Text
    fn GdipCreateFontFamilyFromName(
        name: *const u16,
        font_collection: *mut c_void,
        font_family: *mut *mut GpFontFamily,
    ) -> GpStatus;
    fn GdipDeleteFontFamily(native_family: *mut GpFontFamily) -> GpStatus;
    fn GdipCreateFont(
        font_family: *mut GpFontFamily,
        em_size: f32,
        style: i32,
        unit: i32,
        font: *mut *mut GpFont,
    ) -> GpStatus;
    fn GdipDeleteFont(font: *mut GpFont) -> GpStatus;
    fn GdipCreateStringFormat(
        format_attributes: i32,
        language: u16,
        format: *mut *mut GpStringFormat,
    ) -> GpStatus;
    fn GdipDeleteStringFormat(format: *mut GpStringFormat) -> GpStatus;
    fn GdipSetStringFormatAlign(format: *mut GpStringFormat, align: i32) -> GpStatus;
    fn GdipSetStringFormatLineAlign(format: *mut GpStringFormat, align: i32) -> GpStatus;
    fn GdipSetStringFormatTrimming(format: *mut GpStringFormat, trimming: i32) -> GpStatus;
    fn GdipDrawString(
        graphics: *mut GpGraphics,
        string: *const u16,
        length: i32,
        font: *mut GpFont,
        layout_rect: *const RectF,
        string_format: *mut GpStringFormat,
        brush: *mut GpBrush,
    ) -> GpStatus;
    fn GdipMeasureString(
        graphics: *mut GpGraphics,
        string: *const u16,
        length: i32,
        font: *mut GpFont,
        layout_rect: *const RectF,
        string_format: *mut GpStringFormat,
        bounding_box: *mut RectF,
        codepoints_fitted: *mut i32,
        lines_filled: *mut i32,
    ) -> GpStatus;
}

static GDIP_INIT: Once = Once::new();

pub fn ensure_init() {
    GDIP_INIT.call_once(|| unsafe {
        let mut token: usize = 0;
        let input = GdiplusStartupInput {
            gdiplus_version: 1,
            debug_event_callback: null(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        let _ = GdiplusStartup(&mut token, &input, null_mut());
    });
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

static NEXT_BITMAP_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

#[inline]
fn next_bitmap_id() -> u64 {
    NEXT_BITMAP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

pub struct Bitmap {
    ptr: *mut GpBitmap,
    width: i32,
    height: i32,
    id: std::sync::atomic::AtomicU64,
}

unsafe impl Send for Bitmap {}

impl Bitmap {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        Self::new_with_format(width, height, PIXEL_FORMAT_32BPP_PARGB)
    }

    pub fn new_argb(width: i32, height: i32) -> Option<Self> {
        Self::new_with_format(width, height, PIXEL_FORMAT_32BPP_ARGB)
    }

    pub fn new_rgb24(width: i32, height: i32) -> Option<Self> {
        Self::new_with_format(width, height, PIXEL_FORMAT_24BPP_RGB)
    }

    pub fn new_with_format(width: i32, height: i32, format: i32) -> Option<Self> {
        ensure_init();
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let mut ptr: *mut GpBitmap = null_mut();
            if GdipCreateBitmapFromScan0(width, height, 0, format, null_mut(), &mut ptr) == 0
                && !ptr.is_null()
            {
                Some(Self {
                    ptr,
                    width,
                    height,
                    id: std::sync::atomic::AtomicU64::new(next_bitmap_id()),
                })
            } else {
                None
            }
        }
    }

    pub fn from_pargb_slice(width: i32, height: i32, pixels: &[u32]) -> Option<Self> {
        if width <= 0 || height <= 0 || pixels.len() < (width * height) as usize {
            return None;
        }
        let bmp = Self::new_with_format(width, height, PIXEL_FORMAT_32BPP_PARGB)?;
        let rect = RectI::new(0, 0, width, height);
        let mut bd = BitmapData {
            width: 0,
            height: 0,
            stride: 0,
            pixel_format: 0,
            scan0: null_mut(),
            reserved: 0,
        };
        unsafe {
            if GdipBitmapLockBits(
                bmp.ptr,
                &rect,
                IMAGE_LOCK_MODE_WRITE,
                PIXEL_FORMAT_32BPP_PARGB,
                &mut bd,
            ) == 0
            {
                if !bd.scan0.is_null() {
                    for row in 0..(height as usize) {
                        let dst_row = (bd.scan0 as *mut u8)
                            .offset((row as isize) * (bd.stride as isize))
                            as *mut u32;
                        let src_row = pixels.as_ptr().add(row * (width as usize));
                        std::ptr::copy_nonoverlapping(src_row, dst_row, width as usize);
                    }
                }
                let _ = GdipBitmapUnlockBits(bmp.ptr, &mut bd);
                Some(bmp)
            } else {
                None
            }
        }
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        Self::from_bytes_scaled(bytes, 0).map(|(bmp, _, _)| bmp)
    }

    /// Decodes an image from memory into a standalone 32bpp ARGB `Bitmap`, optionally downscaling
    /// directly onto a bounded `max_dim` canvas (`max_dim <= 0` keeps full resolution).
    /// Returns `(bitmap, original_width, original_height)` so previews can show true dimensions
    /// without allocating 50–130 MB full-resolution 4K/8K buffers in RAM.
    pub fn from_bytes_scaled(bytes: &[u8], max_dim: i32) -> Option<(Self, i32, i32)> {
        ensure_init();
        if bytes.is_empty() {
            return None;
        }
        unsafe {
            let stream: IStream = SHCreateMemStream(Some(bytes))?;
            let raw_stream: *mut c_void = std::mem::transmute_copy(&stream);
            let mut src: *mut GpBitmap = null_mut();
            if GdipCreateBitmapFromStream(raw_stream, &mut src) != 0 || src.is_null() {
                return None;
            }
            let mut w: u32 = 0;
            let mut h: u32 = 0;
            let _ = GdipGetImageWidth(src as *mut GpImage, &mut w);
            let _ = GdipGetImageHeight(src as *mut GpImage, &mut h);
            if w == 0 || h == 0 {
                let _ = GdipDisposeImage(src as *mut GpImage);
                return None;
            }
            // For animated GIFs (e.g. Wallpaper Engine `preview.gif`), frame 0 is often a solid
            // black fade-in intro; pick the midpoint frame so we decode the actual active scene.
            let mut frame_count: u32 = 0;
            if GdipImageGetFrameCount(
                src as *mut GpImage,
                &FRAME_DIMENSION_TIME,
                &mut frame_count,
            ) == 0
                && frame_count > 1
            {
                let _ = GdipImageSelectActiveFrame(
                    src as *mut GpImage,
                    &FRAME_DIMENSION_TIME,
                    frame_count / 2,
                );
            }
            let orig_w = w as i32;
            let orig_h = h as i32;
            let (dst_w, dst_h) = if max_dim > 0 && (orig_w > max_dim || orig_h > max_dim) {
                let sc = (max_dim as f64) / (orig_w.max(orig_h) as f64);
                (
                    ((orig_w as f64) * sc).round().max(1.0) as i32,
                    ((orig_h as f64) * sc).round().max(1.0) as i32,
                )
            } else {
                (orig_w, orig_h)
            };
            // Render onto a fresh 32bpp ARGB bitmap so indexed GIFs, 24bpp BMP/JPG, and PNGs
            // all decode with valid alpha channels into a standalone buffer independent of IStream.
            if let Some(dst) = Self::new_argb(dst_w, dst_h) {
                if let Some(g) = Graphics::from_bitmap(&dst) {
                    let _ = GdipGraphicsClear(g.ptr, 0);
                    let _ = GdipSetInterpolationMode(g.ptr, INTERPOLATION_HIGH_QUALITY_BICUBIC);
                    let _ = GdipDrawImageRectI(g.ptr, src as *mut GpImage, 0, 0, dst_w, dst_h);
                }
                let _ = GdipDisposeImage(src as *mut GpImage);
                drop(stream);
                return Some((dst, orig_w, orig_h));
            }
            let _ = GdipDisposeImage(src as *mut GpImage);
            drop(stream);
            None
        }
    }

    pub fn from_file(path: &Path) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        Self::from_bytes(&bytes)
    }

    /// Loads an image file downscaled to at most `max_dim` px (skipping huge > 24 MiB files so
    /// callers can fall back to Windows Shell thumbnails without spiking RAM).
    pub fn from_file_scaled(path: &Path, max_dim: i32) -> Option<(Self, i32, i32)> {
        let len = std::fs::metadata(path).ok()?.len();
        if len == 0 || len > 24 * 1024 * 1024 {
            return None;
        }
        let bytes = std::fs::read(path).ok()?;
        Self::from_bytes_scaled(&bytes, max_dim)
    }

    /// Creates a GDI+ `Bitmap` copy from a Win32 `HBITMAP` (e.g. `CF_BITMAP` clipboard screenshot).
    pub fn from_hbitmap(hbmp: HBITMAP) -> Option<Self> {
        ensure_init();
        if hbmp.is_invalid() {
            return None;
        }
        unsafe {
            let mut ptr: *mut GpBitmap = null_mut();
            if GdipCreateBitmapFromHBITMAP(hbmp, null_mut(), &mut ptr) == 0 && !ptr.is_null() {
                let mut w: u32 = 0;
                let mut h: u32 = 0;
                let _ = GdipGetImageWidth(ptr as *mut GpImage, &mut w);
                let _ = GdipGetImageHeight(ptr as *mut GpImage, &mut h);
                if w > 0 && h > 0 {
                    Some(Self {
                        ptr,
                        width: w as i32,
                        height: h as i32,
                        id: std::sync::atomic::AtomicU64::new(next_bitmap_id()),
                    })
                } else {
                    let _ = GdipDisposeImage(ptr as *mut GpImage);
                    None
                }
            } else {
                None
            }
        }
    }

    /// Converts a Win32 `HICON` to a 32-bit ARGB GDI+ `Bitmap` while preserving full 8-bit alpha!
    pub fn from_hicon(hicon: HICON) -> Option<Self> {
        ensure_init();
        if hicon.is_invalid() {
            return None;
        }
        unsafe {
            let mut ii = ICONINFO::default();
            if GetIconInfo(hicon, &mut ii).is_err() {
                return None;
            }

            let result = (|| -> Option<Self> {
                let hbm_target = if !ii.hbmColor.is_invalid() {
                    ii.hbmColor
                } else {
                    ii.hbmMask
                };
                if hbm_target.is_invalid() {
                    return None;
                }

                let mut bm = BITMAP::default();
                if GetObjectW(
                    HGDIOBJ(hbm_target.0),
                    std::mem::size_of::<BITMAP>() as i32,
                    Some(&mut bm as *mut _ as *mut c_void),
                ) == 0
                {
                    return None;
                }
                let w = bm.bmWidth;
                let h = if ii.hbmColor.is_invalid() {
                    bm.bmHeight / 2
                } else {
                    bm.bmHeight
                };
                if w <= 0 || h <= 0 {
                    return None;
                }

                let hdc = GetDC(HWND::default());
                let mut bmi = BITMAPINFO::default();
                bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
                bmi.bmiHeader.biWidth = w;
                bmi.bmiHeader.biHeight = -h; // top-down
                bmi.bmiHeader.biPlanes = 1;
                bmi.bmiHeader.biBitCount = 32;
                bmi.bmiHeader.biCompression = BI_RGB.0;

                let mut pixels = vec![0u32; (w * h) as usize];
                let mut has_alpha = false;

                if !ii.hbmColor.is_invalid() {
                    let lines = GetDIBits(
                        hdc,
                        ii.hbmColor,
                        0,
                        h as u32,
                        Some(pixels.as_mut_ptr() as *mut c_void),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    );
                    if lines == 0 {
                        ReleaseDC(HWND::default(), hdc);
                        return None;
                    }
                    has_alpha = pixels.iter().any(|&px| (px >> 24) != 0);
                }

                if !has_alpha && !ii.hbmMask.is_invalid() {
                    let mut mask_px = vec![0u32; (w * h) as usize];
                    let _ = GetDIBits(
                        hdc,
                        ii.hbmMask,
                        0,
                        h as u32,
                        Some(mask_px.as_mut_ptr() as *mut c_void),
                        &mut bmi,
                        DIB_RGB_COLORS,
                    );
                    for i in 0..pixels.len() {
                        let mask_white = (mask_px[i] & 0x00FF_FFFF) != 0;
                        if mask_white {
                            pixels[i] = 0x0000_0000;
                        } else {
                            pixels[i] |= 0xFF00_0000;
                        }
                    }
                }
                ReleaseDC(HWND::default(), hdc);

                let bmp = Bitmap::new_argb(w, h)?;
                let rect = RectI::new(0, 0, w, h);
                let mut bd = BitmapData {
                    width: 0,
                    height: 0,
                    stride: 0,
                    pixel_format: 0,
                    scan0: null_mut(),
                    reserved: 0,
                };
                if GdipBitmapLockBits(
                    bmp.ptr,
                    &rect,
                    IMAGE_LOCK_MODE_WRITE,
                    PIXEL_FORMAT_32BPP_ARGB,
                    &mut bd,
                ) == 0
                {
                    if !bd.scan0.is_null() {
                        for row in 0..(h as usize) {
                            let dst_row =
                                (bd.scan0 as *mut u8).offset((row as isize) * (bd.stride as isize))
                                    as *mut u32;
                            let src_row = pixels.as_ptr().add(row * (w as usize));
                            std::ptr::copy_nonoverlapping(src_row, dst_row, w as usize);
                        }
                    }
                    let _ = GdipBitmapUnlockBits(bmp.ptr, &mut bd);
                    Some(bmp)
                } else {
                    None
                }
            })();

            if !ii.hbmColor.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(ii.hbmColor.0));
            }
            if !ii.hbmMask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(ii.hbmMask.0));
            }
            result
        }
    }

    #[inline]
    pub fn cache_id(&self) -> u64 {
        self.id.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[inline]
    pub fn bump_cache_id(&self) {
        self.id
            .store(next_bitmap_id(), std::sync::atomic::Ordering::Relaxed);
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    pub fn as_image_ptr(&self) -> *mut GpImage {
        self.ptr as *mut GpImage
    }

    pub fn get_pixel(&self, x: i32, y: i32) -> Color {
        unsafe {
            let mut c: ARGB = 0;
            let _ = GdipBitmapGetPixel(self.ptr, x, y, &mut c);
            Color(c)
        }
    }

    /// Locks the bitmap in read-only `PIXEL_FORMAT_32BPP_PARGB` mode and invokes `f(scan0, stride)`
    /// without allocating an intermediate `Vec<u32>`.
    pub fn with_locked_pargb_read<R>(&self, f: impl FnOnce(*const c_void, i32) -> R) -> Option<R> {
        if self.ptr.is_null() || self.width <= 0 || self.height <= 0 {
            return None;
        }
        let rect = RectI::new(0, 0, self.width, self.height);
        let mut bd = BitmapData {
            width: 0,
            height: 0,
            stride: 0,
            pixel_format: 0,
            scan0: null_mut(),
            reserved: 0,
        };
        unsafe {
            if GdipBitmapLockBits(
                self.ptr,
                &rect,
                IMAGE_LOCK_MODE_READ,
                PIXEL_FORMAT_32BPP_PARGB,
                &mut bd,
            ) == 0
            {
                let res = if !bd.scan0.is_null() {
                    Some(f(bd.scan0, bd.stride))
                } else {
                    None
                };
                let _ = GdipBitmapUnlockBits(self.ptr, &mut bd);
                res
            } else {
                None
            }
        }
    }

    /// Extracts the bitmap's pixels as premultiplied 32bpp BGRA (`PIXEL_FORMAT_32BPP_PARGB`)
    /// suitable for instant `memcpy` into a `LayeredSurface`.
    pub fn copy_pargb_pixels(&self) -> Option<Vec<u32>> {
        if self.ptr.is_null() || self.width <= 0 || self.height <= 0 {
            return None;
        }
        let w = self.width as usize;
        let h = self.height as usize;
        let mut out = vec![0u32; w * h];
        let rect = RectI::new(0, 0, self.width, self.height);
        let mut bd = BitmapData {
            width: 0,
            height: 0,
            stride: 0,
            pixel_format: 0,
            scan0: null_mut(),
            reserved: 0,
        };
        unsafe {
            if GdipBitmapLockBits(
                self.ptr,
                &rect,
                IMAGE_LOCK_MODE_READ,
                PIXEL_FORMAT_32BPP_PARGB,
                &mut bd,
            ) == 0
            {
                if !bd.scan0.is_null() {
                    for row in 0..h {
                        let src_row = (bd.scan0 as *const u8)
                            .offset((row as isize) * (bd.stride as isize))
                            as *const u32;
                        let dst_row = out.as_mut_ptr().add(row * w);
                        std::ptr::copy_nonoverlapping(src_row, dst_row, w);
                    }
                }
                let _ = GdipBitmapUnlockBits(self.ptr, &mut bd);
                Some(out)
            } else {
                None
            }
        }
    }

    pub fn to_hbitmap(&self) -> Option<HBITMAP> {
        unsafe {
            let mut hbm = HBITMAP::default();
            if GdipCreateHBITMAPFromBitmap(self.ptr, &mut hbm, 0) == 0 && !hbm.is_invalid() {
                Some(hbm)
            } else {
                None
            }
        }
    }

    pub fn to_hicon(&self) -> Option<HICON> {
        unsafe {
            let mut hic = HICON::default();
            if GdipCreateHICONFromBitmap(self.ptr, &mut hic) == 0 && !hic.is_invalid() {
                Some(hic)
            } else {
                None
            }
        }
    }

    pub fn save_png(&self, path: &Path) -> bool {
        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe { GdipSaveImageToFile(self.as_image_ptr(), wide.as_ptr(), &CLSID_PNG_ENCODER, null()) == 0 }
    }

    pub fn save_jpeg(&self, path: &Path) -> bool {
        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            GdipSaveImageToFile(self.as_image_ptr(), wide.as_ptr(), &CLSID_JPEG_ENCODER, null()) == 0
        }
    }

    /// Saves the bitmap as JPEG with explicit compression quality (`1..=100`).
    pub fn save_jpeg_quality(&self, path: &Path, quality: u32) -> bool {
        #[repr(C)]
        struct EncoderParameter {
            guid: GUID,
            number_of_values: u32,
            value_type: u32,
            value: *const c_void,
        }
        #[repr(C)]
        struct EncoderParameters {
            count: u32,
            parameter: [EncoderParameter; 1],
        }
        const ENCODER_QUALITY_GUID: GUID = GUID {
            data1: 0x1D5B_E4B5,
            data2: 0xFA4A,
            data3: 0x452D,
            data4: [0x9C, 0xDD, 0x5D, 0xB3, 0x51, 0x05, 0xE7, 0xEB],
        };
        let wide: Vec<u16> = path
            .as_os_str()
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let q: u32 = quality.clamp(1, 100);
        let params = EncoderParameters {
            count: 1,
            parameter: [EncoderParameter {
                guid: ENCODER_QUALITY_GUID,
                number_of_values: 1,
                value_type: 4, // EncoderParameterValueTypeLong
                value: &q as *const u32 as *const c_void,
            }],
        };
        unsafe {
            GdipSaveImageToFile(
                self.as_image_ptr(),
                wide.as_ptr(),
                &CLSID_JPEG_ENCODER,
                &params as *const EncoderParameters as *const c_void,
            ) == 0
        }
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = GdipDisposeImage(self.ptr as *mut GpImage);
            }
            self.ptr = null_mut();
        }
    }
}

pub struct Graphics {
    ptr: *mut GpGraphics,
}

impl Graphics {
    pub fn from_bitmap(bmp: &Bitmap) -> Option<Self> {
        unsafe {
            let mut ptr: *mut GpGraphics = null_mut();
            if GdipGetImageGraphicsContext(bmp.as_image_ptr(), &mut ptr) == 0 && !ptr.is_null() {
                bmp.bump_cache_id();
                Some(Self { ptr })
            } else {
                None
            }
        }
    }

    /// Configures high-quality Liquid Glass defaults (`SourceCopy` clear -> `SourceOver`, `AntiAlias`, `HighQualityBicubic`, `AntiAliasGridFit`).
    pub fn clear_transparent_and_setup(&self) {
        unsafe {
            let _ = GdipSetCompositingMode(self.ptr, COMPOSITING_SOURCE_COPY);
            let _ = GdipGraphicsClear(self.ptr, 0x0000_0000);
            let _ = GdipSetCompositingMode(self.ptr, COMPOSITING_SOURCE_OVER);
            let _ = GdipSetSmoothingMode(self.ptr, SMOOTHING_ANTI_ALIAS);
            let _ = GdipSetInterpolationMode(self.ptr, INTERPOLATION_HIGH_QUALITY_BICUBIC);
            let _ = GdipSetTextRenderingHint(self.ptr, TEXT_HINT_ANTI_ALIAS_GRID_FIT);
        }
    }

    /// Configures fast UI drawing defaults WITHOUT clearing the target buffer (used after `memcpy` from a static layer cache).
    pub fn setup_ui_no_clear(&self) {
        unsafe {
            let _ = GdipSetCompositingMode(self.ptr, COMPOSITING_SOURCE_OVER);
            let _ = GdipSetSmoothingMode(self.ptr, SMOOTHING_ANTI_ALIAS);
            let _ = GdipSetInterpolationMode(self.ptr, 3); // InterpolationModeBilinear
            let _ = GdipSetTextRenderingHint(self.ptr, TEXT_HINT_ANTI_ALIAS_GRID_FIT);
        }
    }

    pub fn set_smoothing(&self, mode: i32) {
        unsafe {
            let _ = GdipSetSmoothingMode(self.ptr, mode);
        }
    }

    pub fn set_interpolation(&self, mode: i32) {
        unsafe {
            let _ = GdipSetInterpolationMode(self.ptr, mode);
        }
    }

    pub fn save(&self) -> u32 {
        unsafe {
            let mut state: u32 = 0;
            let _ = GdipSaveGraphics(self.ptr, &mut state);
            state
        }
    }

    pub fn restore(&self, state: u32) {
        unsafe {
            let _ = GdipRestoreGraphics(self.ptr, state);
        }
    }

    pub fn set_clip_path(&self, path: &GraphicsPath, combine_mode: i32) {
        unsafe {
            let _ = GdipSetClipPath(self.ptr, path.ptr, combine_mode);
        }
    }

    pub fn set_clip_rect(&self, r: RectF, combine_mode: i32) {
        unsafe {
            let _ = GdipSetClipRect(self.ptr, r.x, r.y, r.width, r.height, combine_mode);
        }
    }

    pub fn reset_clip(&self) {
        unsafe {
            let _ = GdipResetClip(self.ptr);
        }
    }

    pub fn fill_rect_i(&self, brush: &dyn AsBrushPtr, r: RectI) {
        unsafe {
            let _ = GdipFillRectangleI(self.ptr, brush.brush_ptr(), r.x, r.y, r.width, r.height);
        }
    }

    pub fn fill_rect_f(&self, brush: &dyn AsBrushPtr, r: RectF) {
        unsafe {
            let _ = GdipFillRectangle(self.ptr, brush.brush_ptr(), r.x, r.y, r.width, r.height);
        }
    }

    pub fn fill_path(&self, brush: &dyn AsBrushPtr, path: &GraphicsPath) {
        unsafe {
            let _ = GdipFillPath(self.ptr, brush.brush_ptr(), path.ptr);
        }
    }

    pub fn draw_path(&self, pen: &Pen, path: &GraphicsPath) {
        unsafe {
            let _ = GdipDrawPath(self.ptr, pen.ptr, path.ptr);
        }
    }

    pub fn fill_ellipse_i(&self, brush: &dyn AsBrushPtr, r: RectI) {
        self.fill_ellipse_f(brush, RectF::from_rect(r));
    }

    pub fn fill_ellipse_f(&self, brush: &dyn AsBrushPtr, r: RectF) {
        unsafe {
            let _ = GdipFillEllipse(self.ptr, brush.brush_ptr(), r.x, r.y, r.width, r.height);
        }
    }

    pub fn draw_ellipse_i(&self, pen: &Pen, r: RectI) {
        self.draw_ellipse_f(pen, RectF::from_rect(r));
    }

    pub fn draw_ellipse_f(&self, pen: &Pen, r: RectF) {
        unsafe {
            let _ = GdipDrawEllipse(self.ptr, pen.ptr, r.x, r.y, r.width, r.height);
        }
    }

    pub fn fill_polygon(&self, brush: &dyn AsBrushPtr, points: &[PointF]) {
        if points.len() < 3 {
            return;
        }
        unsafe {
            let _ = GdipFillPolygon(
                self.ptr,
                brush.brush_ptr(),
                points.as_ptr(),
                points.len() as i32,
                0,
            );
        }
    }

    pub fn draw_line(&self, pen: &Pen, x1: f32, y1: f32, x2: f32, y2: f32) {
        unsafe {
            let _ = GdipDrawLine(self.ptr, pen.ptr, x1, y1, x2, y2);
        }
    }

    pub fn draw_arc(&self, pen: &Pen, r: RectI, start_angle: f32, sweep_angle: f32) {
        unsafe {
            let _ = GdipDrawArc(
                self.ptr,
                pen.ptr,
                r.x as f32,
                r.y as f32,
                r.width as f32,
                r.height as f32,
                start_angle,
                sweep_angle,
            );
        }
    }

    pub fn draw_image_rect(&self, bmp: &Bitmap, dst: RectI) {
        unsafe {
            let _ = GdipDrawImageRectI(
                self.ptr,
                bmp.as_image_ptr(),
                dst.x,
                dst.y,
                dst.width,
                dst.height,
            );
        }
    }

    pub fn draw_image_crop(&self, bmp: &Bitmap, dst: RectI, src: RectI) {
        unsafe {
            let _ = GdipDrawImageRectRectI(
                self.ptr,
                bmp.as_image_ptr(),
                dst.x,
                dst.y,
                dst.width,
                dst.height,
                src.x,
                src.y,
                src.width,
                src.height,
                UNIT_PIXEL,
                null_mut(),
                null(),
                null(),
            );
        }
    }

    pub fn draw_image_crop_alpha(&self, bmp: &Bitmap, dst: RectI, src: RectI, alpha: f32) {
        let a = alpha.clamp(0.0, 1.0);
        if a <= 0.001 {
            return;
        }
        if a >= 0.999 {
            self.draw_image_crop(bmp, dst, src);
            return;
        }
        unsafe {
            let mut attr: *mut GpImageAttributes = null_mut();
            if GdipCreateImageAttributes(&mut attr) == 0 && !attr.is_null() {
                let cm = ColorMatrix::identity_with_alpha(a);
                let _ = GdipSetImageAttributesColorMatrix(attr, 0, 1, &cm, null(), 0);
                let _ = GdipDrawImageRectRectI(
                    self.ptr,
                    bmp.as_image_ptr(),
                    dst.x,
                    dst.y,
                    dst.width,
                    dst.height,
                    src.x,
                    src.y,
                    src.width,
                    src.height,
                    UNIT_PIXEL,
                    attr,
                    null(),
                    null(),
                );
                let _ = GdipDisposeImageAttributes(attr);
            }
        }
    }

    pub fn draw_image_with_alpha(&self, bmp: &Bitmap, dst: RectI, alpha: f32) {
        unsafe {
            let mut attr: *mut GpImageAttributes = null_mut();
            if GdipCreateImageAttributes(&mut attr) == 0 && !attr.is_null() {
                let cm = ColorMatrix::identity_with_alpha(alpha);
                let _ = GdipSetImageAttributesColorMatrix(attr, 0, 1, &cm, null(), 0);
                let _ = GdipDrawImageRectRectI(
                    self.ptr,
                    bmp.as_image_ptr(),
                    dst.x,
                    dst.y,
                    dst.width,
                    dst.height,
                    0,
                    0,
                    bmp.width(),
                    bmp.height(),
                    UNIT_PIXEL,
                    attr,
                    null(),
                    null(),
                );
                let _ = GdipDisposeImageAttributes(attr);
            }
        }
    }

    pub fn draw_string(
        &self,
        text: &str,
        font: &Font,
        brush: &dyn AsBrushPtr,
        rect: RectF,
        sf: &StringFormat,
    ) {
        if text.is_empty() {
            return;
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let _ = GdipDrawString(
                self.ptr,
                wide.as_ptr(),
                wide.len() as i32,
                font.raw(),
                &rect,
                sf.raw(),
                brush.brush_ptr(),
            );
        }
    }

    pub fn measure_string(&self, text: &str, font: &Font, max_width: f32, sf: &StringFormat) -> (f32, f32) {
        if text.is_empty() {
            return (0.0, 0.0);
        }
        let wide: Vec<u16> = text.encode_utf16().collect();
        let layout = RectF::new(0.0, 0.0, max_width, 2000.0);
        let mut bound = RectF::default();
        unsafe {
            let _ = GdipMeasureString(
                self.ptr,
                wide.as_ptr(),
                wide.len() as i32,
                font.raw(),
                &layout,
                sf.raw(),
                &mut bound,
                null_mut(),
                null_mut(),
            );
        }
        (bound.width, bound.height)
    }
}

impl Drop for Graphics {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = GdipDeleteGraphics(self.ptr);
            }
            self.ptr = null_mut();
        }
    }
}

pub struct GraphicsPath {
    ptr: *mut GpPath,
}

impl GraphicsPath {
    pub fn new() -> Option<Self> {
        ensure_init();
        unsafe {
            let mut ptr: *mut GpPath = null_mut();
            if GdipCreatePath(0, &mut ptr) == 0 && !ptr.is_null() {
                Some(Self { ptr })
            } else {
                None
            }
        }
    }

    pub fn round_rect(r: RectI, radius: i32) -> Option<Self> {
        let p = Self::new()?;
        let mut d = (radius * 2).max(2);
        if d > r.width {
            d = r.width;
        }
        if d > r.height {
            d = r.height;
        }
        let df = d as f32;
        let xf = r.x as f32;
        let yf = r.y as f32;
        let rf = r.right() as f32;
        let bf = r.bottom() as f32;
        unsafe {
            let _ = GdipAddPathArc(p.ptr, xf, yf, df, df, 180.0, 90.0);
            let _ = GdipAddPathArc(p.ptr, rf - df, yf, df, df, 270.0, 90.0);
            let _ = GdipAddPathArc(p.ptr, rf - df, bf - df, df, df, 0.0, 90.0);
            let _ = GdipAddPathArc(p.ptr, xf, bf - df, df, df, 90.0, 90.0);
            let _ = GdipClosePathFigure(p.ptr);
        }
        Some(p)
    }

    pub fn ellipse(x: i32, y: i32, w: i32, h: i32) -> Option<Self> {
        let p = Self::new()?;
        unsafe {
            let _ = GdipAddPathEllipse(p.ptr, x as f32, y as f32, w as f32, h as f32);
        }
        Some(p)
    }
}

impl Drop for GraphicsPath {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = GdipDeletePath(self.ptr);
            }
            self.ptr = null_mut();
        }
    }
}

pub trait AsBrushPtr {
    fn brush_ptr(&self) -> *mut GpBrush;
}

pub struct SolidBrush {
    ptr: *mut GpSolidFill,
}

impl SolidBrush {
    pub fn new(color: Color) -> Self {
        ensure_init();
        unsafe {
            let mut ptr: *mut GpSolidFill = null_mut();
            let _ = GdipCreateSolidFill(color.0, &mut ptr);
            Self { ptr }
        }
    }
}

impl AsBrushPtr for SolidBrush {
    fn brush_ptr(&self) -> *mut GpBrush {
        self.ptr as *mut GpBrush
    }
}

impl Drop for SolidBrush {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = GdipDeleteBrush(self.ptr as *mut GpBrush);
            }
            self.ptr = null_mut();
        }
    }
}

pub struct LinearGradientBrush {
    ptr: *mut GpLineGradient,
}

impl LinearGradientBrush {
    pub fn new(p1: PointF, p2: PointF, c1: Color, c2: Color) -> Self {
        ensure_init();
        // Ensure p1 != p2 so GDI+ never returns InvalidParameter
        let p2_safe = if (p1.x - p2.x).abs() < 0.01 && (p1.y - p2.y).abs() < 0.01 {
            PointF::new(p1.x + 1.0, p1.y + 1.0)
        } else {
            p2
        };
        unsafe {
            let mut ptr: *mut GpLineGradient = null_mut();
            let _ = GdipCreateLineBrush(&p1, &p2_safe, c1.0, c2.0, WRAP_MODE_TILE_FLIP_XY, &mut ptr);
            Self { ptr }
        }
    }

    pub fn new_i(p1: PointI, p2: PointI, c1: Color, c2: Color) -> Self {
        Self::new(
            PointF::new(p1.x as f32, p1.y as f32),
            PointF::new(p2.x as f32, p2.y as f32),
            c1,
            c2,
        )
    }

    pub fn set_blend(&self, colors: &[Color], positions: &[f32]) {
        if colors.len() != positions.len() || colors.len() < 2 || self.ptr.is_null() {
            return;
        }
        let raw_cols: Vec<ARGB> = colors.iter().map(|c| c.0).collect();
        unsafe {
            let _ = GdipSetLinePresetBlend(
                self.ptr,
                raw_cols.as_ptr(),
                positions.as_ptr(),
                raw_cols.len() as i32,
            );
        }
    }
}

impl AsBrushPtr for LinearGradientBrush {
    fn brush_ptr(&self) -> *mut GpBrush {
        self.ptr as *mut GpBrush
    }
}

impl Drop for LinearGradientBrush {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = GdipDeleteBrush(self.ptr as *mut GpBrush);
            }
            self.ptr = null_mut();
        }
    }
}

pub struct PathGradientBrush {
    ptr: *mut GpPathGradient,
}

impl PathGradientBrush {
    pub fn from_path(path: &GraphicsPath, center: Color, surround: Color) -> Option<Self> {
        unsafe {
            let mut ptr: *mut GpPathGradient = null_mut();
            if GdipCreatePathGradientFromPath(path.ptr, &mut ptr) != 0 || ptr.is_null() {
                return None;
            }
            let _ = GdipSetPathGradientCenterColor(ptr, center.0);
            let mut count = 1i32;
            let sur = [surround.0];
            let _ = GdipSetPathGradientSurroundColorsWithCount(ptr, sur.as_ptr(), &mut count);
            Some(Self { ptr })
        }
    }
}

impl AsBrushPtr for PathGradientBrush {
    fn brush_ptr(&self) -> *mut GpBrush {
        self.ptr as *mut GpBrush
    }
}

impl Drop for PathGradientBrush {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = GdipDeleteBrush(self.ptr as *mut GpBrush);
            }
            self.ptr = null_mut();
        }
    }
}

pub struct Pen {
    ptr: *mut GpPen,
}

impl Pen {
    pub fn new(color: Color, width: f32) -> Self {
        ensure_init();
        unsafe {
            let mut ptr: *mut GpPen = null_mut();
            let _ = GdipCreatePen1(color.0, width, UNIT_PIXEL, &mut ptr);
            Self { ptr }
        }
    }

    pub fn from_brush(brush: &dyn AsBrushPtr, width: f32) -> Self {
        ensure_init();
        unsafe {
            let mut ptr: *mut GpPen = null_mut();
            let _ = GdipCreatePen2(brush.brush_ptr(), width, UNIT_PIXEL, &mut ptr);
            Self { ptr }
        }
    }

    pub fn set_round_caps(&self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = GdipSetPenStartCap(self.ptr, LINE_CAP_ROUND);
                let _ = GdipSetPenEndCap(self.ptr, LINE_CAP_ROUND);
            }
        }
    }
}

impl Drop for Pen {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = GdipDeletePen(self.ptr);
            }
            self.ptr = null_mut();
        }
    }
}

struct FontInner {
    ptr: *mut GpFont,
    family: *mut GpFontFamily,
}

impl Drop for FontInner {
    fn drop(&mut self) {
        unsafe {
            if !self.ptr.is_null() {
                let _ = GdipDeleteFont(self.ptr);
                self.ptr = null_mut();
            }
            if !self.family.is_null() {
                let _ = GdipDeleteFontFamily(self.family);
                self.family = null_mut();
            }
        }
    }
}

thread_local! {
    static FONT_CACHE: RefCell<HashMap<(String, u32, i32), Rc<FontInner>>> =
        RefCell::new(HashMap::new());
    static SF_CACHE: RefCell<HashMap<(i32, i32, bool, bool), Rc<StringFormatInner>>> =
        RefCell::new(HashMap::new());
}

pub struct Font {
    inner: Rc<FontInner>,
}

impl Font {
    #[inline]
    pub(crate) fn raw(&self) -> *mut GpFont {
        self.inner.ptr
    }

    pub fn new(family_name: &str, size_pt: f32) -> Self {
        Self::new_styled(family_name, size_pt, 0)
    }

    pub fn new_styled(family_name: &str, size_pt: f32, style: i32) -> Self {
        ensure_init();
        let size_key = (size_pt * 100.0).round().max(100.0) as u32;
        if let Some(cached) = FONT_CACHE.with(|c| {
            c.borrow()
                .get(&(family_name.to_string(), size_key, style))
                .cloned()
        }) {
            return Self { inner: cached };
        }
        let inner = unsafe {
            let wide = to_wide(family_name);
            let mut fam: *mut GpFontFamily = null_mut();
            if GdipCreateFontFamilyFromName(wide.as_ptr(), null_mut(), &mut fam) != 0 || fam.is_null()
            {
                let fallback = to_wide("Segoe UI");
                if GdipCreateFontFamilyFromName(fallback.as_ptr(), null_mut(), &mut fam) != 0
                    || fam.is_null()
                {
                    let arial = to_wide("Arial");
                    let _ = GdipCreateFontFamilyFromName(arial.as_ptr(), null_mut(), &mut fam);
                }
            }
            let mut ptr: *mut GpFont = null_mut();
            let _ = GdipCreateFont(fam, size_pt, style, UNIT_POINT, &mut ptr);
            Rc::new(FontInner { ptr, family: fam })
        };
        FONT_CACHE.with(|c| {
            let mut map = c.borrow_mut();
            if map.len() >= 128 {
                map.clear();
            }
            map.insert((family_name.to_string(), size_key, style), Rc::clone(&inner));
        });
        Self { inner }
    }
}

struct StringFormatInner {
    ptr: *mut GpStringFormat,
}

impl Drop for StringFormatInner {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            unsafe {
                let _ = GdipDeleteStringFormat(self.ptr);
            }
            self.ptr = null_mut();
        }
    }
}

pub struct StringFormat {
    inner: Rc<StringFormatInner>,
}

impl StringFormat {
    #[inline]
    pub(crate) fn raw(&self) -> *mut GpStringFormat {
        self.inner.ptr
    }

    pub fn new(align: i32, line_align: i32, no_wrap: bool, ellipsis: bool) -> Self {
        ensure_init();
        let key = (align, line_align, no_wrap, ellipsis);
        if let Some(cached) = SF_CACHE.with(|c| c.borrow().get(&key).cloned()) {
            return Self { inner: cached };
        }
        let flags = if no_wrap { STRING_FORMAT_NO_WRAP } else { 0 };
        let inner = unsafe {
            let mut ptr: *mut GpStringFormat = null_mut();
            let _ = GdipCreateStringFormat(flags, 0, &mut ptr);
            if !ptr.is_null() {
                let _ = GdipSetStringFormatAlign(ptr, align);
                let _ = GdipSetStringFormatLineAlign(ptr, line_align);
                if ellipsis {
                    let _ = GdipSetStringFormatTrimming(ptr, STRING_TRIMMING_ELLIPSIS_CHARACTER);
                }
            }
            Rc::new(StringFormatInner { ptr })
        };
        SF_CACHE.with(|c| {
            let mut map = c.borrow_mut();
            if map.len() >= 64 {
                map.clear();
            }
            map.insert(key, Rc::clone(&inner));
        });
        Self { inner }
    }
}

/// Helper: Blits a 32bpp premultiplied ARGB `Bitmap` to a layered Win32 window via `UpdateLayeredWindow`.
pub fn set_layered_bitmap(hwnd: HWND, bmp: &Bitmap, left: i32, top: i32) {
    set_layered_bitmap_alpha(hwnd, bmp, left, top, 255);
}

/// Blits a 32bpp premultiplied ARGB `Bitmap` with an additional uniform constant alpha (`0..=255`)
/// for silky GPU-composited DWM window fade-in / fade-out without repainting pixels.
pub fn set_layered_bitmap_alpha(hwnd: HWND, bmp: &Bitmap, left: i32, top: i32, const_alpha: u8) {
    if hwnd.0.is_null() {
        return;
    }
    let Some(hbitmap) = bmp.to_hbitmap() else {
        return;
    };
    unsafe {
        use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
        use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
        use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

        let screen_dc = GetDC(HWND::default());
        let mem_dc = CreateCompatibleDC(screen_dc);
        let old_bm = SelectObject(mem_dc, HGDIOBJ(hbitmap.0));

        let size = SIZE {
            cx: bmp.width(),
            cy: bmp.height(),
        };
        let pt_src = POINT { x: 0, y: 0 };
        let pt_dst = POINT { x: left, y: top };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: const_alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };

        let _ = UpdateLayeredWindow(
            hwnd,
            screen_dc,
            Some(&pt_dst),
            Some(&size),
            mem_dc,
            Some(&pt_src),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );

        let _ = SelectObject(mem_dc, old_bm);
        let _ = DeleteObject(HGDIOBJ(hbitmap.0));
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(HWND::default(), screen_dc);
    }
}

pub fn destroy_hicon(hicon: HICON) {
    if !hicon.is_invalid() {
        unsafe {
            let _ = DestroyIcon(hicon);
        }
    }
}

/// Zero-copy persistent 32bpp premultiplied BGRA DIBSection backed directly by a GDI+ `GpBitmap`.
/// Eliminates per-frame `GdipCreateHBITMAPFromBitmap`, `CreateCompatibleDC`, and `DeleteObject`,
/// and lets static cached shells be blitted with raw `memcpy` (~0.15ms instead of ~15ms bicubic draw).
pub struct LayeredSurface {
    width: i32,
    height: i32,
    mem_dc: HDC,
    hbm: HBITMAP,
    old_bm: HGDIOBJ,
    bits: *mut u8,
    gp_bmp: *mut GpBitmap,
}

impl LayeredSurface {
    pub fn new(width: i32, height: i32) -> Option<Self> {
        ensure_init();
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let screen_dc = GetDC(HWND::default());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
            if mem_dc.is_invalid() {
                return None;
            }

            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = width;
            bmi.bmiHeader.biHeight = -height; // top-down
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB.0;

            let mut bits_void: *mut c_void = null_mut();
            let Ok(hbm) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_void, None, 0)
            else {
                let _ = DeleteDC(mem_dc);
                return None;
            };
            if hbm.is_invalid() || bits_void.is_null() {
                if !hbm.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(hbm.0));
                }
                let _ = DeleteDC(mem_dc);
                return None;
            }

            let old_bm = SelectObject(mem_dc, HGDIOBJ(hbm.0));
            let bits = bits_void as *mut u8;
            std::ptr::write_bytes(bits, 0, (width as usize) * (height as usize) * 4);

            let mut gp_bmp: *mut GpBitmap = null_mut();
            let status = GdipCreateBitmapFromScan0(
                width,
                height,
                width * 4,
                PIXEL_FORMAT_32BPP_PARGB,
                bits,
                &mut gp_bmp,
            );
            if status != 0 || gp_bmp.is_null() {
                let _ = SelectObject(mem_dc, old_bm);
                let _ = DeleteObject(HGDIOBJ(hbm.0));
                let _ = DeleteDC(mem_dc);
                return None;
            }

            Some(Self {
                width,
                height,
                mem_dc,
                hbm,
                old_bm,
                bits,
                gp_bmp,
            })
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// Underlying memory DC backed by the top-down 32bpp premultiplied BGRA DIBSection.
    /// Used by `Direct2DCanvas` (`ID2D1DCRenderTarget::BindDC`) for hardware-accelerated rendering.
    pub fn hdc(&self) -> HDC {
        self.mem_dc
    }

    /// Direct read-only view of the persistent 32bpp premultiplied BGRA DIBSection pixels.
    pub fn pixels(&self) -> &[u32] {
        let len = (self.width.max(0) as usize) * (self.height.max(0) as usize);
        if self.bits.is_null() || len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(self.bits as *const u32, len) }
        }
    }

    /// Direct mutable view of the persistent 32bpp premultiplied BGRA DIBSection pixels.
    pub fn pixels_mut(&mut self) -> &mut [u32] {
        let len = (self.width.max(0) as usize) * (self.height.max(0) as usize);
        if self.bits.is_null() || len == 0 {
            &mut []
        } else {
            unsafe { std::slice::from_raw_parts_mut(self.bits as *mut u32, len) }
        }
    }

    /// Raw `memcpy` of premultiplied BGRA pixels directly into the DIBSection (~0.15ms for 1000x740).
    pub fn copy_from_pargb(&mut self, pixels: &[u32]) {
        let expected = (self.width as usize) * (self.height as usize);
        if pixels.len() >= expected && !self.bits.is_null() {
            unsafe {
                std::ptr::copy_nonoverlapping(
                    pixels.as_ptr() as *const u8,
                    self.bits,
                    expected * 4,
                );
            }
        }
    }

    /// Raw `memcpy` directly from another same-sized `LayeredSurface` DIBSection (zero intermediate allocation).
    pub fn copy_from_surface(&mut self, src: &LayeredSurface) {
        if self.width == src.width
            && self.height == src.height
            && !self.bits.is_null()
            && !src.bits.is_null()
        {
            let bytes = (self.width as usize) * (self.height as usize) * 4;
            unsafe {
                std::ptr::copy_nonoverlapping(src.bits, self.bits, bytes);
            }
        }
    }

    pub fn clear_transparent(&mut self) {
        if !self.bits.is_null() {
            let bytes = (self.width as usize) * (self.height as usize) * 4;
            unsafe {
                std::ptr::write_bytes(self.bits, 0, bytes);
            }
        }
    }

    pub fn graphics(&self) -> Option<Graphics> {
        unsafe {
            let mut ptr: *mut GpGraphics = null_mut();
            if GdipGetImageGraphicsContext(self.gp_bmp as *mut GpImage, &mut ptr) == 0
                && !ptr.is_null()
            {
                Some(Graphics { ptr })
            } else {
                None
            }
        }
    }

    /// GPU-composited move + uniform constant alpha update via `UpdateLayeredWindow` with `hdcSrc = NULL`.
    /// Zero pixel re-upload and zero GDI allocations (~0.01ms); falls back to `present` if DWM rejects it.
    pub fn present_pos_alpha(&self, hwnd: HWND, left: i32, top: i32, const_alpha: u8) {
        if hwnd.0.is_null() {
            return;
        }
        unsafe {
            use windows::Win32::Foundation::{COLORREF, POINT};
            use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
            use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

            let pt_dst = POINT { x: left, y: top };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: const_alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ok = UpdateLayeredWindow(
                hwnd,
                HDC::default(),
                Some(&pt_dst),
                None,
                HDC::default(),
                None,
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok();
            if !ok {
                self.present(hwnd, left, top, const_alpha);
            }
        }
    }

    /// Presents the persistent DIBSection directly to DWM via `UpdateLayeredWindow` with zero allocations.
    pub fn present(&self, hwnd: HWND, left: i32, top: i32, const_alpha: u8) {
        if hwnd.0.is_null() {
            return;
        }
        unsafe {
            use windows::Win32::Foundation::{COLORREF, POINT, SIZE};
            use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
            use windows::Win32::UI::WindowsAndMessaging::{UpdateLayeredWindow, ULW_ALPHA};

            let screen_dc = GetDC(HWND::default());
            let size = SIZE {
                cx: self.width,
                cy: self.height,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let pt_dst = POINT { x: left, y: top };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: const_alpha,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let _ = UpdateLayeredWindow(
                hwnd,
                screen_dc,
                Some(&pt_dst),
                Some(&size),
                self.mem_dc,
                Some(&pt_src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            );
            let _ = ReleaseDC(HWND::default(), screen_dc);
        }
    }
}

impl Drop for LayeredSurface {
    fn drop(&mut self) {
        unsafe {
            if !self.gp_bmp.is_null() {
                let _ = GdipDisposeImage(self.gp_bmp as *mut GpImage);
                self.gp_bmp = null_mut();
            }
            if !self.mem_dc.is_invalid() {
                let _ = SelectObject(self.mem_dc, self.old_bm);
                let _ = DeleteObject(HGDIOBJ(self.hbm.0));
                let _ = DeleteDC(self.mem_dc);
            }
        }
    }
}
