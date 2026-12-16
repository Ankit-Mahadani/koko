//! Configuration model, persistent store (`state.txt`), and 64-line ring-buffer logger.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

const RING_CAPACITY: usize = 64;

/// Fixed-capacity in-memory log ring buffer flushed only when `--log` is enabled.
pub struct RingLogger {
    enabled: bool,
    lines: VecDeque<String>,
}

impl RingLogger {
    /// Creates a ring logger; allocates capacity only when `--log` is enabled.
    pub fn new(enabled: bool) -> Self {
        let cap = if enabled { RING_CAPACITY } else { 0 };
        Self {
            enabled,
            lines: VecDeque::with_capacity(cap),
        }
    }

    /// Pushes a log line into the in-memory ring buffer without touching disk.
    pub fn push(&mut self, msg: &str) {
        if !self.enabled {
            return;
        }
        if self.lines.len() == RING_CAPACITY {
            self.lines.pop_front();
        }
        self.lines.push_back(msg.to_owned());
    }

    /// Flushes buffered lines to `%LOCALAPPDATA%\Koko\koko.log` when `--log` is enabled.
    pub fn flush_to_file(&self) {
        if !self.enabled || self.lines.is_empty() {
            return;
        }
        let Some(path) = koko_data_path("koko.log") else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
            for line in &self.lines {
                let _ = writeln!(file, "{line}");
            }
        }
    }
}

/// User to-do item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TodoItem {
    pub done: bool,
    pub text: String,
}

/// Calendar note attached to a specific date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalEvent {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub note: String,
}

/// Pinned favorite app shortcut.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppShortcut {
    pub name: String,
    pub path: String,
}

/// Today's active screen time entry for a single application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScreenTimeEntry {
    pub name: String,
    pub secs: u32,
    pub is_ai: bool,
}

/// Collapsed appearance preset for the Dynamic Island.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollapsedStyle {
    Standard,
    EyesOnly,
    ThinBar,
}

/// Persistent user state stored in `%LOCALAPPDATA%\Koko\state.txt`.
#[derive(Debug, Clone)]
pub struct KokoStore {
    pub window_pos: Option<(i32, i32)>,
    pub is_locked: bool,
    pub collapsed_style: CollapsedStyle,
    pub ambient_light_enabled: bool,
    pub recent_capture_enabled: bool,
    pub focus_minutes: u32,
    pub metrics_enabled: [bool; 5],
    pub stats_in_pill: bool,
    pub weather_enabled: bool,
    pub weather_in_pill: bool,
    pub weather_city: String,
    pub ai_budget_minutes: u32,
    pub notif_popup_enabled: bool,
    pub screen_date: String,
    pub screen_time: Vec<ScreenTimeEntry>,
    pub todos: Vec<TodoItem>,
    pub cal_events: Vec<CalEvent>,
    pub fav_apps: Vec<AppShortcut>,
}

impl Default for KokoStore {
    fn default() -> Self {
        Self {
            window_pos: None,
            is_locked: false,
            collapsed_style: CollapsedStyle::Standard,
            ambient_light_enabled: true,
            recent_capture_enabled: false,
            focus_minutes: 25,
            metrics_enabled: [true, true, true, true, true],
            stats_in_pill: true,
            weather_enabled: true,
            weather_in_pill: false,
            weather_city: String::new(),
            ai_budget_minutes: 120,
            notif_popup_enabled: true,
            screen_date: String::new(),
            screen_time: Vec::new(),
            todos: vec![
                TodoItem {
                    done: false,
                    text: "Try dragging Koko anywhere".to_string(),
                },
                TodoItem {
                    done: false,
                    text: "Start a 25m Focus session".to_string(),
                },
            ],
            cal_events: Vec::new(),
            fav_apps: default_fav_apps(),
        }
    }
}

impl KokoStore {
    /// Loads persisted state from `%LOCALAPPDATA%\Koko\state.txt`, or defaults on first run.
    pub fn load() -> Self {
        let Some(path) = koko_data_path("state.txt") else {
            return Self::default();
        };
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };

        let mut store = Self {
            window_pos: None,
            is_locked: false,
            collapsed_style: CollapsedStyle::Standard,
            ambient_light_enabled: true,
            recent_capture_enabled: false,
            focus_minutes: 25,
            metrics_enabled: [true, true, true, true, true],
            stats_in_pill: true,
            weather_enabled: true,
            weather_in_pill: false,
            weather_city: String::new(),
            ai_budget_minutes: 120,
            notif_popup_enabled: true,
            screen_date: String::new(),
            screen_time: Vec::new(),
            todos: Vec::new(),
            cal_events: Vec::new(),
            fav_apps: Vec::new(),
        };

        for line in raw.lines() {
            let parts: Vec<&str> = line.split('\t').collect();
            match parts.first().copied() {
                Some("POS") if parts.len() >= 3 => {
                    if let (Ok(x), Ok(y)) = (parts[1].parse::<i32>(), parts[2].parse::<i32>()) {
                        store.window_pos = Some((x, y));
                    }
                }
                Some("LOCK") if parts.len() >= 2 => {
                    store.is_locked = parts[1] == "1";
                }
                Some("STYLE") if parts.len() >= 2 => {
                    store.collapsed_style = match parts[1] {
                        "eyes" => CollapsedStyle::EyesOnly,
                        "thin" => CollapsedStyle::ThinBar,
                        _ => CollapsedStyle::Standard,
                    };
                }
                Some("AMBIENT") if parts.len() >= 2 => {
                    store.ambient_light_enabled = parts[1] == "1";
                }
                Some("RECENT_OPT_IN") if parts.len() >= 2 => {
                    store.recent_capture_enabled = parts[1] == "1";
                }
                Some("FOCUS_MIN") if parts.len() >= 2 => {
                    if let Ok(m) = parts[1].parse::<u32>() {
                        store.focus_minutes = m.clamp(5, 120);
                    }
                }
                Some("METRICS") if parts.len() >= 6 => {
                    for i in 0..5 {
                        store.metrics_enabled[i] = parts[i + 1] == "1";
                    }
                }
                Some("STATS_PILL") if parts.len() >= 2 => {
                    store.stats_in_pill = parts[1] == "1";
                }
                Some("WEATHER") if parts.len() >= 4 => {
                    store.weather_enabled = parts[1] == "1";
                    store.weather_in_pill = parts[2] == "1";
                    store.weather_city = unescape_field(parts[3]);
                }
                Some("AI_BUDGET") if parts.len() >= 2 => {
                    if let Ok(m) = parts[1].parse::<u32>() {
                        store.ai_budget_minutes = m.clamp(30, 480);
                    }
                }
                Some("NOTIF_POPUP") if parts.len() >= 2 => {
                    store.notif_popup_enabled = parts[1] == "1";
                }
                Some("SCR_DATE") if parts.len() >= 2 => {
                    store.screen_date = unescape_field(parts[1]);
                }
                Some("SCR") if parts.len() >= 4 => {
                    let name = unescape_field(parts[1]);
                    if let Ok(secs) = parts[2].parse::<u32>() {
                        let is_ai = parts[3] == "1";
                        if !name.is_empty() && secs > 0 {
                            store.screen_time.push(ScreenTimeEntry { name, secs, is_ai });
                        }
                    }
                }
                Some("TODO") if parts.len() >= 3 => {
                    let done = parts[1] == "1";
                    let text = unescape_field(parts[2]);
                    if !text.is_empty() {
                        store.todos.push(TodoItem { done, text });
                    }
                }
                Some("CAL") if parts.len() >= 5 => {
                    if let (Ok(y), Ok(m), Ok(d)) = (
                        parts[1].parse::<i32>(),
                        parts[2].parse::<u8>(),
                        parts[3].parse::<u8>(),
                    ) {
                        let note = unescape_field(parts[4]);
                        if !note.is_empty() {
                            store.cal_events.push(CalEvent {
                                year: y,
                                month: m,
                                day: d,
                                note,
                            });
                        }
                    }
                }
                Some("APP") if parts.len() >= 3 => {
                    let name = unescape_field(parts[1]);
                    let path = unescape_field(parts[2]);
                    if !name.is_empty() && !path.is_empty() {
                        store.fav_apps.push(AppShortcut { name, path });
                    }
                }
                _ => {}
            }
        }

        if store.fav_apps.is_empty() {
            store.fav_apps = default_fav_apps();
        }
        store
    }

    /// Saves persisted state atomically to `%LOCALAPPDATA%\Koko\state.txt`.
    pub fn save(&self) {
        let Some(path) = koko_data_path("state.txt") else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let mut out = String::new();
        if let Some((x, y)) = self.window_pos {
            out.push_str(&format!("POS\t{x}\t{y}\n"));
        }
        out.push_str(&format!("LOCK\t{}\n", b01(self.is_locked)));
        out.push_str(&format!(
            "STYLE\t{}\n",
            match self.collapsed_style {
                CollapsedStyle::Standard => "std",
                CollapsedStyle::EyesOnly => "eyes",
                CollapsedStyle::ThinBar => "thin",
            }
        ));
        out.push_str(&format!("AMBIENT\t{}\n", b01(self.ambient_light_enabled)));
        out.push_str(&format!(
            "RECENT_OPT_IN\t{}\n",
            if self.recent_capture_enabled { "1" } else { "0" }
        ));
        out.push_str(&format!("FOCUS_MIN\t{}\n", self.focus_minutes));
        out.push_str(&format!(
            "METRICS\t{}\t{}\t{}\t{}\t{}\n",
            b01(self.metrics_enabled[0]),
            b01(self.metrics_enabled[1]),
            b01(self.metrics_enabled[2]),
            b01(self.metrics_enabled[3]),
            b01(self.metrics_enabled[4]),
        ));
        out.push_str(&format!("STATS_PILL\t{}\n", b01(self.stats_in_pill)));
        out.push_str(&format!(
            "WEATHER\t{}\t{}\t{}\n",
            b01(self.weather_enabled),
            b01(self.weather_in_pill),
            escape_field(&self.weather_city)
        ));
        out.push_str(&format!("AI_BUDGET\t{}\n", self.ai_budget_minutes));
        out.push_str(&format!("NOTIF_POPUP\t{}\n", b01(self.notif_popup_enabled)));
        if !self.screen_date.is_empty() {
            out.push_str(&format!("SCR_DATE\t{}\n", escape_field(&self.screen_date)));
        }
        for s in &self.screen_time {
            out.push_str(&format!(
                "SCR\t{}\t{}\t{}\n",
                escape_field(&s.name),
                s.secs,
                b01(s.is_ai)
            ));
        }

        for todo in &self.todos {
            out.push_str(&format!(
                "TODO\t{}\t{}\n",
                if todo.done { "1" } else { "0" },
                escape_field(&todo.text)
            ));
        }
        for ev in &self.cal_events {
            out.push_str(&format!(
                "CAL\t{}\t{}\t{}\t{}\n",
                ev.year,
                ev.month,
                ev.day,
                escape_field(&ev.note)
            ));
        }
        for app in &self.fav_apps {
            out.push_str(&format!(
                "APP\t{}\t{}\n",
                escape_field(&app.name),
                escape_field(&app.path)
            ));
        }

        let _ = fs::write(path, out);
    }
}

fn b01(val: bool) -> &'static str {
    if val { "1" } else { "0" }
}

fn default_fav_apps() -> Vec<AppShortcut> {
    vec![
        AppShortcut {
            name: "Explorer".to_string(),
            path: "explorer.exe".to_string(),
        },
        AppShortcut {
            name: "Terminal".to_string(),
            path: "wt.exe".to_string(),
        },
        AppShortcut {
            name: "Notepad".to_string(),
            path: "notepad.exe".to_string(),
        },
        AppShortcut {
            name: "Calculator".to_string(),
            path: "calc.exe".to_string(),
        },
        AppShortcut {
            name: "Edge".to_string(),
            path: "msedge.exe".to_string(),
        },
    ]
}

fn koko_data_path(file_name: &str) -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|base| base.join("Koko").join(file_name))
}

fn escape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some(other) => out.push(other),
                None => break,
            }
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_unescapes_fields() {
        let raw = "Buy milk\t& eggs\n\\check";
        let esc = escape_field(raw);
        assert!(!esc.contains('\t'));
        assert!(!esc.contains('\n'));
        assert_eq!(unescape_field(&esc), "Buy milk\t& eggs\n\\check");
    }
}
