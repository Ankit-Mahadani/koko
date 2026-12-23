use crate::games::GridDir;

/// Display mode of the Dynamic Island pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandMode {
    Collapsed,
    Expanded,
}

/// Top-level tab inside the expanded Dynamic Island (single clean row of 7 tabs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IslandTab {
    Home = 0,
    System = 1,
    Focus = 2,
    Games = 3,
    Ai = 4,
    Dock = 5,
    Dev = 6,
}

impl IslandTab {
    #[allow(dead_code)]
    pub const ALL: [IslandTab; 7] = [
        IslandTab::Home,
        IslandTab::System,
        IslandTab::Focus,
        IslandTab::Games,
        IslandTab::Ai,
        IslandTab::Dock,
        IslandTab::Dev,
    ];

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            IslandTab::Home => "Home",
            IslandTab::System => "Sys",
            IslandTab::Focus => "Focus",
            IslandTab::Games => "Games",
            IslandTab::Ai => "AI",
            IslandTab::Dock => "Dock",
            IslandTab::Dev => "Dev",
        }
    }
}

/// Sub-view inside `Games` tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GamesSubView {
    StarCatch = 0,
    TicTacToe = 1,
    Reaction = 2,
    KokoRun = 3,
    Chess = 4,
    Snake = 5,
    Game2048 = 6,
    Leaderboard = 7,
}

impl GamesSubView {
    pub const ALL: [GamesSubView; 8] = [
        GamesSubView::StarCatch,
        GamesSubView::TicTacToe,
        GamesSubView::Reaction,
        GamesSubView::KokoRun,
        GamesSubView::Chess,
        GamesSubView::Snake,
        GamesSubView::Game2048,
        GamesSubView::Leaderboard,
    ];

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            GamesSubView::StarCatch => "Stars",
            GamesSubView::TicTacToe => "TTT",
            GamesSubView::Reaction => "Reflex",
            GamesSubView::KokoRun => "Run",
            GamesSubView::Chess => "Chess",
            GamesSubView::Snake => "Snake",
            GamesSubView::Game2048 => "2048",
            GamesSubView::Leaderboard => "Ranks",
        }
    }
}

/// Sub-view inside `System` tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemSubView {
    Stats = 0,
    Weather = 1,
    Notif = 2,
    Settings = 3,
}

impl SystemSubView {
    pub const ALL: [SystemSubView; 4] = [
        SystemSubView::Stats,
        SystemSubView::Weather,
        SystemSubView::Notif,
        SystemSubView::Settings,
    ];

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            SystemSubView::Stats => "Stats",
            SystemSubView::Weather => "Weather",
            SystemSubView::Notif => "Notif",
            SystemSubView::Settings => "Settings",
        }
    }
}

/// Sub-view inside `Focus` tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusSubView {
    Timer = 0,
    Todo = 1,
    Calendar = 2,
}

impl FocusSubView {
    pub const ALL: [FocusSubView; 3] = [
        FocusSubView::Timer,
        FocusSubView::Todo,
        FocusSubView::Calendar,
    ];

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            FocusSubView::Timer => "Timer",
            FocusSubView::Todo => "To-Do",
            FocusSubView::Calendar => "Calendar",
        }
    }
}

/// Sub-view inside the `AI` tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiSubView {
    AiUsage,
    ScreenTime,
    Agent,
}

/// Sub-view inside `Dock` tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockSubView {
    Apps = 0,
    Shelf = 1,
    Clip = 2,
}

impl DockSubView {
    pub const ALL: [DockSubView; 3] = [
        DockSubView::Apps,
        DockSubView::Shelf,
        DockSubView::Clip,
    ];

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            DockSubView::Apps => "Apps",
            DockSubView::Shelf => "File Shelf",
            DockSubView::Clip => "Clipboard",
        }
    }
}

/// Time window filter for Screen Time breakdown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenTimeRange {
    Today,
    Week,
    Month,
    Overall,
}

impl ScreenTimeRange {
    pub const ALL: [ScreenTimeRange; 4] = [
        ScreenTimeRange::Today,
        ScreenTimeRange::Week,
        ScreenTimeRange::Month,
        ScreenTimeRange::Overall,
    ];

    pub fn short_label(self) -> &'static str {
        match self {
            ScreenTimeRange::Today => "Today",
            ScreenTimeRange::Week => "1W",
            ScreenTimeRange::Month => "1M",
            ScreenTimeRange::Overall => "All",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            ScreenTimeRange::Today => "Today",
            ScreenTimeRange::Week => "Last 7 Days",
            ScreenTimeRange::Month => "Last 30 Days",
            ScreenTimeRange::Overall => "Overall",
        }
    }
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
    #[allow(dead_code)]
    Tab(IslandTab),
    SubTab(usize),
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaMute,
    AudioOutputCycle,
    NameInput,
    NameSave,
    HomeStyleCycle,
    HomeSkinCycle,
    HomeThemeCycle,
    HomeTalkToggle,
    HomeStartFocus,
    HomeBreathe,
    HomeFeed,
    HomeGameToggle,
    StatToggle(usize),
    StatAlertsToggle,
    StatPillToggle,
    WeatherToggle,
    WeatherPillToggle,
    WeatherRefresh,
    WeatherCityInput,
    WeatherCityApply,
    #[allow(dead_code)]
    AiViewToggle(AiSubView),
    AiBudget(usize),
    ScreenRange(ScreenTimeRange),
    AgentDownload,
    AgentUnload,
    AgentInput,
    AgentMicToggle,
    AgentSend,
    AgentConfirmRun,
    AgentConfirmCancel,
    NotifPopupToggle,
    NotifClearAll,
    NotifDismiss(usize),
    OpenSettingsApp,
    TopIcon(usize),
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
    AppSearch,
    ShelfConvert,
    ShelfClearAll,
    ShelfOpen(usize),
    ShelfCopy(usize),
    ShelfRemove(usize),
    ShelfPrevPage,
    ShelfNextPage,
    DevRepoInput,
    DevRepoApply,
    DevRefresh,
    DevOpenPort(usize),
    DevCheckUpdate,
    UpdateNow,
    UpdateOpenGitHub,
    TttCell(usize),
    TttReset,
    ReactPad,
    RunnerArena,
    RunnerToggle,
    SetInteractFreq(usize),
    SetAddSkinOpen,
    SetAddThemeOpen,
    SetDelSkin,
    SetDelTheme,
    CreatorNameInput,
    CreatorStyleCycle,
    CreatorColor(usize),
    CreatorSave,
    CreatorCancel,
    SetVoiceToggle,
    SetSfxToggle,
    ChessCell(usize),
    ChessEloSet(u16),
    ChessEloDelta(i16),
    ChessStart,
    ChessReset,
    SnakeDir(GridDir),
    SnakeToggle,
    G2048Dir(GridDir),
    G2048Reset,
    LeaderboardClear,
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
pub const TOP_MARGIN_DIP: f32 = 0.0;
pub const PILL_TOP_INSET_DIP: f32 = 0.0;

pub const COLLAPSED_W_DIP: f32 = 152.0;
pub const COLLAPSED_H_DIP: f32 = 36.0;
pub const COLLAPSED_RADIUS_DIP: f32 = 18.0;

pub const COLLAPSED_EYES_W_DIP: f32 = 112.0;
pub const COLLAPSED_EYES_H_DIP: f32 = 32.0;
pub const COLLAPSED_EYES_RADIUS_DIP: f32 = 16.0;

pub const THIN_BAR_W_DIP: f32 = 128.0;
pub const THIN_BAR_H_DIP: f32 = 4.0;
pub const THIN_BAR_RADIUS_DIP: f32 = 2.0;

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

/// Computes collapsed pill width dynamically from the number of enabled metrics (`0..=6`).
pub fn collapsed_metrics_width(enabled_count: usize) -> f32 {
    match enabled_count {
        0 => COLLAPSED_W_DIP,
        1 => 156.0,
        2 => 208.0,
        3 => 264.0,
        4 => 320.0,
        5 => 376.0,
        _ => 436.0,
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
    pub header_search_hit: DipRect,
    pub collapse_hit: DipRect,
    #[allow(dead_code)]
    pub tabs: [DipRect; 7],
    pub top_icons: [DipRect; 16],
    pub sub_tabs: [DipRect; 3],
    pub sys_sub_tabs: [DipRect; 4],
    pub games_sub_tabs: [DipRect; 8],
    pub body: DipRect,
    pub sub_body: DipRect,
    pub collapsed_media_rect: DipRect,
    pub collapsed_play_hit: DipRect,
    // Home tab
    pub home_text_rect: DipRect,
    pub lyrics_rect: DipRect,
    pub prev_hit: DipRect,
    pub play_pause_hit: DipRect,
    pub next_hit: DipRect,
    pub media_mute_hit: DipRect,
    pub audio_out_hit: DipRect,
    pub name_input_rect: DipRect,
    pub name_save_btn: DipRect,
    pub update_primary_btn: DipRect,
    pub update_secondary_btn: DipRect,
    pub home_feed_btn: DipRect,
    pub home_game_btn: DipRect,
    pub game_arena: DipRect,
    // Stats tab
    pub stat_toggles: [DipRect; 6],
    pub stat_alerts_toggle: DipRect,
    pub stat_pill_toggle: DipRect,
    pub stat_cards_area: DipRect,
    // Weather tab
    pub weather_toggle: DipRect,
    pub weather_pill_toggle: DipRect,
    pub weather_refresh: DipRect,
    pub weather_city_input: DipRect,
    pub weather_city_apply: DipRect,
    // AI & Screen Time tab
    #[allow(dead_code)]
    pub ai_view_ai: DipRect,
    #[allow(dead_code)]
    pub ai_view_screen: DipRect,
    #[allow(dead_code)]
    pub ai_view_agent: DipRect,
    pub ai_budgets: [DipRect; 3],
    pub screen_ranges: [DipRect; 4],
    pub ai_rows_area: DipRect,
    pub agent_download_btn: DipRect,
    pub agent_unload_btn: DipRect,
    pub agent_input: DipRect,
    pub agent_mic_btn: DipRect,
    pub agent_send_btn: DipRect,
    pub agent_confirm_run: DipRect,
    pub agent_confirm_cancel: DipRect,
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
    // Shelf tab
    pub app_search_btn: DipRect,
    pub shelf_convert: DipRect,
    pub shelf_clear_all: DipRect,
    pub shelf_rows: [DipRect; 4],
    pub shelf_copies: [DipRect; 4],
    pub shelf_removes: [DipRect; 4],
    pub shelf_prev_page: DipRect,
    pub shelf_next_page: DipRect,
    // Dev tab
    pub dev_repo_input: DipRect,
    pub dev_repo_apply: DipRect,
    pub dev_refresh: DipRect,
    pub dev_update_btn: DipRect,
    pub dev_ports: [DipRect; 6],
    // Games tab
    pub games_arena: DipRect,
    pub games_start_btn: DipRect,
    pub games_feed_btn: DipRect,
    pub ttt_cells: [DipRect; 9],
    pub ttt_reset_btn: DipRect,
    pub react_pad: DipRect,
    pub runner_arena: DipRect,
    pub runner_btn: DipRect,
    pub chess_cells: [DipRect; 64],
    pub chess_elo_bar: DipRect,
    pub chess_elo_minus: DipRect,
    pub chess_elo_plus: DipRect,
    pub chess_elo_presets: [DipRect; 3],
    pub chess_reset_btn: DipRect,
    pub snake_board: DipRect,
    pub g2048_board: DipRect,
    pub game_dpad: [DipRect; 4],
    pub game_side_btn: DipRect,
    pub lb_clear_btn: DipRect,
    // Settings sub-tab (under System)
    pub set_skin_cycle: DipRect,
    pub set_skin_add: DipRect,
    pub set_skin_del: DipRect,
    pub set_theme_cycle: DipRect,
    pub set_theme_add: DipRect,
    pub set_theme_del: DipRect,
    pub set_interact_btns: [DipRect; 4],
    pub set_talk_btn: DipRect,
    pub set_voice_btn: DipRect,
    pub set_sfx_btn: DipRect,
    pub set_ambient_btn: DipRect,
    pub set_style_btn: DipRect,
    pub set_focus_btn: DipRect,
    pub set_breathe_btn: DipRect,
    pub set_feed_btn: DipRect,
    pub set_play_btn: DipRect,
    pub creator_name_input: DipRect,
    pub creator_style_btn: DipRect,
    pub creator_swatches: [DipRect; 8],
    pub creator_save_btn: DipRect,
    pub creator_cancel_btn: DipRect,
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
        let header_search_hit = DipRect {
            left: collapse_hit.left - 24.0,
            top: pill.top + 10.0,
            right: collapse_hit.left - 4.0,
            bottom: pill.top + 30.0,
        };
        let reorient_hit = DipRect {
            left: pill.left + 68.0,
            top: pill.bottom - 32.0,
            right: pill.left + 88.0,
            bottom: pill.bottom - 12.0,
        };
        let lock_hit = DipRect {
            left: pill.left + 44.0,
            top: pill.bottom - 32.0,
            right: pill.left + 64.0,
            bottom: pill.bottom - 12.0,
        };
        let ambient_hit = DipRect {
            left: pill.left + 20.0,
            top: pill.bottom - 32.0,
            right: pill.left + 40.0,
            bottom: pill.bottom - 12.0,
        };

        let dummy_rect = DipRect {
            left: 0.0,
            top: 0.0,
            right: 0.0,
            bottom: 0.0,
        };
        let mut top_icons = [dummy_rect; 16];
        let icons_left = pill.left + 12.0;
        let icons_right = header_search_hit.left - 6.0;
        let icon_gap = 2.0;
        let icon_w = ((icons_right - icons_left) - icon_gap * 15.0) / 16.0;
        for (i, slot) in top_icons.iter_mut().enumerate() {
            let x0 = icons_left + (i as f32) * (icon_w + icon_gap);
            *slot = DipRect {
                left: x0,
                top: pill.top + 10.0,
                right: x0 + icon_w,
                bottom: pill.top + 31.0,
            };
        }
        let mut tabs = [dummy_rect; 7];
        let tab_w = 45.0;
        let tab_gap = 2.5;
        for (i, slot) in tabs.iter_mut().enumerate() {
            let x0 = pill.left + 14.0 + (i as f32) * (tab_w + tab_gap);
            let y0 = pill.top + 10.0;
            *slot = DipRect {
                left: x0,
                top: y0,
                right: x0 + tab_w,
                bottom: y0 + 21.0,
            };
        }

        let body = DipRect {
            left: pill.left + 16.0,
            top: pill.top + 38.0,
            right: pill.right - 16.0,
            bottom: pill.bottom - 12.0,
        };
        let mut sub_tabs = [dummy_rect; 3];
        let sub_w = (body.right - body.left - 12.0) / 3.0;
        for (i, slot) in sub_tabs.iter_mut().enumerate() {
            let x0 = body.left + (i as f32) * (sub_w + 6.0);
            *slot = DipRect {
                left: x0,
                top: body.top,
                right: x0 + sub_w,
                bottom: body.top + 20.0,
            };
        }
        let mut sys_sub_tabs = [dummy_rect; 4];
        let ssub_w = (body.right - body.left - 18.0) / 4.0;
        for (i, slot) in sys_sub_tabs.iter_mut().enumerate() {
            let x0 = body.left + (i as f32) * (ssub_w + 6.0);
            *slot = DipRect {
                left: x0,
                top: body.top,
                right: x0 + ssub_w,
                bottom: body.top + 20.0,
            };
        }
        let mut games_sub_tabs = [dummy_rect; 8];
        let gsub_w = (body.right - body.left - 21.0) / 8.0;
        for (i, slot) in games_sub_tabs.iter_mut().enumerate() {
            let x0 = body.left + (i as f32) * (gsub_w + 3.0);
            *slot = DipRect {
                left: x0,
                top: body.top,
                right: x0 + gsub_w,
                bottom: body.top + 20.0,
            };
        }
        let sub_body = body;

        let collapsed_media_rect = DipRect {
            left: pill.left + 54.0,
            top: pill.top + 9.0,
            right: (pill.right - 14.0).max(pill.left + 58.0),
            bottom: pill.bottom - 8.0,
        };
        let collapsed_play_hit = DipRect {
            left: (pill.right - 35.0).max(pill.left + 58.0),
            top: pill.top + 4.0,
            right: (pill.right - 7.0).max(pill.left + 62.0),
            bottom: (pill.bottom - 4.0).max(pill.top + 12.0),
        };

        // Home tab
        let home_text_rect = DipRect {
            left: pill.left + 94.0,
            top: body.top + 6.0,
            right: body.right,
            bottom: body.bottom,
        };
        let lyrics_rect = DipRect {
            left: home_text_rect.left,
            top: body.top + 52.0,
            right: body.right,
            bottom: body.bottom - 42.0,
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
            left: prev_hit.right + 6.0,
            top: controls_top,
            right: prev_hit.right + 42.0,
            bottom: controls_bottom,
        };
        let next_hit = DipRect {
            left: play_pause_hit.right + 6.0,
            top: controls_top,
            right: play_pause_hit.right + 38.0,
            bottom: controls_bottom,
        };
        let media_mute_hit = DipRect {
            left: next_hit.right + 8.0,
            top: controls_top,
            right: next_hit.right + 72.0,
            bottom: controls_bottom,
        };
        let audio_out_hit = DipRect {
            left: media_mute_hit.right + 6.0,
            top: controls_top,
            right: body.right,
            bottom: controls_bottom,
        };
        let name_input_rect = DipRect {
            left: home_text_rect.left,
            top: body.bottom - 66.0,
            right: body.right - 68.0,
            bottom: body.bottom - 40.0,
        };
        let name_save_btn = DipRect {
            left: body.right - 62.0,
            top: body.bottom - 66.0,
            right: body.right,
            bottom: body.bottom - 40.0,
        };
        let update_primary_btn = DipRect {
            left: home_text_rect.left,
            top: body.bottom - 46.0,
            right: home_text_rect.left + 158.0,
            bottom: body.bottom - 14.0,
        };
        let update_secondary_btn = DipRect {
            left: update_primary_btn.right + 10.0,
            top: body.bottom - 46.0,
            right: body.right,
            bottom: body.bottom - 14.0,
        };
        // Bottom feed/quit bar for Home mini-game mode
        let half_home_w = (body.right - home_text_rect.left - 8.0) / 2.0;
        let home_feed_btn = DipRect {
            left: home_text_rect.left,
            top: body.bottom - 34.0,
            right: home_text_rect.left + half_home_w,
            bottom: body.bottom - 6.0,
        };
        let home_game_btn = DipRect {
            left: home_feed_btn.right + 8.0,
            top: body.bottom - 34.0,
            right: body.right,
            bottom: body.bottom - 6.0,
        };
        let game_arena = DipRect {
            left: home_text_rect.left,
            top: body.top + 30.0,
            right: body.right,
            bottom: body.bottom - 40.0,
        };

        // Stats (under System)
        let mut stat_toggles = [dummy_rect; 6];
        let chip_w = 43.0;
        for (i, slot) in stat_toggles.iter_mut().enumerate() {
            let x0 = sub_body.left + (i as f32) * (chip_w + 3.0);
            *slot = DipRect {
                left: x0,
                top: sub_body.top,
                right: x0 + chip_w,
                bottom: sub_body.top + 22.0,
            };
        }
        let stat_alerts_toggle = DipRect {
            left: sub_body.left + 279.0,
            top: sub_body.top,
            right: sub_body.left + 344.0,
            bottom: sub_body.top + 22.0,
        };
        let stat_pill_toggle = DipRect {
            left: sub_body.right - 74.0,
            top: sub_body.top,
            right: sub_body.right,
            bottom: sub_body.top + 22.0,
        };
        let stat_cards_area = DipRect {
            left: sub_body.left,
            top: sub_body.top + 28.0,
            right: sub_body.right,
            bottom: sub_body.bottom,
        };

        // Weather (under System)
        let weather_toggle = DipRect {
            left: sub_body.left,
            top: sub_body.top,
            right: sub_body.left + 84.0,
            bottom: sub_body.top + 22.0,
        };
        let weather_pill_toggle = DipRect {
            left: weather_toggle.right + 6.0,
            top: sub_body.top,
            right: weather_toggle.right + 96.0,
            bottom: sub_body.top + 22.0,
        };
        let weather_refresh = DipRect {
            left: sub_body.right - 68.0,
            top: sub_body.top,
            right: sub_body.right,
            bottom: sub_body.top + 22.0,
        };
        let weather_city_input = DipRect {
            left: sub_body.left,
            top: sub_body.bottom - 26.0,
            right: sub_body.right - 68.0,
            bottom: sub_body.bottom,
        };
        let weather_city_apply = DipRect {
            left: sub_body.right - 62.0,
            top: sub_body.bottom - 26.0,
            right: sub_body.right,
            bottom: sub_body.bottom,
        };

        // AI & Screen Time tab (uses full `body` top!)
        let ai_view_ai = DipRect {
            left: body.left,
            top: body.top,
            right: body.left + 80.0,
            bottom: body.top + 22.0,
        };
        let ai_view_screen = DipRect {
            left: ai_view_ai.right + 5.0,
            top: body.top,
            right: ai_view_ai.right + 90.0,
            bottom: body.top + 22.0,
        };
        let ai_view_agent = DipRect {
            left: ai_view_screen.right + 5.0,
            top: body.top,
            right: ai_view_screen.right + 62.0,
            bottom: body.top + 22.0,
        };
        let agent_download_btn = DipRect {
            left: body.right - 98.0,
            top: body.top + 30.0,
            right: body.right - 6.0,
            bottom: body.top + 52.0,
        };
        let agent_unload_btn = DipRect {
            left: body.right - 56.0,
            top: body.top + 30.0,
            right: body.right - 6.0,
            bottom: body.top + 52.0,
        };
        let agent_input = DipRect {
            left: body.left,
            top: body.bottom - 26.0,
            right: body.right - 108.0,
            bottom: body.bottom - 2.0,
        };
        let agent_mic_btn = DipRect {
            left: agent_input.right + 5.0,
            top: body.bottom - 26.0,
            right: agent_input.right + 46.0,
            bottom: body.bottom - 2.0,
        };
        let agent_send_btn = DipRect {
            left: agent_mic_btn.right + 5.0,
            top: body.bottom - 26.0,
            right: body.right,
            bottom: body.bottom - 2.0,
        };
        let agent_confirm_cancel = DipRect {
            left: body.right - 58.0,
            top: body.bottom - 56.0,
            right: body.right - 6.0,
            bottom: body.bottom - 34.0,
        };
        let agent_confirm_run = DipRect {
            left: agent_confirm_cancel.left - 48.0,
            top: body.bottom - 56.0,
            right: agent_confirm_cancel.left - 4.0,
            bottom: body.bottom - 34.0,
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
        let mut screen_ranges = [dummy_rect; 4];
        const RANGE_W: [f32; 4] = [48.0, 34.0, 34.0, 34.0];
        let mut rx = body.right - 162.0;
        for (i, slot) in screen_ranges.iter_mut().enumerate() {
            let w = RANGE_W[i];
            *slot = DipRect {
                left: rx,
                top: body.top,
                right: rx + w,
                bottom: body.top + 22.0,
            };
            rx += w + 4.0;
        }
        let ai_rows_area = DipRect {
            left: body.left,
            top: body.top + 28.0,
            right: body.right,
            bottom: body.bottom,
        };

        // Notif (under System)
        let notif_popup_toggle = DipRect {
            left: sub_body.left,
            top: sub_body.top,
            right: sub_body.left + 124.0,
            bottom: sub_body.top + 22.0,
        };
        let notif_clear_all = DipRect {
            left: sub_body.right - 76.0,
            top: sub_body.top,
            right: sub_body.right,
            bottom: sub_body.top + 22.0,
        };
        let mut notif_rows = [dummy_rect; 4];
        let mut notif_dismisses = [dummy_rect; 4];
        for i in 0..4 {
            let y0 = sub_body.top + 28.0 + (i as f32) * 43.0;
            notif_rows[i] = DipRect {
                left: sub_body.left,
                top: y0,
                right: sub_body.right,
                bottom: y0 + 38.0,
            };
            notif_dismisses[i] = DipRect {
                left: sub_body.right - 24.0,
                top: y0 + 8.0,
                right: sub_body.right - 4.0,
                bottom: y0 + 30.0,
            };
        }

        // Clip (under Dock)
        let clip_capture_toggle = DipRect {
            left: sub_body.left,
            top: sub_body.top,
            right: sub_body.left + 114.0,
            bottom: sub_body.top + 22.0,
        };
        let clip_clear_all = DipRect {
            left: sub_body.right - 68.0,
            top: sub_body.top,
            right: sub_body.right,
            bottom: sub_body.top + 22.0,
        };
        let mut clip_rows = [dummy_rect; 4];
        for i in 0..4 {
            let y0 = sub_body.top + 26.0 + (i as f32) * 28.0;
            clip_rows[i] = DipRect {
                left: sub_body.left,
                top: y0,
                right: sub_body.right,
                bottom: y0 + 25.0,
            };
        }
        let clip_prev_page = DipRect {
            left: sub_body.left,
            top: sub_body.bottom - 18.0,
            right: sub_body.left + 44.0,
            bottom: sub_body.bottom,
        };
        let clip_next_page = DipRect {
            left: sub_body.left + 48.0,
            top: sub_body.bottom - 18.0,
            right: sub_body.left + 92.0,
            bottom: sub_body.bottom,
        };

        // Focus Timer (under Focus)
        let mut focus_presets = [dummy_rect; 3];
        for (i, slot) in focus_presets.iter_mut().enumerate() {
            let x0 = home_text_rect.left + (i as f32) * 52.0;
            *slot = DipRect {
                left: x0,
                top: sub_body.top + 56.0,
                right: x0 + 46.0,
                bottom: sub_body.top + 78.0,
            };
        }
        let focus_minus = DipRect {
            left: home_text_rect.left + 162.0,
            top: sub_body.top + 56.0,
            right: home_text_rect.left + 190.0,
            bottom: sub_body.top + 78.0,
        };
        let focus_plus = DipRect {
            left: focus_minus.right + 6.0,
            top: sub_body.top + 56.0,
            right: focus_minus.right + 34.0,
            bottom: sub_body.top + 78.0,
        };
        let focus_toggle = DipRect {
            left: home_text_rect.left,
            top: sub_body.bottom - 32.0,
            right: home_text_rect.left + 92.0,
            bottom: sub_body.bottom - 4.0,
        };
        let focus_reset = DipRect {
            left: focus_toggle.right + 8.0,
            top: sub_body.bottom - 32.0,
            right: focus_toggle.right + 76.0,
            bottom: sub_body.bottom - 4.0,
        };
        let breathe_toggle = DipRect {
            left: focus_reset.right + 8.0,
            top: sub_body.bottom - 32.0,
            right: sub_body.right,
            bottom: sub_body.bottom - 4.0,
        };

        // To-Do (under Focus)
        let todo_input = DipRect {
            left: sub_body.left,
            top: sub_body.top,
            right: sub_body.right - 56.0,
            bottom: sub_body.top + 24.0,
        };
        let todo_add_btn = DipRect {
            left: sub_body.right - 50.0,
            top: sub_body.top,
            right: sub_body.right,
            bottom: sub_body.top + 24.0,
        };
        let mut todo_presets = [dummy_rect; 4];
        let preset_w = (sub_body.right - sub_body.left - 18.0) / 4.0;
        for (i, slot) in todo_presets.iter_mut().enumerate() {
            let x0 = sub_body.left + (i as f32) * (preset_w + 6.0);
            *slot = DipRect {
                left: x0,
                top: sub_body.top + 29.0,
                right: x0 + preset_w,
                bottom: sub_body.top + 48.0,
            };
        }
        let mut todo_rows = [dummy_rect; 4];
        let mut todo_checks = [dummy_rect; 4];
        let mut todo_deletes = [dummy_rect; 4];
        for i in 0..4 {
            let y0 = sub_body.top + 54.0 + (i as f32) * 21.0;
            todo_rows[i] = DipRect {
                left: sub_body.left,
                top: y0,
                right: sub_body.right,
                bottom: y0 + 19.0,
            };
            todo_checks[i] = DipRect {
                left: sub_body.left,
                top: y0,
                right: sub_body.right - 24.0,
                bottom: y0 + 19.0,
            };
            todo_deletes[i] = DipRect {
                left: sub_body.right - 22.0,
                top: y0,
                right: sub_body.right,
                bottom: y0 + 19.0,
            };
        }
        let todo_prev_page = DipRect {
            left: sub_body.left,
            top: sub_body.bottom - 18.0,
            right: sub_body.left + 44.0,
            bottom: sub_body.bottom,
        };
        let todo_next_page = DipRect {
            left: sub_body.left + 48.0,
            top: sub_body.bottom - 18.0,
            right: sub_body.left + 92.0,
            bottom: sub_body.bottom,
        };
        let todo_clear_done = DipRect {
            left: sub_body.right - 84.0,
            top: sub_body.bottom - 18.0,
            right: sub_body.right,
            bottom: sub_body.bottom,
        };

        // Calendar (under Focus)
        let cal_prev_month = DipRect {
            left: sub_body.left,
            top: sub_body.top,
            right: sub_body.left + 22.0,
            bottom: sub_body.top + 20.0,
        };
        let cal_next_month = DipRect {
            left: sub_body.left + 162.0,
            top: sub_body.top,
            right: sub_body.left + 184.0,
            bottom: sub_body.top + 20.0,
        };
        let cal_grid = DipRect {
            left: sub_body.left,
            top: sub_body.top + 36.0,
            right: sub_body.left + 186.0,
            bottom: sub_body.bottom,
        };
        let cal_right_x = sub_body.left + 198.0;
        let cal_note_input = DipRect {
            left: cal_right_x,
            top: sub_body.bottom - 46.0,
            right: sub_body.right - 44.0,
            bottom: sub_body.bottom - 23.0,
        };
        let cal_note_add = DipRect {
            left: sub_body.right - 40.0,
            top: sub_body.bottom - 46.0,
            right: sub_body.right,
            bottom: sub_body.bottom - 23.0,
        };
        let mut cal_note_deletes = [dummy_rect; 2];
        for (i, slot) in cal_note_deletes.iter_mut().enumerate() {
            let y0 = sub_body.top + 32.0 + (i as f32) * 19.0;
            *slot = DipRect {
                left: sub_body.right - 20.0,
                top: y0,
                right: sub_body.right,
                bottom: y0 + 17.0,
            };
        }
        let mut cal_quick_notes = [dummy_rect; 3];
        let qn_w = (sub_body.right - cal_right_x - 8.0) / 3.0;
        for (i, slot) in cal_quick_notes.iter_mut().enumerate() {
            let x0 = cal_right_x + (i as f32) * (qn_w + 4.0);
            *slot = DipRect {
                left: x0,
                top: sub_body.bottom - 18.0,
                right: x0 + qn_w,
                bottom: sub_body.bottom,
            };
        }

        // Apps (under Dock)
        let app_toggle_recent = DipRect {
            left: sub_body.left,
            top: sub_body.top,
            right: sub_body.left + 148.0,
            bottom: sub_body.top + 22.0,
        };
        let app_pin_last = DipRect {
            left: sub_body.right - 110.0,
            top: sub_body.top,
            right: sub_body.right,
            bottom: sub_body.top + 22.0,
        };
        let app_search_btn = DipRect {
            left: app_pin_last.left - 70.0,
            top: sub_body.top,
            right: app_pin_last.left - 6.0,
            bottom: sub_body.top + 22.0,
        };
        let mut app_tiles = [dummy_rect; 6];
        let mut app_fav_btns = [dummy_rect; 6];
        let tile_w = (sub_body.right - sub_body.left - 8.0) / 2.0;
        let tile_h = 37.0;
        for i in 0..6 {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            let x0 = sub_body.left + col * (tile_w + 8.0);
            let y0 = sub_body.top + 27.0 + row * (tile_h + 5.0);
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

        // Shelf (under Dock)
        let shelf_clear_all = DipRect {
            left: sub_body.right - 68.0,
            top: sub_body.top,
            right: sub_body.right,
            bottom: sub_body.top + 22.0,
        };
        let shelf_convert = DipRect {
            left: shelf_clear_all.left - 76.0,
            top: sub_body.top,
            right: shelf_clear_all.left - 6.0,
            bottom: sub_body.top + 22.0,
        };
        let mut shelf_rows = [dummy_rect; 4];
        let mut shelf_copies = [dummy_rect; 4];
        let mut shelf_removes = [dummy_rect; 4];
        for i in 0..4 {
            let y0 = sub_body.top + 26.0 + (i as f32) * 28.0;
            shelf_rows[i] = DipRect {
                left: sub_body.left,
                top: y0,
                right: sub_body.right - 66.0,
                bottom: y0 + 25.0,
            };
            shelf_copies[i] = DipRect {
                left: sub_body.right - 62.0,
                top: y0,
                right: sub_body.right - 26.0,
                bottom: y0 + 25.0,
            };
            shelf_removes[i] = DipRect {
                left: sub_body.right - 22.0,
                top: y0,
                right: sub_body.right,
                bottom: y0 + 25.0,
            };
        }
        let shelf_prev_page = DipRect {
            left: sub_body.left,
            top: sub_body.bottom - 18.0,
            right: sub_body.left + 44.0,
            bottom: sub_body.bottom,
        };
        let shelf_next_page = DipRect {
            left: sub_body.left + 48.0,
            top: sub_body.bottom - 18.0,
            right: sub_body.left + 92.0,
            bottom: sub_body.bottom,
        };

        // Dev tab (uses full `body` top!)
        let dev_repo_input = DipRect {
            left: body.left,
            top: body.top,
            right: body.right - 122.0,
            bottom: body.top + 22.0,
        };
        let dev_repo_apply = DipRect {
            left: body.right - 116.0,
            top: body.top,
            right: body.right - 66.0,
            bottom: body.top + 22.0,
        };
        let dev_refresh = DipRect {
            left: body.right - 60.0,
            top: body.top,
            right: body.right,
            bottom: body.top + 22.0,
        };
        let dev_update_btn = DipRect {
            left: body.right - 122.0,
            top: body.top + 36.0,
            right: body.right - 8.0,
            bottom: body.top + 66.0,
        };
        let mut dev_ports = [dummy_rect; 6];
        let port_w = (body.right - body.left - 12.0) / 3.0;
        let port_h = 30.0;
        for i in 0..6 {
            let col = (i % 3) as f32;
            let row = (i / 3) as f32;
            let x0 = body.left + col * (port_w + 6.0);
            let y0 = body.top + 106.0 + row * (port_h + 6.0);
            dev_ports[i] = DipRect {
                left: x0,
                top: y0,
                right: x0 + port_w,
                bottom: y0 + port_h,
            };
        }

        // Games tab (leaves left side `26..98` open for Koko, clears games_sub_tabs at top)
        let games_arena = DipRect {
            left: home_text_rect.left,
            top: sub_body.top + 48.0,
            right: body.right,
            bottom: body.bottom - 34.0,
        };
        let games_feed_btn = DipRect {
            left: home_text_rect.left,
            top: body.bottom - 28.0,
            right: home_text_rect.left + 112.0,
            bottom: body.bottom - 4.0,
        };
        let games_start_btn = DipRect {
            left: games_feed_btn.right + 8.0,
            top: body.bottom - 28.0,
            right: body.right,
            bottom: body.bottom - 4.0,
        };
        let mut ttt_cells = [dummy_rect; 9];
        let cell_sz = 42.0;
        let cell_gap = 5.0;
        for i in 0..9 {
            let col = (i % 3) as f32;
            let row = (i / 3) as f32;
            let x0 = home_text_rect.left + 6.0 + col * (cell_sz + cell_gap);
            let y0 = sub_body.top + 10.0 + row * (cell_sz + cell_gap);
            ttt_cells[i] = DipRect {
                left: x0,
                top: y0,
                right: x0 + cell_sz,
                bottom: y0 + cell_sz,
            };
        }
        let ttt_reset_btn = DipRect {
            left: home_text_rect.left + 154.0,
            top: body.bottom - 34.0,
            right: body.right,
            bottom: body.bottom - 6.0,
        };
        let react_pad = DipRect {
            left: home_text_rect.left,
            top: sub_body.top + 24.0,
            right: body.right,
            bottom: body.bottom - 6.0,
        };
        let runner_arena = games_arena;
        let runner_btn = DipRect {
            left: home_text_rect.left,
            top: body.bottom - 28.0,
            right: body.right,
            bottom: body.bottom - 4.0,
        };
        let mut chess_cells = [dummy_rect; 64];
        let sq = 20.5;
        for row in 0..8 {
            for col in 0..8 {
                let x0 = home_text_rect.left + 2.0 + (col as f32) * sq;
                let y0 = sub_body.top + 2.0 + (row as f32) * sq;
                chess_cells[row * 8 + col] = DipRect {
                    left: x0,
                    top: y0,
                    right: x0 + sq,
                    bottom: y0 + sq,
                };
            }
        }
        let chess_info_left = home_text_rect.left + 178.0;
        let chess_elo_minus = DipRect {
            left: chess_info_left,
            top: sub_body.top + 54.0,
            right: chess_info_left + 20.0,
            bottom: sub_body.top + 78.0,
        };
        let chess_elo_bar = DipRect {
            left: chess_info_left + 24.0,
            top: sub_body.top + 52.0,
            right: body.right - 24.0,
            bottom: sub_body.top + 80.0,
        };
        let chess_elo_plus = DipRect {
            left: body.right - 20.0,
            top: sub_body.top + 54.0,
            right: body.right,
            bottom: sub_body.top + 78.0,
        };
        let mut chess_elo_presets = [dummy_rect; 3];
        let preset_w = (body.right - chess_info_left - 10.0) / 3.0;
        for (i, slot) in chess_elo_presets.iter_mut().enumerate() {
            let x0 = chess_info_left + (i as f32) * (preset_w + 5.0);
            *slot = DipRect {
                left: x0,
                top: sub_body.top + 86.0,
                right: x0 + preset_w,
                bottom: sub_body.top + 108.0,
            };
        }
        let chess_reset_btn = DipRect {
            left: chess_info_left,
            top: body.bottom - 34.0,
            right: body.right,
            bottom: body.bottom - 6.0,
        };
        let snake_board = DipRect {
            left: home_text_rect.left + 2.0,
            top: sub_body.top + 2.0,
            right: home_text_rect.left + 167.6,
            bottom: sub_body.top + 167.6,
        };
        let g2048_board = DipRect {
            left: home_text_rect.left + 2.0,
            top: sub_body.top + 2.0,
            right: home_text_rect.left + 166.0,
            bottom: sub_body.top + 166.0,
        };
        let dpad_cx = (chess_info_left + body.right) * 0.5;
        let dpad_cy = sub_body.top + 92.0;
        let db = 24.0;
        let game_dpad = [
            // Up, Right, Down, Left
            DipRect {
                left: dpad_cx - db * 0.5,
                top: dpad_cy - db * 1.15,
                right: dpad_cx + db * 0.5,
                bottom: dpad_cy - db * 0.15,
            },
            DipRect {
                left: dpad_cx + db * 0.55,
                top: dpad_cy - db * 0.5,
                right: dpad_cx + db * 1.55,
                bottom: dpad_cy + db * 0.5,
            },
            DipRect {
                left: dpad_cx - db * 0.5,
                top: dpad_cy + db * 0.15,
                right: dpad_cx + db * 0.5,
                bottom: dpad_cy + db * 1.15,
            },
            DipRect {
                left: dpad_cx - db * 1.55,
                top: dpad_cy - db * 0.5,
                right: dpad_cx - db * 0.55,
                bottom: dpad_cy + db * 0.5,
            },
        ];
        let game_side_btn = chess_reset_btn;
        let lb_clear_btn = DipRect {
            left: body.right - 64.0,
            top: sub_body.top + 2.0,
            right: body.right,
            bottom: sub_body.top + 22.0,
        };

        // Settings sub-tab (under System, uses full `sub_body` width)
        let set_skin_cycle = DipRect {
            left: sub_body.left,
            top: sub_body.top + 2.0,
            right: sub_body.right - 134.0,
            bottom: sub_body.top + 26.0,
        };
        let set_skin_add = DipRect {
            left: set_skin_cycle.right + 6.0,
            top: sub_body.top + 2.0,
            right: sub_body.right - 50.0,
            bottom: sub_body.top + 26.0,
        };
        let set_skin_del = DipRect {
            left: set_skin_add.right + 6.0,
            top: sub_body.top + 2.0,
            right: sub_body.right,
            bottom: sub_body.top + 26.0,
        };

        let set_theme_cycle = DipRect {
            left: sub_body.left,
            top: sub_body.top + 30.0,
            right: sub_body.right - 134.0,
            bottom: sub_body.top + 54.0,
        };
        let set_theme_add = DipRect {
            left: set_theme_cycle.right + 6.0,
            top: sub_body.top + 30.0,
            right: sub_body.right - 50.0,
            bottom: sub_body.top + 54.0,
        };
        let set_theme_del = DipRect {
            left: set_theme_add.right + 6.0,
            top: sub_body.top + 30.0,
            right: sub_body.right,
            bottom: sub_body.top + 54.0,
        };

        let mut set_interact_btns = [dummy_rect; 4];
        let interact_x0 = sub_body.left + 84.0;
        let interact_w = (sub_body.right - interact_x0 - 15.0) / 4.0;
        for (i, slot) in set_interact_btns.iter_mut().enumerate() {
            let x0 = interact_x0 + (i as f32) * (interact_w + 5.0);
            *slot = DipRect {
                left: x0,
                top: sub_body.top + 60.0,
                right: x0 + interact_w,
                bottom: sub_body.top + 84.0,
            };
        }

        let tog5_w = (sub_body.right - sub_body.left - 20.0) / 5.0;
        let set_talk_btn = DipRect {
            left: sub_body.left,
            top: sub_body.top + 92.0,
            right: sub_body.left + tog5_w,
            bottom: sub_body.top + 116.0,
        };
        let set_voice_btn = DipRect {
            left: set_talk_btn.right + 5.0,
            top: sub_body.top + 92.0,
            right: set_talk_btn.right + 5.0 + tog5_w,
            bottom: sub_body.top + 116.0,
        };
        let set_sfx_btn = DipRect {
            left: set_voice_btn.right + 5.0,
            top: sub_body.top + 92.0,
            right: set_voice_btn.right + 5.0 + tog5_w,
            bottom: sub_body.top + 116.0,
        };
        let set_ambient_btn = DipRect {
            left: set_sfx_btn.right + 5.0,
            top: sub_body.top + 92.0,
            right: set_sfx_btn.right + 5.0 + tog5_w,
            bottom: sub_body.top + 116.0,
        };
        let set_style_btn = DipRect {
            left: set_ambient_btn.right + 5.0,
            top: sub_body.top + 92.0,
            right: sub_body.right,
            bottom: sub_body.top + 116.0,
        };

        let act4_w = (sub_body.right - sub_body.left - 18.0) / 4.0;
        let set_focus_btn = DipRect {
            left: sub_body.left,
            top: sub_body.top + 124.0,
            right: sub_body.left + act4_w,
            bottom: sub_body.top + 148.0,
        };
        let set_breathe_btn = DipRect {
            left: set_focus_btn.right + 6.0,
            top: sub_body.top + 124.0,
            right: set_focus_btn.right + 6.0 + act4_w,
            bottom: sub_body.top + 148.0,
        };
        let set_feed_btn = DipRect {
            left: set_breathe_btn.right + 6.0,
            top: sub_body.top + 124.0,
            right: set_breathe_btn.right + 6.0 + act4_w,
            bottom: sub_body.top + 148.0,
        };
        let set_play_btn = DipRect {
            left: set_feed_btn.right + 6.0,
            top: sub_body.top + 124.0,
            right: sub_body.right,
            bottom: sub_body.top + 148.0,
        };

        let creator_name_input = DipRect {
            left: sub_body.left,
            top: sub_body.top + 32.0,
            right: sub_body.right - 146.0,
            bottom: sub_body.top + 60.0,
        };
        let creator_style_btn = DipRect {
            left: creator_name_input.right + 8.0,
            top: sub_body.top + 32.0,
            right: sub_body.right,
            bottom: sub_body.top + 60.0,
        };
        let mut creator_swatches = [dummy_rect; 8];
        let sw_w = (sub_body.right - sub_body.left - 35.0) / 8.0;
        for (i, slot) in creator_swatches.iter_mut().enumerate() {
            let x0 = sub_body.left + (i as f32) * (sw_w + 5.0);
            *slot = DipRect {
                left: x0,
                top: sub_body.top + 76.0,
                right: x0 + sw_w,
                bottom: sub_body.top + 106.0,
            };
        }
        let creator_cancel_btn = DipRect {
            left: sub_body.right - 178.0,
            top: sub_body.top + 124.0,
            right: sub_body.right - 94.0,
            bottom: sub_body.top + 152.0,
        };
        let creator_save_btn = DipRect {
            left: sub_body.right - 88.0,
            top: sub_body.top + 124.0,
            right: sub_body.right,
            bottom: sub_body.top + 152.0,
        };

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
            header_search_hit,
            collapse_hit,
            tabs,
            top_icons,
            sub_tabs,
            sys_sub_tabs,
            games_sub_tabs,
            body,
            sub_body,
            collapsed_media_rect,
            collapsed_play_hit,
            home_text_rect,
            lyrics_rect,
            prev_hit,
            play_pause_hit,
            next_hit,
            media_mute_hit,
            audio_out_hit,
            name_input_rect,
            name_save_btn,
            update_primary_btn,
            update_secondary_btn,
            home_feed_btn,
            home_game_btn,
            game_arena,
            stat_toggles,
            stat_alerts_toggle,
            stat_pill_toggle,
            stat_cards_area,
            weather_toggle,
            weather_pill_toggle,
            weather_refresh,
            weather_city_input,
            weather_city_apply,
            ai_view_ai,
            ai_view_screen,
            ai_view_agent,
            ai_budgets,
            screen_ranges,
            ai_rows_area,
            agent_download_btn,
            agent_unload_btn,
            agent_input,
            agent_mic_btn,
            agent_send_btn,
            agent_confirm_run,
            agent_confirm_cancel,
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
            app_search_btn,
            app_tiles,
            app_fav_btns,
            shelf_convert,
            shelf_clear_all,
            shelf_rows,
            shelf_copies,
            shelf_removes,
            shelf_prev_page,
            shelf_next_page,
            dev_repo_input,
            dev_repo_apply,
            dev_refresh,
            dev_update_btn,
            dev_ports,
            games_arena,
            games_start_btn,
            games_feed_btn,
            ttt_cells,
            ttt_reset_btn,
            react_pad,
            runner_arena,
            runner_btn,
            chess_cells,
            chess_elo_bar,
            chess_elo_minus,
            chess_elo_plus,
            chess_elo_presets,
            chess_reset_btn,
            snake_board,
            g2048_board,
            game_dpad,
            game_side_btn,
            lb_clear_btn,
            set_skin_cycle,
            set_skin_add,
            set_skin_del,
            set_theme_cycle,
            set_theme_add,
            set_theme_del,
            set_interact_btns,
            set_talk_btn,
            set_voice_btn,
            set_sfx_btn,
            set_ambient_btn,
            set_style_btn,
            set_focus_btn,
            set_breathe_btn,
            set_feed_btn,
            set_play_btn,
            creator_name_input,
            creator_style_btn,
            creator_swatches,
            creator_save_btn,
            creator_cancel_btn,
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
            } else if total >= 6 {
                let col = (slot % 3) as f32;
                let row = (slot / 3) as f32;
                let cw = (total_w - gap * 2.0) / 3.0;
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

    /// Hit-tests a canvas DIP coordinate against the active mode, tab, and sub-view.
    #[allow(clippy::too_many_arguments)]
    pub fn hit_test(
        &self,
        mode: IslandMode,
        tab: IslandTab,
        sys_sub_view: SystemSubView,
        focus_sub_view: FocusSubView,
        games_sub_view: GamesSubView,
        ai_sub_view: AiSubView,
        dock_sub_view: DockSubView,
        has_media: bool,
        onboarding: bool,
        update_required: bool,
        mini_game_active: bool,
        chess_started: bool,
        settings_creator_open: bool,
        x: f32,
        y: f32,
    ) -> HitZone {
        if !self.pill.contains(x, y) {
            return HitZone::None;
        }
        if update_required {
            if self.update_primary_btn.contains(x, y) {
                return HitZone::UpdateNow;
            }
            if self.update_secondary_btn.contains(x, y) {
                return HitZone::UpdateOpenGitHub;
            }
            return HitZone::Island;
        }
        if mode == IslandMode::Collapsed {
            if has_media
                && (self.pill.right - self.pill.left) >= 240.0
                && self.collapsed_play_hit.contains(x, y)
            {
                return HitZone::MediaPlayPause;
            }
            return HitZone::Island;
        }

        if self.header_search_hit.contains(x, y) {
            return HitZone::AppSearch;
        }
        if self.collapse_hit.contains(x, y) {
            return HitZone::CollapseButton;
        }
        if tab == IslandTab::Home {
            if self.reorient_hit.contains(x, y) {
                return HitZone::ReorientButton;
            }
            if self.lock_hit.contains(x, y) {
                return HitZone::LockButton;
            }
            if self.ambient_hit.contains(x, y) {
                return HitZone::AmbientButton;
            }
        }
        for (idx, rect) in self.top_icons.iter().enumerate() {
            if rect.contains(x, y) {
                return HitZone::TopIcon(idx);
            }
        }
        if tab == IslandTab::Games {
            for (idx, rect) in self.games_sub_tabs.iter().enumerate() {
                if rect.contains(x, y) {
                    return HitZone::SubTab(idx);
                }
            }
        } else if tab == IslandTab::System {
            for (idx, rect) in self.sys_sub_tabs.iter().enumerate() {
                if rect.contains(x, y) {
                    return HitZone::SubTab(idx);
                }
            }
        } else if matches!(tab, IslandTab::Focus | IslandTab::Dock) {
            for (idx, rect) in self.sub_tabs.iter().enumerate() {
                if rect.contains(x, y) {
                    return HitZone::SubTab(idx);
                }
            }
        }

        match tab {
            IslandTab::Home => {
                if onboarding {
                    if self.name_input_rect.contains(x, y) {
                        return HitZone::NameInput;
                    }
                    if self.name_save_btn.contains(x, y) {
                        return HitZone::NameSave;
                    }
                } else if mini_game_active {
                    if self.home_game_btn.contains(x, y) {
                        return HitZone::HomeGameToggle;
                    }
                    if self.home_feed_btn.contains(x, y) {
                        return HitZone::HomeFeed;
                    }
                } else if has_media {
                    if self.prev_hit.contains(x, y) {
                        return HitZone::MediaPrev;
                    }
                    if self.play_pause_hit.contains(x, y) {
                        return HitZone::MediaPlayPause;
                    }
                    if self.next_hit.contains(x, y) {
                        return HitZone::MediaNext;
                    }
                    if self.media_mute_hit.contains(x, y) {
                        return HitZone::MediaMute;
                    }
                    if self.audio_out_hit.contains(x, y) {
                        return HitZone::AudioOutputCycle;
                    }
                }
                if self.pet_hit.contains(x, y) {
                    return HitZone::Pet;
                }
            }
            IslandTab::System => match sys_sub_view {
                SystemSubView::Stats => {
                    for (i, r) in self.stat_toggles.iter().enumerate() {
                        if r.contains(x, y) {
                            return HitZone::StatToggle(i);
                        }
                    }
                    if self.stat_alerts_toggle.contains(x, y) {
                        return HitZone::StatAlertsToggle;
                    }
                    if self.stat_pill_toggle.contains(x, y) {
                        return HitZone::StatPillToggle;
                    }
                }
                SystemSubView::Weather => {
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
                SystemSubView::Notif => {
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
                SystemSubView::Settings => {
                    let card_l = self.sub_body.left + 12.0;
                    let card_r = self.sub_body.right - 12.0;
                    let card_b = self.sub_body.bottom - 18.0;
                    let btn = DipRect {
                        left: (card_l + card_r) * 0.5 - 88.0,
                        top: card_b - 44.0,
                        right: (card_l + card_r) * 0.5 + 88.0,
                        bottom: card_b - 14.0,
                    };
                    if btn.contains(x, y) {
                        return HitZone::OpenSettingsApp;
                    }
                    if settings_creator_open {
                        if self.creator_name_input.contains(x, y) {
                            return HitZone::CreatorNameInput;
                        }
                        if self.creator_style_btn.contains(x, y) {
                            return HitZone::CreatorStyleCycle;
                        }
                        for (i, r) in self.creator_swatches.iter().enumerate() {
                            if r.contains(x, y) {
                                return HitZone::CreatorColor(i);
                            }
                        }
                        if self.creator_save_btn.contains(x, y) {
                            return HitZone::CreatorSave;
                        }
                        if self.creator_cancel_btn.contains(x, y) {
                            return HitZone::CreatorCancel;
                        }
                    } else {
                        if self.set_skin_cycle.contains(x, y) {
                            return HitZone::HomeSkinCycle;
                        }
                        if self.set_skin_add.contains(x, y) {
                            return HitZone::SetAddSkinOpen;
                        }
                        if self.set_skin_del.contains(x, y) {
                            return HitZone::SetDelSkin;
                        }
                        if self.set_theme_cycle.contains(x, y) {
                            return HitZone::HomeThemeCycle;
                        }
                        if self.set_theme_add.contains(x, y) {
                            return HitZone::SetAddThemeOpen;
                        }
                        if self.set_theme_del.contains(x, y) {
                            return HitZone::SetDelTheme;
                        }
                        for (i, r) in self.set_interact_btns.iter().enumerate() {
                            if r.contains(x, y) {
                                return HitZone::SetInteractFreq(i);
                            }
                        }
                        if self.set_talk_btn.contains(x, y) {
                            return HitZone::HomeTalkToggle;
                        }
                        if self.set_voice_btn.contains(x, y) {
                            return HitZone::SetVoiceToggle;
                        }
                        if self.set_sfx_btn.contains(x, y) {
                            return HitZone::SetSfxToggle;
                        }
                        if self.set_ambient_btn.contains(x, y) {
                            return HitZone::AmbientButton;
                        }
                        if self.set_style_btn.contains(x, y) {
                            return HitZone::HomeStyleCycle;
                        }
                        if self.set_focus_btn.contains(x, y) {
                            return HitZone::HomeStartFocus;
                        }
                        if self.set_breathe_btn.contains(x, y) {
                            return HitZone::HomeBreathe;
                        }
                        if self.set_feed_btn.contains(x, y) {
                            return HitZone::HomeFeed;
                        }
                        if self.set_play_btn.contains(x, y) {
                            return HitZone::HomeGameToggle;
                        }
                    }
                }
            },
            IslandTab::Focus => match focus_sub_view {
                FocusSubView::Timer => {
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
                FocusSubView::Todo => {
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
                FocusSubView::Calendar => {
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
            },
            IslandTab::Ai => {
                match ai_sub_view {
                    AiSubView::AiUsage => {
                        for (i, r) in self.ai_budgets.iter().enumerate() {
                            if r.contains(x, y) {
                                return HitZone::AiBudget(i);
                            }
                        }
                    }
                    AiSubView::ScreenTime => {
                        for (i, r) in self.screen_ranges.iter().enumerate() {
                            if r.contains(x, y) {
                                return HitZone::ScreenRange(ScreenTimeRange::ALL[i]);
                            }
                        }
                    }
                    AiSubView::Agent => {
                        if self.agent_send_btn.contains(x, y) {
                            return HitZone::AgentSend;
                        }
                        if self.agent_mic_btn.contains(x, y) {
                            return HitZone::AgentMicToggle;
                        }
                        if self.agent_input.contains(x, y) {
                            return HitZone::AgentInput;
                        }
                        if self.agent_confirm_run.contains(x, y) {
                            return HitZone::AgentConfirmRun;
                        }
                        if self.agent_confirm_cancel.contains(x, y) {
                            return HitZone::AgentConfirmCancel;
                        }
                        if self.agent_download_btn.contains(x, y) {
                            return HitZone::AgentDownload;
                        }
                        if self.agent_unload_btn.contains(x, y) {
                            return HitZone::AgentUnload;
                        }
                    }
                }
            }
            IslandTab::Dock => match dock_sub_view {
                DockSubView::Apps => {
                    if self.app_search_btn.contains(x, y) {
                        return HitZone::AppSearch;
                    }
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
                DockSubView::Shelf => {
                    if self.shelf_convert.contains(x, y) {
                        return HitZone::ShelfConvert;
                    }
                    if self.shelf_clear_all.contains(x, y) {
                        return HitZone::ShelfClearAll;
                    }
                    for i in 0..4 {
                        if self.shelf_removes[i].contains(x, y) {
                            return HitZone::ShelfRemove(i);
                        }
                        if self.shelf_copies[i].contains(x, y) {
                            return HitZone::ShelfCopy(i);
                        }
                        if self.shelf_rows[i].contains(x, y) {
                            return HitZone::ShelfOpen(i);
                        }
                    }
                    if self.shelf_prev_page.contains(x, y) {
                        return HitZone::ShelfPrevPage;
                    }
                    if self.shelf_next_page.contains(x, y) {
                        return HitZone::ShelfNextPage;
                    }
                }
                DockSubView::Clip => {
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
            },
            IslandTab::Games => {
                match games_sub_view {
                    GamesSubView::StarCatch => {
                        if self.games_start_btn.contains(x, y) {
                            return HitZone::HomeGameToggle;
                        }
                        if self.games_feed_btn.contains(x, y) {
                            return HitZone::HomeFeed;
                        }
                    }
                    GamesSubView::TicTacToe => {
                        for (i, r) in self.ttt_cells.iter().enumerate() {
                            if r.contains(x, y) {
                                return HitZone::TttCell(i);
                            }
                        }
                        if self.ttt_reset_btn.contains(x, y) {
                            return HitZone::TttReset;
                        }
                    }
                    GamesSubView::Reaction => {
                        if self.react_pad.contains(x, y) {
                            return HitZone::ReactPad;
                        }
                    }
                    GamesSubView::KokoRun => {
                        if self.runner_arena.contains(x, y) {
                            return HitZone::RunnerArena;
                        }
                        if self.runner_btn.contains(x, y) {
                            return HitZone::RunnerToggle;
                        }
                    }
                    GamesSubView::Chess => {
                        if !chess_started {
                            if self.chess_elo_minus.contains(x, y) {
                                return HitZone::ChessEloDelta(-100);
                            }
                            if self.chess_elo_plus.contains(x, y) {
                                return HitZone::ChessEloDelta(100);
                            }
                            if self.chess_elo_bar.contains(x, y) {
                                let w = (self.chess_elo_bar.right - self.chess_elo_bar.left).max(1.0);
                                let t = ((x - self.chess_elo_bar.left) / w).clamp(0.0, 1.0);
                                let elo = 200 + ((t * 28.0).round() as u16) * 100;
                                return HitZone::ChessEloSet(elo);
                            }
                            const ELO_PRESETS: [u16; 3] = [200, 1500, 3000];
                            for (i, r) in self.chess_elo_presets.iter().enumerate() {
                                if r.contains(x, y) {
                                    return HitZone::ChessEloSet(ELO_PRESETS[i]);
                                }
                            }
                            if self.chess_reset_btn.contains(x, y) {
                                return HitZone::ChessStart;
                            }
                        } else {
                            for (i, r) in self.chess_cells.iter().enumerate() {
                                if r.contains(x, y) {
                                    return HitZone::ChessCell(i);
                                }
                            }
                            if self.chess_reset_btn.contains(x, y) {
                                return HitZone::ChessReset;
                            }
                        }
                    }
                    GamesSubView::Snake => {
                        const DIRS: [GridDir; 4] =
                            [GridDir::Up, GridDir::Right, GridDir::Down, GridDir::Left];
                        for (i, r) in self.game_dpad.iter().enumerate() {
                            if r.contains(x, y) {
                                return HitZone::SnakeDir(DIRS[i]);
                            }
                        }
                        if self.game_side_btn.contains(x, y) || self.snake_board.contains(x, y) {
                            return HitZone::SnakeToggle;
                        }
                    }
                    GamesSubView::Game2048 => {
                        const DIRS: [GridDir; 4] =
                            [GridDir::Up, GridDir::Right, GridDir::Down, GridDir::Left];
                        for (i, r) in self.game_dpad.iter().enumerate() {
                            if r.contains(x, y) {
                                return HitZone::G2048Dir(DIRS[i]);
                            }
                        }
                        if self.game_side_btn.contains(x, y) {
                            return HitZone::G2048Reset;
                        }
                    }
                    GamesSubView::Leaderboard => {
                        if self.lb_clear_btn.contains(x, y) {
                            return HitZone::LeaderboardClear;
                        }
                    }
                }
                if self.pet_hit.contains(x, y) {
                    return HitZone::Pet;
                }
            }
            IslandTab::Dev => {
                if self.dev_repo_input.contains(x, y) {
                    return HitZone::DevRepoInput;
                }
                if self.dev_repo_apply.contains(x, y) {
                    return HitZone::DevRepoApply;
                }
                if self.dev_refresh.contains(x, y) {
                    return HitZone::DevRefresh;
                }
                if self.dev_update_btn.contains(x, y) {
                    return HitZone::DevCheckUpdate;
                }
                for (i, r) in self.dev_ports.iter().enumerate() {
                    if r.contains(x, y) {
                        return HitZone::DevOpenPort(i);
                    }
                }
            }
        }

        HitZone::Island
    }
}
