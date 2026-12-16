<div align="center">

# Koko

**A featherweight (~550 KB) Windows 11 Dynamic Island with a reactive animated pet, live synced lyrics, sound-reactive ambient light, system telemetry, AI usage & screen time, weather, notifications, clipboard history, and productivity tools.**

Built in pure Rust with Direct2D & DirectComposition — no Electron, no WebView2, no runtime bloat.

![Koko Collapsed Island](docs/assets/island-collapsed.png)

</div>

---

## Screenshots

| Home & Media | Real-Time Stats (Dynamic Sizing) |
| :---: | :---: |
| ![Koko Home & Media](docs/assets/island-home.png) | ![Koko Stats](docs/assets/island-stats.png) |

| Weather (`wttr.in`) | AI Model Usage & Screen Time |
| :---: | :---: |
| ![Koko Weather](docs/assets/island-weather.png) | ![Koko AI Usage](docs/assets/island-ai.png) |

| Focus Mode & Guided Breathing |
| :---: |
| ![Koko Focus Mode](docs/assets/island-focus.png) |

---

## Features

### Expressive Animated Pet
- **Contextual Moods:** Reacts automatically to your activity and environment:
  - **Working (`Focused`):** Stays attentive alongside you when actively typing or moving the mouse.
  - **Bored (`Bored`):** After idle inactivity, entertains itself with winks, looking around, playful hops, and occasional desktop cursor-peeking.
  - **Sleepy (`Sleepy`):** Yawns and drifts off with rising `z Z` animations when you step away (`GetLastInputInfo`).
  - **Song Moods:** Analyzes track title and lyrics to reflect **Happy** (`^ ^`), **Sad** (puppy brows + tear shimmer), or **Excited** expressions.
  - **Malfunction (`Angry`):** Furrowed brows and micro-shake on network/fetch failures (pet Koko to cheer it back up!).
- **Interactive:** Hover to make Koko track your cursor; click Koko's face to pet it.

### Music, Synced Lyrics & Sound-Reactive Ambient Light
- **Windows Media (SMTC):** Event-driven integration with Spotify, browsers (YouTube / YouTube Music), Apple Music, VLC, and any SMTC-compatible player—showing track title, artist, animated equalizer bars, timeline progress, and `|<` / `▶ ⏸` / `>|` controls.
- **Synced Lyrics (`LRCLIB`):** Automatically fetches timestamped `.lrc` lyrics over WinHTTP and syncs line-by-line with playback in both collapsed and expanded views (with in-memory caching and fallback search).
- **Ambient Light (ON/OFF):** Samples real-time Windows Core Audio output (`IAudioMeterInformation`) to pulse a dual-tone color-shifting ambient glow around the island with every beat and volume swell. Toggleable from the top-right header or context menu.

### Real-Time Telemetry (`Stats` Tab & Pill HUD)
- Monitor **FPS** (DWM composition rate vs monitor Hz), **CPU %** (`GetSystemTimes`), **GPU 3D %** (PDH), **RAM % / GB** (`GlobalMemoryStatusEx`), and **Disk % / Free GB** (PDH + `GetDiskFreeSpaceExW`).
- **Dynamic Sizing:** Enable any subset of metrics (`FPS`, `CPU`, `GPU`, `RAM`, `Disk`) and both the **collapsed pill width** and **expanded card layout** resize automatically to match only the metrics you enabled.

### Weather (`Weather` Tab)
- Powered by [`wttr.in`](https://wttr.in) over WinHTTP—displays current temperature, condition, **Feels Like**, **Humidity %**, and **Wind Speed (km/h)**.
- Auto-detects location or lets you set any custom city inline, plus an optional **In Pill** display toggle.

### AI Model Usage & Screen Time (`AI` Tab)
- **AI Apps & Usage %:** Detects active & installed AI tools including **Antigravity**, **Codex**, **OpenCode**, **Claude**, **Cursor**, **Windsurf**, **Ollama**, **LM Studio**, **ChatGPT**, **Gemini**, **Aider**, and **Copilot** with live running status indicators.
  - Reads Codex CLI's local `rate_limits.primary.used_percent` from `~/.codex/sessions` when available, and tracks active daily budget usage (`1h` / `2h` / `4h`) for AI tools.
- **App Screen Time:** Tracks daily foreground screen time per application locally (resets daily, stores executable names only—never window titles).

### Notifications, Clipboard & Productivity
- **Windows Notifications (`Notif` Tab):** Mirrors Action Center toast notifications via `UserNotificationListener`, pops a 5-second collapsed toast banner when new alerts arrive, and supports individual dismissal or `Clear All`.
- **Clipboard History (`Clip` Tab):** Event-driven `WM_CLIPBOARDUPDATE` listener storing recent Unicode text snippets in memory—tap any clip to copy it back immediately.
- **Focus Mode & Guided Breathing (`Focus` Tab):** `15m` / `25m` / `45m` (`±5m`) Pomodoro timer with a collapsed pill countdown and completion chime, plus a 60-second **Inhale / Hold / Exhale** breathing ring.
- **To-Do List (`To-Do` Tab):** Inline keyboard typing (`+ Add task` + `Enter`), 1-click quick presets (`Deep work`, `Hydrate`, `Review PR`, `Stretch`), completion checkboxes, and pagination.
- **Calendar (`Cal` Tab):** Interactive monthly calendar grid with today/selection highlights, event dot indicators, and custom per-day notes.
- **Favorite & Recent Apps (`Apps` Tab):** 1-click app launcher with pinned favorites and opt-in foreground recent-app capture.

### Window Ergonomics & Controls
- **Collapsed Modes:** Switch between **Standard**, **Eyes Only** (minimal pet-only pill), and **Thin Top Bar** (hides as a sleek `7` DIP top bar and smoothly pops out when your cursor comes close).
- **Movable + Lock + Reorient:** Drag the island anywhere across monitors (`%LOCALAPPDATA%\Koko\state.txt`), toggle **Lock Position** (padlock button) to prevent accidental drags, or click **Reorient** (target button) to snap straight back to top-center.
- **Auto-Collapse:** Clicking anywhere outside the expanded island minimizes it automatically.
- **Click-Through:** Uses `SetWindowRgn` so transparent areas outside the pill never block clicks to apps underneath.

---

## Architecture & Tech Stack

| Component | Implementation |
| :--- | :--- |
| **Language** | Rust (2021 edition) |
| **Rendering** | Direct3D 11, Direct2D 1.1, DirectWrite, DXGI Flip-Sequential SwapChain, DirectComposition |
| **Media & Notifications** | WinRT `GlobalSystemMediaTransportControlsSessionManager` & `UserNotificationListener` |
| **Audio & Telemetry** | Core Audio `IAudioMeterInformation`, PDH counters, `DwmGetCompositionTimingInfo`, `GetSystemTimes` |
| **Network** | Native Windows `WinHTTP` (`lrclib.net` & `wttr.in`) — zero TLS/async runtime dependencies |
| **Persistence & Logs** | Local state in `%LOCALAPPDATA%\Koko\state.txt`; optional 64-line ring log via `--log` |

### Project Layout
```text
src/
├── main.rs                    # Entry point, single-instance guard, DPI & priority setup
├── app/mod.rs                 # State coordinator, springs, focus/breathe timers, contextual moods
├── pet/mod.rs                 # Procedural eye geometry, blink/gaze/antic state machine
├── ui/mod.rs                  # 10-tab layout geometry, dynamic stat cards, hit-testing
├── render/mod.rs              # Direct2D + DirectComposition renderer & ambient bloom
├── platform/mod.rs            # Win32 window, drag/lock/reorient, proximity peek, clipboard, tray
├── settings/mod.rs            # Persistent store (state.txt) & ring logger
└── providers/
    ├── audio.rs               # Core Audio peak meter for reactive ambient light
    ├── clipboard.rs           # Win32 clipboard text listener & writer
    ├── lyrics.rs              # LRCLIB fetcher, LRC parser, sentiment classifier
    ├── metrics.rs             # Real-time FPS, CPU, GPU, RAM, Disk collector
    ├── net.rs                 # Shared WinHTTP HTTPS client & JSON helpers
    ├── notifications.rs       # Windows Action Center toast listener
    ├── screentime.rs          # Screen time, running AI apps & Codex rate-limit reader
    └── weather.rs             # wttr.in live weather fetcher
```

---

## Building & Running

### Prerequisites
- **Windows 10 / 11** (x64 or ARM64)
- **Rust toolchain** (`x86_64-pc-windows-msvc` or `aarch64-pc-windows-msvc`)

### Commands
```powershell
# Run in debug mode
cargo run

# Build optimized release binary (~550 KB, static CRT)
cargo build --release

# Run release binary
.\target\release\koko.exe

# Run with diagnostic ring-buffer logging (%LOCALAPPDATA%\Koko\koko.log)
.\target\release\koko.exe --log

# Run unit tests
cargo test
```

---

## Privacy

- **Zero telemetry or analytics.**
- **Logging is disabled by default** (enabled only when launched with `--log`).
- **Lyrics (`LRCLIB`):** Sends only track title, artist, album, and duration; lyric text is never logged.
- **Weather (`wttr.in`):** Toggleable (`Live: ON/OFF`); weather responses are never logged.
- **Screen Time & Recent Apps:** Stores executable names/paths locally only; window titles are never stored.
- **Notifications & Clipboard:** Held in memory only and never written to disk.

See [docs/PRIVACY.md](docs/PRIVACY.md) for full details.

---

## License

[MIT](Cargo.toml)
