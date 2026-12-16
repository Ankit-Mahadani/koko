//! Voice TTS (`ISpVoice`) and embedded `"hus hus huss"` WAV sound FX playback.

use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_FLAGS, SND_MEMORY, SND_NODEFAULT};
use windows::Win32::Media::Speech::{ISpVoice, SpVoice, SPF_ASYNC, SPF_PURGEBEFORESPEAK};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
};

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

/// Situational sound effects (`<= 4.6s`, low volume):
/// - Rare meme voice clips (10-min cooldown): `SadAwe`, `Boom`, `Win`, `Hype`, `Overload`
/// - Regular SFX clips (2.5-min cooldown): `SaxChill`, `ErrorBonk`, `MysterySpy`, `Faaah`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SituationalSfx {
    SadAwe,
    Boom,
    Win,
    Hype,
    Overload,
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
}

enum VoiceCmd {
    Speak(String),
    Shutdown,
}

/// Owns the idle-sleeping `koko-voice` COM SAPI thread.
pub struct VoiceSpeaker {
    tx: Option<Sender<VoiceCmd>>,
    worker: Option<JoinHandle<()>>,
}

impl VoiceSpeaker {
    /// Spawns the lightweight speech worker thread (0% CPU while idle).
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("koko-voice".to_string())
            .spawn(move || run_voice_worker(rx))
            .ok();

        Self {
            tx: Some(tx),
            worker,
        }
    }

    fn play_wav_bytes(&self, wav: &[u8]) {
        unsafe {
            let _ = PlaySoundW(
                PCWSTR(wav.as_ptr() as *const u16),
                None,
                SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }

    /// Plays the user's attached `"hus hus huss"` audio clip asynchronously from memory.
    pub fn play_hus_sfx(&self) {
        self.play_wav_bytes(HUS_WAV);
    }

    /// Plays the onboarding music once (capped <= 4.8s, no infinite loop) while asking for name.
    pub fn play_onboarding_loop(&self) {
        self.play_wav_bytes(ONBOARDING_WAV);
    }

    /// Plays a low-volume situational SFX clip (strictly <= 4.6s).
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
        };
        self.play_wav_bytes(wav);
    }

    /// Stops any active `PlaySoundW` sound FX / onboarding loop immediately.
    pub fn stop_sfx(&self) {
        unsafe {
            let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
        }
    }

    /// Speaks a short phrase asynchronously via Windows SAPI (`ISpVoice`).
    pub fn speak(&self, text: &str) {
        let cleaned = normalize_for_tts(text);
        if cleaned.is_empty() {
            return;
        }
        if let Some(ref tx) = self.tx {
            let _ = tx.send(VoiceCmd::Speak(cleaned));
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

struct ComGuard(bool);

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn run_voice_worker(rx: mpsc::Receiver<VoiceCmd>) {
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _guard = ComGuard(hr.is_ok() && hr != RPC_E_CHANGED_MODE);

    let voice: Option<ISpVoice> = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL).ok() };
    let Some(voice) = voice else {
        return;
    };

    while let Ok(cmd) = rx.recv() {
        match cmd {
            VoiceCmd::Shutdown => break,
            VoiceCmd::Speak(text) => {
                let wide = HSTRING::from(text);
                let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32;
                let _ = unsafe { voice.Speak(&wide, flags, None) };
            }
        }
    }
}

fn normalize_for_tts(raw: &str) -> String {
    let mut out = Vec::new();
    for tok in raw.split_whitespace() {
        let mapped = match tok.trim_end_matches([',', '.', '!', '?']) {
            "frfr" => "for real for real",
            "fr" => "for real",
            "ngl" => "not gonna lie",
            "tbh" => "to be honest",
            "ong" => "on god",
            "rn" => "right now",
            "af" => "a f",
            "iykyk" => "if you know you know",
            _ => tok,
        };
        out.push(mapped);
    }
    out.join(" ")
}
