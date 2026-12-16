//! Direct2D and DirectComposition renderer for tabs, pet eyes, media, focus, todo, calendar, and apps.

use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_CAP_STYLE_ROUND,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES1,
};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL, DWRITE_TEXT_ALIGNMENT,
    DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows_numerics::{Matrix3x2, Vector2};

use crate::app::{days_in_month, first_weekday_mon0, month_name, AppState, InputTarget};
use crate::pet::Mood;
use crate::providers::lyrics::{LyricsData, LyricsState};
use crate::providers::metrics::MetricKind;
use crate::providers::screentime::format_duration_short;
use crate::providers::weather::WeatherState;
use crate::settings::CollapsedStyle;
use crate::ui::{
    AiSubView, DipRect, IslandLayout, IslandTab, CAL_QUICK_NOTES, CANVAS_HEIGHT_DIP,
    CANVAS_WIDTH_DIP, TODO_PRESETS,
};

/// Damped spring for smooth UI dimension and opacity transitions.
#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    stiffness: f32,
    damping: f32,
}

impl Spring {
    /// Creates a settled spring at `initial`.
    pub fn new(initial: f32, stiffness: f32, damping: f32) -> Self {
        Self {
            value: initial,
            velocity: 0.0,
            target: initial,
            stiffness,
            damping,
        }
    }

    /// Advances the spring using semi-implicit Euler integration.
    pub fn step(&mut self, dt: f32) {
        let clamped_dt = dt.clamp(0.001, 0.033);
        let force = (self.target - self.value) * self.stiffness;
        let accel = force - self.velocity * self.damping;
        self.velocity += accel * clamped_dt;
        self.value += self.velocity * clamped_dt;

        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
        }
    }

    /// Returns true once position and velocity are within sub-pixel epsilon.
    pub fn is_settled(&self) -> bool {
        (self.target - self.value).abs() < 0.12 && self.velocity.abs() < 0.4
    }
}

/// Hardware-accelerated Direct2D + DirectComposition renderer bound to the island HWND.
pub struct DCompRenderer {
    _d3d_device: ID3D11Device,
    _d2d_factory: ID2D1Factory1,
    _d2d_device: ID2D1Device,
    d2d_ctx: ID2D1DeviceContext,
    _dwrite_factory: IDWriteFactory,
    title_format: IDWriteTextFormat,
    big_timer_format: IDWriteTextFormat,
    metric_val_format: IDWriteTextFormat,
    subtitle_format: IDWriteTextFormat,
    small_format: IDWriteTextFormat,
    center_small_format: IDWriteTextFormat,
    swapchain: IDXGISwapChain1,
    dcomp_device: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    target_bitmap: Option<ID2D1Bitmap1>,
    brush: ID2D1SolidColorBrush,
    round_stroke: ID2D1StrokeStyle,
    dpi: f32,
}

impl DCompRenderer {
    /// Initializes D3D11, Direct2D, DirectWrite, DXGI composition swapchain, and DirectComposition.
    pub fn new(hwnd: HWND, dpi: f32) -> Result<Self> {
        let d3d_device = create_d3d_device()?;
        let dxgi_device: IDXGIDevice = d3d_device.cast()?;

        // SAFETY: Single-threaded D2D factory initialized on UI thread.
        let d2d_factory: ID2D1Factory1 =
            unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        // SAFETY: Valid DXGI device obtained from `d3d_device`.
        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi_device)? };
        // SAFETY: Creates an immediate-mode D2D1 device context on UI thread.
        let d2d_ctx = unsafe {
            d2d_device.CreateDeviceContext(
                windows::Win32::Graphics::Direct2D::D2D1_DEVICE_CONTEXT_OPTIONS_NONE,
            )?
        };

        // SAFETY: Shared DirectWrite factory for crisp text rendering.
        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let title_format = create_text_format(
            &dwrite_factory,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            13.5,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let big_timer_format = create_text_format(
            &dwrite_factory,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            26.0,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let metric_val_format = create_text_format(
            &dwrite_factory,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            20.0,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let subtitle_format = create_text_format(
            &dwrite_factory,
            DWRITE_FONT_WEIGHT_NORMAL,
            11.5,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let small_format = create_text_format(
            &dwrite_factory,
            DWRITE_FONT_WEIGHT_NORMAL,
            10.5,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let center_small_format = create_text_format(
            &dwrite_factory,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            10.5,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?;

        let (phys_w, phys_h) = canvas_physical_size(dpi);
        let dxgi_adapter = unsafe { dxgi_device.GetAdapter()? };
        let dxgi_factory: IDXGIFactory2 = unsafe { dxgi_adapter.GetParent()? };

        let swapchain_desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: phys_w,
            Height: phys_h,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: false.into(),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
            Flags: 0,
        };

        // SAFETY: Valid DXGI device and composition swapchain descriptor.
        let swapchain =
            unsafe { dxgi_factory.CreateSwapChainForComposition(&dxgi_device, &swapchain_desc, None)? };

        // SAFETY: Valid DXGI device passed to DirectComposition.
        let dcomp_device: IDCompositionDevice = unsafe { DCompositionCreateDevice(&dxgi_device)? };
        // SAFETY: Binds composition target to our top-level HWND.
        let dcomp_target = unsafe { dcomp_device.CreateTargetForHwnd(hwnd, true)? };
        // SAFETY: Creates root visual backed by the premultiplied DXGI swapchain.
        let dcomp_visual = unsafe { dcomp_device.CreateVisual()? };
        unsafe {
            dcomp_visual.SetContent(&swapchain)?;
            dcomp_target.SetRoot(&dcomp_visual)?;
            dcomp_device.Commit()?;
        }

        // SAFETY: Creates reusable solid color brush and rounded stroke style.
        let brush = unsafe { d2d_ctx.CreateSolidColorBrush(&rgba(1.0, 1.0, 1.0, 1.0), None)? };
        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES1 {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            dashCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 4.0,
            ..Default::default()
        };
        // SAFETY: Valid static stroke properties struct.
        let round_stroke = unsafe { d2d_factory.CreateStrokeStyle(&stroke_props, None)? }.into();

        let mut renderer = Self {
            _d3d_device: d3d_device,
            _d2d_factory: d2d_factory,
            _d2d_device: d2d_device,
            d2d_ctx,
            _dwrite_factory: dwrite_factory,
            title_format,
            big_timer_format,
            metric_val_format,
            subtitle_format,
            small_format,
            center_small_format,
            swapchain,
            dcomp_device,
            _dcomp_target: dcomp_target,
            _dcomp_visual: dcomp_visual,
            target_bitmap: None,
            brush,
            round_stroke,
            dpi,
        };
        renderer.bind_swapchain_bitmap()?;
        Ok(renderer)
    }

    /// Resizes the DXGI swapchain and updates Direct2D DPI when moving across monitors.
    pub fn resize_for_dpi(&mut self, dpi: f32) -> Result<()> {
        if (self.dpi - dpi).abs() < 0.5 {
            return Ok(());
        }
        self.dpi = dpi;
        let (phys_w, phys_h) = canvas_physical_size(dpi);
        unsafe {
            self.d2d_ctx.SetTarget(None);
        }
        self.target_bitmap = None;
        unsafe {
            self.swapchain
                .ResizeBuffers(2, phys_w, phys_h, DXGI_FORMAT_B8G8R8A8_UNORM, Default::default())?;
        }
        self.bind_swapchain_bitmap()?;
        Ok(())
    }

    fn bind_swapchain_bitmap(&mut self) -> Result<()> {
        let surface: IDXGISurface = unsafe { self.swapchain.GetBuffer(0)? };
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: self.dpi,
            dpiY: self.dpi,
            bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
            ..Default::default()
        };
        let bitmap = unsafe { self.d2d_ctx.CreateBitmapFromDxgiSurface(&surface, Some(&props))? };
        unsafe {
            self.d2d_ctx.SetDpi(self.dpi, self.dpi);
            self.d2d_ctx.SetTarget(&bitmap);
        }
        self.target_bitmap = Some(bitmap);
        Ok(())
    }

    /// Renders the Dynamic Island pill, pet eyes, collapsed widgets, or expanded tabs.
    pub fn render(&self, state: &AppState, layout: &IslandLayout) -> Result<()> {
        let eye_frame = state.pet.eye_frame(layout.pet_scale);
        let (ar, ag, ab) = eye_frame.mood.accent_rgb();
        let hover_boost = state.hover_glow.value;

        unsafe {
            self.d2d_ctx.BeginDraw();
            self.d2d_ctx.SetTransform(&Matrix3x2::identity());
            self.d2d_ctx.Clear(Some(&rgba(0.0, 0.0, 0.0, 0.0)));

            if state.is_visible {
                let pill_rect = to_d2d_rect(layout.pill);
                let pill_rounded = D2D1_ROUNDED_RECT {
                    rect: pill_rect,
                    radiusX: layout.radius,
                    radiusY: layout.radius,
                };

                // Deep obsidian glass body.
                self.brush.SetColor(&rgba(0.047, 0.055, 0.082, 0.94));
                self.d2d_ctx.FillRoundedRectangle(&pill_rounded, &self.brush);

                // Audio-reactive dual-tone ambient light bloom inside the pill.
                if let Some(((r1, g1, b1), (r2, g2, b2), intensity)) = state.ambient_light() {
                    let pill_h = layout.pill.bottom - layout.pill.top;
                    if pill_h >= 14.0 {
                        // Soft ambient wash inside pill.
                        self.brush.SetColor(&rgba(r1, g1, b1, 0.08 * intensity));
                        self.d2d_ctx.FillRoundedRectangle(&pill_rounded, &self.brush);

                        // Inner diffused bloom rings (never spill outside pill corners).
                        let bloom_outer = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: layout.pill.left + 3.0,
                                top: layout.pill.top + 3.0,
                                right: layout.pill.right - 3.0,
                                bottom: layout.pill.bottom - 3.0,
                            },
                            radiusX: (layout.radius - 3.0).max(1.0),
                            radiusY: (layout.radius - 3.0).max(1.0),
                        };
                        self.brush.SetColor(&rgba(r2, g2, b2, 0.16 * intensity));
                        self.d2d_ctx.DrawRoundedRectangle(
                            &bloom_outer,
                            &self.brush,
                            4.5 + 3.0 * intensity,
                            None,
                        );

                        let bloom_mid = D2D1_ROUNDED_RECT {
                            rect: D2D_RECT_F {
                                left: layout.pill.left + 1.5,
                                top: layout.pill.top + 1.5,
                                right: layout.pill.right - 1.5,
                                bottom: layout.pill.bottom - 1.5,
                            },
                            radiusX: (layout.radius - 1.5).max(1.0),
                            radiusY: (layout.radius - 1.5).max(1.0),
                        };
                        self.brush.SetColor(&rgba(r1, g1, b1, 0.34 * intensity));
                        self.d2d_ctx.DrawRoundedRectangle(
                            &bloom_mid,
                            &self.brush,
                            2.2 + 1.2 * intensity,
                            None,
                        );
                    }
                }

                if hover_boost > 0.01 {
                    self.brush
                        .SetColor(&rgba(ar, ag, ab, 0.055 * hover_boost));
                    self.d2d_ctx.FillRoundedRectangle(&pill_rounded, &self.brush);
                }

                // Crisp 1 DIP rim highlight (tinted by reactive ambient light when enabled).
                let rim_rounded = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: layout.pill.left + 0.5,
                        top: layout.pill.top + 0.5,
                        right: layout.pill.right - 0.5,
                        bottom: layout.pill.bottom - 0.5,
                    },
                    radiusX: (layout.radius - 0.5).max(1.0),
                    radiusY: (layout.radius - 0.5).max(1.0),
                };
                if let Some(((r1, g1, b1), _, intensity)) = state.ambient_light() {
                    self.brush
                        .SetColor(&rgba(r1, g1, b1, (0.35 + 0.58 * intensity).min(0.95)));
                    self.d2d_ctx.DrawRoundedRectangle(
                        &rim_rounded,
                        &self.brush,
                        1.0 + 0.8 * intensity,
                        None,
                    );
                } else {
                    self.brush
                        .SetColor(&rgba(1.0, 1.0, 1.0, 0.12 + 0.10 * hover_boost));
                    self.d2d_ctx.DrawRoundedRectangle(&rim_rounded, &self.brush, 1.0, None);
                }

                // Collapsed mode strip (skipped in ultra-thin bar resting state).
                let pill_h = layout.pill.bottom - layout.pill.top;
                if pill_h < 14.0 {
                    let bar_line = DipRect {
                        left: layout.pill.left + 16.0,
                        top: layout.pill.top + (pill_h - 2.2) * 0.5,
                        right: layout.pill.right - 16.0,
                        bottom: layout.pill.top + (pill_h + 2.2) * 0.5,
                    };
                    if let Some(((r1, g1, b1), _, intensity)) = state.ambient_light() {
                        self.fill_round_rect(bar_line, 1.1, rgba(r1, g1, b1, 0.45 + 0.55 * intensity));
                    } else {
                        self.fill_round_rect(bar_line, 1.1, rgba(ar, ag, ab, 0.80));
                    }
                } else {
                    let collapsed_alpha = (1.0 - layout.expand_t * 2.4).clamp(0.0, 1.0);
                    if collapsed_alpha > 0.02 {
                        self.draw_collapsed_strip(state, layout, ar, ag, ab, collapsed_alpha);
                    }

                    // Draw pet eyes in collapsed mode, or inside Home / Focus expanded tabs.
                    let show_pet = layout.expand_t < 0.35
                        || matches!(state.active_tab, IslandTab::Home | IslandTab::Focus);
                    if show_pet {
                        self.draw_pet_eyes(state, layout, &eye_frame, ar, ag, ab);
                    }
                }

                // Expanded mode header tabs and body content.
                if layout.expand_t > 0.35 {
                    let ui_alpha = ((layout.expand_t - 0.35) / 0.65).clamp(0.0, 1.0);
                    self.draw_expanded_header(state, layout, ar, ag, ab, ui_alpha);
                    match state.active_tab {
                        IslandTab::Home => {
                            self.draw_home_tab(state, layout, eye_frame.mood, ar, ag, ab, ui_alpha)
                        }
                        IslandTab::Stats => self.draw_stats_tab(state, layout, ar, ag, ab, ui_alpha),
                        IslandTab::Weather => {
                            self.draw_weather_tab(state, layout, ar, ag, ab, ui_alpha)
                        }
                        IslandTab::Ai => self.draw_ai_tab(state, layout, ar, ag, ab, ui_alpha),
                        IslandTab::Notif => self.draw_notif_tab(state, layout, ar, ag, ab, ui_alpha),
                        IslandTab::Clip => self.draw_clip_tab(state, layout, ar, ag, ab, ui_alpha),
                        IslandTab::Focus => self.draw_focus_tab(state, layout, ar, ag, ab, ui_alpha),
                        IslandTab::Todo => self.draw_todo_tab(state, layout, ar, ag, ab, ui_alpha),
                        IslandTab::Calendar => {
                            self.draw_calendar_tab(state, layout, ar, ag, ab, ui_alpha)
                        }
                        IslandTab::Apps => self.draw_apps_tab(state, layout, ar, ag, ab, ui_alpha),
                    }
                }
            }

            self.d2d_ctx.EndDraw(None, None)?;
            self.swapchain.Present(1, Default::default()).ok()?;
            self.dcomp_device.Commit()?;
        }

        Ok(())
    }

    unsafe fn draw_collapsed_strip(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        if let Some((toast, _)) = state.active_notif_toast.as_ref().filter(|_| state.has_active_notif_toast()) {
            let banner = format!("{}: {}", toast.app_name, toast.title);
            let rect = to_d2d_rect(layout.collapsed_media_rect);
            unsafe {
                self.draw_text_utf8(
                    &banner,
                    &self.subtitle_format,
                    &rect,
                    rgba(0.98, 0.99, 1.0, 0.98 * alpha),
                );
                let dot = D2D1_ELLIPSE {
                    point: vec2(
                        layout.pill.right - 16.0,
                        (layout.pill.top + layout.pill.bottom) * 0.5,
                    ),
                    radiusX: 3.5,
                    radiusY: 3.5,
                };
                self.brush.SetColor(&rgba(0.99, 0.78, 0.45, alpha));
                self.d2d_ctx.FillEllipse(&dot, &self.brush);
            }
            return;
        }
        if state.store.collapsed_style == CollapsedStyle::EyesOnly
            && !state.has_active_notif_toast()
        {
            unsafe {
                self.brush.SetColor(&rgba(ar, ag, ab, 0.85 * alpha));
                let dot = D2D1_ELLIPSE {
                    point: vec2(
                        layout.pill.right - 13.0,
                        (layout.pill.top + layout.pill.bottom) * 0.5,
                    ),
                    radiusX: 2.5,
                    radiusY: 2.5,
                };
                self.d2d_ctx.FillEllipse(&dot, &self.brush);
            }
            return;
        }
        if state.media.has_track() {
            let mut media_rect = to_d2d_rect(layout.collapsed_media_rect);
            media_rect.right = (media_rect.right - 18.0).max(media_rect.left + 20.0);
            let (active_line, _) = state.active_lyrics();
            let (text, color) = match active_line {
                Some(line) => (line, rgba(0.97, 0.99, 1.0, 0.96 * alpha)),
                None => (
                    state.media.title.as_str(),
                    rgba(0.88, 0.91, 0.98, 0.90 * alpha),
                ),
            };
            unsafe {
                self.draw_text_utf8(text, &self.subtitle_format, &media_rect, color);
                self.draw_equalizer(
                    layout.pill.right - 22.0,
                    (layout.pill.top + layout.pill.bottom) * 0.5,
                    state.media.is_playing,
                    state.media_phase,
                    ar,
                    ag,
                    ab,
                    alpha,
                );
            }
        } else if state.focus.running {
            let rem = state.focus.remaining_secs();
            let label = format!("Focus  {:02}:{:02}", rem / 60, rem % 60);
            let rect = to_d2d_rect(layout.collapsed_media_rect);
            unsafe {
                self.draw_text_utf8(
                    &label,
                    &self.subtitle_format,
                    &rect,
                    rgba(0.95, 0.97, 1.0, 0.95 * alpha),
                );
                let dot = D2D1_ELLIPSE {
                    point: vec2(
                        layout.pill.right - 16.0,
                        (layout.pill.top + layout.pill.bottom) * 0.5,
                    ),
                    radiusX: 3.5,
                    radiusY: 3.5,
                };
                self.brush.SetColor(&rgba(0.43, 0.91, 0.72, 0.95 * alpha));
                self.d2d_ctx.FillEllipse(&dot, &self.brush);
            }
        } else if state.store.stats_in_pill && state.store.metrics_enabled.iter().any(|&b| b) {
            let enabled = state.enabled_metrics();
            let count = enabled.len().max(1) as f32;
            let area = layout.collapsed_media_rect;
            let slot_w = (area.right - area.left) / count;
            unsafe {
                for (i, kind) in enabled.iter().enumerate() {
                    let x0 = area.left + (i as f32) * slot_w;
                    let slot = DipRect {
                        left: x0,
                        top: area.top,
                        right: x0 + slot_w - 3.0,
                        bottom: area.bottom,
                    };
                    self.fill_round_rect(slot, 7.0, rgba(1.0, 1.0, 1.0, 0.06 * alpha));
                    let text = state.metrics.pill_text(*kind);
                    self.draw_text_utf8(
                        &text,
                        &self.center_small_format,
                        &D2D_RECT_F {
                            left: slot.left,
                            top: slot.top + 3.0,
                            right: slot.right,
                            bottom: slot.bottom,
                        },
                        rgba(0.94, 0.97, 1.0, 0.94 * alpha),
                    );
                }
            }
        } else if state.store.weather_in_pill {
            if let WeatherState::Ready(w) = &state.weather {
                let text = format!("{}°C {}  •  Feels {}°", w.temp_c, w.condition, w.feels_like_c);
                let rect = to_d2d_rect(layout.collapsed_media_rect);
                unsafe {
                    self.draw_text_utf8(
                        &text,
                        &self.subtitle_format,
                        &rect,
                        rgba(0.95, 0.97, 1.0, 0.95 * alpha),
                    );
                }
            }
        } else {
            unsafe {
                self.brush.SetColor(&rgba(ar, ag, ab, 0.85 * alpha));
                let dot = D2D1_ELLIPSE {
                    point: vec2(
                        layout.pill.right - 16.0,
                        (layout.pill.top + layout.pill.bottom) * 0.5,
                    ),
                    radiusX: 3.0,
                    radiusY: 3.0,
                };
                self.d2d_ctx.FillEllipse(&dot, &self.brush);
            }
        }
    }

    unsafe fn draw_expanded_header(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            for (idx, rect) in layout.tabs.iter().enumerate() {
                let tab = IslandTab::ALL[idx];
                let active = tab == state.active_tab;
                let bg_alpha = if active { 0.24 } else { 0.06 };
                let color = if active {
                    rgba(ar, ag, ab, bg_alpha * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, bg_alpha * alpha)
                };
                self.fill_round_rect(*rect, 9.0, color);

                let text_col = if active {
                    rgba(0.98, 0.99, 1.0, alpha)
                } else {
                    rgba(0.72, 0.77, 0.86, 0.85 * alpha)
                };
                let tr = D2D_RECT_F {
                    left: rect.left,
                    top: rect.top + 3.0,
                    right: rect.right,
                    bottom: rect.bottom,
                };
                self.draw_text_utf8(tab.label(), &self.center_small_format, &tr, text_col);

                if tab == IslandTab::Notif && !state.notifications.items.is_empty() {
                    let dot = D2D1_ELLIPSE {
                        point: vec2(rect.right - 7.0, rect.top + 6.0),
                        radiusX: 2.5,
                        radiusY: 2.5,
                    };
                    self.brush.SetColor(&rgba(0.99, 0.72, 0.36, alpha));
                    self.d2d_ctx.FillEllipse(&dot, &self.brush);
                }
            }

            // Ambient light toggle button (glowing sun/halo icon).
            let ax = (layout.ambient_hit.left + layout.ambient_hit.right) * 0.5;
            let ay = (layout.ambient_hit.top + layout.ambient_hit.bottom) * 0.5;
            let (amb_bg, amb_fg) = if let Some(((r1, g1, b1), _, intensity)) = state.ambient_light() {
                (
                    rgba(r1, g1, b1, (0.20 + 0.25 * intensity) * alpha),
                    rgba(r1, g1, b1, alpha),
                )
            } else {
                (
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                    rgba(0.62, 0.68, 0.78, 0.78 * alpha),
                )
            };
            self.fill_round_rect(layout.ambient_hit, 10.0, amb_bg);
            self.brush.SetColor(&amb_fg);
            let amb_ring = D2D1_ELLIPSE {
                point: vec2(ax, ay),
                radiusX: 4.5,
                radiusY: 4.5,
            };
            self.d2d_ctx.DrawEllipse(&amb_ring, &self.brush, 1.4, None);
            let amb_core = D2D1_ELLIPSE {
                point: vec2(ax, ay),
                radiusX: 1.9,
                radiusY: 1.9,
            };
            self.d2d_ctx.FillEllipse(&amb_core, &self.brush);

            // Lock button (padlock icon).
            let lx = (layout.lock_hit.left + layout.lock_hit.right) * 0.5;
            let ly = (layout.lock_hit.top + layout.lock_hit.bottom) * 0.5;
            let lock_bg = if state.store.is_locked {
                rgba(0.99, 0.78, 0.35, 0.25 * alpha)
            } else {
                rgba(1.0, 1.0, 1.0, 0.08 * alpha)
            };
            self.fill_round_rect(layout.lock_hit, 10.0, lock_bg);
            let lock_fg = if state.store.is_locked {
                rgba(0.99, 0.82, 0.40, 0.96 * alpha)
            } else {
                rgba(0.84, 0.88, 0.96, 0.85 * alpha)
            };
            let body_r = DipRect {
                left: lx - 4.0,
                top: ly - 0.5,
                right: lx + 4.0,
                bottom: ly + 5.0,
            };
            self.fill_round_rect(body_r, 1.5, lock_fg);
            self.brush.SetColor(&lock_fg);
            let _ = self.d2d_ctx.DrawLine(
                vec2(lx - 2.5, ly - 0.5),
                vec2(lx - 2.5, ly - 3.5),
                &self.brush,
                1.4,
                &self.round_stroke,
            );
            let _ = self.d2d_ctx.DrawLine(
                vec2(lx - 2.5, ly - 3.5),
                vec2(lx + 2.5, ly - 3.5),
                &self.brush,
                1.4,
                &self.round_stroke,
            );
            if state.store.is_locked {
                let _ = self.d2d_ctx.DrawLine(
                    vec2(lx + 2.5, ly - 3.5),
                    vec2(lx + 2.5, ly - 0.5),
                    &self.brush,
                    1.4,
                    &self.round_stroke,
                );
            }

            // Reorient button (snap back to top-center target icon).
            let rx = (layout.reorient_hit.left + layout.reorient_hit.right) * 0.5;
            let ry = (layout.reorient_hit.top + layout.reorient_hit.bottom) * 0.5;
            self.fill_round_rect(
                layout.reorient_hit,
                10.0,
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
            );
            self.brush.SetColor(&rgba(0.86, 0.90, 0.98, 0.88 * alpha));
            let ring = D2D1_ELLIPSE {
                point: vec2(rx, ry),
                radiusX: 4.0,
                radiusY: 4.0,
            };
            self.d2d_ctx.DrawEllipse(&ring, &self.brush, 1.3, None);
            let dot = D2D1_ELLIPSE {
                point: vec2(rx, ry),
                radiusX: 1.3,
                radiusY: 1.3,
            };
            self.d2d_ctx.FillEllipse(&dot, &self.brush);

            // Collapse chevron ("^").
            let cx = (layout.collapse_hit.left + layout.collapse_hit.right) * 0.5;
            let cy = (layout.collapse_hit.top + layout.collapse_hit.bottom) * 0.5;
            let btn = D2D1_ELLIPSE {
                point: vec2(cx, cy),
                radiusX: 10.0,
                radiusY: 10.0,
            };
            self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.08 * alpha));
            self.d2d_ctx.FillEllipse(&btn, &self.brush);
            self.brush.SetColor(&rgba(0.88, 0.91, 0.98, 0.88 * alpha));
            let _ = self.d2d_ctx.DrawLine(
                vec2(cx - 4.0, cy + 2.0),
                vec2(cx, cy - 2.0),
                &self.brush,
                1.75,
                &self.round_stroke,
            );
            let _ = self.d2d_ctx.DrawLine(
                vec2(cx, cy - 2.0),
                vec2(cx + 4.0, cy + 2.0),
                &self.brush,
                1.75,
                &self.round_stroke,
            );
        }
    }

    unsafe fn draw_home_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        mood: Mood,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        let title_rect = D2D_RECT_F {
            left: layout.home_text_rect.left,
            top: layout.home_text_rect.top,
            right: layout.home_text_rect.right,
            bottom: layout.home_text_rect.top + 20.0,
        };
        let subtitle_rect = D2D_RECT_F {
            left: layout.home_text_rect.left,
            top: layout.home_text_rect.top + 20.0,
            right: layout.home_text_rect.right,
            bottom: layout.home_text_rect.top + 38.0,
        };

        unsafe {
            if state.media.has_track() {
                self.draw_text_utf8(
                    &state.media.title,
                    &self.title_format,
                    &title_rect,
                    rgba(0.96, 0.97, 1.0, alpha),
                );
                let sub_text = if state.media.artist.is_empty() {
                    if state.media.is_playing {
                        "Playing"
                    } else {
                        "Paused"
                    }
                } else {
                    state.media.artist.as_str()
                };
                self.draw_text_utf8(
                    sub_text,
                    &self.subtitle_format,
                    &subtitle_rect,
                    rgba(0.74, 0.78, 0.86, 0.88 * alpha),
                );
                self.draw_lyrics_panel(state, layout, ar, ag, ab, alpha);
                self.draw_media_controls(state, layout, ar, ag, ab, alpha);
                self.draw_time_and_equalizer(state, layout, ar, ag, ab, alpha);
            } else {
                let clock_str = format!(
                    "Koko  \u{2022}  {:02}:{:02}  ({} {})",
                    state.now_local.hour,
                    state.now_local.minute,
                    month_name(state.now_local.month),
                    state.now_local.day
                );
                self.draw_text_utf8(
                    &clock_str,
                    &self.title_format,
                    &title_rect,
                    rgba(0.96, 0.97, 1.0, alpha),
                );
                self.draw_text_utf8(
                    mood.subtitle(),
                    &self.subtitle_format,
                    &subtitle_rect,
                    rgba(0.74, 0.78, 0.86, 0.88 * alpha),
                );

                // System vitals + weather + todo summary card.
                let open_tasks = state.store.todos.iter().filter(|t| !t.done).count();
                let weather_part = match &state.weather {
                    WeatherState::Ready(w) => format!("{}°C {}", w.temp_c, w.condition),
                    _ => match state.vitals.battery_pct {
                        Some(pct) if state.vitals.ac_online => format!("Bat {pct}% AC"),
                        Some(pct) => format!("Bat {pct}%"),
                        None => "Desktop".to_string(),
                    },
                };
                let vitals_line = format!(
                    "{weather_part}  \u{2022}  RAM {}%  \u{2022}  {} tasks",
                    state.vitals.ram_pct, open_tasks
                );
                let vitals_box = DipRect {
                    left: layout.home_text_rect.left,
                    top: layout.body.top + 42.0,
                    right: layout.body.right,
                    bottom: layout.body.top + 78.0,
                };
                self.fill_round_rect(vitals_box, 10.0, rgba(1.0, 1.0, 1.0, 0.05 * alpha));
                let vrect = D2D_RECT_F {
                    left: vitals_box.left + 10.0,
                    top: vitals_box.top + 10.0,
                    right: vitals_box.right - 10.0,
                    bottom: vitals_box.bottom,
                };
                self.draw_text_utf8(
                    &vitals_line,
                    &self.subtitle_format,
                    &vrect,
                    rgba(0.84, 0.88, 0.95, 0.88 * alpha),
                );

                // Collapsed style switcher: Standard / Eyes Only / Thin Bar.
                let style_labels = ["Standard", "Eyes Only", "Thin Bar"];
                let styles = [
                    CollapsedStyle::Standard,
                    CollapsedStyle::EyesOnly,
                    CollapsedStyle::ThinBar,
                ];
                for (i, rect) in layout.home_style_btns.iter().enumerate() {
                    let active = state.store.collapsed_style == styles[i];
                    self.draw_pill_button(
                        *rect,
                        style_labels[i],
                        if active {
                            rgba(ar, ag, ab, 0.24 * alpha)
                        } else {
                            rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                        },
                        rgba(0.95, 0.98, 1.0, alpha),
                    );
                }

                // Quick shortcut buttons.
                self.draw_pill_button(
                    layout.home_focus_btn,
                    if state.focus.running {
                        "Focus Running"
                    } else {
                        "Start Focus"
                    },
                    rgba(ar, ag, ab, 0.22 * alpha),
                    rgba(0.96, 0.98, 1.0, alpha),
                );
                self.draw_pill_button(
                    layout.home_breathe_btn,
                    "Breathe 1m",
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                    rgba(0.90, 0.94, 1.0, 0.92 * alpha),
                );
            }
        }
    }

    unsafe fn draw_stats_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            for (i, kind) in MetricKind::ALL.iter().enumerate() {
                let on = state.store.metrics_enabled[i];
                self.draw_pill_button(
                    layout.stat_toggles[i],
                    kind.short_label(),
                    if on {
                        rgba(ar, ag, ab, 0.25 * alpha)
                    } else {
                        rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                    },
                    if on {
                        rgba(0.98, 0.99, 1.0, alpha)
                    } else {
                        rgba(0.65, 0.70, 0.80, 0.78 * alpha)
                    },
                );
            }
            self.draw_pill_button(
                layout.stat_pill_toggle,
                if state.store.stats_in_pill {
                    "Pill HUD: ON"
                } else {
                    "Pill HUD: OFF"
                },
                if state.store.stats_in_pill {
                    rgba(0.43, 0.91, 0.72, 0.24 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                },
                rgba(0.96, 0.98, 1.0, alpha),
            );

            let enabled = state.enabled_metrics();
            if enabled.is_empty() {
                let empty_rect = to_d2d_rect(layout.stat_cards_area);
                self.draw_text_utf8(
                    "Enable any metric above (FPS, CPU, GPU, RAM, Disk) to monitor live.",
                    &self.subtitle_format,
                    &empty_rect,
                    rgba(0.72, 0.77, 0.86, 0.82 * alpha),
                );
                return;
            }

            let total = enabled.len();
            for (slot, kind) in enabled.iter().enumerate() {
                let card = layout.stat_card_rect(slot, total);
                self.fill_round_rect(card, 10.0, rgba(1.0, 1.0, 1.0, 0.055 * alpha));

                let (val_str, sub_str, frac) = state.metrics.card_display(*kind);
                let pad_x = card.left + 10.0;
                let right_x = card.right - 10.0;

                self.draw_text_utf8(
                    kind.short_label(),
                    &self.small_format,
                    &D2D_RECT_F {
                        left: pad_x,
                        top: card.top + 6.0,
                        right: right_x,
                        bottom: card.top + 20.0,
                    },
                    rgba(ar, ag, ab, 0.92 * alpha),
                );

                self.draw_text_utf8(
                    &val_str,
                    &self.metric_val_format,
                    &D2D_RECT_F {
                        left: pad_x,
                        top: card.top + 20.0,
                        right: right_x,
                        bottom: card.top + 46.0,
                    },
                    rgba(0.98, 0.99, 1.0, alpha),
                );

                if card.bottom - card.top >= 58.0 {
                    self.draw_text_utf8(
                        &sub_str,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: pad_x,
                            top: card.bottom - 24.0,
                            right: right_x,
                            bottom: card.bottom - 10.0,
                        },
                        rgba(0.72, 0.77, 0.86, 0.82 * alpha),
                    );
                }

                let bar_bg = DipRect {
                    left: pad_x,
                    top: card.bottom - 8.0,
                    right: right_x,
                    bottom: card.bottom - 4.0,
                };
                self.fill_round_rect(bar_bg, 2.0, rgba(1.0, 1.0, 1.0, 0.10 * alpha));
                if frac > 0.01 {
                    let bar_fg = DipRect {
                        left: pad_x,
                        top: card.bottom - 8.0,
                        right: pad_x + (right_x - pad_x) * frac,
                        bottom: card.bottom - 4.0,
                    };
                    let bar_col = if frac > 0.85 {
                        rgba(0.99, 0.42, 0.42, 0.95 * alpha)
                    } else {
                        rgba(ar, ag, ab, 0.92 * alpha)
                    };
                    self.fill_round_rect(bar_fg, 2.0, bar_col);
                }
            }
        }
    }

    unsafe fn draw_weather_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            self.draw_pill_button(
                layout.weather_toggle,
                if state.store.weather_enabled {
                    "Live: ON"
                } else {
                    "Live: OFF"
                },
                if state.store.weather_enabled {
                    rgba(0.43, 0.91, 0.72, 0.24 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                },
                rgba(0.96, 0.98, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.weather_pill_toggle,
                if state.store.weather_in_pill {
                    "In Pill: ON"
                } else {
                    "In Pill: OFF"
                },
                if state.store.weather_in_pill {
                    rgba(ar, ag, ab, 0.24 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                },
                rgba(0.96, 0.98, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.weather_refresh,
                "Refresh",
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.92, 0.96, 1.0, alpha),
            );

            let hero = DipRect {
                left: layout.body.left,
                top: layout.body.top + 30.0,
                right: layout.body.right,
                bottom: layout.body.top + 76.0,
            };
            self.fill_round_rect(hero, 10.0, rgba(1.0, 1.0, 1.0, 0.055 * alpha));

            match &state.weather {
                WeatherState::Disabled => {
                    self.draw_text_utf8(
                        "Weather is paused. Tap 'Live: OFF' above to fetch from wttr.in.",
                        &self.subtitle_format,
                        &D2D_RECT_F {
                            left: hero.left + 12.0,
                            top: hero.top + 14.0,
                            right: hero.right - 12.0,
                            bottom: hero.bottom,
                        },
                        rgba(0.75, 0.80, 0.88, 0.85 * alpha),
                    );
                }
                WeatherState::Loading => {
                    self.draw_text_utf8(
                        "Fetching live weather from wttr.in...",
                        &self.subtitle_format,
                        &D2D_RECT_F {
                            left: hero.left + 12.0,
                            top: hero.top + 14.0,
                            right: hero.right - 12.0,
                            bottom: hero.bottom,
                        },
                        rgba(ar, ag, ab, 0.90 * alpha),
                    );
                }
                WeatherState::Error => {
                    self.draw_text_utf8(
                        "Could not reach wttr.in. Check connection or tap Refresh.",
                        &self.subtitle_format,
                        &D2D_RECT_F {
                            left: hero.left + 12.0,
                            top: hero.top + 14.0,
                            right: hero.right - 12.0,
                            bottom: hero.bottom,
                        },
                        rgba(0.99, 0.45, 0.45, 0.90 * alpha),
                    );
                }
                WeatherState::Ready(w) => {
                    self.draw_text_utf8(
                        &w.location,
                        &self.title_format,
                        &D2D_RECT_F {
                            left: hero.left + 12.0,
                            top: hero.top + 6.0,
                            right: hero.right - 96.0,
                            bottom: hero.top + 24.0,
                        },
                        rgba(0.97, 0.99, 1.0, alpha),
                    );
                    self.draw_text_utf8(
                        &w.condition,
                        &self.subtitle_format,
                        &D2D_RECT_F {
                            left: hero.left + 12.0,
                            top: hero.top + 25.0,
                            right: hero.right - 96.0,
                            bottom: hero.bottom,
                        },
                        rgba(ar, ag, ab, 0.92 * alpha),
                    );
                    self.draw_text_utf8(
                        &format!("{}°C", w.temp_c),
                        &self.big_timer_format,
                        &D2D_RECT_F {
                            left: hero.right - 88.0,
                            top: hero.top + 6.0,
                            right: hero.right - 10.0,
                            bottom: hero.bottom,
                        },
                        rgba(0.98, 0.99, 1.0, alpha),
                    );

                    // 3 stat cards: Feels Like, Humidity, Wind Speed.
                    let card_y0 = hero.bottom + 8.0;
                    let card_y1 = layout.weather_city_input.top - 8.0;
                    let gap = 8.0;
                    let cw = (layout.body.right - layout.body.left - gap * 2.0) / 3.0;
                    let items = [
                        ("Feels Like", format!("{}°C", w.feels_like_c)),
                        ("Humidity", format!("{}%", w.humidity_pct)),
                        ("Wind", format!("{} km/h", w.wind_kmph)),
                    ];
                    for (i, (label, val)) in items.iter().enumerate() {
                        let x0 = layout.body.left + (i as f32) * (cw + gap);
                        let card = DipRect {
                            left: x0,
                            top: card_y0,
                            right: x0 + cw,
                            bottom: card_y1,
                        };
                        self.fill_round_rect(card, 9.0, rgba(1.0, 1.0, 1.0, 0.05 * alpha));
                        self.draw_text_utf8(
                            label,
                            &self.small_format,
                            &D2D_RECT_F {
                                left: card.left + 10.0,
                                top: card.top + 6.0,
                                right: card.right - 8.0,
                                bottom: card.top + 20.0,
                            },
                            rgba(0.70, 0.75, 0.84, 0.85 * alpha),
                        );
                        self.draw_text_utf8(
                            val,
                            &self.title_format,
                            &D2D_RECT_F {
                                left: card.left + 10.0,
                                top: card.top + 22.0,
                                right: card.right - 8.0,
                                bottom: card.bottom,
                            },
                            rgba(0.97, 0.99, 1.0, alpha),
                        );
                    }
                }
            }

            // Inline city input box.
            let is_typing = state.active_input == Some(InputTarget::WeatherCity);
            self.fill_round_rect(
                layout.weather_city_input,
                8.0,
                if is_typing {
                    rgba(ar, ag, ab, 0.16 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                },
            );
            if is_typing {
                self.stroke_round_rect(
                    layout.weather_city_input,
                    8.0,
                    rgba(ar, ag, ab, 0.85 * alpha),
                    1.0,
                );
            }
            let city_owned;
            let city_text = if state.weather_city_draft.is_empty() {
                if is_typing {
                    "City name (blank = auto) + Enter..."
                } else {
                    "City: Auto-detect (click to override)..."
                }
            } else if is_typing {
                city_owned = format!("{}|", state.weather_city_draft);
                city_owned.as_str()
            } else {
                state.weather_city_draft.as_str()
            };
            self.draw_text_utf8(
                city_text,
                &self.small_format,
                &D2D_RECT_F {
                    left: layout.weather_city_input.left + 8.0,
                    top: layout.weather_city_input.top + 5.5,
                    right: layout.weather_city_input.right - 8.0,
                    bottom: layout.weather_city_input.bottom,
                },
                if state.weather_city_draft.is_empty() {
                    rgba(0.68, 0.74, 0.84, 0.80 * alpha)
                } else {
                    rgba(0.97, 0.99, 1.0, alpha)
                },
            );
            self.draw_pill_button(
                layout.weather_city_apply,
                "Set",
                rgba(ar, ag, ab, 0.25 * alpha),
                rgba(0.98, 0.99, 1.0, alpha),
            );
        }
    }

    unsafe fn draw_ai_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            let is_ai_view = state.ai_sub_view == AiSubView::AiUsage;
            self.draw_pill_button(
                layout.ai_view_ai,
                "AI Usage %",
                if is_ai_view {
                    rgba(ar, ag, ab, 0.24 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                },
                rgba(0.97, 0.99, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.ai_view_screen,
                "Screen Time",
                if !is_ai_view {
                    rgba(ar, ag, ab, 0.24 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                },
                rgba(0.97, 0.99, 1.0, alpha),
            );

            if is_ai_view {
                let labels = ["1h", "2h", "4h"];
                let mins = [60u32, 120, 240];
                for (i, rect) in layout.ai_budgets.iter().enumerate() {
                    let sel = state.store.ai_budget_minutes == mins[i];
                    self.draw_pill_button(
                        *rect,
                        labels[i],
                        if sel {
                            rgba(0.43, 0.91, 0.72, 0.24 * alpha)
                        } else {
                            rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                        },
                        rgba(0.95, 0.98, 1.0, alpha),
                    );
                }

                let rows = state.ai_usage_rows();
                let area = layout.ai_rows_area;
                let row_h = 31.0;
                for (i, row) in rows.iter().take(4).enumerate() {
                    let y0 = area.top + (i as f32) * (row_h + 4.0);
                    let card = DipRect {
                        left: area.left,
                        top: y0,
                        right: area.right,
                        bottom: y0 + row_h,
                    };
                    self.fill_round_rect(card, 8.0, rgba(1.0, 1.0, 1.0, 0.05 * alpha));

                    if row.is_live {
                        let dot = D2D1_ELLIPSE {
                            point: vec2(card.left + 11.0, card.top + 11.0),
                            radiusX: 3.0,
                            radiusY: 3.0,
                        };
                        self.brush.SetColor(&rgba(0.43, 0.91, 0.72, alpha));
                        self.d2d_ctx.FillEllipse(&dot, &self.brush);
                    }

                    let title_left = if row.is_live {
                        card.left + 19.0
                    } else {
                        card.left + 10.0
                    };
                    let time_str = format_duration_short(row.secs);
                    let label = if row.is_live {
                        format!("{}  (LIVE \u{2022} {time_str})", row.name)
                    } else {
                        format!("{}  ({time_str})", row.name)
                    };
                    self.draw_text_utf8(
                        &label,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: title_left,
                            top: card.top + 4.0,
                            right: card.right - 96.0,
                            bottom: card.top + 19.0,
                        },
                        rgba(0.96, 0.98, 1.0, 0.96 * alpha),
                    );

                    let pct_label = if row.is_quota {
                        format!("{}% / 100% quota", row.used_pct)
                    } else {
                        format!("{}% / 100%", row.used_pct)
                    };
                    self.draw_text_utf8(
                        &pct_label,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: card.right - 94.0,
                            top: card.top + 4.0,
                            right: card.right - 8.0,
                            bottom: card.top + 19.0,
                        },
                        rgba(ar, ag, ab, 0.95 * alpha),
                    );

                    let bar_bg = DipRect {
                        left: card.left + 10.0,
                        top: card.bottom - 8.0,
                        right: card.right - 10.0,
                        bottom: card.bottom - 4.0,
                    };
                    self.fill_round_rect(bar_bg, 2.0, rgba(1.0, 1.0, 1.0, 0.10 * alpha));
                    let frac = (row.used_pct as f32 / 100.0).clamp(0.0, 1.0);
                    if frac > 0.01 {
                        let bar_fg = DipRect {
                            left: bar_bg.left,
                            top: bar_bg.top,
                            right: bar_bg.left + (bar_bg.right - bar_bg.left) * frac,
                            bottom: bar_bg.bottom,
                        };
                        let col = if row.used_pct >= 85 {
                            rgba(0.99, 0.42, 0.42, 0.95 * alpha)
                        } else {
                            rgba(ar, ag, ab, 0.92 * alpha)
                        };
                        self.fill_round_rect(bar_fg, 2.0, col);
                    }
                }
            } else {
                let total_secs = state.total_screen_time_secs().max(1);
                let total_str = format!("Today: {}", format_duration_short(state.total_screen_time_secs()));
                self.draw_text_utf8(
                    &total_str,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: layout.body.right - 116.0,
                        top: layout.body.top + 4.0,
                        right: layout.body.right,
                        bottom: layout.body.top + 22.0,
                    },
                    rgba(ar, ag, ab, 0.95 * alpha),
                );

                let rows = state.top_screen_time_rows();
                let area = layout.ai_rows_area;
                if rows.is_empty() {
                    self.draw_text_utf8(
                        "Tracking foreground app screen time...",
                        &self.subtitle_format,
                        &to_d2d_rect(area),
                        rgba(0.72, 0.77, 0.86, 0.82 * alpha),
                    );
                } else {
                    let row_h = 31.0;
                    for (i, entry) in rows.iter().take(4).enumerate() {
                        let y0 = area.top + (i as f32) * (row_h + 4.0);
                        let card = DipRect {
                            left: area.left,
                            top: y0,
                            right: area.right,
                            bottom: y0 + row_h,
                        };
                        self.fill_round_rect(card, 8.0, rgba(1.0, 1.0, 1.0, 0.05 * alpha));

                        let title = if entry.is_ai {
                            format!("{}  [AI]", entry.name)
                        } else {
                            entry.name.clone()
                        };
                        self.draw_text_utf8(
                            &title,
                            &self.small_format,
                            &D2D_RECT_F {
                                left: card.left + 10.0,
                                top: card.top + 4.0,
                                right: card.right - 84.0,
                                bottom: card.top + 19.0,
                            },
                            rgba(0.96, 0.98, 1.0, 0.96 * alpha),
                        );

                        let pct = ((entry.secs as u64 * 100) / total_secs as u64).min(100);
                        self.draw_text_utf8(
                            &format!("{} ({pct}%)", format_duration_short(entry.secs)),
                            &self.small_format,
                            &D2D_RECT_F {
                                left: card.right - 82.0,
                                top: card.top + 4.0,
                                right: card.right - 8.0,
                                bottom: card.top + 19.0,
                            },
                            rgba(0.76, 0.82, 0.90, 0.90 * alpha),
                        );

                        let bar_bg = DipRect {
                            left: card.left + 10.0,
                            top: card.bottom - 8.0,
                            right: card.right - 10.0,
                            bottom: card.bottom - 4.0,
                        };
                        self.fill_round_rect(bar_bg, 2.0, rgba(1.0, 1.0, 1.0, 0.10 * alpha));
                        let frac = (entry.secs as f32 / total_secs as f32).clamp(0.02, 1.0);
                        let bar_fg = DipRect {
                            left: bar_bg.left,
                            top: bar_bg.top,
                            right: bar_bg.left + (bar_bg.right - bar_bg.left) * frac,
                            bottom: bar_bg.bottom,
                        };
                        let col = if entry.is_ai {
                            rgba(0.43, 0.91, 0.72, 0.92 * alpha)
                        } else {
                            rgba(ar, ag, ab, 0.88 * alpha)
                        };
                        self.fill_round_rect(bar_fg, 2.0, col);
                    }
                }
            }
        }
    }

    unsafe fn draw_notif_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            self.draw_pill_button(
                layout.notif_popup_toggle,
                if state.store.notif_popup_enabled {
                    "Pill Popups: ON"
                } else {
                    "Pill Popups: OFF"
                },
                if state.store.notif_popup_enabled {
                    rgba(ar, ag, ab, 0.24 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha)
                },
                rgba(0.97, 0.99, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.notif_clear_all,
                "Clear All",
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.92, 0.95, 1.0, alpha),
            );

            if !state.notifications.allowed {
                self.draw_text_utf8(
                    "Enable Windows Notification access for apps to mirror alerts here.",
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: layout.body.left + 4.0,
                        top: layout.body.top + 42.0,
                        right: layout.body.right,
                        bottom: layout.body.bottom,
                    },
                    rgba(0.75, 0.80, 0.88, 0.85 * alpha),
                );
                return;
            }

            if state.notifications.items.is_empty() {
                self.draw_text_utf8(
                    "All caught up! No active Windows notifications.",
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: layout.body.left + 4.0,
                        top: layout.body.top + 42.0,
                        right: layout.body.right,
                        bottom: layout.body.bottom,
                    },
                    rgba(0.72, 0.77, 0.86, 0.82 * alpha),
                );
                return;
            }

            for (i, item) in state.notifications.items.iter().take(4).enumerate() {
                let row = layout.notif_rows[i];
                self.fill_round_rect(row, 8.0, rgba(1.0, 1.0, 1.0, 0.055 * alpha));

                let head = format!("{}  \u{2022}  {}", item.app_name, item.title);
                self.draw_text_utf8(
                    &head,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: row.left + 8.0,
                        top: row.top + 3.0,
                        right: layout.notif_dismisses[i].left - 4.0,
                        bottom: row.top + 17.0,
                    },
                    rgba(0.97, 0.99, 1.0, alpha),
                );
                if !item.body.is_empty() {
                    self.draw_text_utf8(
                        &item.body,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: row.left + 8.0,
                            top: row.top + 16.0,
                            right: layout.notif_dismisses[i].left - 4.0,
                            bottom: row.bottom,
                        },
                        rgba(0.72, 0.77, 0.86, 0.82 * alpha),
                    );
                }
                self.draw_text_utf8(
                    "\u{00D7}",
                    &self.center_small_format,
                    &D2D_RECT_F {
                        left: layout.notif_dismisses[i].left,
                        top: layout.notif_dismisses[i].top + 4.0,
                        right: layout.notif_dismisses[i].right,
                        bottom: layout.notif_dismisses[i].bottom,
                    },
                    rgba(0.86, 0.62, 0.64, 0.86 * alpha),
                );
            }
        }
    }

    unsafe fn draw_clip_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            self.draw_pill_button(
                layout.clip_capture_toggle,
                if state.clipboard_capture_enabled {
                    "Capture: ON"
                } else {
                    "Capture: OFF"
                },
                if state.clipboard_capture_enabled {
                    rgba(0.43, 0.91, 0.72, 0.22 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha)
                },
                rgba(0.97, 0.99, 1.0, alpha),
            );
            if state.clip_copied_flash_until.is_some() {
                self.draw_text_utf8(
                    "Copied to clipboard!",
                    &self.small_format,
                    &D2D_RECT_F {
                        left: layout.clip_capture_toggle.right + 10.0,
                        top: layout.body.top + 4.0,
                        right: layout.clip_clear_all.left - 8.0,
                        bottom: layout.body.top + 22.0,
                    },
                    rgba(0.43, 0.91, 0.72, alpha),
                );
            }
            self.draw_pill_button(
                layout.clip_clear_all,
                "Clear",
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.92, 0.95, 1.0, alpha),
            );

            if state.clipboard_items.is_empty() {
                self.draw_text_utf8(
                    "Copy any text (Ctrl+C) and tap an item here to re-copy it.",
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: layout.body.left + 4.0,
                        top: layout.body.top + 42.0,
                        right: layout.body.right,
                        bottom: layout.body.bottom,
                    },
                    rgba(0.72, 0.77, 0.86, 0.82 * alpha),
                );
            } else {
                let start = state.clip_page * 4;
                for i in 0..4 {
                    let Some(entry) = state.clipboard_items.get(start + i) else {
                        break;
                    };
                    let row = layout.clip_rows[i];
                    self.fill_round_rect(row, 7.0, rgba(1.0, 1.0, 1.0, 0.055 * alpha));
                    self.draw_text_utf8(
                        &entry.time_label,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: row.left + 8.0,
                            top: row.top + 5.5,
                            right: row.left + 46.0,
                            bottom: row.bottom,
                        },
                        rgba(ar, ag, ab, 0.90 * alpha),
                    );
                    self.draw_text_utf8(
                        &entry.text,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: row.left + 48.0,
                            top: row.top + 5.5,
                            right: row.right - 8.0,
                            bottom: row.bottom,
                        },
                        rgba(0.95, 0.97, 1.0, 0.94 * alpha),
                    );
                }
            }

            let pages = state.clip_total_pages();
            self.draw_pill_button(
                layout.clip_prev_page,
                "<",
                rgba(1.0, 1.0, 1.0, 0.07 * alpha),
                rgba(0.88, 0.92, 0.98, alpha),
            );
            self.draw_pill_button(
                layout.clip_next_page,
                ">",
                rgba(1.0, 1.0, 1.0, 0.07 * alpha),
                rgba(0.88, 0.92, 0.98, alpha),
            );
            self.draw_text_utf8(
                &format!("Page {}/{}  \u{2022}  Tap item to copy", state.clip_page + 1, pages),
                &self.small_format,
                &D2D_RECT_F {
                    left: layout.clip_next_page.right + 8.0,
                    top: layout.clip_prev_page.top + 2.0,
                    right: layout.body.right,
                    bottom: layout.clip_prev_page.bottom,
                },
                rgba(0.70, 0.75, 0.84, 0.82 * alpha),
            );
        }
    }

    unsafe fn draw_focus_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        let x0 = layout.home_text_rect.left;
        let top = layout.body.top;
        unsafe {
            if state.breathe.active {
                let (phase_label, scale) = state.breathe.phase_label_and_scale();
                let rem = (60.0 - state.breathe.elapsed_s).ceil().max(0.0) as u32;
                self.draw_text_utf8(
                    &format!("{phase_label}  ({rem}s)"),
                    &self.title_format,
                    &D2D_RECT_F {
                        left: x0,
                        top: top + 2.0,
                        right: layout.body.right,
                        bottom: top + 24.0,
                    },
                    rgba(0.96, 0.98, 1.0, alpha),
                );

                // Expanding / contracting breathing ring.
                let cx = (x0 + layout.body.right) * 0.5;
                let cy = top + 58.0;
                let ring = D2D1_ELLIPSE {
                    point: vec2(cx, cy),
                    radiusX: 28.0 * scale,
                    radiusY: 28.0 * scale,
                };
                self.brush.SetColor(&rgba(0.43, 0.91, 0.72, 0.28 * alpha));
                self.d2d_ctx.FillEllipse(&ring, &self.brush);
                self.brush.SetColor(&rgba(0.43, 0.91, 0.72, 0.90 * alpha));
                self.d2d_ctx.DrawEllipse(&ring, &self.brush, 2.0, None);
            } else {
                let rem = state.focus.remaining_secs();
                let time_str = format!("{:02}:{:02}", rem / 60, rem % 60);
                self.draw_text_utf8(
                    &time_str,
                    &self.big_timer_format,
                    &D2D_RECT_F {
                        left: x0,
                        top: top - 2.0,
                        right: layout.body.right - 90.0,
                        bottom: top + 34.0,
                    },
                    rgba(0.98, 0.99, 1.0, alpha),
                );

                let status_label = if state.focus.running {
                    "Focusing"
                } else {
                    "Ready"
                };
                self.draw_text_utf8(
                    status_label,
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: layout.body.right - 84.0,
                        top: top + 10.0,
                        right: layout.body.right,
                        bottom: top + 30.0,
                    },
                    rgba(ar, ag, ab, 0.95 * alpha),
                );

                // Progress bar.
                let bar_bg = DipRect {
                    left: x0,
                    top: top + 38.0,
                    right: layout.body.right,
                    bottom: top + 44.0,
                };
                self.fill_round_rect(bar_bg, 3.0, rgba(1.0, 1.0, 1.0, 0.10 * alpha));
                let prog = state.focus.progress().clamp(0.0, 1.0);
                if prog > 0.01 {
                    let bar_fg = DipRect {
                        left: x0,
                        top: top + 38.0,
                        right: x0 + (layout.body.right - x0) * prog,
                        bottom: top + 44.0,
                    };
                    self.fill_round_rect(bar_fg, 3.0, rgba(ar, ag, ab, 0.92 * alpha));
                }

                // Preset buttons.
                let labels = ["15m", "25m", "45m"];
                let mins = [15u32, 25, 45];
                for (i, rect) in layout.focus_presets.iter().enumerate() {
                    let selected = state.focus.duration_secs / 60 == mins[i];
                    self.draw_pill_button(
                        *rect,
                        labels[i],
                        if selected {
                            rgba(ar, ag, ab, 0.24 * alpha)
                        } else {
                            rgba(1.0, 1.0, 1.0, 0.08 * alpha)
                        },
                        rgba(0.94, 0.96, 1.0, alpha),
                    );
                }
                self.draw_pill_button(
                    layout.focus_minus,
                    "-5",
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                    rgba(0.92, 0.95, 1.0, alpha),
                );
                self.draw_pill_button(
                    layout.focus_plus,
                    "+5",
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                    rgba(0.92, 0.95, 1.0, alpha),
                );
            }

            self.draw_pill_button(
                layout.focus_toggle,
                if state.focus.running {
                    "Pause"
                } else {
                    "Start Focus"
                },
                rgba(ar, ag, ab, 0.26 * alpha),
                rgba(0.98, 0.99, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.focus_reset,
                "Reset",
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.90, 0.93, 0.98, alpha),
            );
            self.draw_pill_button(
                layout.breathe_toggle,
                if state.breathe.active {
                    "Stop"
                } else {
                    "Breathe"
                },
                if state.breathe.active {
                    rgba(0.43, 0.91, 0.72, 0.26 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha)
                },
                rgba(0.92, 0.96, 1.0, alpha),
            );
        }
    }

    unsafe fn draw_todo_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        let is_typing = state.active_input == Some(InputTarget::Todo);
        unsafe {
            // Inline text input box.
            self.fill_round_rect(
                layout.todo_input,
                8.0,
                if is_typing {
                    rgba(ar, ag, ab, 0.16 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                },
            );
            if is_typing {
                self.stroke_round_rect(layout.todo_input, 8.0, rgba(ar, ag, ab, 0.85 * alpha), 1.0);
            }
            let input_text = if state.todo_draft.is_empty() {
                if is_typing {
                    "Type task + Enter..."
                } else {
                    "+ Click to type a task..."
                }
            } else {
                state.todo_draft.as_str()
            };
            let display_owned;
            let final_text = if is_typing && !state.todo_draft.is_empty() {
                display_owned = format!("{}|", state.todo_draft);
                display_owned.as_str()
            } else {
                input_text
            };
            self.draw_text_utf8(
                final_text,
                &self.subtitle_format,
                &D2D_RECT_F {
                    left: layout.todo_input.left + 8.0,
                    top: layout.todo_input.top + 5.0,
                    right: layout.todo_input.right - 8.0,
                    bottom: layout.todo_input.bottom,
                },
                if state.todo_draft.is_empty() {
                    rgba(0.68, 0.74, 0.84, 0.80 * alpha)
                } else {
                    rgba(0.97, 0.99, 1.0, alpha)
                },
            );

            self.draw_pill_button(
                layout.todo_add_btn,
                "Add",
                rgba(ar, ag, ab, 0.26 * alpha),
                rgba(0.98, 0.99, 1.0, alpha),
            );

            // Quick-add preset chips.
            for (i, rect) in layout.todo_presets.iter().enumerate() {
                self.draw_pill_button(
                    *rect,
                    &format!("+ {}", TODO_PRESETS[i]),
                    rgba(1.0, 1.0, 1.0, 0.06 * alpha),
                    rgba(0.84, 0.89, 0.96, 0.90 * alpha),
                );
            }

            // Visible page of 4 tasks.
            let start = state.todo_page * 4;
            if state.store.todos.is_empty() {
                self.draw_text_utf8(
                    "No tasks yet. Type above or tap a quick preset!",
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: layout.body.left + 4.0,
                        top: layout.body.top + 74.0,
                        right: layout.body.right,
                        bottom: layout.body.top + 96.0,
                    },
                    rgba(0.68, 0.74, 0.84, 0.78 * alpha),
                );
            } else {
                for row in 0..4 {
                    let Some(item) = state.store.todos.get(start + row) else {
                        break;
                    };
                    let row_rect = layout.todo_rows[row];
                    self.fill_round_rect(row_rect, 6.0, rgba(1.0, 1.0, 1.0, 0.04 * alpha));

                    // Checkbox square.
                    let cb = DipRect {
                        left: row_rect.left + 6.0,
                        top: row_rect.top + 4.0,
                        right: row_rect.left + 17.0,
                        bottom: row_rect.top + 15.0,
                    };
                    if item.done {
                        self.fill_round_rect(cb, 3.0, rgba(0.43, 0.91, 0.72, 0.88 * alpha));
                    } else {
                        self.stroke_round_rect(cb, 3.0, rgba(0.75, 0.80, 0.88, 0.65 * alpha), 1.0);
                    }

                    let text_col = if item.done {
                        rgba(0.60, 0.65, 0.74, 0.72 * alpha)
                    } else {
                        rgba(0.94, 0.97, 1.0, 0.95 * alpha)
                    };
                    self.draw_text_utf8(
                        &item.text,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: cb.right + 8.0,
                            top: row_rect.top + 2.5,
                            right: layout.todo_deletes[row].left - 4.0,
                            bottom: row_rect.bottom,
                        },
                        text_col,
                    );

                    // Delete "x".
                    self.draw_text_utf8(
                        "\u{00D7}",
                        &self.center_small_format,
                        &D2D_RECT_F {
                            left: layout.todo_deletes[row].left,
                            top: row_rect.top + 1.5,
                            right: layout.todo_deletes[row].right,
                            bottom: row_rect.bottom,
                        },
                        rgba(0.85, 0.60, 0.62, 0.82 * alpha),
                    );
                }
            }

            // Footer pagination + clear done.
            let pages = state.todo_total_pages();
            self.draw_pill_button(
                layout.todo_prev_page,
                "<",
                rgba(1.0, 1.0, 1.0, 0.07 * alpha),
                rgba(0.88, 0.92, 0.98, alpha),
            );
            self.draw_pill_button(
                layout.todo_next_page,
                ">",
                rgba(1.0, 1.0, 1.0, 0.07 * alpha),
                rgba(0.88, 0.92, 0.98, alpha),
            );
            self.draw_text_utf8(
                &format!("Page {}/{}", state.todo_page + 1, pages),
                &self.small_format,
                &D2D_RECT_F {
                    left: layout.todo_next_page.right + 8.0,
                    top: layout.todo_prev_page.top + 2.0,
                    right: layout.todo_clear_done.left - 6.0,
                    bottom: layout.todo_prev_page.bottom,
                },
                rgba(0.70, 0.75, 0.84, 0.82 * alpha),
            );
            self.draw_pill_button(
                layout.todo_clear_done,
                "Clear Done",
                rgba(1.0, 1.0, 1.0, 0.07 * alpha),
                rgba(0.90, 0.93, 0.98, 0.90 * alpha),
            );
        }
    }

    unsafe fn draw_calendar_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            // Left month header.
            self.draw_pill_button(
                layout.cal_prev_month,
                "<",
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.92, 0.95, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.cal_next_month,
                ">",
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.92, 0.95, 1.0, alpha),
            );
            let month_title = format!(
                "{} {}",
                month_name(state.cal_view_month),
                state.cal_view_year
            );
            self.draw_text_utf8(
                &month_title,
                &self.center_small_format,
                &D2D_RECT_F {
                    left: layout.cal_prev_month.right,
                    top: layout.cal_prev_month.top + 2.5,
                    right: layout.cal_next_month.left,
                    bottom: layout.cal_prev_month.bottom,
                },
                rgba(0.96, 0.98, 1.0, alpha),
            );

            // Weekday header row.
            const WDAYS: [&str; 7] = ["M", "T", "W", "T", "F", "S", "S"];
            let cw = (layout.cal_grid.right - layout.cal_grid.left) / 7.0;
            for (c, wd) in WDAYS.iter().enumerate() {
                let x0 = layout.cal_grid.left + (c as f32) * cw;
                self.draw_text_utf8(
                    wd,
                    &self.center_small_format,
                    &D2D_RECT_F {
                        left: x0,
                        top: layout.body.top + 22.0,
                        right: x0 + cw,
                        bottom: layout.body.top + 37.0,
                    },
                    rgba(0.62, 0.68, 0.78, 0.80 * alpha),
                );
            }

            // 7x6 day cells.
            let first_wd = first_weekday_mon0(state.cal_view_year, state.cal_view_month) as usize;
            let dim = days_in_month(state.cal_view_year, state.cal_view_month) as usize;
            for idx in 0..42 {
                if idx < first_wd || idx >= first_wd + dim {
                    continue;
                }
                let day = (idx - first_wd + 1) as u8;
                let cell = layout.cal_cell(idx);
                let is_today = state.cal_view_year == state.now_local.year
                    && state.cal_view_month == state.now_local.month
                    && day == state.now_local.day;
                let is_selected = day == state.cal_selected_day;

                if is_selected {
                    self.fill_round_rect(cell, 6.0, rgba(ar, ag, ab, 0.30 * alpha));
                } else if is_today {
                    self.stroke_round_rect(cell, 6.0, rgba(ar, ag, ab, 0.85 * alpha), 1.0);
                }

                self.draw_text_utf8(
                    &format!("{day}"),
                    &self.center_small_format,
                    &D2D_RECT_F {
                        left: cell.left,
                        top: cell.top + 2.0,
                        right: cell.right,
                        bottom: cell.bottom,
                    },
                    if is_selected || is_today {
                        rgba(0.98, 0.99, 1.0, alpha)
                    } else {
                        rgba(0.82, 0.86, 0.94, 0.88 * alpha)
                    },
                );

                if state.day_has_event(day) {
                    let dot = D2D1_ELLIPSE {
                        point: vec2((cell.left + cell.right) * 0.5, cell.bottom - 2.5),
                        radiusX: 1.5,
                        radiusY: 1.5,
                    };
                    self.brush.SetColor(&rgba(0.43, 0.91, 0.72, alpha));
                    self.d2d_ctx.FillEllipse(&dot, &self.brush);
                }
            }

            // Right side: Selected date details & notes.
            let right_x = layout.cal_note_input.left;
            let date_header = format!(
                "{} {}, {}  \u{2022}  {:02}:{:02}",
                month_name(state.cal_view_month),
                state.cal_selected_day,
                state.cal_view_year,
                state.now_local.hour,
                state.now_local.minute
            );
            self.draw_text_utf8(
                &date_header,
                &self.title_format,
                &D2D_RECT_F {
                    left: right_x,
                    top: layout.body.top,
                    right: layout.body.right,
                    bottom: layout.body.top + 22.0,
                },
                rgba(0.96, 0.98, 1.0, alpha),
            );

            let events = state.selected_day_events();
            if events.is_empty() {
                self.draw_text_utf8(
                    "No notes for this date.",
                    &self.small_format,
                    &D2D_RECT_F {
                        left: right_x,
                        top: layout.body.top + 34.0,
                        right: layout.body.right,
                        bottom: layout.body.top + 56.0,
                    },
                    rgba(0.68, 0.74, 0.84, 0.75 * alpha),
                );
            } else {
                for (row, (_, ev)) in events.iter().take(2).enumerate() {
                    let y0 = layout.body.top + 34.0 + (row as f32) * 20.0;
                    let row_rect = DipRect {
                        left: right_x,
                        top: y0,
                        right: layout.body.right,
                        bottom: y0 + 18.0,
                    };
                    self.fill_round_rect(row_rect, 5.0, rgba(1.0, 1.0, 1.0, 0.05 * alpha));
                    self.draw_text_utf8(
                        &ev.note,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: right_x + 6.0,
                            top: y0 + 2.0,
                            right: layout.cal_note_deletes[row].left - 2.0,
                            bottom: y0 + 18.0,
                        },
                        rgba(0.92, 0.96, 1.0, 0.94 * alpha),
                    );
                    self.draw_text_utf8(
                        "\u{00D7}",
                        &self.center_small_format,
                        &D2D_RECT_F {
                            left: layout.cal_note_deletes[row].left,
                            top: y0 + 1.5,
                            right: layout.cal_note_deletes[row].right,
                            bottom: y0 + 18.0,
                        },
                        rgba(0.85, 0.60, 0.62, 0.82 * alpha),
                    );
                }
            }

            // Inline calendar note input.
            let is_typing = state.active_input == Some(InputTarget::CalendarNote);
            self.fill_round_rect(
                layout.cal_note_input,
                7.0,
                if is_typing {
                    rgba(ar, ag, ab, 0.16 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                },
            );
            if is_typing {
                self.stroke_round_rect(
                    layout.cal_note_input,
                    7.0,
                    rgba(ar, ag, ab, 0.85 * alpha),
                    1.0,
                );
            }
            let note_owned;
            let note_str = if state.cal_note_draft.is_empty() {
                if is_typing {
                    "Note + Enter..."
                } else {
                    "+ Add note..."
                }
            } else if is_typing {
                note_owned = format!("{}|", state.cal_note_draft);
                note_owned.as_str()
            } else {
                state.cal_note_draft.as_str()
            };
            self.draw_text_utf8(
                note_str,
                &self.small_format,
                &D2D_RECT_F {
                    left: layout.cal_note_input.left + 6.0,
                    top: layout.cal_note_input.top + 4.5,
                    right: layout.cal_note_input.right - 6.0,
                    bottom: layout.cal_note_input.bottom,
                },
                if state.cal_note_draft.is_empty() {
                    rgba(0.68, 0.74, 0.84, 0.80 * alpha)
                } else {
                    rgba(0.97, 0.99, 1.0, alpha)
                },
            );
            self.draw_pill_button(
                layout.cal_note_add,
                "Add",
                rgba(ar, ag, ab, 0.25 * alpha),
                rgba(0.98, 0.99, 1.0, alpha),
            );

            for (i, rect) in layout.cal_quick_notes.iter().enumerate() {
                self.draw_pill_button(
                    *rect,
                    &format!("+{}", CAL_QUICK_NOTES[i]),
                    rgba(1.0, 1.0, 1.0, 0.06 * alpha),
                    rgba(0.84, 0.89, 0.96, 0.88 * alpha),
                );
            }
        }
    }

    unsafe fn draw_apps_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            self.draw_pill_button(
                layout.app_toggle_recent,
                if state.store.recent_capture_enabled {
                    "Recent Apps: ON"
                } else {
                    "Recent Apps: OFF"
                },
                if state.store.recent_capture_enabled {
                    rgba(0.43, 0.91, 0.72, 0.22 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha)
                },
                rgba(0.95, 0.97, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.app_pin_last,
                "+ Pin Last App",
                rgba(ar, ag, ab, 0.18 * alpha),
                rgba(0.95, 0.97, 1.0, alpha),
            );

            let tiles = state.visible_app_tiles();
            for (i, tile) in tiles.iter().enumerate() {
                let rect = layout.app_tiles[i];
                let fav_rect = layout.app_fav_btns[i];
                let full_tile = DipRect {
                    left: rect.left,
                    top: rect.top,
                    right: fav_rect.right,
                    bottom: rect.bottom,
                };
                self.fill_round_rect(full_tile, 9.0, rgba(1.0, 1.0, 1.0, 0.06 * alpha));

                // 2-letter app badge.
                let badge = DipRect {
                    left: rect.left + 6.0,
                    top: rect.top + 6.0,
                    right: rect.left + 32.0,
                    bottom: rect.bottom - 6.0,
                };
                self.fill_round_rect(badge, 7.0, rgba(ar, ag, ab, 0.24 * alpha));
                let initials: String = tile.name.chars().take(2).collect();
                self.draw_text_utf8(
                    &initials,
                    &self.center_small_format,
                    &D2D_RECT_F {
                        left: badge.left,
                        top: badge.top + 5.5,
                        right: badge.right,
                        bottom: badge.bottom,
                    },
                    rgba(0.98, 0.99, 1.0, alpha),
                );

                // App name & role.
                self.draw_text_utf8(
                    &tile.name,
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: badge.right + 8.0,
                        top: rect.top + 5.0,
                        right: rect.right - 2.0,
                        bottom: rect.top + 21.0,
                    },
                    rgba(0.96, 0.98, 1.0, alpha),
                );
                self.draw_text_utf8(
                    if tile.is_fav { "Favorite" } else { "Recent" },
                    &self.small_format,
                    &D2D_RECT_F {
                        left: badge.right + 8.0,
                        top: rect.top + 20.0,
                        right: rect.right - 2.0,
                        bottom: rect.bottom,
                    },
                    rgba(0.68, 0.74, 0.84, 0.78 * alpha),
                );

                // Star / unpin button.
                self.draw_text_utf8(
                    if tile.is_fav { "\u{2605}" } else { "\u{2606}" },
                    &self.center_small_format,
                    &D2D_RECT_F {
                        left: fav_rect.left,
                        top: fav_rect.top + 11.0,
                        right: fav_rect.right,
                        bottom: fav_rect.bottom,
                    },
                    if tile.is_fav {
                        rgba(0.99, 0.80, 0.35, 0.95 * alpha)
                    } else {
                        rgba(0.75, 0.80, 0.88, 0.75 * alpha)
                    },
                );
            }
        }
    }

    unsafe fn draw_pet_eyes(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        eye: &crate::pet::EyeFrame,
        ar: f32,
        ag: f32,
        ab: f32,
    ) {
        let base_x = layout.pet_center_x + eye.shake_x;
        let base_y = layout.pet_center_y + eye.center_y;

        if layout.expand_t > 0.15 {
            unsafe {
                let halo_r = if state.breathe.active {
                    let (_, sc) = state.breathe.phase_label_and_scale();
                    28.0 * layout.pet_scale * sc
                } else {
                    25.0 * layout.pet_scale
                };
                self.brush
                    .SetColor(&rgba(ar, ag, ab, 0.09 * layout.expand_t));
                let halo = D2D1_ELLIPSE {
                    point: vec2(base_x, layout.pet_center_y),
                    radiusX: halo_r,
                    radiusY: halo_r,
                };
                self.d2d_ctx.FillEllipse(&halo, &self.brush);
            }
        }

        let eyes = [
            (base_x + eye.left_center_x, eye.left_openness, eye.left_brow_tilt),
            (base_x + eye.right_center_x, eye.right_openness, eye.right_brow_tilt),
        ];

        for (cx, openness, brow_tilt) in eyes {
            if eye.happy_arch > 0.5 && openness > 0.4 {
                unsafe {
                    self.brush.SetColor(&rgba(0.95, 0.98, 1.0, 0.96));
                    let p0 = vec2(cx - eye.eye_rx * 1.05, base_y + 1.5 * layout.pet_scale);
                    let p1 = vec2(cx, base_y - 3.2 * layout.pet_scale);
                    let p2 = vec2(cx + eye.eye_rx * 1.05, base_y + 1.5 * layout.pet_scale);
                    let _ = self.d2d_ctx.DrawLine(
                        p0,
                        p1,
                        &self.brush,
                        2.6 * layout.pet_scale,
                        &self.round_stroke,
                    );
                    let _ = self.d2d_ctx.DrawLine(
                        p1,
                        p2,
                        &self.brush,
                        2.6 * layout.pet_scale,
                        &self.round_stroke,
                    );
                }
            } else {
                let ry = (eye.eye_ry * openness).max(1.15);
                let ex = cx + eye.pupil_offset_x;
                let ey = base_y + eye.pupil_offset_y;

                unsafe {
                    self.brush.SetColor(&rgba(ar, ag, ab, 0.24));
                    let glow = D2D1_ELLIPSE {
                        point: vec2(ex, ey),
                        radiusX: eye.eye_rx + 1.6,
                        radiusY: ry + 1.6,
                    };
                    self.d2d_ctx.FillEllipse(&glow, &self.brush);

                    self.brush.SetColor(&rgba(0.94, 0.98, 1.0, 0.97));
                    let body = D2D1_ELLIPSE {
                        point: vec2(ex, ey),
                        radiusX: eye.eye_rx,
                        radiusY: ry,
                    };
                    self.d2d_ctx.FillEllipse(&body, &self.brush);

                    if openness > 0.50 {
                        self.brush.SetColor(&rgba(ar, ag, ab, 0.78));
                        let glint = D2D1_ELLIPSE {
                            point: vec2(ex - eye.eye_rx * 0.28, ey - ry * 0.30),
                            radiusX: 1.15 * layout.pet_scale,
                            radiusY: 1.15 * layout.pet_scale,
                        };
                        self.d2d_ctx.FillEllipse(&glint, &self.brush);
                    }

                    if brow_tilt.abs() > 0.05 {
                        let brow_y = base_y - ry - 2.6 * layout.pet_scale;
                        let slope = brow_tilt * 2.4 * layout.pet_scale;
                        let brow_color = if eye.mood == Mood::Angry {
                            rgba(1.0, 0.48, 0.42, 0.95)
                        } else {
                            rgba(ar, ag, ab, 0.85)
                        };
                        self.brush.SetColor(&brow_color);
                        let _ = self.d2d_ctx.DrawLine(
                            vec2(cx - eye.eye_rx * 1.15, brow_y - slope),
                            vec2(cx + eye.eye_rx * 1.15, brow_y + slope),
                            &self.brush,
                            1.75 * layout.pet_scale,
                            &self.round_stroke,
                        );
                    }

                    if eye.tear_alpha > 0.05 {
                        self.brush.SetColor(&rgba(0.55, 0.84, 1.0, eye.tear_alpha));
                        let tear = D2D1_ELLIPSE {
                            point: vec2(
                                cx + eye.eye_rx * 0.55,
                                base_y + ry + 1.8 * layout.pet_scale,
                            ),
                            radiusX: 1.2 * layout.pet_scale,
                            radiusY: 1.5 * layout.pet_scale,
                        };
                        self.d2d_ctx.FillEllipse(&tear, &self.brush);
                    }
                }
            }
        }

        if let Some(phase) = eye.sleep_zzz_phase {
            let rise = phase * 9.0 * layout.pet_scale;
            let z_alpha = (1.0 - (phase - 0.5).abs() * 1.8).clamp(0.15, 0.85);
            let z_rect = D2D_RECT_F {
                left: base_x + 17.0 * layout.pet_scale,
                top: base_y - 11.0 * layout.pet_scale - rise,
                right: base_x + 36.0 * layout.pet_scale,
                bottom: base_y + 4.0 * layout.pet_scale - rise,
            };
            unsafe {
                self.draw_text_utf8(
                    if phase < 0.5 { "z" } else { "Z" },
                    &self.small_format,
                    &z_rect,
                    rgba(ar, ag, ab, z_alpha),
                );
            }
        }
    }

    unsafe fn draw_lyrics_panel(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            self.fill_round_rect(layout.lyrics_rect, 10.0, rgba(1.0, 1.0, 1.0, 0.05 * alpha));
        }
        let line1_rect = D2D_RECT_F {
            left: layout.lyrics_rect.left + 8.0,
            top: layout.lyrics_rect.top + 6.0,
            right: layout.lyrics_rect.right - 8.0,
            bottom: layout.lyrics_rect.top + 26.0,
        };
        let line2_rect = D2D_RECT_F {
            left: layout.lyrics_rect.left + 8.0,
            top: layout.lyrics_rect.top + 26.0,
            right: layout.lyrics_rect.right - 8.0,
            bottom: layout.lyrics_rect.bottom - 2.0,
        };

        let (cur_opt, next_opt) = state.active_lyrics();
        match &state.lyrics {
            LyricsState::Idle | LyricsState::Loading => unsafe {
                self.draw_text_utf8(
                    "Fetching lyrics...",
                    &self.small_format,
                    &line1_rect,
                    rgba(ar, ag, ab, 0.78 * alpha),
                );
            },
            LyricsState::Ready(LyricsData::Instrumental) => unsafe {
                self.draw_text_utf8(
                    "\u{266A} Instrumental",
                    &self.subtitle_format,
                    &line1_rect,
                    rgba(ar, ag, ab, 0.88 * alpha),
                );
            },
            LyricsState::Ready(LyricsData::NotFound) => unsafe {
                self.draw_text_utf8(
                    "No lyrics found on LRCLIB",
                    &self.small_format,
                    &line1_rect,
                    rgba(0.68, 0.73, 0.82, 0.72 * alpha),
                );
            },
            LyricsState::Ready(LyricsData::NetworkError) => unsafe {
                self.draw_text_utf8(
                    "Lyrics unavailable (network error)",
                    &self.small_format,
                    &line1_rect,
                    rgba(0.99, 0.45, 0.45, 0.86 * alpha),
                );
            },
            LyricsState::Ready(LyricsData::Plain(_)) => unsafe {
                if let Some(first) = cur_opt {
                    self.draw_text_utf8(
                        first,
                        &self.subtitle_format,
                        &line1_rect,
                        rgba(0.95, 0.97, 1.0, 0.94 * alpha),
                    );
                }
                self.draw_text_utf8(
                    "(unsynced lyrics)",
                    &self.small_format,
                    &line2_rect,
                    rgba(0.68, 0.73, 0.82, 0.65 * alpha),
                );
            },
            LyricsState::Ready(LyricsData::Synced(_)) => unsafe {
                let primary = cur_opt.unwrap_or("\u{2022} \u{2022} \u{2022}");
                self.draw_text_utf8(
                    primary,
                    &self.subtitle_format,
                    &line1_rect,
                    rgba(0.97, 0.99, 1.0, 0.98 * alpha),
                );
                if let Some(next_line) = next_opt {
                    self.draw_text_utf8(
                        next_line,
                        &self.small_format,
                        &line2_rect,
                        rgba(0.70, 0.75, 0.84, 0.66 * alpha),
                    );
                }
            },
        }
    }

    unsafe fn draw_time_and_equalizer(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        let eq_y = (layout.play_pause_hit.top + layout.play_pause_hit.bottom) * 0.5;
        unsafe {
            self.draw_equalizer(
                layout.body.right - 14.0,
                eq_y,
                state.media.is_playing,
                state.media_phase,
                ar,
                ag,
                ab,
                alpha,
            );
        }

        if state.media.duration_ms > 0 {
            let pos_s = (state.current_position_ms() / 1000).max(0);
            let dur_s = (state.media.duration_ms / 1000).max(0);
            let time_text = format!(
                "{}:{:02} / {}:{:02}",
                pos_s / 60,
                pos_s % 60,
                dur_s / 60,
                dur_s % 60
            );
            let time_rect = D2D_RECT_F {
                left: layout.next_hit.right + 10.0,
                top: layout.play_pause_hit.top + 6.0,
                right: layout.body.right - 22.0,
                bottom: layout.play_pause_hit.bottom,
            };
            unsafe {
                self.draw_text_utf8(
                    &time_text,
                    &self.small_format,
                    &time_rect,
                    rgba(0.72, 0.76, 0.84, 0.76 * alpha),
                );
            }
        }
    }

    unsafe fn draw_media_controls(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            self.fill_round_rect(layout.prev_hit, 12.0, rgba(1.0, 1.0, 1.0, 0.08 * alpha));
            let px = (layout.prev_hit.left + layout.prev_hit.right) * 0.5;
            let py = (layout.prev_hit.top + layout.prev_hit.bottom) * 0.5;
            self.brush.SetColor(&rgba(0.92, 0.95, 1.0, 0.9 * alpha));
            let _ = self.d2d_ctx.DrawLine(
                vec2(px - 3.5, py - 4.0),
                vec2(px - 3.5, py + 4.0),
                &self.brush,
                1.7,
                &self.round_stroke,
            );
            let _ = self.d2d_ctx.DrawLine(
                vec2(px + 3.5, py - 4.0),
                vec2(px - 1.0, py),
                &self.brush,
                1.7,
                &self.round_stroke,
            );
            let _ = self.d2d_ctx.DrawLine(
                vec2(px - 1.0, py),
                vec2(px + 3.5, py + 4.0),
                &self.brush,
                1.7,
                &self.round_stroke,
            );

            self.fill_round_rect(layout.play_pause_hit, 14.0, rgba(ar, ag, ab, 0.24 * alpha));
            let mx = (layout.play_pause_hit.left + layout.play_pause_hit.right) * 0.5;
            let my = (layout.play_pause_hit.top + layout.play_pause_hit.bottom) * 0.5;
            self.brush.SetColor(&rgba(0.96, 0.98, 1.0, 0.96 * alpha));
            if state.media.is_playing {
                let _ = self.d2d_ctx.DrawLine(
                    vec2(mx - 2.6, my - 4.2),
                    vec2(mx - 2.6, my + 4.2),
                    &self.brush,
                    2.2,
                    &self.round_stroke,
                );
                let _ = self.d2d_ctx.DrawLine(
                    vec2(mx + 2.6, my - 4.2),
                    vec2(mx + 2.6, my + 4.2),
                    &self.brush,
                    2.2,
                    &self.round_stroke,
                );
            } else {
                let _ = self.d2d_ctx.DrawLine(
                    vec2(mx - 2.8, my - 4.4),
                    vec2(mx - 2.8, my + 4.4),
                    &self.brush,
                    2.0,
                    &self.round_stroke,
                );
                let _ = self.d2d_ctx.DrawLine(
                    vec2(mx - 2.8, my - 4.4),
                    vec2(mx + 4.2, my),
                    &self.brush,
                    2.0,
                    &self.round_stroke,
                );
                let _ = self.d2d_ctx.DrawLine(
                    vec2(mx + 4.2, my),
                    vec2(mx - 2.8, my + 4.4),
                    &self.brush,
                    2.0,
                    &self.round_stroke,
                );
            }

            self.fill_round_rect(layout.next_hit, 12.0, rgba(1.0, 1.0, 1.0, 0.08 * alpha));
            let nx = (layout.next_hit.left + layout.next_hit.right) * 0.5;
            let ny = (layout.next_hit.top + layout.next_hit.bottom) * 0.5;
            self.brush.SetColor(&rgba(0.92, 0.95, 1.0, 0.9 * alpha));
            let _ = self.d2d_ctx.DrawLine(
                vec2(nx - 3.5, ny - 4.0),
                vec2(nx + 1.0, ny),
                &self.brush,
                1.7,
                &self.round_stroke,
            );
            let _ = self.d2d_ctx.DrawLine(
                vec2(nx + 1.0, ny),
                vec2(nx - 3.5, ny + 4.0),
                &self.brush,
                1.7,
                &self.round_stroke,
            );
            let _ = self.d2d_ctx.DrawLine(
                vec2(nx + 3.5, ny - 4.0),
                vec2(nx + 3.5, ny + 4.0),
                &self.brush,
                1.7,
                &self.round_stroke,
            );
        }
    }

    unsafe fn draw_equalizer(
        &self,
        left_x: f32,
        center_y: f32,
        is_playing: bool,
        phase: f32,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            self.brush.SetColor(&rgba(ar, ag, ab, 0.92 * alpha));
            for i in 0..3 {
                let bar_x = left_x + (i as f32) * 4.5;
                let half_h = if is_playing {
                    let wave = (phase + (i as f32) * 1.45).sin().abs();
                    2.4 + wave * 4.8
                } else {
                    2.2
                };
                let bar = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: bar_x,
                        top: center_y - half_h,
                        right: bar_x + 2.4,
                        bottom: center_y + half_h,
                    },
                    radiusX: 1.2,
                    radiusY: 1.2,
                };
                self.d2d_ctx.FillRoundedRectangle(&bar, &self.brush);
            }
        }
    }

    unsafe fn draw_pill_button(
        &self,
        rect: DipRect,
        label: &str,
        bg: D2D1_COLOR_F,
        fg: D2D1_COLOR_F,
    ) {
        let radius = ((rect.bottom - rect.top) * 0.5).min(10.0);
        unsafe {
            self.fill_round_rect(rect, radius, bg);
            let text_rect = D2D_RECT_F {
                left: rect.left + 3.0,
                top: rect.top + ((rect.bottom - rect.top - 13.0) * 0.5).max(1.0),
                right: rect.right - 3.0,
                bottom: rect.bottom,
            };
            self.draw_text_utf8(label, &self.center_small_format, &text_rect, fg);
        }
    }

    unsafe fn fill_round_rect(&self, rect: DipRect, radius: f32, color: D2D1_COLOR_F) {
        let rr = D2D1_ROUNDED_RECT {
            rect: to_d2d_rect(rect),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.brush.SetColor(&color);
            self.d2d_ctx.FillRoundedRectangle(&rr, &self.brush);
        }
    }

    unsafe fn stroke_round_rect(&self, rect: DipRect, radius: f32, color: D2D1_COLOR_F, width: f32) {
        let rr = D2D1_ROUNDED_RECT {
            rect: to_d2d_rect(rect),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            self.brush.SetColor(&color);
            self.d2d_ctx.DrawRoundedRectangle(&rr, &self.brush, width, None);
        }
    }

    unsafe fn draw_text_utf8(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        rect: &D2D_RECT_F,
        color: D2D1_COLOR_F,
    ) {
        let mut buf = [0u16; 96];
        let mut len = 0usize;
        for unit in text.encode_utf16() {
            if len < buf.len() {
                buf[len] = unit;
                len += 1;
            } else {
                break;
            }
        }
        unsafe {
            self.brush.SetColor(&color);
            self.d2d_ctx.DrawText(
                &buf[..len],
                format,
                rect,
                &self.brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

fn create_d3d_device() -> Result<ID3D11Device> {
    let levels = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
    let mut device = None;

    let hr = unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            Default::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )
    };
    if hr.is_ok() {
        if let Some(dev) = device {
            return Ok(dev);
        }
    }

    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_WARP,
            Default::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    device.ok_or_else(|| windows::core::Error::from_thread())
}

pub fn canvas_physical_size(dpi: f32) -> (u32, u32) {
    let scale = (dpi / 96.0).max(1.0);
    (
        (CANVAS_WIDTH_DIP * scale).ceil() as u32,
        (CANVAS_HEIGHT_DIP * scale).ceil() as u32,
    )
}

const fn to_d2d_rect(r: DipRect) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

const fn rgba(r: f32, g: f32, b: f32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

const fn vec2(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

fn create_text_format(
    factory: &IDWriteFactory,
    weight: windows::Win32::Graphics::DirectWrite::DWRITE_FONT_WEIGHT,
    size: f32,
    align: DWRITE_TEXT_ALIGNMENT,
) -> Result<IDWriteTextFormat> {
    // SAFETY: Static UTF-16 font and locale names.
    unsafe {
        let fmt = factory.CreateTextFormat(
            w!("Segoe UI Variable Text"),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            size,
            w!("en-US"),
        )?;
        fmt.SetTextAlignment(align)?;
        fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
        if let Ok(ellipsis) = factory.CreateEllipsisTrimmingSign(&fmt) {
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            let _ = fmt.SetTrimming(&trimming, &ellipsis);
        }
        Ok(fmt)
    }
}
