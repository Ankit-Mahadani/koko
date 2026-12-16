//! Mandatory GitHub Releases auto-updater powered by WinHTTP + SHA-256 verification.

use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::net::{json_string_field, json_u64_field, winhttp_download_https, winhttp_get};

pub const GITHUB_REPO: &str = "Ankit-Mahadani/koko";
pub const RELEASES_PAGE_URL: &str = "https://github.com/Ankit-Mahadani/koko/releases/latest";
pub const LOCAL_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const LOCAL_BUILD_REV_STR: &str = env!("KOKO_BUILD_REV");
pub const LOCAL_GIT_SHA: &str = env!("KOKO_GIT_SHA");

const MANIFEST_URL: &str =
    "https://github.com/Ankit-Mahadani/koko/releases/latest/download/manifest.json";
const UPDATE_POLL_SECS: u64 = 90; // Auto-check every 90 seconds for newly pushed GitHub releases
const MAX_MANIFEST_BYTES: usize = 32 * 1024;
const MAX_EXE_BYTES: usize = 24 * 1024 * 1024;
const MIN_EXE_BYTES: usize = 200 * 1024;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Metadata describing the latest published GitHub Release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub build_rev: u64,
    pub tag: String,
    pub sha: String,
    pub sha256: Option<String>,
    pub download_url: String,
}

/// Lifecycle state for mandatory release checks and self-updating.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Required(ReleaseInfo),
    Downloading {
        info: ReleaseInfo,
        bytes_done: usize,
    },
    Installing(ReleaseInfo),
    ReadyToRestart,
    Failed {
        info: Option<ReleaseInfo>,
        message: String,
    },
}

impl UpdateState {
    /// Returns true when the app MUST stay locked until the user installs the release.
    pub fn is_blocking(&self) -> bool {
        matches!(
            self,
            Self::Required(_)
                | Self::Downloading { .. }
                | Self::Installing(_)
                | Self::ReadyToRestart
                | Self::Failed { info: Some(_), .. }
        )
    }

    /// Returns the target release info if an update is pending or installing.
    pub fn pending_release(&self) -> Option<&ReleaseInfo> {
        match self {
            Self::Required(info)
            | Self::Downloading { info, .. }
            | Self::Installing(info) => Some(info),
            Self::Failed { info: Some(info), .. } => Some(info),
            _ => None,
        }
    }
}

enum WorkerCmd {
    CheckNow,
    InstallNow,
    Shutdown,
}

/// Owns the background `koko-updater` worker thread.
pub struct UpdateProvider {
    shared: Arc<Mutex<UpdateState>>,
    tx: mpsc::Sender<WorkerCmd>,
    worker: Option<JoinHandle<()>>,
}

impl UpdateProvider {
    /// Cleans up leftover `koko.old.exe` from a previous self-update, then starts background checks.
    pub fn start(hwnd: HWND, notify_msg: u32) -> Self {
        cleanup_old_binary();
        let shared = Arc::new(Mutex::new(UpdateState::Idle));
        let (tx, rx) = mpsc::channel::<WorkerCmd>();
        let shared_worker = Arc::clone(&shared);
        let hwnd_raw = hwnd.0 as isize;

        let worker = thread::Builder::new()
            .name("koko-updater".to_string())
            .spawn(move || {
                run_updater_worker(hwnd_raw, notify_msg, shared_worker, rx);
            })
            .ok();

        Self { shared, tx, worker }
    }

    /// Triggers an immediate manifest check against GitHub Releases.
    pub fn check_now(&self) {
        let _ = self.tx.send(WorkerCmd::CheckNow);
    }

    /// Downloads and installs the required release, then requests restart.
    pub fn install_now(&self) {
        let _ = self.tx.send(WorkerCmd::InstallNow);
    }

    /// Returns a cloned copy of the current update state.
    pub fn state(&self) -> UpdateState {
        self.shared
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

impl Drop for UpdateProvider {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerCmd::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

/// Returns numeric compile-time build revision (`git rev-list --count HEAD`).
pub fn local_build_rev() -> u64 {
    LOCAL_BUILD_REV_STR.trim().parse::<u64>().unwrap_or(1)
}

/// Returns formatted local build string (`v0.1.0.12 • abc1234`).
pub fn local_tag_display() -> String {
    format!("v{LOCAL_VERSION}.{} \u{2022} {LOCAL_GIT_SHA}", local_build_rev())
}

fn run_updater_worker(
    hwnd_raw: isize,
    notify_msg: u32,
    shared: Arc<Mutex<UpdateState>>,
    rx: mpsc::Receiver<WorkerCmd>,
) {
    perform_check(&shared, hwnd_raw, notify_msg);

    loop {
        let cmd = match rx.recv_timeout(Duration::from_secs(UPDATE_POLL_SECS)) {
            Ok(c) => c,
            Err(mpsc::RecvTimeoutError::Timeout) => WorkerCmd::CheckNow,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        match cmd {
            WorkerCmd::CheckNow => {
                let already_busy = shared
                    .lock()
                    .map(|g| {
                        matches!(
                            *g,
                            UpdateState::Downloading { .. }
                                | UpdateState::Installing(_)
                                | UpdateState::ReadyToRestart
                        )
                    })
                    .unwrap_or(false);
                if !already_busy {
                    perform_check(&shared, hwnd_raw, notify_msg);
                }
            }
            WorkerCmd::InstallNow => {
                let target = shared
                    .lock()
                    .ok()
                    .and_then(|g| g.pending_release().cloned());
                if let Some(info) = target {
                    perform_install(info, &shared, hwnd_raw, notify_msg);
                } else {
                    perform_check(&shared, hwnd_raw, notify_msg);
                }
            }
            WorkerCmd::Shutdown => break,
        }
    }
}

fn set_state(shared: &Arc<Mutex<UpdateState>>, hwnd_raw: isize, notify_msg: u32, next: UpdateState) {
    if let Ok(mut guard) = shared.lock() {
        *guard = next;
    }
    post_notify(hwnd_raw, notify_msg);
}

fn post_notify(hwnd_raw: isize, notify_msg: u32) {
    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };
}

fn perform_check(shared: &Arc<Mutex<UpdateState>>, hwnd_raw: isize, notify_msg: u32) {
    let prev_pending = shared
        .lock()
        .ok()
        .and_then(|g| g.pending_release().cloned());

    set_state(shared, hwnd_raw, notify_msg, UpdateState::Checking);

    let remote = fetch_latest_release();
    match remote {
        Some(info) => {
            if is_newer_release(LOCAL_VERSION, local_build_rev(), &info.version, info.build_rev) {
                set_state(shared, hwnd_raw, notify_msg, UpdateState::Required(info));
            } else {
                set_state(shared, hwnd_raw, notify_msg, UpdateState::UpToDate);
            }
        }
        None => {
            if let Some(info) = prev_pending {
                set_state(shared, hwnd_raw, notify_msg, UpdateState::Required(info));
            } else {
                set_state(shared, hwnd_raw, notify_msg, UpdateState::Idle);
            }
        }
    }
}

fn fetch_latest_release() -> Option<ReleaseInfo> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let fresh_manifest_url = format!("{MANIFEST_URL}?ts={ts}");
    if let Some((status, bytes)) =
        winhttp_download_https(&fresh_manifest_url, MAX_MANIFEST_BYTES, |_| {})
    {
        if status == 200 {
            if let Ok(text) = String::from_utf8(bytes) {
                if let Some(info) = parse_manifest(&text) {
                    return Some(info);
                }
            }
        }
    }

    // Fallback to GitHub Releases API in case manifest.json was not attached on a manual tag.
    let api_path = format!("/repos/{GITHUB_REPO}/releases/latest");
    let (status, json) = winhttp_get("api.github.com", &api_path, 64 * 1024)?;
    if status != 200 {
        return None;
    }
    parse_github_release_fallback(&json)
}

fn perform_install(
    info: ReleaseInfo,
    shared: &Arc<Mutex<UpdateState>>,
    hwnd_raw: isize,
    notify_msg: u32,
) {
    set_state(
        shared,
        hwnd_raw,
        notify_msg,
        UpdateState::Downloading {
            info: info.clone(),
            bytes_done: 0,
        },
    );

    let mut last_reported = 0usize;
    let download = winhttp_download_https(&info.download_url, MAX_EXE_BYTES, |done| {
        if done.saturating_sub(last_reported) >= 64 * 1024 {
            last_reported = done;
            set_state(
                shared,
                hwnd_raw,
                notify_msg,
                UpdateState::Downloading {
                    info: info.clone(),
                    bytes_done: done,
                },
            );
        }
    });

    let Some((status, bytes)) = download else {
        set_state(
            shared,
            hwnd_raw,
            notify_msg,
            UpdateState::Failed {
                info: Some(info),
                message: "Download failed (check internet connection)".to_string(),
            },
        );
        return;
    };

    if status != 200 || bytes.len() < MIN_EXE_BYTES || !bytes.starts_with(b"MZ") {
        set_state(
            shared,
            hwnd_raw,
            notify_msg,
            UpdateState::Failed {
                info: Some(info),
                message: format!("Invalid release binary (HTTP {status})"),
            },
        );
        return;
    }

    if let Some(ref expected) = info.sha256 {
        let actual = sha256_hex(&bytes);
        if !actual.eq_ignore_ascii_case(expected.trim()) {
            set_state(
                shared,
                hwnd_raw,
                notify_msg,
                UpdateState::Failed {
                    info: Some(info),
                    message: "SHA-256 verification failed".to_string(),
                },
            );
            return;
        }
    }

    set_state(
        shared,
        hwnd_raw,
        notify_msg,
        UpdateState::Installing(info.clone()),
    );

    match replace_self_and_relaunch(&bytes) {
        Ok(()) => {
            set_state(shared, hwnd_raw, notify_msg, UpdateState::ReadyToRestart);
        }
        Err(err) => {
            set_state(
                shared,
                hwnd_raw,
                notify_msg,
                UpdateState::Failed {
                    info: Some(info),
                    message: err,
                },
            );
        }
    }
}

fn replace_self_and_relaunch(new_bytes: &[u8]) -> Result<(), String> {
    let cur_exe = std::env::current_exe().map_err(|_| "Cannot locate koko.exe".to_string())?;
    let new_exe = cur_exe.with_file_name("koko.new.exe");
    let old_exe = cur_exe.with_file_name("koko.old.exe");

    if fs::write(&new_exe, new_bytes).is_ok() {
        let _ = fs::remove_file(&old_exe);
        if fs::rename(&cur_exe, &old_exe).is_ok() {
            if fs::rename(&new_exe, &cur_exe).is_ok() {
                if Command::new(&cur_exe).spawn().is_ok() {
                    return Ok(());
                }
            }
            let _ = fs::rename(&old_exe, &cur_exe);
        }
        let _ = fs::remove_file(&new_exe);
    }

    // Fallback when executable directory requires delayed swap via detached hidden script.
    let stage_exe = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Koko")
        .join("koko.new.exe");
    if let Some(parent) = stage_exe.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(&stage_exe, new_bytes).map_err(|_| "Cannot write update file".to_string())?;

    let src = escape_cmd_path(&stage_exe);
    let dst = escape_cmd_path(&cur_exe);
    let script = format!(
        "ping -n 2 127.0.0.1 >nul & move /y \"{src}\" \"{dst}\" >nul & start \"\" \"{dst}\""
    );
    Command::new("cmd.exe")
        .args(["/C", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|_| "Failed to launch updater helper".to_string())?;
    Ok(())
}

fn escape_cmd_path(path: &Path) -> String {
    path.to_string_lossy().replace('"', "")
}

fn cleanup_old_binary() {
    if let Ok(cur) = std::env::current_exe() {
        let old = cur.with_file_name("koko.old.exe");
        let new = cur.with_file_name("koko.new.exe");
        let _ = fs::remove_file(old);
        let _ = fs::remove_file(new);
    }
}

/// Parses `manifest.json` uploaded by the GitHub release workflow.
pub fn parse_manifest(json: &str) -> Option<ReleaseInfo> {
    let version = json_string_field(json, "version")?;
    let build_rev = json_u64_field(json, "build_rev").unwrap_or(0);
    let tag = json_string_field(json, "tag").unwrap_or_else(|| format!("v{version}.{build_rev}"));
    let sha = json_string_field(json, "sha").unwrap_or_default();
    let sha256 = json_string_field(json, "sha256").filter(|s| s.len() == 64);
    let download_url = json_string_field(json, "download_url")?;
    if !download_url.starts_with("https://") {
        return None;
    }
    Some(ReleaseInfo {
        version,
        build_rev,
        tag,
        sha,
        sha256,
        download_url,
    })
}

fn parse_github_release_fallback(json: &str) -> Option<ReleaseInfo> {
    let tag = json_string_field(json, "tag_name")?;
    let clean = tag.trim().trim_start_matches(['v', 'V']);
    let parts: Vec<&str> = clean.split('.').collect();
    let version = if parts.len() >= 3 {
        format!("{}.{}.{}", parts[0], parts[1], parts[2])
    } else {
        clean.to_string()
    };
    let build_rev = parts
        .get(3)
        .and_then(|p| p.parse::<u64>().ok())
        .unwrap_or(0);
    let download_url = format!(
        "https://github.com/{GITHUB_REPO}/releases/download/{tag}/koko.exe"
    );
    Some(ReleaseInfo {
        version,
        build_rev,
        tag,
        sha: String::new(),
        sha256: None,
        download_url,
    })
}

/// Parses `"major.minor.patch"` into a sortable tuple.
pub fn parse_semver(ver: &str) -> (u64, u64, u64) {
    let mut parts = ver
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|p| {
            p.chars()
                .take_while(|c| c.is_ascii_digit())
                .collect::<String>()
                .parse::<u64>()
                .unwrap_or(0)
        });
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

/// Returns true when the GitHub release represents a newer version or newer main push revision.
pub fn is_newer_release(local_ver: &str, local_rev: u64, remote_ver: &str, remote_rev: u64) -> bool {
    let lv = parse_semver(local_ver);
    let rv = parse_semver(remote_ver);
    rv > lv || (rv == lv && remote_rev > local_rev)
}

/// Pure-Rust SHA-256 digest returned as 64 lowercase hex characters.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            let j = i * 4;
            w[i] = u32::from_be_bytes([chunk[j], chunk[j + 1], chunk[j + 2], chunk[j + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        let vals = [a, b, c, d, e, f, g, hh];
        for (slot, delta) in h.iter_mut().zip(vals) {
            *slot = slot.wrapping_add(delta);
        }
    }

    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{word:08x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_and_build_revisions() {
        assert!(is_newer_release("0.1.0", 5, "0.1.0", 6));
        assert!(is_newer_release("0.1.0", 99, "0.2.0", 1));
        assert!(!is_newer_release("0.1.0", 6, "0.1.0", 6));
        assert!(!is_newer_release("0.2.0", 1, "0.1.0", 50));
    }

    #[test]
    fn parses_release_manifest_json() {
        let json = r#"{
            "version": "0.1.0",
            "build_rev": 14,
            "tag": "v0.1.0.14",
            "sha": "deadbee",
            "mandatory": true,
            "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            "download_url": "https://github.com/Ankit-Mahadani/koko/releases/download/v0.1.0.14/koko.exe"
        }"#;
        let info = parse_manifest(json).expect("manifest should parse");
        assert_eq!(info.version, "0.1.0");
        assert_eq!(info.build_rev, 14);
        assert_eq!(info.tag, "v0.1.0.14");
        assert!(info.sha256.is_some());
    }

    #[test]
    fn computes_rfc_sha256_vector() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
