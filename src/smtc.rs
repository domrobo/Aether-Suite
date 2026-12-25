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
    match op.Status().ok() {
        Some(AsyncStatus::Completed) => return op.GetResults().ok(),
        Some(AsyncStatus::Canceled | AsyncStatus::Error) => return None,
        _ => {}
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
    match op.Status().ok() {
        Some(AsyncStatus::Completed) => return op.GetResults().ok(),
        Some(AsyncStatus::Canceled | AsyncStatus::Error) => return None,
        _ => {}
    }
    if let Ok(guard) = pair.0.lock() {
        let _ = pair
            .1
            .wait_timeout_while(guard, Duration::from_millis(timeout_ms), |done| !*done);
    }
    match op.Status().ok() {
        Some(AsyncStatus::Completed) => op.GetResults().ok(),
        Some(AsyncStatus::Started) => {
            let _ = op.Cancel();
            None
        }
        _ => None,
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
    sess_prop_token: Option<EventRegistrationToken>,
    sess_pb_token: Option<EventRegistrationToken>,
    sess_tl_token: Option<EventRegistrationToken>,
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
            sess_prop_token: None,
            sess_pb_token: None,
            sess_tl_token: None,
        }
    }

    fn detach_session_events(&mut self) {
        if let Some(old_sess) = self.subscribed_session.take() {
            if let Some(t) = self.sess_prop_token.take() {
                let _ = old_sess.RemoveMediaPropertiesChanged(t);
            }
            if let Some(t) = self.sess_pb_token.take() {
                let _ = old_sess.RemovePlaybackInfoChanged(t);
            }
            if let Some(t) = self.sess_tl_token.take() {
                let _ = old_sess.RemoveTimelinePropertiesChanged(t);
            }
        } else {
            self.sess_prop_token = None;
            self.sess_pb_token = None;
            self.sess_tl_token = None;
        }
        self.subscribed_app_id.clear();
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
        self.detach_session_events();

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

            let t1 = sess.MediaPropertiesChanged(&h_props).ok();
            let t2 = sess.PlaybackInfoChanged(&h_pb).ok();
            let t3 = sess.TimelinePropertiesChanged(&h_tl).ok();
            if t1.is_some() || t2.is_some() || t3.is_some() {
                self.subscribed_session = Some(sess);
                self.subscribed_app_id = next_id;
                self.sess_prop_token = t1;
                self.sess_pb_token = t2;
                self.sess_tl_token = t3;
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

    fn session_has_real_title(session: &GlobalSystemMediaTransportControlsSession) -> bool {
        session
            .TryGetMediaPropertiesAsync()
            .ok()
            .and_then(|op| wait_winrt_op(op, 250))
            .and_then(|props| props.Title().ok())
            .map(|t| !t.to_string().trim().is_empty())
            .unwrap_or(false)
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

        let cur_sess = self
            .manager
            .as_ref()
            .and_then(|mgr| mgr.GetCurrentSession().ok());
        let cur_id = cur_sess
            .as_ref()
            .and_then(|s| s.SourceAppUserModelId().ok())
            .map(|h| h.to_string());

        // When multiple sessions exist, prefer one with real metadata (non-empty title)
        // over empty/ghost background UWP/WebView sessions.
        if sessions.len() > 1 {
            let mut best: Option<(i32, GlobalSystemMediaTransportControlsSession)> = None;
            for s in &sessions {
                let is_playing = s
                    .GetPlaybackInfo()
                    .ok()
                    .and_then(|pb| pb.PlaybackStatus().ok())
                    .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
                    .unwrap_or(false);
                let has_title = Self::session_has_real_title(s);
                let is_cur = cur_id.as_deref().is_some_and(|cid| {
                    s.SourceAppUserModelId()
                        .map(|h| h.to_string() == cid)
                        .unwrap_or(false)
                });
                let score = match (has_title, is_playing) {
                    (true, true) => 40,
                    (true, false) => 25,
                    (false, true) => 10,
                    (false, false) => 0,
                } + if is_cur { 5 } else { 0 };
                if best.as_ref().map(|(bs, _)| score > *bs).unwrap_or(true) {
                    best = Some((score, s.clone()));
                }
            }
            if let Some((_, chosen)) = best {
                return (Some(chosen), count);
            }
        }

        if let Some(cur) = cur_sess {
            return (Some(cur), count.max(1));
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
                let raw_title = props
                    .Title()
                    .map(|s| s.to_string())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                let mut raw_artist = props
                    .Artist()
                    .map(|s| s.to_string())
                    .unwrap_or_default()
                    .trim()
                    .to_string();
                if raw_artist.is_empty() {
                    raw_artist = props
                        .AlbumArtist()
                        .map(|s| s.to_string())
                        .unwrap_or_default()
                        .trim()
                        .to_string();
                }

                // Suppress empty/ghost SMTC sessions (common from background UWP/Store/WebView apps)
                // that expose no title, no artist, and no real timeline duration.
                if raw_title.is_empty() && raw_artist.is_empty() && snap.duration_sec <= 0.0 {
                    let mut empty = if self.is_dashboard {
                        MediaSnapshot::default_dashboard()
                    } else {
                        MediaSnapshot::default_widget()
                    };
                    empty.session_count = snap.session_count;
                    return empty;
                }

                let artist = if raw_artist.is_empty() {
                    snap.source_app.clone()
                } else {
                    raw_artist
                };
                let title = if raw_title.is_empty() {
                    let lang = crate::suite_ipc::SuiteConfig::load().lang();
                    crate::i18n::tr(lang, "Без назви", "Untitled").to_string()
                } else {
                    raw_title.clone()
                };

                snap.title = title.clone();
                snap.artist = artist.clone();
                // Keep `track_key` empty for untitled sessions so Aether Island never pops up on ghost media
                snap.track_key = if raw_title.is_empty() {
                    String::new()
                } else {
                    format!("{}|{}|{}", title, artist, snap.source_app)
                };

                if !snap.track_key.is_empty()
                    && snap.track_key == self.last_track_key
                    && self.cached_thumb.is_some()
                {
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
            } else if snap.duration_sec <= 0.0 {
                let mut empty = if self.is_dashboard {
                    MediaSnapshot::default_dashboard()
                } else {
                    MediaSnapshot::default_widget()
                };
                empty.session_count = snap.session_count;
                return empty;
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

impl Drop for SmtcBridge {
    fn drop(&mut self) {
        self.detach_session_events();
        if let (Some(mgr), Some(tok)) = (self.manager.take(), self.mgr_event_token.take()) {
            let _ = mgr.RemoveCurrentSessionChanged(tok);
        }
    }
}

fn read_thumbnail_bytes(thumb_ref: &IRandomAccessStreamReference) -> Option<Vec<u8>> {
    let stream = wait_winrt_op(thumb_ref.OpenReadAsync().ok()?, 1100)?;
    let res = (|| -> Option<Vec<u8>> {
        let size = stream.Size().ok()?;
        if size == 0 || size > 8 * 1024 * 1024 {
            return None;
        }
        let len = size as u32;
        let input = stream.GetInputStreamAt(0).ok()?;
        let reader = DataReader::CreateDataReader(&input).ok()?;
        let read_res = (|| -> Option<Vec<u8>> {
            let load_op: IAsyncOperation<u32> = reader.LoadAsync(len).ok()?.cast().ok()?;
            let loaded = wait_winrt_op(load_op, 1100)?;
            if loaded == 0 {
                return None;
            }
            let mut buf = vec![0u8; loaded as usize];
            reader.ReadBytes(&mut buf).ok()?;
            Some(buf)
        })();
        let _ = reader.Close();
        let _ = input.Close();
        read_res
    })();
    let _ = stream.Close();
    res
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
    if lower.contains("zen") {
        return "ZEN".to_string();
    }
    if lower.contains("telegram") || lower.contains("ayugram") {
        return "TELEGRAM".to_string();
    }
    if lower.contains("whatsapp") {
        return "WHATSAPP".to_string();
    }
    if lower.contains("discord") || lower.contains("vesktop") {
        return "DISCORD".to_string();
    }
    if lower.contains("applemusic") || lower.contains("apple.music") {
        return "APPLE MUSIC".to_string();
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
    if lower.contains("vivaldi") {
        return "VIVALDI".to_string();
    }
    if lower.contains("vlc") {
        return "VLC".to_string();
    }
    if lower.contains("soundcloud") {
        return "SOUNDCLOUD".to_string();
    }
    if lower.contains("itunes") {
        return "ITUNES".to_string();
    }
    if lower.contains("foobar") {
        return "FOOBAR2000".to_string();
    }
    if lower.contains("aimp") {
        return "AIMP".to_string();
    }
    if lower.contains("potplayer") {
        return "POTPLAYER".to_string();
    }
    if lower.contains("photos") {
        return "PHOTOS".to_string();
    }
    if lower.contains("music") || lower.contains("zune") || lower.contains("mediaplayer") {
        return "MEDIA PLAYER".to_string();
    }

    // Handle UWP / MSIX AppUserModelIds (`Publisher.AppName_hash!App`) without collapsing to `"APP"`
    let candidate = if let Some(bang) = app_id.rfind('!') {
        let after = app_id[bang + 1..].trim();
        let after_low = after.to_ascii_lowercase();
        let generic_entry = after.is_empty()
            || matches!(
                after_low.as_str(),
                "app" | "application" | "main" | "default" | "uwp" | "client" | "desktop"
            );
        if generic_entry {
            let before = app_id[..bang].trim();
            // Strip MSIX `_<publisherId>` suffix
            let pkg = before.rfind('_').map(|i| &before[..i]).unwrap_or(before);
            pkg.rsplit('.').next().unwrap_or(pkg)
        } else {
            after
        }
    } else {
        let base = app_id
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(app_id);
        let no_ext = if base.to_ascii_lowercase().ends_with(".exe") {
            &base[..base.len() - 4]
        } else {
            base
        };
        if let Some(dot) = no_ext.rfind('.') {
            if dot > 0 && dot + 1 < no_ext.len() {
                &no_ext[dot + 1..]
            } else {
                no_ext
            }
        } else {
            no_ext
        }
    };

    let clean = candidate.trim();
    if clean.is_empty() || clean.eq_ignore_ascii_case("app") {
        return "MEDIA".to_string();
    }
    let out: String = clean.chars().take(14).collect();
    out.to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_source_app_handles_uwp_bang_app_aumids() {
        assert_eq!(
            format_source_app("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", true),
            "WHATSAPP"
        );
        assert_eq!(
            format_source_app("Microsoft.Windows.Photos_8wekyb3d8bbwe!App", true),
            "PHOTOS"
        );
        assert_eq!(
            format_source_app("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", true),
            "APPLE MUSIC"
        );
        assert_eq!(
            format_source_app("SomeVendor.CoolPlayer_1234567890abc!App", true),
            "COOLPLAYER"
        );
        assert_eq!(format_source_app("!App", true), "MEDIA");
        assert_eq!(format_source_app("C:\\Apps\\CustomPlayer.exe", true), "CUSTOMPLAYER");
    }
}
