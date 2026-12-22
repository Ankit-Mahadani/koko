//! Extracts real full-color Windows app icons (WinRT PNG logos, HICONs, and Start Menu shortcuts)
//! as premultiplied BGRA buffers ready for Direct2D `ID2D1Bitmap1`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use windows::core::HSTRING;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS,
};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapInterpolationModeHighQualityCubic,
    WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

use super::screentime::pretty_exe_label;

const KOKO_LOGO_PNG: &[u8] = include_bytes!("../../docs/assets/koko-logo.png");

/// Premultiplied 32-bit BGRA bitmap data suitable for Direct2D upload.
#[derive(Debug, Clone)]
pub struct IconRgba {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

fn exe_registry() -> &'static Mutex<HashMap<String, PathBuf>> {
    static MAP: OnceLock<Mutex<HashMap<String, PathBuf>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn shortcut_index() -> &'static [(String, PathBuf)] {
    static LIST: OnceLock<Vec<(String, PathBuf)>> = OnceLock::new();
    LIST.get_or_init(|| {
        let mut out = Vec::new();
        if let Some(pd) = std::env::var_os("ProgramData") {
            collect_shortcuts(
                &PathBuf::from(pd).join("Microsoft/Windows/Start Menu/Programs"),
                0,
                &mut out,
            );
        }
        if let Some(ad) = std::env::var_os("APPDATA") {
            collect_shortcuts(
                &PathBuf::from(ad).join("Microsoft/Windows/Start Menu/Programs"),
                0,
                &mut out,
            );
        }
        if let Some(up) = std::env::var_os("USERPROFILE") {
            collect_shortcuts(&PathBuf::from(up).join("Desktop"), 0, &mut out);
        }
        out
    })
}

fn collect_shortcuts(dir: &Path, depth: u8, out: &mut Vec<(String, PathBuf)>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_shortcuts(&path, depth + 1, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false)
        {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                let lower = stem.trim().to_ascii_lowercase();
                if !lower.is_empty() && !lower.contains("uninstall") {
                    out.push((lower, path));
                }
            }
        }
    }
}

/// Records an observed live executable path under both its stem and display label.
pub fn register_exe_path(exe_path: &str) {
    let pb = PathBuf::from(exe_path);
    let Some(stem) = pb.file_stem().and_then(|s| s.to_str()) else {
        return;
    };
    let stem_lower = stem.to_ascii_lowercase();
    let label_lower = pretty_exe_label(stem).to_ascii_lowercase();
    if let Ok(mut map) = exe_registry().lock() {
        map.entry(stem_lower).or_insert_with(|| pb.clone());
        map.entry(label_lower).or_insert(pb);
    }
}

/// Decodes PNG/ICO/BMP image bytes into a square premultiplied BGRA buffer via WIC.
pub fn decode_image_bytes(bytes: &[u8], target_px: u32) -> Option<IconRgba> {
    if bytes.is_empty() || target_px == 0 {
        return None;
    }
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let stream = factory.CreateStream().ok()?;
        stream.InitializeFromMemory(bytes).ok()?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)
            .ok()?;
        let frame = decoder.GetFrame(0).ok()?;

        let scaler = factory.CreateBitmapScaler().ok()?;
        scaler
            .Initialize(
                &frame,
                target_px,
                target_px,
                WICBitmapInterpolationModeHighQualityCubic,
            )
            .ok()?;

        let converter = factory.CreateFormatConverter().ok()?;
        converter
            .Initialize(
                &scaler,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;

        let stride = target_px * 4;
        let mut bgra = vec![0u8; (stride * target_px) as usize];
        converter
            .CopyPixels(std::ptr::null(), stride, &mut bgra)
            .ok()?;
        Some(IconRgba {
            width: target_px,
            height: target_px,
            bgra,
        })
    }
}

/// Resolves the real app logo for a display name (e.g. `"Chrome"`, `"Antigravity"`, `"OpenCode"`).
pub fn resolve_app_icon(app_name: &str, target_px: u32) -> Option<IconRgba> {
    let key = app_name.trim().to_ascii_lowercase();
    if key.is_empty() {
        return None;
    }

    // 1. Koko itself uses the exact bundled red cat PNG logo.
    if key == "koko" || key == "koko-app" || key.starts_with("koko ") {
        if let Some(img) = decode_image_bytes(KOKO_LOGO_PNG, target_px) {
            return Some(img);
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(img) = extract_hicon_bgra(&exe) {
                return Some(img);
            }
        }
    }

    // 2. Previously seen live foreground executable path.
    if let Some(pb) = exe_registry().lock().ok().and_then(|m| m.get(&key).cloned()) {
        if pb.exists() {
            if let Some(img) = extract_hicon_bgra(&pb) {
                return Some(img);
            }
        }
    }

    // 3. Running processes matching the app name / pretty label.
    if let Some(pb) = find_running_exe_for_name(&key) {
        if let Some(img) = extract_hicon_bgra(&pb) {
            return Some(img);
        }
    }

    // 4. Start Menu / Desktop shortcuts (exact match first, then substring).
    let shortcuts = shortcut_index();
    let compact_key: String = key.chars().filter(|c| c.is_alphanumeric()).collect();
    if let Some((_, path)) = shortcuts
        .iter()
        .find(|(name, _)| *name == key)
        .or_else(|| shortcuts.iter().find(|(name, _)| name.contains(&key)))
        .or_else(|| {
            if compact_key.len() >= 3 {
                shortcuts.iter().find(|(name, _)| {
                    let c: String = name.chars().filter(|ch| ch.is_alphanumeric()).collect();
                    c.contains(&compact_key)
                })
            } else {
                None
            }
        })
    {
        if let Some(img) = extract_hicon_bgra(path) {
            return Some(img);
        }
    }

    // 5. Well-known Windows executables (including Windows 11 Terminal & modern Edge).
    for (needle, rel) in [
        ("snipping", r"C:\Windows\System32\SnippingTool.exe"),
        ("notepad", r"C:\Windows\System32\notepad.exe"),
        ("calculator", r"C:\Windows\System32\calc.exe"),
        ("calc", r"C:\Windows\System32\calc.exe"),
        ("explorer", r"C:\Windows\explorer.exe"),
        ("terminal", r"C:\Windows\System32\cmd.exe"),
        ("chrome", r"C:\Program Files\Google\Chrome\Application\chrome.exe"),
        ("edge", r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"),
        ("edge", r"C:\Program Files\Microsoft\Edge\Application\msedge.exe"),
    ] {
        if key.contains(needle) {
            let p = Path::new(rel);
            if p.exists() {
                if let Some(img) = extract_hicon_bgra(p) {
                    return Some(img);
                }
            }
        }
    }

    // Check WindowsApps alias for Windows Terminal (`wt.exe`) if present.
    if key.contains("terminal") {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let wt = PathBuf::from(local).join("Microsoft/WindowsApps/wt.exe");
            if wt.exists() {
                if let Some(img) = extract_hicon_bgra(&wt) {
                    return Some(img);
                }
            }
        }
    }

    None
}

fn find_running_exe_for_name(key_lower: &str) -> Option<PathBuf> {
    let compact_key: String = key_lower.chars().filter(|c| c.is_alphanumeric()).collect();
    if compact_key.len() < 2 {
        return None;
    }
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut found: Option<PathBuf> = None;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let exe_name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                let stem = exe_name
                    .strip_suffix(".exe")
                    .or_else(|| exe_name.strip_suffix(".EXE"))
                    .unwrap_or(&exe_name);
                let stem_lower = stem.to_ascii_lowercase();
                let pretty_lower = pretty_exe_label(stem).to_ascii_lowercase();
                if stem_lower == key_lower
                    || pretty_lower == key_lower
                    || (compact_key.len() >= 3 && stem_lower.contains(&compact_key))
                {
                    if let Ok(proc_h) =
                        OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID)
                    {
                        let mut buf = [0u16; 260];
                        let mut len = buf.len() as u32;
                        let ok = QueryFullProcessImageNameW(
                            proc_h,
                            PROCESS_NAME_WIN32,
                            windows::core::PWSTR(buf.as_mut_ptr()),
                            &mut len,
                        )
                        .is_ok();
                        let _ = CloseHandle(proc_h);
                        if ok && len > 0 {
                            let pb = PathBuf::from(String::from_utf16_lossy(&buf[..len as usize]));
                            if pb.exists() {
                                found = Some(pb);
                                break;
                            }
                        }
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
        found
    }
}

/// Extracts a file/shortcut/executable's shell `HICON` into premultiplied BGRA pixels.
fn extract_hicon_bgra(path: &Path) -> Option<IconRgba> {
    let path_w = HSTRING::from(path.to_string_lossy().as_ref());
    let mut shfi = SHFILEINFOW::default();
    let res = unsafe {
        SHGetFileInfoW(
            &path_w,
            Default::default(),
            Some(&mut shfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        )
    };
    if res == 0 || shfi.hIcon.0.is_null() {
        return None;
    }

    let result = unsafe {
        let mut icon_info = ICONINFO::default();
        let ok = GetIconInfo(shfi.hIcon, &mut icon_info).is_ok();
        let img = if ok {
            let color_res = read_hbitmap_bgra(icon_info.hbmColor, icon_info.hbmMask);
            if !icon_info.hbmColor.0.is_null() {
                let _ = DeleteObject(icon_info.hbmColor.into());
            }
            if !icon_info.hbmMask.0.is_null() {
                let _ = DeleteObject(icon_info.hbmMask.into());
            }
            color_res
        } else {
            None
        };
        let _ = DestroyIcon(shfi.hIcon);
        img
    };
    result
}

unsafe fn read_hbitmap_bgra(
    hbm_color: windows::Win32::Graphics::Gdi::HBITMAP,
    hbm_mask: windows::Win32::Graphics::Gdi::HBITMAP,
) -> Option<IconRgba> {
    if hbm_color.0.is_null() {
        return None;
    }
    let mut bm = BITMAP::default();
    if GetObjectW(
        hbm_color.into(),
        std::mem::size_of::<BITMAP>() as i32,
        Some((&mut bm as *mut BITMAP).cast()),
    ) == 0
    {
        return None;
    }
    let w = bm.bmWidth;
    let h = bm.bmHeight.abs();
    if w <= 0 || h <= 0 || w > 256 || h > 256 {
        return None;
    }

    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    let hdc = GetDC(None);
    let copied = GetDIBits(
        hdc,
        hbm_color,
        0,
        h as u32,
        Some(bgra.as_mut_ptr().cast()),
        &mut bmi,
        DIB_RGB_COLORS,
    );
    if copied == 0 {
        ReleaseDC(None, hdc);
        return None;
    }

    let any_alpha = bgra.chunks_exact(4).any(|px| px[3] != 0);
    if !any_alpha && !hbm_mask.0.is_null() {
        // Legacy icon without 32-bit alpha channel: apply AND mask bitmap.
        let mut mask = vec![0u8; (w * h * 4) as usize];
        let mut mask_bmi = bmi;
        let m_copied = GetDIBits(
            hdc,
            hbm_mask,
            0,
            h as u32,
            Some(mask.as_mut_ptr().cast()),
            &mut mask_bmi,
            DIB_RGB_COLORS,
        );
        if m_copied > 0 {
            for (px, mpx) in bgra.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                px[3] = if mpx[0] == 0 { 255 } else { 0 };
            }
        } else {
            for px in bgra.chunks_exact_mut(4) {
                px[3] = 255;
            }
        }
    }
    ReleaseDC(None, hdc);

    // Premultiply RGB by alpha for Direct2D `D2D1_ALPHA_MODE_PREMULTIPLIED`.
    for px in bgra.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a < 255 {
            px[0] = ((px[0] as u32 * a + 127) / 255) as u8;
            px[1] = ((px[1] as u32 * a + 127) / 255) as u8;
            px[2] = ((px[2] as u32 * a + 127) / 255) as u8;
        }
    }

    Some(IconRgba {
        width: w as u32,
        height: h as u32,
        bgra,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_builtin_windows_app_icons() {
        for app in ["Explorer", "Notepad", "Calculator", "Terminal", "Edge", "Koko"] {
            let icon = resolve_app_icon(app, 48)
                .unwrap_or_else(|| panic!("expected real icon for {app}"));
            assert!(icon.width > 0 && icon.height > 0);
            assert_eq!(icon.bgra.len(), (icon.width * icon.height * 4) as usize);
        }
    }
}
