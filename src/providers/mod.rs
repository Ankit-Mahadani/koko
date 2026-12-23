//! Event-driven Windows SMTC media provider and LRCLIB lyrics integration.

pub mod agent;
pub mod audio;
pub mod auth;
pub mod clipboard;
pub mod converter;
pub mod dev;
pub mod hud;
pub mod icons;
pub mod lyrics;
pub mod metrics;
pub mod net;
pub mod notifications;
pub mod privacy;
pub mod screentime;
pub mod stt;
pub mod updater;
pub mod voice;
pub mod weather;

use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus, MediaPropertiesChangedEventArgs,
    PlaybackInfoChangedEventArgs, SessionsChangedEventArgs, TimelinePropertiesChangedEventArgs,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use lyrics::TrackQuery;

const FILETIME_UNIX_DIFF_100NS: i64 = 116_444_736_000_000_000;

/// Current media playback snapshot shared with the UI thread.
#[derive(Debug, Clone)]
pub struct MediaSnapshot {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub is_playing: bool,
    pub duration_ms: i64,
    pub position_ms: i64,
    pub last_updated_100ns: i64,
    pub captured_at: Option<Instant>,
}

impl Default for MediaSnapshot {
    fn default() -> Self {
        Self {
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            is_playing: false,
            duration_ms: 0,
            position_ms: 0,
            last_updated_100ns: 0,
            captured_at: None,
        }
    }
}

impl PartialEq for MediaSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title
            && self.artist == other.artist
            && self.album == other.album
            && self.is_playing == other.is_playing
            && self.duration_ms == other.duration_ms
            && self.position_ms == other.position_ms
            && self.last_updated_100ns == other.last_updated_100ns
    }
}

impl Eq for MediaSnapshot {}

impl MediaSnapshot {
    /// Returns true if a track title is currently available.
    pub fn has_track(&self) -> bool {
        !self.title.is_empty()
    }

    /// Builds an LRCLIB query for the active track, if present.
    pub fn track_query(&self) -> Option<TrackQuery> {
        if !self.has_track() {
            return None;
        }
        Some(TrackQuery {
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            duration_s: (self.duration_ms / 1000).max(0) as u32,
        })
    }

    /// Estimates the current playback position in milliseconds using SMTC timeline extrapolation.
    pub fn estimated_position_ms(&self, now: Instant) -> i64 {
        if !self.has_track() {
            return 0;
        }
        let mut pos = self.position_ms;
        if self.is_playing {
            if self.last_updated_100ns > 0 {
                let elapsed_ms = (now_filetime_100ns() - self.last_updated_100ns) / 10_000;
                if elapsed_ms > 0 {
                    pos += elapsed_ms;
                }
            } else if let Some(captured) = self.captured_at {
                pos += now.duration_since(captured).as_millis() as i64;
            }
        }
        if self.duration_ms > 0 {
            pos.clamp(0, self.duration_ms)
        } else {
            pos.max(0)
        }
    }
}

/// Transport commands sent from the UI thread to the SMTC worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaCommand {
    TogglePlayPause,
    NextTrack,
    PrevTrack,
}

enum WorkerMsg {
    Refresh,
    Command(MediaCommand),
    Shutdown,
}

/// Owns the background SMTC listener thread and latest media snapshot.
pub struct MediaProvider {
    snapshot: Arc<Mutex<MediaSnapshot>>,
    tx: mpsc::Sender<WorkerMsg>,
    worker: Option<JoinHandle<()>>,
}

impl MediaProvider {
    /// Spawns the background WinRT SMTC listener and posts `notify_msg` to `hwnd` on changes.
    pub fn start(hwnd: HWND, notify_msg: u32) -> Self {
        let snapshot = Arc::new(Mutex::new(MediaSnapshot::default()));
        let (tx, rx) = mpsc::channel::<WorkerMsg>();

        let shared_snap = Arc::clone(&snapshot);
        let worker_tx = tx.clone();
        let hwnd_raw = hwnd.0 as isize;

        let worker = thread::Builder::new()
            .name("koko-smtc".to_string())
            .spawn(move || {
                run_smtc_worker(hwnd_raw, notify_msg, shared_snap, worker_tx, rx);
            })
            .ok();

        Self {
            snapshot,
            tx,
            worker,
        }
    }

    /// Returns a cloned copy of the latest media snapshot.
    pub fn snapshot(&self) -> MediaSnapshot {
        self.snapshot
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }

    /// Sends a transport control command asynchronously to the active SMTC session.
    pub fn send_command(&self, cmd: MediaCommand) {
        let _ = self.tx.send(WorkerMsg::Command(cmd));
    }
}

impl Drop for MediaProvider {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerMsg::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

struct WinRtGuard;

impl Drop for WinRtGuard {
    fn drop(&mut self) {
        // SAFETY: Matches `RoInitialize` on the same worker thread.
        unsafe { RoUninitialize() };
    }
}

struct SessionSub {
    session: GlobalSystemMediaTransportControlsSession,
    props_token: Option<i64>,
    playback_token: Option<i64>,
    timeline_token: Option<i64>,
}

impl SessionSub {
    fn unsubscribe(&mut self) {
        if let Some(token) = self.props_token.take() {
            let _ = self.session.RemoveMediaPropertiesChanged(token);
        }
        if let Some(token) = self.playback_token.take() {
            let _ = self.session.RemovePlaybackInfoChanged(token);
        }
        if let Some(token) = self.timeline_token.take() {
            let _ = self.session.RemoveTimelinePropertiesChanged(token);
        }
    }
}

impl Drop for SessionSub {
    fn drop(&mut self) {
        self.unsubscribe();
    }
}

fn now_filetime_100ns() -> i64 {
    let unix_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as i64)
        .unwrap_or(0);
    FILETIME_UNIX_DIFF_100NS + (unix_ns / 100)
}

fn run_smtc_worker(
    hwnd_raw: isize,
    notify_msg: u32,
    shared_snap: Arc<Mutex<MediaSnapshot>>,
    tx: mpsc::Sender<WorkerMsg>,
    rx: mpsc::Receiver<WorkerMsg>,
) {
    // SAFETY: Initializes WinRT MTA for this dedicated background thread.
    if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
        return;
    }
    let _winrt_guard = WinRtGuard;

    let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
        return;
    };
    let Ok(manager) = op.join() else {
        return;
    };

    let tx_cur = tx.clone();
    let cur_token = manager
        .CurrentSessionChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSessionManager,
            CurrentSessionChangedEventArgs,
        >::new(move |_, _| {
            let _ = tx_cur.send(WorkerMsg::Refresh);
            Ok(())
        }))
        .ok();

    let tx_sess = tx.clone();
    let sess_token = manager
        .SessionsChanged(&TypedEventHandler::<
            GlobalSystemMediaTransportControlsSessionManager,
            SessionsChangedEventArgs,
        >::new(move |_, _| {
            let _ = tx_sess.send(WorkerMsg::Refresh);
            Ok(())
        }))
        .ok();

    let mut active_sub: Option<SessionSub> = None;
    let mut last_snap = MediaSnapshot::default();

    refresh_and_notify(
        &manager,
        &mut active_sub,
        &mut last_snap,
        &shared_snap,
        &tx,
        hwnd_raw,
        notify_msg,
    );

    while let Ok(msg) = rx.recv() {
        match msg {
            WorkerMsg::Refresh => {
                // Drain coalesced refresh signals before querying WinRT once.
                let mut should_exit = false;
                while let Ok(extra) = rx.try_recv() {
                    match extra {
                        WorkerMsg::Shutdown => {
                            should_exit = true;
                            break;
                        }
                        WorkerMsg::Command(cmd) => {
                            execute_command(&manager, active_sub.as_ref(), cmd);
                        }
                        WorkerMsg::Refresh => {}
                    }
                }
                if should_exit {
                    break;
                }
                refresh_and_notify(
                    &manager,
                    &mut active_sub,
                    &mut last_snap,
                    &shared_snap,
                    &tx,
                    hwnd_raw,
                    notify_msg,
                );
            }
            WorkerMsg::Command(cmd) => {
                execute_command(&manager, active_sub.as_ref(), cmd);
            }
            WorkerMsg::Shutdown => break,
        }
    }

    drop(active_sub);
    if let Some(token) = cur_token {
        let _ = manager.RemoveCurrentSessionChanged(token);
    }
    if let Some(token) = sess_token {
        let _ = manager.RemoveSessionsChanged(token);
    }
}

fn pick_best_session(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
) -> Option<GlobalSystemMediaTransportControlsSession> {
    if let Ok(current) = manager.GetCurrentSession() {
        if is_session_playing(&current) {
            return Some(current);
        }
        if let Ok(sessions) = manager.GetSessions() {
            let count = sessions.Size().unwrap_or(0);
            for i in 0..count {
                if let Ok(s) = sessions.GetAt(i) {
                    if is_session_playing(&s) {
                        return Some(s);
                    }
                }
            }
        }
        return Some(current);
    }

    if let Ok(sessions) = manager.GetSessions() {
        let count = sessions.Size().unwrap_or(0);
        let mut fallback: Option<GlobalSystemMediaTransportControlsSession> = None;
        for i in 0..count {
            if let Ok(s) = sessions.GetAt(i) {
                if is_session_playing(&s) {
                    return Some(s);
                }
                if fallback.is_none() {
                    fallback = Some(s);
                }
            }
        }
        return fallback;
    }

    None
}

fn is_session_playing(session: &GlobalSystemMediaTransportControlsSession) -> bool {
    session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false)
}

fn refresh_and_notify(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    active_sub: &mut Option<SessionSub>,
    last_snap: &mut MediaSnapshot,
    shared_snap: &Arc<Mutex<MediaSnapshot>>,
    tx: &mpsc::Sender<WorkerMsg>,
    hwnd_raw: isize,
    notify_msg: u32,
) {
    let best = pick_best_session(manager);

    let same_session = match (&best, active_sub.as_ref()) {
        (Some(new_s), Some(old_sub)) => {
            let new_id = new_s.SourceAppUserModelId().ok();
            let old_id = old_sub.session.SourceAppUserModelId().ok();
            new_id.is_some() && new_id == old_id
        }
        (None, None) => true,
        _ => false,
    };

    if !same_session {
        *active_sub = None;
        if let Some(session) = best.as_ref() {
            let tx_props = tx.clone();
            let props_token = session
                .MediaPropertiesChanged(&TypedEventHandler::<
                    GlobalSystemMediaTransportControlsSession,
                    MediaPropertiesChangedEventArgs,
                >::new(move |_, _| {
                    let _ = tx_props.send(WorkerMsg::Refresh);
                    Ok(())
                }))
                .ok();

            let tx_pb = tx.clone();
            let playback_token = session
                .PlaybackInfoChanged(&TypedEventHandler::<
                    GlobalSystemMediaTransportControlsSession,
                    PlaybackInfoChangedEventArgs,
                >::new(move |_, _| {
                    let _ = tx_pb.send(WorkerMsg::Refresh);
                    Ok(())
                }))
                .ok();

            let tx_tl = tx.clone();
            let timeline_token = session
                .TimelinePropertiesChanged(&TypedEventHandler::<
                    GlobalSystemMediaTransportControlsSession,
                    TimelinePropertiesChangedEventArgs,
                >::new(move |_, _| {
                    let _ = tx_tl.send(WorkerMsg::Refresh);
                    Ok(())
                }))
                .ok();

            *active_sub = Some(SessionSub {
                session: session.clone(),
                props_token,
                playback_token,
                timeline_token,
            });
        }
    }

    let next_snap = match active_sub.as_ref() {
        Some(sub) => read_session_snapshot(&sub.session),
        None => MediaSnapshot::default(),
    };

    if next_snap != *last_snap {
        *last_snap = next_snap.clone();
        if let Ok(mut guard) = shared_snap.lock() {
            *guard = next_snap;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        // SAFETY: Posts a lightweight wakeup message to the live island window.
        let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };
    }
}

fn read_session_snapshot(session: &GlobalSystemMediaTransportControlsSession) -> MediaSnapshot {
    let status = session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .unwrap_or(GlobalSystemMediaTransportControlsSessionPlaybackStatus::Closed);

    if status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Closed
        || status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Stopped
    {
        return MediaSnapshot::default();
    }

    let is_playing = status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let Ok(op) = session.TryGetMediaPropertiesAsync() else {
        return MediaSnapshot::default();
    };
    let Ok(props) = op.join() else {
        return MediaSnapshot::default();
    };

    let title = props
        .Title()
        .map(|s| s.to_string_lossy().trim().to_string())
        .unwrap_or_default();
    let artist = props
        .Artist()
        .map(|s| s.to_string_lossy().trim().to_string())
        .unwrap_or_default();
    let album = props
        .AlbumTitle()
        .map(|s| s.to_string_lossy().trim().to_string())
        .unwrap_or_default();

    if title.is_empty() {
        return MediaSnapshot::default();
    }

    let (duration_ms, position_ms, last_updated_100ns) =
        if let Ok(tl) = session.GetTimelineProperties() {
            let dur = tl.EndTime().map(|t| t.duration / 10_000).unwrap_or(0);
            let pos = tl.Position().map(|t| t.duration / 10_000).unwrap_or(0);
            let upd = tl
                .LastUpdatedTime()
                .map(|dt| dt.universal_time)
                .unwrap_or(0);
            (dur.max(0), pos.max(0), upd)
        } else {
            (0, 0, 0)
        };

    MediaSnapshot {
        title,
        artist,
        album,
        is_playing,
        duration_ms,
        position_ms,
        last_updated_100ns,
        captured_at: Some(Instant::now()),
    }
}

fn execute_command(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    active_sub: Option<&SessionSub>,
    cmd: MediaCommand,
) {
    let session = active_sub
        .map(|sub| sub.session.clone())
        .or_else(|| pick_best_session(manager));
    let Some(session) = session else {
        return;
    };

    match cmd {
        MediaCommand::TogglePlayPause => {
            if let Ok(op) = session.TryTogglePlayPauseAsync() {
                let _ = op.join();
            }
        }
        MediaCommand::NextTrack => {
            if let Ok(op) = session.TrySkipNextAsync() {
                let _ = op.join();
            }
        }
        MediaCommand::PrevTrack => {
            if let Ok(op) = session.TrySkipPreviousAsync() {
                let _ = op.join();
            }
        }
    }
}
