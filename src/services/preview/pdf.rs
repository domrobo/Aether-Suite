//! Native Windows.Data.Pdf page renderer and `PdfPreviewProvider`.

use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use windows::core::{Interface, HSTRING};
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Foundation::{AsyncActionCompletedHandler, AsyncStatus, IAsyncAction, IAsyncOperation};
use windows::Storage::StorageFile;
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};

use crate::gdip::Bitmap;
use crate::i18n::{tr, Lang};
use crate::services::preview::filesystem::extract_shell_thumbnail;
use crate::services::preview::{file_subtitle, format_size, PreviewContent, PreviewProvider};
use crate::smtc::wait_winrt_op;

fn wait_winrt_action(action: IAsyncAction, timeout_ms: u64) -> bool {
    match action.Status().ok() {
        Some(AsyncStatus::Completed) => return action.GetResults().is_ok(),
        Some(AsyncStatus::Canceled | AsyncStatus::Error) => return false,
        _ => {}
    }
    let pair = Arc::new((Mutex::new(false), Condvar::new()));
    let pair2 = Arc::clone(&pair);
    let _ = action.SetCompleted(&AsyncActionCompletedHandler::new(move |_, _| {
        if let Ok(mut done) = pair2.0.lock() {
            *done = true;
            pair2.1.notify_all();
        }
        Ok(())
    }));
    match action.Status().ok() {
        Some(AsyncStatus::Completed) => return action.GetResults().is_ok(),
        Some(AsyncStatus::Canceled | AsyncStatus::Error) => return false,
        _ => {}
    }
    if let Ok(guard) = pair.0.lock() {
        let _ = pair
            .1
            .wait_timeout_while(guard, Duration::from_millis(timeout_ms), |done| !*done);
    }
    match action.Status().ok() {
        Some(AsyncStatus::Completed) => action.GetResults().is_ok(),
        Some(AsyncStatus::Started) => {
            let _ = action.Cancel();
            false
        }
        _ => false,
    }
}

pub fn render_pdf_page_bytes(path: &Path, page_index: u32, max_dim: u32) -> Option<(Vec<u8>, u32)> {
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let mut path_str = abs.to_string_lossy().into_owned();
    if let Some(stripped) = path_str.strip_prefix(r"\\?\") {
        path_str = stripped.to_string();
    }

    let handle = std::thread::spawn(move || -> Option<(Vec<u8>, u32)> {
        let hpath = HSTRING::from(path_str);
        let file = wait_winrt_op(StorageFile::GetFileFromPathAsync(&hpath).ok()?, 2500)?;
        let doc = wait_winrt_op(PdfDocument::LoadFromFileAsync(&file).ok()?, 3500)?;
        let count = doc.PageCount().ok()?;
        if count == 0 {
            return None;
        }
        let idx = page_index.min(count - 1);
        let page = doc.GetPage(idx).ok()?;
        let page_res = (|| -> Option<(Vec<u8>, u32)> {
            let sz = page.Size().ok()?;
            let w = sz.Width.max(1.0) as f64;
            let h = sz.Height.max(1.0) as f64;
            let scale = (max_dim as f64 / w.max(h)).clamp(0.25, 3.0);
            let dst_w = (w * scale).round().max(64.0) as u32;
            let dst_h = (h * scale).round().max(64.0) as u32;

            let opts = PdfPageRenderOptions::new().ok()?;
            let _ = opts.SetDestinationWidth(dst_w);
            let _ = opts.SetDestinationHeight(dst_h);

            let stream = InMemoryRandomAccessStream::new().ok()?;
            let stream_res = (|| -> Option<(Vec<u8>, u32)> {
                let action = page.RenderWithOptionsToStreamAsync(&stream, &opts).ok()?;
                if !wait_winrt_action(action, 3500) {
                    return None;
                }
                let size = stream.Size().ok()?;
                if size == 0 || size > 32 * 1024 * 1024 {
                    return None;
                }
                let input = stream.GetInputStreamAt(0).ok()?;
                let reader = DataReader::CreateDataReader(&input).ok()?;
                let read_res = (|| -> Option<Vec<u8>> {
                    let load_op: IAsyncOperation<u32> =
                        reader.LoadAsync(size as u32).ok()?.cast().ok()?;
                    let loaded = wait_winrt_op(load_op, 2500)?;
                    if loaded == 0 {
                        return None;
                    }
                    let mut bytes = vec![0u8; loaded as usize];
                    reader.ReadBytes(&mut bytes).ok()?;
                    Some(bytes)
                })();
                let _ = reader.Close();
                let _ = input.Close();
                Some((read_res?, count))
            })();
            let _ = stream.Close();
            stream_res
        })();
        let _ = page.Close();
        page_res
    });

    handle.join().ok().flatten()
}

pub fn render_pdf_page(path: &Path, page_index: u32, max_dim: u32) -> Option<(Bitmap, u32)> {
    let (bytes, page_count) = render_pdf_page_bytes(path, page_index, max_dim)?;
    let bmp = Bitmap::from_bytes(&bytes)?;
    Some((bmp, page_count))
}

pub struct PdfPreviewProvider;

impl PreviewProvider for PdfPreviewProvider {
    fn id(&self) -> &'static str {
        "pdf"
    }

    fn supports(&self, path: &Path, ext: &str) -> bool {
        !path.is_dir() && ext == "pdf"
    }

    fn build(&self, path: &Path, lang: Lang) -> Option<(String, PreviewContent)> {
        let file_size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let size_str = format_size(file_size);
        let subtitle = file_subtitle(path, "pdf", file_size);

        if let Some((bmp, page_count)) = render_pdf_page(path, 0, 960) {
            let sub = format!(
                ".pdf  •  {}  •  {} {}",
                size_str,
                page_count,
                tr(lang, "стор.", "pp.")
            );
            return Some((
                sub,
                PreviewContent::Pdf {
                    bmp,
                    page_index: 0,
                    page_count,
                    pdf_path: path.to_path_buf(),
                },
            ));
        }
        if let Some(bmp) = extract_shell_thumbnail(path, 900) {
            let dims = format!("PDF  •  {} × {} px", bmp.width(), bmp.height());
            return Some((subtitle, PreviewContent::Image { bmp, dims }));
        }
        None
    }
}
