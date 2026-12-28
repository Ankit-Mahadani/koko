//! Offline Windows Speech-to-Text listener using built-in `System.Speech.Recognition`.
//! Combines a high-priority Koko command grammar with continuous async dictation.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const STT_SCRIPT: &str = r#"
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Speech
$installed = [System.Speech.Recognition.SpeechRecognitionEngine]::InstalledRecognizers()
if (-not $installed -or $installed.Count -eq 0) {
  [Console]::WriteLine('__STT_ERR__:no Windows speech recognizer installed')
  [Console]::Out.Flush()
  exit 1
}
$uiCulture = [System.Globalization.CultureInfo]::CurrentUICulture.Name
$pick = $installed | Where-Object { $_.Culture.Name -eq $uiCulture } | Select-Object -First 1
if (-not $pick) { $pick = $installed | Where-Object { $_.Culture.Name -like 'en-*' } | Select-Object -First 1 }
if (-not $pick) { $pick = $installed[0] }
$rec = New-Object System.Speech.Recognition.SpeechRecognitionEngine($pick.Culture)

try {
  $rec.UpdateRecognizerSetting('CFGConfidenceRejectionThreshold', 20)
  $rec.UpdateRecognizerSetting('AdaptationOn', 1)
} catch {}

$cmds = New-Object System.Speech.Recognition.Choices
$cmds.Add([string[]]@(
  'mute','mute volume','mute sound','unmute','unmute volume','unmute sound',
  'play','pause','resume','play pause','toggle music',
  'next','next song','next track','skip',
  'previous','previous song','previous track','back',
  'open notepad','open calc','open calculator','open explorer','open files',
  'open chrome','open edge','open code','open vscode','open spotify',
  'open terminal','open settings',
  'volume zero','volume ten','volume twenty','volume thirty','volume forty',
  'volume fifty','volume sixty','volume seventy','volume eighty','volume ninety','volume hundred',
  'volume 0','volume 10','volume 20','volume 30','volume 40',
  'volume 50','volume 60','volume 70','volume 80','volume 90','volume 100',
  'focus 5','focus 10','focus 15','focus 20','focus 25','focus 30','focus 45','focus 60',
  'timer 5','timer 10','timer 15','timer 20','timer 25','timer 30','timer 45','timer 60',
  'hi','hello','hey koko','yo koko','whats up','who are you','how are you'
))
$gb = New-Object System.Speech.Recognition.GrammarBuilder($cmds)
$gb.Culture = $pick.Culture
$cmdGrammar = New-Object System.Speech.Recognition.Grammar($gb)
$cmdGrammar.Name = 'koko_cmd'
$cmdGrammar.Priority = 2
$cmdGrammar.Weight = 0.8
$rec.LoadGrammar($cmdGrammar)

try {
  $openVerbs = New-Object System.Speech.Recognition.Choices
  $openVerbs.Add([string[]]@('open','launch','start','run','play'))
  $gbOpen = New-Object System.Speech.Recognition.GrammarBuilder
  $gbOpen.Culture = $pick.Culture
  $gbOpen.Append($openVerbs)
  $gbOpen.AppendDictation()
  $openGrammar = New-Object System.Speech.Recognition.Grammar($gbOpen)
  $openGrammar.Name = 'koko_open'
  $openGrammar.Priority = 2
  $openGrammar.Weight = 0.9
  $rec.LoadGrammar($openGrammar)
} catch {}

$dict = New-Object System.Speech.Recognition.DictationGrammar
$dict.Name = 'koko_dict'
$dict.Priority = 1
$dict.Weight = 1.0
$rec.LoadGrammar($dict)

try {
  $rec.SetInputToDefaultAudioDevice()
} catch {
  [Console]::WriteLine('__STT_ERR__:no microphone input device found')
  [Console]::Out.Flush()
  exit 1
}

$rec.BabbleTimeout = [TimeSpan]::FromSeconds(8)
$rec.InitialSilenceTimeout = [TimeSpan]::FromSeconds(12)
$rec.EndSilenceTimeout = [TimeSpan]::FromMilliseconds(900)
$rec.EndSilenceTimeoutAmbiguous = [TimeSpan]::FromMilliseconds(1200)

$action = {
  $r = $EventArgs.Result
  if ($null -eq $r -or -not $r.Text) { return }
  $minConf = if ($r.Grammar.Name -eq 'koko_cmd' -or $r.Grammar.Name -eq 'koko_open') { 0.24 } else { 0.18 }
  if ($r.Confidence -ge $minConf) {
    $t = $r.Text.Trim()
    if ($t.Length -gt 0) {
      [Console]::WriteLine($t)
      [Console]::Out.Flush()
    }
  }
}
Register-ObjectEvent -InputObject $rec -EventName SpeechRecognized -Action $action | Out-Null
$rec.RecognizeAsync([System.Speech.Recognition.RecognizeMode]::Multiple)
while ($true) {
  Start-Sleep -Milliseconds 120
}
"#;

/// Manages an on-demand offline Windows speech recognition session.
pub struct SttProvider {
    hwnd_raw: isize,
    notify_msg: u32,
    listening: Arc<AtomicBool>,
    stop_gen: Arc<AtomicU64>,
    child: Arc<Mutex<Option<Child>>>,
    pending_text: Arc<Mutex<Option<String>>>,
}

impl SttProvider {
    /// Creates a new idle STT provider (uses 0% CPU and does not open the mic until requested).
    pub fn new(hwnd: HWND, notify_msg: u32) -> Self {
        Self {
            hwnd_raw: hwnd.0 as isize,
            notify_msg,
            listening: Arc::new(AtomicBool::new(false)),
            stop_gen: Arc::new(AtomicU64::new(0)),
            child: Arc::new(Mutex::new(None)),
            pending_text: Arc::new(Mutex::new(None)),
        }
    }

    /// Returns true while the microphone listener is active.
    pub fn is_listening(&self) -> bool {
        self.listening.load(Ordering::Acquire)
    }

    /// Takes the most recently recognized phrase, if any.
    pub fn take_transcript(&self) -> Option<String> {
        self.pending_text.lock().ok()?.take()
    }

    /// Opens the microphone and starts continuous async speech recognition.
    pub fn start_listening(&self) {
        self.stop_gen.fetch_add(1, Ordering::AcqRel);
        if self.listening.swap(true, Ordering::AcqRel) {
            return;
        }
        use std::os::windows::process::CommandExt;
        let spawned = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                STT_SCRIPT,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();

        let mut proc = match spawned {
            Ok(p) => p,
            Err(_) => {
                self.listening.store(false, Ordering::Release);
                post_stt(self.hwnd_raw, self.notify_msg);
                return;
            }
        };

        let stdout = proc.stdout.take();
        if let Ok(mut guard) = self.child.lock() {
            *guard = Some(proc);
        }
        post_stt(self.hwnd_raw, self.notify_msg);

        let listening = Arc::clone(&self.listening);
        let child_slot = Arc::clone(&self.child);
        let pending = Arc::clone(&self.pending_text);
        let hwnd_raw = self.hwnd_raw;
        let notify_msg = self.notify_msg;

        thread::Builder::new()
            .name("koko-stt".to_string())
            .spawn(move || {
                if let Some(out) = stdout {
                    let reader = BufReader::new(out);
                    for line in reader.lines() {
                        if !listening.load(Ordering::Acquire) {
                            break;
                        }
                        if let Ok(text) = line {
                            let trimmed = text.trim();
                            if !trimmed.is_empty() && !trimmed.starts_with("__STT_ERR__:") {
                                let normalized = normalize_voice_command(trimmed);
                                if let Ok(mut slot) = pending.lock() {
                                    *slot = Some(normalized);
                                }
                                post_stt(hwnd_raw, notify_msg);
                            }
                        }
                    }
                }
                if let Ok(mut guard) = child_slot.lock() {
                    if let Some(mut c) = guard.take() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                }
                listening.store(false, Ordering::Release);
                post_stt(hwnd_raw, notify_msg);
            })
            .ok();
    }

    /// Closes the microphone immediately and terminates the speech recognition process.
    pub fn stop_listening(&self) {
        self.stop_gen.fetch_add(1, Ordering::AcqRel);
        let was = self.listening.swap(false, Ordering::AcqRel);
        if let Ok(mut guard) = self.child.lock() {
            if let Some(mut c) = guard.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
        if was {
            post_stt(self.hwnd_raw, self.notify_msg);
        }
    }

    /// Gracefully stops after `grace_ms` so the final spoken phrase finishes recognizing.
    pub fn stop_after_grace(&self, grace_ms: u64) {
        if !self.listening.load(Ordering::Acquire) {
            return;
        }
        let gen = self.stop_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let stop_gen = Arc::clone(&self.stop_gen);
        let listening = Arc::clone(&self.listening);
        let child_slot = Arc::clone(&self.child);
        let hwnd_raw = self.hwnd_raw;
        let notify_msg = self.notify_msg;
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(grace_ms));
            if stop_gen.load(Ordering::Acquire) != gen {
                return;
            }
            let was = listening.swap(false, Ordering::AcqRel);
            if let Ok(mut guard) = child_slot.lock() {
                if let Some(mut c) = guard.take() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
            }
            if was {
                post_stt(hwnd_raw, notify_msg);
            }
        });
    }
}

/// Converts spoken number words for common volume commands into digits.
pub fn normalize_voice_command(raw: &str) -> String {
    let trimmed = raw.trim();
    let lower = trimmed.to_ascii_lowercase();
    let mapped = match lower.as_str() {
        "volume zero" => "volume 0",
        "volume ten" => "volume 10",
        "volume twenty" => "volume 20",
        "volume thirty" => "volume 30",
        "volume forty" => "volume 40",
        "volume fifty" => "volume 50",
        "volume sixty" => "volume 60",
        "volume seventy" => "volume 70",
        "volume eighty" => "volume 80",
        "volume ninety" => "volume 90",
        "volume hundred" => "volume 100",
        "open calculator" => "open calc",
        "open vs code" => "open code",
        _ => return trimmed.to_string(),
    };
    mapped.to_string()
}

impl Drop for SttProvider {
    fn drop(&mut self) {
        self.stop_listening();
    }
}

fn post_stt(hwnd_raw: isize, notify_msg: u32) {
    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    // SAFETY: Posts a wakeup notification to the live island window.
    let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };
}

#[cfg(test)]
mod tests {
    use super::normalize_voice_command;

    #[test]
    fn normalizes_spoken_volume_and_apps() {
        assert_eq!(normalize_voice_command("volume fifty"), "volume 50");
        assert_eq!(normalize_voice_command("open calculator"), "open calc");
        assert_eq!(normalize_voice_command("open vs code"), "open code");
        assert_eq!(normalize_voice_command("hey koko"), "hey koko");
    }
}
