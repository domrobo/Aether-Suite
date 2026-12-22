//! Native WinRT System Media Transport Controls (SMTC) bridge.
//! Works with Spotify, Chrome, Edge, YouTube Music, Firefox, Telegram, VLC without API keys.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::core::{Interface, RuntimeType};
use windows::Foundation::{AsyncOperationCompletedHandler, AsyncStatus, IAsyncOperation};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};

use crate::win_utils::{
    send_media_key, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
};

#[derive(Clone)]
pub struct MediaSnapshot {
    pub has_session: bool,
    pub title: String,
    pub artist: String,
    pub source_app: String,
    pub is_playing: bool,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub snapshot_instant: Instant,
    pub thumb_bytes: Option<Vec<u8>>,
    pub track_key: String,
}

impl MediaSnapshot {
    pub fn default_widget() -> Self {
        Self {
            has_session: false,
            title: "Немає активного треку".to_string(),
            artist: "Запусти Spotify або музику в браузері".to_string(),
            source_app: "AETHER PLAYER".to_string(),
            is_playing: false,
            position_sec: 0.0,
            duration_sec: 0.0,
            snapshot_instant: Instant::now(),
            thumb_bytes: None,
            track_key: String::new(),
        }
    }

    pub fn default_dashboard() -> Self {
        Self {
            has_session: false,
            title: "Немає активного треку".to_string(),
            artist: "Spotify або браузер".to_string(),
            source_app: "MEDIA".to_string(),
            is_playing: false,
            position_sec: 0.0,
            duration_sec: 0.0,
            snapshot_instant: Instant::now(),
            thumb_bytes: None,
            track_key: String::new(),
        }
    }

    pub fn live_position_sec(&self) -> f64 {
        let mut pos = self.position_sec;
        if self.is_playing {
            pos += self.snapshot_instant.elapsed().as_secs_f64();
        }
        if self.duration_sec > 0.0 && pos > self.duration_sec {
            pos = self.duration_sec;
        }
        pos.max(0.0)
    }
}

/// Waits on a WinRT `IAsyncOperation<T>` with a strict timeout so a frozen player never hangs polling.
pub fn wait_winrt_op<T: RuntimeType>(op: IAsyncOperation<T>, timeout_ms: u64) -> Option<T> {
    if op.Status().ok() == Some(AsyncStatus::Completed) {
        return op.GetResults().ok();
    }
    let pair = Arc::new((Mutex::new(false), Condvar::new()));
    let pair2 = Arc::clone(&pair);
    let _ = op.SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
        if let Ok(mut done) = pair2.0.lock() {
            *done = true;
            pair2.1.notify_all();
        }
        Ok(())
    }));
    if op.Status().ok() == Some(AsyncStatus::Completed) {
        return op.GetResults().ok();
    }
    if let Ok(guard) = pair.0.lock() {
        let _ = pair
            .1
            .wait_timeout_while(guard, Duration::from_millis(timeout_ms), |done| !*done);
    }
    if op.Status().ok() == Some(AsyncStatus::Completed) {
        op.GetResults().ok()
    } else {
        None
    }
}

pub struct SmtcBridge {
    manager: Option<GlobalSystemMediaTransportControlsSessionManager>,
    last_track_key: String,
    cached_thumb: Option<Vec<u8>>,
    is_dashboard: bool,
}

impl SmtcBridge {
    pub fn new(is_dashboard: bool) -> Self {
        Self {
            manager: None,
            last_track_key: String::new(),
            cached_thumb: None,
            is_dashboard,
        }
    }

    fn ensure_manager(&mut self) {
        if self.manager.is_some() {
            return;
        }
        if let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
            self.manager = wait_winrt_op(op, 1800);
        }
    }

    fn best_session(&mut self) -> Option<GlobalSystemMediaTransportControlsSession> {
        self.ensure_manager();
        let mgr = self.manager.as_ref()?;
        if let Ok(cur) = mgr.GetCurrentSession() {
            return Some(cur);
        }
        if let Ok(list) = mgr.GetSessions() {
            if list.Size().unwrap_or(0) > 0 {
                return list.GetAt(0).ok();
            }
        }
        None
    }

    pub fn poll(&mut self) -> MediaSnapshot {
        let mut snap = if self.is_dashboard {
            MediaSnapshot::default_dashboard()
        } else {
            MediaSnapshot::default_widget()
        };

        let Some(session) = self.best_session() else {
            return snap;
        };

        snap.has_session = true;
        let app_id = session
            .SourceAppUserModelId()
            .map(|h| h.to_string())
            .unwrap_or_default();
        snap.source_app = format_source_app(&app_id, !self.is_dashboard);

        if let Ok(pb) = session.GetPlaybackInfo() {
            if let Ok(st) = pb.PlaybackStatus() {
                snap.is_playing =
                    st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
            }
        }

        if let Ok(tl) = session.GetTimelineProperties() {
            let start = tl.StartTime().map(|t| t.Duration).unwrap_or(0);
            let end = tl.EndTime().map(|t| t.Duration).unwrap_or(0);
            let pos = tl.Position().map(|t| t.Duration).unwrap_or(0);
            // WinRT TimeSpan.Duration is in 100-nanosecond ticks (1e-7 seconds)
            snap.duration_sec = ((end - start).max(0) as f64) / 10_000_000.0;
            snap.position_sec = ((pos - start).max(0) as f64) / 10_000_000.0;
            if snap.duration_sec > 0.0 && snap.position_sec > snap.duration_sec {
                snap.position_sec = snap.duration_sec;
            }
        }

        if let Ok(op) = session.TryGetMediaPropertiesAsync() {
            if let Some(props) = wait_winrt_op(op, 1100) {
                let mut title = props
                    .Title()
                    .map(|s| s.to_string())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let mut artist = props
                    .Artist()
                    .map(|s| s.to_string())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if artist.is_empty() {
                    artist = props
                        .AlbumArtist()
                        .map(|s| s.to_string())
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                }
                if artist.is_empty() {
                    artist = snap.source_app.clone();
                }
                if title.is_empty() {
                    title = "Без назви".to_string();
                }

                snap.title = title.clone();
                snap.artist = artist.clone();
                snap.track_key = format!("{}|{}|{}", title, artist, snap.source_app);

                if snap.track_key == self.last_track_key && self.cached_thumb.is_some() {
                    snap.thumb_bytes = self.cached_thumb.clone();
                } else {
                    let thumb = props
                        .Thumbnail()
                        .ok()
                        .and_then(|r| read_thumbnail_bytes(&r));
                    self.last_track_key = snap.track_key.clone();
                    self.cached_thumb = thumb.clone();
                    snap.thumb_bytes = thumb;
                }
            }
        }

        snap
    }

    pub fn toggle_play_pause(&mut self) {
        if let Some(s) = self.best_session() {
            if let Ok(op) = s.TryTogglePlayPauseAsync() {
                if wait_winrt_op(op, 700).is_some() {
                    return;
                }
            }
        }
        send_media_key(VK_MEDIA_PLAY_PAUSE);
    }

    pub fn next_track(&mut self) {
        if let Some(s) = self.best_session() {
            if let Ok(op) = s.TrySkipNextAsync() {
                if wait_winrt_op(op, 700).is_some() {
                    return;
                }
            }
        }
        send_media_key(VK_MEDIA_NEXT_TRACK);
    }

    pub fn prev_track(&mut self) {
        if let Some(s) = self.best_session() {
            if let Ok(op) = s.TrySkipPreviousAsync() {
                if wait_winrt_op(op, 700).is_some() {
                    return;
                }
            }
        }
        send_media_key(VK_MEDIA_PREV_TRACK);
    }
}

fn read_thumbnail_bytes(thumb_ref: &IRandomAccessStreamReference) -> Option<Vec<u8>> {
    let stream = wait_winrt_op(thumb_ref.OpenReadAsync().ok()?, 1100)?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 8 * 1024 * 1024 {
        return None;
    }
    let len = size as u32;
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let load_op: IAsyncOperation<u32> = reader.LoadAsync(len).ok()?.cast().ok()?;
    let loaded = wait_winrt_op(load_op, 1100)?;
    if loaded == 0 {
        return None;
    }
    let mut buf = vec![0u8; loaded as usize];
    reader.ReadBytes(&mut buf).ok()?;
    let _ = reader.Close();
    let _ = stream.Close();
    Some(buf)
}

fn format_source_app(app_id: &str, detailed: bool) -> String {
    if app_id.is_empty() {
        return "MEDIA".to_string();
    }
    let lower = app_id.to_lowercase();
    if lower.contains("spotify") {
        return "SPOTIFY".to_string();
    }
    if lower.contains("chrome") {
        return "CHROME".to_string();
    }
    if lower.contains("msedge") || lower.contains("edge") {
        return "EDGE".to_string();
    }
    if lower.contains("firefox") {
        return "FIREFOX".to_string();
    }
    if lower.contains("telegram") || lower.contains("ayugram") {
        return "TELEGRAM".to_string();
    }
    if !detailed {
        return "MEDIA".to_string();
    }
    if lower.contains("opera") {
        return "OPERA".to_string();
    }
    if lower.contains("brave") {
        return "BRAVE".to_string();
    }
    if lower.contains("vlc") {
        return "VLC".to_string();
    }
    if lower.contains("music") || lower.contains("zune") {
        return "MEDIA PLAYER".to_string();
    }

    let mut trimmed = app_id;
    if let Some(bang) = trimmed.rfind('!') {
        if bang + 1 < trimmed.len() {
            trimmed = &trimmed[bang + 1..];
        }
    }
    if let Some(dot) = trimmed.rfind('.') {
        if dot > 0 {
            trimmed = &trimmed[..dot];
        }
    }
    let out: String = trimmed.chars().take(14).collect();
    out.to_uppercase()
}
