//! Developer workflow providers: Git branch/dirty watcher, active build detector, and localhost port radar.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
    TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const AF_INET: u32 = 2;

/// Git repository branch and dirty file summary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitStatus {
    pub repo_name: String,
    pub repo_root: String,
    pub branch: String,
    pub dirty_count: usize,
}

/// Active listening localhost development port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevServerPort {
    pub port: u16,
    pub process: String,
}

/// Combined live developer snapshot.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DevSnapshot {
    pub git: Option<GitStatus>,
    pub active_build: Option<String>,
    pub ports: Vec<DevServerPort>,
}

/// Polls Git branch/dirty state (running `git status --porcelain` when requested), active builds, and localhost ports.
pub fn poll_dev_snapshot(configured_repo: &str, check_git_dirty: bool) -> DevSnapshot {
    let git = read_git_status(configured_repo, check_git_dirty);
    let active_build = scan_active_build();
    let ports = scan_localhost_ports();
    DevSnapshot {
        git,
        active_build,
        ports,
    }
}

/// Locates `.git` from `configured_repo` (or current working dir) and reads branch + dirty count.
pub fn read_git_status(configured_repo: &str, check_dirty: bool) -> Option<GitStatus> {
    let start = if !configured_repo.trim().is_empty() {
        PathBuf::from(configured_repo.trim())
    } else {
        std::env::current_dir().ok()?
    };

    let repo_root = find_git_root(&start)?;
    let git_dir = repo_root.join(".git");
    let head_path = if git_dir.is_file() {
        // Handle worktrees/submodules whose `.git` file contains `gitdir: <path>`.
        let raw = fs::read_to_string(&git_dir).ok()?;
        let sub = raw.strip_prefix("gitdir:")?.trim();
        let resolved = if Path::new(sub).is_absolute() {
            PathBuf::from(sub)
        } else {
            repo_root.join(sub)
        };
        resolved.join("HEAD")
    } else {
        git_dir.join("HEAD")
    };

    let head = fs::read_to_string(&head_path).ok()?;
    let trimmed = head.trim();
    let branch = if let Some(rest) = trimmed.strip_prefix("ref: refs/heads/") {
        rest.to_string()
    } else if let Some(rest) = trimmed.strip_prefix("ref: ") {
        rest.rsplit('/').next().unwrap_or(rest).to_string()
    } else {
        trimmed.chars().take(7).collect()
    };

    let dirty_count = if check_dirty {
        run_git_dirty_count(&repo_root).unwrap_or(0)
    } else {
        0
    };

    let repo_name = repo_root
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("repo")
        .to_string();

    Some(GitStatus {
        repo_name,
        repo_root: repo_root.to_string_lossy().into_owned(),
        branch,
        dirty_count,
    })
}

fn find_git_root(start: &Path) -> Option<PathBuf> {
    let mut cur = if start.is_file() {
        start.parent()?.to_path_buf()
    } else {
        start.to_path_buf()
    };
    for _ in 0..8 {
        if cur.join(".git").exists() {
            return Some(cur);
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

fn run_git_dirty_count(repo_root: &Path) -> Option<usize> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["status", "--porcelain"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Some(text.lines().filter(|l| !l.trim().is_empty()).count())
}

/// Scans running compiler / bundler processes to show live build activity.
pub fn scan_active_build() -> Option<String> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()? };
    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    let mut found: Option<String> = None;
    let ok = unsafe { Process32FirstW(snapshot, &mut entry).is_ok() };
    if ok {
        loop {
            let end = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
            let lower = name.to_ascii_lowercase();
            let label = match lower.as_str() {
                "cargo.exe" => Some("cargo"),
                "rustc.exe" => Some("rustc"),
                "msbuild.exe" => Some("msbuild"),
                "vite.exe" => Some("vite"),
                "tsc.exe" => Some("tsc"),
                "npm.exe" => Some("npm"),
                "pnpm.exe" => Some("pnpm"),
                "gradle.exe" | "gradlew.exe" => Some("gradle"),
                "go.exe" => Some("go build"),
                _ => None,
            };
            if let Some(lbl) = label {
                found = Some(lbl.to_string());
                break;
            }
            if unsafe { Process32NextW(snapshot, &mut entry).is_err() } {
                break;
            }
        }
    }
    let _ = unsafe { CloseHandle(snapshot) };
    found
}

/// Queries Windows IPv4 TCP listener table for active local dev server ports.
pub fn scan_localhost_ports() -> Vec<DevServerPort> {
    let mut size: u32 = 0;
    let first = unsafe {
        GetExtendedTcpTable(
            None,
            &mut size,
            true,
            AF_INET,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if first != ERROR_INSUFFICIENT_BUFFER.0 || size == 0 {
        return Vec::new();
    }

    let mut buf = vec![0u8; size as usize];
    let second = unsafe {
        GetExtendedTcpTable(
            Some(buf.as_mut_ptr().cast()),
            &mut size,
            true,
            AF_INET,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        )
    };
    if second != NO_ERROR.0 {
        return Vec::new();
    }

    if buf.len() < std::mem::size_of::<u32>() {
        return Vec::new();
    }

    let table_ptr = buf.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
    let num_entries = unsafe { (*table_ptr).dwNumEntries } as usize;
    let header_bytes = std::mem::size_of::<u32>();
    let row_size = std::mem::size_of::<MIB_TCPROW_OWNER_PID>();
    if buf.len() < header_bytes + num_entries.saturating_mul(row_size) {
        return Vec::new();
    }

    let rows = unsafe { std::slice::from_raw_parts((*table_ptr).table.as_ptr(), num_entries) };
    let mut by_port: BTreeMap<u16, String> = BTreeMap::new();
    let ignored: HashSet<&'static str> = [
        "svchost",
        "system",
        "services",
        "lsass",
        "wininit",
        "spoolsv",
        "msdtc",
        "dashost",
    ]
    .into_iter()
    .collect();

    for row in rows {
        let port = u16::from_be(row.dwLocalPort as u16);
        // Focus on typical localhost dev ports (`1024..=9999`, plus HTTP 80 / 1420 / common dev ranges).
        let is_dev_range = (1024..=9999).contains(&port) || port == 80 || port == 10000;
        // Bind to 127.0.0.1 (0x0100007F in network byte order -> 0x0100007F) or 0.0.0.0 (0).
        let is_local = row.dwLocalAddr == 0 || row.dwLocalAddr == 0x0100_007F;
        if !is_dev_range || !is_local || row.dwOwningPid <= 4 {
            continue;
        }
        if by_port.contains_key(&port) {
            continue;
        }
        let proc_name = pid_exe_stem(row.dwOwningPid).unwrap_or_else(|| "app".to_string());
        let lower = proc_name.to_ascii_lowercase();
        if ignored.contains(lower.as_str()) {
            continue;
        }
        by_port.insert(port, proc_name);
    }

    by_port
        .into_iter()
        .take(8)
        .map(|(port, process)| DevServerPort { port, process })
        .collect()
}

fn pid_exe_stem(pid: u32) -> Option<String> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok && len > 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            let stem = Path::new(&full).file_stem()?.to_str()?.to_string();
            Some(stem)
        } else {
            None
        }
    }
}
