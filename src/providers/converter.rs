//! Smart file converter & multi-file merger (images, videos, audio, PDFs).
//! Uses native Win32 common dialogs (`comdlg32.dll`) plus `ffmpeg` / Python Pillow.

use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Foundation::HWND;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const OFN_ALLOWMULTISELECT: u32 = 0x0000_0200;
const OFN_EXPLORER: u32 = 0x0008_0000;
const OFN_FILEMUSTEXIST: u32 = 0x0000_1000;
const OFN_PATHMUSTEXIST: u32 = 0x0000_0800;
const OFN_NOCHANGEDIR: u32 = 0x0000_0008;
const OFN_OVERWRITEPROMPT: u32 = 0x0000_0002;

#[repr(C)]
#[allow(non_snake_case)]
struct OPENFILENAMEW {
    lStructSize: u32,
    hwndOwner: isize,
    hInstance: isize,
    lpstrFilter: *const u16,
    lpstrCustomFilter: *mut u16,
    nMaxCustFilter: u32,
    nFilterIndex: u32,
    lpstrFile: *mut u16,
    nMaxFile: u32,
    lpstrFileTitle: *mut u16,
    nMaxFileTitle: u32,
    lpstrInitialDir: *const u16,
    lpstrTitle: *const u16,
    Flags: u32,
    nFileOffset: u16,
    nFileExtension: u16,
    lpstrDefExt: *const u16,
    lCustData: isize,
    lpfnHook: isize,
    lpTemplateName: *const u16,
    pvReserved: *mut core::ffi::c_void,
    dwReserved: u32,
    FlagsEx: u32,
}

#[link(name = "comdlg32")]
extern "system" {
    fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
    fn GetSaveFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Opens a native Win32 multi-file picker dialog.
pub fn pick_files_dialog(hwnd: HWND) -> Vec<PathBuf> {
    let mut buf = vec![0u16; 32768];
    let filter: Vec<u16> = "All Files (*.*)\0*.*\0Images\0*.png;*.jpg;*.jpeg;*.webp;*.bmp;*.gif;*.ico;*.avif\0Videos\0*.mp4;*.mov;*.mpg;*.mpeg;*.mkv;*.avi;*.webm\0Audio\0*.mp3;*.wav;*.flac;*.ogg;*.m4a;*.aac\0PDF Documents\0*.pdf\0\0"
        .encode_utf16()
        .collect();
    let title = to_wide_null("Select file(s) to convert or merge");

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd.0 as isize,
        hInstance: 0,
        lpstrFilter: filter.as_ptr(),
        lpstrCustomFilter: std::ptr::null_mut(),
        nMaxCustFilter: 0,
        nFilterIndex: 1,
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: buf.len() as u32,
        lpstrFileTitle: std::ptr::null_mut(),
        nMaxFileTitle: 0,
        lpstrInitialDir: std::ptr::null(),
        lpstrTitle: title.as_ptr(),
        Flags: OFN_EXPLORER
            | OFN_ALLOWMULTISELECT
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR,
        nFileOffset: 0,
        nFileExtension: 0,
        lpstrDefExt: std::ptr::null(),
        lCustData: 0,
        lpfnHook: 0,
        lpTemplateName: std::ptr::null(),
        pvReserved: std::ptr::null_mut(),
        dwReserved: 0,
        FlagsEx: 0,
    };

    let ok = unsafe { GetOpenFileNameW(&mut ofn) };
    if ok == 0 {
        return Vec::new();
    }

    // Parse single or multi-select double-null-terminated buffer.
    let mut parts: Vec<String> = Vec::new();
    let mut start = 0;
    while start < buf.len() {
        let Some(rel_end) = buf[start..].iter().position(|&c| c == 0) else {
            break;
        };
        if rel_end == 0 {
            break;
        }
        parts.push(String::from_utf16_lossy(&buf[start..start + rel_end]));
        start += rel_end + 1;
    }

    if parts.is_empty() {
        return Vec::new();
    }
    if parts.len() == 1 {
        return vec![PathBuf::from(&parts[0])];
    }
    let dir = PathBuf::from(&parts[0]);
    parts[1..].iter().map(|name| dir.join(name)).collect()
}

/// Opens a native Win32 Save As dialog pre-filled with `default_name` and `target_ext`.
pub fn pick_save_dialog(hwnd: HWND, default_name: &str, target_ext: &str) -> Option<PathBuf> {
    let mut buf = vec![0u16; 4096];
    let wide_name: Vec<u16> = Path::new(default_name)
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let copy_len = wide_name.len().min(buf.len());
    buf[..copy_len].copy_from_slice(&wide_name[..copy_len]);

    let ext_upper = target_ext.to_ascii_uppercase();
    let filter_str = format!("{ext_upper} File (*.{target_ext})\0*.{target_ext}\0All Files (*.*)\0*.*\0\0");
    let filter: Vec<u16> = filter_str.encode_utf16().collect();
    let def_ext = to_wide_null(target_ext);
    let title = to_wide_null("Save converted file as...");

    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd.0 as isize,
        hInstance: 0,
        lpstrFilter: filter.as_ptr(),
        lpstrCustomFilter: std::ptr::null_mut(),
        nMaxCustFilter: 0,
        nFilterIndex: 1,
        lpstrFile: buf.as_mut_ptr(),
        nMaxFile: buf.len() as u32,
        lpstrFileTitle: std::ptr::null_mut(),
        nMaxFileTitle: 0,
        lpstrInitialDir: std::ptr::null(),
        lpstrTitle: title.as_ptr(),
        Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR,
        nFileOffset: 0,
        nFileExtension: 0,
        lpstrDefExt: def_ext.as_ptr(),
        lCustData: 0,
        lpfnHook: 0,
        lpTemplateName: std::ptr::null(),
        pvReserved: std::ptr::null_mut(),
        dwReserved: 0,
        FlagsEx: 0,
    };

    let ok = unsafe { GetSaveFileNameW(&mut ofn) };
    if ok == 0 {
        return None;
    }
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    if end == 0 {
        return None;
    }
    let mut path = PathBuf::from(String::from_utf16_lossy(&buf[..end]));
    if path.extension().is_none() && !target_ext.is_empty() {
        path.set_extension(target_ext);
    }
    Some(path)
}

#[derive(Debug, Clone)]
pub struct ConversionSuggestion {
    pub label: String,
    pub target_ext: String,
    pub is_merge: bool,
}

fn ext_lower(p: &Path) -> String {
    p.extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn is_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "tiff" | "tif" | "ico" | "avif"
    )
}

pub fn is_video_ext(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "mov" | "mpg" | "mpeg" | "mkv" | "avi" | "webm" | "wmv" | "flv" | "m4v"
    )
}

pub fn is_audio_ext(ext: &str) -> bool {
    matches!(ext, "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "wma" | "opus")
}

/// Generates smart conversion and merge suggestions for the selected file(s).
pub fn suggest_conversions(files: &[PathBuf]) -> Vec<ConversionSuggestion> {
    if files.is_empty() {
        return Vec::new();
    }

    let mut out = Vec::new();
    let exts: Vec<String> = files.iter().map(|p| ext_lower(p)).collect();
    let all_images = exts.iter().all(|e| is_image_ext(e));
    let all_pdfs = exts.iter().all(|e| e == "pdf");

    // Multi-file smart merge suggestions
    if files.len() > 1 {
        if all_images {
            out.push(ConversionSuggestion {
                label: "Merge all to PDF".to_string(),
                target_ext: "pdf".to_string(),
                is_merge: true,
            });
        } else if all_pdfs {
            out.push(ConversionSuggestion {
                label: "Merge all PDFs".to_string(),
                target_ext: "pdf".to_string(),
                is_merge: true,
            });
        }
    }

    let first_ext = exts[0].as_str();
    let candidates: &[&str] = if is_image_ext(first_ext) {
        &["jpg", "jpeg", "png", "webp", "bmp", "ico", "pdf"]
    } else if is_video_ext(first_ext) {
        &["mp4", "mov", "mpg", "mkv", "avi", "webm", "gif", "mp3", "wav"]
    } else if is_audio_ext(first_ext) {
        &["mp3", "wav", "flac", "ogg", "m4a", "aac"]
    } else if first_ext == "pdf" {
        &["png", "jpg"]
    } else {
        &["txt", "pdf", "png", "jpg", "mp4", "mp3"]
    };

    for &target in candidates {
        if files.len() == 1 && target == first_ext {
            continue;
        }
        // Avoid duplicate PDF button if already shown as merge
        if target == "pdf" && out.iter().any(|s| s.target_ext == "pdf" && s.is_merge) {
            continue;
        }
        out.push(ConversionSuggestion {
            label: format!("→ .{}", target.to_ascii_uppercase()),
            target_ext: target.to_string(),
            is_merge: false,
        });
    }

    out
}

/// Converts a single file or merges multiple files into `dest`.
pub fn execute_conversion(
    files: &[PathBuf],
    target_ext: &str,
    is_merge: bool,
    dest: &Path,
) -> Result<String, String> {
    if files.is_empty() {
        return Err("No files selected.".to_string());
    }
    let target = target_ext.to_ascii_lowercase();

    // 1. Merge multiple images -> PDF via Python Pillow
    if is_merge && target == "pdf" && files.iter().all(|p| is_image_ext(&ext_lower(p))) {
        return merge_images_to_pdf(files, dest);
    }

    // 2. Merge multiple PDFs -> PDF via Python pypdf / PyPDF2 / fitz
    if is_merge && target == "pdf" && files.iter().all(|p| ext_lower(p) == "pdf") {
        return merge_pdfs(files, dest);
    }

    let input = &files[0];
    let src_ext = ext_lower(input);

    // 3. Single image -> PDF via Python Pillow
    if is_image_ext(&src_ext) && target == "pdf" {
        return merge_images_to_pdf(&[input.clone()], dest);
    }

    // 4. Image / Video / Audio conversion via ffmpeg
    if is_image_ext(&src_ext) || is_video_ext(&src_ext) || is_audio_ext(&src_ext) {
        let mut cmd = Command::new("ffmpeg");
        cmd.creation_flags(CREATE_NO_WINDOW)
            .arg("-y")
            .arg("-i")
            .arg(input);

        if is_image_ext(&src_ext) && (target == "jpg" || target == "jpeg") {
            cmd.args(["-q:v", "2"]);
        } else if is_image_ext(&src_ext) && target == "ico" {
            cmd.args(["-vf", "scale=256:256:force_original_aspect_ratio=decrease"]);
        }

        let output = cmd
            .arg(dest)
            .output()
            .map_err(|e| format!("Failed to run ffmpeg: {e}"))?;
        if output.status.success() {
            let name = dest
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("output");
            return Ok(format!("Saved {name}"));
        }
        let err = String::from_utf8_lossy(&output.stderr);
        let tail = err.lines().last().unwrap_or("Unknown ffmpeg error");
        return Err(format!("ffmpeg failed: {tail}"));
    }

    Err(format!(
        "Direct conversion from .{src_ext} to .{target} is not supported yet."
    ))
}

fn merge_images_to_pdf(images: &[PathBuf], dest: &Path) -> Result<String, String> {
    let mut py_args = vec![
        "-c".to_string(),
        "import sys; from PIL import Image; out=sys.argv[1]; imgs=[Image.open(p).convert('RGB') for p in sys.argv[2:]]; imgs[0].save(out, save_all=True, append_images=imgs[1:])"
            .to_string(),
        dest.to_string_lossy().to_string(),
    ];
    for img in images {
        py_args.push(img.to_string_lossy().to_string());
    }
    let output = Command::new("python")
        .creation_flags(CREATE_NO_WINDOW)
        .args(&py_args)
        .output()
        .map_err(|e| format!("Failed to run Python: {e}"))?;
    if output.status.success() {
        let name = dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("merged.pdf");
        Ok(format!("Merged {} image(s) into {name}", images.len()))
    } else {
        let err = String::from_utf8_lossy(&output.stderr);
        let tail = err.lines().last().unwrap_or("Unknown error");
        Err(format!("PDF merge failed: {tail}"))
    }
}

fn merge_pdfs(pdfs: &[PathBuf], dest: &Path) -> Result<String, String> {
    let script = r#"
import sys
out = sys.argv[1]
paths = sys.argv[2:]
try:
    from pypdf import PdfWriter
    w = PdfWriter()
    for p in paths: w.append(p)
    w.write(out); w.close()
except ImportError:
    try:
        from PyPDF2 import PdfMerger
        m = PdfMerger()
        for p in paths: m.append(p)
        m.write(out); m.close()
    except ImportError:
        sys.stderr.write("Install pypdf to merge PDFs: pip install pypdf\n")
        sys.exit(2)
"#;
    let mut py_args = vec![
        "-c".to_string(),
        script.to_string(),
        dest.to_string_lossy().to_string(),
    ];
    for p in pdfs {
        py_args.push(p.to_string_lossy().to_string());
    }
    let output = Command::new("python")
        .creation_flags(CREATE_NO_WINDOW)
        .args(&py_args)
        .output()
        .map_err(|e| format!("Failed to run Python: {e}"))?;
    if output.status.success() {
        let name = dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("merged.pdf");
        Ok(format!("Merged {} PDF(s) into {name}", pdfs.len()))
    } else {
        let err = String::from_utf8_lossy(&output.stderr);
        let tail = err.lines().last().unwrap_or("PDF merge failed");
        Err(tail.to_string())
    }
}
