//! Direct2D and DirectComposition renderer for tabs, pet eyes, media, focus, todo, calendar, and apps.

use std::cell::RefCell;
use std::collections::HashMap;

use windows::core::{w, Interface, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_GRADIENT_STOP, D2D1_PIXEL_FORMAT,
    D2D_RECT_F, D2D_SIZE_U,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1Bitmap1, ID2D1Device, ID2D1DeviceContext, ID2D1Factory1,
    ID2D1SolidColorBrush, ID2D1StrokeStyle, D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
    D2D1_BITMAP_OPTIONS_TARGET, D2D1_BITMAP_PROPERTIES1, D2D1_BUFFER_PRECISION_8BPC_UNORM,
    D2D1_CAP_STYLE_ROUND, D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED, D2D1_COLOR_SPACE_SRGB,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_EXTEND_MODE_CLAMP,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_LINE_JOIN_ROUND, D2D1_ROUNDED_RECT,
    D2D1_STROKE_STYLE_PROPERTIES1,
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
    DWRITE_TEXT_ALIGNMENT_TRAILING,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGIDevice, IDXGIDevice3, IDXGIFactory2, IDXGISurface, IDXGISwapChain1, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};
use windows_numerics::{Matrix3x2, Vector2};

use crate::app::{
    days_in_month, first_weekday_mon0, month_name, AppState, CreatorKind, InputTarget,
    ReactionPhase,
};
use crate::pet::Mood;
use crate::providers::hud::HudKind;
use crate::providers::lyrics::{LyricsData, LyricsState};
use crate::providers::metrics::MetricKind;
use crate::providers::screentime::format_duration_short;
use crate::providers::updater::{local_build_rev, local_tag_display, UpdateState, LOCAL_VERSION};
use crate::providers::weather::WeatherState;
use crate::settings::{
    CollapsedStyle, CustomSkinShape, InteractionFreq, PetSkin, ThemePreset, STYLE_PALETTE,
    THEME_BG_PALETTE,
};
use crate::ui::{
    AiSubView, DipRect, DockSubView, FocusSubView, GamesSubView, IslandLayout, IslandTab,
    ScreenTimeRange, SystemSubView, CAL_QUICK_NOTES, CANVAS_HEIGHT_DIP, CANVAS_WIDTH_DIP,
    TODO_PRESETS,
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
    right_small_format: IDWriteTextFormat,
    center_small_format: IDWriteTextFormat,
    icon_format: IDWriteTextFormat,
    chess_piece_format: IDWriteTextFormat,
    swapchain: IDXGISwapChain1,
    _dcomp_device: IDCompositionDevice,
    _dcomp_target: IDCompositionTarget,
    _dcomp_visual: IDCompositionVisual,
    target_bitmap: Option<ID2D1Bitmap1>,
    brush: ID2D1SolidColorBrush,
    round_stroke: ID2D1StrokeStyle,
    icon_cache: RefCell<HashMap<String, Option<ID2D1Bitmap1>>>,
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
        let right_small_format = create_text_format(
            &dwrite_factory,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            10.5,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
        )?;
        let center_small_format = create_text_format(
            &dwrite_factory,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            10.5,
            DWRITE_TEXT_ALIGNMENT_CENTER,
        )?;
        let icon_format = unsafe {
            let fmt = dwrite_factory.CreateTextFormat(
                w!("Segoe MDL2 Assets"),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                13.0,
                w!("en-US"),
            )?;
            fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            fmt.SetParagraphAlignment(windows::Win32::Graphics::DirectWrite::DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            fmt
        };
        let chess_piece_format = create_text_format(
            &dwrite_factory,
            DWRITE_FONT_WEIGHT_NORMAL,
            14.0,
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
            right_small_format,
            center_small_format,
            icon_format,
            chess_piece_format,
            swapchain,
            _dcomp_device: dcomp_device,
            _dcomp_target: dcomp_target,
            _dcomp_visual: dcomp_visual,
            target_bitmap: None,
            brush,
            round_stroke,
            icon_cache: RefCell::new(HashMap::new()),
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

            if state.is_visible && state.game_overlay_active() {
                // NVIDIA Alt+R style minimal top-right performance bar (no Koko pet):
                // FPS <val> | GPU <val> | CPU <val> | LAT <val>
                let hud_w = 340.0;
                let hud_h = 26.0;
                let cx = (layout.pill.left + layout.pill.right) * 0.5;
                let hud = DipRect {
                    left: (cx - hud_w * 0.5).max(0.0),
                    top: layout.pill.top,
                    right: cx + hud_w * 0.5,
                    bottom: layout.pill.top + hud_h,
                };
                self.fill_round_rect(hud, 5.0, rgba(0.02, 0.02, 0.04, 0.68));
                self.stroke_round_rect(hud, 5.0, rgba(1.0, 1.0, 1.0, 0.14), 1.0);

                let fps_str = if state.metrics.fps > 0 {
                    format!("FPS  {}", state.metrics.fps)
                } else {
                    "FPS  N/A".to_string()
                };
                let gpu_str = format!("GPU  {}%", state.metrics.gpu_pct);
                let cpu_str = format!("CPU  {}%", state.metrics.cpu_pct);
                let lat_str = format!("LAT  {:.0}ms", state.frame_latency_ms());

                let items = [
                    fps_str.as_str(),
                    gpu_str.as_str(),
                    cpu_str.as_str(),
                    lat_str.as_str(),
                ];
                let seg_w = hud_w / 4.0;
                for (i, text) in items.iter().enumerate() {
                    let sl = hud.left + (i as f32) * seg_w;
                    let sr = sl + seg_w;
                    if i > 0 {
                        self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.34));
                        self.d2d_ctx.DrawLine(
                            vec2(sl, hud.top + 6.0),
                            vec2(sl, hud.bottom - 6.0),
                            &self.brush,
                            1.0,
                            None,
                        );
                    }
                    let seg_rect = DipRect {
                        left: sl + 2.0,
                        top: hud.top,
                        right: sr - 2.0,
                        bottom: hud.bottom,
                    };
                    self.draw_text_utf8(
                        text,
                        &self.center_small_format,
                        &to_d2d_rect(seg_rect),
                        rgba(1.0, 1.0, 1.0, 0.98),
                    );
                }
                self.d2d_ctx.EndDraw(None, None)?;
                self.swapchain.Present(0, Default::default()).ok()?;
                return Ok(());
            }

            if state.is_visible {
                let pill_rect = to_d2d_rect(layout.pill);
                let pill_rounded = D2D1_ROUNDED_RECT {
                    rect: pill_rect,
                    radiusX: layout.radius,
                    radiusY: layout.radius,
                };

                // Pill glass background styled by selected ThemePreset or Custom Theme.
                let active_custom_th = state
                    .store
                    .active_custom_theme
                    .and_then(|i| state.store.custom_themes.get(i));
                let base_bg = if let Some(ct) = active_custom_th {
                    rgba(
                        ct.bg_rgb.0 as f32 / 255.0,
                        ct.bg_rgb.1 as f32 / 255.0,
                        ct.bg_rgb.2 as f32 / 255.0,
                        0.93,
                    )
                } else {
                    match state.store.theme_preset {
                        ThemePreset::Obsidian => rgba(0.032, 0.036, 0.052, 0.98),
                        ThemePreset::Frosted => rgba(0.085, 0.105, 0.155, 0.95),
                        ThemePreset::Neon => rgba(0.024, 0.032, 0.092, 0.98),
                        ThemePreset::Rose => rgba(0.105, 0.036, 0.072, 0.98),
                        ThemePreset::Glassmorphism => rgba(0.075, 0.082, 0.155, 0.90),
                        ThemePreset::Violet => rgba(0.052, 0.030, 0.108, 0.98),
                        ThemePreset::Emerald => rgba(0.022, 0.068, 0.054, 0.98),
                    }
                };
                self.brush.SetColor(&base_bg);
                self.d2d_ctx.FillRoundedRectangle(&pill_rounded, &self.brush);

                // Layered translucent tint + specular sheen for Glassmorphism theme.
                if active_custom_th.is_none()
                    && state.store.theme_preset == ThemePreset::Glassmorphism
                {
                    let inner_h = (layout.pill.bottom - layout.pill.top).max(1.0);
                    let top_sheen = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: layout.pill.left + 1.0,
                            top: layout.pill.top + 1.0,
                            right: layout.pill.right - 1.0,
                            bottom: layout.pill.top + inner_h * 0.48,
                        },
                        radiusX: (layout.radius - 1.0).max(1.0),
                        radiusY: (layout.radius - 1.0).max(1.0),
                    };
                    self.brush.SetColor(&rgba(0.60, 0.72, 1.0, 0.10));
                    self.d2d_ctx.FillRoundedRectangle(&top_sheen, &self.brush);

                    let right_glow = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: (layout.pill.left + layout.pill.right) * 0.42,
                            top: layout.pill.top + 1.0,
                            right: layout.pill.right - 1.0,
                            bottom: layout.pill.bottom - 1.0,
                        },
                        radiusX: (layout.radius - 1.0).max(1.0),
                        radiusY: (layout.radius - 1.0).max(1.0),
                    };
                    self.brush.SetColor(&rgba(0.92, 0.30, 0.56, 0.09));
                    self.d2d_ctx.FillRoundedRectangle(&right_glow, &self.brush);
                }

                // Smooth multi-stop linear gradient glow for Violet & Emerald dark jewel themes.
                if active_custom_th.is_none() {
                    let palette = match state.store.theme_preset {
                        ThemePreset::Violet => Some((
                            (0.62, 0.34, 1.0),  // bottom amethyst glow
                            (0.82, 0.62, 1.0),  // subtle top specular sheen
                        )),
                        ThemePreset::Emerald => Some((
                            (0.08, 0.88, 0.56), // bottom jade glow
                            (0.54, 1.0, 0.82),  // subtle top specular sheen
                        )),
                        _ => None,
                    };
                    if let Some(((gr, gg, gb), (sr, sg, sb))) = palette {
                        let inner_h = (layout.pill.bottom - layout.pill.top).max(1.0);
                        let glow_stops = [
                            D2D1_GRADIENT_STOP {
                                position: 0.0,
                                color: rgba(gr, gg, gb, 0.0),
                            },
                            D2D1_GRADIENT_STOP {
                                position: 0.50,
                                color: rgba(gr, gg, gb, 0.015),
                            },
                            D2D1_GRADIENT_STOP {
                                position: 0.82,
                                color: rgba(gr, gg, gb, 0.06),
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.0,
                                color: rgba(gr, gg, gb, 0.14),
                            },
                        ];
                        if let Ok(stop_coll) = self.d2d_ctx.CreateGradientStopCollection(
                            &glow_stops,
                            D2D1_COLOR_SPACE_SRGB,
                            D2D1_COLOR_SPACE_SRGB,
                            D2D1_BUFFER_PRECISION_8BPC_UNORM,
                            D2D1_EXTEND_MODE_CLAMP,
                            D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
                        ) {
                            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                startPoint: vec2(layout.pill.left, layout.pill.top),
                                endPoint: vec2(layout.pill.left, layout.pill.bottom),
                            };
                            if let Ok(grad_brush) =
                                self.d2d_ctx.CreateLinearGradientBrush(&props, None, &stop_coll)
                            {
                                self.d2d_ctx.FillRoundedRectangle(&pill_rounded, &grad_brush);
                            }
                        }

                        // Delicate top-down specular sheen for liquid-glass depth.
                        if inner_h >= 24.0 {
                            let sheen_stops = [
                                D2D1_GRADIENT_STOP {
                                    position: 0.0,
                                    color: rgba(sr, sg, sb, 0.085),
                                },
                                D2D1_GRADIENT_STOP {
                                    position: 0.38,
                                    color: rgba(sr, sg, sb, 0.0),
                                },
                            ];
                            if let Ok(sheen_coll) = self.d2d_ctx.CreateGradientStopCollection(
                                &sheen_stops,
                                D2D1_COLOR_SPACE_SRGB,
                                D2D1_COLOR_SPACE_SRGB,
                                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                                D2D1_EXTEND_MODE_CLAMP,
                                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
                            ) {
                                let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                    startPoint: vec2(layout.pill.left, layout.pill.top),
                                    endPoint: vec2(layout.pill.left, layout.pill.bottom),
                                };
                                if let Ok(sheen_brush) = self.d2d_ctx.CreateLinearGradientBrush(
                                    &props,
                                    None,
                                    &sheen_coll,
                                ) {
                                    self.d2d_ctx.FillRoundedRectangle(&pill_rounded, &sheen_brush);
                                }
                            }
                        }
                    }
                }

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
                    let rim_col = if let Some(ct) = active_custom_th {
                        rgba(
                            ct.accent_rgb.0 as f32 / 255.0,
                            ct.accent_rgb.1 as f32 / 255.0,
                            ct.accent_rgb.2 as f32 / 255.0,
                            0.38 + 0.16 * hover_boost,
                        )
                    } else {
                        match state.store.theme_preset {
                            ThemePreset::Neon => rgba(0.28, 0.88, 1.0, 0.46 + 0.16 * hover_boost),
                            ThemePreset::Rose => rgba(1.0, 0.42, 0.68, 0.42 + 0.16 * hover_boost),
                            ThemePreset::Frosted => rgba(0.84, 0.92, 1.0, 0.34 + 0.14 * hover_boost),
                            ThemePreset::Glassmorphism => {
                                rgba(0.76, 0.84, 1.0, 0.40 + 0.16 * hover_boost)
                            }
                            ThemePreset::Violet => rgba(0.72, 0.46, 1.0, 0.46 + 0.16 * hover_boost),
                            ThemePreset::Emerald => {
                                rgba(0.18, 0.94, 0.62, 0.46 + 0.16 * hover_boost)
                            }
                            ThemePreset::Obsidian => rgba(1.0, 1.0, 1.0, 0.20 + 0.12 * hover_boost),
                        }
                    };
                    self.brush.SetColor(&rim_col);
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
                    }
                } else {
                    let collapsed_alpha = (1.0 - layout.expand_t * 2.4).clamp(0.0, 1.0);
                    if collapsed_alpha > 0.02 {
                        self.draw_collapsed_strip(state, layout, ar, ag, ab, collapsed_alpha);
                    }

                    // Draw pet eyes in collapsed mode, or inside Home / Focus-Timer / Games tabs (excluding full-width Leaderboard).
                    let show_pet = layout.expand_t < 0.35
                        || state.is_update_required()
                        || state.active_tab == IslandTab::Home
                        || (state.active_tab == IslandTab::Games
                            && state.games_sub_view != GamesSubView::Leaderboard)
                        || (state.active_tab == IslandTab::Focus
                            && state.focus_sub_view == FocusSubView::Timer);
                    if show_pet {
                        self.draw_pet_eyes(state, layout, &eye_frame, ar, ag, ab);
                    }
                }

                // Expanded mode header tabs and body content (locked when mandatory update is pending).
                if layout.expand_t > 0.35 {
                    let ui_alpha = ((layout.expand_t - 0.35) / 0.65).clamp(0.0, 1.0);
                    if state.is_update_required() {
                        self.draw_update_gate(state, layout, ui_alpha);
                    } else {
                        self.draw_expanded_header(state, layout, ar, ag, ab, ui_alpha);
                        match state.active_tab {
                        IslandTab::Home => {
                            self.draw_home_tab(state, layout, eye_frame.mood, ar, ag, ab, ui_alpha)
                        }
                        IslandTab::System => {
                            match state.sys_sub_view {
                                SystemSubView::Stats => {
                                    self.draw_stats_tab(state, layout, ar, ag, ab, ui_alpha)
                                }
                                SystemSubView::Weather => {
                                    self.draw_weather_tab(state, layout, ar, ag, ab, ui_alpha)
                                }
                                SystemSubView::Notif => {
                                    self.draw_notif_tab(state, layout, ar, ag, ab, ui_alpha)
                                }
                                SystemSubView::Settings => {
                                    self.draw_settings_tab(state, layout, ar, ag, ab, ui_alpha)
                                }
                            }
                        }
                        IslandTab::Focus => {
                            match state.focus_sub_view {
                                FocusSubView::Timer => {
                                    self.draw_focus_tab(state, layout, ar, ag, ab, ui_alpha)
                                }
                                FocusSubView::Todo => {
                                    self.draw_todo_tab(state, layout, ar, ag, ab, ui_alpha)
                                }
                                FocusSubView::Calendar => {
                                    self.draw_calendar_tab(state, layout, ar, ag, ab, ui_alpha)
                                }
                            }
                        }
                        IslandTab::Games => {
                            let labels = [
                                GamesSubView::StarCatch.label(),
                                GamesSubView::TicTacToe.label(),
                                GamesSubView::Reaction.label(),
                                GamesSubView::KokoRun.label(),
                                GamesSubView::Chess.label(),
                                GamesSubView::Snake.label(),
                                GamesSubView::Game2048.label(),
                                GamesSubView::Leaderboard.label(),
                            ];
                            self.draw_sub_tabs(
                                &layout.games_sub_tabs,
                                &labels,
                                state.games_sub_view as usize,
                                ar,
                                ag,
                                ab,
                                ui_alpha,
                            );
                            self.draw_games_tab(state, layout, ar, ag, ab, ui_alpha);
                        }
                        IslandTab::Ai => self.draw_ai_tab(state, layout, ar, ag, ab, ui_alpha),
                        IslandTab::Dock => {
                            match state.dock_sub_view {
                                DockSubView::Apps => {
                                    self.draw_apps_tab(state, layout, ar, ag, ab, ui_alpha)
                                }
                                DockSubView::Shelf => {
                                    self.draw_shelf_tab(state, layout, ar, ag, ab, ui_alpha)
                                }
                                DockSubView::Clip => {
                                    self.draw_clip_tab(state, layout, ar, ag, ab, ui_alpha)
                                }
                            }
                        }
                        IslandTab::Dev => self.draw_dev_tab(state, layout, ar, ag, ab, ui_alpha),
                    }
                    if state.has_volume_osd() {
                        let cx = (layout.pill.left + layout.pill.right) * 0.5;
                        let osd = DipRect {
                            left: cx - 78.0,
                            top: layout.pill.bottom - 34.0,
                            right: cx + 78.0,
                            bottom: layout.pill.bottom - 10.0,
                        };
                        self.fill_round_rect(osd, 12.0, rgba(0.06, 0.08, 0.12, 0.94 * ui_alpha));
                        self.stroke_round_rect(osd, 12.0, rgba(ar, ag, ab, 0.60 * ui_alpha), 1.0);
                        let lbl = if state.volume.muted {
                            "Muted".to_string()
                        } else {
                            format!("Vol {}%", state.volume.percent)
                        };
                        self.draw_text_utf8(
                            &lbl,
                            &self.small_format,
                            &D2D_RECT_F {
                                left: osd.left + 10.0,
                                top: osd.top + 3.0,
                                right: osd.left + 68.0,
                                bottom: osd.bottom,
                            },
                            rgba(0.96, 0.98, 1.0, 0.98 * ui_alpha),
                        );
                        let bar_bg = DipRect {
                            left: osd.left + 66.0,
                            top: (osd.top + osd.bottom) * 0.5 - 2.5,
                            right: osd.right - 10.0,
                            bottom: (osd.top + osd.bottom) * 0.5 + 2.5,
                        };
                        self.fill_round_rect(bar_bg, 2.5, rgba(1.0, 1.0, 1.0, 0.16 * ui_alpha));
                        if !state.volume.muted && state.volume.percent > 0 {
                            let fw = (bar_bg.right - bar_bg.left)
                                * (state.volume.percent as f32 / 100.0).clamp(0.0, 1.0);
                            self.fill_round_rect(
                                DipRect {
                                    left: bar_bg.left,
                                    top: bar_bg.top,
                                    right: bar_bg.left + fw,
                                    bottom: bar_bg.bottom,
                                },
                                2.5,
                                rgba(ar, ag, ab, 0.96 * ui_alpha),
                            );
                        }
                    }
                    }
                }
            }

            self.d2d_ctx.EndDraw(None, None)?;
            self.swapchain.Present(0, Default::default()).ok()?;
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
        // Draw privacy dots first (Mic orange, Cam green) at right edge if active.
        unsafe {
            let dot_y = (layout.pill.top + layout.pill.bottom) * 0.5;
            let collapsed_media_showing = state.media.has_track()
                && state.store.collapsed_style != CollapsedStyle::EyesOnly
                && !state.has_active_notif_toast()
                && state.active_hud_event().is_none()
                && state.active_download_banner().is_none()
                && state.active_speech().is_none()
                && state.active_alert_text().is_none()
                && !state.has_volume_osd();
            let mut right_edge = if collapsed_media_showing {
                layout.collapsed_play_hit.left - 6.0
            } else {
                layout.pill.right - 10.0
            };
            if state.privacy.cam_active {
                let cam_dot = D2D1_ELLIPSE {
                    point: vec2(right_edge, dot_y),
                    radiusX: 3.2,
                    radiusY: 3.2,
                };
                self.brush.SetColor(&rgba(0.24, 0.88, 0.44, 0.98 * alpha));
                self.d2d_ctx.FillEllipse(&cam_dot, &self.brush);
                right_edge -= 9.0;
            }
            if state.privacy.mic_active || state.stt_listening {
                let mic_dot = D2D1_ELLIPSE {
                    point: vec2(right_edge, dot_y),
                    radiusX: 3.2,
                    radiusY: 3.2,
                };
                self.brush.SetColor(&if state.stt_listening {
                    rgba(1.0, 0.34, 0.34, 0.98 * alpha)
                } else {
                    rgba(1.0, 0.56, 0.14, 0.98 * alpha)
                });
                self.d2d_ctx.FillEllipse(&mic_dot, &self.brush);
            }
        }

        if let Some(ev) = state.active_hud_event() {
            let area = layout.collapsed_media_rect;
            let (badge_col, badge_txt) = match ev.kind {
                HudKind::Wifi => (
                    if ev.active {
                        rgba(0.26, 0.86, 0.62, alpha)
                    } else {
                        rgba(0.99, 0.48, 0.42, alpha)
                    },
                    "WiFi",
                ),
                HudKind::Bluetooth => (
                    if ev.active {
                        rgba(0.36, 0.72, 0.99, alpha)
                    } else {
                        rgba(0.62, 0.66, 0.74, alpha)
                    },
                    "BT",
                ),
                HudKind::Volume => (rgba(ar, ag, ab, alpha), "Vol"),
                HudKind::Brightness => (rgba(1.0, 0.84, 0.34, alpha), "BRI"),
                HudKind::Power => (
                    if ev.active {
                        rgba(0.35, 0.90, 0.56, alpha)
                    } else {
                        rgba(0.99, 0.76, 0.36, alpha)
                    },
                    "PWR",
                ),
                HudKind::CapsLock => (
                    if ev.active {
                        rgba(0.98, 0.80, 0.38, alpha)
                    } else {
                        rgba(0.65, 0.70, 0.78, alpha)
                    },
                    "CAPS",
                ),
            };
            let badge_r = DipRect {
                left: area.left,
                top: area.top + 1.0,
                right: area.left + 36.0,
                bottom: area.bottom - 1.0,
            };
            self.draw_pill_button(
                badge_r,
                badge_txt,
                rgba(badge_col.r, badge_col.g, badge_col.b, 0.24 * alpha),
                badge_col,
            );
            if matches!(ev.kind, HudKind::Volume | HudKind::Brightness) {
                let pct = ev.level_pct.unwrap_or(0);
                let label_r = D2D_RECT_F {
                    left: badge_r.right + 8.0,
                    top: area.top + 1.0,
                    right: badge_r.right + 78.0,
                    bottom: area.bottom,
                };
                let bar_x0 = badge_r.right + 82.0;
                let bar_x1 = (area.right - 14.0).max(bar_x0 + 24.0);
                let bar_y = (area.top + area.bottom) * 0.5;
                let bar_bg = DipRect {
                    left: bar_x0,
                    top: bar_y - 3.0,
                    right: bar_x1,
                    bottom: bar_y + 3.0,
                };
                unsafe {
                    self.draw_text_utf8(&ev.title, &self.subtitle_format, &label_r, badge_col);
                    self.fill_round_rect(bar_bg, 3.0, rgba(1.0, 1.0, 1.0, 0.14 * alpha));
                    if pct > 0 {
                        let bar_fg = DipRect {
                            left: bar_x0,
                            top: bar_y - 3.0,
                            right: bar_x0 + (bar_x1 - bar_x0) * (pct as f32 / 100.0),
                            bottom: bar_y + 3.0,
                        };
                        self.fill_round_rect(bar_fg, 3.0, badge_col);
                    }
                }
            } else {
                let txt_r = D2D_RECT_F {
                    left: badge_r.right + 10.0,
                    top: area.top + 1.0,
                    right: area.right - 12.0,
                    bottom: area.bottom,
                };
                unsafe {
                    self.draw_text_utf8(
                        &ev.title,
                        &self.subtitle_format,
                        &txt_r,
                        rgba(0.96, 0.98, 1.0, 0.98 * alpha),
                    );
                }
            }
            return;
        }
        if let Some(dl) = state.active_download_banner() {
            let area = layout.collapsed_media_rect;
            let badge_r = DipRect {
                left: area.left,
                top: area.top + 1.0,
                right: area.left + 30.0,
                bottom: area.bottom - 1.0,
            };
            self.draw_pill_button(
                badge_r,
                "DL",
                rgba(ar, ag, ab, 0.28 * alpha),
                rgba(0.95, 0.99, 1.0, alpha),
            );
            let status_txt = if let Some(pct) = dl.pct {
                format!("{}  {pct}%", dl.label)
            } else if dl.bytes_done > 0 {
                let mb = dl.bytes_done as f64 / (1024.0 * 1024.0);
                format!("{}  {mb:.1} MB", dl.label)
            } else {
                dl.label.clone()
            };
            let txt_r = D2D_RECT_F {
                left: badge_r.right + 8.0,
                top: area.top,
                right: area.right - 10.0,
                bottom: area.bottom - 6.0,
            };
            let bar_x0 = badge_r.right + 8.0;
            let bar_x1 = (area.right - 10.0).max(bar_x0 + 24.0);
            let bar_w = bar_x1 - bar_x0;
            let bar_y = area.bottom - 4.0;
            let bar_bg = DipRect {
                left: bar_x0,
                top: bar_y - 2.0,
                right: bar_x1,
                bottom: bar_y + 2.0,
            };
            unsafe {
                self.draw_text_utf8(
                    &status_txt,
                    &self.small_format,
                    &txt_r,
                    rgba(0.95, 0.98, 1.0, 0.96 * alpha),
                );
                self.fill_round_rect(bar_bg, 2.0, rgba(1.0, 1.0, 1.0, 0.14 * alpha));
                if let Some(pct) = dl.pct {
                    let fw = bar_w * (pct as f32 / 100.0).clamp(0.0, 1.0);
                    if fw > 1.0 {
                        self.fill_round_rect(
                            DipRect {
                                left: bar_x0,
                                top: bar_y - 2.0,
                                right: bar_x0 + fw,
                                bottom: bar_y + 2.0,
                            },
                            2.0,
                            rgba(ar, ag, ab, 0.95 * alpha),
                        );
                    }
                } else {
                    let seg_w = (bar_w * 0.32).max(16.0);
                    let travel = (bar_w - seg_w).max(0.0);
                    let phase = (state.media_phase * 0.65).sin() * 0.5 + 0.5;
                    let sx = bar_x0 + travel * phase;
                    self.fill_round_rect(
                        DipRect {
                            left: sx,
                            top: bar_y - 2.0,
                            right: sx + seg_w,
                            bottom: bar_y + 2.0,
                        },
                        2.0,
                        rgba(ar, ag, ab, 0.92 * alpha),
                    );
                }
            }
            return;
        }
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
        if state.has_volume_osd() {
            let area = layout.collapsed_media_rect;
            let label = if state.volume.muted {
                "Muted".to_string()
            } else {
                format!("Vol {}%", state.volume.percent)
            };
            let label_r = D2D_RECT_F {
                left: area.left,
                top: area.top + 1.0,
                right: area.left + 68.0,
                bottom: area.bottom,
            };
            let bar_x0 = area.left + 72.0;
            let bar_x1 = (area.right - 18.0).max(bar_x0 + 24.0);
            let bar_y = (area.top + area.bottom) * 0.5;
            let bar_bg = DipRect {
                left: bar_x0,
                top: bar_y - 3.0,
                right: bar_x1,
                bottom: bar_y + 3.0,
            };
            let frac = if state.volume.muted {
                0.0
            } else {
                state.volume.percent as f32 / 100.0
            };
            unsafe {
                self.draw_text_utf8(&label, &self.subtitle_format, &label_r, rgba(ar, ag, ab, 0.98 * alpha));
                self.fill_round_rect(bar_bg, 3.0, rgba(1.0, 1.0, 1.0, 0.14 * alpha));
                if frac > 0.01 {
                    let bar_fg = DipRect {
                        left: bar_x0,
                        top: bar_y - 3.0,
                        right: bar_x0 + (bar_x1 - bar_x0) * frac,
                        bottom: bar_y + 3.0,
                    };
                    self.fill_round_rect(bar_fg, 3.0, rgba(ar, ag, ab, 0.96 * alpha));
                }
            }
            return;
        }
        if let Some(speech) = state.active_speech() {
            let mut rect = to_d2d_rect(layout.collapsed_media_rect);
            rect.right = (rect.right - 18.0).max(rect.left + 20.0);
            unsafe {
                self.draw_text_utf8(
                    speech,
                    &self.subtitle_format,
                    &rect,
                    rgba(ar, ag, ab, 0.98 * alpha),
                );
            }
            return;
        }
        if let Some(alert) = state.active_alert_text() {
            let mut rect = to_d2d_rect(layout.collapsed_media_rect);
            rect.right = (rect.right - 18.0).max(rect.left + 20.0);
            let msg = format!("\u{26A0} {alert}");
            unsafe {
                self.draw_text_utf8(
                    &msg,
                    &self.subtitle_format,
                    &rect,
                    rgba(1.0, 0.48, 0.42, 0.98 * alpha),
                );
            }
            return;
        }
        if state.store.collapsed_style == CollapsedStyle::EyesOnly
            && !state.has_active_notif_toast()
        {
            if !state.privacy.mic_active && !state.privacy.cam_active {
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
            }
            return;
        }
        if state.media.has_track() {
            let mut media_rect = to_d2d_rect(layout.collapsed_media_rect);
            let priv_pad = if state.privacy.mic_active && state.privacy.cam_active {
                24.0
            } else if state.privacy.mic_active || state.privacy.cam_active {
                14.0
            } else {
                4.0
            };
            media_rect.right = (layout.collapsed_play_hit.left - priv_pad).max(media_rect.left + 20.0);
            let (active_line, _) = state.active_lyrics();
            let (text, color) = match active_line {
                Some(line) => (line, rgba(0.97, 0.99, 1.0, 0.96 * alpha)),
                None => (
                    state.media.title.as_str(),
                    rgba(0.88, 0.91, 0.98, 0.90 * alpha),
                ),
            };
            let eq_cx = (layout.collapsed_play_hit.left + layout.collapsed_play_hit.right) * 0.5;
            unsafe {
                self.draw_text_utf8(text, &self.subtitle_format, &media_rect, color);
                self.draw_equalizer(
                    eq_cx,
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
            const GLYPHS: [&str; 16] = [
                "\u{E80F}", // Home
                "\u{E9D9}", // Stats
                "\u{E753}", // Weather
                "\u{EA8F}", // Notif
                "\u{E916}", // Timer
                "\u{E762}", // To-Do
                "\u{E787}", // Calendar
                "\u{E7FC}", // Games
                "\u{E99A}", // AI Usage
                "\u{E917}", // Screen Time
                "\u{E8BD}", // Agent
                "\u{E8A9}", // Apps
                "\u{E8B7}", // Shelf
                "\u{E77F}", // Clip
                "\u{E943}", // Dev
                "\u{E713}", // Settings (last)
            ];
            let active_idx: usize = match state.active_tab {
                IslandTab::Home => 0,
                IslandTab::System => match state.sys_sub_view {
                    SystemSubView::Stats => 1,
                    SystemSubView::Weather => 2,
                    SystemSubView::Notif => 3,
                    SystemSubView::Settings => 15,
                },
                IslandTab::Focus => match state.focus_sub_view {
                    FocusSubView::Timer => 4,
                    FocusSubView::Todo => 5,
                    FocusSubView::Calendar => 6,
                },
                IslandTab::Games => 7,
                IslandTab::Ai => match state.ai_sub_view {
                    AiSubView::AiUsage => 8,
                    AiSubView::ScreenTime => 9,
                    AiSubView::Agent => 10,
                },
                IslandTab::Dock => match state.dock_sub_view {
                    DockSubView::Apps => 11,
                    DockSubView::Shelf => 12,
                    DockSubView::Clip => 13,
                },
                IslandTab::Dev => 14,
            };
            for (idx, rect) in layout.top_icons.iter().enumerate() {
                let active = idx == active_idx;
                let bg_alpha = if active { 0.28 } else { 0.05 };
                let color = if active {
                    rgba(ar, ag, ab, bg_alpha * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, bg_alpha * alpha)
                };
                self.fill_round_rect(*rect, 6.0, color);

                let text_col = if active {
                    rgba(0.98, 0.99, 1.0, alpha)
                } else {
                    rgba(0.72, 0.77, 0.86, 0.85 * alpha)
                };
                let tr = D2D_RECT_F {
                    left: rect.left,
                    top: rect.top,
                    right: rect.right,
                    bottom: rect.bottom,
                };
                self.draw_text_utf8(GLYPHS[idx], &self.icon_format, &tr, text_col);

                if idx == 3 && !state.notifications.items.is_empty() {
                    let dot = D2D1_ELLIPSE {
                        point: vec2(rect.right - 4.0, rect.top + 4.5),
                        radiusX: 2.5,
                        radiusY: 2.5,
                    };
                    self.brush.SetColor(&rgba(0.99, 0.72, 0.36, alpha));
                    self.d2d_ctx.FillEllipse(&dot, &self.brush);
                }
            }

            // Draw Ambient / Lock / Reorient buttons only on the Home tab (keeps header clean).
            if state.active_tab == IslandTab::Home {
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
            }

            // Collapse chevron ("^").
            // Fast App Search magnifying-glass button in the top horizontal row.
            let sx = (layout.header_search_hit.left + layout.header_search_hit.right) * 0.5;
            let sy = (layout.header_search_hit.top + layout.header_search_hit.bottom) * 0.5;
            let sbtn = D2D1_ELLIPSE {
                point: vec2(sx, sy),
                radiusX: 10.0,
                radiusY: 10.0,
            };
            self.brush.SetColor(&rgba(0.38, 0.78, 1.0, 0.16 * alpha));
            self.d2d_ctx.FillEllipse(&sbtn, &self.brush);
            self.brush.SetColor(&rgba(0.38, 0.78, 1.0, 0.42 * alpha));
            self.d2d_ctx.DrawEllipse(&sbtn, &self.brush, 0.9, None);
            // Magnifying glass lens + handle
            self.brush.SetColor(&rgba(0.92, 0.97, 1.0, 0.95 * alpha));
            self.d2d_ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: vec2(sx - 1.2, sy - 1.2),
                    radiusX: 3.3,
                    radiusY: 3.3,
                },
                &self.brush,
                1.35,
                None,
            );
            let _ = self.d2d_ctx.DrawLine(
                vec2(sx + 1.3, sy + 1.3),
                vec2(sx + 4.1, sy + 4.1),
                &self.brush,
                1.45,
                &self.round_stroke,
            );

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

    unsafe fn draw_star_catch_arena(
        &self,
        state: &AppState,
        arena: DipRect,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        self.fill_round_rect(arena, 10.0, rgba(1.0, 1.0, 1.0, 0.05 * alpha));
        self.stroke_round_rect(arena, 10.0, rgba(ar, ag, ab, 0.32 * alpha), 1.0);
        let aw = arena.right - arena.left;
        let ah = arena.bottom - arena.top;

        unsafe {
            for star in &state.mini_game.stars {
                let sx = arena.left + 12.0 + (aw - 24.0) * star.x.clamp(0.0, 1.0);
                let sy = arena.top + 8.0 + (ah - 22.0) * star.y.clamp(0.0, 1.0);
                let star_col = if star.is_golden {
                    rgba(1.0, 0.84, 0.25, alpha)
                } else {
                    rgba(ar, ag, ab, alpha)
                };
                self.brush.SetColor(&star_col);
                let dot = D2D1_ELLIPSE {
                    point: vec2(sx, sy),
                    radiusX: if star.is_golden { 6.0 } else { 4.6 },
                    radiusY: if star.is_golden { 6.0 } else { 4.6 },
                };
                self.d2d_ctx.FillEllipse(&dot, &self.brush);
            }
        }

        let px = arena.left + aw * state.mini_game.paddle_x;
        let paddle = DipRect {
            left: (px - 22.0).max(arena.left + 4.0),
            top: arena.bottom - 12.0,
            right: (px + 22.0).min(arena.right - 4.0),
            bottom: arena.bottom - 5.0,
        };
        self.fill_round_rect(paddle, 3.5, rgba(0.96, 0.98, 1.0, 0.95 * alpha));
    }

    unsafe fn draw_koko_runner_arena(
        &self,
        state: &AppState,
        arena: DipRect,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        self.fill_round_rect(arena, 10.0, rgba(0.05, 0.06, 0.11, 0.90 * alpha));
        self.stroke_round_rect(arena, 10.0, rgba(ar, ag, ab, 0.34 * alpha), 1.0);

        let aw = arena.right - arena.left;
        let ah = arena.bottom - arena.top;
        let ground_y = arena.bottom - 13.0;
        let r = &state.runner_game;

        unsafe {
            // Subtle parallax stars inside sky.
            for i in 0..6 {
                let phase = ((i as f32 * 0.19) + 1.0 - r.ground_offset * 0.35).rem_euclid(1.0);
                let sx = arena.left + 12.0 + phase * (aw - 24.0);
                let sy = arena.top + 10.0 + ((i * 19) % 34) as f32;
                self.brush.SetColor(&rgba(0.75, 0.85, 1.0, 0.30 * alpha));
                self.d2d_ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: vec2(sx, sy),
                        radiusX: 1.2,
                        radiusY: 1.2,
                    },
                    &self.brush,
                );
            }

            // Ground line & scrolling dashes.
            self.brush.SetColor(&rgba(ar, ag, ab, 0.55 * alpha));
            let _ = self.d2d_ctx.DrawLine(
                vec2(arena.left + 8.0, ground_y),
                vec2(arena.right - 8.0, ground_y),
                &self.brush,
                1.4,
                None,
            );
            self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.22 * alpha));
            let dash_step = 28.0;
            let shift = (r.ground_offset * dash_step) % dash_step;
            let mut gx = arena.left + 14.0 - shift;
            while gx < arena.right - 16.0 {
                let x0 = gx.max(arena.left + 10.0);
                let x1 = (gx + 10.0).min(arena.right - 10.0);
                if x1 > x0 + 2.0 {
                    let _ = self.d2d_ctx.DrawLine(
                        vec2(x0, ground_y + 5.0),
                        vec2(x1, ground_y + 5.0),
                        &self.brush,
                        1.2,
                        &self.round_stroke,
                    );
                }
                gx += dash_step;
            }

            // Golden fish/star coins.
            for coin in &r.coins {
                let cx = arena.left + 10.0 + (aw - 20.0) * coin.x;
                if cx < arena.left + 12.0 || cx > arena.right - 12.0 {
                    continue;
                }
                let cy = ground_y - coin.y * (ah - 26.0);
                self.brush.SetColor(&rgba(1.0, 0.82, 0.24, 0.30 * alpha));
                self.d2d_ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: vec2(cx, cy),
                        radiusX: 6.5,
                        radiusY: 6.5,
                    },
                    &self.brush,
                );
                self.brush.SetColor(&rgba(1.0, 0.86, 0.28, alpha));
                self.d2d_ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: vec2(cx, cy),
                        radiusX: 3.6,
                        radiusY: 3.6,
                    },
                    &self.brush,
                );
            }

            // Obstacles (spikes, crates, drones).
            for obs in &r.obstacles {
                let ox = arena.left + 10.0 + (aw - 20.0) * obs.x;
                if ox < arena.left + 14.0 || ox > arena.right - 14.0 {
                    continue;
                }
                let (omin, omax, hw_norm) = obs.bounds();
                let hw = (hw_norm * (aw - 20.0)).max(6.0);
                let y_bot = ground_y - omin * (ah - 26.0);
                let y_top = ground_y - omax * (ah - 26.0);

                match obs.kind {
                    1 => {
                        let rect = DipRect {
                            left: ox - hw,
                            top: y_top,
                            right: ox + hw,
                            bottom: y_bot,
                        };
                        self.fill_round_rect(rect, 3.0, rgba(0.98, 0.48, 0.24, 0.90 * alpha));
                        self.stroke_round_rect(rect, 3.0, rgba(1.0, 0.84, 0.54, 0.85 * alpha), 1.0);
                    }
                    2 => {
                        let cy = (y_top + y_bot) * 0.5;
                        self.brush.SetColor(&rgba(0.84, 0.36, 0.98, 0.92 * alpha));
                        self.d2d_ctx.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: vec2(ox, cy),
                                radiusX: hw,
                                radiusY: (y_bot - y_top) * 0.45,
                            },
                            &self.brush,
                        );
                        self.brush.SetColor(&rgba(1.0, 0.30, 0.44, alpha));
                        self.d2d_ctx.FillEllipse(
                            &D2D1_ELLIPSE {
                                point: vec2(ox - 2.0, cy),
                                radiusX: 2.3,
                                radiusY: 2.3,
                            },
                            &self.brush,
                        );
                    }
                    _ => {
                        self.brush.SetColor(&rgba(0.96, 0.24, 0.36, 0.95 * alpha));
                        let _ = self.d2d_ctx.DrawLine(
                            vec2(ox - hw, y_bot),
                            vec2(ox, y_top),
                            &self.brush,
                            3.0,
                            &self.round_stroke,
                        );
                        let _ = self.d2d_ctx.DrawLine(
                            vec2(ox, y_top),
                            vec2(ox + hw, y_bot),
                            &self.brush,
                            3.0,
                            &self.round_stroke,
                        );
                        let _ = self.d2d_ctx.DrawLine(
                            vec2(ox - hw, y_bot - 1.0),
                            vec2(ox + hw, y_bot - 1.0),
                            &self.brush,
                            2.4,
                            &self.round_stroke,
                        );
                    }
                }
            }

            // 2D Koko Cat Runner sprite!
            let cat_x = arena.left + 10.0 + (aw - 20.0) * 0.16;
            let cat_base_y = ground_y - r.cat_y * (ah - 26.0);
            let cat_cy = cat_base_y - 10.5;
            let cat_col = rgba(0.93, 0.18, 0.30, alpha);

            // Jump spark puff.
            if r.jump_flash > 0.05 {
                self.brush
                    .SetColor(&rgba(ar, ag, ab, 0.45 * r.jump_flash * alpha));
                self.d2d_ctx.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: vec2(cat_x - 2.0, cat_base_y + 1.0),
                        radiusX: 8.5 * r.jump_flash,
                        radiusY: 3.0,
                    },
                    &self.brush,
                );
            }

            // Animated curved tail.
            let tail_wag = if r.active { r.run_phase.cos() * 3.2 } else { 0.0 };
            self.brush.SetColor(&cat_col);
            let _ = self.d2d_ctx.DrawLine(
                vec2(cat_x - 7.5, cat_cy + 2.0),
                vec2(cat_x - 14.5, cat_cy - 3.5 + tail_wag),
                &self.brush,
                2.6,
                &self.round_stroke,
            );

            // Animated running legs / paws.
            let stride = if r.cat_y <= 0.01 && r.active {
                r.run_phase.sin() * 4.2
            } else {
                1.5
            };
            let _ = self.d2d_ctx.DrawLine(
                vec2(cat_x - 4.0, cat_base_y - 4.0),
                vec2(cat_x - 4.5 + stride, cat_base_y),
                &self.brush,
                2.6,
                &self.round_stroke,
            );
            let _ = self.d2d_ctx.DrawLine(
                vec2(cat_x + 4.0, cat_base_y - 4.0),
                vec2(cat_x + 4.5 - stride, cat_base_y),
                &self.brush,
                2.6,
                &self.round_stroke,
            );

            // Cat head/body silhouette + pointed cat ears.
            let _ = self.d2d_ctx.DrawLine(
                vec2(cat_x - 6.5, cat_cy - 4.0),
                vec2(cat_x - 4.8, cat_cy - 12.0),
                &self.brush,
                3.4,
                &self.round_stroke,
            );
            let _ = self.d2d_ctx.DrawLine(
                vec2(cat_x + 2.5, cat_cy - 4.0),
                vec2(cat_x + 5.8, cat_cy - 12.0),
                &self.brush,
                3.4,
                &self.round_stroke,
            );
            self.d2d_ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: vec2(cat_x, cat_cy),
                    radiusX: 8.6,
                    radiusY: 7.4,
                },
                &self.brush,
            );

            // Cat eyes (expressive looking forward, or X on game over).
            if r.game_over {
                self.brush.SetColor(&rgba(1.0, 1.0, 1.0, alpha));
                for ex in [cat_x - 1.8, cat_x + 3.6] {
                    let _ = self.d2d_ctx.DrawLine(
                        vec2(ex - 1.6, cat_cy - 2.0),
                        vec2(ex + 1.6, cat_cy + 1.2),
                        &self.brush,
                        1.4,
                        &self.round_stroke,
                    );
                    let _ = self.d2d_ctx.DrawLine(
                        vec2(ex + 1.6, cat_cy - 2.0),
                        vec2(ex - 1.6, cat_cy + 1.2),
                        &self.brush,
                        1.4,
                        &self.round_stroke,
                    );
                }
            } else {
                self.brush.SetColor(&rgba(1.0, 1.0, 1.0, alpha));
                for ex in [cat_x - 1.6, cat_x + 3.8] {
                    self.d2d_ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: vec2(ex, cat_cy - 0.5),
                            radiusX: 2.3,
                            radiusY: 2.6,
                        },
                        &self.brush,
                    );
                }
                self.brush.SetColor(&rgba(0.10, 0.08, 0.14, alpha));
                for ex in [cat_x - 1.0, cat_x + 4.4] {
                    self.d2d_ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: vec2(ex, cat_cy - 0.5),
                            radiusX: 1.0,
                            radiusY: 1.4,
                        },
                        &self.brush,
                    );
                }
            }
        }
    }

    unsafe fn draw_games_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        match state.games_sub_view {
            GamesSubView::StarCatch => {
                let hdr = if state.mini_game.active {
                    format!(
                        "Star Catcher  \u{2022}  Score {}  (Best {})  \u{2022}  Stars {}",
                        state.mini_game.score,
                        state.store.game_best,
                        state.mini_game.stars.len()
                    )
                } else {
                    format!(
                        "Star Catcher  \u{2022}  Best: {}  \u{2022}  Bounce & Double!",
                        state.store.game_best
                    )
                };
                unsafe {
                    self.draw_text_utf8(
                        &hdr,
                        &self.subtitle_format,
                        &D2D_RECT_F {
                            left: layout.games_arena.left,
                            top: layout.sub_body.top + 26.0,
                            right: layout.games_arena.right,
                            bottom: layout.sub_body.top + 46.0,
                        },
                        rgba(0.96, 0.98, 1.0, 0.96 * alpha),
                    );
                }
                self.draw_star_catch_arena(state, layout.games_arena, ar, ag, ab, alpha);
                if !state.mini_game.active {
                    unsafe {
                        self.draw_text_utf8(
                            "Bounce stars on your paddle — every bounce doubles!",
                            &self.small_format,
                            &D2D_RECT_F {
                                left: layout.games_arena.left + 12.0,
                                top: layout.games_arena.top + 36.0,
                                right: layout.games_arena.right - 12.0,
                                bottom: layout.games_arena.bottom - 18.0,
                            },
                            rgba(0.75, 0.82, 0.92, 0.80 * alpha),
                        );
                    }
                }
                self.draw_pill_button(
                    layout.games_feed_btn,
                    "Feed (+Energy)",
                    rgba(0.99, 0.78, 0.36, 0.22 * alpha),
                    rgba(0.98, 0.99, 1.0, alpha),
                );
                self.draw_pill_button(
                    layout.games_start_btn,
                    if state.mini_game.active {
                        "Stop Game"
                    } else {
                        "Start Star Catcher"
                    },
                    rgba(ar, ag, ab, 0.30 * alpha),
                    rgba(0.98, 0.99, 1.0, alpha),
                );
            }
            GamesSubView::TicTacToe => {
                for (i, cell_rect) in layout.ttt_cells.iter().enumerate() {
                    let (mark, bg, fg) = match state.ttt_game.board[i] {
                        Some(true) => (
                            "X",
                            rgba(0.32, 0.78, 0.98, 0.22 * alpha),
                            rgba(0.45, 0.88, 1.0, alpha),
                        ),
                        Some(false) => (
                            "O",
                            rgba(0.99, 0.54, 0.42, 0.22 * alpha),
                            rgba(1.0, 0.68, 0.56, alpha),
                        ),
                        None => (
                            "",
                            rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                            rgba(0.90, 0.94, 1.0, alpha),
                        ),
                    };
                    self.draw_pill_button(*cell_rect, mark, bg, fg);
                }

                let info_left = layout.ttt_reset_btn.left;
                let info_right = layout.ttt_reset_btn.right;
                let status = if state.ttt_game.koko_think_at.is_some() {
                    "Koko thinking..."
                } else {
                    match state.ttt_game.outcome {
                        None => "Your Turn (X)",
                        Some(Some(true)) => "You Win!! W",
                        Some(Some(false)) => "Koko Wins! gg",
                        Some(None) => "Draw! Run it back",
                    }
                };
                let score_text = format!(
                    "You {}  \u{2022}  Draw {}  \u{2022}  Koko {}",
                    state.ttt_game.your_wins, state.ttt_game.draws, state.ttt_game.koko_wins
                );
                unsafe {
                    self.draw_text_utf8(
                        "Tic-Tac-Toe vs Koko",
                        &self.subtitle_format,
                        &D2D_RECT_F {
                            left: info_left,
                            top: layout.sub_body.top + 32.0,
                            right: info_right,
                            bottom: layout.sub_body.top + 52.0,
                        },
                        rgba(0.96, 0.98, 1.0, 0.96 * alpha),
                    );
                    self.draw_text_utf8(
                        status,
                        &self.subtitle_format,
                        &D2D_RECT_F {
                            left: info_left,
                            top: layout.sub_body.top + 56.0,
                            right: info_right,
                            bottom: layout.sub_body.top + 78.0,
                        },
                        rgba(ar, ag, ab, 0.96 * alpha),
                    );
                    self.draw_text_utf8(
                        &score_text,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: info_left,
                            top: layout.sub_body.top + 82.0,
                            right: info_right,
                            bottom: layout.sub_body.top + 104.0,
                        },
                        rgba(0.80, 0.85, 0.94, 0.90 * alpha),
                    );
                }
                self.draw_pill_button(
                    layout.ttt_reset_btn,
                    "New Round",
                    rgba(1.0, 1.0, 1.0, 0.14 * alpha),
                    rgba(0.98, 0.99, 1.0, alpha),
                );
            }
            GamesSubView::Reaction => {
                let best_txt = state
                    .reaction_game
                    .best_ms
                    .map(|b| format!("Best: {b} ms"))
                    .unwrap_or_else(|| "Best: --".to_string());
                unsafe {
                    self.draw_text_utf8(
                        &format!("Reflex Duel vs Koko  \u{2022}  {best_txt}"),
                        &self.subtitle_format,
                        &D2D_RECT_F {
                            left: layout.react_pad.left,
                            top: layout.sub_body.top + 26.0,
                            right: layout.react_pad.right,
                            bottom: layout.sub_body.top + 44.0,
                        },
                        rgba(0.96, 0.98, 1.0, 0.96 * alpha),
                    );
                }
                let (label, bg, fg) = match state.reaction_game.phase {
                    ReactionPhase::Idle => (
                        "Click Here to Start Reflex Duel".to_string(),
                        rgba(ar, ag, ab, 0.22 * alpha),
                        rgba(0.98, 0.99, 1.0, alpha),
                    ),
                    ReactionPhase::Waiting(_) => (
                        "Hold steady... wait for GREEN!".to_string(),
                        rgba(0.99, 0.72, 0.24, 0.24 * alpha),
                        rgba(1.0, 0.88, 0.56, alpha),
                    ),
                    ReactionPhase::Go(_) => (
                        "CLICK NOW!!".to_string(),
                        rgba(0.20, 0.84, 0.52, 0.52 * alpha),
                        rgba(0.98, 1.0, 0.98, alpha),
                    ),
                    ReactionPhase::TooSoon => (
                        "Too early! Click to retry".to_string(),
                        rgba(0.98, 0.36, 0.36, 0.28 * alpha),
                        rgba(1.0, 0.78, 0.78, alpha),
                    ),
                    ReactionPhase::Result {
                        your_ms,
                        koko_ms,
                        won,
                    } => (
                        format!(
                            "{your_ms} ms vs Koko {koko_ms} ms  \u{2022}  {}  (Click to replay)",
                            if won { "YOU WIN!" } else { "Koko Wins" }
                        ),
                        if won {
                            rgba(0.24, 0.78, 0.54, 0.30 * alpha)
                        } else {
                            rgba(1.0, 1.0, 1.0, 0.14 * alpha)
                        },
                        rgba(0.98, 0.99, 1.0, alpha),
                    ),
                };
                self.draw_pill_button(layout.react_pad, &label, bg, fg);
            }
            GamesSubView::KokoRun => {
                let r = &state.runner_game;
                let hdr = if r.active {
                    format!(
                        "Koko Run  \u{2022}  Score {}  (Best {})  \u{2022}  {:.1}x",
                        r.score(),
                        state.store.runner_best,
                        r.speed / 0.44
                    )
                } else if r.game_over {
                    format!(
                        "Game Over  \u{2022}  Score {}  (Best {})  \u{2022}  Treats {}",
                        r.score(),
                        state.store.runner_best,
                        r.treats
                    )
                } else {
                    format!(
                        "Koko Run 2D  \u{2022}  Best: {}  \u{2022}  Tap Arena / Space to Jump",
                        state.store.runner_best
                    )
                };
                unsafe {
                    self.draw_text_utf8(
                        &hdr,
                        &self.subtitle_format,
                        &D2D_RECT_F {
                            left: layout.runner_arena.left,
                            top: layout.sub_body.top + 26.0,
                            right: layout.runner_arena.right,
                            bottom: layout.sub_body.top + 44.0,
                        },
                        rgba(0.96, 0.98, 1.0, 0.96 * alpha),
                    );
                }
                self.draw_koko_runner_arena(state, layout.runner_arena, ar, ag, ab, alpha);
                if !r.active {
                    let overlay = if r.game_over {
                        "Crashed! Click Arena to Run Again (Double-Jump)"
                    } else {
                        "Click Arena to Run & Double-Jump! Collect golden treats (+25)"
                    };
                    unsafe {
                        self.draw_text_utf8(
                            overlay,
                            &self.small_format,
                            &D2D_RECT_F {
                                left: layout.runner_arena.left + 68.0,
                                top: layout.runner_arena.top + 18.0,
                                right: layout.runner_arena.right - 10.0,
                                bottom: layout.runner_arena.bottom - 20.0,
                            },
                            rgba(0.86, 0.91, 0.98, 0.88 * alpha),
                        );
                    }
                }
                self.draw_pill_button(
                    layout.runner_btn,
                    if r.active {
                        "Stop Run"
                    } else if r.game_over {
                        "Play Again"
                    } else {
                        "Start Koko Run"
                    },
                    rgba(ar, ag, ab, 0.30 * alpha),
                    rgba(0.98, 0.99, 1.0, alpha),
                );
            }
            GamesSubView::Chess => {
                self.draw_chess_game(state, layout, ar, ag, ab, alpha);
            }
            GamesSubView::Snake => {
                self.draw_snake_game(state, layout, ar, ag, ab, alpha);
            }
            GamesSubView::Game2048 => {
                self.draw_2048_game(state, layout, ar, ag, ab, alpha);
            }
            GamesSubView::Leaderboard => {
                self.draw_leaderboard_tab(state, layout, ar, ag, ab, alpha);
            }
        }
    }

    unsafe fn draw_game_dpad(&self, layout: &IslandLayout, ar: f32, ag: f32, ab: f32, alpha: f32) {
        const ARROWS: [&str; 4] = ["\u{25B2}", "\u{25B6}", "\u{25BC}", "\u{25C0}"];
        for (i, rect) in layout.game_dpad.iter().enumerate() {
            self.draw_pill_button(
                *rect,
                ARROWS[i],
                rgba(ar * 0.6 + 0.12, ag * 0.6 + 0.12, ab * 0.6 + 0.16, 0.28 * alpha),
                rgba(0.96, 0.98, 1.0, 0.96 * alpha),
            );
        }
    }

    unsafe fn draw_snake_game(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        let g = &state.snake_game;
        let board = layout.snake_board;
        let cw = (board.right - board.left) / crate::games::SNAKE_COLS as f32;
        let ch = (board.bottom - board.top) / crate::games::SNAKE_ROWS as f32;
        unsafe {
            self.fill_round_rect(board, 8.0, rgba(0.05, 0.06, 0.10, 0.92 * alpha));
            self.stroke_round_rect(board, 8.0, rgba(1.0, 1.0, 1.0, 0.10 * alpha), 1.0);

            // Subtle checkerboard grid cells
            for r in 0..crate::games::SNAKE_ROWS {
                for c in 0..crate::games::SNAKE_COLS {
                    if (r + c) % 2 == 0 {
                        let cell = D2D_RECT_F {
                            left: board.left + c as f32 * cw,
                            top: board.top + r as f32 * ch,
                            right: board.left + (c + 1) as f32 * cw,
                            bottom: board.top + (r + 1) as f32 * ch,
                        };
                        self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.025 * alpha));
                        self.d2d_ctx.FillRectangle(&cell, &self.brush);
                    }
                }
            }

            // Food apple
            let fx = board.left + (g.food.0 as f32 + 0.5) * cw;
            let fy = board.top + (g.food.1 as f32 + 0.5) * ch;
            let food_dot = D2D1_ELLIPSE {
                point: vec2(fx, fy),
                radiusX: cw * if g.food_golden { 0.38 } else { 0.32 },
                radiusY: ch * if g.food_golden { 0.38 } else { 0.32 },
            };
            self.brush.SetColor(&if g.food_golden {
                rgba(1.0, 0.84, 0.25, alpha)
            } else {
                rgba(1.0, 0.36, 0.44, alpha)
            });
            self.d2d_ctx.FillEllipse(&food_dot, &self.brush);

            // Snake body
            for (idx, &(sx, sy)) in g.body.iter().enumerate() {
                let seg = DipRect {
                    left: board.left + sx as f32 * cw + 1.1,
                    top: board.top + sy as f32 * ch + 1.1,
                    right: board.left + (sx + 1) as f32 * cw - 1.1,
                    bottom: board.top + (sy + 1) as f32 * ch - 1.1,
                };
                let col = if idx == 0 {
                    rgba(0.38, 0.96, 0.68, alpha)
                } else {
                    rgba(0.24, 0.78, 0.56, (0.95 - (idx as f32 * 0.02).min(0.4)) * alpha)
                };
                self.fill_round_rect(seg, 3.2, col);
            }

            let info_left = layout.game_side_btn.left;
            let info_right = layout.game_side_btn.right;
            let top = layout.sub_body.top + 26.0;
            self.draw_text_utf8(
                &format!("Snake  •  Best {}", state.store.snake_best),
                &self.subtitle_format,
                &D2D_RECT_F {
                    left: info_left,
                    top,
                    right: info_right,
                    bottom: top + 18.0,
                },
                rgba(0.96, 0.98, 1.0, 0.96 * alpha),
            );
            let status = if g.game_over {
                format!("Crashed! {} pts", g.score)
            } else if g.active {
                format!("Score {}  •  {} apples", g.score, g.apples)
            } else {
                "Arrows / WASD / D-Pad".to_string()
            };
            self.draw_text_utf8(
                &status,
                &self.small_format,
                &D2D_RECT_F {
                    left: info_left,
                    top: top + 21.0,
                    right: info_right,
                    bottom: top + 40.0,
                },
                if g.game_over {
                    rgba(1.0, 0.50, 0.50, 0.96 * alpha)
                } else {
                    rgba(0.76, 0.86, 0.98, 0.90 * alpha)
                },
            );
            self.draw_game_dpad(layout, ar, ag, ab, alpha);
            self.draw_pill_button(
                layout.game_side_btn,
                if g.active {
                    "Pause"
                } else if g.game_over {
                    "Play Again"
                } else {
                    "Start Snake"
                },
                rgba(0.32, 0.88, 0.62, 0.28 * alpha),
                rgba(0.98, 0.99, 1.0, alpha),
            );
        }
    }

    unsafe fn draw_2048_game(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        let g = &state.g2048_game;
        let board = layout.g2048_board;
        let gap = 4.0;
        let tile_w = (board.right - board.left - gap * 5.0) / 4.0;
        let tile_h = (board.bottom - board.top - gap * 5.0) / 4.0;
        unsafe {
            self.fill_round_rect(board, 8.0, rgba(0.09, 0.11, 0.16, 0.94 * alpha));
            for i in 0..16usize {
                let r = (i / 4) as f32;
                let c = (i % 4) as f32;
                let rect = DipRect {
                    left: board.left + gap + c * (tile_w + gap),
                    top: board.top + gap + r * (tile_h + gap),
                    right: board.left + gap + c * (tile_w + gap) + tile_w,
                    bottom: board.top + gap + r * (tile_h + gap) + tile_h,
                };
                let v = g.grid[i];
                let (bg, fg) = match v {
                    0 => (rgba(1.0, 1.0, 1.0, 0.06 * alpha), rgba(0.0, 0.0, 0.0, 0.0)),
                    2 => (rgba(0.24, 0.28, 0.36, 0.94 * alpha), rgba(0.96, 0.98, 1.0, alpha)),
                    4 => (rgba(0.30, 0.36, 0.44, 0.95 * alpha), rgba(0.98, 0.97, 0.90, alpha)),
                    8 => (rgba(0.92, 0.56, 0.30, 0.95 * alpha), rgba(0.99, 0.99, 1.0, alpha)),
                    16 => (rgba(0.95, 0.44, 0.34, 0.96 * alpha), rgba(0.99, 0.99, 1.0, alpha)),
                    32 => (rgba(0.94, 0.32, 0.42, 0.96 * alpha), rgba(0.99, 0.99, 1.0, alpha)),
                    64 => (rgba(0.88, 0.20, 0.36, 0.98 * alpha), rgba(0.99, 0.99, 1.0, alpha)),
                    128 | 256 | 512 => (
                        rgba(0.93, 0.72, 0.24, 0.96 * alpha),
                        rgba(0.10, 0.12, 0.16, alpha),
                    ),
                    _ => (rgba(0.40, 0.88, 0.66, 0.98 * alpha), rgba(0.08, 0.12, 0.14, alpha)),
                };
                self.fill_round_rect(rect, 5.0, bg);
                if v > 0 {
                    let lbl = v.to_string();
                    let tr = D2D_RECT_F {
                        left: rect.left,
                        top: rect.top + (tile_h - 13.0) * 0.5,
                        right: rect.right,
                        bottom: rect.bottom,
                    };
                    self.draw_text_utf8(&lbl, &self.center_small_format, &tr, fg);
                }
            }

            let info_left = layout.game_side_btn.left;
            let info_right = layout.game_side_btn.right;
            let top = layout.sub_body.top + 26.0;
            self.draw_text_utf8(
                &format!("2048  •  Best {}", state.store.g2048_best),
                &self.subtitle_format,
                &D2D_RECT_F {
                    left: info_left,
                    top,
                    right: info_right,
                    bottom: top + 18.0,
                },
                rgba(0.96, 0.98, 1.0, 0.96 * alpha),
            );
            let sub = if g.game_over {
                format!("No moves! Score {}", g.score)
            } else if g.won_2048 {
                format!("2048! Score {}", g.score)
            } else {
                format!("Score {}  •  Max {}", g.score, g.max_tile)
            };
            self.draw_text_utf8(
                &sub,
                &self.small_format,
                &D2D_RECT_F {
                    left: info_left,
                    top: top + 21.0,
                    right: info_right,
                    bottom: top + 40.0,
                },
                if g.game_over {
                    rgba(1.0, 0.50, 0.50, 0.96 * alpha)
                } else {
                    rgba(0.76, 0.86, 0.98, 0.90 * alpha)
                },
            );
            self.draw_game_dpad(layout, ar, ag, ab, alpha);
            self.draw_pill_button(
                layout.game_side_btn,
                "New 2048",
                rgba(ar, ag, ab, 0.28 * alpha),
                rgba(0.98, 0.99, 1.0, alpha),
            );
        }
    }

    unsafe fn draw_leaderboard_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        let area = DipRect {
            top: layout.sub_body.top + 26.0,
            ..layout.sub_body
        };
        let s = &state.store;
        unsafe {
            self.draw_text_utf8(
                "Local Leaderboard & Personal Bests",
                &self.subtitle_format,
                &D2D_RECT_F {
                    left: area.left,
                    top: area.top + 3.0,
                    right: layout.lb_clear_btn.left - 8.0,
                    bottom: area.top + 22.0,
                },
                rgba(0.96, 0.98, 1.0, 0.96 * alpha),
            );
            self.draw_pill_button(
                layout.lb_clear_btn,
                "Reset",
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.90, 0.94, 0.98, alpha),
            );

            let reflex_txt = if s.reflex_best_ms > 0 {
                format!("{}ms", s.reflex_best_ms)
            } else {
                "-".to_string()
            };
            let summary = format!(
                "Stars: {}  •  Run: {}  •  Snake: {}  •  2048: {}  •  Chess W: {}  •  TTT W: {}  •  Reflex: {reflex_txt}",
                s.game_best, s.runner_best, s.snake_best, s.g2048_best, s.chess_wins, s.ttt_wins
            );
            let sum_box = DipRect {
                left: area.left,
                top: area.top + 27.0,
                right: area.right,
                bottom: area.top + 52.0,
            };
            self.fill_round_rect(sum_box, 7.0, rgba(ar, ag, ab, 0.12 * alpha));
            self.draw_text_utf8(
                &summary,
                &self.small_format,
                &D2D_RECT_F {
                    left: sum_box.left + 8.0,
                    top: sum_box.top + 5.0,
                    right: sum_box.right - 8.0,
                    bottom: sum_box.bottom,
                },
                rgba(0.92, 0.96, 1.0, 0.94 * alpha),
            );

            if s.leaderboard.is_empty() {
                self.draw_text_utf8(
                    "Finish a run in Stars, Run, Snake, 2048, or Chess to rank here!",
                    &self.small_format,
                    &D2D_RECT_F {
                        left: area.left,
                        top: area.top + 66.0,
                        right: area.right,
                        bottom: area.bottom,
                    },
                    rgba(0.72, 0.78, 0.88, 0.84 * alpha),
                );
            } else {
                let row_h = 22.0;
                for (i, entry) in s.leaderboard.iter().take(4).enumerate() {
                    let y0 = area.top + 52.0 + (i as f32) * (row_h + 3.0);
                    let row = DipRect {
                        left: area.left,
                        top: y0,
                        right: area.right,
                        bottom: y0 + row_h,
                    };
                    self.fill_round_rect(row, 7.0, rgba(1.0, 1.0, 1.0, 0.05 * alpha));
                    let medal = match i {
                        0 => "#1",
                        1 => "#2",
                        2 => "#3",
                        _ => "#4",
                    };
                    self.draw_text_utf8(
                        &format!("{medal}   {}", entry.game),
                        &self.small_format,
                        &D2D_RECT_F {
                            left: row.left + 10.0,
                            top: row.top + 5.0,
                            right: row.right - 130.0,
                            bottom: row.bottom,
                        },
                        if i == 0 {
                            rgba(1.0, 0.84, 0.36, 0.98 * alpha)
                        } else {
                            rgba(0.95, 0.98, 1.0, 0.94 * alpha)
                        },
                    );
                    self.draw_text_utf8(
                        &format!("{} pts  ({})", entry.score, entry.date),
                        &self.right_small_format,
                        &D2D_RECT_F {
                            left: row.right - 150.0,
                            top: row.top + 5.0,
                            right: row.right - 10.0,
                            bottom: row.bottom,
                        },
                        rgba(ar, ag, ab, 0.95 * alpha),
                    );
                }
            }
        }
    }

    unsafe fn draw_chess_game(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        let g = &state.chess_game;
        unsafe {
            // Board container backdrop
            let board_bg = DipRect {
                left: layout.chess_cells[0].left - 2.0,
                top: layout.chess_cells[0].top - 2.0,
                right: layout.chess_cells[63].right + 2.0,
                bottom: layout.chess_cells[63].bottom + 2.0,
            };
            self.fill_round_rect(board_bg, 6.0, rgba(0.05, 0.06, 0.09, 0.90 * alpha));

            for (i, cell) in layout.chess_cells.iter().enumerate() {
                let row = i / 8;
                let col = i % 8;
                let light_sq = (row + col) % 2 == 0;
                let mut bg = if light_sq {
                    rgba(0.32, 0.36, 0.45, 0.88 * alpha)
                } else {
                    rgba(0.13, 0.16, 0.22, 0.94 * alpha)
                };
                if g.last_move
                    .is_some_and(|(from, to)| from as usize == i || to as usize == i)
                {
                    bg = rgba(ar * 0.55 + 0.14, ag * 0.55 + 0.14, ab * 0.35 + 0.06, 0.85 * alpha);
                }
                if g.selected == Some(i as u8) {
                    bg = rgba(ar, ag, ab, 0.72 * alpha);
                }
                if g.in_check {
                    if let Some(pc) = g.piece_at(i) {
                        if pc.kind == crate::chess::ChessKind::King && pc.white == g.is_white_turn()
                        {
                            bg = rgba(0.88, 0.20, 0.28, 0.88 * alpha);
                        }
                    }
                }
                self.brush.SetColor(&bg);
                self.d2d_ctx.FillRectangle(&to_d2d_rect(*cell), &self.brush);

                if g.legal_targets.contains(&(i as u8)) {
                    let cx = (cell.left + cell.right) * 0.5;
                    let cy = (cell.top + cell.bottom) * 0.5;
                    if g.piece_at(i).is_some() {
                        let ring = D2D1_ELLIPSE {
                            point: vec2(cx, cy),
                            radiusX: 7.8,
                            radiusY: 7.8,
                        };
                        self.brush.SetColor(&rgba(0.35, 0.96, 0.64, 0.85 * alpha));
                        self.d2d_ctx.DrawEllipse(&ring, &self.brush, 1.4, None);
                    } else {
                        let dot = D2D1_ELLIPSE {
                            point: vec2(cx, cy),
                            radiusX: 2.8,
                            radiusY: 2.8,
                        };
                        self.brush.SetColor(&rgba(0.35, 0.96, 0.64, 0.78 * alpha));
                        self.d2d_ctx.FillEllipse(&dot, &self.brush);
                    }
                }

                if let Some(pc) = g.piece_at(i) {
                    let fg = if pc.white {
                        rgba(0.98, 0.99, 1.0, alpha)
                    } else {
                        rgba(1.0, 0.42, 0.52, alpha)
                    };
                    let glyph_rect = D2D_RECT_F {
                        left: cell.left,
                        top: cell.top + 1.0,
                        right: cell.right,
                        bottom: cell.bottom,
                    };
                    self.draw_text_utf8(pc.symbol(), &self.chess_piece_format, &glyph_rect, fg);
                }
            }

            let info_left = layout.chess_reset_btn.left;
            let info_right = layout.chess_reset_btn.right;
            let top = layout.sub_body.top + 26.0;
            if !g.started {
                self.draw_text_utf8(
                    "Chess vs Koko",
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: info_left,
                        top,
                        right: info_right,
                        bottom: top + 18.0,
                    },
                    rgba(0.96, 0.98, 1.0, 0.96 * alpha),
                );
                let elo_col = if g.elo >= 2800 {
                    rgba(1.0, 0.42, 0.48, 0.98 * alpha)
                } else if g.elo >= 1800 {
                    rgba(0.99, 0.78, 0.40, 0.96 * alpha)
                } else {
                    rgba(0.43, 0.91, 0.72, 0.96 * alpha)
                };
                let elo_hdr = format!("ELO {}  •  {}", g.elo, g.elo_tier_label());
                self.draw_text_utf8(
                    &elo_hdr,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: info_left,
                        top: top + 20.0,
                        right: info_right,
                        bottom: top + 38.0,
                    },
                    elo_col,
                );

                // Interactive 200..3000 ELO slider bar with - / + steppers
                self.draw_pill_button(
                    layout.chess_elo_minus,
                    "-",
                    rgba(1.0, 1.0, 1.0, 0.09 * alpha),
                    rgba(0.96, 0.98, 1.0, alpha),
                );
                self.draw_pill_button(
                    layout.chess_elo_plus,
                    "+",
                    rgba(1.0, 1.0, 1.0, 0.09 * alpha),
                    rgba(0.96, 0.98, 1.0, alpha),
                );
                let track_cy = (layout.chess_elo_bar.top + layout.chess_elo_bar.bottom) * 0.5;
                let track = DipRect {
                    left: layout.chess_elo_bar.left,
                    top: track_cy - 3.5,
                    right: layout.chess_elo_bar.right,
                    bottom: track_cy + 3.5,
                };
                self.fill_round_rect(track, 3.5, rgba(1.0, 1.0, 1.0, 0.14 * alpha));
                let frac = ((g.elo.saturating_sub(200) as f32) / 2800.0).clamp(0.0, 1.0);
                let fill_right = track.left + (track.right - track.left) * frac;
                if fill_right > track.left + 2.0 {
                    self.fill_round_rect(
                        DipRect {
                            left: track.left,
                            top: track.top,
                            right: fill_right,
                            bottom: track.bottom,
                        },
                        3.5,
                        elo_col,
                    );
                }
                let thumb = D2D1_ELLIPSE {
                    point: vec2(fill_right, track_cy),
                    radiusX: 5.5,
                    radiusY: 5.5,
                };
                self.brush.SetColor(&rgba(0.98, 0.99, 1.0, alpha));
                self.d2d_ctx.FillEllipse(&thumb, &self.brush);

                const ELO_PRESETS: [(u16, &str); 3] = [(200, "200"), (1500, "1500"), (3000, "3000")];
                for (i, &(val, lbl)) in ELO_PRESETS.iter().enumerate() {
                    let active = g.elo == val;
                    self.draw_pill_button(
                        layout.chess_elo_presets[i],
                        lbl,
                        if active {
                            rgba(ar, ag, ab, 0.28 * alpha)
                        } else {
                            rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                        },
                        rgba(0.96, 0.98, 1.0, alpha),
                    );
                }

                self.draw_pill_button(
                    layout.chess_reset_btn,
                    "Start Match",
                    rgba(0.32, 0.88, 0.62, 0.30 * alpha),
                    rgba(0.98, 0.99, 1.0, alpha),
                );
            } else {
                self.draw_text_utf8(
                    &format!("Chess  •  ELO {}", g.elo),
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: info_left,
                        top,
                        right: info_right,
                        bottom: top + 20.0,
                    },
                    rgba(0.96, 0.98, 1.0, 0.96 * alpha),
                );
                let status = match g.outcome {
                    Some(crate::chess::ChessOutcome::WhiteWins) => "Checkmate! You Win!",
                    Some(crate::chess::ChessOutcome::BlackWins) => "Checkmate! Koko Wins",
                    Some(crate::chess::ChessOutcome::Draw) => "Stalemate / Draw",
                    None if g.koko_think_at.is_some() => "Koko thinking...",
                    None if g.in_check => "CHECK! Protect King",
                    None => "Your Turn (White)",
                };
                self.draw_text_utf8(
                    status,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: info_left,
                        top: top + 24.0,
                        right: info_right,
                        bottom: top + 46.0,
                    },
                    if g.in_check {
                        rgba(1.0, 0.48, 0.48, 0.96 * alpha)
                    } else {
                        rgba(0.76, 0.85, 0.98, 0.92 * alpha)
                    },
                );
                let legend = "White = You   Pink = Koko";
                self.draw_text_utf8(
                    legend,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: info_left,
                        top: top + 48.0,
                        right: info_right,
                        bottom: top + 68.0,
                    },
                    rgba(0.62, 0.70, 0.82, 0.86 * alpha),
                );
                let score =
                    format!("You {}  •  Draw {}  •  Koko {}", g.your_wins, g.draws, g.koko_wins);
                self.draw_text_utf8(
                    &score,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: info_left,
                        top: top + 74.0,
                        right: info_right,
                        bottom: top + 96.0,
                    },
                    rgba(0.86, 0.92, 1.0, 0.92 * alpha),
                );
                self.draw_pill_button(
                    layout.chess_reset_btn,
                    "New Game",
                    rgba(ar, ag, ab, 0.28 * alpha),
                    rgba(0.98, 0.99, 1.0, alpha),
                );
            }
        }
    }

    unsafe fn draw_update_gate(&self, state: &AppState, layout: &IslandLayout, alpha: f32) {
        let local_tag = local_tag_display();
        let (remote_tag, status_line, primary_label, busy) = match &state.update {
            UpdateState::Required(info) => (
                info.tag.clone(),
                "New GitHub update pushed. Update required to continue using Koko.".to_string(),
                "Update & Restart",
                false,
            ),
            UpdateState::Downloading { info, bytes_done } => (
                info.tag.clone(),
                format!(
                    "Downloading update from GitHub ({} KB)...",
                    bytes_done / 1024
                ),
                "Downloading...",
                true,
            ),
            UpdateState::Installing(info) => (
                info.tag.clone(),
                "Verifying SHA-256 and installing update...".to_string(),
                "Installing...",
                true,
            ),
            UpdateState::ReadyToRestart => (
                "Restarting".to_string(),
                "Update installed! Launching newest Koko...".to_string(),
                "Restarting...",
                true,
            ),
            UpdateState::Failed {
                info: Some(info),
                message,
            } => (
                info.tag.clone(),
                format!("Update failed: {message}. Retry required."),
                "Retry Update",
                false,
            ),
            _ => return,
        };

        let badge = DipRect {
            left: layout.home_text_rect.left,
            top: layout.pill.top + 14.0,
            right: layout.home_text_rect.left + 128.0,
            bottom: layout.pill.top + 32.0,
        };
        self.draw_pill_button(
            badge,
            "MANDATORY UPDATE",
            rgba(0.98, 0.34, 0.34, 0.24 * alpha),
            rgba(1.0, 0.74, 0.74, 0.98 * alpha),
        );

        let title_rect = D2D_RECT_F {
            left: layout.home_text_rect.left,
            top: layout.home_text_rect.top,
            right: layout.home_text_rect.right,
            bottom: layout.home_text_rect.top + 22.0,
        };
        let sub_rect = D2D_RECT_F {
            left: layout.home_text_rect.left,
            top: layout.home_text_rect.top + 24.0,
            right: layout.home_text_rect.right,
            bottom: layout.home_text_rect.top + 44.0,
        };
        let desc_rect = D2D_RECT_F {
            left: layout.home_text_rect.left,
            top: layout.home_text_rect.top + 48.0,
            right: layout.home_text_rect.right,
            bottom: layout.home_text_rect.top + 88.0,
        };
        unsafe {
            self.draw_text_utf8(
                &format!("Koko {remote_tag} Available"),
                &self.title_format,
                &title_rect,
                rgba(0.98, 0.98, 1.0, alpha),
            );
            self.draw_text_utf8(
                &format!("Installed {local_tag}  \u{2192}  Latest {remote_tag}"),
                &self.subtitle_format,
                &sub_rect,
                rgba(0.99, 0.76, 0.42, 0.96 * alpha),
            );
            self.draw_text_utf8(
                &status_line,
                &self.small_format,
                &desc_rect,
                rgba(0.84, 0.88, 0.95, 0.92 * alpha),
            );
        }

        let primary_bg = if busy {
            rgba(0.45, 0.55, 0.70, 0.28 * alpha)
        } else {
            rgba(0.24, 0.76, 0.54, 0.42 * alpha)
        };
        self.draw_pill_button(
            layout.update_primary_btn,
            primary_label,
            primary_bg,
            rgba(0.98, 0.99, 1.0, alpha),
        );
        self.draw_pill_button(
            layout.update_secondary_btn,
            "Open GitHub Release",
            rgba(1.0, 1.0, 1.0, 0.12 * alpha),
            rgba(0.90, 0.94, 1.0, alpha),
        );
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
            if state.is_onboarding() {
                self.draw_text_utf8(
                    "Hi! I'm Koko \u{2728}",
                    &self.title_format,
                    &title_rect,
                    rgba(0.96, 0.97, 1.0, alpha),
                );
                self.draw_text_utf8(
                    "What's your name? Let's get locked in",
                    &self.subtitle_format,
                    &subtitle_rect,
                    rgba(ar, ag, ab, 0.94 * alpha),
                );
                self.draw_text_utf8(
                    "Drop files onto me anytime, scroll to change volume.",
                    &self.small_format,
                    &D2D_RECT_F {
                        left: layout.home_text_rect.left,
                        top: layout.body.top + 46.0,
                        right: layout.body.right,
                        bottom: layout.body.top + 68.0,
                    },
                    rgba(0.75, 0.80, 0.90, 0.85 * alpha),
                );
                let focused = state.active_input == Some(InputTarget::UserName);
                self.fill_round_rect(
                    layout.name_input_rect,
                    9.0,
                    rgba(1.0, 1.0, 1.0, if focused { 0.14 } else { 0.08 } * alpha),
                );
                if focused {
                    self.stroke_round_rect(
                        layout.name_input_rect,
                        9.0,
                        rgba(ar, ag, ab, 0.85 * alpha),
                        1.2,
                    );
                }
                let shown = if state.name_draft.is_empty() && !focused {
                    "Click here to type your name..."
                } else {
                    state.name_draft.as_str()
                };
                let display = if focused {
                    format!("{shown}|")
                } else {
                    shown.to_string()
                };
                self.draw_text_utf8(
                    &display,
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: layout.name_input_rect.left + 8.0,
                        top: layout.name_input_rect.top + 5.0,
                        right: layout.name_input_rect.right - 8.0,
                        bottom: layout.name_input_rect.bottom,
                    },
                    rgba(0.96, 0.98, 1.0, if state.name_draft.is_empty() && !focused { 0.55 } else { 0.96 } * alpha),
                );
                self.draw_pill_button(
                    layout.name_save_btn,
                    "Save",
                    rgba(ar, ag, ab, 0.30 * alpha),
                    rgba(0.98, 0.99, 1.0, alpha),
                );
            } else if state.mini_game.active {
                let score_hdr = format!(
                    "Star Catcher  \u{2022}  Score {}  (Best {})  \u{2022}  Stars {}",
                    state.mini_game.score,
                    state.store.game_best,
                    state.mini_game.stars.len()
                );
                self.draw_text_utf8(
                    &score_hdr,
                    &self.title_format,
                    &title_rect,
                    rgba(ar, ag, ab, 0.98 * alpha),
                );
                self.draw_star_catch_arena(state, layout.game_arena, ar, ag, ab, alpha);

                self.draw_pill_button(
                    layout.home_feed_btn,
                    "Feed",
                    rgba(0.99, 0.78, 0.36, 0.20 * alpha),
                    rgba(0.98, 0.99, 1.0, alpha),
                );
                self.draw_pill_button(
                    layout.home_game_btn,
                    "Quit",
                    rgba(0.99, 0.42, 0.42, 0.26 * alpha),
                    rgba(0.98, 0.99, 1.0, alpha),
                );
            } else if state.media.has_track() {
                self.draw_text_utf8(
                    &state.media.title,
                    &self.title_format,
                    &title_rect,
                    rgba(0.96, 0.97, 1.0, alpha),
                );
                let base_artist = if state.media.artist.is_empty() {
                    if state.media.is_playing {
                        "Playing"
                    } else {
                        "Paused"
                    }
                } else {
                    state.media.artist.as_str()
                };
                let sub_text = if state.media.duration_ms > 0 {
                    let pos_s = (state.current_position_ms() / 1000).max(0);
                    let dur_s = (state.media.duration_ms / 1000).max(0);
                    format!(
                        "{base_artist}  \u{2022}  {}:{:02}/{}:{:02}",
                        pos_s / 60,
                        pos_s % 60,
                        dur_s / 60,
                        dur_s % 60
                    )
                } else {
                    base_artist.to_string()
                };
                self.draw_text_utf8(
                    &sub_text,
                    &self.subtitle_format,
                    &subtitle_rect,
                    rgba(0.74, 0.78, 0.86, 0.88 * alpha),
                );
                self.draw_lyrics_panel(state, layout, ar, ag, ab, alpha);
                self.draw_media_controls(state, layout, ar, ag, ab, alpha);
                self.draw_time_and_equalizer(state, layout, ar, ag, ab, alpha);
            } else {
                let name_prefix = state
                    .store
                    .user_name
                    .as_deref()
                    .map(|n| format!("Hey {n}!"))
                    .unwrap_or_else(|| "Koko".to_string());
                let clock_str = format!(
                    "{name_prefix}  \u{2022}  {:02}:{:02}  ({} {})",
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
                let (sub_str, sub_col) = if let Some(speech) = state.active_speech() {
                    (speech, rgba(ar, ag, ab, 0.96 * alpha))
                } else {
                    (mood.subtitle(), rgba(0.74, 0.78, 0.86, 0.88 * alpha))
                };
                self.draw_text_utf8(sub_str, &self.subtitle_format, &subtitle_rect, sub_col);

                // Compact vitals + privacy status card.
                let open_tasks = state.store.todos.iter().filter(|t| !t.done).count();
                let weather_part = match &state.weather {
                    WeatherState::Ready(w) => format!("{}°C {}", w.temp_c, w.condition),
                    _ => match state.vitals.battery_pct {
                        Some(pct) if state.vitals.ac_online => format!("Bat {pct}% AC"),
                        Some(pct) => format!("Bat {pct}%"),
                        None => "Desktop".to_string(),
                    },
                };
                let priv_tag = match (state.privacy.mic_active, state.privacy.cam_active) {
                    (true, true) => "  \u{2022}  Mic+Cam",
                    (true, false) => "  \u{2022}  Mic",
                    (false, true) => "  \u{2022}  Cam",
                    (false, false) => "",
                };
                let vitals_line = format!(
                    "{weather_part}  \u{2022}  Energy {}%  \u{2022}  {} tasks{priv_tag}",
                    state.store.pet_energy, open_tasks
                );
                let vitals_box = DipRect {
                    left: layout.home_text_rect.left,
                    top: layout.body.top + 56.0,
                    right: layout.body.right,
                    bottom: layout.body.top + 96.0,
                };
                self.fill_round_rect(vitals_box, 9.0, rgba(1.0, 1.0, 1.0, 0.05 * alpha));
                let vrect = D2D_RECT_F {
                    left: vitals_box.left + 10.0,
                    top: vitals_box.top + 12.0,
                    right: vitals_box.right - 10.0,
                    bottom: vitals_box.bottom,
                };
                self.draw_text_utf8(
                    &vitals_line,
                    &self.small_format,
                    &vrect,
                    rgba(0.84, 0.88, 0.95, 0.88 * alpha),
                );

                let (ai_streak, ai_mins, ai_pct) = state.ai_pace_summary();
                let pace_line = format!(
                    "AI Pace: {}m today ({}% quota)  •  {}d streak  •  Click Koko to chat",
                    ai_mins, ai_pct, ai_streak
                );
                let pace_box = DipRect {
                    left: layout.home_text_rect.left,
                    top: layout.body.top + 104.0,
                    right: layout.body.right,
                    bottom: layout.body.top + 140.0,
                };
                self.fill_round_rect(pace_box, 9.0, rgba(ar, ag, ab, 0.09 * alpha));
                self.draw_text_utf8(
                    &pace_line,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: pace_box.left + 10.0,
                        top: pace_box.top + 11.0,
                        right: pace_box.right - 10.0,
                        bottom: pace_box.bottom,
                    },
                    rgba(0.86, 0.91, 0.98, 0.88 * alpha),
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
                layout.stat_alerts_toggle,
                if state.store.alerts_enabled {
                    "Alerts: ON"
                } else {
                    "Alerts: OFF"
                },
                if state.store.alerts_enabled {
                    rgba(0.99, 0.72, 0.36, 0.24 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                },
                rgba(0.96, 0.98, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.stat_pill_toggle,
                if state.store.stats_in_pill {
                    "Pill: ON"
                } else {
                    "Pill: OFF"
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
                    "Enable any metric above (FPS, CPU, GPU, RAM, Disk, Net) to monitor live.",
                    &self.subtitle_format,
                    &empty_rect,
                    rgba(0.72, 0.77, 0.86, 0.82 * alpha),
                );
                return;
            }

            let total = enabled.len();
            for (slot, kind) in enabled.iter().enumerate() {
                let card = layout.stat_card_rect(slot, total);
                // Signature jewel accent per metric (inspired by WatchOS / Bento widgets).
                let (mr, mg, mb) = match kind {
                    MetricKind::Fps => (0.20, 0.92, 0.62),  // Neon Mint
                    MetricKind::Cpu => (0.28, 0.78, 1.00),  // Sky Cyan
                    MetricKind::Gpu => (0.72, 0.44, 1.00),  // Electric Violet
                    MetricKind::Ram => (1.00, 0.76, 0.28),  // Warm Amber
                    MetricKind::Disk => (1.00, 0.44, 0.56), // Rose Coral
                    MetricKind::Net => (0.48, 0.88, 1.00),  // Ice Blue
                };
                let (val_str, sub_str, frac) = state.metrics.card_display(*kind);
                let is_hot = frac > 0.85;
                let (gr, gg, gb) = if is_hot {
                    (1.0, 0.36, 0.40)
                } else {
                    (mr, mg, mb)
                };

                self.draw_bento_card(card, 11.0, (gr, gg, gb), alpha);

                let pad_x = card.left + 10.0;
                let card_h = card.bottom - card.top;
                let card_w = card.right - card.left;
                let show_ring = card_w >= 86.0 && card_h >= 48.0;
                let text_right = if show_ring {
                    card.right - 36.0
                } else {
                    card.right - 10.0
                };

                self.draw_text_utf8(
                    kind.short_label(),
                    &self.small_format,
                    &D2D_RECT_F {
                        left: pad_x,
                        top: card.top + 6.0,
                        right: text_right,
                        bottom: card.top + 19.0,
                    },
                    rgba(gr, gg, gb, 0.95 * alpha),
                );

                self.draw_text_utf8(
                    &val_str,
                    &self.metric_val_format,
                    &D2D_RECT_F {
                        left: pad_x,
                        top: card.top + 19.0,
                        right: text_right,
                        bottom: card.top + 44.0,
                    },
                    rgba(0.98, 0.99, 1.0, alpha),
                );

                if card_h >= 58.0 {
                    self.draw_text_utf8(
                        &sub_str,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: pad_x,
                            top: card.bottom - 26.0,
                            right: text_right,
                            bottom: card.bottom - 13.0,
                        },
                        rgba(0.76, 0.80, 0.88, 0.82 * alpha),
                    );
                }

                // Glowing circular gauge ring on the right side of the card.
                if show_ring {
                    let ring_cx = card.right - 20.0;
                    let ring_cy = card.top + (card_h - 10.0) * 0.48;
                    let ring_r = (card_h * 0.21).clamp(9.0, 14.0);
                    self.draw_radial_gauge(
                        ring_cx,
                        ring_cy,
                        ring_r,
                        2.6,
                        frac,
                        gr,
                        gg,
                        gb,
                        alpha,
                    );
                }

                // Segmented vertical capsule tick meter along the bottom.
                let meter_rect = DipRect {
                    left: pad_x,
                    top: card.bottom - 11.0,
                    right: card.right - 10.0,
                    bottom: card.bottom - 4.5,
                };
                self.draw_capsule_meter(meter_rect, frac, gr, gg, gb, alpha);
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
                left: layout.sub_body.left,
                top: layout.sub_body.top + 28.0,
                right: layout.sub_body.right,
                bottom: layout.sub_body.top + 74.0,
            };
            // Atmospheric twilight-blue to golden-horizon gradient hero card.
            let hero_rr = D2D1_ROUNDED_RECT {
                rect: to_d2d_rect(hero),
                radiusX: 11.0,
                radiusY: 11.0,
            };
            let sky_stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba(0.11, 0.22, 0.46, 0.76 * alpha),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.62,
                    color: rgba(0.18, 0.24, 0.42, 0.62 * alpha),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba(0.86, 0.48, 0.28, 0.34 * alpha),
                },
            ];
            if let Ok(sc) = self.d2d_ctx.CreateGradientStopCollection(
                &sky_stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
            ) {
                let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: vec2(hero.left, hero.top),
                    endPoint: vec2(hero.right, hero.bottom),
                };
                if let Ok(gb) = self.d2d_ctx.CreateLinearGradientBrush(&gp, None, &sc) {
                    self.d2d_ctx.FillRoundedRectangle(&hero_rr, &gb);
                }
            } else {
                self.fill_round_rect(hero, 11.0, rgba(0.12, 0.20, 0.38, 0.72 * alpha));
            }
            // Delicate glowing sun/horizon arc behind hero weather readout.
            let arc_cx = (hero.left + hero.right) * 0.56;
            let arc_cy = hero.bottom + 8.0;
            let arc_r = 44.0;
            self.brush.SetColor(&rgba(1.0, 0.86, 0.62, 0.28 * alpha));
            let mut prev = None;
            for i in 0..=18 {
                let ang = std::f32::consts::PI + (i as f32 / 18.0) * std::f32::consts::PI;
                let p = vec2(arc_cx + ang.cos() * arc_r, arc_cy + ang.sin() * arc_r);
                if let Some(p0) = prev {
                    self.d2d_ctx
                        .DrawLine(p0, p, &self.brush, 1.2, &self.round_stroke);
                }
                prev = Some(p);
            }
            let sun_ang = std::f32::consts::PI * 1.42;
            let sun_pt = vec2(
                arc_cx + sun_ang.cos() * arc_r,
                arc_cy + sun_ang.sin() * arc_r,
            );
            self.brush.SetColor(&rgba(1.0, 0.78, 0.36, 0.30 * alpha));
            self.d2d_ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: sun_pt,
                    radiusX: 7.0,
                    radiusY: 7.0,
                },
                &self.brush,
            );
            self.brush.SetColor(&rgba(1.0, 0.94, 0.78, 0.92 * alpha));
            self.d2d_ctx.FillEllipse(
                &D2D1_ELLIPSE {
                    point: sun_pt,
                    radiusX: 2.8,
                    radiusY: 2.8,
                },
                &self.brush,
            );
            self.stroke_round_rect(hero, 11.0, rgba(1.0, 1.0, 1.0, 0.14 * alpha), 1.0);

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
                        ("Feels Like", format!("{}°C", w.feels_like_c), (1.0, 0.72, 0.32)),
                        ("Humidity", format!("{}%", w.humidity_pct), (0.34, 0.80, 1.0)),
                        ("Wind", format!("{} km/h", w.wind_kmph), (0.32, 0.92, 0.68)),
                    ];
                    for (i, (label, val, accent)) in items.iter().enumerate() {
                        let x0 = layout.body.left + (i as f32) * (cw + gap);
                        let card = DipRect {
                            left: x0,
                            top: card_y0,
                            right: x0 + cw,
                            bottom: card_y1,
                        };
                        self.draw_bento_card(card, 10.0, *accent, alpha);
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

    unsafe fn draw_settings_tab(
        &self,
        _state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        let card = DipRect {
            left: layout.sub_body.left + 12.0,
            top: layout.sub_body.top + 18.0,
            right: layout.sub_body.right - 12.0,
            bottom: layout.sub_body.bottom - 18.0,
        };
        let btn = DipRect {
            left: (card.left + card.right) * 0.5 - 88.0,
            top: card.bottom - 44.0,
            right: (card.left + card.right) * 0.5 + 88.0,
            bottom: card.bottom - 14.0,
        };
        unsafe {
            self.fill_round_rect(card, 12.0, rgba(1.0, 1.0, 1.0, 0.06 * alpha));
            self.stroke_round_rect(card, 12.0, rgba(1.0, 1.0, 1.0, 0.12 * alpha), 1.0);
            self.draw_text_utf8(
                "Koko Settings",
                &self.subtitle_format,
                &D2D_RECT_F {
                    left: card.left + 18.0,
                    top: card.top + 18.0,
                    right: card.right - 18.0,
                    bottom: card.top + 42.0,
                },
                rgba(0.97, 0.99, 1.0, 0.98 * alpha),
            );
            self.draw_text_utf8(
                "Appearance, startup, voice, AI & behavior now live in the dedicated Windows 11-style Settings window.",
                &self.small_format,
                &D2D_RECT_F {
                    left: card.left + 18.0,
                    top: card.top + 44.0,
                    right: card.right - 18.0,
                    bottom: btn.top - 8.0,
                },
                rgba(0.74, 0.80, 0.90, 0.88 * alpha),
            );
            self.draw_pill_button(
                btn,
                "Open Koko Settings",
                rgba(ar, ag, ab, 0.34 * alpha),
                rgba(0.98, 0.99, 1.0, alpha),
            );
        }
    }

    unsafe fn _unused_old_settings_removed(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            if let Some(kind) = state.creator_mode {
                let heading = match kind {
                    CreatorKind::Skin => "Add Custom Pet Skin  •  Pick Name, Shape & Color",
                    CreatorKind::Theme => "Add Custom Theme  •  Pick Name, Glass & Accent",
                };
                self.draw_text_utf8(
                    heading,
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: layout.sub_body.left,
                        top: layout.sub_body.top + 4.0,
                        right: layout.sub_body.right,
                        bottom: layout.sub_body.top + 24.0,
                    },
                    rgba(0.96, 0.98, 1.0, 0.96 * alpha),
                );

                let typing = state.active_input == Some(InputTarget::CustomStyleName);
                self.fill_round_rect(
                    layout.creator_name_input,
                    8.0,
                    if typing {
                        rgba(ar, ag, ab, 0.16 * alpha)
                    } else {
                        rgba(1.0, 1.0, 1.0, 0.08 * alpha)
                    },
                );
                if typing {
                    self.stroke_round_rect(
                        layout.creator_name_input,
                        8.0,
                        rgba(ar, ag, ab, 0.88 * alpha),
                        1.2,
                    );
                }
                let display_name = if state.creator_name.is_empty() {
                    if kind == CreatorKind::Skin {
                        "Skin name (click to type)"
                    } else {
                        "Theme name (click to type)"
                    }
                } else {
                    &state.creator_name
                };
                self.draw_text_utf8(
                    display_name,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: layout.creator_name_input.left + 10.0,
                        top: layout.creator_name_input.top + 6.0,
                        right: layout.creator_name_input.right - 8.0,
                        bottom: layout.creator_name_input.bottom - 4.0,
                    },
                    rgba(
                        0.96,
                        0.98,
                        1.0,
                        if state.creator_name.is_empty() { 0.56 } else { 0.96 } * alpha,
                    ),
                );

                let style_lbl = match kind {
                    CreatorKind::Skin => format!("Shape: {}", state.creator_shape.label()),
                    CreatorKind::Theme => {
                        let (bg_name, _, _, _) =
                            THEME_BG_PALETTE[state.creator_bg_idx % THEME_BG_PALETTE.len()];
                        format!("Glass: {bg_name}")
                    }
                };
                self.draw_pill_button(
                    layout.creator_style_btn,
                    &style_lbl,
                    rgba(1.0, 1.0, 1.0, 0.10 * alpha),
                    rgba(0.96, 0.98, 1.0, alpha),
                );

                for (i, sw) in layout.creator_swatches.iter().enumerate() {
                    let (r, g, b) = STYLE_PALETTE[i];
                    let selected = i == (state.creator_color_idx % STYLE_PALETTE.len());
                    self.fill_round_rect(
                        *sw,
                        8.0,
                        rgba(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 0.92 * alpha),
                    );
                    if selected {
                        self.stroke_round_rect(*sw, 8.0, rgba(1.0, 1.0, 1.0, 0.98 * alpha), 2.0);
                    }
                }

                self.draw_pill_button(
                    layout.creator_cancel_btn,
                    "Cancel",
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                    rgba(0.90, 0.94, 0.98, alpha),
                );
                self.draw_pill_button(
                    layout.creator_save_btn,
                    "Save",
                    rgba(ar, ag, ab, 0.34 * alpha),
                    rgba(0.98, 0.99, 1.0, alpha),
                );
                return;
            }

            // Main Settings View
            self.draw_pill_button(
                layout.set_skin_cycle,
                &format!("Pet Skin: {}", state.active_skin_label()),
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.96, 0.98, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.set_skin_add,
                "+ Skin",
                rgba(ar, ag, ab, 0.24 * alpha),
                rgba(0.98, 0.99, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.set_skin_del,
                "Del",
                if state.store.active_custom_skin.is_some() {
                    rgba(0.98, 0.34, 0.38, 0.28 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.04 * alpha)
                },
                rgba(
                    0.98,
                    0.90,
                    0.90,
                    if state.store.active_custom_skin.is_some() { 0.96 } else { 0.35 } * alpha,
                ),
            );

            self.draw_pill_button(
                layout.set_theme_cycle,
                &format!("Theme: {}", state.active_theme_label()),
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.96, 0.98, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.set_theme_add,
                "+ Theme",
                rgba(ar, ag, ab, 0.24 * alpha),
                rgba(0.98, 0.99, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.set_theme_del,
                "Del",
                if state.store.active_custom_theme.is_some() {
                    rgba(0.98, 0.34, 0.38, 0.28 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.04 * alpha)
                },
                rgba(
                    0.98,
                    0.90,
                    0.90,
                    if state.store.active_custom_theme.is_some() { 0.96 } else { 0.35 } * alpha,
                ),
            );

            self.draw_text_utf8(
                "Interact:",
                &self.small_format,
                &D2D_RECT_F {
                    left: layout.sub_body.left,
                    top: layout.sub_body.top + 65.0,
                    right: layout.sub_body.left + 80.0,
                    bottom: layout.sub_body.top + 84.0,
                },
                rgba(0.84, 0.89, 0.96, 0.92 * alpha),
            );
            for (i, rect) in layout.set_interact_btns.iter().enumerate() {
                let freq = InteractionFreq::ALL[i];
                let active = state.store.interact_freq == freq;
                self.draw_pill_button(
                    *rect,
                    freq.label(),
                    if active {
                        rgba(ar, ag, ab, 0.28 * alpha)
                    } else {
                        rgba(1.0, 1.0, 1.0, 0.06 * alpha)
                    },
                    rgba(0.97, 0.99, 1.0, alpha),
                );
            }

            fn tog(b: bool, on: &'static str, off: &'static str) -> &'static str {
                if b {
                    on
                } else {
                    off
                }
            }
            let chips = [
                (
                    layout.set_talk_btn,
                    tog(state.store.koko_talk_enabled, "Talk: ON", "Talk: OFF"),
                    state.store.koko_talk_enabled,
                ),
                (
                    layout.set_voice_btn,
                    tog(state.store.voice_tts_enabled, "Voice: ON", "Voice: OFF"),
                    state.store.voice_tts_enabled,
                ),
                (
                    layout.set_sfx_btn,
                    tog(state.store.sound_fx_enabled, "SFX: ON", "SFX: OFF"),
                    state.store.sound_fx_enabled,
                ),
                (
                    layout.set_ambient_btn,
                    tog(state.store.ambient_light_enabled, "Glow: ON", "Glow: OFF"),
                    state.store.ambient_light_enabled,
                ),
            ];
            for (rect, lbl, on) in chips {
                self.draw_pill_button(
                    rect,
                    lbl,
                    if on {
                        rgba(ar, ag, ab, 0.22 * alpha)
                    } else {
                        rgba(1.0, 1.0, 1.0, 0.06 * alpha)
                    },
                    rgba(0.96, 0.98, 1.0, alpha),
                );
            }
            let style_lbl = match state.store.collapsed_style {
                CollapsedStyle::Standard => "Pill: Std",
                CollapsedStyle::EyesOnly => "Pill: Eyes",
                CollapsedStyle::ThinBar => "Pill: Thin",
            };
            self.draw_pill_button(
                layout.set_style_btn,
                style_lbl,
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.96, 0.98, 1.0, alpha),
            );

            self.draw_pill_button(
                layout.set_focus_btn,
                if state.focus.running {
                    "Focusing"
                } else {
                    "Focus"
                },
                rgba(ar, ag, ab, 0.22 * alpha),
                rgba(0.96, 0.98, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.set_breathe_btn,
                if state.breathe.active {
                    "Breathing"
                } else {
                    "Breathe"
                },
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.92, 0.96, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.set_feed_btn,
                "Feed",
                rgba(0.99, 0.78, 0.36, 0.20 * alpha),
                rgba(0.98, 0.96, 0.90, alpha),
            );
            self.draw_pill_button(
                layout.set_play_btn,
                "Play",
                rgba(0.43, 0.91, 0.72, 0.20 * alpha),
                rgba(0.94, 0.99, 0.96, alpha),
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
            let is_agent_view = state.ai_sub_view == AiSubView::Agent;

            if is_agent_view {
                self.draw_agent_tab(state, layout, ar, ag, ab, alpha);
                return;
            }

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

                let (streak_days, _, pace_pct) = state.ai_pace_summary();
                let wall_secs = state.today_ai_wall_secs();
                let budget_label = match state.store.ai_budget_minutes {
                    60 => "1h".to_string(),
                    240 => "4h".to_string(),
                    m if m % 60 == 0 => format!("{}h", m / 60),
                    m => format!("{m}m"),
                };
                // Place pace summary inline to the left of `1h | 2h | 4h` (no dead left gap!).
                let pace_box = DipRect {
                    left: layout.ai_rows_area.left,
                    top: layout.ai_budgets[0].top,
                    right: layout.ai_budgets[0].left - 6.0,
                    bottom: layout.ai_budgets[0].bottom,
                };
                self.fill_round_rect(pace_box, 6.0, rgba(ar, ag, ab, 0.12 * alpha));
                let pace_text = format!(
                    "AI Streak: {}d  \u{2022}  Today: {}  \u{2022}  Pace: {}% of {}",
                    streak_days,
                    format_duration_short(wall_secs),
                    pace_pct,
                    budget_label
                );
                self.draw_text_utf8(
                    &pace_text,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: pace_box.left + 8.0,
                        top: pace_box.top + 3.5,
                        right: pace_box.right - 8.0,
                        bottom: pace_box.bottom,
                    },
                    rgba(0.95, 0.98, 1.0, 0.95 * alpha),
                );

                let area = layout.ai_rows_area;
                let rows = state.ai_usage_rows();
                let max_ai_off = rows.len().saturating_sub(4);
                let ai_off = state.scroll_ai.min(max_ai_off);
                let has_sb = rows.len() > 4;
                let row_right = if has_sb { area.right - 8.0 } else { area.right };
                let row_h = 31.0;
                for (i, row) in rows.iter().skip(ai_off).take(4).enumerate() {
                    let y0 = area.top + (i as f32) * (row_h + 4.5);
                    let card = DipRect {
                        left: area.left,
                        top: y0,
                        right: row_right,
                        bottom: y0 + row_h,
                    };
                    self.fill_round_rect(card, 8.0, rgba(1.0, 1.0, 1.0, 0.05 * alpha));

                    if row.is_live {
                        let dot = D2D1_ELLIPSE {
                            point: vec2(card.left + 11.0, card.top + 10.5),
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
                    let label = match (row.is_live, row.detail.as_deref()) {
                        (true, Some(d)) => format!("{}  (LIVE \u{2022} {time_str} \u{2022} {d})", row.name),
                        (false, Some(d)) => format!("{}  ({time_str} \u{2022} {d})", row.name),
                        (true, None) => format!("{}  (LIVE \u{2022} {time_str})", row.name),
                        (false, None) => format!("{}  ({time_str})", row.name),
                    };
                    self.draw_text_utf8(
                        &label,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: title_left,
                            top: card.top + 3.5,
                            right: card.right - 118.0,
                            bottom: card.top + 18.0,
                        },
                        rgba(0.96, 0.98, 1.0, 0.96 * alpha),
                    );

                    let pct_label = if row.is_quota {
                        format!("{}% / 100% quota", row.used_pct)
                    } else {
                        format!("{}% of {}", row.used_pct, budget_label)
                    };
                    self.draw_text_utf8(
                        &pct_label,
                        &self.right_small_format,
                        &D2D_RECT_F {
                            left: card.right - 120.0,
                            top: card.top + 3.5,
                            right: card.right - 10.0,
                            bottom: card.top + 18.0,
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
                if has_sb {
                    self.draw_scrollbar(
                        DipRect {
                            left: area.right - 4.0,
                            top: area.top + 2.0,
                            right: area.right - 1.0,
                            bottom: area.top + 136.0,
                        },
                        rows.len(),
                        4,
                        ai_off,
                        ar,
                        ag,
                        ab,
                        alpha,
                    );
                }
            } else {
                for (i, range) in ScreenTimeRange::ALL.iter().enumerate() {
                    let active = state.screen_range == *range;
                    self.draw_pill_button(
                        layout.screen_ranges[i],
                        range.short_label(),
                        if active {
                            rgba(0.43, 0.91, 0.72, 0.25 * alpha)
                        } else {
                            rgba(1.0, 1.0, 1.0, 0.07 * alpha)
                        },
                        rgba(0.95, 0.98, 1.0, alpha),
                    );
                }

                let rows = state.screen_time_rows(state.screen_range);
                let total_raw: u32 = rows.iter().map(|r| r.secs).sum();
                let total_secs = total_raw.max(1);
                let prev_secs = state.screen_time_prev_total(state.screen_range);
                let area = layout.ai_rows_area;
                let total_w = area.right - area.left;
                let chart_w = (total_w * 0.41).clamp(146.0, 178.0);
                let list_right = area.right - chart_w - 8.0;

                // Left pane: app list with colored app icon badge + name + time + bar
                if rows.is_empty() {
                    self.draw_text_utf8(
                        "No screen time yet.",
                        &self.small_format,
                        &D2D_RECT_F {
                            left: area.left,
                            top: area.top + 8.0,
                            right: list_right,
                            bottom: area.bottom,
                        },
                        rgba(0.72, 0.77, 0.86, 0.82 * alpha),
                    );
                } else {
                    let max_sc_off = rows.len().saturating_sub(4);
                    let sc_off = state.scroll_screen.min(max_sc_off);
                    let sc_has_sb = rows.len() > 4;
                    let card_right = if sc_has_sb { list_right - 7.0 } else { list_right };
                    let row_h = 30.0;
                    for (i, entry) in rows.iter().skip(sc_off).take(4).enumerate() {
                        let y0 = area.top + (i as f32) * (row_h + 4.0);
                        let card = DipRect {
                            left: area.left,
                            top: y0,
                            right: card_right,
                            bottom: y0 + row_h,
                        };
                        self.fill_round_rect(card, 8.0, rgba(1.0, 1.0, 1.0, 0.055 * alpha));

                        // Rounded app icon badge with app-specific color & initial
                        let lower = entry.name.to_ascii_lowercase();
                        let (ir, ig, ib) = if lower.contains("chrome") {
                            (0.26, 0.56, 0.96)
                        } else if lower.contains("edge") {
                            (0.18, 0.72, 0.92)
                        } else if lower.contains("code") || lower.contains("antigravity") {
                            (0.32, 0.64, 0.98)
                        } else if lower.contains("discord") {
                            (0.38, 0.42, 0.96)
                        } else if lower.contains("spotify") {
                            (0.16, 0.82, 0.42)
                        } else if lower.contains("steam") || lower.contains("game") {
                            (0.34, 0.46, 0.68)
                        } else if entry.is_ai {
                            (0.26, 0.84, 0.64)
                        } else {
                            (ar, ag, ab)
                        };
                        let icon_r = DipRect {
                            left: card.left + 6.0,
                            top: card.top + 5.0,
                            right: card.left + 26.0,
                            bottom: card.bottom - 5.0,
                        };
                        if !self.draw_real_app_icon(&entry.name, None, icon_r, alpha) {
                            self.fill_round_rect(icon_r, 6.0, rgba(ir, ig, ib, 0.28 * alpha));
                            self.stroke_round_rect(icon_r, 6.0, rgba(ir, ig, ib, 0.65 * alpha), 1.0);
                            let initial: String = entry
                                .name
                                .chars()
                                .find(|c| c.is_alphanumeric())
                                .map(|c| c.to_ascii_uppercase().to_string())
                                .unwrap_or_else(|| "?".to_string());
                            self.draw_text_utf8(
                                &initial,
                                &self.center_small_format,
                                &to_d2d_rect(icon_r),
                                rgba(0.98, 0.99, 1.0, 0.98 * alpha),
                            );
                        }

                        self.draw_text_utf8(
                            &entry.name,
                            &self.small_format,
                            &D2D_RECT_F {
                                left: icon_r.right + 7.0,
                                top: card.top + 3.0,
                                right: card.right - 66.0,
                                bottom: card.top + 18.0,
                            },
                            rgba(0.96, 0.98, 1.0, 0.96 * alpha),
                        );

                        self.draw_text_utf8(
                            &format_duration_short(entry.secs),
                            &self.right_small_format,
                            &D2D_RECT_F {
                                left: card.right - 68.0,
                                top: card.top + 3.0,
                                right: card.right - 8.0,
                                bottom: card.top + 18.0,
                            },
                            rgba(0.84, 0.89, 0.96, 0.94 * alpha),
                        );

                        let bar_bg = DipRect {
                            left: icon_r.right + 7.0,
                            top: card.bottom - 7.5,
                            right: card.right - 8.0,
                            bottom: card.bottom - 4.0,
                        };
                        self.fill_round_rect(bar_bg, 2.0, rgba(1.0, 1.0, 1.0, 0.10 * alpha));
                        let frac = (entry.secs as f32 / total_secs as f32).clamp(0.03, 1.0);
                        let bar_fg = DipRect {
                            left: bar_bg.left,
                            top: bar_bg.top,
                            right: bar_bg.left + (bar_bg.right - bar_bg.left) * frac,
                            bottom: bar_bg.bottom,
                        };
                        self.fill_round_rect(bar_fg, 2.0, rgba(ir, ig, ib, 0.92 * alpha));
                    }
                    if sc_has_sb {
                        self.draw_scrollbar(
                            DipRect {
                                left: list_right - 4.0,
                                top: area.top + 2.0,
                                right: list_right - 1.0,
                                bottom: area.top + 132.0,
                            },
                            rows.len(),
                            4,
                            sc_off,
                            ar,
                            ag,
                            ab,
                            alpha,
                        );
                    }
                }

                // Right pane: total + delta vs previous + bar graph (hour-wise for Today, day-wise for Week/Month/All)
                let chart_card = DipRect {
                    left: list_right + 8.0,
                    top: area.top,
                    right: area.right,
                    bottom: (area.top + 132.0).min(area.bottom),
                };
                self.fill_round_rect(chart_card, 10.0, rgba(1.0, 1.0, 1.0, 0.055 * alpha));
                self.stroke_round_rect(chart_card, 10.0, rgba(1.0, 1.0, 1.0, 0.09 * alpha), 1.0);

                self.draw_text_utf8(
                    &format_duration_short(total_raw),
                    &self.title_format,
                    &D2D_RECT_F {
                        left: chart_card.left + 10.0,
                        top: chart_card.top + 5.0,
                        right: chart_card.right - 8.0,
                        bottom: chart_card.top + 26.0,
                    },
                    rgba(0.97, 0.99, 1.0, 0.98 * alpha),
                );

                // Delta comparison vs previous period
                let (delta_txt, delta_col) = if state.screen_range == ScreenTimeRange::Overall {
                    ("All-time total".to_string(), rgba(0.72, 0.78, 0.88, 0.88 * alpha))
                } else {
                    let prev_lbl = match state.screen_range {
                        ScreenTimeRange::Today => "yesterday",
                        ScreenTimeRange::Week => "prev week",
                        ScreenTimeRange::Month => "prev mo",
                        ScreenTimeRange::Overall => "",
                    };
                    if total_raw < prev_secs {
                        (
                            format!("\u{2193} {} less vs {prev_lbl}", format_duration_short(prev_secs - total_raw)),
                            rgba(0.36, 0.92, 0.62, 0.96 * alpha),
                        )
                    } else if total_raw > prev_secs {
                        (
                            format!("\u{2191} {} more vs {prev_lbl}", format_duration_short(total_raw - prev_secs)),
                            rgba(0.99, 0.66, 0.34, 0.96 * alpha),
                        )
                    } else {
                        (
                            format!("= same as {prev_lbl}"),
                            rgba(0.72, 0.78, 0.88, 0.88 * alpha),
                        )
                    }
                };
                self.draw_text_utf8(
                    &delta_txt,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: chart_card.left + 10.0,
                        top: chart_card.top + 25.0,
                        right: chart_card.right - 6.0,
                        bottom: chart_card.top + 40.0,
                    },
                    delta_col,
                );

                // Bar chart (8x 3-hour buckets for Day view, 7 day bars for Week/Month/All)
                let bars: Vec<(String, u32, bool)> = if state.screen_range == ScreenTimeRange::Today {
                    let cur_bucket = (state.now_local.hour as usize / 3).min(7);
                    (0..8)
                        .map(|b| {
                            let s: u32 = state.hourly_screen_secs[b * 3..(b * 3 + 3)].iter().sum();
                            (format!("{}h", b * 3), s, b == cur_bucket)
                        })
                        .collect()
                } else {
                    state
                        .screen_time_weekly_bars()
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (ch, s))| (ch.to_string(), s, idx == 6))
                        .collect()
                };
                let max_bar = bars.iter().map(|(_, s, _)| *s).max().unwrap_or(0).max(1);
                let plot_left = chart_card.left + 9.0;
                let plot_right = chart_card.right - 9.0;
                let plot_top = chart_card.top + 45.0;
                let plot_bottom = chart_card.bottom - 18.0;
                let n = bars.len().max(1) as f32;
                let b_gap = 4.0;
                let b_w = ((plot_right - plot_left) - b_gap * (n - 1.0)) / n;
                let max_h = (plot_bottom - plot_top).max(16.0);

                for (i, (lbl, secs, is_cur)) in bars.iter().enumerate() {
                    let x0 = plot_left + (i as f32) * (b_w + b_gap);
                    // Background track
                    self.fill_round_rect(
                        DipRect {
                            left: x0,
                            top: plot_top,
                            right: x0 + b_w,
                            bottom: plot_bottom,
                        },
                        3.0,
                        rgba(1.0, 1.0, 1.0, 0.06 * alpha),
                    );
                    if *secs > 0 {
                        let bh = (max_h * (*secs as f32 / max_bar as f32)).max(4.0);
                        self.fill_round_rect(
                            DipRect {
                                left: x0,
                                top: plot_bottom - bh,
                                right: x0 + b_w,
                                bottom: plot_bottom,
                            },
                            3.0,
                            if *is_cur {
                                rgba(0.43, 0.91, 0.72, 0.96 * alpha)
                            } else {
                                rgba(ar, ag, ab, 0.85 * alpha)
                            },
                        );
                    }
                    self.draw_text_utf8(
                        lbl,
                        &self.center_small_format,
                        &D2D_RECT_F {
                            left: x0 - 2.0,
                            top: plot_bottom + 1.0,
                            right: x0 + b_w + 2.0,
                            bottom: chart_card.bottom - 1.0,
                        },
                        if *is_cur {
                            rgba(0.96, 0.99, 1.0, 0.95 * alpha)
                        } else {
                            rgba(0.65, 0.71, 0.82, 0.78 * alpha)
                        },
                    );
                }

                let summary = format!(
                    "Total ({}): {}",
                    state.screen_range.title(),
                    format_duration_short(total_raw)
                );
                self.draw_text_utf8(
                    &summary,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: area.left + 2.0,
                        top: layout.body.bottom - 14.0,
                        right: layout.body.right,
                        bottom: layout.body.bottom,
                    },
                    rgba(ar, ag, ab, 0.90 * alpha),
                );
            }
        }
    }

    unsafe fn draw_agent_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        use crate::providers::agent::AgentStatus;
        let area = layout.ai_rows_area;
        let status_box = DipRect {
            left: area.left,
            top: area.top,
            right: area.right,
            bottom: area.top + 26.0,
        };
        unsafe {
            self.fill_round_rect(status_box, 7.0, rgba(ar, ag, ab, 0.12 * alpha));
            self.draw_text_utf8(
                &state.agent_status.short_label(),
                &self.small_format,
                &D2D_RECT_F {
                    left: status_box.left + 8.0,
                    top: status_box.top + 5.0,
                    right: layout.agent_download_btn.left - 8.0,
                    bottom: status_box.bottom,
                },
                rgba(0.94, 0.98, 1.0, 0.95 * alpha),
            );

            match &state.agent_status {
                AgentStatus::NotInstalled => {
                    self.draw_pill_button(
                        layout.agent_download_btn,
                        "Download 0.6B",
                        rgba(ar, ag, ab, 0.30 * alpha),
                        rgba(0.98, 0.99, 1.0, alpha),
                    );
                }
                AgentStatus::Error(_) => {
                    let lbl = if crate::providers::agent::is_model_installed() {
                        "Retry"
                    } else {
                        "Download 0.6B"
                    };
                    self.draw_pill_button(
                        layout.agent_download_btn,
                        lbl,
                        rgba(ar, ag, ab, 0.30 * alpha),
                        rgba(0.98, 0.99, 1.0, alpha),
                    );
                }
                AgentStatus::Ready => {
                    self.draw_pill_button(
                        layout.agent_unload_btn,
                        "Unload",
                        rgba(1.0, 1.0, 1.0, 0.10 * alpha),
                        rgba(0.92, 0.95, 1.0, alpha),
                    );
                }
                AgentStatus::Downloading { pct, .. } => {
                    let bar_bg = DipRect {
                        left: layout.agent_download_btn.left,
                        top: status_box.top + 8.0,
                        right: layout.agent_download_btn.right,
                        bottom: status_box.bottom - 8.0,
                    };
                    self.fill_round_rect(bar_bg, 4.0, rgba(1.0, 1.0, 1.0, 0.12 * alpha));
                    let fill_w = (bar_bg.right - bar_bg.left) * (*pct as f32 / 100.0).clamp(0.0, 1.0);
                    let bar_fg = DipRect {
                        left: bar_bg.left,
                        top: bar_bg.top,
                        right: bar_bg.left + fill_w,
                        bottom: bar_bg.bottom,
                    };
                    self.fill_round_rect(bar_fg, 4.0, rgba(ar, ag, ab, 0.9 * alpha));
                }
                _ => {}
            }

            // Latest prompt & reply box
            let reply_bottom = if state.agent_pending_action.is_some() {
                layout.agent_confirm_run.top - 4.0
            } else {
                layout.agent_input.top - 6.0
            };
            let reply_box = DipRect {
                left: area.left,
                top: status_box.bottom + 6.0,
                right: area.right,
                bottom: reply_bottom.max(status_box.bottom + 36.0),
            };
            self.fill_round_rect(reply_box, 8.0, rgba(1.0, 1.0, 1.0, 0.05 * alpha));

            if state.agent_last_user.is_empty() && state.agent_last_reply.is_empty() {
                let mid_y = (reply_box.top + reply_box.bottom) * 0.5;
                self.draw_text_utf8(
                    "Offline Qwen3-0.6B \u{2022} Pure Rust",
                    &self.center_small_format,
                    &D2D_RECT_F {
                        left: reply_box.left + 10.0,
                        top: mid_y - 26.0,
                        right: reply_box.right - 10.0,
                        bottom: mid_y - 8.0,
                    },
                    rgba(0.90, 0.94, 1.0, 0.90 * alpha),
                );
                self.draw_text_utf8(
                    "Try: \"mute volume\"  \u{2022}  \"open notepad\"  \u{2022}  \"start 25m focus\"",
                    &self.center_small_format,
                    &D2D_RECT_F {
                        left: reply_box.left + 10.0,
                        top: mid_y - 6.0,
                        right: reply_box.right - 10.0,
                        bottom: mid_y + 12.0,
                    },
                    rgba(0.68, 0.76, 0.88, 0.82 * alpha),
                );
                self.draw_text_utf8(
                    "Type a command below or click Mic to speak",
                    &self.center_small_format,
                    &D2D_RECT_F {
                        left: reply_box.left + 10.0,
                        top: mid_y + 12.0,
                        right: reply_box.right - 10.0,
                        bottom: mid_y + 30.0,
                    },
                    rgba(0.56, 0.64, 0.76, 0.70 * alpha),
                );
            } else {
                if !state.agent_last_user.is_empty() {
                    self.draw_text_utf8(
                        &format!("You: {}", state.agent_last_user),
                        &self.small_format,
                        &D2D_RECT_F {
                            left: reply_box.left + 8.0,
                            top: reply_box.top + 6.0,
                            right: reply_box.right - 8.0,
                            bottom: reply_box.top + 26.0,
                        },
                        rgba(0.72, 0.80, 0.92, 0.90 * alpha),
                    );
                }
                self.draw_text_utf8(
                    &format!("Koko: {}", state.agent_last_reply),
                    &self.small_format,
                    &D2D_RECT_F {
                        left: reply_box.left + 8.0,
                        top: reply_box.top + 26.0,
                        right: reply_box.right - 8.0,
                        bottom: reply_box.bottom - 6.0,
                    },
                    rgba(0.95, 0.98, 1.0, 0.96 * alpha),
                );
            }

            // Risky command confirmation banner
            if let Some(pending) = &state.agent_pending_action {
                let bar = DipRect {
                    left: area.left,
                    top: layout.agent_confirm_run.top - 2.0,
                    right: area.right,
                    bottom: layout.agent_confirm_run.bottom + 2.0,
                };
                self.fill_round_rect(bar, 7.0, rgba(0.99, 0.68, 0.24, 0.18 * alpha));
                self.stroke_round_rect(bar, 7.0, rgba(0.99, 0.74, 0.32, 0.55 * alpha), 1.0);
                self.draw_text_utf8(
                    &pending.summary(),
                    &self.small_format,
                    &D2D_RECT_F {
                        left: bar.left + 8.0,
                        top: bar.top + 5.0,
                        right: layout.agent_confirm_run.left - 6.0,
                        bottom: bar.bottom,
                    },
                    rgba(1.0, 0.92, 0.76, 0.98 * alpha),
                );
                self.draw_pill_button(
                    layout.agent_confirm_run,
                    "Run",
                    rgba(0.99, 0.62, 0.22, 0.45 * alpha),
                    rgba(1.0, 0.99, 0.96, alpha),
                );
                self.draw_pill_button(
                    layout.agent_confirm_cancel,
                    "Cancel",
                    rgba(1.0, 1.0, 1.0, 0.10 * alpha),
                    rgba(0.92, 0.95, 1.0, alpha),
                );
            }

            // Prompt input bar + Send button
            let focused = state.active_input == Some(InputTarget::AgentPrompt);
            self.fill_round_rect(
                layout.agent_input,
                7.0,
                if focused {
                    rgba(ar, ag, ab, 0.16 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha)
                },
            );
            self.stroke_round_rect(
                layout.agent_input,
                7.0,
                if focused {
                    rgba(ar, ag, ab, 0.72 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.14 * alpha)
                },
                1.0,
            );
            let shown = if state.agent_input.is_empty() {
                "Ask Koko or give a PC command..."
            } else {
                state.agent_input.as_str()
            };
            self.draw_text_utf8(
                shown,
                &self.small_format,
                &D2D_RECT_F {
                    left: layout.agent_input.left + 8.0,
                    top: layout.agent_input.top + 4.0,
                    right: layout.agent_input.right - 8.0,
                    bottom: layout.agent_input.bottom,
                },
                if state.agent_input.is_empty() {
                    rgba(0.68, 0.75, 0.86, 0.75 * alpha)
                } else {
                    rgba(0.96, 0.98, 1.0, 0.98 * alpha)
                },
            );
            self.draw_pill_button(
                layout.agent_mic_btn,
                if state.stt_listening { "Stop" } else { "Mic" },
                if state.stt_listening {
                    rgba(0.98, 0.34, 0.36, 0.42 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.10 * alpha)
                },
                rgba(0.98, 0.99, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.agent_send_btn,
                "Send",
                rgba(ar, ag, ab, 0.34 * alpha),
                rgba(0.98, 0.99, 1.0, alpha),
            );
        }
    }

    /// Draws a thin rounded vertical scrollbar thumb when `total > visible`.
    unsafe fn draw_scrollbar(
        &self,
        track: DipRect,
        total: usize,
        visible: usize,
        offset: usize,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        if total <= visible {
            return;
        }
        self.fill_round_rect(track, 1.5, rgba(1.0, 1.0, 1.0, 0.08 * alpha));
        let track_h = (track.bottom - track.top).max(8.0);
        let thumb_h = (track_h * (visible as f32 / total as f32)).max(16.0);
        let max_off = (total - visible).max(1) as f32;
        let frac = (offset as f32 / max_off).clamp(0.0, 1.0);
        let ty = track.top + (track_h - thumb_h) * frac;
        self.fill_round_rect(
            DipRect {
                left: track.left,
                top: ty,
                right: track.right,
                bottom: ty + thumb_h,
            },
            1.5,
            rgba(ar, ag, ab, 0.78 * alpha),
        );
    }

    /// Draws a cached real full-color app icon (WinRT PNG logo or Win32 HICON).
    /// Returns `true` if a real icon bitmap was drawn.
    unsafe fn draw_real_app_icon(
        &self,
        app_name: &str,
        png_bytes: Option<&[u8]>,
        rect: DipRect,
        alpha: f32,
    ) -> bool {
        let key = app_name.trim().to_ascii_lowercase();
        if key.is_empty() {
            return false;
        }
        let mut cache = self.icon_cache.borrow_mut();
        let needs_load = match cache.get(&key) {
            None => true,
            Some(None) => png_bytes.is_some(),
            Some(Some(_)) => false,
        };
        if needs_load {
            let decoded = png_bytes
                .and_then(|b| crate::providers::icons::decode_image_bytes(b, 48))
                .or_else(|| crate::providers::icons::resolve_app_icon(app_name, 48));
            let bmp = decoded.and_then(|img| {
                let props = D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                };
                self.d2d_ctx
                    .CreateBitmap(
                        D2D_SIZE_U {
                            width: img.width,
                            height: img.height,
                        },
                        Some(img.bgra.as_ptr().cast()),
                        img.width * 4,
                        &props,
                    )
                    .ok()
            });
            cache.insert(key.clone(), bmp);
        }
        if let Some(Some(bmp)) = cache.get(&key) {
            let dst = to_d2d_rect(rect);
            self.d2d_ctx.DrawBitmap(
                bmp,
                Some(&dst),
                alpha,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
            return true;
        }
        false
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
                        left: layout.sub_body.left + 4.0,
                        top: layout.sub_body.top + 38.0,
                        right: layout.sub_body.right,
                        bottom: layout.sub_body.bottom,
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
                        left: layout.sub_body.left + 4.0,
                        top: layout.sub_body.top + 38.0,
                        right: layout.sub_body.right,
                        bottom: layout.sub_body.bottom,
                    },
                    rgba(0.72, 0.77, 0.86, 0.82 * alpha),
                );
                return;
            }

            let now_unix = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);

            let max_notif_off = state.notifications.items.len().saturating_sub(4);
            let notif_off = state.scroll_notif.min(max_notif_off);
            let notif_has_sb = state.notifications.items.len() > 4;
            for (i, item) in state
                .notifications
                .items
                .iter()
                .skip(notif_off)
                .take(4)
                .enumerate()
            {
                let mut row = layout.notif_rows[i];
                if notif_has_sb {
                    row.right -= 7.0;
                }
                self.fill_round_rect(row, 9.0, rgba(1.0, 1.0, 1.0, 0.06 * alpha));
                self.stroke_round_rect(row, 9.0, rgba(1.0, 1.0, 1.0, 0.08 * alpha), 1.0);

                // Phone-style rounded app badge with category icon
                let lower = item.app_name.to_ascii_lowercase();
                let (ir, ig, ib, glyph) = if lower.contains("antigravity") || lower.contains("code") {
                    (0.32, 0.64, 0.98, "\u{E943}")
                } else if lower.contains("snipping") || lower.contains("screen") {
                    (0.96, 0.56, 0.24, "\u{E7A8}")
                } else if lower.contains("powertoys") || lower.contains("setting") {
                    (0.42, 0.72, 0.96, "\u{E90F}")
                } else if lower.contains("chrome") || lower.contains("edge") || lower.contains("firefox") {
                    (0.26, 0.56, 0.96, "\u{E774}")
                } else if lower.contains("discord") || lower.contains("telegram") || lower.contains("whatsapp") {
                    (0.38, 0.52, 0.96, "\u{E8BD}")
                } else if lower.contains("spotify") || lower.contains("music") {
                    (0.18, 0.80, 0.44, "\u{E8D6}")
                } else if lower.contains("mail") || lower.contains("outlook") {
                    (0.26, 0.68, 0.96, "\u{E715}")
                } else {
                    (ar, ag, ab, "\u{EA8F}")
                };
                let icon_sz = 24.0;
                let icon_top = (row.top + row.bottom - icon_sz) * 0.5;
                let icon_r = DipRect {
                    left: row.left + 8.0,
                    top: icon_top,
                    right: row.left + 8.0 + icon_sz,
                    bottom: icon_top + icon_sz,
                };
                if !self.draw_real_app_icon(
                    &item.app_name,
                    item.icon_bytes.as_deref(),
                    icon_r,
                    alpha,
                ) {
                    self.fill_round_rect(icon_r, 7.0, rgba(ir, ig, ib, 0.24 * alpha));
                    self.stroke_round_rect(icon_r, 7.0, rgba(ir, ig, ib, 0.62 * alpha), 1.0);
                    self.draw_text_utf8(
                        glyph,
                        &self.icon_format,
                        &to_d2d_rect(icon_r),
                        rgba(0.98, 0.99, 1.0, 0.98 * alpha),
                    );
                }

                // Top line: App Name (left) + tiny relative timestamp (right, e.g. "30m ago", "1 hr ago")
                let text_left = icon_r.right + 9.0;
                let rel_time = item.relative_time(now_unix);
                let time_right = layout.notif_dismisses[i].left - 4.0;
                let time_left = time_right - 56.0;

                self.draw_text_utf8(
                    &item.app_name,
                    &self.small_format,
                    &D2D_RECT_F {
                        left: text_left,
                        top: row.top + 4.0,
                        right: if rel_time.is_empty() {
                            time_right
                        } else {
                            time_left
                        },
                        bottom: row.top + 19.0,
                    },
                    rgba(0.97, 0.99, 1.0, 0.98 * alpha),
                );
                if !rel_time.is_empty() {
                    self.draw_text_utf8(
                        &rel_time,
                        &self.right_small_format,
                        &D2D_RECT_F {
                            left: time_left,
                            top: row.top + 4.5,
                            right: time_right,
                            bottom: row.top + 19.0,
                        },
                        rgba(0.62, 0.68, 0.78, 0.80 * alpha),
                    );
                }

                // Bottom line: clean notification detail with generous descender room
                let same_title = item.title.eq_ignore_ascii_case(&item.app_name);
                let detail = if same_title || !item.body.is_empty() {
                    item.body.as_str()
                } else {
                    item.title.as_str()
                };
                if !detail.is_empty() {
                    self.draw_text_utf8(
                        detail,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: text_left,
                            top: row.top + 18.5,
                            right: time_right,
                            bottom: row.bottom - 2.0,
                        },
                        rgba(0.74, 0.80, 0.89, 0.88 * alpha),
                    );
                }

                self.draw_text_utf8(
                    "\u{00D7}",
                    &self.center_small_format,
                    &to_d2d_rect(layout.notif_dismisses[i]),
                    rgba(0.86, 0.62, 0.64, 0.88 * alpha),
                );
            }
            if notif_has_sb {
                self.draw_scrollbar(
                    DipRect {
                        left: layout.sub_body.right - 4.0,
                        top: layout.notif_rows[0].top + 2.0,
                        right: layout.sub_body.right - 1.0,
                        bottom: layout.notif_rows[3].bottom - 2.0,
                    },
                    state.notifications.items.len(),
                    4,
                    notif_off,
                    ar,
                    ag,
                    ab,
                    alpha,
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
                        top: layout.sub_body.top + 4.0,
                        right: layout.clip_clear_all.left - 8.0,
                        bottom: layout.sub_body.top + 22.0,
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
                    "Copy text, links, or image paths (Ctrl+C). Last 7 days saved locally.",
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: layout.sub_body.left + 4.0,
                        top: layout.sub_body.top + 38.0,
                        right: layout.sub_body.right,
                        bottom: layout.sub_body.bottom,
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
                    // Color-coded category badge (TXT / URL / IMG)
                    let (br, bg, bb) = match entry.kind {
                        crate::providers::clipboard::ClipKind::Link => (0.28, 0.78, 1.0),
                        crate::providers::clipboard::ClipKind::Photo => (0.98, 0.52, 0.76),
                        _ => (0.34, 0.88, 0.62),
                    };
                    let badge = DipRect {
                        left: row.left + 6.0,
                        top: row.top + 4.0,
                        right: row.left + 36.0,
                        bottom: row.bottom - 4.0,
                    };
                    self.fill_round_rect(badge, 4.0, rgba(br, bg, bb, 0.22 * alpha));
                    self.draw_text_utf8(
                        entry.kind.tag(),
                        &self.center_small_format,
                        &to_d2d_rect(badge),
                        rgba(br, bg, bb, 0.96 * alpha),
                    );
                    self.draw_text_utf8(
                        &entry.time_label,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: row.left + 42.0,
                            top: row.top + 5.5,
                            right: row.left + 78.0,
                            bottom: row.bottom,
                        },
                        rgba(ar, ag, ab, 0.90 * alpha),
                    );
                    self.draw_text_utf8(
                        &entry.text,
                        &self.small_format,
                        &D2D_RECT_F {
                            left: row.left + 80.0,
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
        let top = layout.sub_body.top;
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
                } else if state.store.focus_streak_days > 0 {
                    "Streak"
                } else {
                    "Ready"
                };
                let status_text = if !state.focus.running && state.store.focus_streak_days > 0 {
                    format!(
                        "{}d streak ({})",
                        state.store.focus_streak_days, state.store.focus_sessions_today
                    )
                } else {
                    status_label.to_string()
                };
                self.draw_text_utf8(
                    &status_text,
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: layout.body.right - 110.0,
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
                        left: layout.sub_body.left + 4.0,
                        top: layout.sub_body.top + 64.0,
                        right: layout.sub_body.right,
                        bottom: layout.sub_body.top + 88.0,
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
                        top: layout.sub_body.top + 21.0,
                        right: x0 + cw,
                        bottom: layout.sub_body.top + 35.0,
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
                    top: layout.sub_body.top,
                    right: layout.sub_body.right,
                    bottom: layout.sub_body.top + 22.0,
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
                        top: layout.sub_body.top + 32.0,
                        right: layout.sub_body.right,
                        bottom: layout.sub_body.top + 54.0,
                    },
                    rgba(0.68, 0.74, 0.84, 0.75 * alpha),
                );
            } else {
                for (row, (_, ev)) in events.iter().take(2).enumerate() {
                    let y0 = layout.sub_body.top + 32.0 + (row as f32) * 19.0;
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
            self.draw_pill_button(
                layout.app_search_btn,
                "Search",
                rgba(0.38, 0.78, 1.0, 0.24 * alpha),
                rgba(0.92, 0.98, 1.0, alpha),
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

                // Real full-color app logo (falls back to 2-letter badge if unavailable).
                let badge = DipRect {
                    left: rect.left + 6.0,
                    top: rect.top + 6.0,
                    right: rect.left + 32.0,
                    bottom: rect.bottom - 6.0,
                };
                if !self.draw_real_app_icon(&tile.name, None, badge, alpha) {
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
                }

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

    unsafe fn draw_shelf_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            self.draw_text_utf8(
                "Drop files onto Koko or click Convert",
                &self.small_format,
                &D2D_RECT_F {
                    left: layout.sub_body.left,
                    top: layout.sub_body.top + 4.0,
                    right: layout.shelf_convert.left - 8.0,
                    bottom: layout.sub_body.top + 22.0,
                },
                rgba(0.76, 0.82, 0.92, 0.85 * alpha),
            );
            self.draw_pill_button(
                layout.shelf_convert,
                "Convert",
                rgba(0.98, 0.78, 0.28, 0.22 * alpha),
                rgba(1.0, 0.92, 0.70, alpha),
            );
            self.draw_pill_button(
                layout.shelf_clear_all,
                "Clear",
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.92, 0.95, 1.0, alpha),
            );

            if state.shelf_files.is_empty() {
                let empty = DipRect {
                    left: layout.sub_body.left,
                    top: layout.sub_body.top + 32.0,
                    right: layout.sub_body.right,
                    bottom: layout.sub_body.bottom - 8.0,
                };
                self.fill_round_rect(empty, 12.0, rgba(1.0, 1.0, 1.0, 0.04 * alpha));
                self.stroke_round_rect(empty, 12.0, rgba(ar, ag, ab, 0.30 * alpha), 1.0);
                self.draw_text_utf8(
                    "Drag & drop files, images, or folders onto Koko\nStays open here while grabbing files  \u{2022}  Click ^ to minimize",
                    &self.center_small_format,
                    &D2D_RECT_F {
                        left: empty.left + 12.0,
                        top: empty.top + 42.0,
                        right: empty.right - 12.0,
                        bottom: empty.bottom,
                    },
                    rgba(0.76, 0.81, 0.90, 0.82 * alpha),
                );
                return;
            }

            let start = state.shelf_page * 4;
            for row in 0..4 {
                let Some(item) = state.shelf_files.get(start + row) else {
                    break;
                };
                let rr = layout.shelf_rows[row];
                let ext = std::path::Path::new(&item.name)
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|s| s.to_ascii_uppercase())
                    .unwrap_or_default();
                let ext_lower = ext.to_ascii_lowercase();
                let (badge_rgb, badge_txt): ((f32, f32, f32), &str) =
                    if crate::providers::converter::is_image_ext(&ext_lower) {
                        ((0.98, 0.48, 0.72), if ext.len() <= 4 { &ext } else { "IMG" })
                    } else if crate::providers::converter::is_video_ext(&ext_lower) {
                        ((0.70, 0.46, 1.0), if ext.len() <= 4 { &ext } else { "VID" })
                    } else if crate::providers::converter::is_audio_ext(&ext_lower) {
                        ((0.24, 0.92, 0.64), if ext.len() <= 4 { &ext } else { "AUD" })
                    } else if ext_lower == "pdf" {
                        ((0.98, 0.36, 0.38), "PDF")
                    } else {
                        ((0.36, 0.78, 1.0), if !ext.is_empty() && ext.len() <= 4 { &ext } else { "FILE" })
                    };

                self.draw_bento_card(rr, 9.0, badge_rgb, alpha);

                // Bold rounded extension icon badge on the left.
                let badge = DipRect {
                    left: rr.left + 5.0,
                    top: rr.top + 4.0,
                    right: rr.left + 44.0,
                    bottom: rr.bottom - 4.0,
                };
                self.fill_round_rect(
                    badge,
                    6.0,
                    rgba(badge_rgb.0, badge_rgb.1, badge_rgb.2, 0.24 * alpha),
                );
                self.stroke_round_rect(
                    badge,
                    6.0,
                    rgba(badge_rgb.0, badge_rgb.1, badge_rgb.2, 0.55 * alpha),
                    1.0,
                );
                self.draw_text_utf8(
                    badge_txt,
                    &self.center_small_format,
                    &to_d2d_rect(badge),
                    rgba(1.0, 1.0, 1.0, 0.96 * alpha),
                );

                // Clean filename aligned between icon badge and Copy button.
                self.draw_text_utf8(
                    &item.name,
                    &self.subtitle_format,
                    &D2D_RECT_F {
                        left: rr.left + 52.0,
                        top: rr.top + 5.0,
                        right: layout.shelf_copies[row].left - 8.0,
                        bottom: rr.bottom,
                    },
                    rgba(0.96, 0.98, 1.0, alpha),
                );
                self.draw_pill_button(
                    layout.shelf_copies[row],
                    "Copy",
                    rgba(ar, ag, ab, 0.18 * alpha),
                    rgba(0.95, 0.98, 1.0, alpha),
                );
                self.draw_pill_button(
                    layout.shelf_removes[row],
                    "\u{00D7}",
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                    rgba(0.85, 0.88, 0.94, 0.88 * alpha),
                );
            }

            self.draw_pill_button(
                layout.shelf_prev_page,
                "Prev",
                rgba(1.0, 1.0, 1.0, 0.07 * alpha),
                rgba(0.88, 0.92, 0.98, 0.88 * alpha),
            );
            self.draw_pill_button(
                layout.shelf_next_page,
                "Next",
                rgba(1.0, 1.0, 1.0, 0.07 * alpha),
                rgba(0.88, 0.92, 0.98, 0.88 * alpha),
            );
            let page_lbl = format!(
                "Page {}/{} ({} files)",
                state.shelf_page + 1,
                state.shelf_total_pages(),
                state.shelf_files.len()
            );
            self.draw_text_utf8(
                &page_lbl,
                &self.small_format,
                &D2D_RECT_F {
                    left: layout.shelf_next_page.right + 10.0,
                    top: layout.shelf_prev_page.top + 2.0,
                    right: layout.body.right,
                    bottom: layout.body.bottom,
                },
                rgba(0.70, 0.76, 0.86, 0.82 * alpha),
            );
        }
    }

    unsafe fn draw_dev_tab(
        &self,
        state: &AppState,
        layout: &IslandLayout,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            let focused = state.active_input == Some(InputTarget::DevRepo);
            self.fill_round_rect(
                layout.dev_repo_input,
                8.0,
                rgba(1.0, 1.0, 1.0, if focused { 0.14 } else { 0.08 } * alpha),
            );
            if focused {
                self.stroke_round_rect(layout.dev_repo_input, 8.0, rgba(ar, ag, ab, 0.85 * alpha), 1.1);
            }
            let raw_path = if state.dev_repo_draft.is_empty() && !focused {
                state
                    .dev
                    .git
                    .as_ref()
                    .map(|g| g.repo_root.as_str())
                    .unwrap_or("Repo path or drop folder onto Koko...")
            } else {
                state.dev_repo_draft.as_str()
            };
            let path_display = if focused {
                format!("{raw_path}|")
            } else {
                raw_path.to_string()
            };
            self.draw_text_utf8(
                &path_display,
                &self.small_format,
                &D2D_RECT_F {
                    left: layout.dev_repo_input.left + 8.0,
                    top: layout.dev_repo_input.top + 4.0,
                    right: layout.dev_repo_input.right - 6.0,
                    bottom: layout.dev_repo_input.bottom,
                },
                rgba(0.94, 0.97, 1.0, 0.88 * alpha),
            );
            self.draw_pill_button(
                layout.dev_repo_apply,
                "Watch",
                rgba(ar, ag, ab, 0.24 * alpha),
                rgba(0.96, 0.98, 1.0, alpha),
            );
            self.draw_pill_button(
                layout.dev_refresh,
                "Scan",
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.94, 0.97, 1.0, alpha),
            );

            // Git + Build status card.
            let git_card = DipRect {
                left: layout.body.left,
                top: layout.body.top + 28.0,
                right: layout.body.right,
                bottom: layout.body.top + 74.0,
            };
            self.fill_round_rect(git_card, 9.0, rgba(1.0, 1.0, 1.0, 0.055 * alpha));
            let git_title = match &state.dev.git {
                Some(g) => format!("Git: {}  ({branch})", g.repo_name, branch = g.branch),
                None => "Git: No .git repo found at path".to_string(),
            };
            let git_sub = match (&state.dev.git, &state.dev.active_build) {
                (_, Some(tool)) => format!("Build running: {tool}..."),
                (Some(g), None) if g.dirty_count == 0 => "Clean working tree  \u{2022}  Idle".to_string(),
                (Some(g), None) => format!("{} uncommitted change(s)", g.dirty_count),
                (None, None) => "Drop a repo folder onto Koko or enter path above".to_string(),
            };
            self.draw_text_utf8(
                &git_title,
                &self.subtitle_format,
                &D2D_RECT_F {
                    left: git_card.left + 10.0,
                    top: git_card.top + 6.0,
                    right: layout.dev_update_btn.left - 8.0,
                    bottom: git_card.top + 24.0,
                },
                rgba(0.97, 0.99, 1.0, alpha),
            );
            self.draw_text_utf8(
                &git_sub,
                &self.small_format,
                &D2D_RECT_F {
                    left: git_card.left + 10.0,
                    top: git_card.top + 24.0,
                    right: layout.dev_update_btn.left - 8.0,
                    bottom: git_card.bottom,
                },
                if state.dev.active_build.is_some() {
                    rgba(0.99, 0.78, 0.36, 0.96 * alpha)
                } else {
                    rgba(ar, ag, ab, 0.90 * alpha)
                },
            );
            let update_btn_lbl = if matches!(state.update, UpdateState::Checking) {
                "Checking...".to_string()
            } else {
                format!("Update v{LOCAL_VERSION}.{}", local_build_rev())
            };
            self.draw_pill_button(
                layout.dev_update_btn,
                &update_btn_lbl,
                rgba(ar, ag, ab, 0.20 * alpha),
                rgba(0.95, 0.98, 1.0, alpha),
            );

            // Localhost Dev Server Radar.
            self.draw_text_utf8(
                "Localhost Dev Radar (click to open in browser):",
                &self.small_format,
                &D2D_RECT_F {
                    left: layout.body.left,
                    top: layout.body.top + 80.0,
                    right: layout.body.right,
                    bottom: layout.body.top + 96.0,
                },
                rgba(0.75, 0.80, 0.90, 0.85 * alpha),
            );
            if state.dev.ports.is_empty() {
                self.draw_text_utf8(
                    "No listening dev ports found (1024-9999).",
                    &self.small_format,
                    &D2D_RECT_F {
                        left: layout.body.left,
                        top: layout.body.top + 104.0,
                        right: layout.body.right,
                        bottom: layout.body.bottom,
                    },
                    rgba(0.68, 0.74, 0.84, 0.75 * alpha),
                );
            } else {
                for (i, port_info) in state.dev.ports.iter().take(6).enumerate() {
                    let lbl = format!(":{} {}", port_info.port, port_info.process);
                    self.draw_pill_button(
                        layout.dev_ports[i],
                        &lbl,
                        rgba(ar, ag, ab, 0.18 * alpha),
                        rgba(0.96, 0.98, 1.0, alpha),
                    );
                }
            }
        }
    }

    unsafe fn draw_sub_tabs(
        &self,
        rects: &[DipRect],
        labels: &[&str],
        active_idx: usize,
        ar: f32,
        ag: f32,
        ab: f32,
        alpha: f32,
    ) {
        unsafe {
            for (i, rect) in rects.iter().enumerate() {
                let Some(label) = labels.get(i).copied() else {
                    continue;
                };
                let active = i == active_idx;
                self.draw_pill_button(
                    *rect,
                    label,
                    if active {
                        rgba(ar, ag, ab, 0.22 * alpha)
                    } else {
                        rgba(1.0, 1.0, 1.0, 0.05 * alpha)
                    },
                    if active {
                        rgba(0.98, 0.99, 1.0, alpha)
                    } else {
                        rgba(0.75, 0.80, 0.88, 0.84 * alpha)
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

        // Pet Skin accents behind/around eyes (supports built-in & user-added custom skins).
        let (active_shape, sr, sg, sb) = if let Some(cs) = state
            .store
            .active_custom_skin
            .and_then(|i| state.store.custom_skins.get(i))
        {
            (
                Some(cs.shape),
                cs.color_rgb.0 as f32 / 255.0,
                cs.color_rgb.1 as f32 / 255.0,
                cs.color_rgb.2 as f32 / 255.0,
            )
        } else {
            let sh = match state.store.pet_skin {
                PetSkin::Cat => Some(CustomSkinShape::CatEars),
                PetSkin::Doggu => Some(CustomSkinShape::DogguEars),
                PetSkin::Hamster => Some(CustomSkinShape::Hamster),
                PetSkin::Cyber => Some(CustomSkinShape::CyberVisor),
                PetSkin::Ghost => Some(CustomSkinShape::HaloAura),
                PetSkin::Classic => None,
            };
            (sh, ar, ag, ab)
        };
        unsafe {
            match active_shape {
                Some(CustomSkinShape::CatEars) => {
                    let s = layout.pet_scale;
                    let cy = base_y;
                    let top_y = (cy - 7.2 * s).max(layout.pill.top + 6.0 * s);
                    let ear_tip_y = (cy - 11.6 * s).max(layout.pill.top + 2.8 * s);
                    let bot_y = (cy + 6.2 * s).min(layout.pill.bottom - 2.8 * s);
                    let min_x = layout.pill.left + 2.0;
                    let max_x = layout.pill.right - 2.0;

                    let (nr, ng, nb) = if state.store.active_custom_skin.is_some() {
                        (sr, sg, sb)
                    } else {
                        (0.38, 0.92, 1.0)
                    };

                    // Compact cat head silhouette (single subtle glow + crisp stroke).
                    let pts = [
                        vec2((base_x - 11.8 * s).max(min_x), bot_y),
                        vec2((base_x - 10.6 * s).max(min_x), ear_tip_y),
                        vec2((base_x - 4.4 * s).max(min_x), top_y),
                        vec2((base_x + 4.4 * s).min(max_x), top_y),
                        vec2((base_x + 10.6 * s).min(max_x), ear_tip_y),
                        vec2((base_x + 11.8 * s).min(max_x), bot_y),
                    ];
                    self.brush.SetColor(&rgba(nr, ng, nb, 0.22));
                    for w in pts.windows(2) {
                        self.d2d_ctx
                            .DrawLine(w[0], w[1], &self.brush, 2.8 * s, &self.round_stroke);
                    }
                    self.brush.SetColor(&rgba(0.84, 0.98, 1.0, 0.96));
                    for w in pts.windows(2) {
                        self.d2d_ctx
                            .DrawLine(w[0], w[1], &self.brush, 1.25 * s, &self.round_stroke);
                    }

                    // 3 compact whiskers per cheek (clamped inside pill bounds to prevent clipping/overlap).
                    let wy = (cy + 3.2 * s).min(bot_y - 1.0 * s);
                    self.brush.SetColor(&rgba(0.84, 0.98, 1.0, 0.88));
                    for dir in [-1.0f32, 1.0] {
                        let wx = (base_x + dir * 10.8 * s).clamp(min_x, max_x);
                        let wx_end = (base_x + dir * 16.2 * s).clamp(min_x, max_x);
                        self.d2d_ctx.DrawLine(
                            vec2(wx, wy - 1.5 * s),
                            vec2(wx_end, wy - 3.4 * s),
                            &self.brush,
                            0.95 * s,
                            &self.round_stroke,
                        );
                        self.d2d_ctx.DrawLine(
                            vec2(wx, wy),
                            vec2(wx_end, wy),
                            &self.brush,
                            0.95 * s,
                            &self.round_stroke,
                        );
                        self.d2d_ctx.DrawLine(
                            vec2(wx, wy + 1.5 * s),
                            vec2(wx_end, wy + 3.4 * s),
                            &self.brush,
                            0.95 * s,
                            &self.round_stroke,
                        );
                    }

                    // Compact 'w' cat mouth centered below the eyes.
                    let my = (cy + 4.8 * s).min(bot_y - 0.6 * s);
                    let mouth_pts = [
                        vec2(base_x - 3.2 * s, my - 1.0 * s),
                        vec2(base_x - 1.6 * s, my + 1.3 * s),
                        vec2(base_x, my - 0.4 * s),
                        vec2(base_x + 1.6 * s, my + 1.3 * s),
                        vec2(base_x + 3.2 * s, my - 1.0 * s),
                    ];
                    for w in mouth_pts.windows(2) {
                        self.d2d_ctx
                            .DrawLine(w[0], w[1], &self.brush, 1.05 * s, &self.round_stroke);
                    }
                }
                Some(CustomSkinShape::DogguEars) => {
                    let s = layout.pet_scale;
                    let cy = base_y;
                    let min_x = layout.pill.left + 2.0;
                    let max_x = layout.pill.right - 2.0;
                    let top_y = (cy - 10.6 * s).max(layout.pill.top + 2.6 * s);
                    let bot_y = (cy + 9.0 * s).min(layout.pill.bottom - 2.0 * s);

                    let (gr, gg, gb, lr, lg, lb) = if state.store.active_custom_skin.is_some() {
                        (
                            sr,
                            sg,
                            sb,
                            (sr * 0.35 + 0.65).min(1.0),
                            (sg * 0.35 + 0.65).min(1.0),
                            (sb * 0.35 + 0.65).min(1.0),
                        )
                    } else {
                        // Neon glowing crimson-coral matching the Doggu reference.
                        (1.0, 0.16, 0.28, 1.0, 0.66, 0.72)
                    };

                    let pt = |dx: f32, dy: f32| {
                        vec2(
                            (base_x + dx * s).clamp(min_x, max_x),
                            (cy + dy * s).clamp(top_y, bot_y),
                        )
                    };

                    // 3-pass neon stroke helper (outer halo + mid glow + bright core).
                    let draw_neon = |pts: &[windows_numerics::Vector2], core_w: f32| {
                        self.brush.SetColor(&rgba(gr, gg, gb, 0.20));
                        for w in pts.windows(2) {
                            self.d2d_ctx.DrawLine(
                                w[0],
                                w[1],
                                &self.brush,
                                core_w * 3.1,
                                &self.round_stroke,
                            );
                        }
                        self.brush.SetColor(&rgba(gr, gg, gb, 0.44));
                        for w in pts.windows(2) {
                            self.d2d_ctx.DrawLine(
                                w[0],
                                w[1],
                                &self.brush,
                                core_w * 1.85,
                                &self.round_stroke,
                            );
                        }
                        self.brush.SetColor(&rgba(lr, lg, lb, 0.98));
                        for w in pts.windows(2) {
                            self.d2d_ctx.DrawLine(
                                w[0],
                                w[1],
                                &self.brush,
                                core_w,
                                &self.round_stroke,
                            );
                        }
                    };

                    // Quadratic Bezier sampler for silky smooth curves.
                    let quad = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), steps: usize| {
                        let mut v = Vec::with_capacity(steps + 1);
                        for i in 0..=steps {
                            let t = i as f32 / steps as f32;
                            let u = 1.0 - t;
                            let x = u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0;
                            let y = u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1;
                            v.push(pt(x, y));
                        }
                        v
                    };

                    // 1. Broad smooth puppy head dome.
                    let dome = quad((-10.2, -5.6), (0.0, -14.2), (10.2, -5.6), 16);
                    draw_neon(&dome, 1.35 * s);

                    // 2. Smooth floppy ears flaring sideways & tucking back beside each cheek.
                    for dir in [-1.0f32, 1.0] {
                        let mut ear = Vec::new();
                        // Outer sweeping curve: temple -> rounded wide ear tip -> bottom bend
                        ear.extend(quad((dir * 9.8, -5.8), (dir * 16.4, -1.8), (dir * 17.6, 2.8), 10));
                        ear.extend(quad((dir * 17.6, 2.8), (dir * 17.4, 6.2), (dir * 13.8, 5.2), 8));
                        ear.extend(quad((dir * 13.8, 5.2), (dir * 12.2, 4.4), (dir * 11.4, 2.4), 6));
                        draw_neon(&ear, 1.35 * s);

                        // Inner ear fold line beside the cheek
                        let inner_fold = quad((dir * 10.6, -4.6), (dir * 11.4, -0.6), (dir * 11.6, 3.0), 8);
                        draw_neon(&inner_fold, 1.30 * s);
                    }

                    // 3. Soft rounded chin U-curve connecting between the two cheeks.
                    let mut chin = Vec::new();
                    chin.extend(quad((-11.6, 2.8), (-10.6, 8.6), (0.0, 8.8), 12));
                    chin.extend(quad((0.0, 8.8), (10.6, 8.6), (11.6, 2.8), 12));
                    draw_neon(&chin, 1.35 * s);

                    // 4. Small rounded glowing puppy nose centered below the eyes.
                    let ny = (cy + 2.5 * s).min(bot_y - 3.9 * s);
                    self.brush.SetColor(&rgba(gr, gg, gb, 0.28));
                    self.d2d_ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: vec2(base_x, ny),
                            radiusX: 3.1 * s,
                            radiusY: 2.0 * s,
                        },
                        &self.brush,
                    );
                    self.brush.SetColor(&rgba(lr, lg, lb, 0.98));
                    self.d2d_ctx.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: vec2(base_x, ny),
                            radiusX: 2.05 * s,
                            radiusY: 1.25 * s,
                        },
                        &self.brush,
                    );

                    // 5. Short vertical philtrum stem + cute rounded double-U smile.
                    let stem_top = ny + 1.0 * s;
                    let smile_mid = (stem_top + 1.0 * s).min(bot_y - 1.6 * s);
                    draw_neon(&[vec2(base_x, stem_top), vec2(base_x, smile_mid)], 1.2 * s);
                    let my_rel = (smile_mid - cy) / s;
                    let mut smile_l = quad((-3.5, my_rel - 0.1), (-2.0, my_rel + 2.1), (0.0, my_rel), 10);
                    smile_l.extend(quad((0.0, my_rel), (2.0, my_rel + 2.1), (3.5, my_rel - 0.1), 10));
                    draw_neon(&smile_l, 1.2 * s);
                }
                Some(CustomSkinShape::Hamster) => {
                    let s = layout.pet_scale;
                    let cy = base_y;
                    let min_x = layout.pill.left + 2.0;
                    let max_x = layout.pill.right - 2.0;
                    let top_y = (cy - 11.4 * s).max(layout.pill.top + 2.4 * s);
                    let bot_y = (cy + 9.2 * s).min(layout.pill.bottom - 1.8 * s);

                    let (gr, gg, gb, lr, lg, lb) = if state.store.active_custom_skin.is_some() {
                        (
                            sr,
                            sg,
                            sb,
                            (sr * 0.30 + 0.70).min(1.0),
                            (sg * 0.30 + 0.70).min(1.0),
                            (sb * 0.30 + 0.70).min(1.0),
                        )
                    } else {
                        // Crisp glowing warm-white meme hamster outline.
                        (1.0, 0.74, 0.84, 0.98, 0.97, 0.95)
                    };

                    let pt = |dx: f32, dy: f32| {
                        vec2(
                            (base_x + dx * s).clamp(min_x, max_x),
                            (cy + dy * s).clamp(top_y, bot_y),
                        )
                    };
                    let quad = |p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), steps: usize| {
                        let mut v = Vec::with_capacity(steps + 1);
                        for i in 0..=steps {
                            let t = i as f32 / steps as f32;
                            let u = 1.0 - t;
                            let x = u * u * p0.0 + 2.0 * u * t * p1.0 + t * t * p2.0;
                            let y = u * u * p0.1 + 2.0 * u * t * p1.1 + t * t * p2.1;
                            v.push(pt(x, y));
                        }
                        v
                    };

                    // Iconic pear/blob meme hamster silhouette: narrow rounded top -> wide sloping cheeks.
                    let mut body = Vec::new();
                    body.extend(quad((-15.8, 9.0), (-14.2, 1.8), (-7.8, -5.8), 12));
                    body.extend(quad((-7.8, -5.8), (-4.4, -10.8), (0.0, -11.0), 8));
                    body.extend(quad((0.0, -11.0), (4.4, -10.8), (7.8, -5.8), 8));
                    body.extend(quad((7.8, -5.8), (14.2, 1.8), (15.8, 9.0), 12));

                    self.brush.SetColor(&rgba(gr, gg, gb, 0.22));
                    for w in body.windows(2) {
                        self.d2d_ctx
                            .DrawLine(w[0], w[1], &self.brush, 3.0 * s, &self.round_stroke);
                    }
                    self.brush.SetColor(&rgba(lr, lg, lb, 0.96));
                    for w in body.windows(2) {
                        self.d2d_ctx
                            .DrawLine(w[0], w[1], &self.brush, 1.35 * s, &self.round_stroke);
                    }

                    // Soft rosy pink blush ovals on cheeks.
                    self.brush.SetColor(&rgba(1.0, 0.56, 0.72, 0.34));
                    for dir in [-1.0f32, 1.0] {
                        let blush = D2D1_ELLIPSE {
                            point: pt(dir * 7.8, 1.6),
                            radiusX: 2.6 * s,
                            radiusY: 1.45 * s,
                        };
                        self.d2d_ctx.FillEllipse(&blush, &self.brush);
                    }

                    // Cute small pink hamster nose right below center.
                    let ny = (cy + 2.4 * s).min(bot_y - 4.0 * s);
                    self.brush.SetColor(&rgba(1.0, 0.62, 0.76, 0.96));
                    let nose = D2D1_ELLIPSE {
                        point: vec2(base_x, ny),
                        radiusX: 1.75 * s,
                        radiusY: 1.2 * s,
                    };
                    self.d2d_ctx.FillEllipse(&nose, &self.brush);

                    // Tiny cute smile curve underneath the nose.
                    let my_rel = ((ny + 2.0 * s).min(bot_y - 1.4 * s) - cy) / s;
                    let smile = quad((-2.2, my_rel - 0.5), (0.0, my_rel + 1.5), (2.2, my_rel - 0.5), 8);
                    self.brush.SetColor(&rgba(lr, lg, lb, 0.94));
                    for w in smile.windows(2) {
                        self.d2d_ctx
                            .DrawLine(w[0], w[1], &self.brush, 1.05 * s, &self.round_stroke);
                    }
                }
                Some(CustomSkinShape::BunnyEars) => {
                    self.brush.SetColor(&rgba(sr, sg, sb, 0.92));
                    let s = layout.pet_scale;
                    for dir in [-1.0f32, 1.0] {
                        let ex = base_x + dir * 10.5 * s;
                        let ey = base_y - 9.0 * s;
                        let _ = self.d2d_ctx.DrawLine(
                            vec2(ex, ey + 1.5 * s),
                            vec2(ex + dir * 2.0 * s, ey - 9.0 * s),
                            &self.brush,
                            3.0 * s,
                            &self.round_stroke,
                        );
                    }
                }
                Some(CustomSkinShape::CyberVisor) => {
                    let s = layout.pet_scale;
                    let visor = DipRect {
                        left: base_x - 19.5 * s,
                        top: base_y - 7.8 * s,
                        right: base_x + 19.5 * s,
                        bottom: base_y + 7.8 * s,
                    };
                    self.fill_round_rect(visor, 5.0 * s, rgba(sr, sg, sb, 0.16));
                    self.stroke_round_rect(visor, 5.0 * s, rgba(sr, sg, sb, 0.80), 1.2 * s);
                }
                Some(CustomSkinShape::HaloAura) => {
                    let s = layout.pet_scale;
                    self.brush.SetColor(&rgba(sr, sg, sb, 0.34));
                    let aura = D2D1_ELLIPSE {
                        point: vec2(base_x, base_y - 1.0 * s),
                        radiusX: 19.0 * s,
                        radiusY: 12.0 * s,
                    };
                    self.d2d_ctx.DrawEllipse(&aura, &self.brush, 1.6 * s, None);
                }
                None => {}
            }
        }

        // Classic Roblox Man-Face / Anime Roblox Eye override when playing huss audio/video.
        if eye.roblox_eyes {
            let s = layout.pet_scale;
            let eyes = [base_x + eye.left_center_x, base_x + eye.right_center_x];
            unsafe {
                for cx in eyes {
                    let open = eye.left_openness.clamp(0.18, 1.15);
                    let w = 4.6 * s;
                    let h = 6.2 * s * open;
                    let ex = cx + eye.pupil_offset_x;
                    let ey = base_y + eye.pupil_offset_y;
                    let capsule = DipRect {
                        left: ex - w,
                        top: ey - h,
                        right: ex + w,
                        bottom: ey + h,
                    };
                    self.fill_round_rect(capsule, 3.2 * s, rgba(0.05, 0.06, 0.09, 0.98));
                    self.stroke_round_rect(capsule, 3.2 * s, rgba(0.95, 0.98, 1.0, 0.92), 1.4 * s);
                    // Signature glossy white Roblox highlight square at top-left.
                    if open > 0.45 {
                        let spec = DipRect {
                            left: ex - w * 0.55,
                            top: ey - h * 0.62,
                            right: ex - w * 0.05,
                            bottom: ey - h * 0.14,
                        };
                        self.fill_round_rect(spec, 0.9 * s, rgba(1.0, 1.0, 1.0, 0.98));
                    }
                    // Iconic confident Roblox brow.
                    self.brush.SetColor(&rgba(0.95, 0.98, 1.0, 0.92));
                    let _ = self.d2d_ctx.DrawLine(
                        vec2(cx - w * 1.05, base_y - h - 2.6 * s),
                        vec2(cx + w * 1.05, base_y - h - 1.4 * s),
                        &self.brush,
                        1.7 * s,
                        &self.round_stroke,
                    );
                }
                // Classic Roblox smirk below the eyes.
                self.brush.SetColor(&rgba(0.95, 0.98, 1.0, 0.90));
                let _ = self.d2d_ctx.DrawLine(
                    vec2(base_x - 4.5 * s, base_y + 9.2 * s),
                    vec2(base_x + 3.2 * s, base_y + 9.4 * s),
                    &self.brush,
                    1.5 * s,
                    &self.round_stroke,
                );
                let _ = self.d2d_ctx.DrawLine(
                    vec2(base_x + 3.2 * s, base_y + 9.4 * s),
                    vec2(base_x + 6.0 * s, base_y + 7.6 * s),
                    &self.brush,
                    1.5 * s,
                    &self.round_stroke,
                );
            }
            return;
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
            self.draw_bento_card(layout.lyrics_rect, 11.0, (ar, ag, ab), alpha);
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
        let mute_label = if state.volume.muted {
            "Muted".to_string()
        } else {
            format!("Vol {}%", state.volume.percent)
        };
        let out_name = state
            .audio_devices
            .iter()
            .find(|d| d.is_default)
            .map(|d| d.name.as_str())
            .unwrap_or("Sound Out");

        let eq_y = (layout.play_pause_hit.top + layout.play_pause_hit.bottom) * 0.5;
        unsafe {
            self.draw_pill_button(
                layout.media_mute_hit,
                &mute_label,
                if state.volume.muted {
                    rgba(0.99, 0.42, 0.42, 0.24 * alpha)
                } else {
                    rgba(1.0, 1.0, 1.0, 0.08 * alpha)
                },
                rgba(0.94, 0.97, 1.0, alpha),
            );
            let mut out_btn = layout.audio_out_hit;
            out_btn.right = (out_btn.right - 22.0).max(out_btn.left + 32.0);
            self.draw_pill_button(
                out_btn,
                out_name,
                rgba(1.0, 1.0, 1.0, 0.08 * alpha),
                rgba(0.86, 0.92, 1.0, 0.92 * alpha),
            );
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
            self.stroke_round_rect(
                layout.prev_hit,
                12.0,
                rgba(1.0, 1.0, 1.0, 0.14 * alpha),
                1.0,
            );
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

            self.draw_play_pause_button(
                layout.play_pause_hit,
                14.0,
                state.media.is_playing,
                rgba(ar, ag, ab, if state.media.is_playing { 0.30 } else { 0.22 } * alpha),
                rgba(0.98, 0.99, 1.0, 0.98 * alpha),
            );
            self.stroke_round_rect(
                layout.play_pause_hit,
                14.0,
                rgba(ar, ag, ab, if state.media.is_playing { 0.58 } else { 0.28 } * alpha),
                1.0,
            );

            self.fill_round_rect(layout.next_hit, 12.0, rgba(1.0, 1.0, 1.0, 0.08 * alpha));
            self.stroke_round_rect(
                layout.next_hit,
                12.0,
                rgba(1.0, 1.0, 1.0, 0.14 * alpha),
                1.0,
            );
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

    unsafe fn draw_play_pause_button(
        &self,
        rect: DipRect,
        radius: f32,
        is_playing: bool,
        bg: D2D1_COLOR_F,
        fg: D2D1_COLOR_F,
    ) {
        unsafe {
            self.fill_round_rect(rect, radius, bg);
            let mx = (rect.left + rect.right) * 0.5;
            let my = (rect.top + rect.bottom) * 0.5;
            self.brush.SetColor(&fg);
            if is_playing {
                let _ = self.d2d_ctx.DrawLine(
                    vec2(mx - 2.5, my - 4.0),
                    vec2(mx - 2.5, my + 4.0),
                    &self.brush,
                    2.1,
                    &self.round_stroke,
                );
                let _ = self.d2d_ctx.DrawLine(
                    vec2(mx + 2.5, my - 4.0),
                    vec2(mx + 2.5, my + 4.0),
                    &self.brush,
                    2.1,
                    &self.round_stroke,
                );
            } else {
                let _ = self.d2d_ctx.DrawLine(
                    vec2(mx - 2.6, my - 4.2),
                    vec2(mx - 2.6, my + 4.2),
                    &self.brush,
                    1.9,
                    &self.round_stroke,
                );
                let _ = self.d2d_ctx.DrawLine(
                    vec2(mx - 2.6, my - 4.2),
                    vec2(mx + 4.0, my),
                    &self.brush,
                    1.9,
                    &self.round_stroke,
                );
                let _ = self.d2d_ctx.DrawLine(
                    vec2(mx + 4.0, my),
                    vec2(mx - 2.6, my + 4.2),
                    &self.brush,
                    1.9,
                    &self.round_stroke,
                );
            }
        }
    }

    unsafe fn draw_bento_card(
        &self,
        rect: DipRect,
        radius: f32,
        accent_rgb: (f32, f32, f32),
        alpha: f32,
    ) {
        let (cr, cg, cb) = accent_rgb;
        let rr = D2D1_ROUNDED_RECT {
            rect: to_d2d_rect(rect),
            radiusX: radius,
            radiusY: radius,
        };
        unsafe {
            // Deep obsidian glass base.
            self.fill_round_rect(rect, radius, rgba(0.045, 0.052, 0.082, 0.72 * alpha));
            // Smooth top specular sheen fading into a delicate bottom accent glow.
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba(1.0, 1.0, 1.0, 0.075 * alpha),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.42,
                    color: rgba(1.0, 1.0, 1.0, 0.0),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba(cr, cg, cb, 0.11 * alpha),
                },
            ];
            if let Ok(sc) = self.d2d_ctx.CreateGradientStopCollection(
                &stops,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_COLOR_SPACE_SRGB,
                D2D1_BUFFER_PRECISION_8BPC_UNORM,
                D2D1_EXTEND_MODE_CLAMP,
                D2D1_COLOR_INTERPOLATION_MODE_PREMULTIPLIED,
            ) {
                let gp = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: vec2(rect.left, rect.top),
                    endPoint: vec2(rect.left, rect.bottom),
                };
                if let Ok(gb) = self.d2d_ctx.CreateLinearGradientBrush(&gp, None, &sc) {
                    self.d2d_ctx.FillRoundedRectangle(&rr, &gb);
                }
            }
            // Crisp hairline anodized rim.
            self.stroke_round_rect(rect, radius, rgba(1.0, 1.0, 1.0, 0.11 * alpha), 1.0);
        }
    }

    unsafe fn draw_radial_gauge(
        &self,
        cx: f32,
        cy: f32,
        radius: f32,
        stroke_w: f32,
        frac: f32,
        cr: f32,
        cg: f32,
        cb: f32,
        alpha: f32,
    ) {
        let clamped = frac.clamp(0.0, 1.0);
        unsafe {
            // Subtle background track circle.
            self.brush.SetColor(&rgba(1.0, 1.0, 1.0, 0.11 * alpha));
            self.d2d_ctx.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: vec2(cx, cy),
                    radiusX: radius,
                    radiusY: radius,
                },
                &self.brush,
                stroke_w,
                None,
            );
            if clamped <= 0.01 {
                return;
            }
            // Smooth glowing arc starting from 12 o'clock.
            let steps = ((clamped * 28.0).ceil() as usize).max(2);
            let start = -std::f32::consts::FRAC_PI_2;
            let sweep = clamped * std::f32::consts::TAU;
            let mut pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let ang = start + (i as f32 / steps as f32) * sweep;
                pts.push(vec2(cx + ang.cos() * radius, cy + ang.sin() * radius));
            }
            // Soft neon halo pass.
            self.brush.SetColor(&rgba(cr, cg, cb, 0.24 * alpha));
            for w in pts.windows(2) {
                self.d2d_ctx
                    .DrawLine(w[0], w[1], &self.brush, stroke_w * 2.1, &self.round_stroke);
            }
            // Crisp bright progress core.
            self.brush.SetColor(&rgba(cr, cg, cb, 0.96 * alpha));
            for w in pts.windows(2) {
                self.d2d_ctx
                    .DrawLine(w[0], w[1], &self.brush, stroke_w, &self.round_stroke);
            }
        }
    }

    unsafe fn draw_capsule_meter(
        &self,
        rect: DipRect,
        frac: f32,
        cr: f32,
        cg: f32,
        cb: f32,
        alpha: f32,
    ) {
        let width = (rect.right - rect.left).max(1.0);
        let pitch = 4.6;
        let bar_w = 2.4;
        let count = ((width / pitch).floor() as usize).clamp(4, 28);
        let filled = (frac.clamp(0.0, 1.0) * count as f32).round() as usize;
        unsafe {
            for i in 0..count {
                let bx = rect.left + (i as f32) * pitch;
                if bx + bar_w > rect.right {
                    break;
                }
                let tick = DipRect {
                    left: bx,
                    top: rect.top,
                    right: bx + bar_w,
                    bottom: rect.bottom,
                };
                if i < filled {
                    self.fill_round_rect(tick, 1.2, rgba(cr, cg, cb, 0.92 * alpha));
                } else {
                    self.fill_round_rect(tick, 1.2, rgba(1.0, 1.0, 1.0, 0.11 * alpha));
                }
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
            self.stroke_round_rect(rect, radius, rgba(1.0, 1.0, 1.0, 0.13 * fg.a), 0.9);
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

    // Use GPU hardware acceleration so animations and games run at crisp 60+ FPS;
    // startup/idle trim_memory() releases unused driver init pages from Working Set.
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

impl DCompRenderer {
    /// Trims unused DXGI staging memory and prompts Windows to page out idle working-set pages.
    pub fn trim_memory(&self) {
        if let Ok(dxgi3) = self._d3d_device.cast::<IDXGIDevice3>() {
            unsafe { dxgi3.Trim() };
        }
        unsafe {
            let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        }
    }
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
