//! Procedural eye model, contextual mood state machine, and anti-repeat Gen-Z speech.

use std::collections::VecDeque;

/// Emotional / activity state of the Koko pet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Calm,
    Focused,
    Happy,
    Sad,
    Excited,
    Curious,
    Bored,
    Sleepy,
    Angry,
    Scared,
}

impl Mood {
    /// Descriptive subtitle shown when expanded without media.
    pub fn subtitle(self) -> &'static str {
        match self {
            Mood::Calm => "Mood: Calm  \u{2022}  Click pet to interact",
            Mood::Focused => "Mood: Focused  \u{2022}  Working alongside you",
            Mood::Happy => "Mood: Happy  \u{2022}  Feeling cozy",
            Mood::Sad => "Mood: Sad  \u{2022}  Needs a gentle pet",
            Mood::Excited => "Mood: Excited  \u{2022}  Playful energy!",
            Mood::Curious => "Mood: Curious  \u{2022}  Watching closely",
            Mood::Bored => "Mood: Bored  \u{2022}  Entertaining myself",
            Mood::Sleepy => "Mood: Sleepy  \u{2022}  Dozy Zzz...",
            Mood::Angry => "Mood: Angry  \u{2022}  Something malfunctioned!",
            Mood::Scared => "Mood: Startled  \u{2022}  hus hus huss!!",
        }
    }

    /// RGB accent color associated with this mood.
    pub fn accent_rgb(self) -> (f32, f32, f32) {
        match self {
            Mood::Calm => (0.49, 0.83, 0.99),    // sky cyan
            Mood::Focused => (0.38, 0.78, 0.96), // cool sapphire
            Mood::Happy => (0.43, 0.91, 0.72),   // warm mint
            Mood::Sad => (0.45, 0.62, 0.98),     // wistful blue
            Mood::Excited => (0.98, 0.56, 0.75), // rose coral
            Mood::Curious => (0.99, 0.78, 0.45), // amber gold
            Mood::Bored => (0.85, 0.72, 0.98),   // soft plum
            Mood::Sleepy => (0.65, 0.68, 0.96),  // twilight lavender
            Mood::Angry => (0.99, 0.36, 0.36),   // fiery red
            Mood::Scared => (1.00, 0.74, 0.34),  // startled amber
        }
    }
}

/// Short autonomous surprise animations when bored or working.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Antic {
    None,
    WinkLeft,
    LookAround,
    CursorPeek,
    PlayfulHop,
    SleepyYawn,
}

impl Antic {
    fn duration_s(self) -> f32 {
        match self {
            Antic::None => 0.0,
            Antic::WinkLeft => 0.65,
            Antic::LookAround => 1.60,
            Antic::CursorPeek => 2.60,
            Antic::PlayfulHop => 0.90,
            Antic::SleepyYawn => 1.25,
        }
    }
}

/// Snapshot of computed eye geometry in DIPs relative to the pet anchor center.
#[derive(Debug, Clone, Copy)]
pub struct EyeFrame {
    pub left_center_x: f32,
    pub right_center_x: f32,
    pub center_y: f32,
    pub shake_x: f32,
    pub eye_rx: f32,
    pub eye_ry: f32,
    pub pupil_offset_x: f32,
    pub pupil_offset_y: f32,
    pub left_openness: f32,
    pub right_openness: f32,
    pub left_brow_tilt: f32,
    pub right_brow_tilt: f32,
    pub happy_arch: f32,
    pub tear_alpha: f32,
    pub sleep_zzz_phase: Option<f32>,
    pub roblox_eyes: bool,
    pub mood: Mood,
}

/// Live situation snapshot used to pick natural, non-repeating Gen-Z dialogue.
#[derive(Debug, Clone, Default)]
pub struct SpeechContext<'a> {
    pub user_name: Option<&'a str>,
    pub idle_secs: u32,
    pub hour: u8,
    pub media_playing: bool,
    pub media_title: Option<&'a str>,
    pub cpu_pct: u8,
    pub ram_pct: u8,
    pub battery_pct: Option<u8>,
    pub ac_online: Option<bool>,
    pub pet_energy: u8,
    pub ai_active: Option<&'a str>,
    pub is_building: bool,
    pub git_dirty: usize,
    pub weather_cond: Option<&'a str>,
    pub weather_temp_c: Option<i32>,
    pub privacy_live: bool,
    pub hud_summary: Option<&'a str>,
    pub focus_running: bool,
    pub todo_pending: usize,
    pub unread_notifs: usize,
    pub chess_in_check: bool,
}

/// Procedural pet state machine driven by events, idle state, and brief animation bursts.
pub struct PetState {
    pub mood: Mood,
    pub roblox_eyes: bool,
    gaze_x: f32,
    gaze_y: f32,
    target_gaze_x: f32,
    target_gaze_y: f32,
    blink_timer_s: f32,
    next_blink_s: f32,
    blink_progress: Option<f32>,
    reaction_s: f32,
    scared_s: f32,
    antic: Antic,
    antic_elapsed_s: f32,
    sleep_zzz_phase: f32,
    angry_phase: f32,
    prng: u32,
    recent_speech_ids: VecDeque<u16>,
}

impl PetState {
    /// Creates a new pet in the `Calm` mood with deterministic PRNG seed.
    pub fn new() -> Self {
        Self {
            mood: Mood::Calm,
            roblox_eyes: false,
            gaze_x: 0.0,
            gaze_y: 0.0,
            target_gaze_x: 0.0,
            target_gaze_y: 0.0,
            blink_timer_s: 0.0,
            next_blink_s: 3.6,
            blink_progress: None,
            reaction_s: 0.0,
            scared_s: 0.0,
            antic: Antic::None,
            antic_elapsed_s: 0.0,
            sleep_zzz_phase: 0.0,
            angry_phase: 0.0,
            prng: 0x5A17_9E37,
            recent_speech_ids: VecDeque::with_capacity(24),
        }
    }

    /// Updates mood cleanly when context changes, preserving active petting or scared reactions.
    pub fn set_context_mood(&mut self, next: Mood) {
        if (self.reaction_s > 0.0 || self.scared_s > 0.0) && next != Mood::Angry {
            return;
        }
        if self.mood != next {
            let prev = self.mood;
            self.mood = next;
            if next == Mood::Sleepy && prev != Mood::Sleepy {
                self.start_antic(Antic::SleepyYawn);
            } else if next == Mood::Angry && prev != Mood::Angry {
                self.angry_phase = 0.0;
                self.blink_progress = Some(0.0);
            } else if next != Mood::Bored && self.antic != Antic::CursorPeek {
                self.antic = Antic::None;
                self.antic_elapsed_s = 0.0;
            }
        }
    }

    /// Forces an immediate emotional expression (e.g. game loss, disconnect, startled) cleanly.
    pub fn express_mood(&mut self, mood: Mood) {
        self.reaction_s = 0.0;
        if mood != Mood::Scared {
            self.scared_s = 0.0;
        }
        if mood == Mood::Angry && self.mood != Mood::Angry {
            self.angry_phase = 0.0;
        }
        self.mood = mood;
        self.blink_progress = Some(0.0);
    }

    /// Startles Koko awake from sleep (`Mood::Scared` + tremble + jump).
    pub fn on_wake_scared(&mut self) {
        self.mood = Mood::Scared;
        self.scared_s = 2.8;
        self.angry_phase = 0.0;
        self.blink_progress = None;
        self.start_antic(Antic::PlayfulHop);
    }

    /// Returns true when the pet wants live global cursor tracking across the screen.
    pub fn wants_global_cursor(&self) -> bool {
        self.antic == Antic::CursorPeek
    }

    /// Advances procedural blink, gaze smoothing, mood reactions, and boredom antics.
    pub fn tick(&mut self, dt: f32, is_hovered: bool) {
        let follow_rate = if is_hovered || self.antic == Antic::CursorPeek {
            16.0
        } else {
            7.5
        };
        let alpha = 1.0 - (-follow_rate * dt).exp();
        self.gaze_x += (self.target_gaze_x - self.gaze_x) * alpha;
        self.gaze_y += (self.target_gaze_y - self.gaze_y) * alpha;

        if (self.target_gaze_x - self.gaze_x).abs() < 0.004 {
            self.gaze_x = self.target_gaze_x;
        }
        if (self.target_gaze_y - self.gaze_y).abs() < 0.004 {
            self.gaze_y = self.target_gaze_y;
        }

        // Advance active blink envelope (~180ms total, slower when sleepy/sad).
        let blink_dur = match self.mood {
            Mood::Sleepy => 0.30,
            Mood::Sad => 0.24,
            _ => 0.18,
        };
        if let Some(p) = self.blink_progress {
            let next_p = p + dt / blink_dur;
            if next_p >= 1.0 {
                self.blink_progress = None;
                self.blink_timer_s = 0.0;
                // Natural human rhythm: occasional quick double-blink (~20%), else 2.8s-6.0s pause.
                self.next_blink_s = if self.next_unit() < 0.20 {
                    0.18
                } else {
                    self.random_range(2.8, 6.0)
                };
            } else {
                self.blink_progress = Some(next_p);
            }
        } else {
            self.blink_timer_s += dt;
            if self.blink_timer_s >= self.next_blink_s {
                self.blink_progress = Some(0.0);
            }
        }

        if self.reaction_s > 0.0 {
            self.reaction_s = (self.reaction_s - dt).max(0.0);
        }
        if self.scared_s > 0.0 {
            self.scared_s = (self.scared_s - dt).max(0.0);
            self.angry_phase = (self.angry_phase + dt * 32.0) % std::f32::consts::TAU;
        }

        if self.antic != Antic::None {
            self.antic_elapsed_s += dt;
            let dur = self.antic.duration_s();
            if self.antic == Antic::LookAround {
                let norm = (self.antic_elapsed_s / dur).clamp(0.0, 1.0);
                if norm < 0.30 {
                    self.target_gaze_x = -0.85;
                    self.target_gaze_y = -0.15;
                } else if norm < 0.65 {
                    self.target_gaze_x = 0.85;
                    self.target_gaze_y = -0.15;
                } else if norm < 0.85 {
                    self.target_gaze_x = 0.0;
                    self.target_gaze_y = -0.75;
                } else {
                    self.target_gaze_x = 0.0;
                    self.target_gaze_y = 0.0;
                }
            }
            if self.antic_elapsed_s >= dur {
                let ended = self.antic;
                self.antic = Antic::None;
                self.antic_elapsed_s = 0.0;
                if !is_hovered && (ended == Antic::CursorPeek || ended == Antic::LookAround) {
                    self.target_gaze_x = 0.0;
                    self.target_gaze_y = 0.0;
                }
            }
        }

        if self.mood == Mood::Sleepy {
            self.sleep_zzz_phase = (self.sleep_zzz_phase + dt * 0.75) % 1.0;
        }
        if self.mood == Mood::Angry {
            self.angry_phase = (self.angry_phase + dt * 26.0) % std::f32::consts::TAU;
        }
    }

    /// Triggers an idle heartbeat behavior depending on the pet's current mood.
    pub fn trigger_idle_heartbeat(&mut self, is_hovered: bool) {
        if is_hovered || self.antic != Antic::None {
            return;
        }

        let roll = self.next_unit();
        match self.mood {
            Mood::Bored => {
                // Surprise bored antics!
                if roll < 0.30 {
                    self.start_antic(Antic::CursorPeek);
                } else if roll < 0.55 {
                    self.start_antic(Antic::LookAround);
                } else if roll < 0.80 {
                    self.start_antic(Antic::WinkLeft);
                } else {
                    self.start_antic(Antic::PlayfulHop);
                }
            }
            Mood::Focused => {
                // While you work, occasionally peek at your cursor or blink naturally.
                if roll < 0.32 {
                    self.start_antic(Antic::CursorPeek);
                } else if self.blink_progress.is_none() {
                    self.blink_progress = Some(0.0);
                }
            }
            Mood::Sleepy => {
                if roll < 0.25 && self.blink_progress.is_none() {
                    self.blink_progress = Some(0.0);
                }
            }
            _ => {
                if self.blink_progress.is_none() {
                    self.blink_progress = Some(0.0);
                }
                if roll < 0.35 {
                    self.target_gaze_x = self.random_range(-0.55, 0.55);
                    self.target_gaze_y = self.random_range(-0.20, 0.20);
                } else {
                    self.target_gaze_x = 0.0;
                    self.target_gaze_y = 0.0;
                }
            }
        }
    }

    /// Updates gaze direction from normalized cursor offset relative to the pet anchor.
    pub fn look_toward(&mut self, norm_x: f32, norm_y: f32) {
        self.target_gaze_x = norm_x.clamp(-1.0, 1.0);
        self.target_gaze_y = norm_y.clamp(-1.0, 1.0);
    }

    /// Relaxes gaze back to center when the cursor leaves the island.
    pub fn relax_gaze(&mut self) {
        self.target_gaze_x = 0.0;
        self.target_gaze_y = 0.0;
    }

    /// Reacts to a user pet/click interaction with a joyful bounce and happy mood.
    pub fn on_pet(&mut self) {
        self.mood = if self.reaction_s > 0.0 || self.mood == Mood::Happy {
            Mood::Excited
        } else {
            Mood::Happy
        };
        self.reaction_s = 1.6;
        self.antic = Antic::PlayfulHop;
        self.antic_elapsed_s = 0.0;
        self.blink_progress = Some(0.0);
    }

    /// Celebrates a win or achievement with a playful hop and `Mood::Excited`.
    pub fn on_celebrate(&mut self) {
        self.on_pet();
        self.mood = Mood::Excited;
    }

    /// Returns true while any blink, reaction, antic, or continuous mood animation runs.
    pub fn is_animating(&self) -> bool {
        self.blink_progress.is_some()
            || self.reaction_s > 0.0
            || self.scared_s > 0.0
            || self.antic != Antic::None
            || self.mood == Mood::Sleepy
            || self.mood == Mood::Angry
            || (self.target_gaze_x - self.gaze_x).abs() > 0.004
            || (self.target_gaze_y - self.gaze_y).abs() > 0.004
    }

    /// Computes render-ready eye geometry scaled by `scale`.
    pub fn eye_frame(&self, scale: f32) -> EyeFrame {
        let blink_openness = match self.blink_progress {
            None => 1.0,
            Some(p) if p < 0.42 => 1.0 - (p / 0.42),
            Some(p) => (p - 0.42) / 0.58,
        };

        let mood_openness = match self.mood {
            Mood::Sleepy => 0.24,
            Mood::Bored => 0.72,
            Mood::Sad => 0.76,
            Mood::Angry => 0.80,
            Mood::Excited | Mood::Scared => 1.16,
            _ => 1.0,
        };

        let mut left_open = (blink_openness * mood_openness).clamp(0.08, 1.15);
        let mut right_open = left_open;

        // Apply active surprise antics.
        let mut antic_bounce_y = 0.0;
        match self.antic {
            Antic::WinkLeft => {
                let p = (self.antic_elapsed_s / self.antic.duration_s()).clamp(0.0, 1.0);
                let wink = 1.0 - (p * std::f32::consts::PI).sin() * 0.88;
                left_open = (left_open * wink).max(0.08);
            }
            Antic::PlayfulHop => {
                let p = (self.antic_elapsed_s / self.antic.duration_s()).clamp(0.0, 1.0);
                antic_bounce_y = -(p * std::f32::consts::TAU).sin().abs() * 2.6 * scale;
            }
            Antic::SleepyYawn => {
                let p = (self.antic_elapsed_s / self.antic.duration_s()).clamp(0.0, 1.0);
                let yawn = (p * std::f32::consts::PI).sin();
                left_open = (0.28 + 0.55 * yawn).clamp(0.12, 1.0);
                right_open = left_open;
            }
            Antic::None | Antic::LookAround | Antic::CursorPeek => {}
        }

        let happy_arch = match self.mood {
            Mood::Happy => 0.90,
            Mood::Excited => 1.0,
            _ if self.reaction_s > 0.0 => (self.reaction_s / 1.6).min(1.0),
            _ => 0.0,
        };

        let (left_brow_tilt, right_brow_tilt) = match self.mood {
            Mood::Angry => (-1.0, 1.0),  // sharp inward "\ /"
            Mood::Sad => (0.85, -0.85),   // upturned inner "/ \"
            Mood::Scared => (0.95, -0.95), // high startled brows
            Mood::Curious => (0.0, -0.45),
            _ => (0.0, 0.0),
        };

        let shake_x = if self.mood == Mood::Angry {
            self.angry_phase.sin() * 1.1 * scale
        } else if self.mood == Mood::Scared {
            self.angry_phase.sin() * 1.45 * scale
        } else {
            0.0
        };

        let eye_spacing = 10.5 * scale;
        let eye_rx = match self.mood {
            Mood::Focused => 3.9 * scale,
            Mood::Scared => 4.6 * scale,
            _ => 4.0 * scale,
        };
        let eye_ry = match self.mood {
            Mood::Excited | Mood::Scared => 6.4 * scale,
            Mood::Curious => 5.8 * scale,
            _ => 5.4 * scale,
        };

        EyeFrame {
            left_center_x: -eye_spacing,
            right_center_x: eye_spacing,
            center_y: antic_bounce_y,
            shake_x,
            eye_rx,
            eye_ry,
            pupil_offset_x: self.gaze_x * 2.2 * scale,
            pupil_offset_y: self.gaze_y * 1.5 * scale,
            left_openness: left_open,
            right_openness: right_open,
            left_brow_tilt,
            right_brow_tilt,
            happy_arch,
            tear_alpha: if self.mood == Mood::Sad { 0.78 } else { 0.0 },
            sleep_zzz_phase: if self.mood == Mood::Sleepy {
                Some(self.sleep_zzz_phase)
            } else {
                None
            },
            roblox_eyes: self.roblox_eyes,
            mood: self.mood,
        }
    }

    /// Picks a fresh, contextual line along with `true` when Koko is rizzing the user up.
    pub fn pick_contextual_line(&mut self, ctx: &SpeechContext<'_>) -> (String, bool) {
        let name_tag = ctx
            .user_name
            .filter(|n| !n.trim().is_empty())
            .map(|n| format!("{n} "))
            .unwrap_or_default();
        let name_comma = ctx
            .user_name
            .filter(|n| !n.trim().is_empty())
            .map(|n| format!("{n}, "))
            .unwrap_or_default();
        let short_track = ctx
            .media_title
            .map(|t| t.chars().take(20).collect::<String>())
            .unwrap_or_else(|| "this track".to_string());

        let mut pool: Vec<(u16, String)> = Vec::new();

        if self.mood == Mood::Scared {
            pool.push((100, "hus hus huss!!".into()));
            pool.push((101, format!("ayo hus hus huss!! {name_tag}u caught me lacking")));
            pool.push((102, "bruh hus hus huss!! deadass jumped outta my nap".into()));
        } else if self.roblox_eyes && ctx.media_playing {
            pool.push((110, "huss mode unlocked, roblox side eye going crazy".into()));
            pool.push((111, "nah fr this huss audio is living rent free rn".into()));
            pool.push((112, "caught in 4k blasting huss type beat, iconic".into()));
        } else if ctx.chess_in_check {
            pool.push((125, "king in danger fr!! watch the diagonal".into()));
            pool.push((126, "yo checkmate radar going off rn, lock in".into()));
        } else if ctx.privacy_live {
            pool.push((127, "cam or mic is live, Koko staying quiet & locked in".into()));
            pool.push((128, "privacy light spotted, audio cues muted for ur call".into()));
        } else if let Some(hud) = ctx.hud_summary {
            pool.push((129, format!("{hud} detected, adjusting vibes rn")));
        } else if self.mood == Mood::Angry {
            pool.push((120, "big yikes, something just cooked af on the network".into()));
            pool.push((121, "outta pocket error rn, lowkey making me salty".into()));
            pool.push((122, "nah fr that bug is super mid, run it back".into()));
            pool.push((123, "caught in 4k glitching out, let's fix that quick".into()));
        } else if self.mood == Mood::Bored || ctx.idle_secs >= 18 {
            pool.push((130, format!("yo {name_comma}don't ghost me fam lol")));
            pool.push((131, "hello?? entered the head empty era & left me solo".into()));
            pool.push((132, "lowkey giving abandoned npc energy while u dipped".into()));
            pool.push((133, format!("side eye heavy rn {name_comma}u touching grass or sleeping?")));
            pool.push((134, "been untouched for a minute, zero thoughts vibes only".into()));
            pool.push((135, "caught u lacking away from the mouse, what's the tea?".into()));
        } else if ctx.cpu_pct >= 80 || ctx.ram_pct >= 84 {
            pool.push((140, format!("cpu at {}% rn, ur pc fighting for its life ngl", ctx.cpu_pct)));
            pool.push((141, format!("ram sitting at {}%, close 20 tabs before we overcooked", ctx.ram_pct)));
            pool.push((142, "fans going feral rn, high effort workload frfr".into()));
        } else if ctx.battery_pct.is_some_and(|b| b <= 22) && ctx.ac_online == Some(false) {
            let b = ctx.battery_pct.unwrap_or(0);
            pool.push((150, format!("battery at {b}% bruh, plug in before we cooked")));
            pool.push((151, format!("down to {b}% juice, grabbing the charger is valid rn")));
        } else if ctx.pet_energy <= 35 {
            pool.push((160, format!("{name_comma}running on bare minimum energy, toss a coffee")));
            pool.push((161, format!("stomach empty at {}% energy, feed me ramen ngl", ctx.pet_energy)));
        } else if ctx.focus_running {
            pool.push((165, format!("focus timer locked in {name_tag}zero distractions era")));
            pool.push((166, "deep work aura unmatched right now, keep cooking".into()));
        } else if ctx.is_building || ctx.git_dirty >= 4 {
            if ctx.is_building {
                pool.push((170, "compiler working overtime rn, let him cook".into()));
                pool.push((171, "building the vision steady, pure clutch energy".into()));
            }
            if ctx.git_dirty >= 4 {
                pool.push((172, format!("{} dirty files waiting, villain era commit incoming", ctx.git_dirty)));
                pool.push((173, "git diff hella stacked rn, commit before forgetting ngl".into()));
            }
        } else if ctx.media_playing {
            pool.push((180, format!("wait '{short_track}' is actually bussin, on repeat")));
            pool.push((181, "queue got zero skips tbh, straight fire af".into()));
            pool.push((182, "this soundtrack giving main character aura rn, iykyk".into()));
            pool.push((183, format!("{name_comma}music taste hella valid ong, no cap")));
            pool.push((184, "not a single mid beat detected, immaculate vibe".into()));
        } else if let Some(ai_name) = ctx.ai_active {
            pool.push((190, format!("cooking with {ai_name} rn, straight aura farming")));
            pool.push((191, format!("{ai_name} & {name_tag}in their bag today, W combo")));
            pool.push((192, "shipping high effort code today, not throwing a single rep".into()));
        }

        // Situational weather, backlog, and notification cues
        if let Some(cond) = ctx.weather_cond {
            let low = cond.to_ascii_lowercase();
            if low.contains("rain") || low.contains("drizzle") || low.contains("storm") {
                pool.push((193, format!("{cond} outside today, peak indoor coding vibe")));
            } else if ctx.weather_temp_c.is_some_and(|t| t >= 35) {
                pool.push((194, "weather straight furnace outside, stay hydrated fam".into()));
            } else if ctx.weather_temp_c.is_some_and(|t| t <= 7) {
                pool.push((195, "chilly af outside, cozy screen hours valid today".into()));
            }
        }
        if ctx.todo_pending >= 3 {
            pool.push((196, format!("{} todos queued up, let's knock one out rq", ctx.todo_pending)));
        }
        if ctx.unread_notifs >= 2 {
            pool.push((197, format!("{} notifications chilling, peek System -> Alerts?", ctx.unread_notifs)));
        }

        // Always mix in fresh situational time-of-day / active-session lines if pool is small.
        if pool.len() < 4 {
            if ctx.hour < 5 || ctx.hour >= 23 {
                pool.push((200, "late night hours... don't forget to rest soon".into()));
                pool.push((201, format!("{name_comma}grinding past midnight is bold, sleep hits different though")));
            } else if ctx.hour < 12 {
                pool.push((202, format!("good morning {name_comma}ready to crush today's list?")));
                pool.push((203, "fresh morning energy, let's ease into the day".into()));
            } else if ctx.hour >= 17 && ctx.hour < 23 {
                pool.push((204, format!("evening {name_comma}how's the vibe going today?")));
            }
            pool.push((210, format!("{name_comma}you're doing great today, keep that steady flow")));
            pool.push((211, "everything's running nice and smooth over here".into()));
            pool.push((212, "deadass proud of this pace, say less & keep cooking".into()));
            pool.push((213, "just hanging out right here if you need a quick timer or break".into()));
            pool.push((214, "hot take: taking a 1m breather lowkey boosts the rizz".into()));
            pool.push((215, format!("tbh everything running smooth, peak session {name_tag}")));
            pool.push((216, "no cap u ate that last block of work, huge W".into()));
            pool.push((217, "drop files onto me or spin a quick game anytime".into()));
            pool.push((218, "goated focus stamina rn, locked in and steady".into()));
            pool.push((219, "if something breaks we debug it together, easy".into()));
        }

        // Playful rizz lines mixed in during calm/happy/active moments (never during errors, sleep, or calls).
        let rizz_ok = !ctx.privacy_live
            && !ctx.chess_in_check
            && !matches!(self.mood, Mood::Scared | Mood::Angry | Mood::Sleepy)
            && ctx.cpu_pct < 80
            && ctx.ram_pct < 84
            && ctx.pet_energy > 35;
        if rizz_ok {
            pool.push((220, format!("wait a minute... {name_tag}u got crazy main character aura ngl")));
            pool.push((221, format!("not to rizz u up {name_comma}but u lowkey look goated today")));
            pool.push((222, "zero cap, hanging out on ur screen is peak happiness fr".into()));
            pool.push((223, "okay chill with the aura, making my eyes turn into hearts".into()));
            pool.push((224, format!("between us {name_comma}u easily carry the whole room's energy")));
            pool.push((225, "side note: u looking effortlessly locked in today, valid af".into()));
            pool.push((226, "lowkey catching vibes over how clean u handle stuff".into()));
        }

        // Filter out lines already spoken in the last 24 messages so nothing repeats back-to-back.
        let fresh: Vec<(u16, String)> = pool
            .iter()
            .filter(|(id, _)| !self.recent_speech_ids.contains(id))
            .cloned()
            .collect();
        let choices = if fresh.is_empty() { pool } else { fresh };
        let idx = (self.next_unit() * choices.len() as f32) as usize % choices.len();
        let (picked_id, line) = choices[idx].clone();

        if self.recent_speech_ids.len() >= 24 {
            self.recent_speech_ids.pop_front();
        }
        self.recent_speech_ids.push_back(picked_id);
        let is_rizz = (220..=229).contains(&picked_id);
        (line, is_rizz)
    }

    fn start_antic(&mut self, antic: Antic) {
        self.antic = antic;
        self.antic_elapsed_s = 0.0;
    }

    fn next_unit(&mut self) -> f32 {
        let mut x = self.prng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.prng = x;
        (x as f32) / (u32::MAX as f32)
    }

    fn random_range(&mut self, min: f32, max: f32) -> f32 {
        min + self.next_unit() * (max - min)
    }
}
