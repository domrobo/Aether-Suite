//! Unified Event-Driven WinRT SMTC MediaHub.
//! Replaces 3 separate polling loops (Widget, Control Center, Aether Island) with a single
//! shared MTA worker driven by WinRT `CurrentSessionChanged` / `MediaPropertiesChanged` /
//! `PlaybackInfoChanged` / `TimelinePropertiesChanged` events plus a low-frequency fallback.
//!
//! In Single-Process Mode, all modules share ONE `Arc<SharedMedia>` snapshot and ONE WinRT
//! SMTC session manager; in Multi-Process Mode each process still benefits from event-driven
//! instant updates and `thumb_hash` deduplication.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::core::render_cache::fnv1a_64;
use crate::smtc::{MediaSnapshot, SmtcBridge};

#[derive(Clone)]
pub struct SharedMedia {
    pub snap: MediaSnapshot,
    pub thumb_hash: u64,
    pub version: u64,
}

impl Default for SharedMedia {
    fn default() -> Self {
        Self {
            snap: MediaSnapshot::default_widget(),
            thumb_hash: 0,
            version: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MediaCmd {
    Refresh,
    Prev,
    TogglePlay,
    Next,
    Seek(f64),
    CycleSession,
}

/// ISP read-only view of the active media snapshot.
pub trait MediaReader: Send + Sync {
    fn latest(&self) -> Arc<SharedMedia>;
}

/// ISP write-only command sink for media playback actions.
pub trait MediaControls: Send + Sync {
    fn send(&self, cmd: MediaCmd);
}

enum HubMsg {
    Cmd(MediaCmd),
    WinRtEvent,
}

#[derive(Clone, Copy)]
struct Subscriber {
    id: u64,
    hwnd: isize,
    notify_msg: u32,
}

pub struct MediaSubGuard {
    id: u64,
}

impl Drop for MediaSubGuard {
    fn drop(&mut self) {
        MediaHub::global().unsubscribe(self.id);
    }
}

pub struct MediaHub {
    tx: mpsc::Sender<HubMsg>,
    latest: Arc<RwLock<Arc<SharedMedia>>>,
    subs: Arc<Mutex<Vec<Subscriber>>>,
    next_sub_id: AtomicU64,
}

static GLOBAL_HUB: OnceLock<MediaHub> = OnceLock::new();

impl MediaHub {
    pub fn global() -> &'static Self {
        GLOBAL_HUB.get_or_init(Self::spawn)
    }

    fn spawn() -> Self {
        let (tx, rx) = mpsc::channel::<HubMsg>();
        let latest = Arc::new(RwLock::new(Arc::new(SharedMedia::default())));
        let subs: Arc<Mutex<Vec<Subscriber>>> = Arc::new(Mutex::new(Vec::new()));

        let latest_w = Arc::clone(&latest);
        let subs_w = Arc::clone(&subs);
        let event_tx = tx.clone();

        std::thread::Builder::new()
            .name("aether-media-hub".to_string())
            .spawn(move || {
                // Keep thread in implicit MTA so WinRT async thumbnail & property ops never deadlock!
                let mut bridge = SmtcBridge::new(false);
                let notify_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                    let _ = event_tx.send(HubMsg::WinRtEvent);
                });
                bridge.attach_events(Arc::clone(&notify_cb));

                let mut version: u64 = 0;
                let mut last_track_key = String::new();
                let mut last_thumb_hash: u64 = 0;
                let mut last_playing = false;
                let mut last_duration = 0.0f64;
                let mut last_pos_bucket: i64 = -1;
                let mut last_sessions: usize = 0;
                let mut waiting_thumb_retries: u8 = 0;

                let publish = |snap: MediaSnapshot,
                               ver: &mut u64,
                               ltk: &mut String,
                               lth: &mut u64,
                               lpl: &mut bool,
                               ldur: &mut f64,
                               lpos: &mut i64,
                               lses: &mut usize,
                               force: bool| {
                    let th = snap
                        .thumb_bytes
                        .as_deref()
                        .map(fnv1a_64)
                        .unwrap_or(0);
                    let pos_bucket = (snap.position_sec / 2.0).floor() as i64;
                    let changed = force
                        || snap.track_key != *ltk
                        || th != *lth
                        || snap.is_playing != *lpl
                        || (snap.duration_sec - *ldur).abs() > 0.5
                        || snap.session_count != *lses
                        || (pos_bucket - *lpos).abs() >= 2;

                    if !changed {
                        return;
                    }
                    *ver += 1;
                    *ltk = snap.track_key.clone();
                    *lth = th;
                    *lpl = snap.is_playing;
                    *ldur = snap.duration_sec;
                    *lpos = pos_bucket;
                    *lses = snap.session_count;

                    let shared = Arc::new(SharedMedia {
                        snap,
                        thumb_hash: th,
                        version: *ver,
                    });
                    if let Ok(mut g) = latest_w.write() {
                        *g = shared;
                    }
                    if let Ok(list) = subs_w.lock() {
                        for sub in list.iter() {
                            if sub.hwnd != 0 && sub.notify_msg != 0 {
                                unsafe {
                                    let _ = PostMessageW(
                                        HWND(sub.hwnd as *mut c_void),
                                        sub.notify_msg,
                                        WPARAM(*ver as usize),
                                        LPARAM(0),
                                    );
                                }
                            }
                        }
                    }
                };

                // Initial poll
                let init_snap = bridge.poll();
                if init_snap.has_session && init_snap.thumb_bytes.is_none() {
                    waiting_thumb_retries = 5;
                }
                publish(
                    init_snap,
                    &mut version,
                    &mut last_track_key,
                    &mut last_thumb_hash,
                    &mut last_playing,
                    &mut last_duration,
                    &mut last_pos_bucket,
                    &mut last_sessions,
                    true,
                );

                loop {
                    let timeout = if waiting_thumb_retries > 0 {
                        Duration::from_millis(360)
                    } else if last_playing {
                        // Gentle timeline sync fallback while playing (events handle instant track/play changes)
                        Duration::from_millis(2800)
                    } else {
                        // Almost silent when paused or no media
                        Duration::from_millis(5000)
                    };

                    let mut force_publish = false;
                    let mut got_event = false;

                    match rx.recv_timeout(timeout) {
                        Ok(first_msg) => {
                            let mut pending_cmd: Option<MediaCmd> = None;
                            match first_msg {
                                HubMsg::Cmd(c) => pending_cmd = Some(c),
                                HubMsg::WinRtEvent => got_event = true,
                            }
                            // Coalesce rapid WinRT event bursts (~40ms window) so track switches do 1 poll
                            if got_event && pending_cmd.is_none() {
                                let deadline = Instant::now() + Duration::from_millis(40);
                                while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
                                    match rx.recv_timeout(rem) {
                                        Ok(HubMsg::Cmd(c)) => {
                                            pending_cmd = Some(c);
                                            break;
                                        }
                                        Ok(HubMsg::WinRtEvent) => continue,
                                        Err(_) => break,
                                    }
                                }
                            } else {
                                while let Ok(next_msg) = rx.try_recv() {
                                    if let HubMsg::Cmd(c) = next_msg {
                                        if !matches!(c, MediaCmd::Refresh) {
                                            pending_cmd = Some(c);
                                        }
                                    }
                                }
                            }

                            if let Some(cmd) = pending_cmd {
                                force_publish = true;
                                match cmd {
                                    MediaCmd::Refresh => {}
                                    MediaCmd::Prev => {
                                        bridge.prev_track();
                                        std::thread::sleep(Duration::from_millis(160));
                                    }
                                    MediaCmd::TogglePlay => {
                                        bridge.toggle_play_pause();
                                        std::thread::sleep(Duration::from_millis(140));
                                    }
                                    MediaCmd::Next => {
                                        bridge.next_track();
                                        std::thread::sleep(Duration::from_millis(160));
                                    }
                                    MediaCmd::Seek(sec) => {
                                        bridge.seek_to_seconds(sec);
                                        std::thread::sleep(Duration::from_millis(100));
                                    }
                                    MediaCmd::CycleSession => {
                                        bridge.cycle_session();
                                        std::thread::sleep(Duration::from_millis(100));
                                    }
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }

                    // Re-attach session events if active session changed
                    bridge.refresh_event_subscriptions(&notify_cb);

                    let snap = bridge.poll();
                    if snap.has_session && snap.thumb_bytes.is_none() {
                        if snap.track_key != last_track_key || got_event {
                            waiting_thumb_retries = 6;
                        } else if waiting_thumb_retries > 0 {
                            waiting_thumb_retries -= 1;
                        }
                    } else {
                        waiting_thumb_retries = 0;
                    }

                    publish(
                        snap,
                        &mut version,
                        &mut last_track_key,
                        &mut last_thumb_hash,
                        &mut last_playing,
                        &mut last_duration,
                        &mut last_pos_bucket,
                        &mut last_sessions,
                        force_publish || got_event,
                    );
                }
            })
            .expect("spawn aether-media-hub");

        Self {
            tx,
            latest,
            subs,
            next_sub_id: AtomicU64::new(1),
        }
    }

    pub fn subscribe(&self, hwnd: HWND, notify_msg: u32) -> MediaSubGuard {
        let id = self.next_sub_id.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut list) = self.subs.lock() {
            list.push(Subscriber {
                id,
                hwnd: hwnd.0 as isize,
                notify_msg,
            });
        }
        // Immediately wake subscriber with current snapshot
        if !hwnd.0.is_null() && notify_msg != 0 {
            let ver = self.latest().version;
            unsafe {
                let _ = PostMessageW(hwnd, notify_msg, WPARAM(ver as usize), LPARAM(0));
            }
        }
        MediaSubGuard { id }
    }

    fn unsubscribe(&self, id: u64) {
        if let Ok(mut list) = self.subs.lock() {
            list.retain(|s| s.id != id);
        }
    }

    pub fn latest(&self) -> Arc<SharedMedia> {
        self.latest
            .read()
            .map(|g| Arc::clone(&g))
            .unwrap_or_else(|_| Arc::new(SharedMedia::default()))
    }

    pub fn send(&self, cmd: MediaCmd) {
        let _ = self.tx.send(HubMsg::Cmd(cmd));
    }
}

impl MediaReader for MediaHub {
    fn latest(&self) -> Arc<SharedMedia> {
        MediaHub::latest(self)
    }
}

impl MediaControls for MediaHub {
    fn send(&self, cmd: MediaCmd) {
        MediaHub::send(self, cmd)
    }
}
