# Privacy & Data Handling

- **No telemetry or analytics.**
- **Logging:** Disabled by default in release builds. An in-memory 64-line ring buffer can be flushed to disk only when launched with `--log`.
- **Lyrics (LRCLIB):** Only track title, artist, album, and duration are queried; lyric text is never written to logs.
- **Recent apps (opt-in) & File shelf:** File shelf paths and opt-in executable paths are saved locally in `%LOCALAPPDATA%\Koko\state.txt` on the respective PC; window titles are never persisted.
- **Weather (wttr.in):** Toggleable live weather (`Live: ON/OFF` in the Weather tab); queries `wttr.in` only when enabled, and weather data is never written to logs.
- **Screen Time & AI Usage:** Tracks per-executable active durations locally (`state.txt`) and detects running AI tools; window titles are never stored.
- **Notifications & Clipboard:** Recent toast notifications and text clipboard items are kept in memory only and never written to disk or logs.
