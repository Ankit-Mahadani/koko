//! Standalone pure-Rust Qwen3-0.6B local agent powered by Candle (no Ollama, no external server).

use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};

use candle_core::quantized::gguf_file;
use candle_core::{Device, Tensor};
use candle_transformers::models::quantized_qwen3::ModelWeights;
use tokenizers::Tokenizer;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::net::{url_encode, winhttp_download_to_file, winhttp_post_json};
use crate::settings::{AiProvider, KokoStore};

/// Public Hugging Face URLs for the default quantized Qwen3-0.6B GGUF weights and tokenizer.
pub const MODEL_GGUF_URL: &str =
    "https://huggingface.co/unsloth/Qwen3-0.6B-GGUF/resolve/main/Qwen3-0.6B-Q4_K_M.gguf";
pub const TOKENIZER_URL: &str =
    "https://huggingface.co/Qwen/Qwen3-0.6B/resolve/main/tokenizer.json";

/// Selectable local Qwen3 GGUF model preset (default is 0.6B).
#[derive(Debug, Clone, Copy)]
pub struct LocalModelPreset {
    pub id: &'static str,
    pub label: &'static str,
    pub size_label: &'static str,
    pub gguf_filename: &'static str,
    pub gguf_url: &'static str,
    pub max_bytes: u64,
}

pub const LOCAL_MODEL_PRESETS: &[LocalModelPreset] = &[
    LocalModelPreset {
        id: "qwen3-0.6b",
        label: "Qwen3 0.6B (Default)",
        size_label: "~0.4 GB",
        gguf_filename: "Qwen3-0.6B-Q4_K_M.gguf",
        gguf_url: MODEL_GGUF_URL,
        max_bytes: 900 * 1024 * 1024,
    },
    LocalModelPreset {
        id: "qwen3-1.7b",
        label: "Qwen3 1.7B",
        size_label: "~1.1 GB",
        gguf_filename: "Qwen3-1.7B-Q4_K_M.gguf",
        gguf_url: "https://huggingface.co/unsloth/Qwen3-1.7B-GGUF/resolve/main/Qwen3-1.7B-Q4_K_M.gguf",
        max_bytes: 2 * 1024 * 1024 * 1024,
    },
    LocalModelPreset {
        id: "qwen3-4b",
        label: "Qwen3 4B",
        size_label: "~2.5 GB",
        gguf_filename: "Qwen3-4B-Q4_K_M.gguf",
        gguf_url: "https://huggingface.co/unsloth/Qwen3-4B-GGUF/resolve/main/Qwen3-4B-Q4_K_M.gguf",
        max_bytes: 4 * 1024 * 1024 * 1024,
    },
    LocalModelPreset {
        id: "qwen3-8b",
        label: "Qwen3 8B",
        size_label: "~5.0 GB",
        gguf_filename: "Qwen3-8B-Q4_K_M.gguf",
        gguf_url: "https://huggingface.co/unsloth/Qwen3-8B-GGUF/resolve/main/Qwen3-8B-Q4_K_M.gguf",
        max_bytes: 8 * 1024 * 1024 * 1024,
    },
    LocalModelPreset {
        id: "qwen3-14b",
        label: "Qwen3 14B",
        size_label: "~9.0 GB",
        gguf_filename: "Qwen3-14B-Q4_K_M.gguf",
        gguf_url: "https://huggingface.co/unsloth/Qwen3-14B-GGUF/resolve/main/Qwen3-14B-Q4_K_M.gguf",
        max_bytes: 14 * 1024 * 1024 * 1024,
    },
    LocalModelPreset {
        id: "qwen3-32b",
        label: "Qwen3 32B",
        size_label: "~19.8 GB",
        gguf_filename: "Qwen3-32B-Q4_K_M.gguf",
        gguf_url: "https://huggingface.co/unsloth/Qwen3-32B-GGUF/resolve/main/Qwen3-32B-Q4_K_M.gguf",
        max_bytes: 26 * 1024 * 1024 * 1024,
    },
];

/// Snapshot of AI backend configuration synced from `KokoStore`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiConfig {
    pub provider: AiProvider,
    pub local_model_id: String,
    pub custom_gguf_url: String,
    pub api_key_claude: String,
    pub api_key_openai: String,
    pub api_key_gemini: String,
    pub api_key_openrouter: String,
    pub api_key_custom: String,
    pub ai_model_claude: String,
    pub ai_model_openai: String,
    pub ai_model_gemini: String,
    pub ai_model_openrouter: String,
    pub ai_model_custom: String,
    pub ai_endpoint_custom: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self::from_store(&KokoStore::default())
    }
}

impl AiConfig {
    pub fn from_store(store: &KokoStore) -> Self {
        Self {
            provider: store.ai_provider,
            local_model_id: store.local_model_id.clone(),
            custom_gguf_url: store.custom_gguf_url.clone(),
            api_key_claude: store.api_key_claude.clone(),
            api_key_openai: store.api_key_openai.clone(),
            api_key_gemini: store.api_key_gemini.clone(),
            api_key_openrouter: store.api_key_openrouter.clone(),
            api_key_custom: store.api_key_custom.clone(),
            ai_model_claude: store.ai_model_claude.clone(),
            ai_model_openai: store.ai_model_openai.clone(),
            ai_model_gemini: store.ai_model_gemini.clone(),
            ai_model_openrouter: store.ai_model_openrouter.clone(),
            ai_model_custom: store.ai_model_custom.clone(),
            ai_endpoint_custom: store.ai_endpoint_custom.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalModelSpec {
    pub id: String,
    pub label: String,
    pub filename: String,
    pub url: String,
    pub max_bytes: u64,
}

pub fn resolve_local_model_spec(model_id: &str, custom_url: &str) -> LocalModelSpec {
    if model_id == "custom" && !custom_url.trim().is_empty() {
        let trimmed = custom_url.trim();
        let raw_name = trimmed
            .rsplit('/')
            .next()
            .unwrap_or("custom-model.gguf")
            .split('?')
            .next()
            .unwrap_or("custom-model.gguf");
        let filename = if raw_name.to_ascii_lowercase().ends_with(".gguf") {
            raw_name.to_string()
        } else {
            format!("{raw_name}.gguf")
        };
        return LocalModelSpec {
            id: "custom".to_string(),
            label: filename.clone(),
            filename,
            url: trimmed.to_string(),
            max_bytes: 64 * 1024 * 1024 * 1024,
        };
    }
    let preset = LOCAL_MODEL_PRESETS
        .iter()
        .find(|p| p.id == model_id)
        .unwrap_or(&LOCAL_MODEL_PRESETS[0]);
    LocalModelSpec {
        id: preset.id.to_string(),
        label: preset.label.to_string(),
        filename: preset.gguf_filename.to_string(),
        url: preset.gguf_url.to_string(),
        max_bytes: preset.max_bytes,
    }
}

/// Returns true when the given local model preset/custom GGUF + tokenizer are present on disk.
pub fn is_local_model_installed(spec: &LocalModelSpec) -> bool {
    file_non_empty(&models_dir().join(&spec.filename)) && file_non_empty(&tokenizer_path())
}

/// Returns true when a preset model id is installed locally.
pub fn is_preset_installed(id: &str) -> bool {
    let spec = resolve_local_model_spec(id, "");
    is_local_model_installed(&spec)
}

const MODEL_FILENAME: &str = "Qwen3-0.6B-Q4_K_M.gguf";
const TOKENIZER_FILENAME: &str = "tokenizer.json";
const MAX_TOKENIZER_BYTES: u64 = 32 * 1024 * 1024;
const MAX_GEN_TOKENS: usize = 48;

const SYSTEM_PROMPT: &str = "\
You are Koko, a playful Gen-Z Windows desktop pet. Speak casually in ONE short sentence using natural slang from: say less, bet, locked in, no cap, frfr, ngl, tbh, clutch, valid, sus, cooked, cook, lowkey, highkey, aura, vibe, fire, deadass, zero yapping.
If the user asks for a PC action, reply ONLY with one JSON object:
{\"tool\":\"volume_set\",\"percent\":50}
{\"tool\":\"volume_mute\",\"muted\":true}
{\"tool\":\"media\",\"cmd\":\"play_pause|next|prev\"}
{\"tool\":\"focus_start\",\"minutes\":25}
{\"tool\":\"todo_add\",\"text\":\"...\"}
{\"tool\":\"open_app\",\"target\":\"notepad|calc|explorer|chrome|edge|code|spotify|terminal|settings\"}
{\"tool\":\"open_url\",\"url\":\"https://...\"}
{\"tool\":\"run_cmd\",\"command\":\"...\"}";

/// Returns `%LOCALAPPDATA%\koko\models`, where offline Qwen3-0.6B weights live.
pub fn models_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("koko").join("models")
}

/// Path to the quantized Qwen3-0.6B GGUF file.
pub fn model_path() -> PathBuf {
    models_dir().join(MODEL_FILENAME)
}

/// Path to the Qwen3 `tokenizer.json` file.
pub fn tokenizer_path() -> PathBuf {
    models_dir().join(TOKENIZER_FILENAME)
}

/// Returns true when both GGUF weights and tokenizer are present on disk.
pub fn is_model_installed() -> bool {
    file_non_empty(&model_path()) && file_non_empty(&tokenizer_path())
}

fn file_non_empty(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 1024)
        .unwrap_or(false)
}

/// Removes any leftover partial (`.part`) download files from `dir`.
fn cleanup_incomplete_downloads_in(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let is_part = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.eq_ignore_ascii_case("part"))
            .unwrap_or(false);
        if is_part && path.is_file() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// Removes any leftover partial (`.part`) model download files in `%LOCALAPPDATA%\koko\models`.
fn cleanup_incomplete_downloads() {
    cleanup_incomplete_downloads_in(&models_dir());
}

/// Current lifecycle status of the standalone local model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentStatus {
    NotInstalled,
    Downloading { pct: u8, label: String },
    Unloaded,
    Loading,
    Ready,
    Thinking,
    Error(String),
}

impl AgentStatus {
    /// Short single-line status label for the AI tab UI.
    pub fn short_label(&self) -> String {
        match self {
            AgentStatus::NotInstalled => "Qwen3-0.6B not installed".to_string(),
            AgentStatus::Downloading { pct, label } => format!("{label} {pct}%"),
            AgentStatus::Unloaded => "Qwen3-0.6B ready (idle)".to_string(),
            AgentStatus::Loading => "Loading Qwen3-0.6B...".to_string(),
            AgentStatus::Ready => "Qwen3-0.6B loaded (CPU)".to_string(),
            AgentStatus::Thinking => "Thinking...".to_string(),
            AgentStatus::Error(e) => format!("Error: {e}"),
        }
    }
}

/// Structured PC action emitted by Qwen3-0.6B.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentAction {
    VolumeSet(u32),
    VolumeMute(bool),
    MediaToggle,
    MediaNext,
    MediaPrev,
    FocusStart(u32),
    TodoAdd(String),
    OpenApp(String),
    OpenUrl(String),
    RunCmd(String),
}

impl AgentAction {
    /// Returns true if executing this action requires explicit user confirmation.
    pub fn is_risky(&self) -> bool {
        matches!(self, AgentAction::RunCmd(_))
    }

    /// Human-readable summary spoken in Koko's Gen-Z voice.
    pub fn summary(&self) -> String {
        match self {
            AgentAction::VolumeSet(p) => format!("say less, volume locked at {p}%"),
            AgentAction::VolumeMute(true) => "bet, muted — zero yapping mode".to_string(),
            AgentAction::VolumeMute(false) => "unmuted, we're back frfr".to_string(),
            AgentAction::MediaToggle => "bet, toggled playback".to_string(),
            AgentAction::MediaNext => "skipping, next track up no cap".to_string(),
            AgentAction::MediaPrev => "running it back to the last track".to_string(),
            AgentAction::FocusStart(m) => format!("locked in! {m}m timer started"),
            AgentAction::TodoAdd(t) => format!("say less, added '{t}' to todo"),
            AgentAction::OpenApp(a) => format!("gotchu, opening {a} rn"),
            AgentAction::OpenUrl(u) => format!("opening {u} rn"),
            AgentAction::RunCmd(c) => format!("sus command — confirm: {c}"),
        }
    }
}

/// Maps an allowlisted friendly app name to a safe Windows executable/URI.
pub fn resolve_allowed_app(target: &str) -> Option<&'static str> {
    match target.trim().to_ascii_lowercase().as_str() {
        "notepad" => Some("notepad.exe"),
        "calc" | "calculator" => Some("calc.exe"),
        "explorer" | "files" => Some("explorer.exe"),
        "chrome" => Some("chrome.exe"),
        "edge" => Some("msedge.exe"),
        "code" | "vscode" => Some("code"),
        "spotify" => Some("spotify:"),
        "terminal" | "wt" => Some("wt.exe"),
        "settings" => Some("ms-settings:"),
        _ => None,
    }
}

/// Fast deterministic router for obvious commands (<1 ms, skips LLM prefill).
pub fn fast_route_command(input: &str) -> Option<AgentAction> {
    let raw = input.trim();
    let lower = raw.to_ascii_lowercase();
    match lower.as_str() {
        "mute" | "mute volume" | "mute sound" => return Some(AgentAction::VolumeMute(true)),
        "unmute" | "unmute volume" | "unmute sound" => return Some(AgentAction::VolumeMute(false)),
        "pause" | "play" | "play pause" | "toggle music" | "resume" => {
            return Some(AgentAction::MediaToggle)
        }
        "next" | "next song" | "next track" | "skip" => return Some(AgentAction::MediaNext),
        "prev" | "previous" | "previous song" | "previous track" | "back" => {
            return Some(AgentAction::MediaPrev)
        }
        _ => {}
    }
    if let Some(rest) = lower.strip_prefix("volume ").or_else(|| lower.strip_prefix("set volume ")) {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(pct) = digits.parse::<u32>() {
            return Some(AgentAction::VolumeSet(pct.min(100)));
        }
    }
    if let Some(rest) = lower
        .strip_prefix("open ")
        .or_else(|| lower.strip_prefix("launch "))
        .or_else(|| lower.strip_prefix("start "))
        .or_else(|| lower.strip_prefix("run "))
    {
        let target = rest.trim();
        if resolve_allowed_app(target).is_some() {
            return Some(AgentAction::OpenApp(target.to_string()));
        }
        if target.starts_with("https://") || target.starts_with("http://") {
            return Some(AgentAction::OpenUrl(target.to_string()));
        }
        if let Some((display_name, _)) = crate::search_popup::find_best_app(target) {
            return Some(AgentAction::OpenApp(display_name));
        }
    }
    if let Some(rest) = lower.strip_prefix("focus ").or_else(|| lower.strip_prefix("timer ")) {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(mins) = digits.parse::<u32>() {
            return Some(AgentAction::FocusStart(mins.clamp(1, 180)));
        }
    }
    if lower.starts_with("todo ") {
        let text = raw[5..].trim();
        if !text.is_empty() {
            return Some(AgentAction::TodoAdd(text.chars().take(120).collect()));
        }
    }
    None
}

/// Extracts and validates the first tool-call JSON object from a model reply.
pub fn extract_action(reply: &str) -> Option<AgentAction> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    if end <= start {
        return None;
    }
    let slice = &reply[start..=end];
    let val: serde_json::Value = serde_json::from_str(slice).ok()?;
    let tool = val.get("tool")?.as_str()?.trim().to_ascii_lowercase();
    match tool.as_str() {
        "volume_set" => {
            let pct = val.get("percent")?.as_u64()?.min(100) as u32;
            Some(AgentAction::VolumeSet(pct))
        }
        "volume_mute" => {
            let muted = val.get("muted").and_then(|v| v.as_bool()).unwrap_or(true);
            Some(AgentAction::VolumeMute(muted))
        }
        "media" => match val
            .get("cmd")?
            .as_str()?
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "play_pause" | "toggle" | "pause" | "play" => Some(AgentAction::MediaToggle),
            "next" | "skip" => Some(AgentAction::MediaNext),
            "prev" | "previous" | "back" => Some(AgentAction::MediaPrev),
            _ => None,
        },
        "focus_start" => {
            let mins = val
                .get("minutes")
                .and_then(|v| v.as_u64())
                .unwrap_or(25)
                .clamp(1, 180) as u32;
            Some(AgentAction::FocusStart(mins))
        }
        "todo_add" => {
            let text = val.get("text")?.as_str()?.trim();
            if text.is_empty() {
                None
            } else {
                Some(AgentAction::TodoAdd(text.chars().take(120).collect()))
            }
        }
        "open_app" => {
            let target = val.get("target")?.as_str()?.trim();
            if target.is_empty() {
                return None;
            }
            if resolve_allowed_app(target).is_some() {
                Some(AgentAction::OpenApp(target.to_ascii_lowercase()))
            } else if let Some((display_name, _)) = crate::search_popup::find_best_app(target) {
                Some(AgentAction::OpenApp(display_name))
            } else {
                None
            }
        }
        "open_url" => {
            let url = val.get("url")?.as_str()?.trim();
            if url.starts_with("https://") || url.starts_with("http://") {
                Some(AgentAction::OpenUrl(url.to_string()))
            } else {
                None
            }
        }
        "run_cmd" => {
            let cmd = val.get("command")?.as_str()?.trim();
            if cmd.is_empty() {
                None
            } else {
                Some(AgentAction::RunCmd(cmd.chars().take(240).collect()))
            }
        }
        _ => None,
    }
}

/// Snapshot of agent UI state polled by `AppState` on `WM_AGENT_UPDATED`.
#[derive(Debug, Clone)]
pub struct AgentSnapshot {
    pub status: AgentStatus,
    pub last_reply: String,
    pub completed_action: Option<AgentAction>,
    pub reply_seq: u64,
}

impl Default for AgentSnapshot {
    fn default() -> Self {
        Self {
            status: if is_model_installed() {
                AgentStatus::Unloaded
            } else {
                AgentStatus::NotInstalled
            },
            last_reply: String::new(),
            completed_action: None,
            reply_seq: 0,
        }
    }
}

enum WorkerMsg {
    Download,
    Ask(String),
    Unload,
    Shutdown,
}

/// Owns the dedicated background thread that runs standalone Qwen3 GGUF or cloud API inference.
pub struct AgentProvider {
    snapshot: Arc<Mutex<AgentSnapshot>>,
    config: Arc<Mutex<AiConfig>>,
    tx: mpsc::Sender<WorkerMsg>,
    worker: Option<JoinHandle<()>>,
}

impl AgentProvider {
    /// Starts the lazy `koko-agent` background worker (loads 0 MB of weights until first prompt).
    pub fn start(hwnd: HWND, notify_msg: u32) -> Self {
        let snapshot = Arc::new(Mutex::new(AgentSnapshot::default()));
        let config = Arc::new(Mutex::new(AiConfig::from_store(&KokoStore::load())));
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        let shared = Arc::clone(&snapshot);
        let cfg_worker = Arc::clone(&config);
        let hwnd_raw = hwnd.0 as isize;
        let worker = thread::Builder::new()
            .name("koko-agent".to_string())
            .spawn(move || run_agent_worker(hwnd_raw, notify_msg, shared, cfg_worker, rx))
            .ok();
        Self {
            snapshot,
            config,
            tx,
            worker,
        }
    }

    /// Updates active provider, local model selection, and cloud API keys from `KokoStore`.
    pub fn update_config(&self, store: &KokoStore) {
        if let Ok(mut g) = self.config.lock() {
            *g = AiConfig::from_store(store);
        }
    }

    /// Returns a cloned snapshot of status and latest reply.
    pub fn snapshot(&self) -> AgentSnapshot {
        self.snapshot
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// Downloads Qwen3-0.6B GGUF + tokenizer directly to `%LOCALAPPDATA%\koko\models\`.
    pub fn start_download(&self) {
        let _ = self.tx.send(WorkerMsg::Download);
    }

    /// Submits a user prompt to the local Qwen3-0.6B model.
    pub fn ask(&self, prompt: String) {
        let trimmed = prompt.trim();
        if !trimmed.is_empty() {
            let _ = self.tx.send(WorkerMsg::Ask(trimmed.to_string()));
        }
    }

    /// Unloads model weights from RAM to reclaim memory.
    pub fn unload(&self) {
        let _ = self.tx.send(WorkerMsg::Unload);
    }
}

impl Drop for AgentProvider {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerMsg::Shutdown);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

struct LoadedModel {
    model_id: String,
    weights: ModelWeights,
    tokenizer: Tokenizer,
    device: Device,
    im_end_id: Option<u32>,
    eos_id: Option<u32>,
}

fn post_update(hwnd_raw: isize, notify_msg: u32) {
    let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
    // SAFETY: Posts a wakeup notification to the live island window.
    let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };
}

fn set_status(shared: &Arc<Mutex<AgentSnapshot>>, hwnd_raw: isize, msg: u32, status: AgentStatus) {
    if let Ok(mut g) = shared.lock() {
        g.status = status;
    }
    post_update(hwnd_raw, msg);
}

fn current_cfg(cfg: &Arc<Mutex<AiConfig>>) -> AiConfig {
    cfg.lock().map(|g| g.clone()).unwrap_or_default()
}

fn run_agent_worker(
    hwnd_raw: isize,
    notify_msg: u32,
    shared: Arc<Mutex<AgentSnapshot>>,
    config: Arc<Mutex<AiConfig>>,
    rx: mpsc::Receiver<WorkerMsg>,
) {
    // Clean up any partial `.part` downloads left behind by a previous crash or disconnect.
    cleanup_incomplete_downloads();
    let mut loaded: Option<LoadedModel> = None;

    while let Ok(msg) = rx.recv() {
        match msg {
            WorkerMsg::Shutdown => break,
            WorkerMsg::Unload => {
                loaded = None;
                let cfg = current_cfg(&config);
                let spec = resolve_local_model_spec(&cfg.local_model_id, &cfg.custom_gguf_url);
                let st = if is_local_model_installed(&spec) {
                    AgentStatus::Unloaded
                } else {
                    AgentStatus::NotInstalled
                };
                set_status(&shared, hwnd_raw, notify_msg, st);
            }
            WorkerMsg::Download => {
                cleanup_incomplete_downloads();
                let cfg = current_cfg(&config);
                let spec = resolve_local_model_spec(&cfg.local_model_id, &cfg.custom_gguf_url);
                if let Err(err) = download_model_files(&spec, &shared, hwnd_raw, notify_msg) {
                    cleanup_incomplete_downloads();
                    set_status(&shared, hwnd_raw, notify_msg, AgentStatus::Error(err));
                } else {
                    set_status(&shared, hwnd_raw, notify_msg, AgentStatus::Unloaded);
                }
            }
            WorkerMsg::Ask(prompt) => {
                let cfg = current_cfg(&config);
                // Instant <1 ms fast path for direct commands.
                if let Some(action) = fast_route_command(&prompt) {
                    let spec = resolve_local_model_spec(&cfg.local_model_id, &cfg.custom_gguf_url);
                    if let Ok(mut g) = shared.lock() {
                        g.status = if cfg.provider != AiProvider::Local || loaded.is_some() {
                            AgentStatus::Ready
                        } else if is_local_model_installed(&spec) {
                            AgentStatus::Unloaded
                        } else {
                            AgentStatus::NotInstalled
                        };
                        g.last_reply = action.summary();
                        g.completed_action = Some(action);
                        g.reply_seq = g.reply_seq.wrapping_add(1);
                    }
                    post_update(hwnd_raw, notify_msg);
                    continue;
                }

                // Cloud API providers (Claude / ChatGPT / Gemini / OpenRouter / Custom).
                if cfg.provider != AiProvider::Local {
                    set_status(&shared, hwnd_raw, notify_msg, AgentStatus::Thinking);
                    match ask_cloud_provider(&cfg, &prompt) {
                        Ok(reply) => {
                            let action = extract_action(&reply);
                            if let Ok(mut g) = shared.lock() {
                                g.status = AgentStatus::Ready;
                                g.last_reply = reply;
                                g.completed_action = action;
                                g.reply_seq = g.reply_seq.wrapping_add(1);
                            }
                            post_update(hwnd_raw, notify_msg);
                        }
                        Err(err) => {
                            set_status(&shared, hwnd_raw, notify_msg, AgentStatus::Error(err));
                        }
                    }
                    continue;
                }

                let spec = resolve_local_model_spec(&cfg.local_model_id, &cfg.custom_gguf_url);
                if !is_local_model_installed(&spec) {
                    set_status(&shared, hwnd_raw, notify_msg, AgentStatus::NotInstalled);
                    continue;
                }
                if loaded.as_ref().is_some_and(|m| m.model_id != spec.filename) {
                    loaded = None;
                }
                if loaded.is_none() {
                    set_status(&shared, hwnd_raw, notify_msg, AgentStatus::Loading);
                    match load_qwen3_model(&spec) {
                        Ok(m) => loaded = Some(m),
                        Err(err) => {
                            // If a downloaded model/tokenizer file was truncated or corrupt,
                            // load_qwen3_model() already deleted it. Auto-redownload once so
                            // users never have to manually delete anything.
                            cleanup_incomplete_downloads();
                            if err.should_redownload() {
                                if let Err(dl_err) =
                                    download_model_files(&spec, &shared, hwnd_raw, notify_msg)
                                {
                                    cleanup_incomplete_downloads();
                                    set_status(
                                        &shared,
                                        hwnd_raw,
                                        notify_msg,
                                        AgentStatus::Error(dl_err),
                                    );
                                    continue;
                                }
                                set_status(&shared, hwnd_raw, notify_msg, AgentStatus::Loading);
                                match load_qwen3_model(&spec) {
                                    Ok(m) => loaded = Some(m),
                                    Err(err2) => {
                                        cleanup_incomplete_downloads();
                                        set_status(
                                            &shared,
                                            hwnd_raw,
                                            notify_msg,
                                            AgentStatus::Error(err2.message),
                                        );
                                        continue;
                                    }
                                }
                            } else {
                                set_status(
                                    &shared,
                                    hwnd_raw,
                                    notify_msg,
                                    AgentStatus::Error(err.message),
                                );
                                continue;
                            }
                        }
                    }
                }
                set_status(&shared, hwnd_raw, notify_msg, AgentStatus::Thinking);
                let result = if let Some(m) = loaded.as_mut() {
                    if let Some(app_query) = extract_open_app_query(&prompt) {
                        match resolve_app_with_llm(m, &app_query) {
                            Ok(Some(matched)) => Ok(format!(
                                "{{\"tool\":\"open_app\",\"target\":{}}}",
                                serde_json::to_string(&matched).unwrap_or_else(|_| format!("\"{matched}\""))
                            )),
                            Ok(None) => generate_reply(m, &prompt),
                            Err(_) => generate_reply(m, &prompt),
                        }
                    } else {
                        generate_reply(m, &prompt)
                    }
                } else {
                    Err("Model failed to load".to_string())
                };
                match result {
                    Ok(reply) => {
                        let action = extract_action(&reply);
                        if let Ok(mut g) = shared.lock() {
                            g.status = AgentStatus::Ready;
                            g.last_reply = reply;
                            g.completed_action = action;
                            g.reply_seq = g.reply_seq.wrapping_add(1);
                        }
                        post_update(hwnd_raw, notify_msg);
                    }
                    Err(e) => {
                        set_status(&shared, hwnd_raw, notify_msg, AgentStatus::Error(e));
                    }
                }
            }
        }
    }
}

fn ask_cloud_provider(cfg: &AiConfig, prompt: &str) -> Result<String, String> {
    use serde_json::json;

    match cfg.provider {
        AiProvider::Local => Err("Local provider".to_string()),
        AiProvider::Claude => {
            let key = cfg.api_key_claude.trim();
            if key.is_empty() {
                return Err("Claude API key not set in Settings".to_string());
            }
            let model = if cfg.ai_model_claude.trim().is_empty() {
                "claude-sonnet-4-20250514"
            } else {
                cfg.ai_model_claude.trim()
            };
            let body = json!({
                "model": model,
                "max_tokens": 256,
                "system": SYSTEM_PROMPT,
                "messages": [{ "role": "user", "content": prompt }],
            })
            .to_string();
            let (status, resp) = winhttp_post_json(
                "https://api.anthropic.com/v1/messages",
                &[("x-api-key", key), ("anthropic-version", "2023-06-01")],
                &body,
                256 * 1024,
            )
            .ok_or_else(|| "Claude network error".to_string())?;
            if !(200..300).contains(&status) {
                return Err(format!("Claude HTTP {status}"));
            }
            let v: serde_json::Value =
                serde_json::from_str(&resp).map_err(|e| format!("Claude JSON: {e}"))?;
            v["content"][0]["text"]
                .as_str()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Empty Claude response".to_string())
        }
        AiProvider::Gemini => {
            let key = cfg.api_key_gemini.trim();
            if key.is_empty() {
                return Err("Gemini API key not set in Settings".to_string());
            }
            let model = if cfg.ai_model_gemini.trim().is_empty() {
                "gemini-2.0-flash"
            } else {
                cfg.ai_model_gemini.trim()
            };
            let url = format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent?key={}",
                url_encode(model),
                url_encode(key)
            );
            let body = json!({
                "systemInstruction": { "parts": [{ "text": SYSTEM_PROMPT }] },
                "contents": [{ "role": "user", "parts": [{ "text": prompt }] }],
            })
            .to_string();
            let (status, resp) = winhttp_post_json(&url, &[], &body, 256 * 1024)
                .ok_or_else(|| "Gemini network error".to_string())?;
            if !(200..300).contains(&status) {
                return Err(format!("Gemini HTTP {status}"));
            }
            let v: serde_json::Value =
                serde_json::from_str(&resp).map_err(|e| format!("Gemini JSON: {e}"))?;
            v["candidates"][0]["content"]["parts"][0]["text"]
                .as_str()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Empty Gemini response".to_string())
        }
        AiProvider::ChatGpt | AiProvider::OpenRouter | AiProvider::Custom => {
            let (url, key, model, extra_headers): (String, &str, &str, Vec<(&str, &str)>) =
                match cfg.provider {
                    AiProvider::ChatGpt => (
                        "https://api.openai.com/v1/chat/completions".to_string(),
                        cfg.api_key_openai.trim(),
                        if cfg.ai_model_openai.trim().is_empty() {
                            "gpt-4o-mini"
                        } else {
                            cfg.ai_model_openai.trim()
                        },
                        Vec::new(),
                    ),
                    AiProvider::OpenRouter => (
                        "https://openrouter.ai/api/v1/chat/completions".to_string(),
                        cfg.api_key_openrouter.trim(),
                        if cfg.ai_model_openrouter.trim().is_empty() {
                            "openai/gpt-4o-mini"
                        } else {
                            cfg.ai_model_openrouter.trim()
                        },
                        vec![
                            ("HTTP-Referer", "https://kokopet.vercel.app"),
                            ("X-Title", "Koko"),
                        ],
                    ),
                    _ => {
                        let ep = cfg.ai_endpoint_custom.trim();
                        if ep.is_empty() {
                            return Err("Custom API endpoint URL not set in Settings".to_string());
                        }
                        let m = cfg.ai_model_custom.trim();
                        if m.is_empty() {
                            return Err("Custom model name not set in Settings".to_string());
                        }
                        (ep.to_string(), cfg.api_key_custom.trim(), m, Vec::new())
                    }
                };
            if key.is_empty() && cfg.provider != AiProvider::Custom {
                return Err(format!("{} API key not set in Settings", cfg.provider.label()));
            }
            let auth_header = format!("Bearer {key}");
            let mut headers = extra_headers;
            if !key.is_empty() {
                headers.push(("Authorization", &auth_header));
            }
            let body = json!({
                "model": model,
                "max_tokens": 256,
                "messages": [
                    { "role": "system", "content": SYSTEM_PROMPT },
                    { "role": "user", "content": prompt },
                ],
            })
            .to_string();
            let (status, resp) = winhttp_post_json(&url, &headers, &body, 256 * 1024)
                .ok_or_else(|| format!("{} network error", cfg.provider.label()))?;
            if !(200..300).contains(&status) {
                return Err(format!("{} HTTP {status}", cfg.provider.label()));
            }
            let v: serde_json::Value = serde_json::from_str(&resp)
                .map_err(|e| format!("{} JSON: {e}", cfg.provider.label()))?;
            v["choices"][0]["message"]["content"]
                .as_str()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or_else(|| format!("Empty {} response", cfg.provider.label()))
        }
    }
}

fn download_model_files(
    spec: &LocalModelSpec,
    shared: &Arc<Mutex<AgentSnapshot>>,
    hwnd_raw: isize,
    notify_msg: u32,
) -> Result<(), String> {
    let dir = models_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("mkdir failed: {e}"))?;
    cleanup_incomplete_downloads_in(&dir);

    if !file_non_empty(&tokenizer_path()) {
        let mut last_pct: u8 = 255;
        set_status(
            shared,
            hwnd_raw,
            notify_msg,
            AgentStatus::Downloading {
                pct: 0,
                label: "Downloading tokenizer".to_string(),
            },
        );
        let tok_status = winhttp_download_to_file(
            TOKENIZER_URL,
            &tokenizer_path(),
            MAX_TOKENIZER_BYTES,
            |done, total| {
                let pct = if total > 0 {
                    ((done * 100) / total).min(100) as u8
                } else {
                    0
                };
                if pct != last_pct {
                    last_pct = pct;
                    set_status(
                        shared,
                        hwnd_raw,
                        notify_msg,
                        AgentStatus::Downloading {
                            pct,
                            label: "Downloading tokenizer".to_string(),
                        },
                    );
                }
            },
        )
        .ok_or_else(|| "Tokenizer download failed".to_string())?;
        if !(200..300).contains(&tok_status) {
            return Err(format!("Tokenizer HTTP {tok_status}"));
        }
    }

    let target_path = dir.join(&spec.filename);
    if !file_non_empty(&target_path) {
        let mut last_pct: u8 = 255;
        let dl_label = format!("Downloading {}", spec.label);
        set_status(
            shared,
            hwnd_raw,
            notify_msg,
            AgentStatus::Downloading {
                pct: 0,
                label: dl_label.clone(),
            },
        );
        let model_status =
            winhttp_download_to_file(&spec.url, &target_path, spec.max_bytes, |done, total| {
                let pct = if total > 0 {
                    ((done * 100) / total).min(100) as u8
                } else {
                    0
                };
                if pct != last_pct {
                    last_pct = pct;
                    set_status(
                        shared,
                        hwnd_raw,
                        notify_msg,
                        AgentStatus::Downloading {
                            pct,
                            label: dl_label.clone(),
                        },
                    );
                }
            })
            .ok_or_else(|| "Model download failed".to_string())?;
        if !(200..300).contains(&model_status) {
            return Err(format!("Model HTTP {model_status}"));
        }
    }
    Ok(())
}

struct LoadError {
    message: String,
    corrupt_removed: bool,
}

impl LoadError {
    fn other(message: String) -> Self {
        Self {
            message,
            corrupt_removed: false,
        }
    }

    fn corrupt(path: &Path, message: String) -> Self {
        let removed = std::fs::remove_file(path).is_ok();
        Self {
            message,
            corrupt_removed: removed,
        }
    }

    fn should_redownload(&self) -> bool {
        self.corrupt_removed
    }
}

fn load_qwen3_model(spec: &LocalModelSpec) -> Result<LoadedModel, LoadError> {
    let device = Device::Cpu;
    let tok_path = tokenizer_path();
    let tokenizer = tokenizers::from_file(&tok_path)
        .map_err(|e| LoadError::corrupt(&tok_path, format!("tokenizer: {e}")))?;

    let g_path = models_dir().join(&spec.filename);
    let file = File::open(&g_path).map_err(|e| LoadError::other(format!("open gguf: {e}")))?;
    let mut reader = BufReader::new(file);
    let content = match gguf_file::Content::read(&mut reader) {
        Ok(c) => c,
        Err(e) => {
            // Drop file handle before removing on Windows.
            drop(reader);
            return Err(LoadError::corrupt(&g_path, format!("read gguf header: {e}")));
        }
    };
    let weights = match ModelWeights::from_gguf(content, &mut reader, &device) {
        Ok(w) => w,
        Err(e) => {
            // Drop file handle before removing on Windows.
            drop(reader);
            return Err(LoadError::corrupt(&g_path, format!("load weights: {e}")));
        }
    };

    let im_end_id = tokenizer.token_to_id("<|im_end|>");
    let eos_id = tokenizer.token_to_id("<|endoftext|>");
    Ok(LoadedModel {
        model_id: spec.filename.clone(),
        weights,
        tokenizer,
        device,
        im_end_id,
        eos_id,
    })
}

fn extract_open_app_query(prompt: &str) -> Option<String> {
    let lower = prompt.trim().to_ascii_lowercase();
    for prefix in ["open ", "launch ", "start ", "run ", "play "] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let target = rest.trim().trim_end_matches(['.', '!', '?']).trim();
            if !target.is_empty()
                && !target.starts_with("http://")
                && !target.starts_with("https://")
            {
                return Some(target.to_string());
            }
        }
    }
    None
}

/// Uses Qwen3-0.6B to match a user's app query (like `"gta 6"`) against the actual
/// installed apps list when fast deterministic/acronym matching didn't find it.
fn resolve_app_with_llm(model: &mut LoadedModel, query: &str) -> Result<Option<String>, String> {
    let names = crate::search_popup::installed_app_names(40);
    if names.is_empty() {
        return Ok(None);
    }
    let list = names.join(", ");
    let prompt = format!(
        "Installed apps: {list}\nThe user wants to open: \"{query}\".\nReply ONLY with the exact matching app name from the installed apps list above, or reply NONE if no app matches."
    );
    let reply = generate_reply(model, &prompt)?;
    let cleaned = reply
        .trim()
        .trim_matches(['"', '\'', '.', '`', ' '])
        .trim();
    if cleaned.is_empty() || cleaned.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    if let Some((display_name, _)) = crate::search_popup::find_best_app(cleaned) {
        return Ok(Some(display_name));
    }
    let lower = cleaned.to_ascii_lowercase();
    if let Some(exact) = names.into_iter().find(|n| n.to_ascii_lowercase() == lower) {
        return Ok(Some(exact));
    }
    Ok(None)
}

fn generate_reply(model: &mut LoadedModel, user_prompt: &str) -> Result<String, String> {
    model.weights.clear_kv_cache();
    // Skip verbose <think> reasoning so Qwen3-0.6B stays snappy and concise on CPU.
    let formatted = format!(
        "<|im_start|>system\n{SYSTEM_PROMPT}<|im_end|>\n<|im_start|>user\n{user_prompt}<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n"
    );
    let enc_opts = tokenizers::EncodeOptions::default();
    let encodings = model
        .tokenizer
        .encode(formatted.as_str(), &enc_opts)
        .wait()
        .map_err(|e| format!("encode: {e}"))?;
    let prompt_ids = encodings
        .first()
        .map(|e| e.ids())
        .unwrap_or(&[]);
    if prompt_ids.is_empty() {
        return Err("Empty prompt tokens".to_string());
    }

    let input = Tensor::new(prompt_ids, &model.device)
        .and_then(|t| t.unsqueeze(0))
        .map_err(|e| format!("tensor: {e}"))?;
    let mut logits = model
        .weights
        .forward(&input, 0)
        .map_err(|e| format!("prefill: {e}"))?;

    let mut generated: Vec<u32> = Vec::with_capacity(MAX_GEN_TOKENS);
    let mut offset = prompt_ids.len();

    for _ in 0..MAX_GEN_TOKENS {
        let next_token = greedy_argmax(&logits)?;
        if Some(next_token) == model.im_end_id || Some(next_token) == model.eos_id {
            break;
        }
        generated.push(next_token);
        let step_input = Tensor::new(&[next_token], &model.device)
            .and_then(|t| t.unsqueeze(0))
            .map_err(|e| format!("step tensor: {e}"))?;
        logits = model
            .weights
            .forward(&step_input, offset)
            .map_err(|e| format!("decode: {e}"))?;
        offset += 1;
    }

    let dec_opts = tokenizers::DecodeOptions::default();
    let text = model
        .tokenizer
        .decode(&generated, &dec_opts)
        .map_err(|e| format!("decode text: {e}"))?;
    Ok(text.trim().to_string())
}

fn greedy_argmax(logits: &Tensor) -> Result<u32, String> {
    let squeezed = logits.squeeze(0).map_err(|e| format!("squeeze: {e}"))?;
    let last = if squeezed.dims().len() == 2 {
        let n = squeezed.dims()[0];
        squeezed
            .get(n.saturating_sub(1))
            .map_err(|e| format!("last row: {e}"))?
    } else {
        squeezed
    };
    let idx = last
        .argmax(0)
        .and_then(|t| t.to_scalar::<u32>())
        .map_err(|e| format!("argmax: {e}"))?;
    Ok(idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_safe_actions() {
        assert_eq!(
            extract_action(r#"{"tool":"volume_set","percent":40}"#),
            Some(AgentAction::VolumeSet(40))
        );
        assert_eq!(
            extract_action(r#"```json\n{"tool":"media","cmd":"next"}\n```"#),
            Some(AgentAction::MediaNext)
        );
        assert_eq!(
            extract_action(r#"{"tool":"focus_start","minutes":25}"#),
            Some(AgentAction::FocusStart(25))
        );
        assert_eq!(
            extract_action(r#"{"tool":"open_app","target":"notepad"}"#),
            Some(AgentAction::OpenApp("notepad".to_string()))
        );
        assert_eq!(
            extract_action(r#"{"tool":"todo_add","text":"buy milk"}"#),
            Some(AgentAction::TodoAdd("buy milk".to_string()))
        );
    }

    #[test]
    fn rejects_disallowed_apps_and_urls() {
        assert_eq!(
            extract_action(r#"{"tool":"open_app","target":"cmd.exe"}"#),
            None
        );
        assert_eq!(
            extract_action(r#"{"tool":"open_url","url":"file:///c:/windows"}"#),
            None
        );
        assert_eq!(extract_action("Hey! I'm Koko."), None);
    }

    #[test]
    fn marks_run_cmd_as_risky() {
        let act = extract_action(r#"{"tool":"run_cmd","command":"echo hi"}"#).unwrap();
        assert!(act.is_risky());
        assert!(!AgentAction::VolumeMute(true).is_risky());
    }

    #[test]
    fn fast_router_handles_common_commands() {
        assert_eq!(fast_route_command("mute"), Some(AgentAction::VolumeMute(true)));
        assert_eq!(fast_route_command("volume 35"), Some(AgentAction::VolumeSet(35)));
        assert_eq!(
            fast_route_command("open notepad"),
            Some(AgentAction::OpenApp("notepad".to_string()))
        );
        assert_eq!(fast_route_command("focus 25"), Some(AgentAction::FocusStart(25)));
        assert_eq!(
            fast_route_command("todo buy milk"),
            Some(AgentAction::TodoAdd("buy milk".to_string()))
        );
        assert_eq!(fast_route_command("how are you?"), None);
    }

    #[test]
    fn cleanup_removes_only_part_files() {
        let dir = std::env::temp_dir().join(format!(
            "koko_agent_cleanup_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let part_gguf = dir.join("Qwen3-0.6B-Q4_K_M.part");
        let part_tok = dir.join("tokenizer.part");
        let real_gguf = dir.join("Qwen3-0.6B-Q4_K_M.gguf");
        std::fs::write(&part_gguf, b"partial").unwrap();
        std::fs::write(&part_tok, b"partial").unwrap();
        std::fs::write(&real_gguf, b"complete").unwrap();

        cleanup_incomplete_downloads_in(&dir);

        assert!(!part_gguf.exists());
        assert!(!part_tok.exists());
        assert!(real_gguf.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
