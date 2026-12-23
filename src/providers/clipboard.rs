//! Event-driven Win32 Unicode text clipboard reader, writer, categorization, and 7-day history persistence.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

const CF_UNICODETEXT_ID: u32 = 13;
/// Retain clipboard history for the last 7 days.
pub const CLIP_RETENTION_SECS: u64 = 7 * 24 * 60 * 60;

/// Category used to group/filter clipboard history items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipKind {
    Text,
    Link,
    Photo,
}

impl ClipKind {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Text => "TXT",
            Self::Link => "URL",
            Self::Photo => "IMG",
        }
    }

    pub fn from_tag(s: &str) -> Self {
        match s {
            "URL" => Self::Link,
            "IMG" => Self::Photo,
            _ => Self::Text,
        }
    }
}

/// Persisted clipboard entry record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersistedClip {
    pub text: String,
    pub time_label: String,
    pub kind: ClipKind,
    pub ts_secs: u64,
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Classifies clipboard text as `Link`, `Photo`, or `Text`.
pub fn classify_clip(text: &str) -> ClipKind {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("www.")
    {
        return ClipKind::Link;
    }
    let is_img_ext = [
        ".png", ".jpg", ".jpeg", ".webp", ".gif", ".bmp", ".ico", ".avif", ".svg",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext));
    if is_img_ext || lower.starts_with("data:image/") {
        return ClipKind::Photo;
    }
    ClipKind::Text
}

fn clip_history_path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(PathBuf::from(appdata).join("Koko").join("clipboard_history.tsv"))
}

/// Loads clipboard entries from the last 7 days (automatically pruning older items).
pub fn load_clip_history() -> Vec<PersistedClip> {
    let Some(path) = clip_history_path() else {
        return Vec::new();
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let cutoff = now_unix_secs().saturating_sub(CLIP_RETENTION_SECS);
    let mut out = Vec::new();
    for line in content.lines() {
        let mut parts = line.splitn(4, '\t');
        let Some(ts_s) = parts.next() else { continue };
        let Some(kind_s) = parts.next() else { continue };
        let Some(time_label) = parts.next() else { continue };
        let Some(text) = parts.next() else { continue };
        let Ok(ts_secs) = ts_s.parse::<u64>() else {
            continue;
        };
        if ts_secs < cutoff || text.is_empty() {
            continue;
        }
        out.push(PersistedClip {
            text: text.to_string(),
            time_label: time_label.to_string(),
            kind: ClipKind::from_tag(kind_s),
            ts_secs,
        });
    }
    out
}

/// Persists clipboard entries from the last 7 days to `%APPDATA%\Koko\clipboard_history.tsv`.
pub fn save_clip_history(items: &[PersistedClip]) {
    let Some(path) = clip_history_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let cutoff = now_unix_secs().saturating_sub(CLIP_RETENTION_SECS);
    let mut buf = String::new();
    for item in items.iter().take(200) {
        if item.ts_secs < cutoff {
            continue;
        }
        let clean_text = item.text.replace(['\t', '\r', '\n'], " ");
        let clean_time = item.time_label.replace(['\t', '\r', '\n'], " ");
        buf.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            item.ts_secs,
            item.kind.tag(),
            clean_time,
            clean_text
        ));
    }
    let _ = std::fs::write(path, buf);
}

/// Reads current `CF_UNICODETEXT` from the Windows clipboard, truncated to 180 chars.
pub fn read_clipboard_text(hwnd: HWND) -> Option<String> {
    if unsafe { OpenClipboard(Some(hwnd)) }.is_err() {
        return None;
    }

    let result = unsafe {
        GetClipboardData(CF_UNICODETEXT_ID).ok().and_then(|handle| {
            let hglobal = HGLOBAL(handle.0);
            let ptr = GlobalLock(hglobal) as *const u16;
            if ptr.is_null() {
                return None;
            }
            let mut len = 0usize;
            while len < 512 && *ptr.add(len) != 0 {
                len += 1;
            }
            let slice = std::slice::from_raw_parts(ptr, len);
            let text = String::from_utf16_lossy(slice)
                .replace(['\r', '\n', '\t'], " ")
                .trim()
                .to_string();
            let _ = GlobalUnlock(hglobal);
            if text.is_empty() {
                None
            } else {
                Some(text.chars().take(180).collect())
            }
        })
    };

    let _ = unsafe { CloseClipboard() };
    result
}

/// Copies `text` back onto the Windows clipboard as `CF_UNICODETEXT`.
pub fn write_clipboard_text(hwnd: HWND, text: &str) -> bool {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let byte_len = wide.len() * std::mem::size_of::<u16>();

    let Ok(hmem) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, byte_len) }) else {
        return false;
    };
    let dst = unsafe { GlobalLock(hmem) } as *mut u16;
    if dst.is_null() {
        return false;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
        let _ = GlobalUnlock(hmem);
    }

    if unsafe { OpenClipboard(Some(hwnd)) }.is_err() {
        return false;
    }
    let _ = unsafe { EmptyClipboard() };
    let ok = unsafe { SetClipboardData(CF_UNICODETEXT_ID, Some(HANDLE(hmem.0))) }.is_ok();
    let _ = unsafe { CloseClipboard() };
    ok
}
