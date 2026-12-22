//! Optional desktop Clerk login via Koko-website (`https://kokopet.vercel.app`) loopback redirect.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const KOKO_WEBSITE_BASE: &str = "https://kokopet.vercel.app";

/// Verified Clerk account returned from `Koko-website` after browser sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopAccount {
    pub user_id: String,
    pub email: String,
    pub name: String,
}

fn pending_result() -> &'static Mutex<Option<DesktopAccount>> {
    static SLOT: OnceLock<Mutex<Option<DesktopAccount>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

fn listener_active() -> &'static AtomicBool {
    static FLAG: AtomicBool = AtomicBool::new(false);
    &FLAG
}

/// Takes the completed desktop login result, if the browser just redirected back.
pub fn take_auth_result() -> Option<DesktopAccount> {
    pending_result().lock().ok()?.take()
}

/// Starts a temporary `127.0.0.1` callback listener and returns the website login URL to open.
pub fn start_desktop_login(island_hwnd: HWND, notify_msg: u32) -> Option<String> {
    let listener = TcpListener::bind("127.0.0.1:0").ok()?;
    let port = listener.local_addr().ok()?.port();
    let _ = listener.set_nonblocking(true);

    let state = generate_nonce();
    let expected_state = state.clone();
    let hwnd_raw = island_hwnd.0 as isize;
    let callback_url = format!("http://127.0.0.1:{port}/callback");
    let login_url = format!(
        "{KOKO_WEBSITE_BASE}/?desktop_callback={}&desktop_state={}",
        super::net::url_encode(&callback_url),
        super::net::url_encode(&state),
    );

    listener_active().store(true, Ordering::Release);
    thread::Builder::new()
        .name("koko-auth-loopback".to_string())
        .spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(180);
            while Instant::now() < deadline && listener_active().load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        if let Some(acct) = handle_callback_stream(&mut stream, &expected_state) {
                            if let Ok(mut slot) = pending_result().lock() {
                                *slot = Some(acct);
                            }
                            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
                            let _ = unsafe {
                                PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0))
                            };
                            break;
                        }
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(80));
                    }
                    Err(_) => break,
                }
            }
            listener_active().store(false, Ordering::Release);
        })
        .ok()?;

    Some(login_url)
}

fn generate_nonce() -> String {
    use std::hash::{BuildHasher, Hasher};
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let mut h1 = std::collections::hash_map::RandomState::new().build_hasher();
    h1.write_u128(ns);
    h1.write_u32(std::process::id());
    let mut h2 = std::collections::hash_map::RandomState::new().build_hasher();
    h2.write_u64(h1.finish());
    h2.write_u128(ns ^ 0x9E37_79B9_7F4A_7C15);
    format!("{:016x}{:016x}", h1.finish(), h2.finish())
}

fn handle_callback_stream(stream: &mut TcpStream, expected_state: &str) -> Option<DesktopAccount> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let mut buf = [0u8; 4096];
    let n = stream.read(&mut buf).ok()?;
    let req = String::from_utf8_lossy(&buf[..n]);
    let first_line = req.lines().next()?;
    let target = first_line.split_whitespace().nth(1)?;
    let query = target.strip_prefix("/callback?")?;

    match parse_callback_query(query, expected_state) {
        Some(acct) => {
            let html = format!(
                "<!doctype html><html><head><meta charset='utf-8'><title>Koko Signed In</title></head>\
                 <body style='background:#15161e;color:#f5f7ff;font-family:Segoe UI,sans-serif;display:flex;align-items:center;justify-content:center;height:100vh;margin:0'>\
                 <div style='background:#1e202c;border:1px solid #353952;border-radius:16px;padding:32px 40px;text-align:center'>\
                 <h2 style='margin:0 0 8px'>You're signed in to Koko!</h2>\
                 <p style='margin:0;color:#9aa3b8'>Welcome, {} — you can close this tab and return to Koko.</p>\
                 </div></body></html>",
                acct.name
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            Some(acct)
        }
        None => {
            let resp = "HTTP/1.1 400 Bad Request\r\nContent-Length: 16\r\nConnection: close\r\n\r\nInvalid callback";
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            None
        }
    }
}

/// Parses and validates `/callback?...` query parameters against the expected CSRF `state` nonce.
pub fn parse_callback_query(query: &str, expected_state: &str) -> Option<DesktopAccount> {
    let mut state = String::new();
    let mut user_id = String::new();
    let mut email = String::new();
    let mut name = String::new();
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=')?;
        let decoded = url_decode(v);
        match k {
            "state" => state = decoded,
            "user_id" => user_id = decoded,
            "email" => email = decoded,
            "name" => name = decoded,
            _ => {}
        }
    }
    if state.is_empty() || state != expected_state {
        return None;
    }
    if email.is_empty() && user_id.is_empty() {
        return None;
    }
    if name.trim().is_empty() {
        name = email
            .split('@')
            .next()
            .unwrap_or("Koko User")
            .to_string();
    }
    Some(DesktopAccount {
        user_id,
        email,
        name,
    })
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_nonce_and_decodes_account() {
        let q = "state=abc123&user_id=user_1&email=ankit%40example.com&name=Ankit+Mahadani";
        let ok = parse_callback_query(q, "abc123").expect("valid callback");
        assert_eq!(ok.user_id, "user_1");
        assert_eq!(ok.email, "ankit@example.com");
        assert_eq!(ok.name, "Ankit Mahadani");
        assert_eq!(parse_callback_query(q, "wrong"), None);
    }
}
