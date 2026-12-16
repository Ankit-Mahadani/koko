//! Event-driven Windows Notification Listener running on a background WinRT MTA thread.

use std::collections::HashSet;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};

use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::Management::{
    UserNotificationListener, UserNotificationListenerAccessStatus,
};
use windows::UI::Notifications::{
    KnownNotificationBindings, NotificationKinds, UserNotificationChangedEventArgs,
};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

/// Parsed Windows toast notification shown in Koko.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastItem {
    pub id: u32,
    pub app_name: String,
    pub title: String,
    pub body: String,
}

/// Snapshot of notifications and access permission status.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NotificationSnapshot {
    pub allowed: bool,
    pub items: Vec<ToastItem>,
    pub newest_toast: Option<ToastItem>,
}

enum WorkerMsg {
    Refresh,
    Dismiss(u32),
    ClearAll,
    Shutdown,
}

/// Owns the background `koko-notif` WinRT listener thread.
pub struct NotificationProvider {
    snapshot: Arc<Mutex<NotificationSnapshot>>,
    tx: mpsc::Sender<WorkerMsg>,
    worker: Option<JoinHandle<()>>,
}

impl NotificationProvider {
    /// Starts the notification listener and posts `notify_msg` to `hwnd` on changes.
    pub fn start(hwnd: HWND, notify_msg: u32) -> Self {
        let snapshot = Arc::new(Mutex::new(NotificationSnapshot::default()));
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        let shared = Arc::clone(&snapshot);
        let worker_tx = tx.clone();
        let hwnd_raw = hwnd.0 as isize;

        let worker = thread::Builder::new()
            .name("koko-notif".to_string())
            .spawn(move || {
                run_notif_worker(hwnd_raw, notify_msg, shared, worker_tx, rx);
            })
            .ok();

        Self {
            snapshot,
            tx,
            worker,
        }
    }

    /// Returns a cloned copy of the latest notification snapshot.
    pub fn snapshot(&self) -> NotificationSnapshot {
        self.snapshot
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// Dismisses a single notification in Windows Action Center and locally.
    pub fn dismiss(&self, id: u32) {
        let _ = self.tx.send(WorkerMsg::Dismiss(id));
    }

    /// Dismisses all currently loaded toast notifications.
    pub fn clear_all(&self) {
        let _ = self.tx.send(WorkerMsg::ClearAll);
    }
}

impl Drop for NotificationProvider {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerMsg::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

struct WinRtGuard;

impl Drop for WinRtGuard {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

fn run_notif_worker(
    hwnd_raw: isize,
    notify_msg: u32,
    shared: Arc<Mutex<NotificationSnapshot>>,
    tx: mpsc::Sender<WorkerMsg>,
    rx: mpsc::Receiver<WorkerMsg>,
) {
    if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
        return;
    }
    let _guard = WinRtGuard;

    let Ok(listener) = UserNotificationListener::Current() else {
        return;
    };

    let mut status = listener
        .GetAccessStatus()
        .unwrap_or(UserNotificationListenerAccessStatus::Unspecified);
    if status == UserNotificationListenerAccessStatus::Unspecified {
        if let Ok(op) = listener.RequestAccessAsync() {
            if let Ok(req_status) = op.join() {
                status = req_status;
            }
        }
    }

    if status != UserNotificationListenerAccessStatus::Allowed {
        if let Ok(mut g) = shared.lock() {
            g.allowed = false;
        }
        let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
        let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };
        return;
    }

    let tx_cb = tx.clone();
    let token = listener
        .NotificationChanged(&TypedEventHandler::<
            UserNotificationListener,
            UserNotificationChangedEventArgs,
        >::new(move |_, _| {
            let _ = tx_cb.send(WorkerMsg::Refresh);
            Ok(())
        }))
        .ok();

    let mut seen_ids: HashSet<u32> = HashSet::new();
    let initial = fetch_toasts(&listener);
    for item in &initial {
        seen_ids.insert(item.id);
    }
    if let Ok(mut g) = shared.lock() {
        g.allowed = true;
        g.items = initial;
        g.newest_toast = None;
    }
    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };

    while let Ok(msg) = rx.recv() {
        match msg {
            WorkerMsg::Refresh => {
                let mut exit = false;
                while let Ok(extra) = rx.try_recv() {
                    match extra {
                        WorkerMsg::Shutdown => {
                            exit = true;
                            break;
                        }
                        WorkerMsg::Dismiss(id) => {
                            let _ = listener.RemoveNotification(id);
                        }
                        WorkerMsg::ClearAll => {
                            let cur = fetch_toasts(&listener);
                            for item in cur {
                                let _ = listener.RemoveNotification(item.id);
                            }
                        }
                        WorkerMsg::Refresh => {}
                    }
                }
                if exit {
                    break;
                }
                refresh_and_post(&listener, &mut seen_ids, &shared, hwnd_raw, notify_msg);
            }
            WorkerMsg::Dismiss(id) => {
                let _ = listener.RemoveNotification(id);
                refresh_and_post(&listener, &mut seen_ids, &shared, hwnd_raw, notify_msg);
            }
            WorkerMsg::ClearAll => {
                let cur = fetch_toasts(&listener);
                for item in cur {
                    let _ = listener.RemoveNotification(item.id);
                }
                refresh_and_post(&listener, &mut seen_ids, &shared, hwnd_raw, notify_msg);
            }
            WorkerMsg::Shutdown => break,
        }
    }

    if let Some(tok) = token {
        let _ = listener.RemoveNotificationChanged(tok);
    }
}

fn refresh_and_post(
    listener: &UserNotificationListener,
    seen_ids: &mut HashSet<u32>,
    shared: &Arc<Mutex<NotificationSnapshot>>,
    hwnd_raw: isize,
    notify_msg: u32,
) {
    let items = fetch_toasts(listener);
    let newest_toast = items.iter().find(|it| !seen_ids.contains(&it.id)).cloned();
    for item in &items {
        seen_ids.insert(item.id);
    }
    if let Ok(mut g) = shared.lock() {
        g.allowed = true;
        g.items = items;
        g.newest_toast = newest_toast;
    }
    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };
}

fn fetch_toasts(listener: &UserNotificationListener) -> Vec<ToastItem> {
    let Ok(op) = listener.GetNotificationsAsync(NotificationKinds::Toast) else {
        return Vec::new();
    };
    let Ok(list) = op.join() else {
        return Vec::new();
    };
    let count = list.Size().unwrap_or(0);
    let binding_name = KnownNotificationBindings::ToastGeneric().ok();

    let mut out = Vec::new();
    // Iterate newest-first (end of list is usually most recent in Windows Action Center).
    for idx in (0..count).rev() {
        if out.len() >= 12 {
            break;
        }
        let Ok(notif) = list.GetAt(idx) else {
            continue;
        };
        let id = notif.Id().unwrap_or(0);
        let app_name = notif
            .AppInfo()
            .and_then(|ai| ai.DisplayInfo())
            .and_then(|di| di.DisplayName())
            .ok()
            .map(|s| s.to_string_lossy().trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Windows".to_string());

        let mut title = String::new();
        let mut body = String::new();
        if let (Ok(inner), Some(ref bname)) = (notif.Notification(), &binding_name) {
            if let Ok(visual) = inner.Visual() {
                if let Ok(binding) = visual.GetBinding(bname) {
                    if let Ok(elements) = binding.GetTextElements() {
                        let ec = elements.Size().unwrap_or(0);
                        for i in 0..ec {
                            if let Ok(el) = elements.GetAt(i) {
                                if let Ok(txt) = el.Text() {
                                    let s = txt.to_string_lossy().trim().to_string();
                                    if s.is_empty() {
                                        continue;
                                    }
                                    if title.is_empty() {
                                        title = s;
                                    } else if body.is_empty() {
                                        body = s;
                                    } else {
                                        body.push(' ');
                                        body.push_str(&s);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if title.is_empty() && body.is_empty() {
            title = "New notification".to_string();
        }
        out.push(ToastItem {
            id,
            app_name,
            title,
            body,
        });
    }
    out
}
