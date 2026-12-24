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

use super::net::winhttp_download_to_file;

/// Public Hugging Face URLs for the quantized Qwen3-0.6B GGUF weights and tokenizer.
pub const MODEL_GGUF_URL: &str =
    "https://huggingface.co/unsloth/Qwen3-0.6B-GGUF/resolve/main/Qwen3-0.6B-Q4_K_M.gguf";
pub const TOKENIZER_URL: &str =
    "https://huggingface.co/Qwen/Qwen3-0.6B/resolve/main/tokenizer.json";

const MODEL_FILENAME: &str = "Qwen3-0.6B-Q4_K_M.gguf";
const TOKENIZER_FILENAME: &str = "tokenizer.json";
const MAX_MODEL_BYTES: u64 = 900 * 1024 * 1024;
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
    if let Some(rest) = lower.strip_prefix("open ").or_else(|| lower.strip_prefix("launch ")) {
        let target = rest.trim();
        if resolve_allowed_app(target).is_some() {
            return Some(AgentAction::OpenApp(target.to_string()));
        }
        if target.starts_with("https://") || target.starts_with("http://") {
            return Some(AgentAction::OpenUrl(target.to_string()));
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
            let target = val.get("target")?.as_str()?.trim().to_ascii_lowercase();
            resolve_allowed_app(&target)?;
            Some(AgentAction::OpenApp(target))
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

/// Owns the dedicated background thread that runs standalone Qwen3-0.6B inference.
pub struct AgentProvider {
    snapshot: Arc<Mutex<AgentSnapshot>>,
    tx: mpsc::Sender<WorkerMsg>,
    worker: Option<JoinHandle<()>>,
}

impl AgentProvider {
    /// Starts the lazy `koko-agent` background worker (loads 0 MB of weights until first prompt).
    pub fn start(hwnd: HWND, notify_msg: u32) -> Self {
        let snapshot = Arc::new(Mutex::new(AgentSnapshot::default()));
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        let shared = Arc::clone(&snapshot);
        let hwnd_raw = hwnd.0 as isize;
        let worker = thread::Builder::new()
            .name("koko-agent".to_string())
            .spawn(move || run_agent_worker(hwnd_raw, notify_msg, shared, rx))
            .ok();
        Self {
            snapshot,
            tx,
            worker,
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

fn run_agent_worker(
    hwnd_raw: isize,
    notify_msg: u32,
    shared: Arc<Mutex<AgentSnapshot>>,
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
                let st = if is_model_installed() {
                    AgentStatus::Unloaded
                } else {
                    AgentStatus::NotInstalled
                };
                set_status(&shared, hwnd_raw, notify_msg, st);
            }
            WorkerMsg::Download => {
                cleanup_incomplete_downloads();
                if let Err(err) = download_model_files(&shared, hwnd_raw, notify_msg) {
                    cleanup_incomplete_downloads();
                    set_status(&shared, hwnd_raw, notify_msg, AgentStatus::Error(err));
                } else {
                    set_status(&shared, hwnd_raw, notify_msg, AgentStatus::Unloaded);
                }
            }
            WorkerMsg::Ask(prompt) => {
                // Instant <1 ms fast path for direct commands.
                if let Some(action) = fast_route_command(&prompt) {
                    if let Ok(mut g) = shared.lock() {
                        g.status = if loaded.is_some() {
                            AgentStatus::Ready
                        } else if is_model_installed() {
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
                if !is_model_installed() {
                    set_status(&shared, hwnd_raw, notify_msg, AgentStatus::NotInstalled);
                    continue;
                }
                if loaded.is_none() {
                    set_status(&shared, hwnd_raw, notify_msg, AgentStatus::Loading);
                    match load_qwen3_model() {
                        Ok(m) => loaded = Some(m),
                        Err(err) => {
                            // If a downloaded model/tokenizer file was truncated or corrupt,
                            // load_qwen3_model() already deleted it. Auto-redownload once so
                            // users never have to manually delete anything.
                            cleanup_incomplete_downloads();
                            if err.should_redownload() {
                                if let Err(dl_err) =
                                    download_model_files(&shared, hwnd_raw, notify_msg)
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
                                match load_qwen3_model() {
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
                    generate_reply(m, &prompt)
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

fn download_model_files(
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

    if !file_non_empty(&model_path()) {
        let mut last_pct: u8 = 255;
        set_status(
            shared,
            hwnd_raw,
            notify_msg,
            AgentStatus::Downloading {
                pct: 0,
                label: "Downloading 0.6B".to_string(),
            },
        );
        let model_status = winhttp_download_to_file(
            MODEL_GGUF_URL,
            &model_path(),
            MAX_MODEL_BYTES,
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
                            label: "Downloading 0.6B".to_string(),
                        },
                    );
                }
            },
        )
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

fn load_qwen3_model() -> Result<LoadedModel, LoadError> {
    let device = Device::Cpu;
    let tok_path = tokenizer_path();
    let tokenizer = tokenizers::from_file(&tok_path)
        .map_err(|e| LoadError::corrupt(&tok_path, format!("tokenizer: {e}")))?;

    let g_path = model_path();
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
        weights,
        tokenizer,
        device,
        im_end_id,
        eos_id,
    })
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
