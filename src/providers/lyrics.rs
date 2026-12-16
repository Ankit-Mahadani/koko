//! Background LRCLIB lyrics fetcher (WinHTTP) and LRC timestamp parser.

use std::collections::VecDeque;
use std::sync::{mpsc, Arc, Mutex};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use super::net::{json_bool_field, json_string_field, url_encode, winhttp_get};

/// Single timestamped line from an `.lrc` lyric track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LyricLine {
    pub time_ms: i64,
    pub text: String,
}

/// Parsed lyric content for a track.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LyricsData {
    Synced(Vec<LyricLine>),
    Plain(String),
    Instrumental,
    NotFound,
    NetworkError,
}

/// Coarse emotional tone inferred from track title and lyrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SongSentiment {
    Happy,
    Sad,
    Energetic,
    Neutral,
}

/// Track-scoped lyrics state held by the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LyricsState {
    Idle,
    Loading,
    Ready(LyricsData),
}

impl Default for LyricsState {
    fn default() -> Self {
        Self::Idle
    }
}

/// Request identifying the currently playing track for LRCLIB lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackQuery {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_s: u32,
}

struct FetchJob {
    generation: u64,
    query: TrackQuery,
}

enum WorkerMsg {
    Fetch(FetchJob),
    Shutdown,
}

#[derive(Clone)]
struct CacheEntry {
    key: (String, String, u32),
    data: LyricsData,
}

struct SharedState {
    generation: u64,
    state: LyricsState,
}

/// Owns the background LRCLIB WinHTTP worker and active track lyrics state.
pub struct LyricsProvider {
    shared: Arc<Mutex<SharedState>>,
    tx: mpsc::Sender<WorkerMsg>,
    worker: Option<JoinHandle<()>>,
    last_key: Option<(String, String, u32)>,
    generation: u64,
}

impl LyricsProvider {
    /// Spawns the background LRCLIB worker thread.
    pub fn start(hwnd: HWND, notify_msg: u32) -> Self {
        let shared = Arc::new(Mutex::new(SharedState {
            generation: 0,
            state: LyricsState::Idle,
        }));
        let (tx, rx) = mpsc::channel::<WorkerMsg>();
        let shared_worker = Arc::clone(&shared);
        let hwnd_raw = hwnd.0 as isize;

        let worker = thread::Builder::new()
            .name("koko-lyrics".to_string())
            .spawn(move || {
                run_lyrics_worker(hwnd_raw, notify_msg, shared_worker, rx);
            })
            .ok();

        Self {
            shared,
            tx,
            worker,
            last_key: None,
            generation: 0,
        }
    }

    /// Requests lyrics when the active track changes; clears state if no track is playing.
    pub fn request_for_track(&mut self, query: Option<TrackQuery>) {
        let Some(query) = query else {
            if self.last_key.is_some() {
                self.last_key = None;
                self.generation += 1;
                if let Ok(mut guard) = self.shared.lock() {
                    guard.generation = self.generation;
                    guard.state = LyricsState::Idle;
                }
            }
            return;
        };

        let key = (
            query.title.clone(),
            query.artist.clone(),
            query.duration_s,
        );
        if self.last_key.as_ref() == Some(&key) {
            return;
        }
        self.last_key = Some(key);
        self.generation += 1;

        if let Ok(mut guard) = self.shared.lock() {
            guard.generation = self.generation;
            guard.state = LyricsState::Loading;
        }

        let _ = self.tx.send(WorkerMsg::Fetch(FetchJob {
            generation: self.generation,
            query,
        }));
    }

    /// Returns the latest lyrics state for the current track.
    pub fn state(&self) -> LyricsState {
        self.shared
            .lock()
            .map(|guard| guard.state.clone())
            .unwrap_or_default()
    }
}

impl Drop for LyricsProvider {
    fn drop(&mut self) {
        let _ = self.tx.send(WorkerMsg::Shutdown);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }
}

/// Classifies the song's emotional tone from title, artist, and fetched lyrics.
pub fn classify_song_sentiment(
    title: &str,
    artist: &str,
    lyrics: &LyricsState,
) -> SongSentiment {
    let mut happy_score: i32 = 0;
    let mut sad_score: i32 = 0;
    let mut energy_score: i32 = 0;

    score_sentiment_text(title, 3, &mut happy_score, &mut sad_score, &mut energy_score);
    score_sentiment_text(artist, 1, &mut happy_score, &mut sad_score, &mut energy_score);

    if let LyricsState::Ready(data) = lyrics {
        match data {
            LyricsData::Synced(lines) => {
                for line in lines.iter().take(60) {
                    score_sentiment_text(
                        &line.text,
                        1,
                        &mut happy_score,
                        &mut sad_score,
                        &mut energy_score,
                    );
                }
            }
            LyricsData::Plain(text) => {
                for line in text.lines().take(60) {
                    score_sentiment_text(
                        line,
                        1,
                        &mut happy_score,
                        &mut sad_score,
                        &mut energy_score,
                    );
                }
            }
            _ => {}
        }
    }

    if sad_score >= 2 && sad_score > happy_score && sad_score >= energy_score {
        SongSentiment::Sad
    } else if energy_score >= 3 && energy_score > happy_score && energy_score > sad_score {
        SongSentiment::Energetic
    } else if happy_score >= 2 && happy_score >= sad_score {
        SongSentiment::Happy
    } else {
        SongSentiment::Neutral
    }
}

fn score_sentiment_text(
    text: &str,
    weight: i32,
    happy: &mut i32,
    sad: &mut i32,
    energy: &mut i32,
) {
    const HAPPY_WORDS: &[&str] = &[
        "happy", "love", "smile", "sunshine", "sunny", "bright", "joy", "laugh", "paradise",
        "sweet", "gold", "golden", "good", "wonderful", "beautiful", "heaven", "shine", "kiss",
        "forever", "bloom", "darling", "cheer",
    ];
    const SAD_WORDS: &[&str] = &[
        "sad", "cry", "crying", "tears", "tear", "lonely", "alone", "broken", "heartbreak",
        "hurt", "pain", "sorrow", "miss", "goodbye", "sorry", "cold", "empty", "bleed", "fade",
        "dark", "darkness", "grief", "regret", "die", "dying", "lost", "ghost", "blue", "rain",
    ];
    const ENERGY_WORDS: &[&str] = &[
        "dance", "party", "fire", "wild", "power", "thunder", "electric", "fast", "jump",
        "run", "beat", "bass", "night", "riot", "rush", "burn", "fly", "boom", "rock", "star",
    ];

    for raw in text.split(|c: char| !c.is_ascii_alphanumeric()) {
        if raw.len() < 3 {
            continue;
        }
        let word = raw.to_ascii_lowercase();
        if HAPPY_WORDS.contains(&word.as_str()) {
            *happy += weight;
        } else if SAD_WORDS.contains(&word.as_str()) {
            *sad += weight;
        } else if ENERGY_WORDS.contains(&word.as_str()) {
            *energy += weight;
        }
    }
}

/// Finds the active and next lyric lines at `position_ms`.
pub fn active_lines_at(lines: &[LyricLine], position_ms: i64) -> (Option<&str>, Option<&str>) {
    if lines.is_empty() {
        return (None, None);
    }

    // Slight +120ms lookahead makes transitions feel tighter against audio latency.
    let target = position_ms + 120;
    let idx = lines.partition_point(|line| line.time_ms <= target);
    if idx == 0 {
        let next = lines.first().map(|l| l.text.as_str()).filter(|s| !s.is_empty());
        return (None, next);
    }

    let cur_idx = idx - 1;
    let current = Some(lines[cur_idx].text.as_str()).filter(|s| !s.is_empty());
    let next = lines
        .iter()
        .skip(cur_idx + 1)
        .find(|l| !l.text.is_empty())
        .map(|l| l.text.as_str());
    (current, next)
}

fn run_lyrics_worker(
    hwnd_raw: isize,
    notify_msg: u32,
    shared: Arc<Mutex<SharedState>>,
    rx: mpsc::Receiver<WorkerMsg>,
) {
    let mut cache: VecDeque<CacheEntry> = VecDeque::with_capacity(16);

    while let Ok(msg) = rx.recv() {
        let mut latest_job = match msg {
            WorkerMsg::Fetch(job) => job,
            WorkerMsg::Shutdown => break,
        };

        // Drain queued track skips so only the newest track triggers HTTP requests.
        let mut should_exit = false;
        while let Ok(next_msg) = rx.try_recv() {
            match next_msg {
                WorkerMsg::Fetch(job) => latest_job = job,
                WorkerMsg::Shutdown => {
                    should_exit = true;
                    break;
                }
            }
        }
        if should_exit {
            break;
        }

        let cache_key = (
            latest_job.query.title.clone(),
            latest_job.query.artist.clone(),
            latest_job.query.duration_s,
        );

        let data = if let Some(hit) = cache.iter().find(|c| c.key == cache_key) {
            hit.data.clone()
        } else {
            let fetched = fetch_lrclib(&latest_job.query);
            if fetched != LyricsData::NetworkError {
                if cache.len() >= 16 {
                    cache.pop_front();
                }
                cache.push_back(CacheEntry {
                    key: cache_key,
                    data: fetched.clone(),
                });
            }
            fetched
        };

        let mut updated = false;
        if let Ok(mut guard) = shared.lock() {
            if guard.generation == latest_job.generation {
                guard.state = LyricsState::Ready(data);
                updated = true;
            }
        }

        if updated {
            let hwnd = HWND(hwnd_raw as *mut core::ffi::c_void);
            // SAFETY: Wakes the UI thread when lyrics for the active track are ready.
            let _ = unsafe { PostMessageW(Some(hwnd), notify_msg, WPARAM(0), LPARAM(0)) };
        }
    }
}

fn fetch_lrclib(query: &TrackQuery) -> LyricsData {
    let mut saw_network_error = false;

    // 1. Exact /api/get lookup with title, artist, optional album & duration.
    let mut get_path = format!(
        "/api/get?track_name={}&artist_name={}",
        url_encode(&query.title),
        url_encode(&query.artist)
    );
    if !query.album.is_empty() {
        get_path.push_str("&album_name=");
        get_path.push_str(&url_encode(&query.album));
    }
    if query.duration_s > 0 {
        get_path.push_str(&format!("&duration={}", query.duration_s));
    }

    match winhttp_get("lrclib.net", &get_path, 256 * 1024) {
        Some((200, body)) => {
            let parsed = parse_lrclib_object(&body);
            if parsed != LyricsData::NotFound {
                return parsed;
            }
        }
        Some((404, _)) => {}
        _ => saw_network_error = true,
    }

    // 2. Fallback /api/search lookup (handles slight title/album differences on Spotify).
    let clean_title = clean_track_title(&query.title);
    let primary_artist = clean_artist_name(&query.artist);
    let search_path = format!(
        "/api/search?track_name={}&artist_name={}",
        url_encode(clean_title),
        url_encode(primary_artist)
    );
    match winhttp_get("lrclib.net", &search_path, 256 * 1024) {
        Some((200, body)) => {
            if let Some(best) = parse_lrclib_search_array(&body) {
                return best;
            }
        }
        Some((404, _)) => {}
        _ => saw_network_error = true,
    }

    // 3. Broad query search if artist tag contains multiple collaborators.
    if clean_title != query.title || primary_artist != query.artist {
        let q_path = format!(
            "/api/search?q={}",
            url_encode(&format!("{clean_title} {primary_artist}"))
        );
        match winhttp_get("lrclib.net", &q_path, 256 * 1024) {
            Some((200, body)) => {
                if let Some(best) = parse_lrclib_search_array(&body) {
                    return best;
                }
            }
            Some((404, _)) => {}
            _ => saw_network_error = true,
        }
    }

    if saw_network_error {
        LyricsData::NetworkError
    } else {
        LyricsData::NotFound
    }
}

fn clean_track_title(title: &str) -> &str {
    let mut s = title.trim();
    for sep in [" (feat.", " (ft.", " [feat.", " - Remaster", " - Live", " - Radio Edit"] {
        if let Some(idx) = s.to_ascii_lowercase().find(&sep.to_ascii_lowercase()) {
            s = s[..idx].trim();
        }
    }
    s
}

fn clean_artist_name(artist: &str) -> &str {
    artist
        .split([',', ';'])
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(artist)
}

fn parse_lrclib_object(json: &str) -> LyricsData {
    if json_bool_field(json, "instrumental") == Some(true) {
        return LyricsData::Instrumental;
    }
    if let Some(synced) = json_string_field(json, "syncedLyrics") {
        let lines = parse_lrc(&synced);
        if !lines.is_empty() {
            return LyricsData::Synced(lines);
        }
    }
    if let Some(plain) = json_string_field(json, "plainLyrics") {
        let trimmed = plain.trim();
        if !trimmed.is_empty() {
            return LyricsData::Plain(trimmed.to_string());
        }
    }
    LyricsData::NotFound
}

fn parse_lrclib_search_array(json: &str) -> Option<LyricsData> {
    let mut fallback: Option<LyricsData> = None;
    let bytes = json.as_bytes();
    let mut i = 0;
    let mut in_str = false;
    let mut escape = false;
    let mut depth = 0i32;
    let mut obj_start = None;

    while i < bytes.len() {
        let b = bytes[i];
        if in_str {
            if escape {
                escape = false;
            } else if b == b'\\' {
                escape = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }

        match b {
            b'"' => in_str = true,
            b'{' => {
                if depth == 0 {
                    obj_start = Some(i);
                }
                depth += 1;
            }
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    if let Some(start) = obj_start.take() {
                        let parsed = parse_lrclib_object(&json[start..=i]);
                        if matches!(parsed, LyricsData::Synced(_)) {
                            return Some(parsed);
                        }
                        if fallback.is_none() && parsed != LyricsData::NotFound {
                            fallback = Some(parsed);
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    fallback
}

/// Parses `[mm:ss.xx]` or `[mm:ss.xxx]` LRC lines into sorted `LyricLine`s.
pub fn parse_lrc(lrc: &str) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    for raw_line in lrc.lines() {
        let mut rest = raw_line.trim();
        let mut timestamps = Vec::new();

        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else {
                break;
            };
            let tag = &rest[1..end];
            if let Some(ms) = parse_lrc_timestamp(tag) {
                timestamps.push(ms);
                rest = &rest[end + 1..];
            } else {
                break;
            }
        }

        if timestamps.is_empty() {
            continue;
        }
        let text = rest.trim().to_string();
        for time_ms in timestamps {
            lines.push(LyricLine {
                time_ms,
                text: text.clone(),
            });
        }
    }

    lines.sort_by_key(|l| l.time_ms);
    lines
}

fn parse_lrc_timestamp(tag: &str) -> Option<i64> {
    let (min_str, sec_part) = tag.split_once(':')?;
    let mins: i64 = min_str.trim().parse().ok()?;
    let (secs, millis) = if let Some((s_str, frac_str)) = sec_part.split_once('.') {
        let s: i64 = s_str.trim().parse().ok()?;
        let frac = frac_str.trim();
        let ms = match frac.len() {
            0 => 0,
            1 => frac.parse::<i64>().ok()? * 100,
            2 => frac.parse::<i64>().ok()? * 10,
            _ => frac[..3].parse::<i64>().ok()?,
        };
        (s, ms)
    } else {
        (sec_part.trim().parse::<i64>().ok()?, 0)
    };
    Some(mins * 60_000 + secs * 1_000 + millis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_multi_timestamp_lrc_and_tracks_active_lines() {
        let lrc = "[00:10.50]First line\n[00:15.00][00:45.00]Chorus line\n[00:20.00]\n";
        let lines = parse_lrc(lrc);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0].time_ms, 10_500);
        assert_eq!(lines[3].time_ms, 45_000);

        assert_eq!(active_lines_at(&lines, 5_000), (None, Some("First line")));
        assert_eq!(
            active_lines_at(&lines, 11_000),
            (Some("First line"), Some("Chorus line"))
        );
        assert_eq!(
            active_lines_at(&lines, 20_500),
            (None, Some("Chorus line"))
        );
    }

    #[test]
    fn parses_lrclib_json_with_escaped_lrc() {
        let json = r#"{"id":1,"instrumental":false,"syncedLyrics":"[00:01.00]Hello\n[00:04.25]World \"!\""}"#;
        let parsed = parse_lrclib_object(json);
        match parsed {
            LyricsData::Synced(lines) => {
                assert_eq!(lines.len(), 2);
                assert_eq!(lines[0].text, "Hello");
                assert_eq!(lines[1].text, "World \"!\"");
            }
            other => panic!("unexpected parse result: {other:?}"),
        }
    }

    #[test]
    fn classifies_happy_sad_and_energetic_songs() {
        let sad_lyrics = LyricsState::Ready(LyricsData::Plain(
            "I'm crying in the rain, so lonely and broken tonight".to_string(),
        ));
        assert_eq!(
            classify_song_sentiment("Broken Tears", "Artist", &sad_lyrics),
            SongSentiment::Sad
        );

        let happy_lyrics = LyricsState::Ready(LyricsData::Plain(
            "Golden sunshine and a bright smile, feeling so happy".to_string(),
        ));
        assert_eq!(
            classify_song_sentiment("Sunny Day", "Artist", &happy_lyrics),
            SongSentiment::Happy
        );

        let hype_lyrics = LyricsState::Ready(LyricsData::Plain(
            "Feel the thunder and electric bass, jump and dance all night".to_string(),
        ));
        assert_eq!(
            classify_song_sentiment("Electric Night", "Artist", &hype_lyrics),
            SongSentiment::Energetic
        );
    }
}
