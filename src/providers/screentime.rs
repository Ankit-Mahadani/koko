//! Screen time tracking, running AI app detection, and Codex local rate-limit inspection.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};

use super::net::find_json_value_start;

/// Recognizes known AI model apps, coding agents, and local LLM runners by executable stem.
pub fn classify_ai_app(exe_stem: &str) -> Option<&'static str> {
    let lower = exe_stem.to_ascii_lowercase();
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

/// Checks `~/.codex/sessions` for the newest `rate_limits.primary.used_percent` reported by Codex CLI.
pub fn read_codex_used_percent() -> Option<u8> {
    let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
    let sessions_dir = home.join(".codex").join("sessions");
    if !sessions_dir.is_dir() {
        return None;
    }

    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    collect_newest_jsonl(&sessions_dir, 3, &mut newest);
    let (_, path) = newest?;

    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let tail_start = len.saturating_sub(32 * 1024);
    file.seek(SeekFrom::Start(tail_start)).ok()?;
    let mut buf = String::new();
    file.read_to_string(&mut buf).ok()?;

    for line in buf.lines().rev() {
        if let Some(rl) = find_json_value_start(line, "rate_limits") {
            let scope = find_json_value_start(rl, "primary").unwrap_or(rl);
            if let Some(pct_val) = parse_json_number_u8(scope, "used_percent") {
                return Some(pct_val.min(100));
            }
        }
    }
    None
}

fn collect_newest_jsonl(
    dir: &Path,
    depth: u8,
    newest: &mut Option<(std::time::SystemTime, PathBuf)>,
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
            collect_newest_jsonl(&path, depth - 1, newest);
        } else if path.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            if let Ok(meta) = entry.metadata() {
                if let Ok(mtime) = meta.modified() {
                    if newest.as_ref().is_none_or(|(t, _)| mtime > *t) {
                        *newest = Some((mtime, path));
                    }
                }
            }
        }
    }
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
        assert_eq!(classify_ai_app("opencode-cli"), Some("OpenCode"));
        assert_eq!(classify_ai_app("notepad"), None);
        assert_eq!(format_duration_short(45), "45s");
        assert_eq!(format_duration_short(780), "13m");
        assert_eq!(format_duration_short(4500), "1h 15m");
    }

    #[test]
    fn parses_codex_rate_limits_used_percent() {
        let line = r#"{"type":"event_msg","payload":{"rate_limits":{"primary":{"used_percent":42.5}}}}"#;
        let rl = find_json_value_start(line, "rate_limits").unwrap();
        let primary = find_json_value_start(rl, "primary").unwrap();
        assert_eq!(parse_json_number_u8(primary, "used_percent"), Some(43));
    }
}
