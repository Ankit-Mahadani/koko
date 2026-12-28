//! Cute non-robotic voice TTS (natural streaming MP3 + warm OneCore fallback) & 16-bit SFX playback.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::core::{HSTRING, PCWSTR};
use windows::Foundation::TypedEventHandler;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::{MediaPlaybackState, MediaPlayer, MediaPlayerAudioCategory};
use windows::Media::SpeechSynthesis::SpeechSynthesizer;
use windows::Storage::Streams::{DataReader, DataWriter, InMemoryRandomAccessStream};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::Audio::{
    PlaySoundW, SND_ASYNC, SND_FLAGS, SND_MEMORY, SND_NODEFAULT, SND_SYNC,
};
use windows::Win32::Media::Speech::{ISpVoice, SpVoice};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

use super::audio::is_system_audio_active;
use super::net::{url_encode, winhttp_download_https, winhttp_download_to_file};
use crate::settings::VoiceEngine;

const KOKORO_ONNX_URL: &str =
    "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.onnx";
const KOKORO_VOICES_URL: &str =
    "https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/voices-v1.0.bin";
const MAX_KOKORO_ONNX_BYTES: u64 = 512 * 1024 * 1024;
const MAX_KOKORO_VOICES_BYTES: u64 = 128 * 1024 * 1024;
const MIN_KOKORO_ONNX_BYTES: u64 = 1_000_000;
const MIN_KOKORO_VOICES_BYTES: u64 = 100_000;

/// Live status of the automatic local Kokoro 82M download & setup task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KokoroSetupStatus {
    Idle,
    Checking,
    InstallingPkg,
    DownloadingModel { label: String, pct: u8 },
    Ready,
    Error(String),
}

fn kokoro_status_slot() -> &'static Mutex<KokoroSetupStatus> {
    use std::sync::OnceLock;
    static STATUS: OnceLock<Mutex<KokoroSetupStatus>> = OnceLock::new();
    STATUS.get_or_init(|| Mutex::new(KokoroSetupStatus::Idle))
}

fn kokoro_setup_running_flag() -> &'static AtomicBool {
    use std::sync::OnceLock;
    static RUNNING: OnceLock<AtomicBool> = OnceLock::new();
    RUNNING.get_or_init(|| AtomicBool::new(false))
}

fn set_kokoro_status(status: KokoroSetupStatus, notify_hwnd: isize) {
    if let Ok(mut guard) = kokoro_status_slot().lock() {
        *guard = status;
    }
    if notify_hwnd != 0 {
        let hwnd = windows::Win32::Foundation::HWND(notify_hwnd as *mut core::ffi::c_void);
        unsafe {
            if windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(hwnd)).as_bool() {
                let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

/// Returns the current automatic Kokoro setup status.
pub fn kokoro_setup_status() -> KokoroSetupStatus {
    kokoro_status_slot()
        .lock()
        .map(|g| g.clone())
        .unwrap_or(KokoroSetupStatus::Idle)
}

/// Directory where Koko stores downloaded Kokoro ONNX model files (`%APPDATA%\Koko\models`).
pub fn kokoro_models_dir() -> std::path::PathBuf {
    let appdata = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    appdata.join("Koko").join("models")
}

fn kokoro_file_ready(path: &std::path::Path, min_bytes: u64) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() >= min_bytes)
        .unwrap_or(false)
}

/// Returns true if both Kokoro ONNX model files are present locally.
pub fn is_kokoro_models_present() -> bool {
    let mut dirs = vec![kokoro_models_dir()];
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        dirs.push(std::path::PathBuf::from(profile).join(".cache").join("kokoro"));
    }
    dirs.into_iter().any(|d| {
        kokoro_file_ready(&d.join("kokoro-v1.0.onnx"), MIN_KOKORO_ONNX_BYTES)
            && kokoro_file_ready(&d.join("voices-v1.0.bin"), MIN_KOKORO_VOICES_BYTES)
    })
}

/// Downloads Kokoro ONNX model files and installs `kokoro-onnx` via pip in the background if missing.
/// Safe to call repeatedly; concurrent calls are ignored while setup is already running.
pub fn ensure_kokoro_setup_async(notify_hwnd: isize) {
    if kokoro_setup_running_flag()
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }

    let _ = thread::Builder::new()
        .name("koko-kokoro-setup".to_string())
        .spawn(move || {
            let res = run_kokoro_setup(notify_hwnd);
            match res {
                Ok(()) => set_kokoro_status(KokoroSetupStatus::Ready, notify_hwnd),
                Err(msg) => set_kokoro_status(KokoroSetupStatus::Error(msg), notify_hwnd),
            }
            kokoro_setup_running_flag().store(false, Ordering::Release);
        });
}

fn run_kokoro_setup(notify_hwnd: isize) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    set_kokoro_status(KokoroSetupStatus::Checking, notify_hwnd);

    let py_ok = Command::new("python")
        .creation_flags(CREATE_NO_WINDOW)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !py_ok {
        return Err("Python 3 not found on PATH".to_string());
    }

    let pkg_ok = Command::new("python")
        .creation_flags(CREATE_NO_WINDOW)
        .args(["-c", "import kokoro_onnx"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if !pkg_ok {
        // Also allow existing PyTorch `kokoro` install without forcing pip if already available.
        let torch_ok = Command::new("python")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-c", "import kokoro"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

        if !torch_ok {
            set_kokoro_status(KokoroSetupStatus::InstallingPkg, notify_hwnd);
            let pip_ok = Command::new("python")
                .creation_flags(CREATE_NO_WINDOW)
                .args(["-m", "pip", "install", "--upgrade", "--quiet", "kokoro-onnx"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if !pip_ok {
                return Err("Failed to install kokoro-onnx via pip".to_string());
            }
        }
    }

    if !is_kokoro_models_present() {
        let dir = kokoro_models_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot create models dir: {e}"))?;

        let files = [
            (
                "kokoro-v1.0.onnx",
                KOKORO_ONNX_URL,
                MAX_KOKORO_ONNX_BYTES,
                MIN_KOKORO_ONNX_BYTES,
            ),
            (
                "voices-v1.0.bin",
                KOKORO_VOICES_URL,
                MAX_KOKORO_VOICES_BYTES,
                MIN_KOKORO_VOICES_BYTES,
            ),
        ];

        for (name, url, max_bytes, min_bytes) in files {
            let dest = dir.join(name);
            if kokoro_file_ready(&dest, min_bytes) {
                continue;
            }
            let part = dest.with_extension("part");
            let _ = std::fs::remove_file(&part);

            let mut last_pct: u8 = 255;
            set_kokoro_status(
                KokoroSetupStatus::DownloadingModel {
                    label: name.to_string(),
                    pct: 0,
                },
                notify_hwnd,
            );
            let status = winhttp_download_to_file(url, &dest, max_bytes, |done, total| {
                let pct = if total > 0 {
                    ((done * 100) / total).min(100) as u8
                } else {
                    0
                };
                if pct != last_pct {
                    last_pct = pct;
                    set_kokoro_status(
                        KokoroSetupStatus::DownloadingModel {
                            label: name.to_string(),
                            pct,
                        },
                        notify_hwnd,
                    );
                }
            })
            .ok_or_else(|| format!("Download failed: {name}"))?;

            if !(200..300).contains(&status) {
                let _ = std::fs::remove_file(&part);
                return Err(format!("HTTP {status} downloading {name}"));
            }
            if !kokoro_file_ready(&dest, min_bytes) {
                return Err(format!("Downloaded {name} is incomplete"));
            }
        }
    }

    Ok(())
}

static HUS_WAV: &[u8] = include_bytes!("../../assets/hus.wav");
static ONBOARDING_WAV: &[u8] = include_bytes!("../../assets/onboarding.wav");
static SFX_SAD_WAV: &[u8] = include_bytes!("../../assets/sfx_sad.wav");
static SFX_BOOM_WAV: &[u8] = include_bytes!("../../assets/sfx_boom.wav");
static SFX_WIN_WAV: &[u8] = include_bytes!("../../assets/sfx_win.wav");
static SFX_HYPE_WAV: &[u8] = include_bytes!("../../assets/sfx_hype.wav");
static SFX_OVERLOAD_WAV: &[u8] = include_bytes!("../../assets/sfx_overload.wav");
static SFX_SAX_WAV: &[u8] = include_bytes!("../../assets/sfx_sax.wav");
static SFX_ERROR_WAV: &[u8] = include_bytes!("../../assets/sfx_error.wav");
static SFX_MYSTERY_WAV: &[u8] = include_bytes!("../../assets/sfx_mystery.wav");
static SFX_FAAAH_WAV: &[u8] = include_bytes!("../../assets/sfx_faaah.wav");
static SFX_RIZZ_WAV: &[u8] = include_bytes!("../../assets/sfx_rizz.wav");
static SFX_OVERGAME_WAV: &[u8] = include_bytes!("../../assets/sfx_overgame.wav");

const SYSTEM_AUDIO_SPEECH_THRESHOLD: f32 = 0.032;
const MAX_TTS_MP3_BYTES: usize = 256 * 1024;
const MAX_VOICE_CACHE: usize = 4;

/// Situational sound effects (`<= 4.6s`, 16-bit low volume):
/// - Rare meme/music clips (10-min cooldown): `SadAwe`, `Boom`, `Win`, `Hype`, `Overload`, `Rizz`
/// - Regular SFX clips (2.5-min cooldown): `SaxChill`, `ErrorBonk`, `MysterySpy`, `Faaah`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SituationalSfx {
    SadAwe,
    Boom,
    Win,
    Hype,
    Overload,
    Rizz,
    Overgame,
    SaxChill,
    ErrorBonk,
    MysterySpy,
    Faaah,
}

impl SituationalSfx {
    /// Returns true for lighter short SFX eligible for the ~2.5m cooldown instead of 10m.
    pub fn is_regular(self) -> bool {
        matches!(
            self,
            Self::SaxChill | Self::ErrorBonk | Self::MysterySpy | Self::Faaah
        )
    }

    fn max_secs(self) -> u64 {
        match self {
            Self::Boom | Self::ErrorBonk | Self::Faaah => 2,
            Self::Win | Self::SadAwe => 3,
            Self::Hype
            | Self::Overload
            | Self::Rizz
            | Self::Overgame
            | Self::SaxChill
            | Self::MysterySpy => 5,
        }
    }
}

enum VoiceCmd {
    Speak(String, VoiceEngine),
    ReleaseKokoro,
    Shutdown,
}

/// Owns the idle-sleeping `koko-voice` worker thread and tracks active speech/SFX playback.
pub struct VoiceSpeaker {
    tx: Option<Sender<VoiceCmd>>,
    worker: Option<JoinHandle<()>>,
    is_speaking: Arc<AtomicBool>,
    sfx_busy_until: Arc<Mutex<Instant>>,
}

impl VoiceSpeaker {
    /// Spawns the lightweight speech worker thread (0% CPU while idle).
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let is_speaking = Arc::new(AtomicBool::new(false));
        let sfx_busy_until = Arc::new(Mutex::new(Instant::now()));
        let speaking_worker = Arc::clone(&is_speaking);
        let sfx_worker = Arc::clone(&sfx_busy_until);

        let worker = thread::Builder::new()
            .name("koko-voice".to_string())
            .stack_size(128 * 1024)
            .spawn(move || run_voice_worker(rx, speaking_worker, sfx_worker))
            .ok();

        Self {
            tx: Some(tx),
            worker,
            is_speaking,
            sfx_busy_until,
        }
    }

    /// Returns true while Koko's own voice or a Koko sound effect is actively playing.
    pub fn is_busy(&self) -> bool {
        self.is_speaking.load(Ordering::Acquire) || sfx_is_active(&self.sfx_busy_until)
    }

    fn mark_sfx_busy(&self, secs: u64) {
        if let Ok(mut until) = self.sfx_busy_until.lock() {
            *until = Instant::now() + Duration::from_secs(secs);
        }
    }

    fn play_wav_bytes(&self, wav: &[u8], secs: u64) {
        if self.is_speaking.load(Ordering::Acquire)
            || is_system_audio_active(SYSTEM_AUDIO_SPEECH_THRESHOLD)
        {
            return;
        }
        self.mark_sfx_busy(secs);
        unsafe {
            let _ = PlaySoundW(
                PCWSTR(wav.as_ptr() as *const u16),
                None,
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }

    /// Plays the `"hus hus huss"` wake sound effect unless another voice/audio is active.
    pub fn play_hus_sfx(&self) {
        self.play_wav_bytes(HUS_WAV, 2);
    }

    /// Plays the onboarding music once (capped <= 4.8s) while asking for the user's name.
    pub fn play_onboarding_loop(&self) {
        self.mark_sfx_busy(5);
        unsafe {
            let _ = PlaySoundW(
                PCWSTR(ONBOARDING_WAV.as_ptr() as *const u16),
                None,
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }

    /// Plays a crystal-clear 16-bit situational SFX clip if no voice or system audio is active.
    pub fn play_situational(&self, sfx: SituationalSfx) {
        let wav = match sfx {
            SituationalSfx::SadAwe => SFX_SAD_WAV,
            SituationalSfx::Boom => SFX_BOOM_WAV,
            SituationalSfx::Win => SFX_WIN_WAV,
            SituationalSfx::Hype => SFX_HYPE_WAV,
            SituationalSfx::Overload => SFX_OVERLOAD_WAV,
            SituationalSfx::SaxChill => SFX_SAX_WAV,
            SituationalSfx::ErrorBonk => SFX_ERROR_WAV,
            SituationalSfx::MysterySpy => SFX_MYSTERY_WAV,
            SituationalSfx::Faaah => SFX_FAAAH_WAV,
            SituationalSfx::Rizz => SFX_RIZZ_WAV,
            SituationalSfx::Overgame => SFX_OVERGAME_WAV,
        };
        self.play_wav_bytes(wav, sfx.max_secs());
    }

    /// Stops any active `PlaySoundW` sound FX / onboarding clip without interrupting active TTS speech.
    pub fn stop_sfx(&self) {
        if let Ok(mut until) = self.sfx_busy_until.lock() {
            *until = Instant::now();
        }
        if !self.is_speaking.load(Ordering::Acquire) {
            unsafe {
                let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
            }
        }
    }

    /// Speaks a short phrase using the configured voice engine (Windows default or Kokoro 82M).
    pub fn speak(&self, text: &str, engine: VoiceEngine) {
        if self.is_busy() {
            return;
        }
        let cleaned = normalize_for_tts(text);
        if cleaned.is_empty() {
            return;
        }
        if let Some(ref tx) = self.tx {
            let _ = tx.send(VoiceCmd::Speak(cleaned, engine));
        }
    }

    /// Stops any active Kokoro Python worker to reclaim RAM when switching back to Windows voice.
    pub fn release_kokoro(&self) {
        if let Some(ref tx) = self.tx {
            let _ = tx.send(VoiceCmd::ReleaseKokoro);
        }
    }
}

impl Drop for VoiceSpeaker {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(VoiceCmd::Shutdown);
        }
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

struct RoGuard(bool);

impl Drop for RoGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { RoUninitialize() };
        }
    }
}

struct ComGuard(bool);

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn sfx_is_active(sfx_busy_until: &Arc<Mutex<Instant>>) -> bool {
    sfx_busy_until
        .lock()
        .map(|until| Instant::now() < *until)
        .unwrap_or(false)
}

struct LazyVoiceEngine {
    player_bundle: Option<(MediaPlayer, Arc<(Mutex<bool>, Condvar)>)>,
    synth: Option<SpeechSynthesizer>,
    voice_lang: String,
    sapi_fallback: Option<ISpVoice>,
    mp3_cache: HashMap<String, Vec<u8>>,
}

impl LazyVoiceEngine {
    fn init() -> Self {
        let player_bundle = init_media_player();
        let (synth, voice_lang) = init_winrt_synthesizer();
        let sapi_fallback: Option<ISpVoice> = if synth.is_none() {
            unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL).ok() }
        } else {
            None
        };
        if let Some(ref sp) = sapi_fallback {
            let _ = unsafe { sp.SetVolume(55) };
        }
        Self {
            player_bundle,
            synth,
            voice_lang,
            sapi_fallback,
            mp3_cache: HashMap::new(),
        }
    }
}

fn run_voice_worker(
    rx: mpsc::Receiver<VoiceCmd>,
    is_speaking: Arc<AtomicBool>,
    sfx_busy_until: Arc<Mutex<Instant>>,
) {
    let ro_ok = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
    let _ro_guard = RoGuard(ro_ok);
    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com_guard = ComGuard(com_hr.is_ok() && com_hr != RPC_E_CHANGED_MODE);

    // Lazy-initialized on first spoken line and released after 30s idle to keep RAM minimal.
    let mut engine: Option<LazyVoiceEngine> = None;

    loop {
        let cmd = match rx.recv_timeout(Duration::from_secs(30)) {
            Ok(c) => c,
            Err(RecvTimeoutError::Timeout) => {
                if engine.take().is_some() {
                    unsafe {
                        let _ = windows::Win32::System::Threading::SetProcessWorkingSetSize(
                            windows::Win32::System::Threading::GetCurrentProcess(),
                            usize::MAX,
                            usize::MAX,
                        );
                    }
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match cmd {
            VoiceCmd::Shutdown => {
                shutdown_kokoro_worker();
                break;
            }
            VoiceCmd::ReleaseKokoro => {
                shutdown_kokoro_worker();
            }
            VoiceCmd::Speak(text, voice_engine) => {
                if is_speaking.load(Ordering::Acquire)
                    || sfx_is_active(&sfx_busy_until)
                    || is_system_audio_active(SYSTEM_AUDIO_SPEECH_THRESHOLD)
                {
                    continue;
                }

                is_speaking.store(true, Ordering::Release);
                let eng = engine.get_or_insert_with(LazyVoiceEngine::init);
                let mut played_neural = false;

                // Optional local Kokoro 82M worker (enabled via Settings -> Voice Engine: Kokoro
                // or env var KOKO_USE_KOKORO_82M=1). Disabled by default because PyTorch + Kokoro 82M
                // uses ~1.2 GB RAM.
                let use_kokoro = voice_engine == VoiceEngine::Kokoro
                    || std::env::var("KOKO_USE_KOKORO_82M").as_deref() == Ok("1");
                if use_kokoro {
                    if !is_kokoro_models_present() {
                        ensure_kokoro_setup_async(0);
                    } else if let Some(wav_bytes) = try_synthesize_kokoro_82m(&text) {
                        if !sfx_is_active(&sfx_busy_until)
                            && !is_system_audio_active(SYSTEM_AUDIO_SPEECH_THRESHOLD)
                        {
                            unsafe {
                                let _ = PlaySoundW(
                                    PCWSTR(wav_bytes.as_ptr() as *const u16),
                                    None,
                                    SND_MEMORY | SND_SYNC | SND_NODEFAULT,
                                );
                            }
                            played_neural = true;
                        } else {
                            is_speaking.store(false, Ordering::Release);
                            continue;
                        }
                    }
                }

                if !played_neural {
                    if let Some((ref player, ref done_signal)) = eng.player_bundle {
                        if let Some(mp3) = fetch_cute_voice_mp3(&text, &mut eng.mp3_cache) {
                            if !sfx_is_active(&sfx_busy_until)
                                && !is_system_audio_active(SYSTEM_AUDIO_SPEECH_THRESHOLD)
                            {
                                played_neural = play_mp3_blocking(player, done_signal, &mp3);
                            } else {
                                // External voice started during fetch; abort silently.
                                is_speaking.store(false, Ordering::Release);
                                continue;
                            }
                        }
                    }
                }

                if !played_neural {
                    if let Some(ref s) = eng.synth {
                        if let Some(wav_bytes) = synthesize_wav(s, &eng.voice_lang, &text) {
                            if !sfx_is_active(&sfx_busy_until)
                                && !is_system_audio_active(SYSTEM_AUDIO_SPEECH_THRESHOLD)
                            {
                                unsafe {
                                    let _ = PlaySoundW(
                                        PCWSTR(wav_bytes.as_ptr() as *const u16),
                                        None,
                                        SND_MEMORY | SND_SYNC | SND_NODEFAULT,
                                    );
                                }
                            }
                        }
                    } else if let Some(ref sp) = eng.sapi_fallback {
                        let wide = HSTRING::from(text);
                        let _ = unsafe { sp.Speak(&wide, 0, None) };
                    }
                }

                is_speaking.store(false, Ordering::Release);
            }
        }
    }
}

struct KokoroWorker {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: std::process::ChildStdout,
}

impl Drop for KokoroWorker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn kokoro_worker_slot() -> &'static Mutex<Option<KokoroWorker>> {
    use std::sync::OnceLock;
    static WORKER: OnceLock<Mutex<Option<KokoroWorker>>> = OnceLock::new();
    WORKER.get_or_init(|| Mutex::new(None))
}

fn shutdown_kokoro_worker() {
    if let Ok(mut guard) = kokoro_worker_slot().lock() {
        *guard = None;
    }
}

/// Persistent background Kokoro 82M worker — loads PyTorch/Kokoro once to eliminate cold-start delay.
fn try_synthesize_kokoro_82m(text: &str) -> Option<Vec<u8>> {
    use std::io::{Read, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let trimmed = text.replace(['\r', '\n'], " ").trim().to_string();
    if trimmed.is_empty() {
        return None;
    }

    fn spawn_worker() -> Option<KokoroWorker> {
        let script = r#"
import os, sys, io, wave, struct, warnings
warnings.filterwarnings("ignore")
# Keep binary WAV framing isolated from any library print/log output on stdout.
raw_out = sys.stdout.buffer
sys.stdout = sys.stderr
voice = os.environ.get("KOKO_VOICE", "af_bella")

def write_wav_bytes(samples, sr=24000):
    buf = io.BytesIO()
    with wave.open(buf, "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(sr)
        pcm = bytearray()
        for s in samples:
            v = int(max(-1.0, min(1.0, float(s))) * 32767.0)
            pcm.extend(struct.pack("<h", v))
        wf.writeframes(pcm)
    return buf.getvalue()

mode = None
engine = None

try:
    from kokoro_onnx import Kokoro
    appdata = os.environ.get("APPDATA", "")
    for d in [os.path.join(appdata, "Koko", "models"), os.path.expanduser("~/.cache/kokoro")]:
        mp = os.path.join(d, "kokoro-v1.0.onnx")
        vp = os.path.join(d, "voices-v1.0.bin")
        if os.path.isfile(mp) and os.path.isfile(vp):
            engine = Kokoro(mp, vp)
            mode = "onnx"
            break
except Exception:
    pass

if mode is None:
    try:
        from kokoro import KPipeline
        engine = KPipeline(lang_code="a")
        mode = "torch"
    except Exception:
        sys.exit(1)

for line in sys.stdin:
    txt = line.strip()
    if not txt:
        raw_out.write(struct.pack("<I", 0))
        raw_out.flush()
        continue
    try:
        if mode == "onnx":
            samples, sr = engine.create(txt, voice=voice, speed=1.08, lang="en-us")
            data = write_wav_bytes(samples, sr)
        else:
            chunks = []
            for _, _, audio in engine(txt, voice=voice, speed=1.08):
                chunks.extend(audio)
            data = write_wav_bytes(chunks, 24000) if chunks else b""
        raw_out.write(struct.pack("<I", len(data)))
        if data:
            raw_out.write(data)
        raw_out.flush()
    except Exception:
        raw_out.write(struct.pack("<I", 0))
        raw_out.flush()
"#;

        let mut child = Command::new("python")
            .creation_flags(CREATE_NO_WINDOW)
            .args(["-u", "-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        Some(KokoroWorker {
            child,
            stdin,
            stdout,
        })
    }

    let mut guard = kokoro_worker_slot().lock().ok()?;
    if guard.is_none() {
        *guard = spawn_worker();
    }
    let worker = guard.as_mut()?;

    if writeln!(worker.stdin, "{trimmed}").is_err() || worker.stdin.flush().is_err() {
        *guard = None;
        return None;
    }

    let mut len_buf = [0u8; 4];
    if worker.stdout.read_exact(&mut len_buf).is_err() {
        *guard = None;
        return None;
    }
    let wav_len = u32::from_le_bytes(len_buf) as usize;
    if wav_len <= 44 || wav_len > 8 * 1024 * 1024 {
        return None;
    }
    let mut wav = vec![0u8; wav_len];
    if worker.stdout.read_exact(&mut wav).is_err() {
        *guard = None;
        return None;
    }
    if &wav[0..4] == b"RIFF" {
        Some(wav)
    } else {
        None
    }
}

fn init_media_player() -> Option<(MediaPlayer, Arc<(Mutex<bool>, Condvar)>)> {
    let player = MediaPlayer::new().ok()?;
    if let Ok(cm) = player.CommandManager() {
        // Never leak Koko's own spoken lines into Windows SMTC "Now Playing".
        let _ = cm.SetIsEnabled(false);
    }
    let _ = player.SetAudioCategory(MediaPlayerAudioCategory::Media);
    let _ = player.SetVolume(0.52);

    let done_signal = Arc::new((Mutex::new(false), Condvar::new()));
    let sig_end = Arc::clone(&done_signal);
    let _ = player.MediaEnded(&TypedEventHandler::new(move |_, _| {
        let (lock, cvar) = &*sig_end;
        if let Ok(mut done) = lock.lock() {
            *done = true;
            cvar.notify_all();
        }
        Ok(())
    }));

    let sig_fail = Arc::clone(&done_signal);
    let _ = player.MediaFailed(&TypedEventHandler::new(move |_, _| {
        let (lock, cvar) = &*sig_fail;
        if let Ok(mut done) = lock.lock() {
            *done = true;
            cvar.notify_all();
        }
        Ok(())
    }));

    Some((player, done_signal))
}

fn fetch_cute_voice_mp3(text: &str, cache: &mut HashMap<String, Vec<u8>>) -> Option<Vec<u8>> {
    if let Some(cached) = cache.get(text) {
        return Some(cached.clone());
    }
    let url = format!(
        "https://translate.google.com/translate_tts?ie=UTF-8&client=tw-ob&tl=en-GB&q={}",
        url_encode(text)
    );
    let (status, bytes) = winhttp_download_https(&url, MAX_TTS_MP3_BYTES, |_| {})?;
    if status != 200 || bytes.len() < 512 {
        return None;
    }
    if cache.len() >= MAX_VOICE_CACHE {
        if let Some(first_key) = cache.keys().next().cloned() {
            cache.remove(&first_key);
        }
    }
    cache.insert(text.to_string(), bytes.clone());
    Some(bytes)
}

fn play_mp3_blocking(
    player: &MediaPlayer,
    done_signal: &Arc<(Mutex<bool>, Condvar)>,
    mp3: &[u8],
) -> bool {
    let Ok(stream) = InMemoryRandomAccessStream::new() else {
        return false;
    };
    let Ok(out_stream) = stream.GetOutputStreamAt(0) else {
        return false;
    };
    let Ok(writer) = DataWriter::CreateDataWriter(&out_stream) else {
        return false;
    };
    if writer.WriteBytes(mp3).is_err() {
        return false;
    }
    if writer.StoreAsync().ok().and_then(|op| op.join().ok()).is_none() {
        return false;
    }
    let _ = stream.Seek(0);
    let Ok(source) = MediaSource::CreateFromStream(&stream, &HSTRING::from("audio/mpeg")) else {
        return false;
    };

    let (lock, cvar) = &**done_signal;
    if let Ok(session) = player.PlaybackSession() {
        if session
            .PlaybackState()
            .is_ok_and(|s| s == MediaPlaybackState::Playing || s == MediaPlaybackState::Paused)
        {
            let _ = player.Pause();
        }
    }
    if player.SetSource(&source).is_err() {
        return false;
    }
    if let Ok(mut done) = lock.lock() {
        *done = false;
    }
    if player.Play().is_err() {
        return false;
    }

    // Wait up to 15s for full spoken sentence completion so long phrases never pause mid-word.
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut finished_cleanly = false;
    if let Ok(mut done) = lock.lock() {
        if *done {
            finished_cleanly = true;
        }
        while !*done {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            let wait_for = deadline.saturating_duration_since(now).min(Duration::from_millis(400));
            let res = cvar.wait_timeout(done, wait_for);
            match res {
                Ok((guard, _)) => {
                    done = guard;
                    if *done {
                        let still_playing = player
                            .PlaybackSession()
                            .ok()
                            .and_then(|s| s.PlaybackState().ok())
                            .is_some_and(|st| st == MediaPlaybackState::Playing);
                        if !still_playing {
                            finished_cleanly = true;
                            break;
                        }
                        *done = false;
                    }
                }
                Err(_) => break,
            }
        }
    }
    if finished_cleanly {
        // Let the USB DAC / output buffer finish trailing consonants cleanly.
        thread::sleep(Duration::from_millis(65));
    }

    if let Ok(session) = player.PlaybackSession() {
        if session
            .PlaybackState()
            .is_ok_and(|s| s == MediaPlaybackState::Playing)
        {
            let _ = player.Pause();
        }
    }
    true
}

fn init_winrt_synthesizer() -> (Option<SpeechSynthesizer>, String) {
    let Ok(synth) = SpeechSynthesizer::new() else {
        return (None, "en-US".to_string());
    };
    let mut lang = "en-US".to_string();

    if let Ok(voices) = SpeechSynthesizer::AllVoices() {
        let count = voices.Size().unwrap_or(0);
        // Prefer smoother Zira/Hazel/Susan voices over robotic legacy voices for offline fallback.
        let candidates = ["Zira", "Hazel", "Susan", "Mark", "Ravi", "Heera"];
        'pick: for target in candidates {
            for idx in 0..count {
                if let Ok(v) = voices.GetAt(idx) {
                    if v.DisplayName()
                        .is_ok_and(|n| n.to_string_lossy().contains(target))
                    {
                        if let Ok(l) = v.Language() {
                            let s = l.to_string_lossy();
                            if !s.is_empty() {
                                lang = s;
                            }
                        }
                        let _ = synth.SetVoice(&v);
                        break 'pick;
                    }
                }
            }
        }
    }

    if let Ok(opts) = synth.Options() {
        let _ = opts.SetAudioVolume(0.55);
        let _ = opts.SetSpeakingRate(1.02);
        let _ = opts.SetAudioPitch(1.0);
    }

    (Some(synth), lang)
}

fn synthesize_wav(synth: &SpeechSynthesizer, lang: &str, text: &str) -> Option<Vec<u8>> {
    let ssml = build_ssml(text, lang);
    let stream = synth
        .SynthesizeSsmlToStreamAsync(&HSTRING::from(ssml))
        .ok()
        .and_then(|op| op.join().ok())
        .or_else(|| {
            synth
                .SynthesizeTextToStreamAsync(&HSTRING::from(text))
                .ok()
                .and_then(|op| op.join().ok())
        })?;

    let size_u64 = stream.Size().ok()?;
    let size = usize::try_from(size_u64).ok()?;
    if size < 44 || size > 4 * 1024 * 1024 {
        return None;
    }
    let input = stream.GetInputStreamAt(0).ok()?;
    let reader = DataReader::CreateDataReader(&input).ok()?;
    let loaded = reader.LoadAsync(size as u32).ok()?.join().ok()?;
    let read_len = (loaded as usize).min(size);
    let mut buf = vec![0u8; read_len];
    reader.ReadBytes(&mut buf).ok()?;
    Some(buf)
}

/// Builds clean SSML without pitch distortion so offline fallback stays smooth and natural.
pub fn build_ssml(text: &str, lang: &str) -> String {
    let mut escaped = String::with_capacity(text.len() + 16);
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(ch),
        }
    }
    format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='{lang}'><prosody rate='1.02'>{escaped}</prosody></speak>"
    )
}

/// Normalizes internet shorthand, units, and punctuation into natural conversational phrasing for TTS.
pub fn normalize_for_tts(raw: &str) -> String {
    let mut out = Vec::new();
    for tok in raw.split_whitespace() {
        let cleaned = tok.replace(['_', '\u{2022}'], " ");
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "&" {
            out.push("and".to_string());
            continue;
        }
        let stem = trimmed.trim_end_matches([',', '.', '!', '?']);
        let punct = &trimmed[stem.len()..];
        let lower = stem.to_ascii_lowercase();
        let spoken_stem = if let Some(num) = lower.strip_suffix('%') {
            format!("{num} percent")
        } else {
            let mapped = match lower.as_str() {
                "frfr" | "fr" => "for real",
                "ngl" => "not gonna lie",
                "tbh" => "to be honest",
                "ong" => "honestly",
                "rn" => "right now",
                "af" => "super",
                "iykyk" => "if you know you know",
                "brb" => "be right back",
                "lol" | "lmao" => "haha",
                "u" => "you",
                "ur" => "your",
                "ayo" => "hey!",
                "bruh" => "hey",
                "fam" => "friend",
                "lowkey" => "kinda",
                "deadass" => "seriously",
                "hella" => "really",
                "corecore" => "cozy",
                "w" => "nice",
                "l" => "tough loss",
                "npc" => "robot",
                "cpu" => "C P U",
                "ram" => "memory",
                "wifi" => "Wi-Fi",
                "gg" => "good game",
                "ez" => "easy",
                "shiii" | "shii" => "oh man",
                _ => stem,
            };
            mapped.to_string()
        };
        let suffix = match punct.chars().next() {
            Some(c @ (',' | '.' | '!' | '?')) => {
                if spoken_stem.ends_with(',') {
                    String::new()
                } else {
                    c.to_string()
                }
            }
            _ => String::new(),
        };
        out.push(format!("{spoken_stem}{suffix}"));
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_slang_and_escapes_ssml() {
        let norm = normalize_for_tts("W focus rn, u got this lol!!");
        assert_eq!(norm, "nice focus right now, you got this haha!");
        let ssml = build_ssml("You're <locked in> & chill", "en-US");
        assert!(ssml.contains("You&apos;re &lt;locked in&gt; &amp; chill"));
    }
}
