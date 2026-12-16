//! Screen time tracking, running AI app detection, and Codex local rate-limit inspection.

use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use windows::core::w;
use windows::Win32::Foundation::{CloseHandle, FreeLibrary};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use super::net::find_json_value_start;

fn is_background_helper_stem(lower: &str) -> bool {
    lower.contains("sandbox")
        || lower.contains("crashpad")
        || lower.contains("updater")
        || lower.contains("-service")
        || lower.contains("_service")
        || lower.ends_with("service")
        || lower.ends_with("helper")
}

/// Recognizes known AI model apps, coding agents, and local LLM runners by executable stem.
pub fn classify_ai_app(exe_stem: &str) -> Option<&'static str> {
    let lower = exe_stem.to_ascii_lowercase();
    if is_background_helper_stem(&lower) {
        return None;
    }
    if lower.contains("antigravity") {
        Some("Antigravity")
    } else if lower.contains("codex") {
        Some("Codex")
    } else if lower.contains("opencode") {
        Some("OpenCode")
    } else if lower.contains("claude") {
        Some("Claude")
    } else if lower.contains("cursor") {
        Some("Cursor")
    } else if lower.contains("windsurf") {
        Some("Windsurf")
    } else if lower.contains("ollama") {
        Some("Ollama")
    } else if lower.contains("lm studio") || lower.contains("lmstudio") {
        Some("LM Studio")
    } else if lower.contains("chatgpt") {
        Some("ChatGPT")
    } else if lower.contains("gemini") {
        Some("Gemini")
    } else if lower.contains("aider") {
        Some("Aider")
    } else if lower.contains("copilot") {
        Some("Copilot")
    } else {
        None
    }
}

/// Recognizes popular PC games and game clients by executable stem for play-time reactions.
pub fn classify_game_app(exe_stem: &str) -> Option<&'static str> {
    let lower = exe_stem.to_ascii_lowercase();
    let table: &[(&str, &str)] = &[
        ("valorant", "Valorant"),
        ("cs2", "CS2"),
        ("csgo", "CS:GO"),
        ("fortnite", "Fortnite"),
        ("minecraft", "Minecraft"),
        ("javaw", "Minecraft"),
        ("roblox", "Roblox"),
        ("gta", "GTA"),
        ("eldenring", "Elden Ring"),
        ("league", "League of Legends"),
        ("dota2", "Dota 2"),
        ("r5apex", "Apex Legends"),
        ("overwatch", "Overwatch"),
        ("cyberpunk", "Cyberpunk 2077"),
        ("genshin", "Genshin Impact"),
        ("starrail", "Honkai Star Rail"),
        ("wuthering", "Wuthering Waves"),
        ("rocketleague", "Rocket League"),
        ("tslgame", "PUBG"),
        ("palworld", "Palworld"),
        ("witcher3", "The Witcher 3"),
        ("helldivers", "Helldivers 2"),
        ("bg3", "Baldur's Gate 3"),
        ("hollow_knight", "Hollow Knight"),
        ("stardew", "Stardew Valley"),
        ("terraria", "Terraria"),
        ("marvel-win64", "Marvel Rivals"),
        ("fc24", "EA FC"),
        ("fc25", "EA FC"),
        ("fifa", "FIFA"),
        ("sekiro", "Sekiro"),
        ("forzahorizon", "Forza Horizon"),
    ];
    table
        .iter()
        .find(|(needle, _)| lower.contains(needle))
        .map(|(_, label)| *label)
}

/// Scans running Windows processes once and returns normalized display names of active AI apps.
pub fn scan_running_ai_apps() -> HashSet<String> {
    let mut found = HashSet::new();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return found;
    };

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    let mut ok = unsafe { Process32FirstW(snap, &mut entry) }.is_ok();
    while ok {
        let len = entry
            .szExeFile
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.szExeFile.len());
        let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]);
        let stem = Path::new(&exe_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&exe_name);
        if let Some(ai_name) = classify_ai_app(stem) {
            found.insert(ai_name.to_string());
        }
        ok = unsafe { Process32NextW(snap, &mut entry) }.is_ok();
    }

    let _ = unsafe { CloseHandle(snap) };
    found
}

/// Normalizes an executable stem into a clean display label.
pub fn pretty_exe_label(stem: &str) -> String {
    if let Some(ai) = classify_ai_app(stem) {
        return ai.to_string();
    }
    let lower = stem.to_ascii_lowercase();
    match lower.as_str() {
        "code" => "VS Code".to_string(),
        "wt" | "windowsterminal" => "Terminal".to_string(),
        "msedge" => "Edge".to_string(),
        "chrome" => "Chrome".to_string(),
        "firefox" => "Firefox".to_string(),
        "spotify" => "Spotify".to_string(),
        "explorer" => "Explorer".to_string(),
        "notepad" => "Notepad".to_string(),
        "calc" | "calculatorapp" => "Calculator".to_string(),
        "powershell" | "pwsh" => "PowerShell".to_string(),
        _ => {
            let mut chars = stem.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => "App".to_string(),
            }
        }
    }
}

/// Formats seconds cleanly (`1h 12m`, `24m`, or `45s`).
pub fn format_duration_short(secs: u32) -> String {
    if secs >= 3600 {
        format!("{}h {}m", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m", secs / 60)
    } else {
        format!("{secs}s")
    }
}

/// Checks `~/.codex/sessions` (and `archived_sessions`) for the newest `rate_limits.primary.used_percent`.
pub fn read_codex_used_percent() -> Option<u8> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for folder in ["sessions", "archived_sessions"] {
        let dir = home.join(".codex").join(folder);
        if dir.is_dir() {
            collect_nonempty_jsonl(&dir, 4, &mut files);
        }
    }
    if files.is_empty() {
        return None;
    }
    files.sort_by_key(|a| std::cmp::Reverse(a.0));

    for (_, path) in files.into_iter().take(5) {
        let Ok(mut file) = File::open(path) else {
            continue;
        };
        let Ok(meta) = file.metadata() else {
            continue;
        };
        let len = meta.len();
        let tail_start = len.saturating_sub(64 * 1024);
        if file.seek(SeekFrom::Start(tail_start)).is_err() {
            continue;
        }
        let mut buf = String::new();
        if file.read_to_string(&mut buf).is_err() {
            continue;
        }
        for line in buf.lines().rev() {
            if let Some(rl) = find_json_value_start(line, "rate_limits") {
                let scope = find_json_value_start(rl, "primary").unwrap_or(rl);
                if let Some(pct_val) = parse_json_number_u8(scope, "used_percent") {
                    return Some(pct_val.min(100));
                }
            }
        }
    }
    None
}

fn collect_nonempty_jsonl(
    dir: &Path,
    depth: u8,
    out: &mut Vec<(std::time::SystemTime, PathBuf)>,
) {
    if depth == 0 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_nonempty_jsonl(&path, depth - 1, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            if let Ok(meta) = entry.metadata() {
                if meta.len() > 0 {
                    if let Ok(mtime) = meta.modified() {
                        out.push((mtime, path));
                    }
                }
            }
        }
    }
}

/// Formats token counts compactly (`1.4M`, `42K`, or `850`).
pub fn format_tokens_short(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.1}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{}K", tokens / 1_000)
    } else {
        format!("{tokens}")
    }
}

/// Aggregated today's AI assistant generation stats from OpenCode's local SQLite store.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OpenCodeTodayStats {
    pub active_secs: u32,
    pub assistant_turns: u32,
    pub total_tokens: u64,
}

#[derive(Clone, Copy)]
struct OpenCodeCache {
    db_mtime: Option<SystemTime>,
    wal_mtime: Option<SystemTime>,
    day_bucket: u64,
    stats: Option<OpenCodeTodayStats>,
}

static OPENCODE_CACHE: OnceLock<Mutex<Option<OpenCodeCache>>> = OnceLock::new();

/// Reads today's assistant turn count, active generation seconds, and tokens from `~/.local/share/opencode/opencode.db`
/// using Windows' built-in `winsqlite3.dll` (zero external dependencies, read-only, mtime-cached).
pub fn read_opencode_today_stats() -> Option<OpenCodeTodayStats> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
    let base_dir = home.join(".local").join("share").join("opencode");
    let db_path = base_dir.join("opencode.db");
    let Ok(db_meta) = fs::metadata(&db_path) else {
        return None;
    };
    if !db_meta.is_file() {
        return None;
    }
    let db_mtime = db_meta.modified().ok();
    let wal_mtime = fs::metadata(base_dir.join("opencode.db-wal"))
        .ok()
        .and_then(|m| m.modified().ok());
    let day_bucket = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() / 3600)
        .unwrap_or(0);

    let cache = OPENCODE_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some(c) = *guard {
            if c.db_mtime == db_mtime && c.wal_mtime == wal_mtime && c.day_bucket == day_bucket {
                return c.stats;
            }
        }
    }

    let fresh = query_opencode_today_stats_db(&db_path);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some(OpenCodeCache {
            db_mtime,
            wal_mtime,
            day_bucket,
            stats: fresh,
        });
    }
    fresh
}

fn query_opencode_today_stats_db(db_path: &Path) -> Option<OpenCodeTodayStats> {
    let db_cstr = CString::new(db_path.to_string_lossy().as_bytes()).ok()?;

    type SqliteOpenV2 = unsafe extern "C" fn(
        *const std::ffi::c_char,
        *mut *mut std::ffi::c_void,
        i32,
        *const std::ffi::c_char,
    ) -> i32;
    type SqliteBusyTimeout = unsafe extern "C" fn(*mut std::ffi::c_void, i32) -> i32;
    type SqlitePrepareV2 = unsafe extern "C" fn(
        *mut std::ffi::c_void,
        *const std::ffi::c_char,
        i32,
        *mut *mut std::ffi::c_void,
        *mut *const std::ffi::c_char,
    ) -> i32;
    type SqliteStep = unsafe extern "C" fn(*mut std::ffi::c_void) -> i32;
    type SqliteColumnText =
        unsafe extern "C" fn(*mut std::ffi::c_void, i32) -> *const std::ffi::c_char;
    type SqliteFinalize = unsafe extern "C" fn(*mut std::ffi::c_void) -> i32;
    type SqliteClose = unsafe extern "C" fn(*mut std::ffi::c_void) -> i32;

    unsafe {
        let hmod = LoadLibraryW(w!("winsqlite3.dll")).ok()?;
        macro_rules! load_fn {
            ($name:literal, $ty:ty) => {{
                match GetProcAddress(hmod, windows::core::PCSTR($name.as_ptr())) {
                    Some(f) => std::mem::transmute::<_, $ty>(f),
                    None => {
                        let _ = FreeLibrary(hmod);
                        return None;
                    }
                }
            }};
        }

        let open_v2 = load_fn!(b"sqlite3_open_v2\0", SqliteOpenV2);
        let busy_timeout = load_fn!(b"sqlite3_busy_timeout\0", SqliteBusyTimeout);
        let prepare_v2 = load_fn!(b"sqlite3_prepare_v2\0", SqlitePrepareV2);
        let step = load_fn!(b"sqlite3_step\0", SqliteStep);
        let col_text = load_fn!(b"sqlite3_column_text\0", SqliteColumnText);
        let finalize = load_fn!(b"sqlite3_finalize\0", SqliteFinalize);
        let close = load_fn!(b"sqlite3_close\0", SqliteClose);

        let mut db: *mut std::ffi::c_void = std::ptr::null_mut();
        const SQLITE_OPEN_READONLY: i32 = 1;
        const SQLITE_ROW: i32 = 100;
        if open_v2(db_cstr.as_ptr(), &mut db, SQLITE_OPEN_READONLY, std::ptr::null()) != 0
            || db.is_null()
        {
            if !db.is_null() {
                close(db);
            }
            let _ = FreeLibrary(hmod);
            return None;
        }
        busy_timeout(db, 120);

        const SQL_TODAY_MSGS: &CStr = c"SELECT data FROM session_message WHERE type = 'assistant' AND time_created >= (strftime('%s','now','localtime','start of day','utc') * 1000)";
        let mut out = OpenCodeTodayStats::default();
        let mut ok = false;
        let mut stmt: *mut std::ffi::c_void = std::ptr::null_mut();
        if prepare_v2(db, SQL_TODAY_MSGS.as_ptr(), -1, &mut stmt, std::ptr::null_mut()) == 0
            && !stmt.is_null()
        {
            ok = true;
            let mut total_ms: u64 = 0;
            while step(stmt) == SQLITE_ROW {
                let ptr = col_text(stmt, 0);
                if ptr.is_null() {
                    continue;
                }
                if let Ok(json) = CStr::from_ptr(ptr).to_str() {
                    let (dur_ms, toks) = parse_opencode_message_json(json);
                    out.assistant_turns = out.assistant_turns.saturating_add(1);
                    total_ms = total_ms.saturating_add(dur_ms);
                    out.total_tokens = out.total_tokens.saturating_add(toks);
                }
            }
            out.active_secs = (total_ms / 1000).min(u32::MAX as u64) as u32;
            finalize(stmt);
        }
        close(db);
        let _ = FreeLibrary(hmod);
        if ok {
            Some(out)
        } else {
            None
        }
    }
}

/// Extracts `(active_duration_ms, total_tokens)` from an OpenCode `session_message.data` JSON row.
pub fn parse_opencode_message_json(json: &str) -> (u64, u64) {
    let dur_ms = if let Some(time_obj) = find_json_value_start(json, "time") {
        let created = parse_json_u64(time_obj, "created").unwrap_or(0);
        let completed = parse_json_u64(time_obj, "completed").unwrap_or(0);
        if completed > created && created > 0 {
            // Cap a single turn at 30m in case system slept mid-turn.
            (completed - created).min(1_800_000)
        } else {
            0
        }
    } else {
        0
    };
    let tokens = if let Some(tok_obj) = find_json_value_start(json, "tokens") {
        let inp = parse_json_u64(tok_obj, "input").unwrap_or(0);
        let out = parse_json_u64(tok_obj, "output").unwrap_or(0);
        let reas = parse_json_u64(tok_obj, "reasoning").unwrap_or(0);
        inp.saturating_add(out).saturating_add(reas)
    } else {
        0
    };
    (dur_ms, tokens)
}

fn parse_json_u64(json: &str, key: &str) -> Option<u64> {
    let rest = find_json_value_start(json, key)?;
    let end = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if end == 0 {
        return None;
    }
    rest[..end].parse::<u64>().ok()
}

fn parse_json_number_u8(json: &str, key: &str) -> Option<u8> {
    let rest = find_json_value_start(json, key)?;
    let end = rest
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(rest.len());
    let num: f32 = rest[..end].parse().ok()?;
    Some(num.round().clamp(0.0, 100.0) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_ai_apps_and_formats_duration() {
        assert_eq!(classify_ai_app("Antigravity"), Some("Antigravity"));
        assert_eq!(classify_ai_app("codex"), Some("Codex"));
        assert_eq!(classify_ai_app("codex-windows-sandbox-service"), None);
        assert_eq!(classify_ai_app("opencode-cli"), Some("OpenCode"));
        assert_eq!(classify_ai_app("notepad"), None);
        assert_eq!(format_duration_short(45), "45s");
        assert_eq!(format_duration_short(780), "13m");
        assert_eq!(format_duration_short(4500), "1h 15m");
        assert_eq!(format_tokens_short(1_420_000), "1.4M");
        assert_eq!(format_tokens_short(42_500), "42K");
    }

    #[test]
    fn parses_codex_rate_limits_used_percent() {
        let line = r#"{"type":"event_msg","payload":{"rate_limits":{"primary":{"used_percent":42.5}}}}"#;
        let rl = find_json_value_start(line, "rate_limits").unwrap();
        let primary = find_json_value_start(rl, "primary").unwrap();
        assert_eq!(parse_json_number_u8(primary, "used_percent"), Some(43));
    }

    #[test]
    fn parses_opencode_message_duration_and_tokens() {
        let row = r#"{"time":{"created":10000,"completed":75000},"tokens":{"input":1200,"output":300,"reasoning":500,"cache":{"read":9000,"write":0}}}"#;
        assert_eq!(parse_opencode_message_json(row), (65_000, 2_000));
    }
}
