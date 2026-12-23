//! Native WinRT System Media Transport Controls (SMTC) bridge.
//! Supports Spotify, Chrome, Edge, YouTube Music, Firefox, Telegram, VLC without API keys,
//! including interactive track seeking (`TryChangePlaybackPositionAsync`) and multi-session switching.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use windows::core::{Interface, RuntimeType};
use windows::Foundation::{
    AsyncOperationCompletedHandler, AsyncStatus, EventRegistrationToken, IAsyncOperation,
    TypedEventHandler,
};
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus, MediaPropertiesChangedEventArgs,
    PlaybackInfoChangedEventArgs, TimelinePropertiesChangedEventArgs,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};

use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

use crate::win_utils::{
    send_media_key, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK,
};

fn current_utc_filetime_100ns() -> i64 {
    unsafe {
        let ft: FILETIME = GetSystemTimeAsFileTime();
        (((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)) as i64
    }
}

#[derive(Clone)]
pub struct MediaSnapshot {
    pub has_session: bool,
    pub title: String,
    pub artist: String,
    pub source_app: String,
    pub is_playing: bool,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub timeline_start_ticks: i64,
    pub session_count: usize,
    pub snapshot_instant: Instant,
    pub thumb_bytes: Option<Vec<u8>>,
    pub track_key: String,
}

impl MediaSnapshot {
    pub fn default_widget() -> Self {
        let lang = crate::suite_ipc::SuiteConfig::load().lang();
        Self {
            has_session: false,
            title: crate::i18n::tr(lang, "Немає активного треку", "No active track").to_string(),
            artist: crate::i18n::tr(
                lang,
                "Запусти Spotify або музику в браузері",
                "Play Spotify or music in your browser",
            )
            .to_string(),
            source_app: "AETHER PLAYER".to_string(),
            is_playing: false,
            position_sec: 0.0,
            duration_sec: 0.0,
            timeline_start_ticks: 0,
            session_count: 0,
            snapshot_instant: Instant::now(),
            thumb_bytes: None,
            track_key: String::new(),
        }
    }

    pub fn default_dashboard() -> Self {
        let lang = crate::suite_ipc::SuiteConfig::load().lang();
        Self {
            has_session: false,
            title: crate::i18n::tr(lang, "Немає активного треку", "No active track").to_string(),
            artist: crate::i18n::tr(lang, "Spotify або браузер", "Spotify or browser").to_string(),
            source_app: "MEDIA".to_string(),
            is_playing: false,
            position_sec: 0.0,
            duration_sec: 0.0,
            timeline_start_ticks: 0,
            session_count: 0,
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
    preferred_app_id: Option<String>,
    last_timeline_start: i64,
    mgr_event_token: Option<EventRegistrationToken>,
    subscribed_session: Option<GlobalSystemMediaTransportControlsSession>,
    subscribed_app_id: String,
    sess_tokens: Option<(
        EventRegistrationToken,
        EventRegistrationToken,
        EventRegistrationToken,
    )>,
}

impl SmtcBridge {
    pub fn new(is_dashboard: bool) -> Self {
        Self {
            manager: None,
            last_track_key: String::new(),
            cached_thumb: None,
            is_dashboard,
            preferred_app_id: None,
            last_timeline_start: 0,
            mgr_event_token: None,
            subscribed_session: None,
            subscribed_app_id: String::new(),
            sess_tokens: None,
        }
    }

    /// Attaches WinRT SMTC change notifications (`CurrentSessionChanged`, `MediaPropertiesChanged`,
    /// `PlaybackInfoChanged`, `TimelinePropertiesChanged`) so the caller wakes immediately on any
    /// media event instead of polling in a tight loop.
    pub fn attach_events(&mut self, notify: Arc<dyn Fn() + Send + Sync>) {
        self.ensure_manager();
        if self.mgr_event_token.is_none() {
            if let Some(ref mgr) = self.manager {
                let cb = Arc::clone(&notify);
                let handler = TypedEventHandler::<
                    GlobalSystemMediaTransportControlsSessionManager,
                    CurrentSessionChangedEventArgs,
                >::new(move |_, _| {
                    cb();
                    Ok(())
                });
                if let Ok(tok) = mgr.CurrentSessionChanged(&handler) {
                    self.mgr_event_token = Some(tok);
                }
            }
        }
        self.refresh_event_subscriptions(&notify);
    }

    pub fn refresh_event_subscriptions(&mut self, notify: &Arc<dyn Fn() + Send + Sync>) {
        let (session_opt, _) = self.best_session();
        let next_id = session_opt
            .as_ref()
            .and_then(|s| s.SourceAppUserModelId().ok())
            .map(|h| h.to_string())
            .unwrap_or_default();

        if self.subscribed_session.is_some() && next_id == self.subscribed_app_id {
            return;
        }

        // Detach old session handlers cleanly
        if let (Some(old_sess), Some((t_props, t_pb, t_tl))) =
            (self.subscribed_session.take(), self.sess_tokens.take())
        {
            let _ = old_sess.RemoveMediaPropertiesChanged(t_props);
            let _ = old_sess.RemovePlaybackInfoChanged(t_pb);
            let _ = old_sess.RemoveTimelinePropertiesChanged(t_tl);
        }
        self.subscribed_app_id.clear();

        if let Some(sess) = session_opt {
            let cb1 = Arc::clone(notify);
            let h_props = TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                MediaPropertiesChangedEventArgs,
            >::new(move |_, _| {
                cb1();
                Ok(())
            });
            let cb2 = Arc::clone(notify);
            let h_pb = TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                PlaybackInfoChangedEventArgs,
            >::new(move |_, _| {
                cb2();
                Ok(())
            });
            let cb3 = Arc::clone(notify);
            let h_tl = TypedEventHandler::<
                GlobalSystemMediaTransportControlsSession,
                TimelinePropertiesChangedEventArgs,
            >::new(move |_, _| {
                cb3();
                Ok(())
            });

            if let (Ok(t1), Ok(t2), Ok(t3)) = (
                sess.MediaPropertiesChanged(&h_props),
                sess.PlaybackInfoChanged(&h_pb),
                sess.TimelinePropertiesChanged(&h_tl),
            ) {
                self.subscribed_session = Some(sess);
                self.subscribed_app_id = next_id;
                self.sess_tokens = Some((t1, t2, t3));
            }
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

    fn all_sessions(&mut self) -> Vec<GlobalSystemMediaTransportControlsSession> {
        self.ensure_manager();
        let Some(mgr) = self.manager.as_ref() else {
            return Vec::new();
        };
        let Ok(list) = mgr.GetSessions() else {
            return Vec::new();
        };
        let n = list.Size().unwrap_or(0);
        let mut out = Vec::with_capacity(n as usize);
        for i in 0..n {
            if let Ok(s) = list.GetAt(i) {
                out.push(s);
            }
        }
        out
    }

    fn best_session(&mut self) -> (Option<GlobalSystemMediaTransportControlsSession>, usize) {
        self.ensure_manager();
        let sessions = self.all_sessions();
        let count = sessions.len();

        if let Some(ref pref) = self.preferred_app_id {
            if let Some(found) = sessions.iter().find(|s| {
                s.SourceAppUserModelId()
                    .map(|id| id.to_string() == *pref)
                    .unwrap_or(false)
            }) {
                return (Some(found.clone()), count);
            }
            self.preferred_app_id = None;
        }

        if let Some(mgr) = self.manager.as_ref() {
            if let Ok(cur) = mgr.GetCurrentSession() {
                return (Some(cur), count.max(1));
            }
        }
        (sessions.into_iter().next(), count)
    }

    /// Switches to the next active SMTC media session (e.g. Spotify -> Chrome -> Telegram).
    pub fn cycle_session(&mut self) {
        let sessions = self.all_sessions();
        if sessions.len() < 2 {
            self.preferred_app_id = None;
            return;
        }
        let ids: Vec<String> = sessions
            .iter()
            .map(|s| {
                s.SourceAppUserModelId()
                    .map(|h| h.to_string())
                    .unwrap_or_default()
            })
            .collect();

        let cur_id = self.preferred_app_id.clone().or_else(|| {
            self.manager
                .as_ref()
                .and_then(|m| m.GetCurrentSession().ok())
                .and_then(|s| s.SourceAppUserModelId().ok())
                .map(|h| h.to_string())
        });

        let next_idx = cur_id
            .and_then(|cid| ids.iter().position(|x| *x == cid))
            .map(|i| (i + 1) % ids.len())
            .unwrap_or(0);
        self.preferred_app_id = Some(ids[next_idx].clone());
    }

    pub fn poll(&mut self) -> MediaSnapshot {
        let mut snap = if self.is_dashboard {
            MediaSnapshot::default_dashboard()
        } else {
            MediaSnapshot::default_widget()
        };

        let (session_opt, count) = self.best_session();
        snap.session_count = count;
        let Some(session) = session_opt else {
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
            let last_upd = tl.LastUpdatedTime().map(|dt| dt.UniversalTime).unwrap_or(0);
            self.last_timeline_start = start;
            snap.timeline_start_ticks = start;
            snap.duration_sec = ((end - start).max(0) as f64) / 10_000_000.0;

            let mut live_ticks = (pos - start).max(0);
            if snap.is_playing && last_upd > 0 {
                let now_ft = current_utc_filetime_100ns();
                let elapsed_ticks = (now_ft - last_upd).max(0);
                // Extrapolate live playback position since SMTC's last timeline update
                if elapsed_ticks < 6 * 3600 * 10_000_000 {
                    live_ticks = live_ticks.saturating_add(elapsed_ticks);
                }
            }
            snap.position_sec = (live_ticks as f64) / 10_000_000.0;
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
                    let lang = crate::suite_ipc::SuiteConfig::load().lang();
                    title = crate::i18n::tr(lang, "Без назви", "Untitled").to_string();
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

    pub fn seek_to_seconds(&mut self, sec: f64) {
        let (session_opt, _) = self.best_session();
        if let Some(s) = session_opt {
            let target_ticks = self.last_timeline_start + ((sec.max(0.0) * 10_000_000.0) as i64);
            if let Ok(op) = s.TryChangePlaybackPositionAsync(target_ticks) {
                let _ = wait_winrt_op(op, 700);
            }
        }
    }

    pub fn toggle_play_pause(&mut self) {
        let (session_opt, _) = self.best_session();
        if let Some(s) = session_opt {
            if let Ok(op) = s.TryTogglePlayPauseAsync() {
                if wait_winrt_op(op, 700).is_some() {
                    return;
                }
            }
        }
        send_media_key(VK_MEDIA_PLAY_PAUSE);
    }

    pub fn next_track(&mut self) {
        let (session_opt, _) = self.best_session();
        if let Some(s) = session_opt {
            if let Ok(op) = s.TrySkipNextAsync() {
                if wait_winrt_op(op, 700).is_some() {
                    return;
                }
            }
        }
        send_media_key(VK_MEDIA_NEXT_TRACK);
    }

    pub fn prev_track(&mut self) {
        let (session_opt, _) = self.best_session();
        if let Some(s) = session_opt {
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
