//! Real-time weather provider powered by `wttr.in` over WinHTTP.

use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::net::{find_json_value_start, json_string_field, url_encode, winhttp_get};

const WEATHER_REFRESH_SECS: u64 = 900; // 15 minutes

/// Parsed current weather snapshot from `wttr.in`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WeatherData {
    pub location: String,
    pub temp_c: i32,
    pub feels_like_c: i32,
    pub humidity_pct: u8,
    pub wind_kmph: u16,
    pub condition: String,
}

/// Weather fetch lifecycle state held by the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WeatherState {
    Disabled,
    Loading,
    Ready(WeatherData),
    Error,
}

impl Default for WeatherState {
    fn default() -> Self {
        Self::Disabled
    }
}

enum WorkerMsg {
    Configure { enabled: bool, city: String },
    RefreshNow,
    Shutdown,
}

/// Owns the background `koko-weather` thread.
pub struct WeatherProvider {
    shared: Arc<Mutex<WeatherState>>,
    tx: mpsc::Sender<WorkerMsg>,
    worker: Option<JoinHandle<()>>,
}

impl WeatherProvider {
    /// Spawns the weather worker thread and posts `notify_msg` when data updates.
    pub fn start(hwnd: HWND, notify_msg: u32, enabled: bool, city: String) -> Self {
        let shared = Arc::new(Mutex::new(if enabled {
            WeatherState::Loading
        } else {
            WeatherState::Disabled
        }));
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        let shared_worker = Arc::clone(&shared);
        let hwnd_raw = hwnd.0 as isize;

        let worker = thread::Builder::new()
            .name("koko-weather".to_string())
            .spawn(move || {
                run_weather_worker(hwnd_raw, notify_msg, shared_worker, rx, enabled, city);
            })
            .ok();

        Self {
            shared,
            tx,
            worker,
        }
    }

    /// Updates enabled state or custom city and refreshes immediately when enabled.
    pub fn configure(&self, enabled: bool, city: String) {
        let _ = self.tx.send(WorkerMsg::Configure { enabled, city });
    }

    /// Forces an immediate weather refresh.
    pub fn refresh_now(&self) {
        let _ = self.tx.send(WorkerMsg::RefreshNow);
    }

    /// Returns a cloned copy of the current weather state.
    pub fn state(&self) -> WeatherState {
        self.shared
            .lock()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}

impl Drop for WeatherProvider {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerMsg::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

fn run_weather_worker(
    hwnd_raw: isize,
    notify_msg: u32,
    shared: Arc<Mutex<WeatherState>>,
    rx: mpsc::Receiver<WorkerMsg>,
    mut enabled: bool,
    mut city: String,
) {
    if enabled {
        perform_fetch(&city, &shared, hwnd_raw, notify_msg);
    }

    loop {
        let msg = if enabled {
            match rx.recv_timeout(Duration::from_secs(WEATHER_REFRESH_SECS)) {
                Ok(m) => m,
                Err(mpsc::RecvTimeoutError::Timeout) => WorkerMsg::RefreshNow,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(m) => m,
                Err(_) => break,
            }
        };

        let mut should_fetch = false;
        match msg {
            WorkerMsg::Configure {
                enabled: new_en,
                city: new_city,
            } => {
                let changed = new_en != enabled || new_city != city;
                enabled = new_en;
                city = new_city;
                if !enabled {
                    update_state(&shared, WeatherState::Disabled, hwnd_raw, notify_msg);
                } else if changed {
                    update_state(&shared, WeatherState::Loading, hwnd_raw, notify_msg);
                    should_fetch = true;
                }
            }
            WorkerMsg::RefreshNow => {
                if enabled {
                    update_state(&shared, WeatherState::Loading, hwnd_raw, notify_msg);
                    should_fetch = true;
                }
            }
            WorkerMsg::Shutdown => break,
        }

        if should_fetch && enabled {
            perform_fetch(&city, &shared, hwnd_raw, notify_msg);
        }
    }
}

fn perform_fetch(
    city: &str,
    shared: &Arc<Mutex<WeatherState>>,
    hwnd_raw: isize,
    notify_msg: u32,
) {
    let trimmed = city.trim();
    let path = if trimmed.is_empty() {
        "/?format=j1".to_string()
    } else {
        format!("/{}?format=j1", url_encode(trimmed))
    };

    let next_state = match winhttp_get("wttr.in", &path, 256 * 1024) {
        Some((200, body)) => match parse_wttr_json(&body, trimmed) {
            Some(data) => WeatherState::Ready(data),
            None => WeatherState::Error,
        },
        _ => WeatherState::Error,
    };

    update_state(shared, next_state, hwnd_raw, notify_msg);
}

fn update_state(
    shared: &Arc<Mutex<WeatherState>>,
    next: WeatherState,
    hwnd_raw: isize,
    notify_msg: u32,
) {
    if let Ok(mut guard) = shared.lock() {
        *guard = next;
    }
    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };
}

/// Parses `wttr.in/?format=j1` JSON into `WeatherData`.
pub fn parse_wttr_json(json: &str, fallback_city: &str) -> Option<WeatherData> {
    let cc = find_json_value_start(json, "current_condition")?;
    let temp_c = json_string_field(cc, "temp_C")?.trim().parse::<i32>().ok()?;
    let feels_like_c = json_string_field(cc, "FeelsLikeC")?
        .trim()
        .parse::<i32>()
        .ok()?;
    let humidity_pct = json_string_field(cc, "humidity")?
        .trim()
        .parse::<u8>()
        .ok()?;
    let wind_kmph = json_string_field(cc, "windspeedKmph")?
        .trim()
        .parse::<u16>()
        .ok()?;

    let condition = find_json_value_start(cc, "weatherDesc")
        .and_then(|s| json_string_field(s, "value"))
        .unwrap_or_else(|| "Clear".to_string());

    let location = find_json_value_start(json, "nearest_area")
        .and_then(|area| find_json_value_start(area, "areaName"))
        .and_then(|name_arr| json_string_field(name_arr, "value"))
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| {
            if fallback_city.is_empty() {
                "Local".to_string()
            } else {
                fallback_city.to_string()
            }
        });

    Some(WeatherData {
        location,
        temp_c,
        feels_like_c,
        humidity_pct,
        wind_kmph,
        condition,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wttr_j1_payload() {
        let sample = r#"{
            "current_condition": [{
                "FeelsLikeC": "15",
                "humidity": "46",
                "temp_C": "17",
                "weatherDesc": [{"value": "Sunny"}],
                "windspeedKmph": "4"
            }],
            "nearest_area": [{
                "areaName": [{"value": "Chhindwara"}]
            }]
        }"#;
        let parsed = parse_wttr_json(sample, "").expect("valid wttr json");
        assert_eq!(parsed.location, "Chhindwara");
        assert_eq!(parsed.temp_c, 17);
        assert_eq!(parsed.feels_like_c, 15);
        assert_eq!(parsed.humidity_pct, 46);
        assert_eq!(parsed.wind_kmph, 4);
        assert_eq!(parsed.condition, "Sunny");
    }
}
