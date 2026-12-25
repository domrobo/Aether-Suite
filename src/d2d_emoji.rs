//! Hardware-accelerated Direct2D + DirectWrite color-emoji renderer.
//! Renders crisp Windows 11 full-color Segoe UI Emoji glyphs (`D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT`)
//! onto 32-bit premultiplied ARGB bitmaps with thread-local caching for instant GDI+ compositing.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null_mut;

use windows::core::{Interface, PCWSTR};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_SOFTWARE, D2D1_RENDER_TARGET_USAGE_NONE,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_CENTER,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::Foundation::HWND;

use crate::gdip::{Bitmap, Graphics, RectI};
use crate::win_utils::to_wide;

struct D2dCache {
    factory: Option<ID2D1Factory>,
    dwrite: Option<IDWriteFactory>,
    cache: HashMap<(String, i32), Bitmap>,
}

impl D2dCache {
    fn new() -> Self {
        let factory = unsafe {
            D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None).ok()
        };
        let dwrite = unsafe {
            DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)
                .ok()
                .and_then(|u| u.cast::<IDWriteFactory>().ok())
        };
        Self {
            factory,
            dwrite,
            cache: HashMap::new(),
        }
    }

    fn render_glyph(&mut self, text: &str, px_size: i32) -> Option<&Bitmap> {
        let sz = px_size.clamp(12, 128);
        let key = (text.to_string(), sz);
        if self.cache.contains_key(&key) {
            return self.cache.get(&key);
        }

        let factory = self.factory.as_ref()?;
        let dwrite = self.dwrite.as_ref()?;

        unsafe {
            let screen_dc = GetDC(HWND::default());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let _ = ReleaseDC(HWND::default(), screen_dc);
            if mem_dc.is_invalid() {
                return None;
            }

            let mut bmi = BITMAPINFO::default();
            bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = sz;
            bmi.bmiHeader.biHeight = -sz; // top-down
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB.0;

            let mut bits: *mut c_void = null_mut();
            let Ok(hbm) = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0) else {
                let _ = DeleteDC(mem_dc);
                return None;
            };
            if hbm.is_invalid() || bits.is_null() {
                if !hbm.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(hbm.0));
                }
                let _ = DeleteDC(mem_dc);
                return None;
            }

            let old_bm = SelectObject(mem_dc, HGDIOBJ(hbm.0));
            std::ptr::write_bytes(bits as *mut u8, 0, (sz * sz * 4) as usize);

            let props = D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.0,
                dpiY: 96.0,
                usage: D2D1_RENDER_TARGET_USAGE_NONE,
                minLevel: Default::default(),
            };

            let drawn_ok = (|| -> Option<()> {
                let rt: ID2D1DCRenderTarget = factory.CreateDCRenderTarget(&props).ok()?;
                let rc = RECT {
                    left: 0,
                    top: 0,
                    right: sz,
                    bottom: sz,
                };
                rt.BindDC(mem_dc, &rc).ok()?;

                let fam_w = to_wide("Segoe UI Emoji");
                let loc_w = to_wide("uk-UA");
                let fmt = dwrite
                    .CreateTextFormat(
                        PCWSTR(fam_w.as_ptr()),
                        None,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        DWRITE_FONT_STYLE_NORMAL,
                        DWRITE_FONT_STRETCH_NORMAL,
                        (sz as f32) * 0.68,
                        PCWSTR(loc_w.as_ptr()),
                    )
                    .ok()?;
                let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER);
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);

                let white = D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                };
                let brush = rt.CreateSolidColorBrush(&white, None).ok()?;
                let txt_w: Vec<u16> = text.encode_utf16().collect();
                let layout = D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: sz as f32,
                    bottom: sz as f32,
                };

                rt.BeginDraw();
                rt.Clear(Some(&D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.0,
                }));
                rt.DrawText(
                    &txt_w,
                    &fmt,
                    &layout,
                    &brush,
                    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    Default::default(),
                );
                rt.EndDraw(None, None).ok()?;
                Some(())
            })();

            let result_bmp = if drawn_ok.is_some() {
                let slice = std::slice::from_raw_parts(bits as *const u32, (sz * sz) as usize);
                Bitmap::from_pargb_slice(sz, sz, slice)
            } else {
                None
            };

            let _ = SelectObject(mem_dc, old_bm);
            let _ = DeleteObject(HGDIOBJ(hbm.0));
            let _ = DeleteDC(mem_dc);

            if let Some(bmp) = result_bmp {
                if self.cache.len() > 160 {
                    self.cache.clear();
                }
                self.cache.insert(key.clone(), bmp);
                self.cache.get(&key)
            } else {
                None
            }
        }
    }
}

thread_local! {
    static D2D: RefCell<Option<D2dCache>> = const { RefCell::new(None) };
}

/// Draws a full-color Direct2D/DirectWrite Windows 11 emoji centered inside `rect`.
/// Returns `true` if drawn via Direct2D, `false` if caller should fall back to GDI+ text.
pub fn draw_color_emoji(g: &Graphics, emoji: &str, rect: RectI) -> bool {
    let sz = rect.width.min(rect.height).max(12);
    D2D.with(|cell| {
        let mut borrow = cell.borrow_mut();
        let cache = borrow.get_or_insert_with(D2dCache::new);
        if let Some(bmp) = cache.render_glyph(emoji, sz) {
            let dx = rect.x + (rect.width - sz) / 2;
            let dy = rect.y + (rect.height - sz) / 2;
            g.draw_image_rect(bmp, RectI::new(dx, dy, sz, sz));
            true
        } else {
            false
        }
    })
}
