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
            let meme_b64 = include_str!("../../assets/login_done.b64");
            let html = format!(
                r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Done Dana Done — Koko</title>
<style>
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  body {{
    min-height: 100vh;
    background: #060609;
    color: #fff;
    font-family: 'Segoe UI Variable Display', 'Segoe UI', system-ui, sans-serif;
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: hidden;
    position: relative;
  }}
  .orb-red {{
    position: fixed;
    width: 640px;
    height: 640px;
    left: 12%;
    top: 50%;
    transform: translate(-35%, -50%);
    background: radial-gradient(circle, rgba(255,44,36,0.92) 0%, rgba(215,18,28,0.58) 42%, rgba(0,0,0,0) 74%);
    filter: blur(72px);
    pointer-events: none;
  }}
  .orb-glow {{
    position: fixed;
    width: 340px;
    height: 340px;
    left: 34%;
    bottom: 8%;
    background: radial-gradient(circle, rgba(255,150,130,0.45) 0%, rgba(0,0,0,0) 70%);
    filter: blur(60px);
    pointer-events: none;
  }}
  .card {{
    position: relative;
    width: min(680px, 92vw);
    padding: 28px 34px 36px;
    border-radius: 26px;
    background: linear-gradient(135deg, rgba(255,255,255,0.12) 0%, rgba(255,255,255,0.04) 100%);
    border: 1px solid rgba(255,255,255,0.24);
    box-shadow: 0 32px 90px rgba(0,0,0,0.55), inset 0 1px 0 rgba(255,255,255,0.28);
    backdrop-filter: blur(32px);
    -webkit-backdrop-filter: blur(32px);
  }}
  .topbar {{
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    margin-bottom: 28px;
  }}
  .mark {{
    font-size: 28px;
    font-weight: 700;
    line-height: 1;
    color: #fff;
  }}
  .pill {{
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 9px 18px;
    border-radius: 999px;
    border: 1px solid rgba(255,255,255,0.24);
    background: rgba(255,255,255,0.04);
    font-size: 11px;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: rgba(255,255,255,0.82);
  }}
  .content {{
    display: flex;
    align-items: center;
    gap: 28px;
    flex-wrap: wrap;
  }}
  .meme-wrap {{
    flex: 0 0 185px;
    background: #fff;
    border-radius: 20px;
    padding: 12px;
    box-shadow: 0 16px 38px rgba(0,0,0,0.32);
    transform: rotate(-2deg);
  }}
  .meme-wrap img {{
    display: block;
    width: 100%;
    height: auto;
    border-radius: 12px;
  }}
  .text {{
    flex: 1;
    min-width: 240px;
  }}
  h1 {{
    font-size: clamp(32px, 5vw, 48px);
    font-weight: 700;
    letter-spacing: -0.025em;
    line-height: 1.05;
    margin-bottom: 10px;
  }}
  .sub {{
    font-size: 17px;
    font-weight: 500;
    color: rgba(255,255,255,0.92);
    margin-bottom: 14px;
  }}
  .meta {{
    font-size: 13px;
    color: rgba(255,255,255,0.68);
    line-height: 1.5;
  }}
</style>
</head>
<body>
  <div class="orb-red"></div>
  <div class="orb-glow"></div>
  <main class="card">
    <div class="topbar">
      <div class="mark">&#10035;</div>
      <div class="pill">
        <span>KOKO DESKTOP</span>
        <span>AUTH VERIFIED</span>
        <span>READY</span>
      </div>
    </div>
    <div class="content">
      <div class="meme-wrap">
        <img src="data:image/png;base64,{meme_b64}" alt="Done Dana Done">
      </div>
      <div class="text">
        <h1>Done Dana Done!</h1>
        <p class="sub">You are logged in successfully!!</p>
        <p class="meta">Welcome, {name} &mdash; you can close this tab and return to Koko.</p>
      </div>
    </div>
  </main>
</body>
</html>"#,
                meme_b64 = meme_b64,
                name = acct.name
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
