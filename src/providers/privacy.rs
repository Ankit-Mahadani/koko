//! Windows privacy indicator (active mic/cam via ConsentStore) and Startup registry toggle.

use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_QWORD, REG_SZ, REG_VALUE_TYPE,
};

const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE_NAME: PCWSTR = w!("Koko");
const MIC_CONSENT: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\microphone";
const CAM_CONSENT: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\webcam";

/// Live microphone and webcam usage state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrivacySnapshot {
    pub mic_active: bool,
    pub cam_active: bool,
}

/// Checks Windows CapabilityAccessManager registry keys for active mic/cam sessions.
pub fn poll_privacy_status() -> PrivacySnapshot {
    PrivacySnapshot {
        mic_active: is_consent_capability_active(MIC_CONSENT),
        cam_active: is_consent_capability_active(CAM_CONSENT),
    }
}

/// Returns true if Koko is registered in `HKCU\...\Run`.
pub fn is_startup_enabled() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, Some(0), KEY_READ, &mut hkey) != ERROR_SUCCESS
        {
            return false;
        }
        let res = RegQueryValueExW(hkey, RUN_VALUE_NAME, None, None, None, None);
        let _ = RegCloseKey(hkey);
        res == ERROR_SUCCESS
    }
}

/// Adds or removes Koko from `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
pub fn set_startup_enabled(enabled: bool) -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, Some(0), KEY_WRITE, &mut hkey)
            != ERROR_SUCCESS
        {
            return false;
        }
        let ok = if enabled {
            if let Ok(exe) = std::env::current_exe() {
                let cmd = format!("\"{}\"", exe.display());
                let mut wide: Vec<u16> = cmd.encode_utf16().collect();
                wide.push(0);
                let bytes = std::slice::from_raw_parts(
                    wide.as_ptr() as *const u8,
                    wide.len() * std::mem::size_of::<u16>(),
                );
                RegSetValueExW(hkey, RUN_VALUE_NAME, Some(0), REG_SZ, Some(bytes)) == ERROR_SUCCESS
            } else {
                false
            }
        } else {
            let err = RegDeleteValueW(hkey, RUN_VALUE_NAME);
            err == ERROR_SUCCESS || err.0 == 2 // ERROR_FILE_NOT_FOUND already disabled
        };
        let _ = RegCloseKey(hkey);
        ok
    }
}

fn is_consent_capability_active(root_subkey: &str) -> bool {
    if scan_consent_key(root_subkey, false) {
        return true;
    }
    let non_packaged = format!("{root_subkey}\\NonPackaged");
    scan_consent_key(&non_packaged, false)
}

fn scan_consent_key(subkey_path: &str, check_self: bool) -> bool {
    let wide_path: Vec<u16> = subkey_path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(wide_path.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        ) != ERROR_SUCCESS
        {
            return false;
        }

        if check_self && key_has_active_usage(hkey) {
            let _ = RegCloseKey(hkey);
            return true;
        }

        let mut idx = 0u32;
        let mut name_buf = [0u16; 260];
        let mut active = false;
        loop {
            let mut len = name_buf.len() as u32;
            let err = RegEnumKeyExW(
                hkey,
                idx,
                Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                &mut len,
                None,
                None,
                None,
                None,
            );
            if err != ERROR_SUCCESS {
                break;
            }
            let child_name = String::from_utf16_lossy(&name_buf[..len as usize]);
            if !child_name.eq_ignore_ascii_case("NonPackaged") {
                let child_path = format!("{subkey_path}\\{child_name}");
                let child_wide: Vec<u16> = child_path.encode_utf16().chain(Some(0)).collect();
                let mut child_key = HKEY::default();
                if RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    PCWSTR(child_wide.as_ptr()),
                    Some(0),
                    KEY_READ,
                    &mut child_key,
                ) == ERROR_SUCCESS
                {
                    let used = key_has_active_usage(child_key);
                    let _ = RegCloseKey(child_key);
                    if used {
                        active = true;
                        break;
                    }
                }
            }
            idx = idx.saturating_add(1);
        }

        let _ = RegCloseKey(hkey);
        active
    }
}

unsafe fn key_has_active_usage(hkey: HKEY) -> bool {
    let mut stop_bytes = [0u8; 8];
    let mut stop_len = 8u32;
    let mut stop_type = REG_VALUE_TYPE::default();
    if RegQueryValueExW(
        hkey,
        w!("LastUsedTimeStop"),
        None,
        Some(&mut stop_type),
        Some(stop_bytes.as_mut_ptr()),
        Some(&mut stop_len),
    ) != ERROR_SUCCESS
        || stop_type != REG_QWORD
        || stop_len != 8
    {
        return false;
    }
    let stop_val = u64::from_le_bytes(stop_bytes);
    if stop_val != 0 {
        return false;
    }

    let mut start_bytes = [0u8; 8];
    let mut start_len = 8u32;
    let mut start_type = REG_VALUE_TYPE::default();
    if RegQueryValueExW(
        hkey,
        w!("LastUsedTimeStart"),
        None,
        Some(&mut start_type),
        Some(start_bytes.as_mut_ptr()),
        Some(&mut start_len),
    ) != ERROR_SUCCESS
        || start_type != REG_QWORD
        || start_len != 8
    {
        return false;
    }
    u64::from_le_bytes(start_bytes) != 0
}
