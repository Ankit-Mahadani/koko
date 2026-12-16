//! Island layout views, 10-tab geometry, dynamic stats sizing, and hit-testing.

/// Display mode of the Dynamic Island pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandMode {
    Collapsed,
    Expanded,
}

/// Active tab inside the expanded Dynamic Island.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandTab {
    Home = 0,
    Stats = 1,
    Weather = 2,
    Ai = 3,
    Notif = 4,
    Clip = 5,
    Focus = 6,
    Todo = 7,
    Calendar = 8,
    Apps = 9,
}

impl IslandTab {
    pub const ALL: [IslandTab; 10] = [
        IslandTab::Home,
        IslandTab::Stats,
        IslandTab::Weather,
        IslandTab::Ai,
        IslandTab::Notif,
        IslandTab::Clip,
        IslandTab::Focus,
        IslandTab::Todo,
        IslandTab::Calendar,
        IslandTab::Apps,
    ];

    pub fn label(self) -> &'static str {
        match self {
            IslandTab::Home => "Home",
            IslandTab::Stats => "Stats",
            IslandTab::Weather => "Weather",
            IslandTab::Ai => "AI",
            IslandTab::Notif => "Notif",
            IslandTab::Clip => "Clip",
            IslandTab::Focus => "Focus",
            IslandTab::Todo => "To-Do",
            IslandTab::Calendar => "Cal",
            IslandTab::Apps => "Apps",
        }
    }
}

/// Sub-view inside the AI & Screen Time tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiSubView {
    AiUsage,
    ScreenTime,
}

/// Interactive region under a cursor coordinate in DIPs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitZone {
    None,
    Island,
    Pet,
    AmbientButton,
    LockButton,
    ReorientButton,
    CollapseButton,
    Tab(IslandTab),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    HomeStyle(usize),
    HomeStartFocus,
    HomeBreathe,
    StatToggle(usize),
    StatPillToggle,
    WeatherToggle,
    WeatherPillToggle,
    WeatherRefresh,
    WeatherCityInput,
    WeatherCityApply,
    AiViewToggle(AiSubView),
    AiBudget(usize),
    NotifPopupToggle,
    NotifClearAll,
    NotifDismiss(usize),
    ClipCaptureToggle,
    ClipClearAll,
    ClipCopy(usize),
    ClipPrevPage,
    ClipNextPage,
    FocusPreset(usize),
    FocusMinus,
    FocusPlus,
    FocusToggle,
    FocusReset,
    BreatheToggle,
    TodoInput,
    TodoAddBtn,
    TodoPreset(usize),
    TodoToggle(usize),
    TodoDelete(usize),
    TodoPrevPage,
    TodoNextPage,
    TodoClearDone,
    CalPrevMonth,
    CalNextMonth,
    CalDayCell(usize),
    CalNoteInput,
    CalNoteAddBtn,
    CalNoteDelete(usize),
    CalQuickNote(usize),
    AppToggleRecent,
    AppPinLast,
    AppLaunch(usize),
    AppToggleFav(usize),
}

/// Simple DIP rectangle.
#[derive(Debug, Clone, Copy)]
pub struct DipRect {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl DipRect {
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

/// Fixed canvas bounds in DIPs used to keep the swapchain constant without resize jitter.
pub const CANVAS_WIDTH_DIP: f32 = 476.0;
pub const CANVAS_HEIGHT_DIP: f32 = 264.0;
pub const TOP_MARGIN_DIP: f32 = 8.0;
pub const PILL_TOP_INSET_DIP: f32 = 2.0;

pub const COLLAPSED_W_DIP: f32 = 152.0;
pub const COLLAPSED_H_DIP: f32 = 36.0;
pub const COLLAPSED_RADIUS_DIP: f32 = 18.0;

pub const COLLAPSED_EYES_W_DIP: f32 = 112.0;
pub const COLLAPSED_EYES_H_DIP: f32 = 32.0;
pub const COLLAPSED_EYES_RADIUS_DIP: f32 = 16.0;

pub const THIN_BAR_W_DIP: f32 = 116.0;
pub const THIN_BAR_H_DIP: f32 = 7.0;
pub const THIN_BAR_RADIUS_DIP: f32 = 3.5;

pub const COLLAPSED_FOCUS_W_DIP: f32 = 216.0;
pub const COLLAPSED_FOCUS_H_DIP: f32 = 38.0;
pub const COLLAPSED_FOCUS_RADIUS_DIP: f32 = 19.0;

pub const COLLAPSED_WEATHER_W_DIP: f32 = 270.0;
pub const COLLAPSED_MEDIA_W_DIP: f32 = 328.0;
pub const COLLAPSED_NOTIF_W_DIP: f32 = 344.0;
pub const COLLAPSED_MEDIA_H_DIP: f32 = 38.0;
pub const COLLAPSED_MEDIA_RADIUS_DIP: f32 = 19.0;

pub const EXPANDED_W_DIP: f32 = 456.0;
pub const EXPANDED_H_DIP: f32 = 248.0;
pub const EXPANDED_RADIUS_DIP: f32 = 26.0;

pub const TODO_PRESETS: [&str; 4] = ["Deep work", "Hydrate", "Review PR", "Stretch"];
pub const CAL_QUICK_NOTES: [&str; 3] = ["Meeting", "Deadline", "Break"];

/// Computes collapsed pill width dynamically from the number of enabled metrics (`0..=5`).
pub fn collapsed_metrics_width(enabled_count: usize) -> f32 {
    match enabled_count {
        0 => COLLAPSED_W_DIP,
        1 => 152.0,
        2 => 204.0,
        3 => 260.0,
        4 => 316.0,
        _ => 372.0,
    }
}

/// Computed layout for the current animated pill dimensions in canvas DIP coordinates.
#[derive(Debug, Clone, Copy)]
pub struct IslandLayout {
    pub pill: DipRect,
    pub radius: f32,
    pub expand_t: f32,
    pub pet_center_x: f32,
    pub pet_center_y: f32,
    pub pet_scale: f32,
    pub pet_hit: DipRect,
    pub ambient_hit: DipRect,
    pub lock_hit: DipRect,
    pub reorient_hit: DipRect,
    pub collapse_hit: DipRect,
    pub tabs: [DipRect; 10],
    pub body: DipRect,
    pub collapsed_media_rect: DipRect,
    // Home tab
    pub home_text_rect: DipRect,
    pub lyrics_rect: DipRect,
    pub prev_hit: DipRect,
    pub play_pause_hit: DipRect,
    pub next_hit: DipRect,
    pub home_style_btns: [DipRect; 3],
    pub home_focus_btn: DipRect,
    pub home_breathe_btn: DipRect,
    // Stats tab
    pub stat_toggles: [DipRect; 5],
    pub stat_pill_toggle: DipRect,
    pub stat_cards_area: DipRect,
    // Weather tab
    pub weather_toggle: DipRect,
    pub weather_pill_toggle: DipRect,
    pub weather_refresh: DipRect,
    pub weather_city_input: DipRect,
    pub weather_city_apply: DipRect,
    // AI & Screen Time tab
    pub ai_view_ai: DipRect,
    pub ai_view_screen: DipRect,
    pub ai_budgets: [DipRect; 3],
    pub ai_rows_area: DipRect,
    // Notif tab
    pub notif_popup_toggle: DipRect,
    pub notif_clear_all: DipRect,
    pub notif_rows: [DipRect; 4],
    pub notif_dismisses: [DipRect; 4],
    // Clip tab
    pub clip_capture_toggle: DipRect,
    pub clip_clear_all: DipRect,
    pub clip_rows: [DipRect; 4],
    pub clip_prev_page: DipRect,
    pub clip_next_page: DipRect,
    // Focus tab
    pub focus_presets: [DipRect; 3],
    pub focus_minus: DipRect,
    pub focus_plus: DipRect,
    pub focus_toggle: DipRect,
    pub focus_reset: DipRect,
    pub breathe_toggle: DipRect,
    // To-Do tab
    pub todo_input: DipRect,
    pub todo_add_btn: DipRect,
    pub todo_presets: [DipRect; 4],
    pub todo_rows: [DipRect; 4],
    pub todo_checks: [DipRect; 4],
    pub todo_deletes: [DipRect; 4],
    pub todo_prev_page: DipRect,
    pub todo_next_page: DipRect,
    pub todo_clear_done: DipRect,
    // Calendar tab
    pub cal_prev_month: DipRect,
    pub cal_next_month: DipRect,
    pub cal_grid: DipRect,
    pub cal_note_input: DipRect,
    pub cal_note_add: DipRect,
    pub cal_note_deletes: [DipRect; 2],
    pub cal_quick_notes: [DipRect; 3],
    // Apps tab
    pub app_toggle_recent: DipRect,
    pub app_pin_last: DipRect,
    pub app_tiles: [DipRect; 6],
    pub app_fav_btns: [DipRect; 6],
}

impl IslandLayout {
    /// Computes pill, 2-row tab bar, pet anchor, and all interactive hit targets.
    pub fn compute(width: f32, height: f32, radius: f32, has_collapsed_text: bool) -> Self {
        let expand_t = ((height - COLLAPSED_MEDIA_H_DIP) / (EXPANDED_H_DIP - COLLAPSED_MEDIA_H_DIP))
            .clamp(0.0, 1.0);
        let left = (CANVAS_WIDTH_DIP - width) * 0.5;
        let top = PILL_TOP_INSET_DIP;
        let pill = DipRect {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };

        let center_x = (pill.left + pill.right) * 0.5;
        let center_y = (pill.top + pill.bottom) * 0.5;

        let collapsed_pet_x = if has_collapsed_text {
            pill.left + 30.0
        } else {
            center_x
        };
        let expanded_pet_x = pill.left + 48.0;
        let expanded_pet_y = pill.top + 138.0;
        let pet_center_x = collapsed_pet_x + (expanded_pet_x - collapsed_pet_x) * expand_t;
        let pet_center_y = center_y + (expanded_pet_y - center_y) * expand_t;
        let pet_scale = 1.0 + 0.32 * expand_t;

        let pet_hit = DipRect {
            left: pet_center_x - 32.0 * pet_scale,
            top: pet_center_y - 34.0 * pet_scale,
            right: pet_center_x + 32.0 * pet_scale,
            bottom: pet_center_y + 34.0 * pet_scale,
        };

        let collapse_hit = DipRect {
            left: pill.right - 32.0,
            top: pill.top + 10.0,
            right: pill.right - 12.0,
            bottom: pill.top + 30.0,
        };
        let reorient_hit = DipRect {
            left: collapse_hit.left - 24.0,
            top: pill.top + 10.0,
            right: collapse_hit.left - 4.0,
            bottom: pill.top + 30.0,
        };
        let lock_hit = DipRect {
            left: reorient_hit.left - 24.0,
            top: pill.top + 10.0,
            right: reorient_hit.left - 4.0,
            bottom: pill.top + 30.0,
        };
        let ambient_hit = DipRect {
            left: lock_hit.left - 24.0,
            top: pill.top + 10.0,
            right: lock_hit.left - 4.0,
            bottom: pill.top + 30.0,
        };

        let dummy_rect = DipRect {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        };
        let mut tabs = [dummy_rect; 10];
        let tab_w = 63.0;
        let tab_gap = 4.0;
        for (i, slot) in tabs.iter_mut().enumerate() {
            let row = (i / 5) as f32;
            let col = (i % 5) as f32;
            let x0 = pill.left + 14.0 + col * (tab_w + tab_gap);
            let y0 = pill.top + 10.0 + row * 24.0;
            *slot = DipRect {
                left: x0,
                top: y0,
                right: x0 + tab_w,
                bottom: y0 + 20.0,
            };
        }

        let body = DipRect {
            left: pill.left + 16.0,
            top: pill.top + 64.0,
            right: pill.right - 16.0,
            bottom: pill.bottom - 12.0,
        };

        let collapsed_media_rect = DipRect {
            left: pill.left + 54.0,
            top: pill.top + 9.0,
            right: (pill.right - 14.0).max(pill.left + 58.0),
            bottom: pill.bottom - 8.0,
        };

        // Home tab
        let home_text_rect = DipRect {
            left: pill.left + 94.0,
            top: body.top + 2.0,
            right: body.right,
            bottom: body.bottom,
        };
        let lyrics_rect = DipRect {
            left: home_text_rect.left,
            top: body.top + 44.0,
            right: body.right,
            bottom: body.top + 98.0,
        };
        let controls_top = body.bottom - 34.0;
        let controls_bottom = body.bottom - 6.0;
        let prev_hit = DipRect {
            left: home_text_rect.left,
            top: controls_top,
            right: home_text_rect.left + 32.0,
            bottom: controls_bottom,
        };
        let play_pause_hit = DipRect {
            left: prev_hit.right + 8.0,
            top: controls_top,
            right: prev_hit.right + 46.0,
            bottom: controls_bottom,
        };
        let next_hit = DipRect {
            left: play_pause_hit.right + 8.0,
            top: controls_top,
            right: play_pause_hit.right + 40.0,
            bottom: controls_bottom,
        };
        let mut home_style_btns = [dummy_rect; 3];
        let style_w = (body.right - home_text_rect.left - 10.0) / 3.0;
        for (i, slot) in home_style_btns.iter_mut().enumerate() {
            let x0 = home_text_rect.left + (i as f32) * (style_w + 5.0);
            *slot = DipRect {
                left: x0,
                top: body.bottom - 62.0,
                right: x0 + style_w,
                bottom: body.bottom - 42.0,
            };
        }
        let home_focus_btn = DipRect {
            left: home_text_rect.left,
            top: body.bottom - 34.0,
            right: home_text_rect.left + 124.0,
            bottom: body.bottom - 6.0,
        };
        let home_breathe_btn = DipRect {
            left: home_focus_btn.right + 8.0,
            top: body.bottom - 34.0,
            right: home_focus_btn.right + 114.0,
            bottom: body.bottom - 6.0,
        };

        // Stats tab
        let mut stat_toggles = [dummy_rect; 5];
        let chip_w = 52.0;
        for (i, slot) in stat_toggles.iter_mut().enumerate() {
            let x0 = body.left + (i as f32) * (chip_w + 5.0);
            *slot = DipRect {
                left: x0,
                top: body.top,
                right: x0 + chip_w,
                bottom: body.top + 22.0,
            };
        }
        let stat_pill_toggle = DipRect {
            left: body.right - 92.0,
            top: body.top,
            right: body.right,
            bottom: body.top + 22.0,
        };
        let stat_cards_area = DipRect {
            left: body.left,
            top: body.top + 30.0,
            right: body.right,
            bottom: body.bottom,
        };

        // Weather tab
        let weather_toggle = DipRect {
            left: body.left,
            top: body.top,
            right: body.left + 84.0,
            bottom: body.top + 22.0,
        };
        let weather_pill_toggle = DipRect {
            left: weather_toggle.right + 6.0,
            top: body.top,
            right: weather_toggle.right + 96.0,
            bottom: body.top + 22.0,
        };
        let weather_refresh = DipRect {
            left: body.right - 68.0,
            top: body.top,
            right: body.right,
            bottom: body.top + 22.0,
        };
        let weather_city_input = DipRect {
            left: body.left,
            top: body.bottom - 26.0,
            right: body.right - 68.0,
            bottom: body.bottom,
        };
        let weather_city_apply = DipRect {
            left: body.right - 62.0,
            top: body.bottom - 26.0,
            right: body.right,
            bottom: body.bottom,
        };

        // AI & Screen Time tab
        let ai_view_ai = DipRect {
            left: body.left,
            top: body.top,
            right: body.left + 88.0,
            bottom: body.top + 22.0,
        };
        let ai_view_screen = DipRect {
            left: ai_view_ai.right + 6.0,
            top: body.top,
            right: ai_view_ai.right + 102.0,
            bottom: body.top + 22.0,
        };
        let mut ai_budgets = [dummy_rect; 3];
        for (i, slot) in ai_budgets.iter_mut().enumerate() {
            let x0 = body.right - 120.0 + (i as f32) * 41.0;
            *slot = DipRect {
                left: x0,
                top: body.top,
                right: x0 + 37.0,
                bottom: body.top + 22.0,
            };
        }
        let ai_rows_area = DipRect {
            left: body.left,
            top: body.top + 28.0,
            right: body.right,
            bottom: body.bottom,
        };

        // Notif tab
        let notif_popup_toggle = DipRect {
            left: body.left,
            top: body.top,
            right: body.left + 124.0,
            bottom: body.top + 22.0,
        };
        let notif_clear_all = DipRect {
            left: body.right - 76.0,
            top: body.top,
            right: body.right,
            bottom: body.top + 22.0,
        };
        let mut notif_rows = [dummy_rect; 4];
        let mut notif_dismisses = [dummy_rect; 4];
        for i in 0..4 {
            let y0 = body.top + 28.0 + (i as f32) * 35.0;
            notif_rows[i] = DipRect {
                left: body.left,
                top: y0,
                right: body.right,
                bottom: y0 + 31.0,
            };
            notif_dismisses[i] = DipRect {
                left: body.right - 24.0,
                top: y0 + 4.0,
                right: body.right - 4.0,
                bottom: y0 + 27.0,
            };
        }

        // Clip tab
        let clip_capture_toggle = DipRect {
            left: body.left,
            top: body.top,
            right: body.left + 114.0,
            bottom: body.top + 22.0,
        };
        let clip_clear_all = DipRect {
            left: body.right - 68.0,
            top: body.top,
            right: body.right,
            bottom: body.top + 22.0,
        };
        let mut clip_rows = [dummy_rect; 4];
        for i in 0..4 {
            let y0 = body.top + 28.0 + (i as f32) * 29.0;
            clip_rows[i] = DipRect {
                left: body.left,
                top: y0,
                right: body.right,
                bottom: y0 + 26.0,
            };
        }
        let clip_prev_page = DipRect {
            left: body.left,
            top: body.bottom - 18.0,
            right: body.left + 44.0,
            bottom: body.bottom,
        };
        let clip_next_page = DipRect {
            left: body.left + 48.0,
            top: body.bottom - 18.0,
            right: body.left + 92.0,
            bottom: body.bottom,
        };

        // Focus tab
        let mut focus_presets = [dummy_rect; 3];
        for (i, slot) in focus_presets.iter_mut().enumerate() {
            let x0 = home_text_rect.left + (i as f32) * 52.0;
            *slot = DipRect {
                left: x0,
                top: body.top + 58.0,
                right: x0 + 46.0,
                bottom: body.top + 80.0,
            };
        }
        let focus_minus = DipRect {
            left: home_text_rect.left + 162.0,
            top: body.top + 58.0,
            right: home_text_rect.left + 190.0,
            bottom: body.top + 80.0,
        };
        let focus_plus = DipRect {
            left: focus_minus.right + 6.0,
            top: body.top + 58.0,
            right: focus_minus.right + 34.0,
            bottom: body.top + 80.0,
        };
        let focus_toggle = DipRect {
            left: home_text_rect.left,
            top: body.bottom - 34.0,
            right: home_text_rect.left + 92.0,
            bottom: body.bottom - 6.0,
        };
        let focus_reset = DipRect {
            left: focus_toggle.right + 8.0,
            top: body.bottom - 34.0,
            right: focus_toggle.right + 76.0,
            bottom: body.bottom - 6.0,
        };
        let breathe_toggle = DipRect {
            left: focus_reset.right + 8.0,
            top: body.bottom - 34.0,
            right: body.right,
            bottom: body.bottom - 6.0,
        };

        // To-Do tab
        let todo_input = DipRect {
            left: body.left,
            top: body.top,
            right: body.right - 56.0,
            bottom: body.top + 26.0,
        };
        let todo_add_btn = DipRect {
            left: body.right - 50.0,
            top: body.top,
            right: body.right,
            bottom: body.top + 26.0,
        };
        let mut todo_presets = [dummy_rect; 4];
        let preset_w = (body.right - body.left - 18.0) / 4.0;
        for (i, slot) in todo_presets.iter_mut().enumerate() {
            let x0 = body.left + (i as f32) * (preset_w + 6.0);
            *slot = DipRect {
                left: x0,
                top: body.top + 32.0,
                right: x0 + preset_w,
                bottom: body.top + 52.0,
            };
        }
        let mut todo_rows = [dummy_rect; 4];
        let mut todo_checks = [dummy_rect; 4];
        let mut todo_deletes = [dummy_rect; 4];
        for i in 0..4 {
            let y0 = body.top + 58.0 + (i as f32) * 22.0;
            todo_rows[i] = DipRect {
                left: body.left,
                top: y0,
                right: body.right,
                bottom: y0 + 20.0,
            };
            todo_checks[i] = DipRect {
                left: body.left,
                top: y0,
                right: body.right - 24.0,
                bottom: y0 + 20.0,
            };
            todo_deletes[i] = DipRect {
                left: body.right - 22.0,
                top: y0,
                right: body.right,
                bottom: y0 + 20.0,
            };
        }
        let todo_prev_page = DipRect {
            left: body.left,
            top: body.bottom - 18.0,
            right: body.left + 44.0,
            bottom: body.bottom,
        };
        let todo_next_page = DipRect {
            left: body.left + 48.0,
            top: body.bottom - 18.0,
            right: body.left + 92.0,
            bottom: body.bottom,
        };
        let todo_clear_done = DipRect {
            left: body.right - 84.0,
            top: body.bottom - 18.0,
            right: body.right,
            bottom: body.bottom,
        };

        // Calendar tab
        let cal_prev_month = DipRect {
            left: body.left,
            top: body.top,
            right: body.left + 22.0,
            bottom: body.top + 20.0,
        };
        let cal_next_month = DipRect {
            left: body.left + 162.0,
            top: body.top,
            right: body.left + 184.0,
            bottom: body.top + 20.0,
        };
        let cal_grid = DipRect {
            left: body.left,
            top: body.top + 38.0,
            right: body.left + 186.0,
            bottom: body.bottom,
        };
        let cal_right_x = body.left + 198.0;
        let cal_note_input = DipRect {
            left: cal_right_x,
            top: body.bottom - 48.0,
            right: body.right - 44.0,
            bottom: body.bottom - 24.0,
        };
        let cal_note_add = DipRect {
            left: body.right - 40.0,
            top: body.bottom - 48.0,
            right: body.right,
            bottom: body.bottom - 24.0,
        };
        let mut cal_note_deletes = [dummy_rect; 2];
        for (i, slot) in cal_note_deletes.iter_mut().enumerate() {
            let y0 = body.top + 34.0 + (i as f32) * 20.0;
            *slot = DipRect {
                left: body.right - 20.0,
                top: y0,
                right: body.right,
                bottom: y0 + 18.0,
            };
        }
        let mut cal_quick_notes = [dummy_rect; 3];
        let qn_w = (body.right - cal_right_x - 8.0) / 3.0;
        for (i, slot) in cal_quick_notes.iter_mut().enumerate() {
            let x0 = cal_right_x + (i as f32) * (qn_w + 4.0);
            *slot = DipRect {
                left: x0,
                top: body.bottom - 18.0,
                right: x0 + qn_w,
                bottom: body.bottom,
            };
        }

        // Apps tab
        let app_toggle_recent = DipRect {
            left: body.left,
            top: body.top,
            right: body.left + 148.0,
            bottom: body.top + 22.0,
        };
        let app_pin_last = DipRect {
            left: body.right - 110.0,
            top: body.top,
            right: body.right,
            bottom: body.top + 22.0,
        };
        let mut app_tiles = [dummy_rect; 6];
        let mut app_fav_btns = [dummy_rect; 6];
        let tile_w = (body.right - body.left - 8.0) / 2.0;
        let tile_h = 40.0;
        for i in 0..6 {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            let x0 = body.left + col * (tile_w + 8.0);
            let y0 = body.top + 30.0 + row * (tile_h + 6.0);
            app_tiles[i] = DipRect {
                left: x0,
                top: y0,
                right: x0 + tile_w - 26.0,
                bottom: y0 + tile_h,
            };
            app_fav_btns[i] = DipRect {
                left: x0 + tile_w - 26.0,
                top: y0,
                right: x0 + tile_w,
                bottom: y0 + tile_h,
            };
        }

        Self {
            pill,
            radius,
            expand_t,
            pet_center_x,
            pet_center_y,
            pet_scale,
            pet_hit,
            ambient_hit,
            lock_hit,
            reorient_hit,
            collapse_hit,
            tabs,
            body,
            collapsed_media_rect,
            home_text_rect,
            lyrics_rect,
            prev_hit,
            play_pause_hit,
            next_hit,
            home_style_btns,
            home_focus_btn,
            home_breathe_btn,
            stat_toggles,
            stat_pill_toggle,
            stat_cards_area,
            weather_toggle,
            weather_pill_toggle,
            weather_refresh,
            weather_city_input,
            weather_city_apply,
            ai_view_ai,
            ai_view_screen,
            ai_budgets,
            ai_rows_area,
            notif_popup_toggle,
            notif_clear_all,
            notif_rows,
            notif_dismisses,
            clip_capture_toggle,
            clip_clear_all,
            clip_rows,
            clip_prev_page,
            clip_next_page,
            focus_presets,
            focus_minus,
            focus_plus,
            focus_toggle,
            focus_reset,
            breathe_toggle,
            todo_input,
            todo_add_btn,
            todo_presets,
            todo_rows,
            todo_checks,
            todo_deletes,
            todo_prev_page,
            todo_next_page,
            todo_clear_done,
            cal_prev_month,
            cal_next_month,
            cal_grid,
            cal_note_input,
            cal_note_add,
            cal_note_deletes,
            cal_quick_notes,
            app_toggle_recent,
            app_pin_last,
            app_tiles,
            app_fav_btns,
        }
    }

    /// Computes a dynamically sized stat card rectangle for `slot` out of `total` enabled metrics.
    pub fn stat_card_rect(&self, slot: usize, total: usize) -> DipRect {
        let area = self.stat_cards_area;
        let gap = 8.0;
        let total_w = area.right - area.left;
        let total_h = area.bottom - area.top;

        if total <= 3 {
            let cols = total.max(1) as f32;
            let cw = (total_w - gap * (cols - 1.0)) / cols;
            let x0 = area.left + (slot as f32) * (cw + gap);
            DipRect {
                left: x0,
                top: area.top,
                right: x0 + cw,
                bottom: area.bottom,
            }
        } else {
            let row_h = (total_h - gap) * 0.5;
            if total == 4 {
                let col = (slot % 2) as f32;
                let row = (slot / 2) as f32;
                let cw = (total_w - gap) * 0.5;
                let x0 = area.left + col * (cw + gap);
                let y0 = area.top + row * (row_h + gap);
                DipRect {
                    left: x0,
                    top: y0,
                    right: x0 + cw,
                    bottom: y0 + row_h,
                }
            } else if slot < 3 {
                let cw = (total_w - gap * 2.0) / 3.0;
                let x0 = area.left + (slot as f32) * (cw + gap);
                DipRect {
                    left: x0,
                    top: area.top,
                    right: x0 + cw,
                    bottom: area.top + row_h,
                }
            } else {
                let cw = (total_w - gap) * 0.5;
                let col = (slot - 3) as f32;
                let x0 = area.left + col * (cw + gap);
                let y0 = area.top + row_h + gap;
                DipRect {
                    left: x0,
                    top: y0,
                    right: x0 + cw,
                    bottom: y0 + row_h,
                }
            }
        }
    }

    /// Computes a calendar grid cell rectangle (0..41) for a 7x6 calendar.
    pub fn cal_cell(&self, idx: usize) -> DipRect {
        let col = (idx % 7) as f32;
        let row = (idx / 7) as f32;
        let cw = (self.cal_grid.right - self.cal_grid.left) / 7.0;
        let ch = (self.cal_grid.bottom - self.cal_grid.top) / 6.0;
        DipRect {
            left: self.cal_grid.left + col * cw,
            top: self.cal_grid.top + row * ch,
            right: self.cal_grid.left + (col + 1.0) * cw,
            bottom: self.cal_grid.top + (row + 1.0) * ch,
        }
    }

    /// Hit-tests a canvas DIP coordinate against the active mode and tab.
    pub fn hit_test(
        &self,
        mode: IslandMode,
        tab: IslandTab,
        has_media: bool,
        x: f32,
        y: f32,
    ) -> HitZone {
        if !self.pill.contains(x, y) {
            return HitZone::None;
        }
        if mode == IslandMode::Collapsed {
            return HitZone::Island;
        }

        if self.collapse_hit.contains(x, y) {
            return HitZone::CollapseButton;
        }
        if self.reorient_hit.contains(x, y) {
            return HitZone::ReorientButton;
        }
        if self.lock_hit.contains(x, y) {
            return HitZone::LockButton;
        }
        if self.ambient_hit.contains(x, y) {
            return HitZone::AmbientButton;
        }
        for (idx, rect) in self.tabs.iter().enumerate() {
            if rect.contains(x, y) {
                return HitZone::Tab(IslandTab::ALL[idx]);
            }
        }

        match tab {
            IslandTab::Home => {
                if has_media {
                    if self.prev_hit.contains(x, y) {
                        return HitZone::MediaPrev;
                    }
                    if self.play_pause_hit.contains(x, y) {
                        return HitZone::MediaPlayPause;
                    }
                    if self.next_hit.contains(x, y) {
                        return HitZone::MediaNext;
                    }
                } else {
                    for (i, r) in self.home_style_btns.iter().enumerate() {
                        if r.contains(x, y) {
                            return HitZone::HomeStyle(i);
                        }
                    }
                    if self.home_focus_btn.contains(x, y) {
                        return HitZone::HomeStartFocus;
                    }
                    if self.home_breathe_btn.contains(x, y) {
                        return HitZone::HomeBreathe;
                    }
                }
                if self.pet_hit.contains(x, y) {
                    return HitZone::Pet;
                }
            }
            IslandTab::Stats => {
                for (i, r) in self.stat_toggles.iter().enumerate() {
                    if r.contains(x, y) {
                        return HitZone::StatToggle(i);
                    }
                }
                if self.stat_pill_toggle.contains(x, y) {
                    return HitZone::StatPillToggle;
                }
            }
            IslandTab::Weather => {
                if self.weather_toggle.contains(x, y) {
                    return HitZone::WeatherToggle;
                }
                if self.weather_pill_toggle.contains(x, y) {
                    return HitZone::WeatherPillToggle;
                }
                if self.weather_refresh.contains(x, y) {
                    return HitZone::WeatherRefresh;
                }
                if self.weather_city_input.contains(x, y) {
                    return HitZone::WeatherCityInput;
                }
                if self.weather_city_apply.contains(x, y) {
                    return HitZone::WeatherCityApply;
                }
            }
            IslandTab::Ai => {
                if self.ai_view_ai.contains(x, y) {
                    return HitZone::AiViewToggle(AiSubView::AiUsage);
                }
                if self.ai_view_screen.contains(x, y) {
                    return HitZone::AiViewToggle(AiSubView::ScreenTime);
                }
                for (i, r) in self.ai_budgets.iter().enumerate() {
                    if r.contains(x, y) {
                        return HitZone::AiBudget(i);
                    }
                }
            }
            IslandTab::Notif => {
                if self.notif_popup_toggle.contains(x, y) {
                    return HitZone::NotifPopupToggle;
                }
                if self.notif_clear_all.contains(x, y) {
                    return HitZone::NotifClearAll;
                }
                for (i, r) in self.notif_dismisses.iter().enumerate() {
                    if r.contains(x, y) {
                        return HitZone::NotifDismiss(i);
                    }
                }
            }
            IslandTab::Clip => {
                if self.clip_capture_toggle.contains(x, y) {
                    return HitZone::ClipCaptureToggle;
                }
                if self.clip_clear_all.contains(x, y) {
                    return HitZone::ClipClearAll;
                }
                for (i, r) in self.clip_rows.iter().enumerate() {
                    if r.contains(x, y) {
                        return HitZone::ClipCopy(i);
                    }
                }
                if self.clip_prev_page.contains(x, y) {
                    return HitZone::ClipPrevPage;
                }
                if self.clip_next_page.contains(x, y) {
                    return HitZone::ClipNextPage;
                }
            }
            IslandTab::Focus => {
                for (i, r) in self.focus_presets.iter().enumerate() {
                    if r.contains(x, y) {
                        return HitZone::FocusPreset(i);
                    }
                }
                if self.focus_minus.contains(x, y) {
                    return HitZone::FocusMinus;
                }
                if self.focus_plus.contains(x, y) {
                    return HitZone::FocusPlus;
                }
                if self.focus_toggle.contains(x, y) {
                    return HitZone::FocusToggle;
                }
                if self.focus_reset.contains(x, y) {
                    return HitZone::FocusReset;
                }
                if self.breathe_toggle.contains(x, y) {
                    return HitZone::BreatheToggle;
                }
                if self.pet_hit.contains(x, y) {
                    return HitZone::Pet;
                }
            }
            IslandTab::Todo => {
                if self.todo_input.contains(x, y) {
                    return HitZone::TodoInput;
                }
                if self.todo_add_btn.contains(x, y) {
                    return HitZone::TodoAddBtn;
                }
                for (i, r) in self.todo_presets.iter().enumerate() {
                    if r.contains(x, y) {
                        return HitZone::TodoPreset(i);
                    }
                }
                for i in 0..4 {
                    if self.todo_deletes[i].contains(x, y) {
                        return HitZone::TodoDelete(i);
                    }
                    if self.todo_checks[i].contains(x, y) {
                        return HitZone::TodoToggle(i);
                    }
                }
                if self.todo_prev_page.contains(x, y) {
                    return HitZone::TodoPrevPage;
                }
                if self.todo_next_page.contains(x, y) {
                    return HitZone::TodoNextPage;
                }
                if self.todo_clear_done.contains(x, y) {
                    return HitZone::TodoClearDone;
                }
            }
            IslandTab::Calendar => {
                if self.cal_prev_month.contains(x, y) {
                    return HitZone::CalPrevMonth;
                }
                if self.cal_next_month.contains(x, y) {
                    return HitZone::CalNextMonth;
                }
                if self.cal_grid.contains(x, y) {
                    for idx in 0..42 {
                        if self.cal_cell(idx).contains(x, y) {
                            return HitZone::CalDayCell(idx);
                        }
                    }
                }
                if self.cal_note_input.contains(x, y) {
                    return HitZone::CalNoteInput;
                }
                if self.cal_note_add.contains(x, y) {
                    return HitZone::CalNoteAddBtn;
                }
                for (i, r) in self.cal_note_deletes.iter().enumerate() {
                    if r.contains(x, y) {
                        return HitZone::CalNoteDelete(i);
                    }
                }
                for (i, r) in self.cal_quick_notes.iter().enumerate() {
                    if r.contains(x, y) {
                        return HitZone::CalQuickNote(i);
                    }
                }
            }
            IslandTab::Apps => {
                if self.app_toggle_recent.contains(x, y) {
                    return HitZone::AppToggleRecent;
                }
                if self.app_pin_last.contains(x, y) {
                    return HitZone::AppPinLast;
                }
                for i in 0..6 {
                    if self.app_fav_btns[i].contains(x, y) {
                        return HitZone::AppToggleFav(i);
                    }
                    if self.app_tiles[i].contains(x, y) {
                        return HitZone::AppLaunch(i);
                    }
                }
            }
        }

        HitZone::Island
    }
}
