//! Sleep-gated Windows Core Audio peak meter (`IAudioMeterInformation`) for reactive ambient light.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{HWND, LPARAM, RPC_E_CHANGED_MODE, WPARAM};
use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
use windows::Win32::Media::Audio::{
    eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantClear;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Variant::VT_LPWSTR;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Master system output volume & mute snapshot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MasterVolumeSnapshot {
    pub percent: u8,
    pub muted: bool,
}

/// Active audio output device entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioOutputDevice {
    pub name: String,
    pub is_default: bool,
}

/// Real-time audio energy snapshot from the default Windows render endpoint.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AudioLevelSnapshot {
    pub peak: f32,
    pub left: f32,
    pub right: f32,
    pub beat: f32,
}

struct ControlState {
    active: bool,
    shutdown: bool,
}

/// Owns the sleep-gated `koko-audio` peak meter thread.
pub struct AudioMeterProvider {
    snapshot: Arc<Mutex<AudioLevelSnapshot>>,
    ctrl: Arc<(Mutex<ControlState>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl AudioMeterProvider {
    /// Spawns the audio meter thread (paused until `set_active(true)`).
    pub fn start(hwnd: HWND, notify_msg: u32) -> Self {
        let snapshot = Arc::new(Mutex::new(AudioLevelSnapshot::default()));
        let ctrl = Arc::new((
            Mutex::new(ControlState {
                active: false,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let snap_worker = Arc::clone(&snapshot);
        let ctrl_worker = Arc::clone(&ctrl);
        let hwnd_raw = hwnd.0 as isize;

        let worker = thread::Builder::new()
            .name("koko-audio".to_string())
            .spawn(move || {
                run_audio_worker(hwnd_raw, notify_msg, snap_worker, ctrl_worker);
            })
            .ok();

        Self {
            snapshot,
            ctrl,
            worker,
        }
    }

    /// Enables or pauses audio meter sampling; sleeping thread uses 0% CPU.
    pub fn set_active(&self, active: bool) {
        let (lock, cv) = &*self.ctrl;
        if let Ok(mut guard) = lock.lock() {
            if guard.active != active {
                guard.active = active;
                cv.notify_all();
            }
        }
    }

    /// Returns the latest audio level snapshot.
    pub fn snapshot(&self) -> AudioLevelSnapshot {
        self.snapshot
            .lock()
            .map(|guard| *guard)
            .unwrap_or_default()
    }
}

impl Drop for AudioMeterProvider {
    fn drop(&mut self) {
        let (lock, cv) = &*self.ctrl;
        if let Ok(mut guard) = lock.lock() {
            guard.shutdown = true;
            guard.active = false;
            cv.notify_all();
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

struct ComGuard;

impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn acquire_default_meter(enumerator: &IMMDeviceEnumerator) -> Option<IAudioMeterInformation> {
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()? };
    unsafe { device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None).ok() }
}

fn run_audio_worker(
    hwnd_raw: isize,
    notify_msg: u32,
    shared_snap: Arc<Mutex<AudioLevelSnapshot>>,
    ctrl: Arc<(Mutex<ControlState>, Condvar)>,
) {
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    if hr.is_err() {
        return;
    }
    let _com_guard = ComGuard;

    let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
        (unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) })
    else {
        return;
    };

    let mut meter = acquire_default_meter(&enumerator);
    let mut last_reacquire = Instant::now();
    let mut avg_energy: f32 = 0.0;
    let mut quiet_ticks: u32 = 0;
    let mut last_posted = AudioLevelSnapshot::default();

    loop {
        let (lock, cv) = &*ctrl;
        {
            let mut guard = match lock.lock() {
                Ok(g) => g,
                Err(_) => return,
            };
            while !guard.active && !guard.shutdown {
                guard = match cv.wait(guard) {
                    Ok(g) => g,
                    Err(_) => return,
                };
            }
            if guard.shutdown {
                break;
            }
        }

        if meter.is_none() || last_reacquire.elapsed() >= Duration::from_secs(3) {
            meter = acquire_default_meter(&enumerator);
            last_reacquire = Instant::now();
        }

        let (peak, left, right) = if let Some(ref m) = meter {
            let p = unsafe { m.GetPeakValue() }.unwrap_or(0.0).clamp(0.0, 1.0);
            let mut ch = [p, p];
            if unsafe { m.GetChannelsPeakValues(&mut ch) }.is_err() {
                ch = [p, p];
            }
            (p, ch[0].clamp(0.0, 1.0), ch[1].clamp(0.0, 1.0))
        } else {
            (0.0, 0.0, 0.0)
        };

        avg_energy = avg_energy * 0.86 + peak * 0.14;
        let beat = ((peak - avg_energy) * 3.0).clamp(0.0, 1.0);

        if peak < 0.008 {
            quiet_ticks = quiet_ticks.saturating_add(1);
        } else {
            quiet_ticks = 0;
        }

        let next = AudioLevelSnapshot {
            peak,
            left,
            right,
            beat,
        };

        let delta = (next.peak - last_posted.peak).abs()
            + (next.left - last_posted.left).abs()
            + (next.beat - last_posted.beat).abs();

        if delta > 0.015 || (peak >= 0.008 && quiet_ticks == 0) {
            last_posted = next;
            if let Ok(mut guard) = shared_snap.lock() {
                *guard = next;
            }
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };
        } else if quiet_ticks == 10 {
            last_posted = AudioLevelSnapshot::default();
            if let Ok(mut guard) = shared_snap.lock() {
                *guard = last_posted;
            }
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };
        }

        let sleep_ms = if quiet_ticks >= 25 { 180 } else { 40 };
        let guard = match lock.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        if !guard.shutdown && guard.active {
            let _ = cv.wait_timeout(guard, Duration::from_millis(sleep_ms));
        }
    }
}

struct ScopedCom(bool);

impl Drop for ScopedCom {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn with_default_endpoint_volume<F>(f: F) -> Option<MasterVolumeSnapshot>
where
    F: FnOnce(&IAudioEndpointVolume) -> Option<MasterVolumeSnapshot>,
{
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _guard = ScopedCom(hr.is_ok() && hr != RPC_E_CHANGED_MODE);
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let vol = device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()?;
        f(&vol)
    }
}

/// Reads the default output endpoint's master volume (0..=100) and mute state.
pub fn poll_master_volume() -> Option<MasterVolumeSnapshot> {
    with_default_endpoint_volume(|vol| unsafe {
        let scalar = vol.GetMasterVolumeLevelScalar().ok()?.clamp(0.0, 1.0);
        let muted = vol.GetMute().ok()?.as_bool();
        Some(MasterVolumeSnapshot {
            percent: (scalar * 100.0).round() as u8,
            muted,
        })
    })
}

/// Adjusts master output volume by `delta_steps` (each step = 4%) and returns new snapshot.
pub fn adjust_system_volume(delta_steps: i32) -> Option<MasterVolumeSnapshot> {
    with_default_endpoint_volume(|vol| unsafe {
        let current = vol.GetMasterVolumeLevelScalar().ok()?.clamp(0.0, 1.0);
        let next = (current + delta_steps as f32 * 0.04).clamp(0.0, 1.0);
        let _ = vol.SetMasterVolumeLevelScalar(next, std::ptr::null());
        if delta_steps > 0 {
            let _ = vol.SetMute(false, std::ptr::null());
        }
        let muted = vol.GetMute().ok().map(|b| b.as_bool()).unwrap_or(false);
        Some(MasterVolumeSnapshot {
            percent: (next * 100.0).round() as u8,
            muted,
        })
    })
}

/// Toggles master mute on the default audio endpoint.
pub fn toggle_system_mute() -> Option<MasterVolumeSnapshot> {
    with_default_endpoint_volume(|vol| unsafe {
        let was_muted = vol.GetMute().ok()?.as_bool();
        let next_mute = !was_muted;
        let _ = vol.SetMute(next_mute, std::ptr::null());
        let scalar = vol
            .GetMasterVolumeLevelScalar()
            .ok()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);
        Some(MasterVolumeSnapshot {
            percent: (scalar * 100.0).round() as u8,
            muted: next_mute,
        })
    })
}

/// Lists active Windows render audio endpoints, marking the default output device.
pub fn list_output_devices() -> Vec<AudioOutputDevice> {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _guard = ScopedCom(hr.is_ok() && hr != RPC_E_CHANGED_MODE);
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return Vec::new();
        };

        let default_id = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok()
            .and_then(|dev| dev.GetId().ok())
            .map(|pw| {
                let s = pw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pw.0 as *const _));
                s
            })
            .unwrap_or_default();

        let Ok(col) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return Vec::new();
        };
        let count = col.GetCount().unwrap_or(0);
        let mut out = Vec::with_capacity(count as usize);
        for idx in 0..count {
            let Ok(dev) = col.Item(idx) else {
                continue;
            };
            let id = dev
                .GetId()
                .ok()
                .map(|pw| {
                    let s = pw.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(pw.0 as *const _));
                    s
                })
                .unwrap_or_default();
            let mut name = String::new();
            if let Ok(store) = dev.OpenPropertyStore(STGM_READ) {
                if let Ok(mut prop) = store.GetValue(&PKEY_Device_FriendlyName) {
                    if prop.Anonymous.Anonymous.vt == VT_LPWSTR {
                        let pw = prop.Anonymous.Anonymous.Anonymous.pwszVal;
                        if !pw.is_null() {
                            name = pw.to_string().unwrap_or_default();
                        }
                    }
                    let _ = PropVariantClear(&mut prop);
                }
            }
            if !name.is_empty() {
                out.push(AudioOutputDevice {
                    name,
                    is_default: !default_id.is_empty() && id == default_id,
                });
            }
        }
        out
    }
}

/// Returns true when the default Windows speaker endpoint is actively playing audio/voice.
pub fn is_system_audio_active(threshold: f32) -> bool {
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _guard = ScopedCom(hr.is_ok() && hr != RPC_E_CHANGED_MODE);
        let Ok(enumerator): windows::core::Result<IMMDeviceEnumerator> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return false;
        };
        let Ok(device) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) else {
            return false;
        };
        let Ok(meter) = device.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) else {
            return false;
        };
        meter
            .GetPeakValue()
            .map(|peak| peak > threshold)
            .unwrap_or(false)
    }
}
