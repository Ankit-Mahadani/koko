//! Natural WinRT OneCore TTS (`SpeechSynthesizer` with SAPI fallback) + 16-bit PCM SFX playback.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::core::{HSTRING, PCWSTR};
use windows::Media::SpeechSynthesis::SpeechSynthesizer;
use windows::Storage::Streams::DataReader;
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

const SYSTEM_AUDIO_SPEECH_THRESHOLD: f32 = 0.012;

/// Situational sound effects (`<= 4.6s`, 16-bit low volume):
/// - Rare meme clips (10-min cooldown): `SadAwe`, `Boom`, `Win`, `Hype`, `Overload`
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

    fn max_secs(self) -> u64 {
        match self {
            Self::Boom | Self::ErrorBonk | Self::Faaah => 2,
            Self::Win | Self::SadAwe => 3,
            Self::Hype | Self::Overload | Self::SaxChill | Self::MysterySpy => 5,
        }
    }
}

enum VoiceCmd {
    Speak(String),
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
        if self.is_speaking.load(Ordering::Acquire) || is_system_audio_active(SYSTEM_AUDIO_SPEECH_THRESHOLD) {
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
        };
        self.play_wav_bytes(wav, sfx.max_secs());
    }

    /// Stops any active `PlaySoundW` sound FX / onboarding clip immediately.
    pub fn stop_sfx(&self) {
        if let Ok(mut until) = self.sfx_busy_until.lock() {
            *until = Instant::now();
        }
        unsafe {
            let _ = PlaySoundW(PCWSTR::null(), None, SND_FLAGS(0));
        }
    }

    /// Speaks a short phrase naturally via OneCore voice if neither Koko nor external audio is active.
    pub fn speak(&self, text: &str) {
        if self.is_busy() {
            return;
        }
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

fn run_voice_worker(
    rx: mpsc::Receiver<VoiceCmd>,
    is_speaking: Arc<AtomicBool>,
    sfx_busy_until: Arc<Mutex<Instant>>,
) {
    let ro_ok = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
    let _ro_guard = RoGuard(ro_ok);
    let com_hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let _com_guard = ComGuard(com_hr.is_ok() && com_hr != RPC_E_CHANGED_MODE);

    let (synth, voice_lang) = init_winrt_synthesizer();
    let sapi_fallback: Option<ISpVoice> = if synth.is_none() {
        unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_ALL).ok() }
    } else {
        None
    };
    if let Some(ref sp) = sapi_fallback {
        let _ = unsafe { sp.SetVolume(55) };
    }

    while let Ok(cmd) = rx.recv() {
        match cmd {
            VoiceCmd::Shutdown => break,
            VoiceCmd::Speak(text) => {
                // Skip if another voice/audio is ongoing or Koko SFX is currently playing.
                if is_speaking.load(Ordering::Acquire)
                    || sfx_is_active(&sfx_busy_until)
                    || is_system_audio_active(SYSTEM_AUDIO_SPEECH_THRESHOLD)
                {
                    continue;
                }

                is_speaking.store(true, Ordering::Release);
                if let Some(ref s) = synth {
                    if let Some(wav_bytes) = synthesize_wav(s, &voice_lang, &text) {
                        // Re-check right after synthesis (~30ms) so we never interrupt newly started audio.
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
                } else if let Some(ref sp) = sapi_fallback {
                    let wide = HSTRING::from(text);
                    let _ = unsafe { sp.Speak(&wide, 0, None) };
                }
                is_speaking.store(false, Ordering::Release);
            }
        }
    }
}

fn init_winrt_synthesizer() -> (Option<SpeechSynthesizer>, String) {
    let Ok(synth) = SpeechSynthesizer::new() else {
        return (None, "en-US".to_string());
    };
    let mut lang = "en-US".to_string();

    if let Ok(voices) = SpeechSynthesizer::AllVoices() {
        let count = voices.Size().unwrap_or(0);
        let candidates = ["Heera", "Zira", "Mark", "Hazel", "Susan", "Ravi"];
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
        let _ = opts.SetAudioVolume(0.58);
        let _ = opts.SetSpeakingRate(1.04);
        let _ = opts.SetAudioPitch(1.04);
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

/// Builds light SSML with gentle rate/pitch prosody so OneCore voices sound expressive rather than flat.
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
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='{lang}'><prosody rate='1.04' pitch='+4%'>{escaped}</prosody></speak>"
    )
}

/// Normalizes slang tokens, acronyms, and punctuation into natural conversational phrasing for TTS.
pub fn normalize_for_tts(raw: &str) -> String {
    let mut out = Vec::new();
    for tok in raw.split_whitespace() {
        let cleaned = tok.replace(['_', '\u{2022}'], " ");
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            continue;
        }
        let stem = trimmed.trim_end_matches([',', '.', '!', '?']);
        let punct = &trimmed[stem.len()..];
        let lower = stem.to_ascii_lowercase();
        let mapped = match lower.as_str() {
            "frfr" => "for real",
            "fr" => "for real",
            "ngl" => "not gonna lie",
            "tbh" => "to be honest",
            "ong" => "seriously",
            "rn" => "right now",
            "af" => "as heck",
            "iykyk" => "if you know, you know",
            "brb" => "be right back",
            "w" => "big win",
            "l" => "tough loss",
            "npc" => "robot",
            "shiii" | "shii" => "shit",
            _ => stem,
        };
        let suffix = match punct.chars().next() {
            Some(c @ (',' | '.' | '!' | '?')) => c.to_string(),
            _ => String::new(),
        };
        out.push(format!("{mapped}{suffix}"));
    }
    out.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_slang_and_escapes_ssml() {
        let norm = normalize_for_tts("W focus rn af!!");
        assert_eq!(norm, "big win focus right now as heck!");
        let ssml = build_ssml("You're <locked in> & chill", "en-US");
        assert!(ssml.contains("You&apos;re &lt;locked in&gt; &amp; chill"));
    }
}
