//! Sleep-gated Windows Core Audio peak meter (`IAudioMeterInformation`) for reactive ambient light.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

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
