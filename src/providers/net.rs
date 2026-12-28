//! Shared WinHTTP HTTPS client, URL encoding, and lightweight JSON field helpers.

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_REFRESH, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_CONTENT_LENGTH, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE,
};

struct WinHttpHandle(*mut core::ffi::c_void);

impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// Performs a synchronous HTTPS GET via WinHTTP, returning `(status_code, utf8_body)`.
pub fn winhttp_get(host: &str, path: &str, max_bytes: usize) -> Option<(u32, String)> {
    let (status, bytes) = winhttp_get_bytes(host, path, Some(w!("application/json")), max_bytes, |_| {})?;
    let text = String::from_utf8(bytes).ok()?;
    Some((status, text))
}

/// Performs a synchronous HTTPS POST with a JSON body via WinHTTP, returning `(status_code, utf8_body)`.
pub fn winhttp_post_json(
    url: &str,
    headers: &[(&str, &str)],
    body: &str,
    max_bytes: usize,
) -> Option<(u32, String)> {
    let rest = url.strip_prefix("https://")?;
    let (host_port, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let (host, port) = match host_port.split_once(':') {
        Some((h, p)) => (h, p.parse::<u16>().unwrap_or(443)),
        None => (host_port, 443),
    };
    let session = WinHttpHandle(unsafe {
        WinHttpOpen(
            w!("KokoDesktopPet/0.2.0 (https://github.com/Ankit-Mahadani/koko)"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    });
    if session.0.is_null() {
        return None;
    }
    let host_w = HSTRING::from(host);
    let connect = WinHttpHandle(unsafe { WinHttpConnect(session.0, &host_w, port, 0) });
    if connect.0.is_null() {
        return None;
    }
    let path_w = HSTRING::from(path);
    let request = WinHttpHandle(unsafe {
        WinHttpOpenRequest(
            connect.0,
            w!("POST"),
            &path_w,
            PCWSTR::null(),
            PCWSTR::null(),
            core::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    });
    if request.0.is_null() {
        return None;
    }
    let mut header_block = String::from("Content-Type: application/json\r\n");
    for (k, v) in headers {
        header_block.push_str(k);
        header_block.push_str(": ");
        header_block.push_str(v);
        header_block.push_str("\r\n");
    }
    let headers_u16: Vec<u16> = header_block.encode_utf16().collect();
    let body_bytes = body.as_bytes();
    unsafe {
        WinHttpSendRequest(
            request.0,
            Some(&headers_u16),
            Some(body_bytes.as_ptr().cast()),
            body_bytes.len() as u32,
            body_bytes.len() as u32,
            0,
        )
        .ok()?;
        WinHttpReceiveResponse(request.0, core::ptr::null_mut()).ok()?;
    }

    let mut status_code: u32 = 0;
    let mut status_size: u32 = std::mem::size_of::<u32>() as u32;
    let mut header_idx: u32 = 0;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast()),
            &mut status_size,
            &mut header_idx,
        )
        .ok()?;
    }

    let mut out = Vec::new();
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let mut avail: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(request.0, &mut avail) }.is_err() || avail == 0 {
            break;
        }
        let want = (avail as usize).min(buf.len());
        let mut read: u32 = 0;
        if unsafe { WinHttpReadData(request.0, buf.as_mut_ptr().cast(), want as u32, &mut read) }
            .is_err()
            || read == 0
        {
            break;
        }
        if out.len().saturating_add(read as usize) > max_bytes {
            break;
        }
        out.extend_from_slice(&buf[..read as usize]);
    }
    let text = String::from_utf8_lossy(&out).into_owned();
    Some((status_code, text))
}

/// Downloads an arbitrary `https://host/path` resource into raw bytes, reporting progress bytes.
pub fn winhttp_download_https<F: FnMut(usize)>(
    url: &str,
    max_bytes: usize,
    on_progress: F,
) -> Option<(u32, Vec<u8>)> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    winhttp_get_bytes(host, path, None, max_bytes, on_progress)
}

/// Streams an `https://host/path` download directly to disk, reporting `(downloaded, total_bytes)`.
pub fn winhttp_download_to_file<F: FnMut(u64, u64)>(
    url: &str,
    dest: &std::path::Path,
    max_bytes: u64,
    mut on_progress: F,
) -> Option<u32> {
    use std::io::Write;
    let rest = url.strip_prefix("https://")?;
    let (host, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    let session = WinHttpHandle(unsafe {
        WinHttpOpen(
            w!("KokoDesktopPet/0.1.0 (https://github.com/Ankit-Mahadani/koko)"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    });
    if session.0.is_null() {
        return None;
    }
    let host_w = HSTRING::from(host);
    let connect = WinHttpHandle(unsafe { WinHttpConnect(session.0, &host_w, 443, 0) });
    if connect.0.is_null() {
        return None;
    }
    let path_w = HSTRING::from(path);
    let request = WinHttpHandle(unsafe {
        WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            &path_w,
            PCWSTR::null(),
            PCWSTR::null(),
            core::ptr::null(),
            WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
        )
    });
    if request.0.is_null() {
        return None;
    }
    unsafe {
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, core::ptr::null_mut()).ok()?;
    }

    let mut status_code: u32 = 0;
    let mut status_size: u32 = std::mem::size_of::<u32>() as u32;
    let mut header_idx: u32 = 0;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast()),
            &mut status_size,
            &mut header_idx,
        )
        .ok()?;
    }
    if !(200..300).contains(&status_code) {
        return Some(status_code);
    }

    let mut content_len: u32 = 0;
    let mut len_size: u32 = std::mem::size_of::<u32>() as u32;
    let mut len_idx: u32 = 0;
    let _ = unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut content_len as *mut u32).cast()),
            &mut len_size,
            &mut len_idx,
        )
    };
    let total = content_len as u64;

    if let Some(parent) = dest.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = dest.with_extension("part");
    let mut file = std::fs::File::create(&tmp).ok()?;
    let mut buf = vec![0u8; 64 * 1024];
    let mut written: u64 = 0;
    loop {
        let mut avail: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(request.0, &mut avail) }.is_err() {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            return None;
        }
        if avail == 0 {
            break;
        }
        let want = (avail as usize).min(buf.len());
        let mut read: u32 = 0;
        if unsafe {
            WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                want as u32,
                &mut read,
            )
        }
        .is_err()
        {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            return None;
        }
        if read == 0 {
            break;
        }
        written += read as u64;
        if written > max_bytes {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            return None;
        }
        if file.write_all(&buf[..read as usize]).is_err() {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            return None;
        }
        on_progress(written, total);
    }
    if file.flush().is_err() || written == 0 || (total > 0 && written != total) {
        drop(file);
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    drop(file);
    if std::fs::rename(&tmp, dest).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    Some(status_code)
}

/// Active download shown in the collapsed island progress bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadBanner {
    pub label: String,
    pub pct: Option<u8>,
    pub bytes_done: u64,
}

/// Scans `%USERPROFILE%\Downloads` for active partial browser downloads modified recently.
pub fn poll_pc_download() -> Option<DownloadBanner> {
    let profile = std::env::var_os("USERPROFILE")?;
    let dir = std::path::PathBuf::from(profile).join("Downloads");
    let entries = std::fs::read_dir(dir).ok()?;
    let now = std::time::SystemTime::now();
    let max_age = std::time::Duration::from_secs(20);
    let mut best: Option<(std::time::SystemTime, DownloadBanner)> = None;

    for entry in entries.flatten() {
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "crdownload" | "part" | "opdownload" | "partial") {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let Ok(modified) = meta.modified() else {
            continue;
        };
        let age = now.duration_since(modified).unwrap_or(max_age);
        if age > max_age {
            continue;
        }
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Download")
            .to_string();
        let banner = DownloadBanner {
            label: name,
            pct: None,
            bytes_done: meta.len(),
        };
        match &best {
            Some((t, _)) if *t >= modified => {}
            _ => best = Some((modified, banner)),
        }
    }
    best.map(|(_, b)| b)
}

fn winhttp_get_bytes<F: FnMut(usize)>(
    host: &str,
    path: &str,
    accept: Option<PCWSTR>,
    max_bytes: usize,
    mut on_progress: F,
) -> Option<(u32, Vec<u8>)> {
    let session = WinHttpHandle(unsafe {
        WinHttpOpen(
            w!("KokoDesktopPet/0.1.0 (https://github.com/Ankit-Mahadani/koko)"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    });
    if session.0.is_null() {
        return None;
    }

    let host_w = HSTRING::from(host);
    let connect = WinHttpHandle(unsafe { WinHttpConnect(session.0, &host_w, 443, 0) });
    if connect.0.is_null() {
        return None;
    }

    let path_w = HSTRING::from(path);
    let accept_types = [accept.unwrap_or_else(PCWSTR::null), PCWSTR::null()];
    let accept_ptr = if accept.is_some() {
        accept_types.as_ptr()
    } else {
        core::ptr::null()
    };
    let request = WinHttpHandle(unsafe {
        WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            &path_w,
            PCWSTR::null(),
            PCWSTR::null(),
            accept_ptr,
            WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH,
        )
    });
    if request.0.is_null() {
        return None;
    }

    unsafe {
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, core::ptr::null_mut()).ok()?;
    }

    let mut status_code: u32 = 0;
    let mut status_size: u32 = std::mem::size_of::<u32>() as u32;
    let mut header_idx: u32 = 0;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status_code as *mut u32).cast()),
            &mut status_size,
            &mut header_idx,
        )
        .ok()?;
    }

    let mut content_len: u32 = 0;
    let mut len_size: u32 = std::mem::size_of::<u32>() as u32;
    let mut len_idx: u32 = 0;
    let _ = unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut content_len as *mut u32).cast()),
            &mut len_size,
            &mut len_idx,
        )
    };

    let mut body = Vec::with_capacity((content_len as usize).min(max_bytes).max(4096));
    loop {
        let mut avail: u32 = 0;
        if unsafe { WinHttpQueryDataAvailable(request.0, &mut avail) }.is_err() || avail == 0 {
            break;
        }
        let chunk_len = avail.min(32 * 1024) as usize;
        let start = body.len();
        if start >= max_bytes {
            return None;
        }
        let allowed = chunk_len.min(max_bytes - start);
        body.resize(start + allowed, 0);
        let mut read: u32 = 0;
        if unsafe {
            WinHttpReadData(
                request.0,
                body[start..].as_mut_ptr().cast(),
                allowed as u32,
                &mut read,
            )
        }
        .is_err()
        {
            return None;
        }
        body.truncate(start + read as usize);
        on_progress(body.len());
    }

    Some((status_code, body))
}

/// Percent-encodes UTF-8 query parameter values.
pub fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push_str("%20"),
            _ => {
                out.push('%');
                out.push(hex_upper(byte >> 4));
                out.push(hex_upper(byte & 0x0F));
            }
        }
    }
    out
}

fn hex_upper(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        _ => (b'A' + (n - 10)) as char,
    }
}

/// Extracts a JSON boolean field by exact key name.
pub fn json_bool_field(json: &str, key: &str) -> Option<bool> {
    let rest = find_json_value_start(json, key)?;
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// Extracts an unsigned integer JSON field by exact key name.
pub fn json_u64_field(json: &str, key: &str) -> Option<u64> {
    let rest = find_json_value_start(json, key)?;
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse::<u64>().ok()
    }
}

/// Extracts and unescapes a JSON string field by exact key name.
pub fn json_string_field(json: &str, key: &str) -> Option<String> {
    let rest = find_json_value_start(json, key)?;
    if !rest.starts_with('"') {
        return None;
    }
    decode_json_string(&rest[1..])
}

/// Returns the slice starting immediately at the value of `"key": ...`.
pub fn find_json_value_start<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\"");
    let mut offset = 0usize;
    while let Some(pos) = json[offset..].find(&needle) {
        let after_key = &json[offset + pos + needle.len()..];
        let trimmed = after_key.trim_start();
        if let Some(after_colon) = trimmed.strip_prefix(':') {
            return Some(after_colon.trim_start());
        }
        offset += pos + needle.len();
    }
    None
}

fn decode_json_string(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'b' => out.push('\u{0008}'),
                'f' => out.push('\u{000C}'),
                'u' => {
                    let code = parse_hex4(&mut chars)?;
                    if (0xD800..=0xDBFF).contains(&code) {
                        if chars.next() == Some('\\') && chars.next() == Some('u') {
                            let low = parse_hex4(&mut chars)?;
                            let cp = 0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            if let Some(c) = char::from_u32(cp) {
                                out.push(c);
                            }
                        }
                    } else if let Some(c) = char::from_u32(code as u32) {
                        out.push(c);
                    }
                }
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

fn parse_hex4(chars: &mut std::str::Chars<'_>) -> Option<u16> {
    let mut val: u16 = 0;
    for _ in 0..4 {
        let c = chars.next()?;
        let digit = c.to_digit(16)? as u16;
        val = (val << 4) | digit;
    }
    Some(val)
}
