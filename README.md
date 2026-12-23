<div align="center">

<img src="docs/assets/koko-logo.png" alt="Koko Logo" width="112" />

# Koko `v0.2.0`

**A featherweight Windows 11 Dynamic Island with an expressive animated pet (`Classic`, `Cat`, `Doggu`, `Hamster`, `Cyber`, `Ghost`), 7 jewel-dark themes, File Converter & PDF Merger, Spotlight-style Quick Search, synced lyrics, Bento telemetry, Alt+R Game Mode HUD, 7-day categorized clipboard, and ultra-low RAM (< 30–50 MB).**

Built in pure Rust with Direct2D & DirectComposition — single standalone `.exe`, zero Electron, zero WebView2, zero runtime bloat.

[![Release Koko](https://github.com/Ankit-Mahadani/koko/actions/workflows/release.yml/badge.svg)](https://github.com/Ankit-Mahadani/koko/actions/workflows/release.yml)
[![Latest Release](https://img.shields.io/github/v/release/Ankit-Mahadani/koko?label=download&color=22c55e)](https://github.com/Ankit-Mahadani/koko/releases/latest)
![Version](https://img.shields.io/badge/version-v0.2.0-ff4d6d)
![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011-0078D4)
![License](https://img.shields.io/badge/license-MIT-blue)

<br />

![Koko Collapsed Island](docs/assets/island-collapsed.png)

</div>

---

## What's New in `v0.2.0`

- **New Pet Skins (`Doggu` & `Hamster`):** Added glowing neon **Doggu** (floppy ears, Bezier curves, glowing nose & `ω` smile) and the chubby pear-shaped meme **Hamster** skin — with left/right arrow pickers in Settings.
- **File Converter & PDF Merger:** Upload or drop any file (images, videos, audio, PDFs) via Settings or the island's **Shelf → `Convert`** button. Smart target format suggestions (`PNG → JPG/JPEG/WEBP/BMP/ICO/PDF`, `MP4 → MOV/MPG/MKV/AVI/WEBM/GIF/MP3`, multi-image → **Merge to PDF**, multi-PDF → **Merge PDFs**), saving anywhere with native Win32 dialogs.
- **Spotlight-Style Quick Search Popup:** Click the magnifying-glass button in the island's top horizontal bar to open a compact, theme-matched floating search bar with **real app logo icons**, smart prefix ranking, and instant launch (`Enter` / click / `Esc`).
- **Bento UI & Jewel Themes Overhaul:** Upgraded **Stats** with glowing circular radial gauges & segmented vertical capsule meters, **Weather** with a twilight-to-golden-horizon sun arc card, **Shelf** with color-coded Bento extension badges (`AVIF`, `PNG`, `MP4`, `PDF`, etc.), and deepened all **7 themes** (`Obsidian`, `Frosted`, `Neon`, `Rose`, `Glassmorphism`, `Violet`, `Emerald`) with smooth multi-stop gradients.
- **`Alt+R` Style Game Mode HUD:** Minimal top-right strip (`FPS | GPU | CPU | LAT`) with zero Koko mascot distraction during gameplay.
- **7-Day Categorized Clipboard History:** Auto-tags copies as **`TXT`**, **`URL`**, or **`IMG`** and persists up to 200 items for 7 days.
- **Dedicated Settings Window Polish:** Monochrome dark wavy wallpaper, no duplicate Home rows, complete island customization (`Ambient Light`, `Live Weather`, `Recent Apps`, `Daily AI Budget`), and a redesigned red glassmorphism **Done Dana Done!** sign-in page.
- **120 Hz Fast Smooth Animations & Low-RAM (< 30–50 MB):** Tuned critically-damped springs at `8 ms` (`120 Hz`), fixed invisible ghost sub-tab hitboxes, silenced Talk Off (`hus` + TTS), and kept Kokoro 82M strictly opt-in (`KOKO_USE_KOKORO_82M=1`) so Koko stays featherweight.

---

## Install & Auto-Updates

1. Download **`koko.exe`** from [**Latest GitHub Release**](https://github.com/Ankit-Mahadani/koko/releases/latest) and run it — it opens the **Koko Setup Wizard** (Terms & License Agreement, custom install directory picker, Desktop/Start Menu shortcuts, Windows startup option, and Installed Apps uninstaller).
2. All preferences, window position, screen time, File Shelf pins, To-Dos, Calendar notes, and Focus streaks save automatically to **`%LOCALAPPDATA%\Koko\state.txt`** on each respective PC.
3. Every push to `main` automatically builds and publishes a signed SHA-256 release via GitHub Actions. Running `koko.exe` checks for new releases on startup and every 90 seconds — when a newer build is live, Koko presents a **Mandatory Update** prompt with **1-click SHA-256 verified self-update & relaunch**.

---

## Screenshots

| Home, Media & Synced Lyrics | Real-Time Telemetry (`Stats` & Net Speed) |
| :---: | :---: |
| ![Koko Home & Media](docs/assets/island-home.png) | ![Koko Stats](docs/assets/island-stats.png) |

| Live Weather (`wttr.in`) | Focus Timer, Breathing & Productivity |
| :---: | :---: |
| ![Koko Weather](docs/assets/island-weather.png) | ![Koko Focus Mode](docs/assets/island-focus.png) |

| AI Model Usage % & Live Status | Screen Time (`Today` / `1W` / `1M` / `All`) |
| :---: | :---: |
| ![Koko AI Usage](docs/assets/island-ai.png) | ![Koko Screen Time](docs/assets/island-screentime.png) |

| Dock (`Apps`, `File Shelf`, `Clipboard`) | Dev Companion (Git & Localhost Radar) |
| :---: | :---: |
| ![Koko Dock](docs/assets/island-dock.png) | ![Koko Dev Companion](docs/assets/island-dev.png) |

| Dedicated Settings & File Converter |
| :---: |
| ![Koko Settings](docs/assets/settings-window.png) |

---

## What's Inside

### 1. Expressive Animated Pet, Skins & Interactive Audio
- **6 Pet Skins & 7 Glass Themes:** Switch live between **Classic**, **Cat**, **Doggu**, **Hamster**, **Cyber**, and **Ghost** skins and **Obsidian**, **Frosted**, **Neon**, **Rose**, **Glassmorphism**, **Violet**, and **Emerald** themes (with `<` / `>` arrow pickers in Settings).
- **Contextual Moods:** Reacts automatically to your activity — **Focused** while typing, **Bored** with winks, hops, and desktop cursor-peeking when idle, **Sleepy** (`z Z`) when away, **Scared** (`"hus hus huss!!"`) when startled awake, **Angry** on network/system alerts, and **Roblox Eyes** whenever `"huss huss huss"` audio/video plays.
- **Song Sentiment:** Reads live track titles and lyrics to mirror **Happy**, **Sad**, or **Excited** expressions.
- **Gen-Z Voice, TTS & Situational SFX:** Speaks non-repeating contextual Gen-Z lines via Windows SAPI TTS alongside low-volume, `<= 5s` situational sound effects gated by smart cooldowns (suppressed automatically during sleep or active music playback).
- **Mini-Game & Care (`Play` & `Feed`):** Play **Star Catcher** right inside the Home card and feed Koko **Coffee / Ramen / Matcha** to recharge pet energy (`Pet Energy` bar + high score saved locally).

### 2. Music, Synced Lyrics & Ambient Light
- **Windows SMTC Media:** Works with Spotify, YouTube / YouTube Music, browsers, Apple Music, VLC, and any SMTC player — showing track metadata, animated equalizer bars, seek progress, master volume wheel scroll + OSD, output device cycling, and playback controls.
- **Synced Lyrics (`LRCLIB`):** Automatically fetches timestamped `.lrc` lyrics over WinHTTP and highlights the active line in both collapsed and expanded views.
- **Sound-Reactive Ambient Light:** Samples Core Audio peaks (`IAudioMeterInformation`) to pulse a color-shifting border halo around the island (toggleable from the top header or tray menu).

### 3. Organized 6-Tab Workspace
Koko groups every tool cleanly into 6 top-level tabs with segmented sub-views:

- **`Home`** — First-time interactive name intro, Pet care, Skins & Themes, Media/Lyrics player, Star Catcher mini-game, quick Focus/Breathe launch.
- **`System`** (`Stats` · `Weather` · `Notif`)
  - **Stats & Net:** Real-time **FPS**, **CPU %**, **GPU 3D %**, **RAM % / GB**, **Disk % / Free GB**, and **Network `↓/↑` speed** (`WiFi/Eth`), plus dynamic pill resizing and CPU/RAM/Battery alerts.
  - **Privacy Guard:** Live **MIC / CAM** hardware indicator badge when another app uses your camera or microphone.
  - **Weather (`wttr.in`):** Current temp, condition, **Feels Like**, **Humidity %**, **Wind**, inline custom city search, and optional **In Pill** display.
  - **Notifications:** Mirrors Windows Action Center toasts with 5-second collapsed popups and individual/bulk dismissal.
- **`Focus`** (`Timer` · `To-Do` · `Calendar`)
  - **Focus & Breathe:** `15m` / `25m` / `45m` (`±5m`) Pomodoro timer with streak tracking + 60-second **Inhale / Hold / Exhale** guided breathing ring.
  - **To-Do & Calendar:** Inline keyboard task entry, 1-click presets, checkboxes, and an interactive monthly calendar with per-day notes.
- **`AI`** (`AI Usage %` · `Screen Time`)
  - **AI Tools & Quota:** Detects **Antigravity**, **Codex**, **OpenCode**, **Claude**, **Cursor**, **Windsurf**, **Ollama**, **LM Studio**, **ChatGPT**, **Gemini**, **Aider**, and **Copilot**, reads local `~/.codex/sessions` primary usage %, tracks daily AI streaks, and paces usage against `1h / 2h / 4h` budgets.
  - **Screen Time Ranges:** Aggregates per-app active time across **Today**, **1W (7 days)**, **1M (30 days)**, and **All (Overall)** locally per PC.
- **`Dock`** (`Apps` · `File Shelf` · `Clipboard`)
  - **Favorite & Recent Apps:** 1-click launcher with custom favorites and opt-in foreground recent-app tracking.
  - **Drag-and-Drop File Shelf:** Drop files or folders directly onto Koko to pin them locally across restarts (clicking outside on `File Shelf` stays open so you can grab files freely).
  - **Clipboard History:** Instant `WM_CLIPBOARDUPDATE` listener with color-coded **`TXT` / `URL` / `IMG`** badges and **7-day local persistence** (up to 200 items) for 1-click re-copy.
- **`Dev`**
  - **Git & Build Watcher:** Monitors a local repository (or drop any `.git` folder onto Koko!) for branch name, dirty file count, and active `cargo` / `rustc` / `npm` / `vite` / `python` builds with completion reactions.
  - **Localhost Dev Radar:** Scans listening local dev ports (`8000`–`5173`, etc.) so you can open running web apps in your browser with one click.

### 4. Ergonomics & Release Automation
- **Collapsed Modes:** Cycle **Standard**, **Eyes Only**, or **Thin Top Bar** (hides as a sleek top bar and expands smoothly on cursor proximity).
- **Movable, Lock & Reorient:** Drag anywhere across multi-monitor setups, toggle **Lock Position**, or click **Reorient** to snap back to top-center.
- **Click-Through & Startup:** Transparent outer pixels never intercept clicks (`SetWindowRgn`); optional **Run at Startup** toggle in the system tray menu alongside **Check for Updates**.

---

## Architecture & Tech Stack

| Component | Implementation |
| :--- | :--- |
| **Language** | Rust (2021 edition, static Windows target) |
| **Rendering** | Direct3D 11, Direct2D 1.1, DirectWrite, DXGI Flip-Sequential SwapChain, DirectComposition |
| **Media & Notifications** | WinRT `GlobalSystemMediaTransportControlsSessionManager` & `UserNotificationListener` |
| **Audio, Voice & SFX** | Core Audio `IAudioMeterInformation`, Windows SAPI `ISpVoice`, embedded PCM WAVs via `PlaySoundW` |
| **Telemetry & Privacy** | PDH GPU/Disk counters, `GetSystemTimes`, `GetIfTable2`, `DwmGetCompositionTimingInfo`, `ConsentStore` mic/cam |
| **Network & Updates** | Native Windows `WinHTTP` (`lrclib.net`, `wttr.in`, GitHub Releases + SHA-256 self-updater) |
| **Local Storage** | Atomic per-PC store in `%LOCALAPPDATA%\Koko\state.txt`; optional 64-line ring log via `--log` |

### Project Layout
```text
.github/workflows/release.yml   # Automated Windows test, release build & GitHub Release publisher
build.rs                        # Stamps compile-time KOKO_BUILD_REV & KOKO_GIT_SHA
assets/                         # Embedded SFX, settings wallpaper & login meme assets
src/
├── main.rs                     # Entry point, single-instance guard, DPI & priority setup
├── search_popup.rs             # Standalone theme-matched Spotlight-style Quick Search popup
├── settings_window.rs          # Dedicated Settings & File Converter Win32 + Direct2D window
├── providers/converter.rs      # Smart file format suggestions, ffmpeg/Pillow conversion & PDF merge
├── app/mod.rs                  # State coordinator, 120 Hz springs, focus/breathe timers, SFX cooldowns
├── pet/mod.rs                  # Procedural eye geometry, skins, blink/gaze/Roblox state, Gen-Z dialogue
├── ui/mod.rs                   # Tab layout geometry, sub-views, dynamic cards, hit-testing
├── render/mod.rs               # Direct2D + DirectComposition Bento renderer, gauges & Alt+R game HUD
├── platform/mod.rs             # Win32 window, drag/lock/reorient, proximity peek, clipboard, tray menu
├── settings/mod.rs             # Atomic per-PC store (state.txt) & ring logger
└── providers/
    ├── audio.rs                # Core Audio peak meter & output device control
    ├── clipboard.rs            # Win32 clipboard text listener & writer
    ├── dev.rs                  # Local Git status, build watcher & localhost port radar
    ├── lyrics.rs               # LRCLIB fetcher, LRC parser, sentiment classifier
    ├── metrics.rs              # Real-time FPS, CPU, GPU, RAM, Disk & Net speed collector
    ├── net.rs                  # Shared WinHTTP HTTPS client (JSON + streaming binary download)
    ├── notifications.rs        # Windows Action Center toast listener
    ├── privacy.rs              # Active mic/cam detector & Windows Startup registry toggle
    ├── screentime.rs           # Multi-range screen time, running AI apps & Codex rate-limit reader
    ├── updater.rs              # GitHub manifest checker, SHA-256 verifier & self-replacing updater
    ├── voice.rs                # SAPI TTS worker & embedded PlaySoundW SFX player
    └── weather.rs              # wttr.in live weather fetcher
```

---

## Building from Source

```powershell
# Run unit tests
cargo test

# Build optimized standalone release binary (~1.23 MB)
cargo build --release

# Launch release binary
.\target\release\koko.exe

# Optional diagnostic logging (%LOCALAPPDATA%\Koko\koko.log)
.\target\release\koko.exe --log
```

---

## Privacy

- **Zero telemetry or analytics.**
- **Local per-PC storage:** All settings, screen time, AI usage, To-Dos, Calendar notes, and File Shelf pins stay strictly on your machine in `%LOCALAPPDATA%\Koko\state.txt`.
- **Notifications & Clipboard history** remain in memory only and are never written to disk or logs.

See [docs/PRIVACY.md](docs/PRIVACY.md) for full details.

---

## Code Signing Policy

Free code signing provided by [SignPath.io](https://signpath.io/), using a certificate by the [SignPath Foundation](https://signpath.org/).

Official Windows releases (`koko-app.exe` runtime and `koko.exe` installer) are built cleanly from `main` via GitHub Actions and verified against [SignPath](https://signpath.io/) signing policies so published binaries remain tamper-evident and trusted on Windows 11. See [docs/CODESIGNING.md](docs/CODESIGNING.md) for CI configuration details.

---

## License

[MIT](Cargo.toml)
