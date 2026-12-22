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

    // Resolve exact coordinates first (Nominatim for custom town/city, ipwho.is for auto).
    let coords = resolve_coordinates(trimmed);

    // Primary: MET Norway (`api.met.no`) — accurate station-backed global forecast, zero key.
    if let Some((lat, lon, ref loc)) = coords {
        if let Some(data) = fetch_met_no(lat, lon, loc) {
            update_state(shared, WeatherState::Ready(data), hwnd_raw, notify_msg);
            return;
        }
        // Fallback 1: Open-Meteo for the exact same coordinates.
        if let Some(data) = fetch_open_meteo_coords(lat, lon, loc) {
            update_state(shared, WeatherState::Ready(data), hwnd_raw, notify_msg);
            return;
        }
    }

    update_state(shared, WeatherState::Error, hwnd_raw, notify_msg);
}

fn resolve_coordinates(city: &str) -> Option<(f64, f64, String)> {
    if city.is_empty() {
        let (status, body) = winhttp_get("ipwho.is", "/", 64 * 1024)?;
        if status != 200 {
            return None;
        }
        let v: serde_json::Value = serde_json::from_str(&body).ok()?;
        let lat = v.get("latitude")?.as_f64()?;
        let lon = v.get("longitude")?.as_f64()?;
        let name = v
            .get("city")
            .and_then(|c| c.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Local")
            .to_string();
        return Some((lat, lon, name));
    }

    // Try OpenStreetMap Nominatim first (accurate for small towns/villages like Kothri Kalan).
    let nom_path = format!("/search?q={}&format=json&limit=1", url_encode(city));
    if let Some((200, body)) = winhttp_get("nominatim.openstreetmap.org", &nom_path, 64 * 1024) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&body) {
            if let Some(first) = v.as_array().and_then(|a| a.first()) {
                let lat = first.get("lat").and_then(|x| x.as_str()).and_then(|s| s.parse::<f64>().ok());
                let lon = first.get("lon").and_then(|x| x.as_str()).and_then(|s| s.parse::<f64>().ok());
                if let (Some(lat), Some(lon)) = (lat, lon) {
                    let name = first
                        .get("name")
                        .and_then(|x| x.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(city)
                        .to_string();
                    return Some((lat, lon, name));
                }
            }
        }
    }

    // Fallback geocoder: Open-Meteo.
    let path = format!("/v1/search?name={}&count=1&format=json", url_encode(city));
    let (status, body) = winhttp_get("geocoding-api.open-meteo.com", &path, 64 * 1024)?;
    if status != 200 {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&body).ok()?;
    let first = v.get("results")?.as_array()?.first()?;
    let lat = first.get("latitude")?.as_f64()?;
    let lon = first.get("longitude")?.as_f64()?;
    let name = first
        .get("name")
        .and_then(|c| c.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(city)
        .to_string();
    Some((lat, lon, name))
}

fn fetch_met_no(lat: f64, lon: f64, location: &str) -> Option<WeatherData> {
    let path = format!(
        "/weatherapi/locationforecast/2.0/compact?lat={lat:.4}&lon={lon:.4}"
    );
    let (status, body) = winhttp_get("api.met.no", &path, 256 * 1024)?;
    if status != 200 {
        return None;
    }
    parse_met_no_json(&body, location)
}

/// Parses MET Norway `locationforecast/2.0/compact` JSON into `WeatherData`.
pub fn parse_met_no_json(json: &str, location: &str) -> Option<WeatherData> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let ts = v
        .get("properties")?
        .get("timeseries")?
        .as_array()?
        .first()?;
    let data = ts.get("data")?;
    let details = data.get("instant")?.get("details")?;
    let temp_f = details.get("air_temperature")?.as_f64()?;
    let hum_f = details
        .get("relative_humidity")
        .and_then(|x| x.as_f64())
        .unwrap_or(50.0);
    let wind_ms = details
        .get("wind_speed")
        .and_then(|x| x.as_f64())
        .unwrap_or(0.0);
    let wind_kmph = (wind_ms * 3.6).round().max(0.0) as u16;
    let temp_c = temp_f.round() as i32;
    // Simple wind-chill / apparent temp approximation when below 20C.
    let feels_like_c = if temp_f <= 20.0 && wind_kmph >= 5 {
        let wc = 13.12
            + 0.6215 * temp_f
            - 11.37 * (wind_kmph as f64).powf(0.16)
            + 0.3965 * temp_f * (wind_kmph as f64).powf(0.16);
        wc.round() as i32
    } else {
        temp_c
    };
    let symbol = data
        .get("next_1_hours")
        .and_then(|x| x.get("summary"))
        .and_then(|x| x.get("symbol_code"))
        .and_then(|x| x.as_str())
        .unwrap_or("clearsky");
    Some(WeatherData {
        location: location.to_string(),
        temp_c,
        feels_like_c,
        humidity_pct: hum_f.round().clamp(0.0, 100.0) as u8,
        wind_kmph,
        condition: met_symbol_label(symbol).to_string(),
    })
}

fn met_symbol_label(sym: &str) -> &'static str {
    let base = sym.split('_').next().unwrap_or(sym);
    match base {
        "clearsky" => "Clear",
        "fair" => "Mostly Clear",
        "partlycloudy" => "Partly Cloudy",
        "cloudy" => "Cloudy",
        "fog" => "Fog",
        "lightrain" | "rain" | "heavyrain" => "Rain",
        "lightrainshowers" | "rainshowers" | "heavyrainshowers" => "Showers",
        "lightsnow" | "snow" | "heavysnow" => "Snow",
        "sleet" | "lightsleet" | "heavysleet" => "Sleet",
        s if s.contains("thunder") => "Thunderstorm",
        _ => "Clear",
    }
}

fn fetch_open_meteo_coords(lat: f64, lon: f64, location: &str) -> Option<WeatherData> {
    let wx_path = format!(
        "/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m&timezone=auto"
    );
    let (status, body) = winhttp_get("api.open-meteo.com", &wx_path, 64 * 1024)?;
    if status != 200 {
        return None;
    }
    parse_open_meteo_json(&body, location)
}

/// Parses Open-Meteo `current` JSON payload into `WeatherData`.
pub fn parse_open_meteo_json(json: &str, location: &str) -> Option<WeatherData> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let cur = v.get("current")?;
    let temp_c = cur.get("temperature_2m")?.as_f64()?.round() as i32;
    let feels_like_c = cur
        .get("apparent_temperature")
        .and_then(|x| x.as_f64())
        .map(|x| x.round() as i32)
        .unwrap_or(temp_c);
    let humidity_pct = cur
        .get("relative_humidity_2m")
        .and_then(|x| x.as_f64())
        .map(|x| x.round().clamp(0.0, 100.0) as u8)
        .unwrap_or(0);
    let wind_kmph = cur
        .get("wind_speed_10m")
        .and_then(|x| x.as_f64())
        .map(|x| x.round().max(0.0) as u16)
        .unwrap_or(0);
    let code = cur
        .get("weather_code")
        .and_then(|x| x.as_i64())
        .unwrap_or(0);
    Some(WeatherData {
        location: location.to_string(),
        temp_c,
        feels_like_c,
        humidity_pct,
        wind_kmph,
        condition: wmo_code_label(code).to_string(),
    })
}

fn wmo_code_label(code: i64) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mostly Clear",
        2 => "Partly Cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51 | 53 | 55 => "Drizzle",
        56 | 57 => "Freezing Drizzle",
        61 | 63 | 65 => "Rain",
        66 | 67 => "Freezing Rain",
        71 | 73 | 75 | 77 => "Snow",
        80 | 81 | 82 => "Showers",
        85 | 86 => "Snow Showers",
        95 | 96 | 99 => "Thunderstorm",
        _ => "Clear",
    }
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
#[allow(dead_code)]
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

    #[test]
    fn parses_open_meteo_payload() {
        let sample = r#"{
            "current": {
                "temperature_2m": 22.6,
                "relative_humidity_2m": 54,
                "apparent_temperature": 21.8,
                "weather_code": 2,
                "wind_speed_10m": 11.4
            }
        }"#;
        let parsed = parse_open_meteo_json(sample, "Bengaluru").expect("valid open-meteo json");
        assert_eq!(parsed.location, "Bengaluru");
        assert_eq!(parsed.temp_c, 23);
        assert_eq!(parsed.feels_like_c, 22);
        assert_eq!(parsed.humidity_pct, 54);
        assert_eq!(parsed.wind_kmph, 11);
        assert_eq!(parsed.condition, "Partly Cloudy");
    }

    #[test]
    fn parses_met_no_payload() {
        let sample = r#"{
            "properties": {
                "timeseries": [{
                    "data": {
                        "instant": {
                            "details": {
                                "air_temperature": 17.6,
                                "relative_humidity": 67.7,
                                "wind_speed": 2.4
                            }
                        },
                        "next_1_hours": {
                            "summary": { "symbol_code": "partlycloudy_night" }
                        }
                    }
                }]
            }
        }"#;
        let parsed = parse_met_no_json(sample, "Kothri Kalan").expect("valid met.no json");
        assert_eq!(parsed.location, "Kothri Kalan");
        assert_eq!(parsed.temp_c, 18);
        assert_eq!(parsed.humidity_pct, 68);
        assert_eq!(parsed.wind_kmph, 9);
        assert_eq!(parsed.condition, "Partly Cloudy");
    }
}
