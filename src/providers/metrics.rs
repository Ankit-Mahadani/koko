//! Real-time system telemetry provider (FPS, CPU, GPU, RAM, and Disk) on a sleep-gated thread.

use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetCompositionTimingInfo, DWM_TIMING_INFO};
use windows::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W,
    PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::Win32::System::Threading::GetSystemTimes;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Selectable live system telemetry metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MetricKind {
    Fps = 0,
    Cpu = 1,
    Gpu = 2,
    Ram = 3,
    Disk = 4,
    Net = 5,
}

impl MetricKind {
    pub const ALL: [MetricKind; 6] = [
        MetricKind::Fps,
        MetricKind::Cpu,
        MetricKind::Gpu,
        MetricKind::Ram,
        MetricKind::Disk,
        MetricKind::Net,
    ];

    pub fn short_label(self) -> &'static str {
        match self {
            MetricKind::Fps => "FPS",
            MetricKind::Cpu => "CPU",
            MetricKind::Gpu => "GPU",
            MetricKind::Ram => "RAM",
            MetricKind::Disk => "Disk",
            MetricKind::Net => "Net",
        }
    }
}

/// Snapshot of real-time system metrics.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MetricsSnapshot {
    pub fps: u32,
    pub refresh_hz: u32,
    pub cpu_pct: u8,
    pub gpu_pct: u8,
    pub ram_pct: u8,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub disk_pct: u8,
    pub disk_free_gb: u32,
    pub net_down_kbps: f32,
    pub net_up_kbps: f32,
    pub battery_pct: Option<u8>,
    pub ac_online: Option<bool>,
}

impl MetricsSnapshot {
    /// Formats a compact badge string for the collapsed pill.
    pub fn pill_text(&self, kind: MetricKind) -> String {
        match kind {
            MetricKind::Fps => format!("FPS {}", self.fps),
            MetricKind::Cpu => format!("CPU {}%", self.cpu_pct),
            MetricKind::Gpu => format!("GPU {}%", self.gpu_pct),
            MetricKind::Ram => format!("RAM {}%", self.ram_pct),
            MetricKind::Disk => format!("DSK {}%", self.disk_pct),
            MetricKind::Net => format!(
                "NET {} {}",
                format_rate_compact("↓", self.net_down_kbps),
                format_rate_compact("↑", self.net_up_kbps)
            ),
        }
    }

    /// Returns `(big_value, sub_detail, progress_0_to_1)` for the Stats tab card.
    pub fn card_display(&self, kind: MetricKind) -> (String, String, f32) {
        match kind {
            MetricKind::Fps => {
                let ceiling = self.refresh_hz.max(60) as f32;
                let frac = (self.fps as f32 / ceiling).clamp(0.0, 1.0);
                (
                    format!("{}", self.fps),
                    format!("/ {} Hz", self.refresh_hz.max(60)),
                    frac,
                )
            }
            MetricKind::Cpu => (
                format!("{}%", self.cpu_pct),
                "Processor".to_string(),
                self.cpu_pct as f32 / 100.0,
            ),
            MetricKind::Gpu => (
                format!("{}%", self.gpu_pct),
                "3D Engine".to_string(),
                self.gpu_pct as f32 / 100.0,
            ),
            MetricKind::Ram => (
                format!("{}%", self.ram_pct),
                format!("{:.1}/{:.0} GB", self.ram_used_gb, self.ram_total_gb),
                self.ram_pct as f32 / 100.0,
            ),
            MetricKind::Disk => (
                format!("{}%", self.disk_pct),
                format!("{} GB free", self.disk_free_gb),
                self.disk_pct as f32 / 100.0,
            ),
            MetricKind::Net => {
                let peak = self.net_down_kbps.max(self.net_up_kbps);
                let frac = (peak / 10_240.0).clamp(0.0, 1.0);
                (
                    format_rate_compact("↓", self.net_down_kbps),
                    format!("{} • WiFi/Eth", format_rate_compact("↑", self.net_up_kbps)),
                    frac,
                )
            }
        }
    }
}

fn format_rate_compact(arrow: &str, kbps: f32) -> String {
    if kbps >= 1024.0 {
        format!("{arrow}{:.1}M", kbps / 1024.0)
    } else {
        format!("{arrow}{:.0}K", kbps.max(0.0))
    }
}

struct ControlState {
    active: bool,
    shutdown: bool,
}

/// Owns the sleep-gated `koko-metrics` worker thread.
pub struct MetricsProvider {
    snapshot: Arc<Mutex<MetricsSnapshot>>,
    ctrl: Arc<(Mutex<ControlState>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl MetricsProvider {
    /// Spawns the metrics collector thread (initially paused until `set_active(true)`).
    pub fn start(hwnd: HWND, notify_msg: u32) -> Self {
        let snapshot = Arc::new(Mutex::new(MetricsSnapshot::default()));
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
            .name("koko-metrics".to_string())
            .spawn(move || {
                run_metrics_worker(hwnd_raw, notify_msg, snap_worker, ctrl_worker);
            })
            .ok();

        Self {
            snapshot,
            ctrl,
            worker,
        }
    }

    /// Enables or pauses 1Hz telemetry collection; sleeping threads consume 0% CPU.
    pub fn set_active(&self, active: bool) {
        let (lock, cv) = &*self.ctrl;
        if let Ok(mut guard) = lock.lock() {
            if guard.active != active {
                guard.active = active;
                cv.notify_all();
            }
        }
    }

    /// Returns the latest telemetry snapshot.
    pub fn snapshot(&self) -> MetricsSnapshot {
        self.snapshot
            .lock()
            .map(|guard| *guard)
            .unwrap_or_default()
    }
}

impl Drop for MetricsProvider {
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

struct PdhSampler {
    query: PDH_HQUERY,
    disk_counter: PDH_HCOUNTER,
    gpu_counter: PDH_HCOUNTER,
    gpu_buf: Vec<u8>,
}

impl PdhSampler {
    fn new() -> Option<Self> {
        let mut query = PDH_HQUERY::default();
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut query) } != 0 {
            return None;
        }

        let mut disk_counter = PDH_HCOUNTER::default();
        let _ = unsafe {
            PdhAddEnglishCounterW(
                query,
                w!("\\PhysicalDisk(_Total)\\% Disk Time"),
                0,
                &mut disk_counter,
            )
        };

        let mut gpu_counter = PDH_HCOUNTER::default();
        let _ = unsafe {
            PdhAddEnglishCounterW(
                query,
                w!("\\GPU Engine(*engtype_3D)\\Utilization Percentage"),
                0,
                &mut gpu_counter,
            )
        };

        // Prime first sample (rate counters require two samples).
        let _ = unsafe { PdhCollectQueryData(query) };

        Some(Self {
            query,
            disk_counter,
            gpu_counter,
            gpu_buf: Vec::with_capacity(8192),
        })
    }

    fn collect(&mut self) -> (u8, u8) {
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return (0, 0);
        }

        let disk_pct = if !self.disk_counter.0.is_null() {
            let mut val = PDH_FMT_COUNTERVALUE::default();
            if unsafe {
                PdhGetFormattedCounterValue(self.disk_counter, PDH_FMT_DOUBLE, None, &mut val)
            } == 0
            {
                let v = unsafe { val.Anonymous.doubleValue };
                v.clamp(0.0, 100.0).round() as u8
            } else {
                0
            }
        } else {
            0
        };

        let gpu_pct = if !self.gpu_counter.0.is_null() {
            self.sample_gpu_3d_pct()
        } else {
            0
        };

        (gpu_pct, disk_pct)
    }

    fn sample_gpu_3d_pct(&mut self) -> u8 {
        let mut buf_size: u32 = self.gpu_buf.len() as u32;
        let mut count: u32 = 0;

        let mut status = unsafe {
            PdhGetFormattedCounterArrayW(
                self.gpu_counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut count,
                if self.gpu_buf.is_empty() {
                    None
                } else {
                    Some(self.gpu_buf.as_mut_ptr().cast())
                },
            )
        };

        if status == PDH_MORE_DATA && buf_size > 0 {
            self.gpu_buf.resize(buf_size as usize, 0);
            status = unsafe {
                PdhGetFormattedCounterArrayW(
                    self.gpu_counter,
                    PDH_FMT_DOUBLE,
                    &mut buf_size,
                    &mut count,
                    Some(self.gpu_buf.as_mut_ptr().cast()),
                )
            };
        }

        if status != 0 || count == 0 {
            return 0;
        }

        let items = unsafe {
            std::slice::from_raw_parts(
                self.gpu_buf.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
                count as usize,
            )
        };
        let total: f64 = items
            .iter()
            .map(|item| unsafe { item.FmtValue.Anonymous.doubleValue }.max(0.0))
            .sum();
        total.clamp(0.0, 100.0).round() as u8
    }
}

impl Drop for PdhSampler {
    fn drop(&mut self) {
        if !self.query.0.is_null() {
            let _ = unsafe { PdhCloseQuery(self.query) };
        }
    }
}

fn run_metrics_worker(
    hwnd_raw: isize,
    notify_msg: u32,
    shared_snap: Arc<Mutex<MetricsSnapshot>>,
    ctrl: Arc<(Mutex<ControlState>, Condvar)>,
) {
    let mut pdh: Option<PdhSampler> = None;
    let mut prev_cpu = read_cpu_times();
    let mut prev_dwm = read_dwm_timing();
    let mut prev_net = read_net_octets();
    let mut last_sample = Instant::now();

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

        if pdh.is_none() {
            pdh = PdhSampler::new();
        }

        let now = Instant::now();
        let elapsed_s = now.duration_since(last_sample).as_secs_f64().max(0.2);
        last_sample = now;

        let cur_cpu = read_cpu_times();
        let cpu_pct = compute_cpu_pct(prev_cpu, cur_cpu);
        prev_cpu = cur_cpu;

        let cur_dwm = read_dwm_timing();
        let (fps, refresh_hz) = compute_dwm_fps(prev_dwm, cur_dwm, elapsed_s);
        prev_dwm = cur_dwm;

        let (gpu_pct, disk_pct) = pdh.as_mut().map(|p| p.collect()).unwrap_or((0, 0));
        let (ram_pct, ram_used_gb, ram_total_gb) = read_ram();
        let disk_free_gb = read_disk_free_gb();
        let cur_net = read_net_octets();
        let (net_down_kbps, net_up_kbps) = compute_net_kbps(prev_net, cur_net, elapsed_s);
        prev_net = cur_net;
        let (battery_pct, ac_online) = read_power_status();

        let next = MetricsSnapshot {
            fps,
            refresh_hz,
            cpu_pct,
            gpu_pct,
            ram_pct,
            ram_used_gb,
            ram_total_gb,
            disk_pct,
            disk_free_gb,
            net_down_kbps,
            net_up_kbps,
            battery_pct,
            ac_online,
        };

        if let Ok(mut guard) = shared_snap.lock() {
            *guard = next;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };

        // Sleep ~1s unless woken early to shut down or pause.
        let guard = match lock.lock() {
            Ok(g) => g,
            Err(_) => return,
        };
        if !guard.shutdown && guard.active {
            let _ = cv.wait_timeout(guard, Duration::from_millis(1000));
        }
    }
}

fn read_cpu_times() -> Option<(u64, u64, u64)> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
    }
    Some((ft_u64(idle), ft_u64(kernel), ft_u64(user)))
}

fn ft_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn compute_cpu_pct(prev: Option<(u64, u64, u64)>, cur: Option<(u64, u64, u64)>) -> u8 {
    let (Some((pi, pk, pu)), Some((ci, ck, cu))) = (prev, cur) else {
        return 0;
    };
    let di = ci.saturating_sub(pi);
    let dk = ck.saturating_sub(pk);
    let du = cu.saturating_sub(pu);
    let total = dk + du;
    if total == 0 {
        return 0;
    }
    let busy = total.saturating_sub(di);
    ((busy * 100) / total).min(100) as u8
}

fn read_dwm_timing() -> Option<(u64, u32)> {
    let mut ti = DWM_TIMING_INFO {
        cbSize: std::mem::size_of::<DWM_TIMING_INFO>() as u32,
        ..Default::default()
    };
    if unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut ti) }.is_ok() {
        let den = ti.rateRefresh.uiDenominator.max(1);
        let hz = (ti.rateRefresh.uiNumerator / den).max(60);
        Some((ti.cFrame, hz))
    } else {
        None
    }
}

fn compute_dwm_fps(prev: Option<(u64, u32)>, cur: Option<(u64, u32)>, elapsed_s: f64) -> (u32, u32) {
    let (Some((pf, _)), Some((cf, hz))) = (prev, cur) else {
        return (0, 60);
    };
    let df = cf.saturating_sub(pf);
    let fps = ((df as f64) / elapsed_s).round() as u32;
    (fps.min(hz), hz)
}

fn read_ram() -> (u8, f32, f32) {
    let mut mem = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok() {
        let total_gb = mem.ullTotalPhys as f32 / (1024.0 * 1024.0 * 1024.0);
        let avail_gb = mem.ullAvailPhys as f32 / (1024.0 * 1024.0 * 1024.0);
        let used_gb = (total_gb - avail_gb).max(0.0);
        (mem.dwMemoryLoad.min(100) as u8, used_gb, total_gb)
    } else {
        (0, 0.0, 0.0)
    }
}

fn read_disk_free_gb() -> u32 {
    let mut free_avail: u64 = 0;
    if unsafe { GetDiskFreeSpaceExW(w!("C:\\"), Some(&mut free_avail), None, None) }.is_ok() {
        (free_avail / (1024 * 1024 * 1024)) as u32
    } else {
        0
    }
}

fn read_net_octets() -> Option<(u64, u64)> {
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        if GetIfTable2(&mut table) != ERROR_SUCCESS || table.is_null() {
            return None;
        }
        let num = (*table).NumEntries as usize;
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), num);
        let mut in_bytes = 0u64;
        let mut out_bytes = 0u64;
        for row in rows {
            // Skip software loopback (IF_TYPE_SOFTWARE_LOOPBACK = 24) and inactive links.
            if row.Type != 24 && row.OperStatus == IfOperStatusUp {
                in_bytes = in_bytes.saturating_add(row.InOctets);
                out_bytes = out_bytes.saturating_add(row.OutOctets);
            }
        }
        FreeMibTable(table as *const _);
        Some((in_bytes, out_bytes))
    }
}

fn compute_net_kbps(prev: Option<(u64, u64)>, cur: Option<(u64, u64)>, elapsed_s: f64) -> (f32, f32) {
    let (Some((pi, po)), Some((ci, co))) = (prev, cur) else {
        return (0.0, 0.0);
    };
    let di = ci.saturating_sub(pi) as f64;
    let do_ = co.saturating_sub(po) as f64;
    let down = (di / 1024.0 / elapsed_s).max(0.0) as f32;
    let up = (do_ / 1024.0 / elapsed_s).max(0.0) as f32;
    (down, up)
}

fn read_power_status() -> (Option<u8>, Option<bool>) {
    let mut ps = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut ps) }.is_ok() {
        let ac = match ps.ACLineStatus {
            1 => Some(true),
            0 => Some(false),
            _ => None,
        };
        let batt = if ps.BatteryFlag & 128 != 0 || ps.BatteryLifePercent == 255 {
            None
        } else {
            Some(ps.BatteryLifePercent.min(100))
        };
        (batt, ac)
    } else {
        (None, None)
    }
}
