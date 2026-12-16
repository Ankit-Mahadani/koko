//! Real-time system HUD monitor: detects Wi-Fi, Bluetooth, Volume/Mute, Power, and Caps Lock changes.

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use windows::core::w;
use windows::Devices::Radios::{Radio, RadioKind, RadioState};
use windows::Foundation::TypedEventHandler;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::audio::{poll_master_volume, MasterVolumeSnapshot};

const HUD_POLL_MS: u64 = 240;
const IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS: u32 = 0x0023_0498;
const GENERIC_READ_ACCESS: u32 = 0x8000_0000;

/// Category of transient Windows hardware/setting event displayed on the Dynamic Island.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudKind {
    Wifi,
    Bluetooth,
    Volume,
    Brightness,
    Power,
    CapsLock,
}

/// Snapshot of a system toggle or slider change to surface on the Dynamic Island.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemHudEvent {
    pub kind: HudKind,
    pub title: String,
    pub active: bool,
    pub level_pct: Option<u8>,
}

/// Owns the lightweight `koko-hud` background monitor thread.
pub struct HudProvider {
    latest: Arc<Mutex<Option<SystemHudEvent>>>,
    stop_tx: Option<mpsc::Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl HudProvider {
    /// Starts monitoring Wi-Fi, Bluetooth, volume/mute, AC power, and Caps Lock transitions.
    pub fn start(hwnd: HWND, notify_msg: u32) -> Self {
        let latest = Arc::new(Mutex::new(None));
        let latest_worker = Arc::clone(&latest);
        let (stop_tx, stop_rx) = mpsc::channel();
        let hwnd_raw = hwnd.0 as isize;

        let worker = thread::Builder::new()
            .name("koko-hud".to_string())
            .spawn(move || run_hud_worker(hwnd_raw, notify_msg, latest_worker, stop_rx))
            .ok();

        Self {
            latest,
            stop_tx: Some(stop_tx),
            worker,
        }
    }

    /// Pops the newest pending HUD event if present.
    pub fn take_event(&self) -> Option<SystemHudEvent> {
        self.latest.lock().ok().and_then(|mut g| g.take())
    }
}

impl Drop for HudProvider {
    fn drop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct HardwareSnapshot {
    wifi_on: Option<bool>,
    bt_on: Option<bool>,
    vol: Option<MasterVolumeSnapshot>,
    brightness_pct: Option<u8>,
    ac_online: Option<bool>,
    battery_pct: Option<u8>,
    caps_lock: bool,
}

fn run_hud_worker(
    hwnd_raw: isize,
    notify_msg: u32,
    latest: Arc<Mutex<Option<SystemHudEvent>>>,
    stop_rx: Receiver<()>,
) {
    let ro_ok = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
    let _ro_guard = RoGuard(ro_ok);

    let (wake_tx, wake_rx) = mpsc::channel::<()>();
    let _radios = attach_radio_listeners(&wake_tx);

    let mut prev = sample_hardware(true);
    let mut tick: u32 = 0;

    loop {
        if stop_rx.try_recv().is_ok() {
            break;
        }
        match wake_rx.recv_timeout(Duration::from_millis(HUD_POLL_MS)) {
            Ok(()) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if stop_rx.try_recv().is_ok() {
            break;
        }

        tick = tick.wrapping_add(1);
        let check_radios = tick % 4 == 0 || wake_rx.try_recv().is_ok();
        let next = sample_hardware_with_prev(check_radios, &prev);

        if let Some(ev) = detect_transition(prev, next) {
            if let Ok(mut guard) = latest.lock() {
                *guard = Some(ev);
            }
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };
        }
        prev = next;
    }
}

struct RoGuard(bool);

impl Drop for RoGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { RoUninitialize() };
        }
    }
}

fn attach_radio_listeners(wake_tx: &mpsc::Sender<()>) -> Vec<Radio> {
    let mut kept = Vec::new();
    let Ok(op) = Radio::GetRadiosAsync() else {
        return kept;
    };
    let Ok(list) = op.join() else {
        return kept;
    };
    let count = list.Size().unwrap_or(0);
    for idx in 0..count {
        if let Ok(radio) = list.GetAt(idx) {
            let tx = wake_tx.clone();
            let handler = TypedEventHandler::new(move |_sender, _args| {
                let _ = tx.send(());
                Ok(())
            });
            let _ = radio.StateChanged(&handler);
            kept.push(radio);
        }
    }
    kept
}

fn sample_hardware(include_radios: bool) -> HardwareSnapshot {
    let (wifi_on, bt_on) = if include_radios {
        query_radio_states()
    } else {
        (None, None)
    };
    let (ac_online, battery_pct) = query_power_status();
    HardwareSnapshot {
        wifi_on,
        bt_on,
        vol: poll_master_volume(),
        brightness_pct: query_lcd_brightness(ac_online),
        ac_online,
        battery_pct,
        caps_lock: is_caps_lock_on(),
    }
}

fn sample_hardware_with_prev(include_radios: bool, prev: &HardwareSnapshot) -> HardwareSnapshot {
    let mut snap = sample_hardware(include_radios);
    if !include_radios {
        snap.wifi_on = prev.wifi_on;
        snap.bt_on = prev.bt_on;
    }
    snap
}

fn query_radio_states() -> (Option<bool>, Option<bool>) {
    let Ok(op) = Radio::GetRadiosAsync() else {
        return (None, None);
    };
    let Ok(list) = op.join() else {
        return (None, None);
    };
    let count = list.Size().unwrap_or(0);
    let mut wifi = None;
    let mut bt = None;
    for idx in 0..count {
        if let Ok(radio) = list.GetAt(idx) {
            let kind = radio.Kind().ok();
            let on = radio.State().ok().map(|s| s == RadioState::On);
            match (kind, on) {
                (Some(RadioKind::WiFi), Some(state)) => {
                    wifi = Some(wifi.unwrap_or(false) || state);
                }
                (Some(RadioKind::Bluetooth), Some(state)) => {
                    bt = Some(bt.unwrap_or(false) || state);
                }
                _ => {}
            }
        }
    }
    (wifi, bt)
}

fn query_power_status() -> (Option<bool>, Option<u8>) {
    let mut pwr = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut pwr) }.is_err() {
        return (None, None);
    }
    let ac = match pwr.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    };
    let batt = (pwr.BatteryLifePercent <= 100).then_some(pwr.BatteryLifePercent);
    (ac, batt)
}

fn is_caps_lock_on() -> bool {
    (unsafe { GetKeyState(0x14) } & 1) != 0
}

fn query_lcd_brightness(ac_online: Option<bool>) -> Option<u8> {
    unsafe {
        let Ok(handle) = CreateFileW(
            w!("\\\\.\\LCD"),
            GENERIC_READ_ACCESS,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        ) else {
            return None;
        };
        let mut buf = [0u8; 3];
        let mut ret = 0u32;
        let ok = DeviceIoControl(
            handle,
            IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
            None,
            0,
            Some(buf.as_mut_ptr().cast()),
            3,
            Some(&mut ret),
            None,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if !ok || ret < 3 {
            return None;
        }
        let val = if ac_online == Some(false) || buf[0] == 2 {
            buf[2]
        } else {
            buf[1]
        };
        Some(val.min(100))
    }
}

fn detect_transition(prev: HardwareSnapshot, next: HardwareSnapshot) -> Option<SystemHudEvent> {
    if let (Some(was), Some(now)) = (prev.wifi_on, next.wifi_on) {
        if was != now {
            return Some(SystemHudEvent {
                kind: HudKind::Wifi,
                title: if now {
                    "Wi-Fi ON".to_string()
                } else {
                    "Wi-Fi OFF".to_string()
                },
                active: now,
                level_pct: None,
            });
        }
    }
    if let (Some(was), Some(now)) = (prev.bt_on, next.bt_on) {
        if was != now {
            return Some(SystemHudEvent {
                kind: HudKind::Bluetooth,
                title: if now {
                    "Bluetooth ON".to_string()
                } else {
                    "Bluetooth OFF".to_string()
                },
                active: now,
                level_pct: None,
            });
        }
    }
    if let (Some(was), Some(now)) = (prev.vol, next.vol) {
        if was != now {
            return Some(SystemHudEvent {
                kind: HudKind::Volume,
                title: if now.muted {
                    "Audio Muted".to_string()
                } else {
                    format!("Vol {}%", now.percent)
                },
                active: !now.muted,
                level_pct: Some(if now.muted { 0 } else { now.percent }),
            });
        }
    }
    if let (Some(was), Some(now)) = (prev.brightness_pct, next.brightness_pct) {
        if was != now {
            return Some(SystemHudEvent {
                kind: HudKind::Brightness,
                title: format!("Bright {now}%"),
                active: true,
                level_pct: Some(now),
            });
        }
    }
    if let (Some(was), Some(now)) = (prev.ac_online, next.ac_online) {
        if was != now {
            let pct_suffix = next
                .battery_pct
                .map(|p| format!(" \u{2022} {p}%"))
                .unwrap_or_default();
            return Some(SystemHudEvent {
                kind: HudKind::Power,
                title: if now {
                    format!("Plugged In{pct_suffix}")
                } else {
                    format!("On Battery{pct_suffix}")
                },
                active: now,
                level_pct: next.battery_pct,
            });
        }
    }
    if prev.caps_lock != next.caps_lock {
        return Some(SystemHudEvent {
            kind: HudKind::CapsLock,
            title: if next.caps_lock {
                "Caps Lock ON".to_string()
            } else {
                "Caps Lock OFF".to_string()
            },
            active: next.caps_lock,
            level_pct: None,
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_wifi_bt_volume_and_power_transitions() {
        let base = HardwareSnapshot {
            wifi_on: Some(true),
            bt_on: Some(false),
            vol: Some(MasterVolumeSnapshot {
                percent: 40,
                muted: false,
            }),
            brightness_pct: Some(50),
            ac_online: Some(true),
            battery_pct: Some(85),
            caps_lock: false,
        };
        let mut bright_up = base;
        bright_up.brightness_pct = Some(75);
        let ev_bri = detect_transition(base, bright_up).expect("brightness change should trigger hud");
        assert_eq!(ev_bri.kind, HudKind::Brightness);
        assert_eq!(ev_bri.level_pct, Some(75));
        let mut wifi_off = base;
        wifi_off.wifi_on = Some(false);
        let ev = detect_transition(base, wifi_off).expect("wifi off should trigger hud");
        assert_eq!(ev.kind, HudKind::Wifi);
        assert_eq!(ev.title, "Wi-Fi OFF");
        assert!(!ev.active);

        let mut bt_on = base;
        bt_on.bt_on = Some(true);
        let ev2 = detect_transition(base, bt_on).expect("bt on should trigger hud");
        assert_eq!(ev2.kind, HudKind::Bluetooth);
        assert_eq!(ev2.title, "Bluetooth ON");
        assert!(ev2.active);

        let mut vol_up = base;
        vol_up.vol = Some(MasterVolumeSnapshot {
            percent: 64,
            muted: false,
        });
        let ev3 = detect_transition(base, vol_up).expect("vol change should trigger hud");
        assert_eq!(ev3.kind, HudKind::Volume);
        assert_eq!(ev3.level_pct, Some(64));
    }
}
