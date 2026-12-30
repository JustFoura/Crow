mod backdrop_blur;
mod bookmarks_ui;
mod browser;
mod error_page;
mod favicons;
mod keybinds;
mod multiwindow;
mod navigation;
mod server;
mod settings_ui;
mod store;
mod suggestions;
mod theme;
mod update_check;
mod vault;

use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering as AtomicOrdering},
    },
    time::{Duration, Instant},
};

use anyhow::Result;
use backdrop_blur::SharedBackdropBlur;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64_STANDARD};
use bookmarks_ui::{
    BOOKMARKS_BAR_HEIGHT, BookmarkAction, BookmarkEditorState, BookmarksPageState,
};
use browser::{
    ActivePage, BrowserClient, BrowserHost, BrowserTab, DownloadEvent, FindMatchCount,
    PermissionPromptEvent,
};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Vec2,
};
use keybinds::KeybindAction;
use navigation::{SearchEngine, resolve_input_with_choice};
use settings_ui::{ClearRequest, SettingsAction, SettingsSection, SettingsViewContext};
use store::{
    AppSettings, Bookmark, CookieInfo, CookieKey, DEFAULT_BOOKMARK_FOLDER, DownloadRecord,
    DownloadState, EngineChoice, HistoryEntry, PermissionDecision, PersistedState, SavedTab,
    SidebarSide, SitePermission, StartupRestorePlan, TabFolder, ThemeMode, clamp_zoom,
    effective_permission,
    extract_search_query, format_bytes, format_relative_time, has_restorable_tabs, load_bookmarks,
    load_downloads, load_history, load_state, normalize_bookmark_folder, now_unix,
    plan_startup_restore, sanitize_custom_engine, sanitize_download_filename, save_bookmarks,
    save_downloads, save_history, save_state, site_key_from_url, sorted_download_indices,
    step_zoom, unique_destination_path,
};
use theme::Palette;
use tokio::runtime::Runtime;
use vault::Vault;

const SIDEBAR_MIN_WIDTH: f32 = 200.0;
const SIDEBAR_MAX_WIDTH: f32 = 480.0;
const SIDEBAR_PADDING: f32 = 20.0;
// egui adds its 5 px interaction radius around drag targets, so keep the raw grip narrow.
const SIDEBAR_RESIZE_GRAB_HALF_WIDTH: f32 = 0.5;
const WINDOW_RADIUS: f32 = 16.0;
const MAIN_PANEL_GAP: f32 = 8.0;
const MAIN_PANEL_RADIUS: f32 = 14.0;
const SIDEBAR_ANIMATION_SECONDS: f32 = 0.16;
const HEADER_CENTER_Y: f32 = 34.0;
const ENGINE_MENU_WIDTH: f32 = 50.0;
const HEADER_ICON_EXTENT: f32 = 20.0;
const HEADER_SLIDE_CLIP_GAP: f32 = 6.0;
const HEADER_SLIDE_FADE_WIDTH: f32 = 16.0;
const HEADER_CONTROL_SIZE: f32 = 30.0;
const HEADER_CLOSE_CENTER_INSET: f32 = 28.0;
const HEADER_TOGGLE_SPACING: f32 = 34.0;
const HEADER_CLUSTER_ANIMATION_SECONDS: f32 = 0.2;
const HEADER_CLUSTER_COLLAPSED_WIDTH: f32 = 28.0;
const HEADER_REVEAL_HIT_WIDTH_COLLAPSED: f32 = 44.0;
const HEADER_REVEAL_HIT_WIDTH_EXPANDED: f32 = 88.0;
const HEADER_REVEAL_HIT_HALF_HEIGHT: f32 = 24.0;
const CONTRAST_GRID_COLUMNS: usize = 96;
const CONTRAST_GRID_ROWS: usize = 54;
/// Relative luminance at which dark and light ink give equal WCAG contrast.
const CONTRAST_INK_SWITCH_LUMA: f32 = 0.1791;
const HEADER_INK_DARK: (u8, u8, u8) = (0x0E, 0x0F, 0x12);
const HEADER_INK_LIGHT: (u8, u8, u8) = (0xF5, 0xF6, 0xF8);
const TAB_HOLD_RING_DELAY_SECONDS: f32 = 0.5;
const TAB_HOLD_CLEAR_SECONDS: f32 = 2.0;
const TAB_QUICK_CLICK_SECONDS: f32 = 0.35;
const TAB_CREATE_ANIMATION_SECONDS: f32 = 0.28;
const TAB_CREATE_SLIDE_OFFSET: f32 = 12.0;
const TAB_ROW_GAP: f32 = 4.0;
const TAB_CLOSE_ANIMATION_SECONDS: f32 = 0.2;
const MAX_HISTORY_ENTRIES: usize = 500;

#[derive(Clone, Copy)]
enum BrowserIcon {
    Back,
    Forward,
    ChevronLeft,
    Reload,
    Plus,
    Image,
    Search,
    Settings,
    Close,
    Tab,
    Sidebar,
    Audio,
    AudioMuted,
    Downloads,
    Pin,
    Shield,
}

#[derive(Clone, Copy)]
struct EngineMenuAnchor {
    trigger: Rect,
    edge: f32,
    above: bool,
    selected: Option<usize>,
    last_pointer: Option<Pos2>,
}

/// JPEG frames from Chromium are opaque; decode directly to RGBA via `zune-jpeg`'s
/// SIMD YCbCr->RGBA path to avoid an intermediate RGB buffer and per-pixel alpha pass.
fn decode_frame(bytes: &[u8]) -> Option<egui::ColorImage> {
    use zune_jpeg::{
        JpegDecoder,
        zune_core::{bytestream::ZCursor, colorspace::ColorSpace, options::DecoderOptions},
    };
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    if let Ok(rgba) = decoder.decode()
        && let Some((w, h)) = decoder.dimensions()
        && rgba.len() == w * h * 4
    {
        return Some(egui::ColorImage::from_rgba_premultiplied([w, h], &rgba));
    }
    let image = image::load_from_memory_with_format(bytes, image::ImageFormat::Jpeg)
        .ok()?
        .into_rgb8();
    let size = [image.width() as usize, image.height() as usize];
    Some(egui::ColorImage::from_rgb(size, image.as_raw()))
}

fn decode_base64_frame_with_buf(encoded: &str, buf: &mut Vec<u8>) -> Option<egui::ColorImage> {
    buf.clear();
    BASE64_STANDARD.decode_vec(encoded.as_bytes(), buf).ok()?;
    decode_frame(buf)
}

/// Narrow page panes (for example a half-screen window with the sidebar open)
/// fall below desktop layout breakpoints, so sites such as YouTube Music switch
/// to compact mobile layouts and hide controls. Scale the page down to keep a
/// desktop-width CSS viewport until the pane reaches this width.
const MIN_PAGE_LAYOUT_WIDTH: f32 = 640.0;
/// Never shrink page content below this factor; very narrow panes keep mobile
/// layouts instead of becoming unreadably small.
const MIN_PAGE_FIT: f32 = 0.75;

/// Effective visual zoom for a page pane: the user's zoom, reduced just enough
/// to keep at least `MIN_PAGE_LAYOUT_WIDTH` CSS pixels across the pane.
fn effective_page_zoom(panel_width: f32, zoom: f32) -> f32 {
    if !panel_width.is_finite() || panel_width <= 0.0 || !zoom.is_finite() || zoom <= 0.0 {
        return zoom;
    }
    let fit = (panel_width / MIN_PAGE_LAYOUT_WIDTH).clamp(MIN_PAGE_FIT, 1.0);
    zoom * fit
}

const WHEEL_LINE_PIXELS: f32 = 100.0;
const WAYLAND_WHEEL_POINT_STEP: f32 = 15.0;
const SMOOTH_SCROLL_TAU_SECS: f32 = 0.072;
const SMOOTH_SCROLL_TICK: Duration = Duration::from_micros(16_667);
const SMOOTH_SCROLL_MAX_QUEUE: f32 = 2400.0;
const SMOOTH_SCROLL_EPSILON: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
enum WheelAction {
    Zoom(f32),
    Immediate(Vec2),
    Smooth(Vec2),
}

/// Classifies an `egui::Event::MouseWheel` into zoom, precision trackpad pass-through,
/// or smooth-scrolled discrete wheel impulse in CDP CSS-pixel coordinates (+y scrolls down).
///
/// On Wayland compositors such as Hyprland (`wl_pointer` v8), `winit 0.30` drops
/// `axis_value120` and reports notched mouse wheels as `Point` events of ±15.0 logical
/// pixels per detent, whereas continuous touchpads emit small fractional `Point` deltas
/// (< 8.0 px). Detecting those discrete `Point` notches and scaling them to Brave/Chromium's
/// ~100 CSS px per detent keeps mouse-wheel scrolling smooth and consistent.
fn classify_wheel_event(
    unit: egui::MouseWheelUnit,
    delta: Vec2,
    modifiers: egui::Modifiers,
    page_height: f32,
    input_scale: f32,
) -> WheelAction {
    if modifiers.command {
        return WheelAction::Zoom(delta.y);
    }
    let mut d = delta;
    if modifiers.shift && d.x.abs() < f32::EPSILON {
        d = Vec2::new(d.y, 0.0);
    }
    match unit {
        egui::MouseWheelUnit::Line => {
            WheelAction::Smooth(Vec2::new(-d.x, -d.y) * WHEEL_LINE_PIXELS * input_scale)
        }
        egui::MouseWheelUnit::Page => {
            WheelAction::Smooth(Vec2::new(-d.x, -d.y) * (page_height * 0.85) * input_scale)
        }
        egui::MouseWheelUnit::Point => {
            let len = d.length();
            if len < 8.0 {
                // Precision trackpad: already OS-smoothed at display refresh rate.
                WheelAction::Immediate(Vec2::new(-d.x, -d.y) * input_scale)
            } else {
                let axis_aligned = d.x.abs() < 0.01 || d.y.abs() < 0.01;
                let gain = if axis_aligned && len >= 10.0 {
                    WHEEL_LINE_PIXELS / WAYLAND_WHEEL_POINT_STEP
                } else {
                    1.0
                };
                WheelAction::Smooth(Vec2::new(-d.x, -d.y) * gain * input_scale)
            }
        }
    }
}

enum ScrollCommand {
    Impulse {
        client: BrowserClient,
        target_id: String,
        delta: Vec2,
        anchor: (f64, f64),
    },
    Cancel,
}

/// Exponential ease-out wheel animator that gives discrete notched mouse wheels
/// smooth Chromium/Brave-style scrolling over CDP (where raw `mouseWheel` events
/// otherwise jump in a single un-animated frame).
#[derive(Clone, Debug, Default)]
struct SmoothScrollState {
    remaining: Vec2,
    anchor: (f64, f64),
    last_step_at: Option<Instant>,
}

impl SmoothScrollState {
    fn is_active(&self) -> bool {
        self.remaining.x.abs() >= SMOOTH_SCROLL_EPSILON
            || self.remaining.y.abs() >= SMOOTH_SCROLL_EPSILON
    }

    fn cancel(&mut self) {
        self.remaining = Vec2::ZERO;
        self.last_step_at = None;
    }

    /// Queues a wheel scroll impulse in CDP CSS-pixel coordinates (+y scrolls down).
    fn push_impulse(&mut self, delta: Vec2, anchor: (f64, f64)) {
        let was_idle = !self.is_active();
        self.anchor = anchor;
        if delta.x != 0.0 && self.remaining.x != 0.0 && delta.x.signum() != self.remaining.x.signum()
        {
            self.remaining.x = 0.0;
        }
        if delta.y != 0.0 && self.remaining.y != 0.0 && delta.y.signum() != self.remaining.y.signum()
        {
            self.remaining.y = 0.0;
        }
        self.remaining.x =
            (self.remaining.x + delta.x).clamp(-SMOOTH_SCROLL_MAX_QUEUE, SMOOTH_SCROLL_MAX_QUEUE);
        self.remaining.y =
            (self.remaining.y + delta.y).clamp(-SMOOTH_SCROLL_MAX_QUEUE, SMOOTH_SCROLL_MAX_QUEUE);
        if was_idle {
            self.last_step_at = None;
        }
    }

    /// Advances the smooth scroll animation by elapsed time `dt` and returns
    /// `Some((anchor, step))` to dispatch to Chromium.
    fn step(&mut self, now: Instant) -> Option<((f64, f64), Vec2)> {
        if !self.is_active() {
            self.cancel();
            return None;
        }
        let dt = self
            .last_step_at
            .map(|prev| now.duration_since(prev).as_secs_f32().clamp(0.004, 0.05))
            .unwrap_or(1.0 / 60.0);
        let factor = 1.0 - (-dt / SMOOTH_SCROLL_TAU_SECS).exp();
        let mut step = self.remaining * factor;
        for axis in 0..2 {
            if (self.remaining[axis] - step[axis]).abs() < SMOOTH_SCROLL_EPSILON {
                step[axis] = self.remaining[axis];
                self.remaining[axis] = 0.0;
            } else {
                self.remaining[axis] -= step[axis];
            }
        }
        self.last_step_at = Some(now);
        if !self.is_active() {
            self.remaining = Vec2::ZERO;
            self.last_step_at = None;
        }
        Some((self.anchor, step))
    }
}

fn dispatch_wheel_slice(client: &BrowserClient, anchor: (f64, f64), step: Vec2) {
    client.send(
        "Input.dispatchMouseEvent",
        serde_json::json!({
            "type": "mouseWheel",
            "x": anchor.0,
            "y": anchor.1,
            "deltaX": step.x,
            "deltaY": step.y
        }),
    );
}

/// Dedicated 60 Hz background smooth-scroll loop locked to Chromium's compositor cadence.
/// Sleeps at 0% CPU when idle and wakes immediately on wheel impulses.
async fn run_smooth_scroll_loop(mut rx: tokio::sync::mpsc::UnboundedReceiver<ScrollCommand>) {
    let mut state = SmoothScrollState::default();
    let mut active_client: Option<BrowserClient> = None;
    let mut active_target: Option<String> = None;
    let mut ticker = tokio::time::interval(SMOOTH_SCROLL_TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        if !state.is_active() {
            match rx.recv().await {
                Some(ScrollCommand::Impulse {
                    client,
                    target_id,
                    delta,
                    anchor,
                }) => {
                    if active_target.as_deref() != Some(target_id.as_str()) {
                        state.cancel();
                        active_target = Some(target_id);
                    }
                    active_client = Some(client);
                    state.push_impulse(delta, anchor);
                    if let (Some(c), Some((pos, step))) =
                        (&active_client, state.step(Instant::now()))
                    {
                        dispatch_wheel_slice(c, pos, step);
                    }
                    ticker.reset();
                }
                Some(ScrollCommand::Cancel) => {
                    state.cancel();
                }
                None => break,
            }
            continue;
        }

        tokio::select! {
            biased;
            cmd = rx.recv() => {
                match cmd {
                    Some(ScrollCommand::Impulse { client, target_id, delta, anchor }) => {
                        if active_target.as_deref() != Some(target_id.as_str()) {
                            state.cancel();
                            active_target = Some(target_id);
                        }
                        active_client = Some(client);
                        let was_idle = !state.is_active();
                        state.push_impulse(delta, anchor);
                        if was_idle
                            && let (Some(c), Some((pos, step))) = (&active_client, state.step(Instant::now()))
                        {
                            dispatch_wheel_slice(c, pos, step);
                            ticker.reset();
                        }
                    }
                    Some(ScrollCommand::Cancel) => {
                        state.cancel();
                    }
                    None => break,
                }
            }
            _ = ticker.tick() => {
                if let (Some(c), Some((pos, step))) = (&active_client, state.step(Instant::now())) {
                    dispatch_wheel_slice(c, pos, step);
                }
            }
        }
    }
}

fn sample_page_edge_color(image: &egui::ColorImage) -> Option<Color32> {
    let [w, h] = image.size;
    if w < 4 || h < 4 {
        return None;
    }
    // Sample near the left-of-scrollbar right edge (avoiding scrollbar thumb pixels)
    // at 3 vertical positions and pick the middle luminance pixel.
    let x = w.saturating_sub(28).min(w - 1);
    let mut samples = [
        image.pixels[(h / 4) * w + x],
        image.pixels[(h / 2) * w + x],
        image.pixels[((h * 3) / 4) * w + x],
    ];
    samples.sort_by_key(|c| c.r() as u16 + c.g() as u16 + c.b() as u16);
    Some(samples[1])
}

/// Linear-light luminance of one sRGB color, using a lookup table so the
/// per-frame page contrast probe stays cheap.
fn relative_luminance(color: Color32) -> f32 {
    static LINEAR: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    let table = LINEAR.get_or_init(|| {
        let mut values = [0.0_f32; 256];
        for (index, value) in values.iter_mut().enumerate() {
            let s = index as f32 / 255.0;
            *value = if s <= 0.04045 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            };
        }
        values
    });
    0.2126 * table[color.r() as usize]
        + 0.7152 * table[color.g() as usize]
        + 0.0722 * table[color.b() as usize]
}

/// Picks the ink (dark or light) with the stronger contrast against a backdrop.
fn contrast_ink_for_luminance(luma: f32) -> Color32 {
    let (r, g, b) = if luma > CONTRAST_INK_SWITCH_LUMA {
        HEADER_INK_DARK
    } else {
        HEADER_INK_LIGHT
    };
    Color32::from_rgb(r, g, b)
}

/// A coarse luminance map of the active page frame. The top-right window
/// controls probe it so their ink stays opposite to the page pixels behind them.
#[derive(Clone)]
struct PageContrastGrid {
    cols: usize,
    rows: usize,
    luma: Vec<f32>,
}

impl PageContrastGrid {
    fn from_image(image: &egui::ColorImage) -> Option<Self> {
        let [width, height] = image.size;
        if width < 8 || height < 8 {
            return None;
        }
        let cols = CONTRAST_GRID_COLUMNS.min(width);
        let rows = CONTRAST_GRID_ROWS.min(height);
        let mut luma = vec![0.0_f32; cols * rows];
        const SUB: usize = 3;
        for row in 0..rows {
            let y0 = row * height / rows;
            let y1 = ((row + 1) * height / rows).max(y0 + 1).min(height);
            for col in 0..cols {
                let x0 = col * width / cols;
                let x1 = ((col + 1) * width / cols).max(x0 + 1).min(width);
                let mut sum = 0.0_f32;
                let mut samples = 0.0_f32;
                for sy in 0..SUB {
                    let y = (y0 + (2 * sy + 1) * (y1 - y0) / (2 * SUB)).min(height - 1);
                    for sx in 0..SUB {
                        let x = (x0 + (2 * sx + 1) * (x1 - x0) / (2 * SUB)).min(width - 1);
                        sum += relative_luminance(image.pixels[y * width + x]);
                        samples += 1.0;
                    }
                }
                luma[row * cols + col] = sum / samples;
            }
        }
        Some(Self { cols, rows, luma })
    }

    /// Average linear luminance of the frame pixels painted behind `probe`
    /// (a screen-space rect) when the frame is drawn in `panel`.
    fn sample_rect(&self, probe: Rect, panel: Rect, logical: Option<Vec2>) -> Option<f32> {
        let (dest, uv) = page_texture_draw_bounds(panel, logical);
        if !dest.is_positive() {
            return None;
        }
        let hit = probe.intersect(dest);
        if !hit.is_positive() {
            return None;
        }
        let u0 = ((hit.left() - dest.left()) / dest.width()).clamp(0.0, 1.0) * uv.max.x;
        let u1 = ((hit.right() - dest.left()) / dest.width()).clamp(0.0, 1.0) * uv.max.x;
        let v0 = ((hit.top() - dest.top()) / dest.height()).clamp(0.0, 1.0) * uv.max.y;
        let v1 = ((hit.bottom() - dest.top()) / dest.height()).clamp(0.0, 1.0) * uv.max.y;
        let max_col = self.cols.saturating_sub(1);
        let max_row = self.rows.saturating_sub(1);
        let col0 = ((u0 * self.cols as f32).floor() as usize).min(max_col);
        let col1 = (((u1 * self.cols as f32).ceil() as usize).saturating_sub(1))
            .clamp(col0, max_col);
        let row0 = ((v0 * self.rows as f32).floor() as usize).min(max_row);
        let row1 = (((v1 * self.rows as f32).ceil() as usize).saturating_sub(1))
            .clamp(row0, max_row);
        let mut sum = 0.0_f32;
        let mut count = 0.0_f32;
        for row in row0..=row1 {
            for col in col0..=col1 {
                sum += self.luma[row * self.cols + col];
                count += 1.0;
            }
        }
        (count > 0.0).then(|| sum / count)
    }
}

/// Layout of the top-right window controls as they unfold from the browser edge.
#[derive(Clone, Copy)]
struct HeaderClusterLayout {
    progress: f32,
    chevron_center: Pos2,
    chevron_alpha: f32,
    close_center: Pos2,
    toggle_center: Pos2,
    buttons_alpha: f32,
    /// Final expanded toggle rect; sidebar header content clips before it.
    reserved_toggle_rect: Rect,
    /// Pointer region that keeps the cluster open.
    hover_rect: Rect,
}

impl HeaderClusterLayout {
    fn new(screen: Rect, progress: f32) -> Self {
        let progress = progress.clamp(0.0, 1.0);
        let center_y = HEADER_CENTER_Y;
        let mix = |from: f32, to: f32| from + (to - from) * progress;
        let collapsed_x =
            screen.right() - MAIN_PANEL_GAP - HEADER_CLUSTER_COLLAPSED_WIDTH * 0.5;
        let close_final_x = screen.right() - HEADER_CLOSE_CENTER_INSET;
        let toggle_final_x = close_final_x - HEADER_TOGGLE_SPACING;
        let close_center = Pos2::new(mix(collapsed_x, close_final_x), center_y);
        let toggle_center = Pos2::new(mix(collapsed_x, toggle_final_x), center_y);
        // Fade the buttons in only as they separate, so their glyphs never
        // overlap each other while the cluster unfolds.
        let appear = ((progress - 0.2) / 0.5).clamp(0.0, 1.0);
        let buttons_alpha = appear * appear * (3.0 - 2.0 * appear);
        let vanish = (progress / 0.45).clamp(0.0, 1.0);
        let chevron_alpha = 1.0 - vanish * vanish * (3.0 - 2.0 * vanish);
        let hit_width = mix(
            HEADER_REVEAL_HIT_WIDTH_COLLAPSED,
            HEADER_REVEAL_HIT_WIDTH_EXPANDED,
        );
        let hover_rect = Rect::from_min_max(
            Pos2::new(
                screen.right() - hit_width,
                center_y - HEADER_REVEAL_HIT_HALF_HEIGHT,
            ),
            Pos2::new(
                screen.right(),
                center_y + HEADER_REVEAL_HIT_HALF_HEIGHT,
            ),
        );
        let reserved_toggle_rect =
            Rect::from_center_size(Pos2::new(toggle_final_x, center_y), Vec2::splat(HEADER_CONTROL_SIZE));
        Self {
            progress,
            chevron_center: Pos2::new(collapsed_x, center_y),
            chevron_alpha,
            close_center,
            toggle_center,
            buttons_alpha,
            reserved_toggle_rect,
            hover_rect,
        }
    }
}

/// Expanding click ring in the control's own contrasting ink.
fn paint_ink_pulse(
    painter: &egui::Painter,
    rect: Rect,
    rounding: CornerRadius,
    ink: Color32,
    pulse: f32,
    alpha: f32,
) {
    if pulse <= 0.001 {
        return;
    }
    let fade = pulse * pulse;
    let expand = 1.0 + 3.0 * (1.0 - pulse);
    let expanded = rect.expand(expand);
    painter.rect_stroke(
        expanded,
        CornerRadius::same(rounding.nw.saturating_add((expand * 0.5).round() as u8)),
        Stroke::new(
            1.2_f32,
            fade_color(theme::rgba_mix(ink, (72.0 * fade) as u8), alpha),
        ),
        StrokeKind::Inside,
    );
}

#[derive(Clone)]
struct ViewportResizeTarget {
    client: BrowserClient,
    target_id: String,
    window_id: Option<i64>,
    chrome_inset: (u32, u32),
    panel_w: u32,
    panel_h: u32,
    css_w: u32,
    css_h: u32,
    eff_dsf: f64,
    screen_w: u32,
    screen_h: u32,
    panel_size: Vec2,
    effective_zoom: f32,
    ctx: egui::Context,
}

/// Single in-flight coalescing resize loop: always applies only the newest target
/// size so dragging the window or toggling the sidebar never builds a Chromium backlog.
async fn run_viewport_resize_loop(
    mut rx: tokio::sync::watch::Receiver<Option<ViewportResizeTarget>>,
    decoded_frame_tx: tokio::sync::mpsc::UnboundedSender<(String, egui::ColorImage, Option<Vec2>)>,
    latest_frame_logical: Arc<std::sync::Mutex<Option<(String, Vec2)>>>,
) {
    loop {
        if rx.changed().await.is_err() {
            break;
        }
        let Some(target) = rx.borrow_and_update().clone() else {
            continue;
        };
        if let Some(win_id) = target.window_id {
            let _ = target
                .client
                .request(
                    "Browser.setWindowBounds",
                    serde_json::json!({
                        "windowId": win_id,
                        "bounds": {
                            "width": target.panel_w + target.chrome_inset.0,
                            "height": target.panel_h + target.chrome_inset.1,
                            "windowState": "normal"
                        }
                    }),
                )
                .await;
        }
        let _ = target
            .client
            .request(
                "Emulation.setDeviceMetricsOverride",
                serde_json::json!({
                    "width": target.css_w,
                    "height": target.css_h,
                    "deviceScaleFactor": target.eff_dsf,
                    "mobile": false,
                    "screenWidth": target.screen_w,
                    "screenHeight": target.screen_h
                }),
            )
            .await;

        // If the user is actively dragging the window, pace updates to ~30Hz so
        // Chromium's compositor finishes each surface resize instead of piling up a backlog.
        if rx.has_changed().unwrap_or(false) {
            tokio::time::sleep(Duration::from_millis(33)).await;
            continue;
        }

        // Wait briefly for Chromium's screencast to emit the resized frame; if it
        // skips emitting (a known headless quirk), grab one fresh surface capture.
        tokio::select! {
            changed = rx.changed() => {
                if changed.is_err() {
                    break;
                }
                continue;
            }
            _ = tokio::time::sleep(Duration::from_millis(55)) => {}
        }
        let already_matched = latest_frame_logical
            .lock()
            .ok()
            .and_then(|g| g.clone())
            .is_some_and(|(tid, sz)| {
                tid == target.target_id
                    && (sz.x - target.panel_size.x).abs() <= 3.0
                    && (sz.y - target.panel_size.y).abs() <= 3.0
            });
        if already_matched || rx.has_changed().unwrap_or(false) {
            continue;
        }
        if let Some(bytes) = target.client.capture_frame().await {
            let decoded = tokio::task::spawn_blocking(move || decode_frame(&bytes))
                .await
                .ok()
                .flatten();
            if let Some(image) = decoded {
                let css_logical = Vec2::new(
                    target.panel_size.x / target.effective_zoom.max(0.25),
                    target.panel_size.y / target.effective_zoom.max(0.25),
                );
                let _ = decoded_frame_tx.send((
                    target.target_id.clone(),
                    image,
                    Some(css_logical),
                ));
                target.ctx.request_repaint();
            }
        }
    }
}

/// Computes the destination rect and normalized UV rect for painting a streamed
/// page texture inside `panel_rect` without letterboxing or aspect stretching.
fn page_texture_draw_bounds(
    panel_rect: Rect,
    frame_logical: Option<Vec2>,
) -> (Rect, Rect) {
    let Some(logical) = frame_logical.filter(|s| s.x > 1.0 && s.y > 1.0) else {
        return (
            panel_rect,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
        );
    };
    // Within 2 px of the panel, fill exact bounds for crisp edge-to-edge alignment.
    if (logical.x - panel_rect.width()).abs() <= 2.0
        && (logical.y - panel_rect.height()).abs() <= 2.0
    {
        return (
            panel_rect,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
        );
    }
    let draw_w = panel_rect.width().min(logical.x);
    let draw_h = panel_rect.height().min(logical.y);
    let dest = Rect::from_min_size(panel_rect.min, Vec2::new(draw_w, draw_h));
    let uv = Rect::from_min_max(
        Pos2::new(0.0, 0.0),
        Pos2::new((draw_w / logical.x).clamp(0.0, 1.0), (draw_h / logical.y).clamp(0.0, 1.0)),
    );
    (dest, uv)
}

struct TabCloseHold {
    tab_id: u64,
    started_at: Instant,
    triggered: bool,
}

struct TabDragState {
    tab_id: u64,
    started_at: Instant,
    grab_offset: Vec2,
    cursor_rx: std::sync::mpsc::Receiver<Option<Pos2>>,
    cursor_stop: Arc<AtomicBool>,
    global_pointer: Option<Pos2>,
    outside_sidebar: bool,
    last_ghost_center_y: f32,
    folder_drop_target: Option<u64>,
}

struct FolderEditorState {
    folder_id: Option<u64>,
    name: String,
    move_tab_id: Option<u64>,
    focus_requested: bool,
}

#[derive(Clone, Copy)]
struct FolderMenuState {
    folder_id: u64,
    pos: Pos2,
    last_pointer: Option<Pos2>,
}

struct HandoffResult {
    tab_id: u64,
    result: std::result::Result<(), String>,
}

#[derive(Clone, Copy)]
struct TabContextMenuState {
    tab_id: u64,
    pos: Pos2,
    selected: Option<usize>,
    last_pointer: Option<Pos2>,
}

fn step_menu_selection(current: Option<usize>, enabled: &[bool], delta: i32) -> Option<usize> {
    let len = enabled.len();
    if len == 0 || !enabled.iter().any(|&ok| ok) {
        return None;
    }
    let step = if delta >= 0 { 1_isize } else { -1_isize };
    let mut idx = match current {
        Some(i) if i < len => (i as isize + step).rem_euclid(len as isize) as usize,
        _ => {
            if step > 0 {
                0
            } else {
                len - 1
            }
        }
    };
    for _ in 0..len {
        if enabled[idx] {
            return Some(idx);
        }
        idx = (idx as isize + step).rem_euclid(len as isize) as usize;
    }
    None
}

fn first_enabled_menu_item(enabled: &[bool]) -> Option<usize> {
    enabled.iter().position(|&ok| ok)
}

fn last_enabled_menu_item(enabled: &[bool]) -> Option<usize> {
    enabled.iter().rposition(|&ok| ok)
}

struct ClosedTabRecord {
    url: String,
}

#[derive(Clone)]
enum TabMenuAction {
    NewTabRight(u64),
    Duplicate(u64),
    Detach(u64),
    TogglePin(u64),
    Reload(u64),
    Print(u64),
    ToggleFullscreen,
    ToggleMute(u64),
    ToggleSiteMute(String),
    Close(u64),
    CloseOthers(u64),
    CloseRight(u64),
    NewFolderWithTab(u64),
    MoveToFolder { tab_id: u64, folder_id: u64 },
    RemoveFromFolder(u64),
    ReopenClosed,
    ReopenLastSession,
}

enum SidebarListRow {
    Folder {
        id: u64,
        name: String,
        collapsed: bool,
        count: usize,
    },
    Tab {
        index: usize,
    },
}

enum TabMenuEntry {
    Item {
        label: String,
        action: TabMenuAction,
        shortcut: Option<String>,
        enabled: bool,
    },
    Separator,
}

fn tab_matches_search_fields(title: &str, url: &str, query: &str) -> bool {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return true;
    }
    title.to_ascii_lowercase().contains(&needle) || url.to_ascii_lowercase().contains(&needle)
}

fn tab_matches_search(tab: &BrowserTabUi, query: &str) -> bool {
    let title = tab_display_title(tab);
    let url = if !tab.address.is_empty() {
        tab.address.as_str()
    } else {
        tab.observed_url.as_str()
    };
    tab_matches_search_fields(&title, url, query)
}

fn tab_display_title(tab: &BrowserTabUi) -> String {
    let snapshot = tab
        .page
        .snapshot
        .try_read()
        .ok()
        .map(|value| value.clone())
        .unwrap_or_default();
    if tab.is_home && snapshot.url == "about:blank" {
        "New tab".to_owned()
    } else if !snapshot.title.is_empty() {
        snapshot.title.clone()
    } else if snapshot.loading {
        "Loading…".to_owned()
    } else {
        compact_address(&snapshot.url)
    }
}

struct StatusToast {
    message: String,
    expires_at: Instant,
}

#[derive(Clone, Debug)]
struct PendingDownloadPrompt {
    guid: String,
    origin: String,
    url: String,
    filename: String,
    received_bytes: u64,
    total_bytes: u64,
    completed_in_staging: bool,
}

struct DownloadSaveAsResult {
    guid: String,
    dest: Option<PathBuf>,
}

#[derive(Default)]
struct FindBarState {
    open: bool,
    query: String,
    last_sent_query: String,
    last_tab_id: Option<u64>,
    counts: FindMatchCount,
    focus_requested: bool,
    seq: u64,
}

struct FindResultMsg {
    tab_id: u64,
    seq: u64,
    counts: FindMatchCount,
}

struct AddressSuggestionsState {
    open: bool,
    anchor: Option<Rect>,
    query: String,
    selected: Option<usize>,
    remote_query: String,
    remote_items: Vec<String>,
    pending_fetch_query: Option<String>,
    last_typed_at: Instant,
    dismissed_query: Option<String>,
    last_pointer: Option<Pos2>,
    http: reqwest::Client,
    tx: tokio::sync::mpsc::UnboundedSender<(String, Vec<String>)>,
    rx: tokio::sync::mpsc::UnboundedReceiver<(String, Vec<String>)>,
}

impl AddressSuggestionsState {
    fn new() -> Self {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        Self {
            open: false,
            anchor: None,
            query: String::new(),
            selected: None,
            remote_query: String::new(),
            remote_items: Vec::new(),
            pending_fetch_query: None,
            last_typed_at: Instant::now(),
            dismissed_query: None,
            last_pointer: None,
            http: reqwest::Client::new(),
            tx,
            rx,
        }
    }

    fn close(&mut self) {
        self.open = false;
        self.selected = None;
    }
}

struct BrowserTabUi {
    tab_id: u64,
    page: BrowserTab,
    texture: Option<egui::TextureHandle>,
    texture_logical_size: Option<Vec2>,
    page_edge_color: Option<Color32>,
    contrast_grid: Option<PageContrastGrid>,
    address: String,
    address_input: String,
    home_query: String,
    is_home: bool,
    pinned: bool,
    folder_id: Option<u64>,
    user_muted: bool,
    is_closing: bool,
    closing_started_at: Option<Instant>,
    close_confirmed: bool,
    pointer_inside_page: bool,
    mouse_down_on_page: bool,
    last_mouse_sent: Option<(i32, i32, bool)>,
    last_viewport: [u32; 4],
    zoom: f32,
    effective_zoom: f32,
    observed_url: String,
    observed_title: String,
    observed_loading: bool,
    visited_urls: Vec<String>,
    created_cookies: HashSet<CookieKey>,
    last_history_id: Option<u64>,
    appeared_at: Option<Instant>,
    initial_frame_requested: bool,
}

impl BrowserTabUi {
    fn new(tab_id: u64, page: BrowserTab) -> Self {
        let (initial_url, initial_title) = page
            .snapshot
            .try_read()
            .map(|snapshot| (snapshot.url.clone(), snapshot.title.clone()))
            .unwrap_or_else(|_| ("about:blank".into(), String::new()));
        let is_home = initial_url == "about:blank";
        Self {
            tab_id,
            page,
            texture: None,
            texture_logical_size: None,
            page_edge_color: None,
            contrast_grid: None,
            address: if is_home {
                String::new()
            } else {
                initial_url.clone()
            },
            address_input: compact_address(&initial_url),
            home_query: String::new(),
            is_home,
            pinned: false,
            folder_id: None,
            user_muted: false,
            is_closing: false,
            closing_started_at: None,
            close_confirmed: false,
            pointer_inside_page: false,
            mouse_down_on_page: false,
            last_mouse_sent: None,
            last_viewport: [0, 0, 0, 0],
            zoom: 1.0,
            effective_zoom: 1.0,
            observed_url: initial_url,
            observed_title: initial_title,
            observed_loading: false,
            visited_urls: Vec::new(),
            created_cookies: HashSet::new(),
            last_history_id: None,
            appeared_at: None,
            initial_frame_requested: false,
        }
    }

    fn record_visited_url(&mut self, url: &str) {
        if (url.starts_with("http://") || url.starts_with("https://"))
            && !self.visited_urls.iter().any(|existing| existing == url)
        {
            self.visited_urls.push(url.to_owned());
        }
    }
}

enum TabCreationPurpose {
    NewTab {
        tab_id: u64,
        navigate_to: Option<String>,
        activate: bool,
        insert_at: Option<usize>,
        pinned: bool,
        folder_id: Option<u64>,
    },
    ReplaceLast {
        old_target_id: String,
        tab_id: u64,
    },
    ReplaceDetached {
        old_tab_id: u64,
        tab_id: u64,
    },
}

enum TabMessage {
    Created {
        purpose: TabCreationPurpose,
        result: std::result::Result<BrowserTab, String>,
    },
    Adopted {
        tab_id: u64,
        drop_y: Option<f32>,
        result: std::result::Result<BrowserTab, String>,
        respond: std::sync::mpsc::Sender<multiwindow::IpcResponse>,
    },
    Closed {
        target_id: String,
        result: std::result::Result<(), String>,
    },
    TabCookiesCaptured {
        tab_id: u64,
        cookies: Vec<CookieInfo>,
    },
    AllCookiesLoaded(Vec<CookieInfo>),
}

struct CrowBrowser {
    runtime: Arc<Runtime>,
    host: Arc<BrowserHost>,
    vault: Arc<Vault>,
    storage_error: Option<String>,
    tabs: Vec<BrowserTabUi>,
    active_tab: usize,
    active_page: Arc<RwLock<ActivePage>>,
    tab_message_tx: tokio::sync::mpsc::UnboundedSender<TabMessage>,
    tab_message_rx: tokio::sync::mpsc::UnboundedReceiver<TabMessage>,
    download_rx: tokio::sync::mpsc::UnboundedReceiver<DownloadEvent>,
    permission_rx: tokio::sync::mpsc::UnboundedReceiver<PermissionPromptEvent>,
    pending_permission_prompts: Vec<PermissionPromptEvent>,
    pending_download_prompts: Vec<PendingDownloadPrompt>,
    approved_downloads: HashMap<String, PathBuf>,
    save_as_tx: tokio::sync::mpsc::UnboundedSender<DownloadSaveAsResult>,
    save_as_rx: tokio::sync::mpsc::UnboundedReceiver<DownloadSaveAsResult>,
    site_permissions: HashMap<String, HashMap<SitePermission, PermissionDecision>>,
    replacement_pending: bool,
    screencast_target: Option<String>,
    decoded_frame_tx: tokio::sync::mpsc::UnboundedSender<(String, egui::ColorImage, Option<Vec2>)>,
    decoded_frame_rx: tokio::sync::mpsc::UnboundedReceiver<(String, egui::ColorImage, Option<Vec2>)>,
    frame_decode_task: Option<tokio::task::JoinHandle<()>>,
    scroll_tx: tokio::sync::mpsc::UnboundedSender<ScrollCommand>,
    resize_tx: tokio::sync::watch::Sender<Option<ViewportResizeTarget>>,
    latest_frame_logical: Arc<std::sync::Mutex<Option<(String, Vec2)>>>,
    selected_engine: Arc<RwLock<SearchEngine>>,
    focus_address_requested: bool,
    applied_theme: Option<ThemeMode>,
    logo: Option<egui::TextureHandle>,
    engine_logos: [Option<egui::TextureHandle>; 3],
    engine_menu: Option<EngineMenuAnchor>,

    // Persistent settings & data (AES-256-GCM encrypted with OS keyring key).
    settings: AppSettings,
    history: Vec<HistoryEntry>,
    bookmarks: Vec<Bookmark>,
    downloads: Vec<DownloadRecord>,
    site_zooms: HashMap<String, f32>,
    muted_sites: HashSet<String>,
    next_tab_id: u64,
    next_history_id: u64,
    next_bookmark_id: u64,
    last_saved_state: Instant,
    state_dirty: bool,
    history_dirty: bool,
    bookmarks_dirty: bool,
    downloads_dirty: bool,

    // Page zoom popover state.
    zoom_popover: Option<Rect>,

    // Tab search state.
    tab_search_open: bool,
    tab_search_query: String,
    tab_search_focus_requested: bool,
    tab_search_selected: Option<usize>,

    // Tab folders.
    tab_folders: Vec<TabFolder>,
    next_folder_id: u64,
    folder_editor: Option<FolderEditorState>,
    folder_menu: Option<FolderMenuState>,

    // Crash recovery & reopen last session state.
    crash_restore_prompt: Option<(Vec<SavedTab>, Vec<TabFolder>, usize)>,
    last_session_tabs: Vec<SavedTab>,
    last_session_folders: Vec<TabFolder>,
    last_session_active_tab: usize,
    mark_clean_exit: bool,

    // Print & full-screen state.
    is_fullscreen: bool,
    fullscreen_entered_at: Option<Instant>,
    print_toast_tx: tokio::sync::mpsc::UnboundedSender<String>,
    print_toast_rx: tokio::sync::mpsc::UnboundedReceiver<String>,

    // Update check state.
    update_status: update_check::UpdateCheckStatus,
    update_tx: tokio::sync::mpsc::UnboundedSender<update_check::UpdateCheckStatus>,
    update_rx: tokio::sync::mpsc::UnboundedReceiver<update_check::UpdateCheckStatus>,
    dismissed_update_version: Option<String>,

    // Safe per-host website favicon cache.
    favicons: HashMap<String, egui::TextureHandle>,
    favicons_in_flight: HashSet<String>,
    favicon_http: reqwest::Client,
    favicon_tx: tokio::sync::mpsc::UnboundedSender<(String, Option<egui::ColorImage>)>,
    favicon_rx: tokio::sync::mpsc::UnboundedReceiver<(String, Option<egui::ColorImage>)>,

    // Bookmarks UI state.
    bookmark_editor: Option<BookmarkEditorState>,
    bookmarks_page: BookmarksPageState,
    last_address_star_rect: Option<Rect>,

    // Find in page state.
    find_bar: FindBarState,
    find_tx: tokio::sync::mpsc::UnboundedSender<FindResultMsg>,
    find_rx: tokio::sync::mpsc::UnboundedReceiver<FindResultMsg>,

    // Address bar suggestions state.
    suggestions: AddressSuggestionsState,

    // Downloads popover panel state.
    downloads_panel_open: bool,
    downloads_anchor: Option<Rect>,
    downloads_unseen_complete: bool,

    // Settings inner modal state.
    settings_open: bool,
    settings_section: Option<SettingsSection>,
    keybind_capture: Option<KeybindAction>,
    keybind_error: Option<String>,
    history_filter: String,
    new_engine_name: String,
    new_engine_url: String,
    new_engine_error: Option<String>,
    cookies: Vec<CookieInfo>,
    cookies_loading: bool,
    backdrop_blur: SharedBackdropBlur,

    // Tab drag/reorder, hold-to-clear, and confirmation state.
    tab_drag: Option<TabDragState>,
    tab_row_anim: HashMap<u64, f32>,
    tab_close_hold: Option<TabCloseHold>,
    tab_menu: Option<TabContextMenuState>,
    closed_tabs: Vec<ClosedTabRecord>,
    toast: Option<StatusToast>,
    pending_clear: Option<ClearRequest>,

    // Shared-Chromium multi-window coordination.
    is_primary: bool,
    is_private: bool,
    local_port: u16,
    local_token: String,
    ipc_rx: tokio::sync::mpsc::UnboundedReceiver<multiwindow::IpcIncoming>,
    handoff_tx: tokio::sync::mpsc::UnboundedSender<HandoffResult>,
    handoff_rx: tokio::sync::mpsc::UnboundedReceiver<HandoffResult>,
    handoff_in_flight: Option<u64>,
    detaching_tab_id: Option<u64>,
    adopt_in_flight: usize,
    spawned_children: Vec<std::process::Child>,
    external_drop_hover: bool,
    external_drop_local_y: Option<f32>,
    hovering_peer_sidebar: bool,
    last_tab_row_centers: Vec<f32>,
    transferred_out_targets: HashSet<String>,
    close_window_requested: bool,
    window_origin: Option<Pos2>,
    window_visible: bool,
    last_registry_write: Instant,
    last_external_poll: Instant,
    last_drag_write: Instant,
    drag_session_written: bool,
    drag_global_pointer: Option<Pos2>,
    own_sidebar_hit_local: Option<Rect>,
    last_sidebar_progress: f32,
    header_cluster_progress: f32,
    header_controls_armed: bool,
    request_window_focus: bool,
    last_child_reap: Instant,
    drag_watcher_stop: Option<Arc<AtomicBool>>,
    external_drag_signal: Arc<AtomicBool>,
    geometry_fast_signal: Arc<AtomicBool>,
    geometry_latest: Arc<std::sync::Mutex<Option<multiwindow::WindowGeometry>>>,
    geometry_poller_stop: Option<Arc<AtomicBool>>,
}

impl CrowBrowser {
    #[allow(clippy::too_many_arguments)]
    fn new(
        runtime: Arc<Runtime>,
        host: Arc<BrowserHost>,
        vault: Arc<Vault>,
        initial_tab: BrowserTab,
        download_rx: tokio::sync::mpsc::UnboundedReceiver<DownloadEvent>,
        permission_rx: tokio::sync::mpsc::UnboundedReceiver<PermissionPromptEvent>,
        active_page: Arc<RwLock<ActivePage>>,
        selected_engine: Arc<RwLock<SearchEngine>>,
        loaded_state: PersistedState,
        loaded_history: Vec<HistoryEntry>,
        loaded_bookmarks: Vec<Bookmark>,
        loaded_downloads: Vec<DownloadRecord>,
        storage_error: Option<String>,
        is_primary: bool,
        is_private: bool,
        local_port: u16,
        local_token: String,
        ipc_rx: tokio::sync::mpsc::UnboundedReceiver<multiwindow::IpcIncoming>,
    ) -> Self {
        let (tab_message_tx, tab_message_rx) = tokio::sync::mpsc::unbounded_channel();
        let (decoded_frame_tx, decoded_frame_rx) = tokio::sync::mpsc::unbounded_channel();
        let (handoff_tx, handoff_rx) = tokio::sync::mpsc::unbounded_channel();
        let (find_tx, find_rx) = tokio::sync::mpsc::unbounded_channel();
        let (print_toast_tx, print_toast_rx) = tokio::sync::mpsc::unbounded_channel();
        let (update_tx, update_rx) = tokio::sync::mpsc::unbounded_channel();
        let (save_as_tx, save_as_rx) = tokio::sync::mpsc::unbounded_channel();
        let (favicon_tx, favicon_rx) = tokio::sync::mpsc::unbounded_channel();
        let (scroll_tx, scroll_rx) = tokio::sync::mpsc::unbounded_channel();
        runtime.spawn(run_smooth_scroll_loop(scroll_rx));
        let (resize_tx, resize_rx) = tokio::sync::watch::channel(None);
        let latest_frame_logical = Arc::new(std::sync::Mutex::new(None));
        runtime.spawn(run_viewport_resize_loop(
            resize_rx,
            decoded_frame_tx.clone(),
            latest_frame_logical.clone(),
        ));

        let restore_plan = if is_primary && !is_private {
            plan_startup_restore(&loaded_state)
        } else {
            StartupRestorePlan::Fresh
        };
        let (
            auto_tabs,
            auto_active,
            auto_folders,
            crash_restore_prompt,
            last_session_tabs,
            last_session_folders,
            last_session_active_tab,
        ) = match restore_plan {
            StartupRestorePlan::AutoRestore {
                tabs,
                folders,
                active_tab,
            } => {
                let (last_tabs, last_folders) =
                    if has_restorable_tabs(&loaded_state.last_session_tabs) {
                        (
                            loaded_state.last_session_tabs.clone(),
                            loaded_state.last_session_folders.clone(),
                        )
                    } else {
                        (tabs.clone(), folders.clone())
                    };
                (
                    tabs.clone(),
                    active_tab,
                    folders,
                    None,
                    last_tabs,
                    last_folders,
                    loaded_state.last_session_active_tab,
                )
            }
            StartupRestorePlan::CrashPrompt {
                tabs,
                folders,
                active_tab,
            } => (
                Vec::new(),
                0,
                Vec::new(),
                Some((tabs.clone(), folders.clone(), active_tab)),
                tabs,
                folders,
                active_tab,
            ),
            StartupRestorePlan::StartFreshWithOption {
                last_tabs,
                last_folders,
                last_active,
            } => (
                Vec::new(),
                0,
                Vec::new(),
                None,
                last_tabs,
                last_folders,
                last_active,
            ),
            StartupRestorePlan::Fresh => {
                (Vec::new(), 0, Vec::new(), None, Vec::new(), Vec::new(), 0)
            }
        };

        let mut next_tab_id = loaded_state.next_tab_id.max(1);
        let saved_tabs = auto_tabs;
        let first_saved = saved_tabs.first().cloned();
        let first_tab_id = first_saved.as_ref().map(|t| t.tab_id).unwrap_or_else(|| {
            let id = next_tab_id;
            next_tab_id += 1;
            id
        });
        next_tab_id = next_tab_id.max(first_tab_id + 1);

        let mut first_ui = BrowserTabUi::new(first_tab_id, initial_tab);
        if let Some(saved) = &first_saved {
            first_ui.pinned = saved.pinned;
            if !saved.pinned {
                first_ui.folder_id = saved
                    .folder_id
                    .filter(|id| auto_folders.iter().any(|folder| folder.id == *id));
            }
        }
        let next_folder_id = loaded_state
            .next_folder_id
            .max(auto_folders.iter().map(|folder| folder.id + 1).max().unwrap_or(1))
            .max(1);
        if let Some(saved) = &first_saved
            && saved.url != "about:blank"
            && !saved.url.is_empty()
        {
            first_ui.address = saved.url.clone();
            first_ui.address_input = compact_address(&saved.url);
            first_ui.observed_title = saved.title.clone();
            first_ui.is_home = false;
            first_ui.zoom = site_key_from_url(&saved.url)
                .and_then(|key| loaded_state.site_zooms.get(&key).copied())
                .map(clamp_zoom)
                .unwrap_or(1.0);
            if site_key_from_url(&saved.url)
                .is_some_and(|key| loaded_state.muted_sites.contains(&key))
            {
                first_ui.page.client.set_tab_muted(true);
            }
            first_ui.record_visited_url(&saved.url);
            let client = first_ui.page.client.clone();
            let url = saved.url.clone();
            runtime.spawn(async move {
                let _ = client
                    .request("Page.navigate", serde_json::json!({ "url": url }))
                    .await;
            });
        }

        let next_bookmark_id = loaded_state
            .next_bookmark_id
            .max(
                loaded_bookmarks
                    .iter()
                    .map(|bm| bm.id + 1)
                    .max()
                    .unwrap_or(1),
            )
            .max(1);
        let mut browser = Self {
            runtime,
            host,
            vault,
            storage_error,
            tabs: vec![first_ui],
            active_tab: 0,
            active_page,
            tab_message_tx,
            tab_message_rx,
            download_rx,
            permission_rx,
            pending_permission_prompts: Vec::new(),
            pending_download_prompts: Vec::new(),
            approved_downloads: HashMap::new(),
            save_as_tx,
            save_as_rx,
            site_permissions: loaded_state.site_permissions,
            replacement_pending: false,
            screencast_target: None,
            decoded_frame_tx,
            decoded_frame_rx,
            frame_decode_task: None,
            scroll_tx,
            resize_tx,
            latest_frame_logical,
            selected_engine,
            focus_address_requested: false,
            applied_theme: None,
            logo: None,
            engine_logos: [None, None, None],
            engine_menu: None,
            settings: loaded_state.settings,
            history: loaded_history,
            bookmarks: loaded_bookmarks,
            downloads: loaded_downloads,
            site_zooms: loaded_state.site_zooms,
            muted_sites: loaded_state.muted_sites,
            next_tab_id,
            next_folder_id,
            tab_folders: auto_folders,
            folder_editor: None,
            folder_menu: None,
            next_history_id: loaded_state.next_history_id.max(1),
            next_bookmark_id,
            last_saved_state: Instant::now(),
            state_dirty: false,
            history_dirty: false,
            bookmarks_dirty: false,
            downloads_dirty: false,
            zoom_popover: None,
            tab_search_open: false,
            tab_search_query: String::new(),
            tab_search_focus_requested: false,
            tab_search_selected: None,
            crash_restore_prompt,
            last_session_tabs,
            last_session_folders,
            last_session_active_tab,
            mark_clean_exit: false,
            is_fullscreen: false,
            fullscreen_entered_at: None,
            print_toast_tx,
            print_toast_rx,
            update_status: update_check::UpdateCheckStatus::Idle,
            update_tx,
            update_rx,
            dismissed_update_version: loaded_state.dismissed_update_version,
            favicons: HashMap::new(),
            favicons_in_flight: HashSet::new(),
            favicon_http: reqwest::Client::new(),
            favicon_tx,
            favicon_rx,
            bookmark_editor: None,
            bookmarks_page: BookmarksPageState::default(),
            last_address_star_rect: None,
            find_bar: FindBarState::default(),
            find_tx,
            find_rx,
            suggestions: AddressSuggestionsState::new(),
            downloads_panel_open: false,
            downloads_anchor: None,
            downloads_unseen_complete: false,
            settings_open: false,
            settings_section: None,
            keybind_capture: None,
            keybind_error: None,
            history_filter: String::new(),
            new_engine_name: String::new(),
            new_engine_url: String::new(),
            new_engine_error: None,
            cookies: Vec::new(),
            cookies_loading: false,
            backdrop_blur: backdrop_blur::new_shared_blur(),
            tab_drag: None,
            tab_row_anim: HashMap::new(),
            tab_close_hold: None,
            tab_menu: None,
            closed_tabs: Vec::new(),
            toast: None,
            pending_clear: None,
            is_primary,
            is_private,
            local_port,
            local_token,
            ipc_rx,
            handoff_tx,
            handoff_rx,
            handoff_in_flight: None,
            detaching_tab_id: None,
            adopt_in_flight: 0,
            spawned_children: Vec::new(),
            external_drop_hover: false,
            external_drop_local_y: None,
            hovering_peer_sidebar: false,
            last_tab_row_centers: Vec::new(),
            transferred_out_targets: HashSet::new(),
            close_window_requested: false,
            window_origin: None,
            window_visible: true,
            last_registry_write: Instant::now() - Duration::from_secs(2),
            last_external_poll: Instant::now() - Duration::from_secs(1),
            last_drag_write: Instant::now() - Duration::from_secs(1),
            drag_session_written: false,
            drag_global_pointer: None,
            own_sidebar_hit_local: None,
            last_sidebar_progress: 0.0,
            header_cluster_progress: 0.0,
            header_controls_armed: false,
            request_window_focus: false,
            last_child_reap: Instant::now(),
            drag_watcher_stop: None,
            external_drag_signal: Arc::new(AtomicBool::new(false)),
            geometry_fast_signal: Arc::new(AtomicBool::new(false)),
            geometry_latest: Arc::new(std::sync::Mutex::new(None)),
            geometry_poller_stop: None,
        };

        if browser.storage_error.is_some() {
            browser.show_toast_for(
                "Storage needs attention — saved data was left untouched. Open Settings → Privacy.",
                Duration::from_secs(12),
            );
        }

        // Restore any additional saved tabs from the previous session.
        if saved_tabs.len() > 1 {
            let target_active = auto_active.min(saved_tabs.len() - 1);
            for (idx, saved) in saved_tabs.into_iter().enumerate().skip(1) {
                browser.next_tab_id = browser.next_tab_id.max(saved.tab_id + 1);
                let navigate_to = (saved.url != "about:blank" && !saved.url.is_empty())
                    .then_some(saved.url);
                let folder_id = if saved.pinned {
                    None
                } else {
                    saved
                        .folder_id
                        .filter(|id| browser.tab_folders.iter().any(|folder| folder.id == *id))
                };
                browser.spawn_new_tab(TabCreationPurpose::NewTab {
                    tab_id: saved.tab_id,
                    navigate_to,
                    activate: idx == target_active,
                    insert_at: None,
                    pinned: saved.pinned,
                    folder_id,
                });
            }
        }
        // Mark session as active (`clean_exit = false`) on disk so an unexpected
        // crash triggers the session-restore prompt on the next launch.
        if browser.is_primary && !browser.is_private {
            browser.persist_state_now();
            if browser.settings.check_updates {
                browser.spawn_update_check();
            }
        }

        browser
    }

    fn alloc_tab_id(&mut self) -> u64 {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        id
    }

    fn alloc_folder_id(&mut self) -> u64 {
        let id = self.next_folder_id.max(1);
        self.next_folder_id = id + 1;
        id
    }

    fn tab_folder_id(&self, tab: &BrowserTabUi) -> Option<u64> {
        if tab.pinned {
            return None;
        }
        tab.folder_id
            .filter(|id| self.tab_folders.iter().any(|folder| folder.id == *id))
    }

    fn tab_group_key(&self, tab: &BrowserTabUi) -> (bool, Option<u64>) {
        (tab.pinned, self.tab_folder_id(tab))
    }

    fn prune_empty_folders(&mut self) {
        let used: HashSet<u64> = self
            .tabs
            .iter()
            .filter(|tab| !tab.pinned)
            .filter_map(|tab| tab.folder_id)
            .collect();
        let before = self.tab_folders.len();
        self.tab_folders.retain(|folder| used.contains(&folder.id));
        if self.tab_folders.len() != before {
            self.state_dirty = true;
        }
    }

    fn alloc_history_id(&mut self) -> u64 {
        let id = self.next_history_id;
        self.next_history_id += 1;
        id
    }

    fn alloc_bookmark_id(&mut self) -> u64 {
        let id = self.next_bookmark_id;
        self.next_bookmark_id += 1;
        id
    }

    fn bookmark_for_url(&self, url: &str) -> Option<&Bookmark> {
        self.bookmarks.iter().find(|bm| bm.url == url)
    }

    fn open_or_create_bookmark_editor(&mut self, anchor: Rect) {
        let (url, title) = {
            let tab = self.active_tab();
            let url = if !tab.address.is_empty() && tab.address != "about:blank" {
                tab.address.clone()
            } else {
                tab.observed_url.clone()
            };
            let title = if !tab.observed_title.trim().is_empty() {
                tab.observed_title.clone()
            } else {
                compact_address(&url)
            };
            (url, title)
        };
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            self.show_toast("Open a web page to bookmark it");
            return;
        }
        let bookmark = if let Some(existing) = self.bookmark_for_url(&url).cloned() {
            existing
        } else {
            let was_empty = self.bookmarks.is_empty();
            let id = self.alloc_bookmark_id();
            let bm = Bookmark {
                id,
                title,
                url,
                folder: DEFAULT_BOOKMARK_FOLDER.to_owned(),
                created_at: now_unix(),
            };
            self.bookmarks.push(bm.clone());
            self.bookmarks_dirty = true;
            if was_empty && !self.settings.bookmarks_bar_visible {
                self.settings.bookmarks_bar_visible = true;
            }
            self.state_dirty = true;
            bm
        };
        self.engine_menu = None;
        self.tab_menu = None;
        self.bookmark_editor = Some(BookmarkEditorState {
            bookmark_id: bookmark.id,
            title: bookmark.title,
            folder: bookmark.folder,
            anchor,
        });
    }

    fn apply_bookmark_actions(&mut self, actions: Vec<BookmarkAction>) {
        for action in actions {
            match action {
                BookmarkAction::OpenUrl { url, new_tab } => {
                    self.bookmarks_page.open = false;
                    self.bookmark_editor = None;
                    if new_tab {
                        self.request_new_tab_with_url(url);
                    } else {
                        self.navigate(&url);
                    }
                }
                BookmarkAction::OpenPage { folder } => {
                    self.bookmark_editor = None;
                    self.engine_menu = None;
                    self.tab_menu = None;
                    self.bookmarks_page.open = true;
                    self.bookmarks_page.selected_folder = folder;
                    self.bookmarks_page.add_error = None;
                }
                BookmarkAction::ClosePage => {
                    self.bookmarks_page.open = false;
                }
                BookmarkAction::ToggleBar => {
                    self.settings.bookmarks_bar_visible = !self.settings.bookmarks_bar_visible;
                    self.state_dirty = true;
                }
                BookmarkAction::SelectFolder(folder) => {
                    self.bookmarks_page.selected_folder = folder;
                }
                BookmarkAction::SaveEdit { id, title, folder } => {
                    if let Some(bm) = self.bookmarks.iter_mut().find(|bm| bm.id == id) {
                        let cleaned_title = title.trim();
                        bm.title = if cleaned_title.is_empty() {
                            compact_address(&bm.url)
                        } else {
                            cleaned_title.to_owned()
                        };
                        bm.folder = normalize_bookmark_folder(&folder);
                        self.bookmarks_dirty = true;
                    }
                }
                BookmarkAction::Delete(id) => {
                    self.bookmarks.retain(|bm| bm.id != id);
                    self.bookmarks_dirty = true;
                }
                BookmarkAction::AddNew { title, url, folder } => {
                    let raw = url.trim();
                    if raw.is_empty() {
                        self.bookmarks_page.add_error = Some("Enter a URL to bookmark.".into());
                        continue;
                    }
                    let normalized = if raw.starts_with("http://") || raw.starts_with("https://") {
                        raw.to_owned()
                    } else {
                        format!("https://{raw}")
                    };
                    if url::Url::parse(&normalized).is_err() {
                        self.bookmarks_page.add_error =
                            Some("Enter a valid http:// or https:// URL.".into());
                        continue;
                    }
                    let was_empty = self.bookmarks.is_empty();
                    let id = self.alloc_bookmark_id();
                    let cleaned_title = title.trim();
                    let display_title = if cleaned_title.is_empty() {
                        compact_address(&normalized)
                    } else {
                        cleaned_title.to_owned()
                    };
                    self.bookmarks.push(Bookmark {
                        id,
                        title: display_title,
                        url: normalized,
                        folder: normalize_bookmark_folder(&folder),
                        created_at: now_unix(),
                    });
                    self.bookmarks_page.new_title.clear();
                    self.bookmarks_page.new_url.clear();
                    self.bookmarks_page.new_folder.clear();
                    self.bookmarks_page.add_error = None;
                    self.bookmarks_page.add_open = false;
                    if was_empty && !self.settings.bookmarks_bar_visible {
                        self.settings.bookmarks_bar_visible = true;
                    }
                    self.bookmarks_dirty = true;
                    self.state_dirty = true;
                }
                BookmarkAction::CloseEditor => {
                    self.bookmark_editor = None;
                }
            }
        }
    }

    fn active_tab(&self) -> &BrowserTabUi {
        &self.tabs[self.active_tab]
    }

    fn active_tab_mut(&mut self) -> &mut BrowserTabUi {
        &mut self.tabs[self.active_tab]
    }

    fn show_toast(&mut self, message: impl Into<String>) {
        self.show_toast_for(message, Duration::from_secs(3));
    }

    fn show_toast_for(&mut self, message: impl Into<String>, duration: Duration) {
        self.toast = Some(StatusToast {
            message: message.into(),
            expires_at: Instant::now() + duration,
        });
    }

    fn active_tab_site_key(&self) -> Option<String> {
        let tab = self.active_tab();
        let url = if !tab.address.is_empty() && tab.address != "about:blank" {
            tab.address.as_str()
        } else {
            tab.observed_url.as_str()
        };
        site_key_from_url(url)
    }

    fn zoom_for_url(&self, url: &str) -> f32 {
        site_key_from_url(url)
            .and_then(|key| self.site_zooms.get(&key).copied())
            .map(clamp_zoom)
            .unwrap_or(1.0)
    }

    fn set_active_tab_zoom(&mut self, zoom: f32) {
        if self.active_tab().is_home || self.bookmarks_page.open {
            return;
        }
        let zoom = clamp_zoom(zoom);
        let site_key = self.active_tab_site_key();
        self.active_tab_mut().zoom = zoom;
        if let Some(key) = site_key {
            if (zoom - 1.0).abs() < 0.005 {
                self.site_zooms.remove(&key);
            } else {
                self.site_zooms.insert(key.clone(), zoom);
            }
            // Keep any other open tabs on the same host in sync.
            for tab in &mut self.tabs {
                let tab_url = if !tab.address.is_empty() {
                    tab.address.as_str()
                } else {
                    tab.observed_url.as_str()
                };
                if site_key_from_url(tab_url).as_deref() == Some(key.as_str()) {
                    tab.zoom = zoom;
                }
            }
            self.state_dirty = true;
        }
        let pct = (zoom * 100.0).round() as u32;
        self.show_toast_for(format!("Zoom {pct}%"), Duration::from_millis(1200));
    }

    fn adjust_active_tab_zoom(&mut self, direction: i32) {
        let current = self.active_tab().zoom;
        let next = step_zoom(current, direction);
        self.set_active_tab_zoom(next);
    }

    fn draw_zoom_popover(&mut self, ui: &mut egui::Ui, screen: Rect, palette: &Palette) {
        let Some(anchor) = self.zoom_popover else {
            return;
        };
        if self.settings_open || self.active_tab().is_home {
            self.zoom_popover = None;
            return;
        }
        let width = 204.0;
        let height = 44.0;
        let left = (anchor.right() - width).clamp(
            screen.left() + 8.0,
            (screen.right() - width - 8.0).max(screen.left() + 8.0),
        );
        let top = (anchor.bottom() + 8.0).clamp(
            screen.top() + 8.0,
            (screen.bottom() - height - 8.0).max(screen.top() + 8.0),
        );
        let rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height));
        let zoom_out_hint = format!("Zoom out ({})", self.shortcut(KeybindAction::ZoomOut));
        let zoom_in_hint = format!("Zoom in ({})", self.shortcut(KeybindAction::ZoomIn));
        let zoom_reset_hint = format!("Reset zoom ({})", self.shortcut(KeybindAction::ResetZoom));

        let pointer_pressed =
            ui.input(|i| i.pointer.primary_pressed() || i.pointer.secondary_pressed());
        let press_pos = ui.input(|i| i.pointer.interact_pos());
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if escape
            || (pointer_pressed
                && press_pos.is_some_and(|p| !rect.contains(p) && !anchor.contains(p)))
        {
            self.zoom_popover = None;
            return;
        }

        let mut action: Option<i32> = None;
        let zoom_pct = (self.active_tab().zoom * 100.0).round() as u32;
        egui::Area::new(Id::new("crow_zoom_popover"))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(rect.size());
                ui.painter().rect_filled(
                    rect.translate(Vec2::new(0.0, 4.0)).expand(2.0),
                    CornerRadius::same(13),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 84),
                );
                ui.painter().rect(
                    rect,
                    CornerRadius::same(12),
                    palette.modal_surface,
                    Stroke::new(1.0_f32, palette.modal_border),
                    StrokeKind::Inside,
                );
                let _shield = ui.interact(rect, Id::new("crow_zoom_pop_shield"), Sense::click());

                let minus_rect = Rect::from_center_size(
                    Pos2::new(rect.left() + 24.0, rect.center().y),
                    Vec2::splat(28.0),
                );
                let plus_rect = Rect::from_center_size(
                    Pos2::new(minus_rect.right() + 66.0, rect.center().y),
                    Vec2::splat(28.0),
                );
                let reset_rect = Rect::from_center_size(
                    Pos2::new(rect.right() - 34.0, rect.center().y),
                    Vec2::new(50.0, 26.0),
                );

                let minus_resp =
                    ui.interact(minus_rect, Id::new("crow_zoom_pop_minus"), Sense::click());
                if minus_resp.hovered() {
                    ui.painter()
                        .rect_filled(minus_rect, CornerRadius::same(7), palette.hover);
                }
                ui.painter().text(
                    minus_rect.center(),
                    Align2::CENTER_CENTER,
                    "−",
                    FontId::proportional(16.0),
                    palette.text,
                );
                if minus_resp.clicked() {
                    action = Some(-1);
                }
                let _ = minus_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(&zoom_out_hint);

                ui.painter().text(
                    Pos2::new(
                        (minus_rect.right() + plus_rect.left()) * 0.5,
                        rect.center().y,
                    ),
                    Align2::CENTER_CENTER,
                    format!("{zoom_pct}%"),
                    FontId::proportional(12.5),
                    palette.text,
                );

                let plus_resp =
                    ui.interact(plus_rect, Id::new("crow_zoom_pop_plus"), Sense::click());
                if plus_resp.hovered() {
                    ui.painter()
                        .rect_filled(plus_rect, CornerRadius::same(7), palette.hover);
                }
                ui.painter().text(
                    plus_rect.center(),
                    Align2::CENTER_CENTER,
                    "+",
                    FontId::proportional(16.0),
                    palette.text,
                );
                if plus_resp.clicked() {
                    action = Some(1);
                }
                let _ = plus_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(&zoom_in_hint);

                let reset_resp =
                    ui.interact(reset_rect, Id::new("crow_zoom_pop_reset"), Sense::click());
                ui.painter().rect_filled(
                    reset_rect,
                    CornerRadius::same(7),
                    if reset_resp.hovered() {
                        palette.active
                    } else {
                        palette.hover
                    },
                );
                ui.painter().text(
                    reset_rect.center(),
                    Align2::CENTER_CENTER,
                    "Reset",
                    FontId::proportional(11.5),
                    palette.text,
                );
                if reset_resp.clicked() {
                    action = Some(0);
                }
                let _ = reset_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(&zoom_reset_hint);
            });

        if let Some(dir) = action {
            if dir == 0 {
                self.set_active_tab_zoom(1.0);
                self.zoom_popover = None;
            } else {
                self.adjust_active_tab_zoom(dir);
            }
        }
    }

    fn restore_saved_session(
        &mut self,
        tabs: Vec<SavedTab>,
        folders: Vec<TabFolder>,
        active_tab: usize,
    ) {
        let restorable: Vec<SavedTab> = tabs
            .into_iter()
            .filter(|tab| !tab.url.trim().is_empty() && tab.url != "about:blank")
            .collect();
        if restorable.is_empty() {
            return;
        }
        // Give restored folders fresh ids so they never collide with folders in
        // the current window.
        let mut folder_map: HashMap<u64, u64> = HashMap::new();
        for folder in folders {
            let new_id = self.alloc_folder_id();
            folder_map.insert(folder.id, new_id);
            self.tab_folders.push(TabFolder {
                id: new_id,
                name: folder.name,
                collapsed: folder.collapsed,
            });
        }
        let count = restorable.len();
        let target_active = active_tab.min(count - 1);
        let reuse_first = self.tabs.len() == 1 && self.tabs[0].is_home;
        for (idx, saved) in restorable.into_iter().enumerate() {
            let folder_id = if saved.pinned {
                None
            } else {
                saved.folder_id.and_then(|id| folder_map.get(&id).copied())
            };
            if idx == 0 && reuse_first {
                let remembered_zoom = self.zoom_for_url(&saved.url);
                let site_muted = site_key_from_url(&saved.url)
                    .is_some_and(|key| self.muted_sites.contains(&key));
                let tab = &mut self.tabs[0];
                tab.pinned = saved.pinned;
                tab.folder_id = folder_id;
                tab.address = saved.url.clone();
                tab.address_input = compact_address(&saved.url);
                tab.observed_title = saved.title.clone();
                tab.is_home = false;
                tab.zoom = remembered_zoom;
                tab.record_visited_url(&saved.url);
                if site_muted {
                    tab.page.client.set_tab_muted(true);
                }
                let client = tab.page.client.clone();
                let url = saved.url;
                self.runtime.spawn(async move {
                    let _ = client
                        .request("Page.navigate", serde_json::json!({ "url": url }))
                        .await;
                });
                if idx == target_active {
                    self.active_tab = 0;
                }
            } else {
                let tab_id = self.alloc_tab_id();
                self.spawn_new_tab(TabCreationPurpose::NewTab {
                    tab_id,
                    navigate_to: Some(saved.url),
                    activate: idx == target_active,
                    insert_at: None,
                    pinned: saved.pinned,
                    folder_id,
                });
            }
        }
        self.crash_restore_prompt = None;
        self.state_dirty = true;
        self.show_toast(if count == 1 {
            "Restored 1 tab from last session".to_owned()
        } else {
            format!("Restored {count} tabs from last session")
        });
    }

    fn persist_state_now(&mut self) {
        if !self.is_primary || self.is_private {
            self.state_dirty = false;
            return;
        }
        if self.storage_error.is_some() {
            return;
        }
        let saved_tabs: Vec<SavedTab> = self
            .tabs
            .iter()
            .filter(|tab| !tab.is_closing)
            .map(|tab| SavedTab {
                tab_id: tab.tab_id,
                url: if tab.is_home || tab.address.is_empty() {
                    "about:blank".into()
                } else {
                    tab.address.clone()
                },
                title: tab.observed_title.clone(),
                pinned: tab.pinned,
                folder_id: self.tab_folder_id(tab),
            })
            .collect();
        let clean_saved_pages = self.mark_clean_exit && has_restorable_tabs(&saved_tabs);
        let persisted_last_tabs = if clean_saved_pages {
            saved_tabs.clone()
        } else {
            self.last_session_tabs.clone()
        };
        let persisted_last_folders = if clean_saved_pages {
            self.tab_folders.clone()
        } else {
            self.last_session_folders.clone()
        };
        let persisted_last_active = if clean_saved_pages {
            self.active_tab
        } else {
            self.last_session_active_tab
        };
        let state = PersistedState {
            settings: self.settings.clone(),
            saved_tabs,
            tab_folders: self.tab_folders.clone(),
            active_tab: self.active_tab,
            next_tab_id: self.next_tab_id,
            next_folder_id: self.next_folder_id,
            next_history_id: self.next_history_id,
            next_bookmark_id: self.next_bookmark_id,
            site_zooms: self.site_zooms.clone(),
            muted_sites: self.muted_sites.clone(),
            site_permissions: self.site_permissions.clone(),
            clean_exit: self.mark_clean_exit,
            last_session_tabs: persisted_last_tabs,
            last_session_folders: persisted_last_folders,
            last_session_active_tab: persisted_last_active,
            dismissed_update_version: self.dismissed_update_version.clone(),
        };
        match save_state(&self.vault, &state) {
            Ok(()) => {
                self.state_dirty = false;
            }
            Err(error) => {
                eprintln!("Could not save state: {error:#}");
                self.storage_error =
                    Some(format!("Could not save settings and tabs: {error:#}"));
            }
        }
        self.last_saved_state = Instant::now();
    }

    fn persist_history_now(&mut self) {
        if !self.is_primary || self.is_private {
            self.history_dirty = false;
            return;
        }
        if self.storage_error.is_some() {
            return;
        }
        if self.history.len() > MAX_HISTORY_ENTRIES {
            let overflow = self.history.len() - MAX_HISTORY_ENTRIES;
            self.history.drain(0..overflow);
        }
        match save_history(&self.vault, &self.history) {
            Ok(()) => {
                self.history_dirty = false;
            }
            Err(error) => {
                eprintln!("Could not save history: {error:#}");
                self.storage_error = Some(format!("Could not save history: {error:#}"));
            }
        }
    }

    fn persist_bookmarks_now(&mut self) {
        if !self.is_primary || self.is_private {
            self.bookmarks_dirty = false;
            return;
        }
        if self.storage_error.is_some() {
            return;
        }
        match save_bookmarks(&self.vault, &self.bookmarks) {
            Ok(()) => {
                self.bookmarks_dirty = false;
            }
            Err(error) => {
                eprintln!("Could not save bookmarks: {error:#}");
                self.storage_error = Some(format!("Could not save bookmarks: {error:#}"));
            }
        }
    }

    fn persist_downloads_now(&mut self) {
        if !self.is_primary || self.is_private {
            self.downloads_dirty = false;
            return;
        }
        if self.storage_error.is_some() {
            return;
        }
        match save_downloads(&self.vault, &self.downloads) {
            Ok(()) => {
                self.downloads_dirty = false;
            }
            Err(error) => {
                eprintln!("Could not save downloads: {error:#}");
                self.storage_error = Some(format!("Could not save downloads: {error:#}"));
            }
        }
    }

    fn flush_dirty_storage(&mut self, force: bool) {
        if !self.is_primary {
            self.state_dirty = false;
            self.history_dirty = false;
            self.bookmarks_dirty = false;
            self.downloads_dirty = false;
            return;
        }
        if self.storage_error.is_some() {
            return;
        }
        let elapsed = self.last_saved_state.elapsed();
        if force || (self.state_dirty && elapsed >= Duration::from_millis(450)) {
            self.persist_state_now();
        }
        if force || (self.history_dirty && elapsed >= Duration::from_millis(450)) {
            self.persist_history_now();
        }
        if force || (self.bookmarks_dirty && elapsed >= Duration::from_millis(450)) {
            self.persist_bookmarks_now();
        }
        if force || (self.downloads_dirty && elapsed >= Duration::from_millis(450)) {
            self.persist_downloads_now();
        }
    }

    fn engine_logo_texture(
        &mut self,
        ctx: &egui::Context,
        engine: SearchEngine,
    ) -> Option<egui::TextureId> {
        let (slot, name, bytes): (usize, &str, &'static [u8]) = match engine {
            SearchEngine::Google => (
                0,
                "engine_google",
                include_bytes!("../assets/engine-google.png"),
            ),
            SearchEngine::DuckDuckGo => (
                1,
                "engine_duckduckgo",
                include_bytes!("../assets/engine-duckduckgo.png"),
            ),
            SearchEngine::Bing => (
                2,
                "engine_bing",
                include_bytes!("../assets/engine-bing.png"),
            ),
            SearchEngine::Brave => return None,
        };
        if let Some(texture) = &self.engine_logos[slot] {
            return Some(texture.id());
        }
        let texture = load_icon_texture(ctx, name, bytes, 96)?;
        let id = texture.id();
        self.engine_logos[slot] = Some(texture);
        Some(id)
    }

    fn ensure_all_engine_logos(&mut self, ctx: &egui::Context) -> [Option<egui::TextureId>; 3] {
        [
            self.engine_logo_texture(ctx, SearchEngine::Google),
            self.engine_logo_texture(ctx, SearchEngine::DuckDuckGo),
            self.engine_logo_texture(ctx, SearchEngine::Bing),
        ]
    }

    fn spawn_new_tab(&self, purpose: TabCreationPurpose) {
        let host = self.host.clone();
        let sender = self.tab_message_tx.clone();
        self.runtime.spawn(async move {
            let result = host.new_tab().await.map_err(|error| error.to_string());
            let _ = sender.send(TabMessage::Created { purpose, result });
        });
    }

    fn close_target(&self, target_id: String) {
        let host = self.host.clone();
        let sender = self.tab_message_tx.clone();
        self.runtime.spawn(async move {
            let result = host
                .close_tab(&target_id)
                .await
                .map_err(|error| error.to_string());
            let _ = sender.send(TabMessage::Closed { target_id, result });
        });
    }

    fn pinned_tab_count(&self) -> usize {
        self.tabs.iter().filter(|t| t.pinned).count()
    }

    fn request_new_tab(&mut self) {
        let insert_at = self.pinned_tab_count();
        self.request_new_tab_at(insert_at, None, true);
    }

    fn request_new_tab_with_url(&mut self, url: String) {
        let insert_at = self.pinned_tab_count();
        self.request_new_tab_at(insert_at, Some(url), true);
    }

    fn request_new_tab_at(&mut self, index: usize, navigate_to: Option<String>, activate: bool) {
        self.request_new_tab_at_in(index, navigate_to, activate, None);
    }

    fn request_new_tab_at_in(
        &mut self,
        index: usize,
        navigate_to: Option<String>,
        activate: bool,
        folder_id: Option<u64>,
    ) {
        if !self.replacement_pending {
            let folder_id = folder_id
                .filter(|id| self.tab_folders.iter().any(|folder| folder.id == *id));
            let tab_id = self.alloc_tab_id();
            let clamped_index = index.max(self.pinned_tab_count());
            self.spawn_new_tab(TabCreationPurpose::NewTab {
                tab_id,
                navigate_to,
                activate,
                insert_at: Some(clamped_index),
                pinned: false,
                folder_id,
            });
            self.state_dirty = true;
        }
    }

    fn close_tab_at(&mut self, index: usize) {
        self.close_tab_at_inner(index, true);
    }

    fn close_tab_at_inner(&mut self, index: usize, record_closed: bool) {
        if index >= self.tabs.len() || self.tabs[index].is_closing {
            return;
        }
        let open_tabs = self.tabs.iter().filter(|tab| !tab.is_closing).count();
        if open_tabs <= 1 {
            if !self.replacement_pending {
                self.replacement_pending = true;
                let old_target_id = self.tabs[index].page.target_id.clone();
                let tab_id = self.alloc_tab_id();
                self.spawn_new_tab(TabCreationPurpose::ReplaceLast {
                    old_target_id,
                    tab_id,
                });
                self.state_dirty = true;
            }
            return;
        }

        if record_closed {
            let tab = &self.tabs[index];
            let url = if tab.is_home {
                String::new()
            } else if !tab.address.is_empty() && tab.address != "about:blank" {
                tab.address.clone()
            } else if tab.observed_url != "about:blank" {
                tab.observed_url.clone()
            } else {
                String::new()
            };
            if !url.is_empty() {
                self.closed_tabs.push(ClosedTabRecord { url });
                if self.closed_tabs.len() > 20 {
                    self.closed_tabs.remove(0);
                }
            }
        }

        let closing_active = index == self.active_tab;
        self.tabs[index].is_closing = true;
        self.tabs[index].closing_started_at = Some(Instant::now());
        self.tabs[index].close_confirmed = false;
        if closing_active {
            let next = (index + 1..self.tabs.len())
                .find(|&i| !self.tabs[i].is_closing)
                .or_else(|| (0..index).rev().find(|&i| !self.tabs[i].is_closing));
            if let Some(next) = next {
                self.active_tab = next;
            }
        }
        self.close_target(self.tabs[index].page.target_id.clone());
        self.state_dirty = true;
    }

    fn finish_tab_closes(&mut self) {
        let mut removed = false;
        let mut index = 0;
        while index < self.tabs.len() {
            let done = {
                let tab = &self.tabs[index];
                tab.is_closing
                    && tab.close_confirmed
                    && tab.closing_started_at.is_none_or(|start| {
                        start.elapsed().as_secs_f32() >= TAB_CLOSE_ANIMATION_SECONDS
                    })
            };
            if done {
                self.tabs.remove(index);
                if index < self.active_tab {
                    self.active_tab -= 1;
                } else if index == self.active_tab {
                    self.active_tab = index.min(self.tabs.len().saturating_sub(1));
                }
                removed = true;
            } else {
                index += 1;
            }
        }
        if !self.tabs.is_empty() {
            self.active_tab = self.active_tab.min(self.tabs.len() - 1);
        }
        if removed {
            self.prune_empty_folders();
            self.state_dirty = true;
        }
    }

    fn known_clear_origins(&self) -> Vec<String> {
        let mut urls = Vec::new();
        for tab in &self.tabs {
            urls.push(tab.address.as_str());
            urls.push(tab.observed_url.as_str());
            urls.extend(tab.visited_urls.iter().map(String::as_str));
        }
        urls.extend(self.history.iter().map(|entry| entry.url.as_str()));
        collect_origins(urls)
    }

    fn clear_tab_data_and_close(&mut self, tab_id: u64) {
        let Some(index) = self.tabs.iter().position(|tab| tab.tab_id == tab_id) else {
            return;
        };

        // 1. Delete all history entries made by this tab.
        let before_hist = self.history.len();
        self.history.retain(|entry| entry.tab_id != tab_id);
        let removed_hist = before_hist - self.history.len();
        if removed_hist > 0 {
            self.history_dirty = true;
        }

        // 2. Delete cookies and site data for this tab's pages.
        let tracked_cookies: Vec<CookieKey> = self.tabs[index]
            .created_cookies
            .iter()
            .cloned()
            .collect();
        let visited_urls = self.tabs[index].visited_urls.clone();
        let mut tab_urls = vec![
            self.tabs[index].address.as_str(),
            self.tabs[index].observed_url.as_str(),
        ];
        tab_urls.extend(self.tabs[index].visited_urls.iter().map(String::as_str));
        let clear_origins = collect_origins(tab_urls);
        let client = self.tabs[index].page.client.clone();
        let cookie_count = tracked_cookies.len();
        self.runtime.spawn(async move {
            let mut to_delete: HashSet<CookieKey> = tracked_cookies.into_iter().collect();
            if !visited_urls.is_empty()
                && let Ok(live) = client.get_cookies(visited_urls).await
            {
                for cookie in live {
                    to_delete.insert(cookie.key());
                }
            }
            for key in to_delete {
                let _ = client.delete_cookie(&key).await;
            }
            if let Err(error) = client.clear_site_data_for_origins(&clear_origins).await {
                eprintln!("Could not clear site data for closed tab: {error:#}");
            }
        });

        self.show_toast(format!(
            "Closed tab & cleared {removed_hist} history, {cookie_count} tracked cookies, site data"
        ));
        self.close_tab_at_inner(index, false);
    }

    fn tab_site_key(tab: &BrowserTabUi) -> Option<String> {
        let url = if !tab.address.is_empty() && tab.address != "about:blank" {
            tab.address.as_str()
        } else {
            tab.observed_url.as_str()
        };
        site_key_from_url(url)
    }

    fn is_tab_site_muted(&self, tab: &BrowserTabUi) -> bool {
        Self::tab_site_key(tab).is_some_and(|key| self.muted_sites.contains(&key))
    }

    fn apply_effective_mute_for_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let effective = self.tabs[index].user_muted || self.is_tab_site_muted(&self.tabs[index]);
        let tab = &self.tabs[index];
        tab.page.client.set_tab_muted(effective);
        if let Ok(mut snapshot) = tab.page.snapshot.try_write() {
            snapshot.muted = effective;
        }
    }

    fn toggle_tab_mute(&mut self, tab_id: u64) {
        let Some(index) = self.tabs.iter().position(|tab| tab.tab_id == tab_id) else {
            return;
        };
        let currently_muted = self.tabs[index]
            .page
            .snapshot
            .try_read()
            .map(|snapshot| snapshot.muted)
            .unwrap_or(false);
        let next = !currently_muted;
        self.tabs[index].user_muted = next;
        // If user explicitly unmutes a tab whose site is muted, also unmute the site
        // so the click produces immediate audible feedback.
        if !next
            && let Some(site_key) = Self::tab_site_key(&self.tabs[index])
            && self.muted_sites.remove(&site_key)
        {
            self.state_dirty = true;
        }
        let tab = &self.tabs[index];
        tab.page.client.set_tab_muted(next);
        if let Ok(mut snapshot) = tab.page.snapshot.try_write() {
            snapshot.muted = next;
        }
    }

    fn toggle_site_mute(&mut self, site_key: String) {
        let now_muted = if self.muted_sites.contains(&site_key) {
            self.muted_sites.remove(&site_key);
            false
        } else {
            self.muted_sites.insert(site_key.clone());
            true
        };
        for idx in 0..self.tabs.len() {
            if Self::tab_site_key(&self.tabs[idx]).as_deref() == Some(site_key.as_str()) {
                if !now_muted {
                    self.tabs[idx].user_muted = false;
                }
                self.apply_effective_mute_for_tab(idx);
            }
        }
        self.state_dirty = true;
        self.show_toast(if now_muted {
            format!("Muted site {site_key}")
        } else {
            format!("Unmuted site {site_key}")
        });
    }

    fn toggle_pin_tab(&mut self, tab_id: u64) {
        let Some(from_idx) = self.tabs.iter().position(|tab| tab.tab_id == tab_id) else {
            return;
        };
        let active_id = self.tabs[self.active_tab].tab_id;
        let next_pinned = !self.tabs[from_idx].pinned;
        let mut tab = self.tabs.remove(from_idx);
        tab.pinned = next_pinned;
        if next_pinned {
            // Pinned tabs stay ungrouped.
            tab.folder_id = None;
        }
        let target_idx = self.pinned_tab_count();
        self.tabs.insert(target_idx, tab);
        if let Some(new_active) = self.tabs.iter().position(|t| t.tab_id == active_id) {
            self.active_tab = new_active;
        }
        self.prune_empty_folders();
        self.state_dirty = true;
    }

    fn create_folder(&mut self, name: &str) -> u64 {
        let trimmed = name.trim();
        let name: String = if trimmed.is_empty() {
            "New folder".to_owned()
        } else {
            trimmed.chars().take(60).collect()
        };
        let id = self.alloc_folder_id();
        self.tab_folders.push(TabFolder {
            id,
            name,
            collapsed: false,
        });
        self.state_dirty = true;
        id
    }

    fn rename_folder(&mut self, folder_id: u64, name: &str) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return;
        }
        let name: String = trimmed.chars().take(60).collect();
        if let Some(folder) = self.tab_folders.iter_mut().find(|f| f.id == folder_id) {
            folder.name = name;
            self.state_dirty = true;
        }
    }

    fn toggle_folder_collapsed(&mut self, folder_id: u64) {
        if let Some(folder) = self.tab_folders.iter_mut().find(|f| f.id == folder_id) {
            folder.collapsed = !folder.collapsed;
            self.state_dirty = true;
        }
    }

    fn ungroup_folder(&mut self, folder_id: u64) {
        for tab in &mut self.tabs {
            if !tab.pinned && tab.folder_id == Some(folder_id) {
                tab.folder_id = None;
            }
        }
        let before = self.tab_folders.len();
        self.tab_folders.retain(|folder| folder.id != folder_id);
        if self.tab_folders.len() != before {
            self.state_dirty = true;
        }
    }

    fn close_folder(&mut self, folder_id: u64) {
        let indices: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, tab)| !tab.pinned && tab.folder_id == Some(folder_id))
            .map(|(index, _)| index)
            .collect();
        for index in indices.into_iter().rev() {
            self.close_tab_at(index);
        }
    }

    fn move_tab_to_folder(&mut self, tab_id: u64, folder_id: Option<u64>) {
        let folder_id = folder_id
            .filter(|id| self.tab_folders.iter().any(|folder| folder.id == *id));
        let Some(from_idx) = self.tabs.iter().position(|tab| tab.tab_id == tab_id) else {
            return;
        };
        if self.tabs[from_idx].pinned && folder_id.is_some() {
            return;
        }
        let active_id = self.tabs[self.active_tab].tab_id;
        let mut tab = self.tabs.remove(from_idx);
        if folder_id.is_some() {
            tab.pinned = false;
        }
        tab.folder_id = folder_id;
        let insert_idx = if let Some(fid) = folder_id {
            self.tabs
                .iter()
                .rposition(|t| !t.pinned && t.folder_id == Some(fid))
                .map(|i| i + 1)
                .unwrap_or_else(|| self.pinned_tab_count())
        } else {
            self.tabs
                .iter()
                .rposition(|t| !t.pinned && t.folder_id.is_none())
                .map(|i| i + 1)
                .unwrap_or_else(|| self.pinned_tab_count())
        };
        self.tabs.insert(insert_idx, tab);
        if let Some(new_active) = self.tabs.iter().position(|t| t.tab_id == active_id) {
            self.active_tab = new_active;
        }
        self.prune_empty_folders();
        self.state_dirty = true;
    }

    fn open_new_folder_for_tab(&mut self, tab_id: u64) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.tab_id == tab_id) else {
            return;
        };
        if tab.pinned || tab.is_closing {
            return;
        }
        self.folder_editor = Some(FolderEditorState {
            folder_id: None,
            name: "New folder".to_owned(),
            move_tab_id: Some(tab_id),
            focus_requested: true,
        });
        self.folder_menu = None;
        self.tab_menu = None;
    }

    fn open_rename_folder(&mut self, folder_id: u64) {
        let Some(folder) = self.tab_folders.iter().find(|folder| folder.id == folder_id) else {
            return;
        };
        self.folder_editor = Some(FolderEditorState {
            folder_id: Some(folder_id),
            name: folder.name.clone(),
            move_tab_id: None,
            focus_requested: true,
        });
        self.folder_menu = None;
    }

    fn commit_folder_editor(&mut self, editor: FolderEditorState) {
        if let Some(folder_id) = editor.folder_id {
            self.rename_folder(folder_id, &editor.name);
        } else {
            let folder_id = self.create_folder(&editor.name);
            if let Some(tab_id) = editor.move_tab_id {
                self.move_tab_to_folder(tab_id, Some(folder_id));
                self.prune_empty_folders();
            }
            let name = self
                .tab_folders
                .iter()
                .find(|folder| folder.id == folder_id)
                .map(|folder| folder.name.clone())
                .unwrap_or_default();
            self.show_toast(format!("Created folder \"{name}\""));
        }
    }

    fn request_new_tab_in_folder(&mut self, folder_id: u64) {
        let Some(folder) = self.tab_folders.iter_mut().find(|folder| folder.id == folder_id) else {
            return;
        };
        folder.collapsed = false;
        let insert_at = self
            .tabs
            .iter()
            .rposition(|tab| !tab.pinned && tab.folder_id == Some(folder_id))
            .map(|index| index + 1)
            .unwrap_or(self.tabs.len());
        self.request_new_tab_at_in(insert_at, None, true, Some(folder_id));
        self.state_dirty = true;
    }

    fn duplicate_tab(&mut self, tab_id: u64) {
        let Some(index) = self.tabs.iter().position(|tab| tab.tab_id == tab_id) else {
            return;
        };
        let url = {
            let tab = &self.tabs[index];
            if tab.is_home {
                "about:blank".to_owned()
            } else if !tab.address.is_empty() && tab.address != "about:blank" {
                tab.address.clone()
            } else {
                tab.observed_url.clone()
            }
        };
        let navigate_to = (url != "about:blank" && !url.is_empty()).then_some(url);
        self.request_new_tab_at(index + 1, navigate_to, true);
    }

    fn reload_tab(&mut self, tab_id: u64) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.tab_id == tab_id) else {
            return;
        };
        if tab.is_closing || tab.is_home {
            return;
        }
        let client = tab.page.client.clone();
        self.runtime.spawn(async move {
            let _ = client
                .request("Page.reload", serde_json::json!({ "ignoreCache": false }))
                .await;
        });
    }

    fn close_other_tabs(&mut self, keep_tab_id: u64) {
        let Some(keep_index) = self.tabs.iter().position(|tab| tab.tab_id == keep_tab_id) else {
            return;
        };
        if self.tabs[keep_index].is_closing {
            return;
        }
        let indices: Vec<usize> = (0..self.tabs.len())
            .filter(|&i| i != keep_index && !self.tabs[i].pinned)
            .collect();
        for index in indices.into_iter().rev() {
            self.close_tab_at(index);
        }
        if let Some(index) = self.tabs.iter().position(|tab| tab.tab_id == keep_tab_id) {
            self.active_tab = index;
            self.state_dirty = true;
        }
    }

    fn close_tabs_to_right(&mut self, tab_id: u64) {
        let Some(index) = self.tabs.iter().position(|tab| tab.tab_id == tab_id) else {
            return;
        };
        for right_index in ((index + 1)..self.tabs.len()).rev() {
            if !self.tabs[right_index].pinned {
                self.close_tab_at(right_index);
            }
        }
    }

    fn reopen_closed_tab(&mut self) {
        while let Some(record) = self.closed_tabs.pop() {
            if record.url.is_empty() || record.url == "about:blank" {
                continue;
            }
            let insert_at = self.pinned_tab_count();
            self.request_new_tab_at(insert_at, Some(record.url), true);
            break;
        }
    }

    fn refresh_cookies(&mut self) {
        self.cookies_loading = true;
        let client = self.active_tab().page.client.clone();
        let sender = self.tab_message_tx.clone();
        self.runtime.spawn(async move {
            let cookies = client.get_all_cookies().await.unwrap_or_default();
            let _ = sender.send(TabMessage::AllCookiesLoaded(cookies));
        });
    }

    fn open_private_window(&mut self) {
        match multiwindow::spawn_private_window() {
            Ok(child) => {
                self.spawned_children.push(child);
            }
            Err(error) => {
                eprintln!("Could not open private window: {error:#}");
                self.show_toast(format!("Could not open private window: {error}"));
            }
        }
    }

    fn record_history_visit(&mut self, tab_id: u64, url: &str, title: &str) {
        if self.is_private {
            return;
        }
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        // If the most recent history entry for this tab is the same URL, just update its title.
        if let Some(last_id) = self.tabs.iter().find(|t| t.tab_id == tab_id).and_then(|t| t.last_history_id)
            && let Some(entry) = self.history.iter_mut().find(|e| e.id == last_id)
            && entry.url == url
        {
            if !title.is_empty() && entry.title != title {
                entry.title = title.to_owned();
                self.history_dirty = true;
            }
            return;
        }

        let id = self.alloc_history_id();
        let entry = HistoryEntry {
            id,
            url: url.to_owned(),
            title: title.to_owned(),
            query: extract_search_query(url),
            visited_at: now_unix(),
            tab_id,
        };
        self.history.push(entry);
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.tab_id == tab_id) {
            tab.last_history_id = Some(id);
        }
        self.history_dirty = true;
        self.state_dirty = true;
    }

    fn capture_tab_cookies(&self, tab_id: u64, client: BrowserClient, urls: Vec<String>) {
        if urls.is_empty() {
            return;
        }
        let sender = self.tab_message_tx.clone();
        self.runtime.spawn(async move {
            if let Ok(cookies) = client.get_cookies(urls).await {
                let _ = sender.send(TabMessage::TabCookiesCaptured { tab_id, cookies });
            }
        });
    }

    fn receive_suggestion_results(&mut self) {
        while let Ok((query, items)) = self.suggestions.rx.try_recv() {
            if query == self.suggestions.query.trim() {
                self.suggestions.remote_query = query;
                self.suggestions.remote_items = items;
            }
        }
        if let Some(pending) = self.suggestions.pending_fetch_query.clone()
            && self.suggestions.last_typed_at.elapsed() >= Duration::from_millis(160)
        {
            self.suggestions.pending_fetch_query = None;
            if !self.is_private
                && self.settings.search_suggestions_enabled
                && suggestions::should_fetch_remote_suggestions(&pending)
            {
                let http = self.suggestions.http.clone();
                let engine = self.settings.default_engine.clone();
                let tx = self.suggestions.tx.clone();
                self.runtime.spawn(async move {
                    let items = suggestions::fetch_remote_suggestions(&http, &engine, &pending).await;
                    let _ = tx.send((pending, items));
                });
            }
        }
    }

    fn draw_address_suggestions(
        &mut self,
        ui: &mut egui::Ui,
        screen: Rect,
        palette: &Palette,
    ) -> Option<String> {
        if !self.suggestions.open
            || self.settings_open
            || self.engine_menu.is_some()
            || self.tab_menu.is_some()
            || self.bookmark_editor.is_some()
        {
            return None;
        }
        let anchor = self.suggestions.anchor?;
        let query = self.suggestions.query.trim().to_owned();
        if query.is_empty() {
            self.suggestions.close();
            return None;
        }
        let engine_label = self
            .settings
            .default_engine
            .label(&self.settings.custom_engines)
            .to_owned();
        let remote = if self.settings.search_suggestions_enabled
            && self.suggestions.remote_query == query
        {
            self.suggestions.remote_items.as_slice()
        } else {
            &[]
        };
        let items = suggestions::build_suggestions(
            &query,
            &self.bookmarks,
            &self.history,
            remote,
            &engine_label,
            7,
        );
        if items.is_empty() {
            return None;
        }

        let width = anchor.width().max(248.0);
        let row_h = 40.0;
        let pad = 6.0;
        let height = pad * 2.0 + row_h * items.len() as f32;
        let left = anchor.left().clamp(
            screen.left() + 8.0,
            (screen.right() - width - 8.0).max(screen.left() + 8.0),
        );
        let top = (anchor.bottom() + 6.0).clamp(
            screen.top() + 8.0,
            (screen.bottom() - height - 8.0).max(screen.top() + 8.0),
        );
        let popup_rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height));

        let latest_pointer = ui.input(|i| i.pointer.latest_pos());
        let pointer_moved =
            latest_pointer != self.suggestions.last_pointer && latest_pointer.is_some();
        if pointer_moved {
            self.suggestions.last_pointer = latest_pointer;
        }
        let pointer_pressed = ui.input(|i| i.pointer.primary_pressed());
        let press_pos = ui.input(|i| i.pointer.interact_pos());
        if pointer_pressed
            && press_pos.is_some_and(|p| !popup_rect.contains(p) && !anchor.contains(p))
        {
            self.suggestions.close();
            return None;
        }

        let (escape, arrow_down, arrow_up, enter_key) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::Enter),
            )
        });
        if escape {
            self.suggestions.dismissed_query = Some(query);
            self.suggestions.close();
            return None;
        }
        let enabled = vec![true; items.len()];
        if arrow_down {
            self.suggestions.selected =
                step_menu_selection(self.suggestions.selected, &enabled, 1);
        } else if arrow_up {
            self.suggestions.selected =
                step_menu_selection(self.suggestions.selected, &enabled, -1);
        }
        if let Some(sel) = self.suggestions.selected
            && sel >= items.len()
        {
            self.suggestions.selected = Some(items.len() - 1);
        }

        let mut chosen: Option<String> = None;
        egui::Area::new(Id::new("crow_address_suggestions_popup"))
            .order(egui::Order::Foreground)
            .fixed_pos(popup_rect.min)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(popup_rect.size());
                ui.painter().rect_filled(
                    popup_rect.translate(Vec2::new(0.0, 5.0)).expand(2.0),
                    CornerRadius::same(14),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 88),
                );
                ui.painter().rect(
                    popup_rect,
                    CornerRadius::same(13),
                    palette.modal_surface,
                    Stroke::new(1.0_f32, palette.modal_border),
                    StrokeKind::Inside,
                );
                let mut y = popup_rect.top() + pad;
                for (idx, item) in items.iter().enumerate() {
                    let row_rect = Rect::from_min_size(
                        Pos2::new(popup_rect.left() + pad, y),
                        Vec2::new(popup_rect.width() - pad * 2.0, row_h),
                    );
                    let resp = ui.interact(
                        row_rect,
                        Id::new(("crow_suggest_row", idx)),
                        Sense::click(),
                    );
                    let hovered = resp.hovered();
                    if pointer_moved && hovered {
                        self.suggestions.selected = Some(idx);
                    }
                    let selected = self.suggestions.selected == Some(idx);
                    if hovered || selected {
                        ui.painter()
                            .rect_filled(row_rect, CornerRadius::same(8), palette.hover);
                    }
                    if selected {
                        ui.painter().rect_stroke(
                            row_rect,
                            CornerRadius::same(8),
                            Stroke::new(1.0_f32, theme::rgba_mix(palette.blue, 140)),
                            StrokeKind::Inside,
                        );
                    }

                    let icon_center = Pos2::new(row_rect.left() + 16.0, row_rect.center().y);
                    match item.kind {
                        suggestions::SuggestionKind::Bookmark => {
                            if let Some(tex) = self.favicon_id_for_url(&item.target) {
                                ui.painter().image(
                                    tex,
                                    Rect::from_center_size(icon_center, Vec2::splat(14.0)),
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                bookmarks_ui::paint_star_icon(
                                    ui.painter(),
                                    icon_center,
                                    5.2,
                                    true,
                                    palette.blue,
                                );
                            }
                        }
                        suggestions::SuggestionKind::History => {
                            if let Some(tex) = self.favicon_id_for_url(&item.target) {
                                ui.painter().image(
                                    tex,
                                    Rect::from_center_size(icon_center, Vec2::splat(14.0)),
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                paint_browser_icon(
                                    ui.painter(),
                                    Rect::from_center_size(icon_center, Vec2::splat(14.5)),
                                    BrowserIcon::Tab,
                                    palette.muted,
                                );
                            }
                        }
                        suggestions::SuggestionKind::Search => {
                            paint_browser_icon(
                                ui.painter(),
                                Rect::from_center_size(icon_center, Vec2::splat(14.0)),
                                BrowserIcon::Search,
                                palette.muted,
                            );
                        }
                    }

                    let max_chars = (((row_rect.width() - 42.0) / 7.2).floor() as usize).max(10);
                    ui.painter().text(
                        Pos2::new(row_rect.left() + 32.0, row_rect.center().y - 7.0),
                        Align2::LEFT_CENTER,
                        truncate(&item.label, max_chars),
                        FontId::proportional(12.5),
                        palette.text,
                    );
                    ui.painter().text(
                        Pos2::new(row_rect.left() + 32.0, row_rect.center().y + 8.0),
                        Align2::LEFT_CENTER,
                        truncate(&item.subtitle, max_chars + 4),
                        FontId::proportional(10.5),
                        palette.faint,
                    );

                    if resp.clicked() || (enter_key && selected) {
                        chosen = Some(item.target.clone());
                    }
                    let _ = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    y += row_h;
                }
            });

        if chosen.is_some() {
            self.suggestions.close();
            self.suggestions.dismissed_query = None;
        }
        chosen
    }

    fn spawn_update_check(&mut self) {
        self.update_status = update_check::UpdateCheckStatus::Checking;
        let tx = self.update_tx.clone();
        self.runtime.spawn(async move {
            let status = update_check::check_for_update(env!("CARGO_PKG_VERSION")).await;
            let _ = tx.send(status);
        });
    }

    fn receive_favicons(&mut self, ctx: &egui::Context) {
        while let Ok((host, image)) = self.favicon_rx.try_recv() {
            self.favicons_in_flight.remove(&host);
            if let Some(color_image) = image {
                if self.favicons.len() >= 256 {
                    self.favicons.clear();
                }
                let tex = ctx.load_texture(
                    format!("crow_favicon_{host}"),
                    color_image,
                    egui::TextureOptions::LINEAR
                        .with_mipmap_mode(Some(egui::TextureFilter::Linear)),
                );
                self.favicons.insert(host, tex);
            }
        }
    }

    fn request_favicon_for_tab(&mut self, client: BrowserClient, url: &str) {
        let Some(host) = site_key_from_url(url) else {
            return;
        };
        if self.favicons.contains_key(&host) || !self.favicons_in_flight.insert(host.clone()) {
            return;
        }
        let http = self.favicon_http.clone();
        let page_url = url.to_owned();
        let tx = self.favicon_tx.clone();
        self.runtime.spawn(async move {
            let img = favicons::fetch_favicon_for_page(&client, &http, &page_url).await;
            let _ = tx.send((host, img));
        });
    }

    fn favicon_id_for_url(&self, url: &str) -> Option<egui::TextureId> {
        site_key_from_url(url)
            .and_then(|host| self.favicons.get(&host))
            .map(egui::TextureHandle::id)
    }

    fn receive_update_status(&mut self) {
        while let Ok(status) = self.update_rx.try_recv() {
            self.update_status = status;
        }
    }

    fn receive_print_toasts(&mut self) {
        while let Ok(message) = self.print_toast_rx.try_recv() {
            self.show_toast(message);
        }
    }

    fn print_tab(&mut self, tab_id: u64) {
        let Some(tab) = self.tabs.iter().find(|t| t.tab_id == tab_id) else {
            return;
        };
        if tab.is_home || self.bookmarks_page.open {
            self.show_toast("Open a web page to print");
            return;
        }
        let default_name = sanitize_pdf_filename(&tab.observed_title, &tab.address);
        let client = tab.page.client.clone();
        let tx = self.print_toast_tx.clone();
        let start_dir = self.host.download_dir.clone();
        self.runtime.spawn(async move {
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_directory(&start_dir)
                .set_file_name(&default_name)
                .add_filter("PDF document", &["pdf"])
                .save_file()
                .await
            else {
                return;
            };
            let path = file.path().to_path_buf();
            match client.print_to_pdf().await {
                Ok(bytes) => match tokio::fs::write(&path, bytes).await {
                    Ok(()) => {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("page.pdf");
                        let _ = tx.send(format!("Saved PDF: {name}"));
                    }
                    Err(error) => {
                        let _ = tx.send(format!("Could not save PDF: {error}"));
                    }
                },
                Err(error) => {
                    let _ = tx.send(format!("Print failed: {error}"));
                }
            }
        });
    }

    fn set_fullscreen(&mut self, ctx: &egui::Context, fullscreen: bool) {
        if self.is_fullscreen == fullscreen {
            return;
        }
        self.is_fullscreen = fullscreen;
        self.fullscreen_entered_at = fullscreen.then(Instant::now);
        if fullscreen {
            self.engine_menu = None;
            self.tab_menu = None;
            self.bookmark_editor = None;
            self.downloads_panel_open = false;
            self.zoom_popover = None;
            self.suggestions.close();
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(fullscreen));
    }

    fn receive_find_results(&mut self) {
        while let Ok(msg) = self.find_rx.try_recv() {
            if self.find_bar.open
                && self.find_bar.last_tab_id == Some(msg.tab_id)
                && msg.seq == self.find_bar.seq
            {
                self.find_bar.counts = msg.counts;
            }
        }
    }

    fn run_find_search(&mut self) {
        let tab = self.active_tab();
        if tab.is_home {
            self.find_bar.counts = FindMatchCount::default();
            return;
        }
        let tab_id = tab.tab_id;
        let client = tab.page.client.clone();
        let query = self.find_bar.query.clone();
        self.find_bar.last_sent_query = query.clone();
        self.find_bar.last_tab_id = Some(tab_id);
        self.find_bar.seq = self.find_bar.seq.wrapping_add(1);
        let seq = self.find_bar.seq;
        let tx = self.find_tx.clone();
        self.runtime.spawn(async move {
            let counts = if query.is_empty() {
                let _ = client.find_clear().await;
                FindMatchCount::default()
            } else {
                client.find_in_page(&query).await.unwrap_or_default()
            };
            let _ = tx.send(FindResultMsg {
                tab_id,
                seq,
                counts,
            });
        });
    }

    fn step_find_match(&mut self, delta: i32) {
        let tab = self.active_tab();
        if tab.is_home || self.find_bar.query.is_empty() {
            return;
        }
        if self.find_bar.query != self.find_bar.last_sent_query
            || self.find_bar.last_tab_id != Some(tab.tab_id)
        {
            self.run_find_search();
            return;
        }
        let tab_id = tab.tab_id;
        let client = tab.page.client.clone();
        self.find_bar.seq = self.find_bar.seq.wrapping_add(1);
        let seq = self.find_bar.seq;
        let tx = self.find_tx.clone();
        self.runtime.spawn(async move {
            let counts = client.find_step(delta).await.unwrap_or_default();
            let _ = tx.send(FindResultMsg {
                tab_id,
                seq,
                counts,
            });
        });
    }

    fn close_find_bar(&mut self) {
        if !self.find_bar.open {
            return;
        }
        self.find_bar.open = false;
        self.find_bar.counts = FindMatchCount::default();
        self.find_bar.last_sent_query.clear();
        if let Some(tab_id) = self.find_bar.last_tab_id.take()
            && let Some(tab) = self.tabs.iter().find(|t| t.tab_id == tab_id)
        {
            let client = tab.page.client.clone();
            self.runtime.spawn(async move {
                let _ = client.find_clear().await;
            });
        }
    }

    fn draw_find_bar(&mut self, ui: &mut egui::Ui, page_rect: Rect, palette: &Palette) {
        if !self.find_bar.open || self.active_tab().is_home || self.bookmarks_page.open {
            return;
        }
        let active_tab_id = self.active_tab().tab_id;
        if self.find_bar.last_tab_id != Some(active_tab_id) {
            if !self.find_bar.query.is_empty() {
                self.run_find_search();
            } else {
                self.find_bar.last_tab_id = Some(active_tab_id);
                self.find_bar.counts = FindMatchCount::default();
            }
        }

        let bar_w = (page_rect.width() - 28.0).clamp(240.0, 360.0);
        let bar_h = 40.0;
        let bar_rect = Rect::from_min_size(
            Pos2::new(page_rect.right() - bar_w - 14.0, page_rect.top() + 14.0),
            Vec2::new(bar_w, bar_h),
        );

        ui.painter().rect_filled(
            bar_rect.translate(Vec2::new(0.0, 4.0)).expand(2.0),
            CornerRadius::same(13),
            Color32::from_rgba_unmultiplied(0, 0, 0, 84),
        );
        ui.painter().rect(
            bar_rect,
            CornerRadius::same(12),
            palette.modal_surface,
            Stroke::new(1.0_f32, palette.modal_border),
            StrokeKind::Inside,
        );
        let _shield = ui.interact(bar_rect, Id::new("crow_find_bar_shield"), Sense::click());

        let close_rect = Rect::from_center_size(
            Pos2::new(bar_rect.right() - 18.0, bar_rect.center().y),
            Vec2::splat(24.0),
        );
        let next_rect = Rect::from_center_size(
            Pos2::new(close_rect.left() - 15.0, bar_rect.center().y),
            Vec2::splat(24.0),
        );
        let prev_rect = Rect::from_center_size(
            Pos2::new(next_rect.left() - 15.0, bar_rect.center().y),
            Vec2::splat(24.0),
        );

        let count_text = format_find_count(&self.find_bar.query, self.find_bar.counts);
        let count_font = FontId::proportional(11.5);
        let count_color = if !self.find_bar.query.is_empty() && self.find_bar.counts.total == 0 {
            palette.danger
        } else {
            palette.muted
        };
        let count_w = if count_text.is_empty() {
            0.0
        } else {
            ui.painter()
                .layout_no_wrap(count_text.clone(), count_font.clone(), count_color)
                .size()
                .x
                + 10.0
        };
        let count_right = prev_rect.left() - 6.0;
        if !count_text.is_empty() {
            ui.painter().text(
                Pos2::new(count_right, bar_rect.center().y),
                Align2::RIGHT_CENTER,
                count_text,
                count_font,
                count_color,
            );
        }

        let input_id = Id::new("crow_find_input");
        let input_rect = Rect::from_min_max(
            Pos2::new(bar_rect.left() + 12.0, bar_rect.top() + 7.0),
            Pos2::new((count_right - count_w - 4.0).max(bar_rect.left() + 80.0), bar_rect.bottom() - 7.0),
        );
        let edit = ui.put(
            input_rect,
            egui::TextEdit::singleline(&mut self.find_bar.query)
                .id(input_id)
                .font(FontId::proportional(13.0))
                .text_color(palette.text)
                .horizontal_align(Align::Min)
                .vertical_align(Align::Center)
                .hint_text(egui::RichText::new("Find in page…").color(palette.faint))
                .desired_width(input_rect.width())
                .frame(false)
                .margin(egui::Margin::symmetric(0, 0)),
        );
        if self.find_bar.focus_requested {
            edit.request_focus();
            let mut state = egui::widgets::text_edit::TextEditState::load(ui.ctx(), input_id)
                .unwrap_or_default();
            let len = self.find_bar.query.chars().count();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(len),
            )));
            state.store(ui.ctx(), input_id);
            self.find_bar.focus_requested = false;
        }
        if self.find_bar.query != self.find_bar.last_sent_query {
            self.run_find_search();
        }

        let (enter, shift, escape) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Enter),
                i.modifiers.shift,
                i.key_pressed(egui::Key::Escape),
            )
        });
        let has_matches = self.find_bar.counts.total > 0;
        let mut step_delta = 0_i32;
        if (edit.has_focus() || edit.lost_focus()) && enter {
            step_delta = if shift { -1 } else { 1 };
        }

        let prev_resp = ui.interact(prev_rect, Id::new("crow_find_prev"), Sense::click());
        if prev_resp.hovered() && has_matches {
            ui.painter()
                .rect_filled(prev_rect, CornerRadius::same(6), palette.hover);
        }
        paint_chevron_vertical(
            ui.painter(),
            prev_rect.center(),
            4.2,
            true,
            if !has_matches {
                palette.faint
            } else if prev_resp.hovered() {
                palette.text
            } else {
                palette.muted
            },
        );
        if prev_resp.clicked() && has_matches {
            step_delta = -1;
        }
        let _ = prev_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Previous match (Shift+Enter)");

        let next_resp = ui.interact(next_rect, Id::new("crow_find_next"), Sense::click());
        if next_resp.hovered() && has_matches {
            ui.painter()
                .rect_filled(next_rect, CornerRadius::same(6), palette.hover);
        }
        paint_chevron_vertical(
            ui.painter(),
            next_rect.center(),
            4.2,
            false,
            if !has_matches {
                palette.faint
            } else if next_resp.hovered() {
                palette.text
            } else {
                palette.muted
            },
        );
        if next_resp.clicked() && has_matches {
            step_delta = 1;
        }
        let _ = next_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Next match (Enter)");

        let close_resp = ui.interact(close_rect, Id::new("crow_find_close"), Sense::click());
        if close_resp.hovered() {
            ui.painter()
                .rect_filled(close_rect, CornerRadius::same(6), palette.hover);
        }
        paint_browser_icon(
            ui.painter(),
            Rect::from_center_size(close_rect.center(), Vec2::splat(11.5)),
            BrowserIcon::Close,
            if close_resp.hovered() {
                palette.text
            } else {
                palette.muted
            },
        );
        let close_clicked = close_resp.clicked();
        let _ = close_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Close find bar (Esc)");

        if escape || close_clicked {
            self.close_find_bar();
        } else if step_delta != 0 {
            self.step_find_match(step_delta);
        }
    }

    fn finalize_staged_download(&self, guid: &str, dest: &std::path::Path) -> std::io::Result<()> {
        let staged = self.host.staging_download_dir.join(guid);
        if !staged.exists() {
            return Ok(());
        }
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if std::fs::rename(&staged, dest).is_err() {
            std::fs::copy(&staged, dest)?;
            let _ = std::fs::remove_file(&staged);
        }
        Ok(())
    }

    fn approve_pending_download(&mut self, guid: &str, dest: PathBuf) {
        let Some(pos) = self
            .pending_download_prompts
            .iter()
            .position(|p| p.guid == guid)
        else {
            return;
        };
        let prompt = self.pending_download_prompts.remove(pos);
        let filename = dest
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| prompt.filename.clone());
        let state = if prompt.completed_in_staging {
            if let Err(err) = self.finalize_staged_download(&prompt.guid, &dest) {
                eprintln!("Could not save staged download: {err}");
                DownloadState::Failed
            } else {
                DownloadState::Done
            }
        } else {
            self.approved_downloads
                .insert(prompt.guid.clone(), dest.clone());
            DownloadState::InProgress
        };
        let dest_str = dest.to_string_lossy().into_owned();
        if state == DownloadState::Done && !self.downloads_panel_open {
            self.downloads_unseen_complete = true;
        }
        self.downloads.push(DownloadRecord {
            guid: prompt.guid,
            url: prompt.url,
            filename: filename.clone(),
            path: Some(dest_str),
            state,
            received_bytes: prompt.received_bytes,
            total_bytes: prompt.total_bytes,
            started_at: now_unix(),
            error: (state == DownloadState::Failed)
                .then(|| "Could not save file to destination".into()),
        });
        self.downloads_dirty = true;
        self.show_toast(if state == DownloadState::Done {
            format!("Saved {filename}")
        } else {
            format!("Downloading {filename}")
        });
    }

    fn reject_pending_download(&mut self, guid: &str) {
        self.pending_download_prompts.retain(|p| p.guid != guid);
        self.approved_downloads.remove(guid);
        let staged = self.host.staging_download_dir.join(guid);
        let _ = std::fs::remove_file(staged);
        let guid_owned = guid.to_owned();
        let client = self.active_tab().page.client.clone();
        self.runtime.spawn(async move {
            let _ = client.cancel_download(&guid_owned).await;
        });
    }

    fn receive_save_as_results(&mut self) {
        let mut results = Vec::new();
        while let Ok(res) = self.save_as_rx.try_recv() {
            results.push(res);
        }
        for res in results {
            match res.dest {
                Some(dest) => self.approve_pending_download(&res.guid, dest),
                None => self.reject_pending_download(&res.guid),
            }
        }
    }

    fn receive_permission_events(&mut self) {
        let mut incoming = Vec::new();
        while let Ok(ev) = self.permission_rx.try_recv() {
            incoming.push(ev);
        }
        for ev in incoming {
            let decision = effective_permission(
                &ev.origin,
                ev.permission,
                &self.site_permissions,
                &self.settings.permission_defaults,
            );
            match decision {
                PermissionDecision::Allow => {
                    self.resolve_permission_event(&ev, true);
                }
                PermissionDecision::Block => {
                    self.resolve_permission_event(&ev, false);
                }
                PermissionDecision::Ask => {
                    self.pending_permission_prompts.push(ev);
                }
            }
        }
    }

    fn resolve_permission_event(&self, ev: &PermissionPromptEvent, granted: bool) {
        let client = self
            .tabs
            .iter()
            .find(|t| t.page.target_id == ev.target_id)
            .map(|t| t.page.client.clone())
            .unwrap_or_else(|| self.active_tab().page.client.clone());
        let origin = ev.origin.clone();
        let perm = ev.permission;
        let req_id = ev.request_id;
        let ctx_id = ev.context_id;
        self.runtime.spawn(async move {
            let setting = if granted { "granted" } else { "denied" };
            let _ = client.set_site_permission(&origin, perm, setting).await;
            client.resolve_permission_request(req_id, ctx_id, granted).await;
        });
    }

    fn set_site_permission_decision(
        &mut self,
        origin: String,
        permission: SitePermission,
        decision: PermissionDecision,
    ) {
        if decision == PermissionDecision::Ask {
            if let Some(map) = self.site_permissions.get_mut(&origin) {
                map.remove(&permission);
                if map.is_empty() {
                    self.site_permissions.remove(&origin);
                }
            }
        } else {
            self.site_permissions
                .entry(origin.clone())
                .or_default()
                .insert(permission, decision);
        }
        self.state_dirty = true;
        let client = self.active_tab().page.client.clone();
        let setting = match decision {
            PermissionDecision::Allow => "granted",
            PermissionDecision::Block | PermissionDecision::Ask => "denied",
        };
        self.runtime.spawn(async move {
            let _ = client.set_site_permission(&origin, permission, setting).await;
        });
    }

    fn receive_download_events(&mut self) {
        let mut events = Vec::new();
        while let Ok(event) = self.download_rx.try_recv() {
            events.push(event);
        }
        for event in events {
            match event {
                DownloadEvent::WillBegin {
                    guid,
                    url,
                    suggested_filename,
                } => {
                    let raw_name = if suggested_filename.trim().is_empty() {
                        url.split('/')
                            .next_back()
                            .and_then(|s| s.split('?').next())
                            .filter(|s| !s.is_empty())
                            .unwrap_or("download")
                            .to_owned()
                    } else {
                        suggested_filename
                    };
                    let filename = sanitize_download_filename(&raw_name);
                    let origin = browser::origin_from_url(&url)
                        .or_else(|| browser::origin_from_url(&self.active_tab().address))
                        .unwrap_or_else(|| "this site".to_owned());
                    let decision = effective_permission(
                        &origin,
                        SitePermission::Downloads,
                        &self.site_permissions,
                        &self.settings.permission_defaults,
                    );
                    match decision {
                        PermissionDecision::Block => {
                            let staged = self.host.staging_download_dir.join(&guid);
                            let _ = std::fs::remove_file(staged);
                            let client = self.active_tab().page.client.clone();
                            self.runtime.spawn(async move {
                                let _ = client.cancel_download(&guid).await;
                            });
                            self.show_toast(format!("Blocked download from {origin}"));
                        }
                        PermissionDecision::Allow => {
                            let dest =
                                unique_destination_path(&self.host.download_dir, &filename);
                            self.approved_downloads.insert(guid.clone(), dest.clone());
                            self.downloads.push(DownloadRecord {
                                guid,
                                url,
                                filename: dest
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .map(str::to_owned)
                                    .unwrap_or(filename),
                                path: Some(dest.to_string_lossy().into_owned()),
                                state: DownloadState::InProgress,
                                received_bytes: 0,
                                total_bytes: 0,
                                started_at: now_unix(),
                                error: None,
                            });
                            self.downloads_dirty = true;
                        }
                        PermissionDecision::Ask => {
                            self.pending_download_prompts.push(PendingDownloadPrompt {
                                guid,
                                origin,
                                url,
                                filename,
                                received_bytes: 0,
                                total_bytes: 0,
                                completed_in_staging: false,
                            });
                        }
                    }
                }
                DownloadEvent::Progress {
                    guid,
                    state,
                    received_bytes,
                    total_bytes,
                } => {
                    if let Some(prompt) = self
                        .pending_download_prompts
                        .iter_mut()
                        .find(|p| p.guid == guid)
                    {
                        prompt.received_bytes = received_bytes;
                        if total_bytes > 0 {
                            prompt.total_bytes = total_bytes;
                        }
                        if state == DownloadState::Done {
                            prompt.completed_in_staging = true;
                        } else if state == DownloadState::Failed {
                            let staged = self.host.staging_download_dir.join(&guid);
                            let _ = std::fs::remove_file(staged);
                            self.pending_download_prompts.retain(|p| p.guid != guid);
                        }
                        continue;
                    }
                    let mut final_state = state;
                    if state == DownloadState::Done
                        && let Some(dest) = self.approved_downloads.remove(&guid)
                        && let Err(err) = self.finalize_staged_download(&guid, &dest)
                    {
                        eprintln!("Could not move completed download: {err}");
                        final_state = DownloadState::Failed;
                    } else if state == DownloadState::Failed {
                        self.approved_downloads.remove(&guid);
                        let staged = self.host.staging_download_dir.join(&guid);
                        let _ = std::fs::remove_file(staged);
                    }
                    if let Some(record) = self.downloads.iter_mut().find(|d| d.guid == guid) {
                        let was_in_progress = record.state == DownloadState::InProgress;
                        record.state = final_state;
                        record.received_bytes = received_bytes;
                        if total_bytes > 0 {
                            record.total_bytes = total_bytes;
                        }
                        if final_state == DownloadState::Failed && record.error.is_none() {
                            record.error = Some("Canceled or failed".into());
                        }
                        if was_in_progress
                            && final_state == DownloadState::Done
                            && !self.downloads_panel_open
                        {
                            self.downloads_unseen_complete = true;
                        }
                        self.downloads_dirty = true;
                    }
                }
            }
        }
    }

    fn receive_tab_messages(&mut self) {
        while let Ok(message) = self.tab_message_rx.try_recv() {
            match message {
                TabMessage::Created { purpose, result } => match (purpose, result) {
                    (
                        TabCreationPurpose::NewTab {
                            tab_id,
                            navigate_to,
                            activate,
                            insert_at,
                            pinned,
                            folder_id,
                        },
                        Ok(page),
                    ) => {
                        let mut ui_tab = BrowserTabUi::new(tab_id, page);
                        ui_tab.pinned = pinned;
                        ui_tab.folder_id = if pinned {
                            None
                        } else {
                            folder_id.filter(|id| {
                                self.tab_folders.iter().any(|folder| folder.id == *id)
                            })
                        };
                        if insert_at.is_some() {
                            ui_tab.appeared_at = Some(Instant::now());
                        }
                        if let Some(url) = navigate_to {
                            ui_tab.address = url.clone();
                            ui_tab.address_input = compact_address(&url);
                            ui_tab.is_home = false;
                            ui_tab.zoom = self.zoom_for_url(&url);
                            if site_key_from_url(&url)
                                .is_some_and(|key| self.muted_sites.contains(&key))
                            {
                                ui_tab.page.client.set_tab_muted(true);
                                if let Ok(mut snap) = ui_tab.page.snapshot.try_write() {
                                    snap.muted = true;
                                }
                            }
                            ui_tab.record_visited_url(&url);
                            let client = ui_tab.page.client.clone();
                            self.runtime.spawn(async move {
                                let _ = client
                                    .request("Page.navigate", serde_json::json!({ "url": url }))
                                    .await;
                            });
                        }
                        if let Some(index) = insert_at {
                            let min_idx = if pinned { 0 } else { self.pinned_tab_count() };
                            let index = index.clamp(min_idx, self.tabs.len());
                            self.tabs.insert(index, ui_tab);
                            if activate {
                                self.active_tab = index;
                            } else if index <= self.active_tab {
                                self.active_tab += 1;
                            }
                        } else {
                            let insert_pos = if pinned {
                                self.pinned_tab_count()
                            } else {
                                self.tabs.len()
                            };
                            self.tabs.insert(insert_pos, ui_tab);
                            if activate {
                                self.active_tab = insert_pos;
                            } else if insert_pos <= self.active_tab {
                                self.active_tab += 1;
                            }
                        }
                        self.state_dirty = true;
                    }
                    (
                        TabCreationPurpose::ReplaceLast {
                            old_target_id,
                            tab_id,
                        },
                        Ok(page),
                    ) => {
                        self.replacement_pending = false;
                        if let Some(tab) = self
                            .tabs
                            .iter_mut()
                            .find(|tab| tab.page.target_id == old_target_id)
                        {
                            tab.is_closing = true;
                            tab.closing_started_at = Some(Instant::now());
                            tab.close_confirmed = false;
                        }
                        self.close_target(old_target_id);
                        let mut ui_tab = BrowserTabUi::new(tab_id, page);
                        ui_tab.appeared_at = Some(Instant::now());
                        self.tabs.push(ui_tab);
                        self.active_tab = self.tabs.len() - 1;
                        self.state_dirty = true;
                    }
                    (
                        TabCreationPurpose::ReplaceDetached {
                            old_tab_id,
                            tab_id,
                        },
                        Ok(page),
                    ) => {
                        if let Some(index) = self.tabs.iter().position(|tab| tab.tab_id == old_tab_id)
                        {
                            let old_target_id = self.tabs[index].page.target_id.clone();
                            if self.screencast_target.as_deref() == Some(old_target_id.as_str()) {
                                self.tabs[index]
                                    .page
                                    .client
                                    .send("Page.stopScreencast", serde_json::json!({}));
                                if let Some(task) = self.frame_decode_task.take() {
                                    task.abort();
                                }
                                self.screencast_target = None;
                            }
                            self.tabs.remove(index);
                            if index < self.active_tab {
                                self.active_tab -= 1;
                            } else if index == self.active_tab {
                                self.active_tab = index.min(self.tabs.len().saturating_sub(1));
                            }
                        }
                        let mut ui_tab = BrowserTabUi::new(tab_id, page);
                        ui_tab.appeared_at = Some(Instant::now());
                        self.tabs.insert(0, ui_tab);
                        self.active_tab = 0;
                        self.detaching_tab_id = None;
                        self.handoff_in_flight = None;
                        self.state_dirty = true;
                    }
                    (TabCreationPurpose::NewTab { .. }, Err(error)) => {
                        eprintln!("Could not create tab: {error}");
                    }
                    (TabCreationPurpose::ReplaceLast { .. }, Err(error)) => {
                        self.replacement_pending = false;
                        eprintln!("Could not create tab: {error}");
                    }
                    (TabCreationPurpose::ReplaceDetached { .. }, Err(error)) => {
                        self.detaching_tab_id = None;
                        self.handoff_in_flight = None;
                        eprintln!("Could not create replacement tab: {error}");
                        self.show_toast("Could not detach tab: new tab failed");
                    }
                },
                TabMessage::Adopted {
                    tab_id,
                    drop_y,
                    result,
                    respond,
                } => {
                    let response = match result {
                        Ok(page) => {
                            if self.adopt_in_flight > 0 {
                                self.adopt_in_flight -= 1;
                            }
                            let insert_idx = drop_y
                                .zip(self.window_origin)
                                .map(|(global_y, origin)| {
                                    self.drop_insertion_index(global_y - origin.y)
                                })
                                .unwrap_or(0)
                                .min(self.tabs.len());
                            let mut ui_tab = BrowserTabUi::new(tab_id, page);
                            ui_tab.appeared_at = Some(Instant::now());
                            self.tabs.insert(insert_idx, ui_tab);
                            self.active_tab = insert_idx;
                            self.state_dirty = true;
                            self.request_window_focus = true;
                            multiwindow::IpcResponse::ok()
                        }
                        Err(error) => {
                            if self.adopt_in_flight > 0 {
                                self.adopt_in_flight -= 1;
                            }
                            eprintln!("Could not adopt tab: {error}");
                            multiwindow::IpcResponse::error(error)
                        }
                    };
                    let _ = respond.send(response);
                }
                TabMessage::Closed { target_id, result } => match result {
                    Ok(()) => {
                        if let Some(tab) = self
                            .tabs
                            .iter_mut()
                            .find(|tab| tab.page.target_id == target_id)
                        {
                            tab.close_confirmed = true;
                            self.state_dirty = true;
                        }
                    }
                    Err(error) => {
                        if let Some(tab) = self
                            .tabs
                            .iter_mut()
                            .find(|tab| tab.page.target_id == target_id)
                        {
                            tab.is_closing = false;
                            tab.closing_started_at = None;
                            tab.close_confirmed = false;
                        }
                        eprintln!("Could not close tab: {error}");
                    }
                },
                TabMessage::TabCookiesCaptured { tab_id, cookies } => {
                    if let Some(tab) = self.tabs.iter_mut().find(|t| t.tab_id == tab_id) {
                        for cookie in cookies {
                            tab.created_cookies.insert(cookie.key());
                        }
                    }
                }
                TabMessage::AllCookiesLoaded(cookies) => {
                    self.cookies = cookies;
                    self.cookies_loading = false;
                }
            }
        }
    }

    fn sidebar_hit_rect_for(&self, screen: Rect, progress: f32) -> Rect {
        let width = self.sidebar_width_for(screen);
        match self.settings.sidebar_side {
            SidebarSide::Right => Rect::from_min_max(
                Pos2::new(
                    screen.right() - MAIN_PANEL_GAP - width * progress.clamp(0.0, 1.0),
                    screen.top(),
                ),
                screen.right_bottom(),
            ),
            SidebarSide::Left => Rect::from_min_max(
                screen.left_top(),
                Pos2::new(
                    screen.left() + MAIN_PANEL_GAP + width * progress.clamp(0.0, 1.0),
                    screen.bottom(),
                ),
            ),
        }
    }

    fn global_sidebar_rect(&self) -> Option<Rect> {
        let origin = self.window_origin?;
        let local = self.own_sidebar_hit_local?;
        Some(local.translate(origin.to_vec2()))
    }

    fn stop_streaming_target_for(&mut self, tab_id: u64) {
        let Some(target_id) = self
            .tabs
            .iter()
            .find(|tab| tab.tab_id == tab_id)
            .map(|tab| tab.page.target_id.clone())
        else {
            return;
        };
        if self.screencast_target.as_deref() == Some(target_id.as_str()) {
            if let Some(tab) = self.tabs.iter().find(|tab| tab.tab_id == tab_id) {
                tab.page.client.send("Page.stopScreencast", serde_json::json!({}));
            }
            if let Some(task) = self.frame_decode_task.take() {
                task.abort();
            }
            self.screencast_target = None;
        }
    }

    fn drop_insertion_index(&self, local_y: f32) -> usize {
        for (idx, center_y) in self.last_tab_row_centers.iter().enumerate() {
            if local_y < *center_y {
                return idx;
            }
        }
        self.last_tab_row_centers.len().min(self.tabs.len())
    }

    fn finish_transfer_out(&mut self, tab_id: u64, close_if_last: bool) {
        let Some(target_id) = self
            .tabs
            .iter()
            .find(|tab| tab.tab_id == tab_id)
            .map(|tab| tab.page.target_id.clone())
        else {
            return;
        };
        self.transferred_out_targets.insert(target_id);
        if self.tabs.len() > 1 {
            self.stop_streaming_target_for(tab_id);
            if let Some(index) = self.tabs.iter().position(|tab| tab.tab_id == tab_id) {
                self.tabs.remove(index);
                if index < self.active_tab {
                    self.active_tab -= 1;
                } else if index == self.active_tab {
                    self.active_tab = index.min(self.tabs.len().saturating_sub(1));
                }
                self.tab_row_anim.remove(&tab_id);
                self.state_dirty = true;
            }
        } else if close_if_last {
            self.stop_streaming_target_for(tab_id);
            self.close_window_requested = true;
        } else {
            let new_tab_id = self.alloc_tab_id();
            self.detaching_tab_id = Some(tab_id);
            self.handoff_in_flight = Some(tab_id);
            self.spawn_new_tab(TabCreationPurpose::ReplaceDetached {
                old_tab_id: tab_id,
                tab_id: new_tab_id,
            });
        }
    }

    fn detach_tab_to_new_window(&mut self, tab_id: u64) {
        if self.is_private {
            self.show_toast("Private tabs stay isolated in this private window");
            return;
        }
        let Some(tab) = self.tabs.iter().find(|tab| tab.tab_id == tab_id) else {
            return;
        };
        let target_id = tab.page.target_id.clone();
        let url = if tab.observed_url.is_empty() || tab.observed_url == "about:blank" {
            if tab.address.is_empty() {
                "about:blank".to_owned()
            } else {
                tab.address.clone()
            }
        } else {
            tab.observed_url.clone()
        };
        let title = if tab.observed_title.is_empty() {
            tab_display_title(tab)
        } else {
            tab.observed_title.clone()
        };
        match multiwindow::spawn_detached_window(&target_id, &url, &title) {
            Ok(child) => {
                self.spawned_children.push(child);
                self.finish_transfer_out(tab_id, false);
            }
            Err(error) => {
                eprintln!("Could not open new Crow window: {error:#}");
                self.show_toast(format!("Could not open new window: {error}"));
            }
        }
    }

    fn send_tab_to_window(
        &mut self,
        tab_id: u64,
        target: &multiwindow::WindowEntry,
        drop_y: Option<f32>,
    ) {
        let Some(tab) = self.tabs.iter().find(|tab| tab.tab_id == tab_id) else {
            return;
        };
        let target_id = tab.page.target_id.clone();
        let url = if tab.observed_url.is_empty() || tab.observed_url == "about:blank" {
            if tab.address.is_empty() {
                "about:blank".to_owned()
            } else {
                tab.address.clone()
            }
        } else {
            tab.observed_url.clone()
        };
        let title = if tab.observed_title.is_empty() {
            tab_display_title(tab)
        } else {
            tab.observed_title.clone()
        };
        let request = multiwindow::IpcRequest::Adopt {
            token: target.token.clone(),
            source_pid: std::process::id(),
            origin: self.host.origin().to_owned(),
            target_id,
            url,
            title,
            drop_y,
        };
        let port = target.port;
        let sender = self.handoff_tx.clone();
        self.handoff_in_flight = Some(tab_id);
        self.runtime.spawn_blocking(move || {
            let result = multiwindow::send_adopt(port, &request).map_err(|error| error.to_string());
            let _ = sender.send(HandoffResult { tab_id, result });
        });
    }

    fn cancel_tab_drag(&mut self, drag: TabDragState) {
        drag.cursor_stop.store(true, AtomicOrdering::Relaxed);
        multiwindow::clear_drag_session(std::process::id());
        self.drag_session_written = false;
        self.external_drop_hover = false;
        self.external_drop_local_y = None;
        self.hovering_peer_sidebar = false;
        self.tab_row_anim
            .insert(drag.tab_id, drag.last_ghost_center_y);
    }

    fn finish_tab_drag(
        &mut self,
        drag: TabDragState,
        release_local: Option<Pos2>,
        release_global: Option<Pos2>,
        sidebar_hit: Rect,
    ) {
        drag.cursor_stop.store(true, AtomicOrdering::Relaxed);
        multiwindow::clear_drag_session(std::process::id());
        self.drag_session_written = false;
        self.external_drop_hover = false;
        self.external_drop_local_y = None;
        self.hovering_peer_sidebar = false;
        let tab_id = drag.tab_id;
        let settle_y = drag.last_ghost_center_y;
        let folder_drop_target = drag.folder_drop_target;

        let inside_own_sidebar =
            if let (Some(global), Some(origin)) = (release_global, self.window_origin) {
                let local = Pos2::new(global.x - origin.x, global.y - origin.y);
                sidebar_hit.contains(local)
            } else {
                release_local.is_some_and(|point| sidebar_hit.contains(point))
            };
        if inside_own_sidebar || self.is_private {
            if let Some(folder_id) = folder_drop_target
                && self.tabs.iter().any(|tab| tab.tab_id == tab_id)
            {
                let folder_name = self
                    .tab_folders
                    .iter()
                    .find(|folder| folder.id == folder_id)
                    .map(|folder| folder.name.clone());
                if let Some(name) = folder_name {
                    self.move_tab_to_folder(tab_id, Some(folder_id));
                    self.show_toast(format!("Moved tab to \"{name}\""));
                }
            }
            self.tab_row_anim.insert(tab_id, settle_y);
            self.state_dirty = true;
            return;
        }
        if self.handoff_in_flight.is_some() || self.detaching_tab_id.is_some() {
            self.tab_row_anim.insert(tab_id, settle_y);
            return;
        }
        if !self.tabs.iter().any(|tab| tab.tab_id == tab_id) {
            return;
        }
        let release_global = release_global.or_else(|| {
            self.window_origin
                .zip(release_local)
                .map(|(origin, local)| origin + local.to_vec2())
        });
        let origin = self.host.origin().to_owned();
        if let Some(point) = release_global {
            let target = multiwindow::live_windows().into_iter().find(|window| {
                window.pid != std::process::id()
                    && window.origin == origin
                    && window.visible
                    && multiwindow::now_ms().saturating_sub(window.timestamp_ms) < 2000
                    && window
                        .sidebar_rect
                        .is_some_and(|rect| rect.contains(point))
            });
            if let Some(target) = target {
                self.send_tab_to_window(tab_id, &target, Some(point.y));
                return;
            }
        }
        // Only detach to a new window when there is more than one tab; a single
        // tab is already in its own window and can still be dropped into another
        // Crow window's sidebar.
        if self.tabs.len() > 1 {
            self.detach_tab_to_new_window(tab_id);
        } else {
            self.tab_row_anim.insert(tab_id, settle_y);
        }
    }

    fn handle_ipc_adopt(&mut self, incoming: multiwindow::IpcIncoming) {
        let multiwindow::IpcRequest::Adopt {
            origin,
            target_id,
            url,
            drop_y,
            ..
        } = incoming.request;
        let tab_id = self.alloc_tab_id();
        let host = self.host.clone();
        let sender = self.tab_message_tx.clone();
        let origin_matches = origin == self.host.origin();
        self.adopt_in_flight += 1;
        self.runtime.spawn(async move {
            let result = if origin_matches {
                host.attach_tab(&target_id)
                    .await
                    .map_err(|error| error.to_string())
            } else {
                match host.new_tab().await {
                    Ok(tab) => {
                        if !url.is_empty() && url != "about:blank" {
                            let _ = tab
                                .client
                                .request("Page.navigate", serde_json::json!({ "url": url }))
                                .await;
                        }
                        Ok(tab)
                    }
                    Err(error) => Err(error.to_string()),
                }
            };
            let _ = sender.send(TabMessage::Adopted {
                tab_id,
                drop_y,
                result,
                respond: incoming.respond,
            });
        });
    }

    fn handle_handoff_result(&mut self, result: HandoffResult) {
        if self.handoff_in_flight == Some(result.tab_id) {
            self.handoff_in_flight = None;
        }
        match result.result {
            Ok(()) => self.finish_transfer_out(result.tab_id, true),
            Err(error) => {
                eprintln!("Could not move tab to another window: {error}");
                self.show_toast(format!("Could not move tab: {error}"));
            }
        }
    }

    fn write_window_registry(&mut self, ctx: &egui::Context, sidebar_progress: f32) {
        let screen = ctx.screen_rect();
        let local_hit = (self.settings.sidebar_visible && sidebar_progress >= 0.99)
            .then(|| self.sidebar_hit_rect_for(screen, sidebar_progress));
        self.own_sidebar_hit_local = local_hit;
        let (window_rect, sidebar_rect) = if let Some(origin) = self.window_origin {
            (
                Some(multiwindow::RectF::from_rect(Rect::from_min_size(
                    origin,
                    screen.size(),
                ))),
                local_hit
                    .map(|rect| rect.translate(origin.to_vec2()))
                    .map(multiwindow::RectF::from_rect),
            )
        } else {
            (None, None)
        };
        let entry = multiwindow::WindowEntry {
            pid: std::process::id(),
            port: self.local_port,
            token: self.local_token.clone(),
            origin: self.host.origin().to_owned(),
            window_rect,
            sidebar_rect,
            visible: self.window_visible,
            timestamp_ms: multiwindow::now_ms(),
        };
        multiwindow::write_window(&entry);
        self.last_registry_write = Instant::now();
    }

    fn drag_pointer_global(&self, ctx: &egui::Context) -> Option<Pos2> {
        if let Some(drag) = &self.tab_drag
            && let Some(pointer) = drag.global_pointer
        {
            return Some(pointer);
        }
        let local = ctx.input(|input| input.pointer.latest_pos())?;
        self.window_origin.map(|origin| origin + local.to_vec2())
    }

    fn sync_multiwindow(&mut self, ctx: &egui::Context, sidebar_progress: f32) {
        if self.is_private {
            if self.last_child_reap.elapsed() >= Duration::from_secs(1) {
                self.last_child_reap = Instant::now();
                self.spawned_children
                    .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
            }
            return;
        }
        if self.drag_watcher_stop.is_none() {
            let wake_ctx = ctx.clone();
            self.drag_watcher_stop = Some(multiwindow::spawn_drag_watcher(
                std::process::id(),
                self.external_drag_signal.clone(),
                move || wake_ctx.request_repaint(),
            ));
        }
        if self.geometry_poller_stop.is_none() {
            self.geometry_poller_stop = Some(multiwindow::spawn_geometry_poller(
                std::process::id(),
                self.geometry_fast_signal.clone(),
                self.geometry_latest.clone(),
            ));
        }
        let external_drag_now = self.external_drag_signal.load(AtomicOrdering::Relaxed);
        self.geometry_fast_signal.store(
            self.tab_drag.is_some() || external_drag_now,
            AtomicOrdering::Relaxed,
        );
        self.last_sidebar_progress = sidebar_progress;
        while let Ok(incoming) = self.ipc_rx.try_recv() {
            self.handle_ipc_adopt(incoming);
        }
        while let Ok(result) = self.handoff_rx.try_recv() {
            self.handle_handoff_result(result);
        }
        if let Some(drag) = &mut self.tab_drag {
            while let Ok(position) = drag.cursor_rx.try_recv() {
                if position.is_some() {
                    drag.global_pointer = position;
                }
            }
            self.drag_global_pointer = drag.global_pointer;
        } else {
            self.drag_global_pointer = None;
        }

        if self.last_child_reap.elapsed() >= Duration::from_secs(2) {
            self.last_child_reap = Instant::now();
            self.spawned_children
                .retain_mut(|child| matches!(child.try_wait(), Ok(None)));
        }

        // Read the latest background-polled geometry without blocking the UI thread.
        let prev_origin = self.window_origin;
        if let Ok(slot) = self.geometry_latest.try_lock()
            && let Some(geometry) = *slot
        {
            self.window_origin = Some(geometry.rect.min);
            self.window_visible = geometry.visible;
        } else if self.window_origin.is_none()
            && let Some(rect) = ctx.input(|input| input.viewport().inner_rect)
        {
            self.window_origin = Some(rect.min);
            self.window_visible = true;
        }

        let registry_interval = if self.tab_drag.is_some() || external_drag_now || prev_origin != self.window_origin {
            Duration::from_millis(140)
        } else {
            Duration::from_millis(900)
        };
        if self.last_registry_write.elapsed() >= registry_interval {
            self.write_window_registry(ctx, sidebar_progress);
        }

        if (external_drag_now || self.tab_drag.is_some() || self.external_drop_hover)
            && self.last_external_poll.elapsed() >= Duration::from_millis(70)
        {
            self.last_external_poll = Instant::now();
            let own_pid = std::process::id();
            let origin = self.host.origin().to_owned();
            let drag = multiwindow::read_drag_session().filter(|session| {
                session.source_pid != own_pid
                    && session.origin == origin
                    && multiwindow::now_ms().saturating_sub(session.timestamp_ms) < 900
            });
            let hovered_local_y = drag
                .as_ref()
                .and_then(|session| session.pointer)
                .zip(self.global_sidebar_rect())
                .zip(self.window_origin)
                .and_then(|((pointer, rect), origin)| {
                    rect.contains(Pos2::new(pointer[0], pointer[1]))
                        .then_some(pointer[1] - origin.y)
                });
            let active_drop =
                hovered_local_y.is_some() && self.window_visible && self.last_sidebar_progress >= 0.99;
            self.external_drop_hover = active_drop;
            self.external_drop_local_y = if active_drop { hovered_local_y } else { None };
            if drag.is_some() {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
            if let Some(pointer) = self
                .tab_drag
                .as_ref()
                .and_then(|_| self.drag_pointer_global(ctx))
            {
                let now = multiwindow::now_ms();
                self.hovering_peer_sidebar = multiwindow::live_windows().into_iter().any(|window| {
                    window.pid != own_pid
                        && window.origin == origin
                        && window.visible
                        && now.saturating_sub(window.timestamp_ms) < 2000
                        && window
                            .sidebar_rect
                            .is_some_and(|rect| rect.contains(pointer))
                });
            } else {
                self.hovering_peer_sidebar = false;
            }
        } else if !external_drag_now && self.tab_drag.is_none() {
            self.external_drop_hover = false;
            self.external_drop_local_y = None;
            self.hovering_peer_sidebar = false;
        }

        if self.tab_drag.is_some() {
            if self.last_drag_write.elapsed() >= Duration::from_millis(70)
                && let Some(tab) = self
                    .tab_drag
                    .as_ref()
                    .and_then(|drag| self.tabs.iter().find(|tab| tab.tab_id == drag.tab_id))
            {
                let target_id = tab.page.target_id.clone();
                let url = if tab.observed_url.is_empty() || tab.observed_url == "about:blank" {
                    tab.address.clone()
                } else {
                    tab.observed_url.clone()
                };
                let title = if tab.observed_title.is_empty() {
                    tab_display_title(tab)
                } else {
                    tab.observed_title.clone()
                };
                let pointer = self.drag_pointer_global(ctx);
                let session = multiwindow::DragSession {
                    source_pid: std::process::id(),
                    origin: self.host.origin().to_owned(),
                    target_id,
                    url,
                    title,
                    pointer: pointer.map(|point| [point.x, point.y]),
                    timestamp_ms: multiwindow::now_ms(),
                };
                multiwindow::write_drag_session(&session);
                self.last_drag_write = Instant::now();
                self.drag_session_written = true;
            }
        } else if self.drag_session_written {
            multiwindow::clear_drag_session(std::process::id());
            self.drag_session_written = false;
            self.external_drop_hover = false;
        }
    }

    fn cleanup_multiwindow(&mut self) {
        if self.is_private {
            if let Some(drag) = self.tab_drag.take() {
                drag.cursor_stop.store(true, AtomicOrdering::Relaxed);
            }
            self.host.kill_child();
            self.host.cleanup_ephemeral_profile();
            return;
        }
        if let Some(stop) = self.drag_watcher_stop.take() {
            stop.store(true, AtomicOrdering::Relaxed);
        }
        if let Some(stop) = self.geometry_poller_stop.take() {
            stop.store(true, AtomicOrdering::Relaxed);
        }
        if let Some(drag) = self.tab_drag.take() {
            drag.cursor_stop.store(true, AtomicOrdering::Relaxed);
        }
        multiwindow::clear_drag_session(std::process::id());
        multiwindow::remove_window(std::process::id());
        let remaining = multiwindow::live_windows()
            .into_iter()
            .filter(|window| window.pid != std::process::id())
            .count();
        let session = multiwindow::load_session();
        if remaining == 0 {
            multiwindow::remove_session();
            if self.host.chromium_pid().is_some() {
                self.host.kill_child();
            } else if let Some(pid) = session.and_then(|session| session.chromium_pid)
                && multiwindow::process_alive(pid)
                && multiwindow::is_crow_chromium(pid)
            {
                multiwindow::terminate_process(pid);
            }
        } else {
            let targets: Vec<String> = self
                .tabs
                .iter()
                .filter(|tab| {
                    self.detaching_tab_id != Some(tab.tab_id)
                        && self.handoff_in_flight != Some(tab.tab_id)
                        && !self.transferred_out_targets.contains(&tab.page.target_id)
                })
                .map(|tab| tab.page.target_id.clone())
                .collect();
            if !targets.is_empty() {
                let host = self.host.clone();
                self.runtime.block_on(async move {
                    for target_id in targets {
                        let _ = host.close_tab(&target_id).await;
                    }
                });
            }
            if self.host.chromium_pid().is_some() {
                self.host.release_child();
            }
        }
    }

    fn sync_active_page(&self) {
        *self
            .active_page
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            self.active_tab().page.active_page();
    }

    fn sync_screencast(&mut self, ctx: &egui::Context) {
        // Keep frames flowing even while another window has focus. Hover and
        // click feedback still repaint the page, and stopping the stream here
        // left an unfocused Crow window showing stale content that ignored the
        // mouse.
        let target_to_stream = (!self.settings_open && !self.bookmarks_page.open)
            .then(|| self.active_tab().page.target_id.clone());
        if self.screencast_target == target_to_stream {
            return;
        }

        if let Some(previous_target) = self.screencast_target.take() {
            if let Some(task) = self.frame_decode_task.take() {
                task.abort();
            }
            if let Some(tab) = self
                .tabs
                .iter()
                .find(|tab| tab.page.target_id == previous_target)
            {
                tab.page
                    .client
                    .send("Page.stopScreencast", serde_json::json!({}));
            }
        }

        if let Some(target_id) = target_to_stream
            && let Some(tab) = self.tabs.iter().find(|tab| tab.page.target_id == target_id)
        {
            tab.page
                .client
                .send("Page.bringToFront", serde_json::json!({}));
            tab.page.client.send(
                "Page.startScreencast",
                serde_json::json!({
                    "format": "jpeg",
                    "quality": 82,
                    "maxWidth": 4096,
                    "maxHeight": 4096,
                    // Every frame: skipping frames can drop a single repaint (page
                    // load, click feedback) until the page happens to paint again.
                    "everyNthFrame": 1
                }),
            );
            // Decode frames as they arrive, always taking the newest one, and wake
            // egui immediately instead of waiting for the next UI poll.
            let mut frames = tab.page.frames.clone();
            let sender = self.decoded_frame_tx.clone();
            let repaint_ctx = ctx.clone();
            let task_target_id = target_id.clone();
            self.frame_decode_task = Some(self.runtime.spawn(async move {
                let mut scratch = Vec::with_capacity(256 * 1024);
                loop {
                    if frames.changed().await.is_err() {
                        break;
                    }
                    let frame = frames.borrow_and_update().clone();
                    let Some(frame) = frame else {
                        continue;
                    };
                    let logical = (frame.device_width > 1.0 && frame.device_height > 1.0)
                        .then_some(Vec2::new(frame.device_width, frame.device_height));
                    let encoded = frame.base64_jpeg;
                    let Ok((returned_buf, decoded)) =
                        tokio::task::spawn_blocking(move || {
                            let img = decode_base64_frame_with_buf(&encoded, &mut scratch);
                            (scratch, img)
                        })
                        .await
                    else {
                        break;
                    };
                    scratch = returned_buf;
                    let Some(image) = decoded else {
                        continue;
                    };
                    if sender.send((task_target_id.clone(), image, logical)).is_err() {
                        break;
                    }
                    repaint_ctx.request_repaint();
                }
            }));
            self.screencast_target = Some(target_id);
        }
    }

    fn request_page_frame(
        &self,
        ctx: &egui::Context,
        target_id: String,
        client: BrowserClient,
        logical_override: Option<Vec2>,
    ) {
        let sender = self.decoded_frame_tx.clone();
        let repaint_ctx = ctx.clone();
        self.runtime.spawn(async move {
            let Some(bytes) = client.capture_frame().await else {
                return;
            };
            let decoded = tokio::task::spawn_blocking(move || decode_frame(&bytes))
                .await
                .ok()
                .flatten();
            if let Some(image) = decoded {
                let _ = sender.send((target_id, image, logical_override));
                repaint_ctx.request_repaint();
            }
        });
    }

    fn sync_selected_engine(&self) {
        if let Some(builtin) = self.settings.default_engine.as_builtin() {
            *self
                .selected_engine
                .write()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = builtin;
        }
    }

    fn shortcut(&self, action: KeybindAction) -> String {
        self.settings.keybinds.chord(action).display()
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.keybind_capture.is_some() || self.folder_editor.is_some() {
            return;
        }
        let action = ctx.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    repeat: false,
                    modifiers,
                    ..
                } => KeybindAction::ALL.into_iter().find(|action| {
                    self.settings
                        .keybinds
                        .chord(*action)
                        .matches(*key, *modifiers)
                }),
                _ => None,
            })
        });
        match action {
            Some(KeybindAction::FocusAddress) if !self.settings_open => {
                if !self.settings.sidebar_visible {
                    self.settings.sidebar_visible = true;
                    self.state_dirty = true;
                }
                self.focus_address_requested = true;
            }
            Some(KeybindAction::FindInPage) if !self.settings_open => {
                if self.active_tab().is_home || self.bookmarks_page.open {
                    self.show_toast("Open a web page to search in page");
                } else {
                    self.find_bar.open = true;
                    self.find_bar.focus_requested = true;
                    if !self.find_bar.query.is_empty() {
                        self.run_find_search();
                    }
                }
            }
            Some(KeybindAction::FindNext) if !self.settings_open && self.find_bar.open => {
                self.step_find_match(1);
            }
            Some(KeybindAction::FindPrevious) if !self.settings_open && self.find_bar.open => {
                self.step_find_match(-1);
            }
            Some(KeybindAction::Print) if !self.settings_open => {
                let tab_id = self.active_tab().tab_id;
                self.print_tab(tab_id);
            }
            Some(KeybindAction::ToggleFullscreen) if !self.settings_open => {
                let next = !self.is_fullscreen;
                self.set_fullscreen(ctx, next);
            }
            Some(KeybindAction::NewTab) => self.request_new_tab(),
            Some(KeybindAction::NewPrivateWindow) => self.open_private_window(),
            Some(KeybindAction::ReopenClosedTab) if !self.settings_open => {
                self.reopen_closed_tab()
            }
            Some(KeybindAction::Reload) if !self.settings_open => {
                self.navigate_action("reload")
            }
            Some(KeybindAction::CloseTab) => {
                if self.settings_open {
                    self.settings_open = false;
                    self.keybind_capture = None;
                    self.keybind_error = None;
                } else {
                    self.close_tab_at(self.active_tab);
                }
            }
            Some(KeybindAction::OpenSettings) => {
                self.settings_open = !self.settings_open;
                self.keybind_capture = None;
                self.keybind_error = None;
                if self.settings_open {
                    self.settings_section = None;
                    self.folder_menu = None;
                    self.folder_editor = None;
                }
            }
            Some(KeybindAction::OpenHistory) => {
                self.settings_open = true;
                self.settings_section = Some(SettingsSection::History);
                self.keybind_capture = None;
                self.keybind_error = None;
                self.folder_menu = None;
                self.folder_editor = None;
            }
            Some(KeybindAction::OpenDownloads) => {
                if self.settings_open {
                    self.settings_section = Some(SettingsSection::Downloads);
                } else {
                    self.downloads_panel_open = !self.downloads_panel_open;
                    if self.downloads_panel_open {
                        self.downloads_unseen_complete = false;
                        self.engine_menu = None;
                        self.tab_menu = None;
                        self.bookmark_editor = None;
                        if !self.settings.sidebar_visible {
                            self.settings.sidebar_visible = true;
                            self.state_dirty = true;
                        }
                    }
                }
            }
            Some(KeybindAction::BookmarkPage) if !self.settings_open => {
                let anchor = self.last_address_star_rect.unwrap_or_else(|| {
                    let screen = ctx.screen_rect();
                    Rect::from_center_size(
                        Pos2::new(screen.center().x, screen.top() + 80.0),
                        Vec2::splat(24.0),
                    )
                });
                self.open_or_create_bookmark_editor(anchor);
            }
            Some(KeybindAction::ToggleBookmarksBar) if !self.settings_open => {
                self.settings.bookmarks_bar_visible = !self.settings.bookmarks_bar_visible;
                self.state_dirty = true;
                self.show_toast(if self.settings.bookmarks_bar_visible {
                    "Bookmarks bar shown"
                } else {
                    "Bookmarks bar hidden"
                });
            }
            Some(KeybindAction::OpenBookmarks) if !self.settings_open => {
                self.bookmarks_page.open = !self.bookmarks_page.open;
                self.bookmark_editor = None;
            }
            Some(KeybindAction::SearchTabs) if !self.settings_open => {
                if !self.settings.sidebar_visible {
                    self.settings.sidebar_visible = true;
                    self.state_dirty = true;
                }
                self.tab_search_open = !self.tab_search_open;
                if self.tab_search_open {
                    self.tab_search_focus_requested = true;
                    self.tab_search_selected = Some(0);
                } else {
                    self.tab_search_query.clear();
                    self.tab_search_selected = None;
                }
            }
            Some(KeybindAction::ZoomIn) if !self.settings_open => self.adjust_active_tab_zoom(1),
            Some(KeybindAction::ZoomOut) if !self.settings_open => self.adjust_active_tab_zoom(-1),
            Some(KeybindAction::ResetZoom) if !self.settings_open => self.set_active_tab_zoom(1.0),
            Some(KeybindAction::NextTab) if self.tabs.len() > 1 => {
                self.active_tab = (self.active_tab + 1) % self.tabs.len();
                self.state_dirty = true;
            }
            Some(KeybindAction::PreviousTab) if self.tabs.len() > 1 => {
                self.active_tab = (self.active_tab + self.tabs.len() - 1) % self.tabs.len();
                self.state_dirty = true;
            }
            _ => {}
        }
    }

    fn navigate(&mut self, input: &str) {
        let Some(target) = resolve_input_with_choice(
            input,
            &self.settings.default_engine,
            &self.settings.custom_engines,
        ) else {
            return;
        };
        let remembered_zoom = self.zoom_for_url(&target);
        let (tab_id, client) = {
            let tab = self.active_tab_mut();
            tab.address = target.clone();
            tab.address_input = target.clone();
            tab.is_home = false;
            tab.zoom = remembered_zoom;
            tab.record_visited_url(&target);
            (tab.tab_id, tab.page.client.clone())
        };
        self.record_history_visit(tab_id, &target, "");
        self.state_dirty = true;
        self.runtime.spawn(async move {
            let _ = client
                .request("Page.navigate", serde_json::json!({ "url": target }))
                .await;
        });
    }

    fn navigate_action(&self, action: &'static str) {
        let client = self.active_tab().page.client.clone();
        self.runtime.spawn(async move {
            match action {
                "back" => {
                    if let Ok(history) = client
                        .request("Page.getNavigationHistory", serde_json::json!({}))
                        .await
                    {
                        let index = history
                            .get("currentIndex")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0);
                        if index > 0
                            && let Some(entry_id) = history
                                .get("entries")
                                .and_then(|v| v.as_array())
                                .and_then(|entries| entries.get((index - 1) as usize))
                                .and_then(|entry| entry.get("id"))
                        {
                            let _ = client
                                .request(
                                    "Page.navigateToHistoryEntry",
                                    serde_json::json!({ "entryId": entry_id }),
                                )
                                .await;
                        }
                    }
                }
                "forward" => {
                    if let Ok(history) = client
                        .request("Page.getNavigationHistory", serde_json::json!({}))
                        .await
                    {
                        let index = history
                            .get("currentIndex")
                            .and_then(|v| v.as_i64())
                            .unwrap_or(0);
                        if let Some(entry_id) = history
                            .get("entries")
                            .and_then(|v| v.as_array())
                            .and_then(|entries| entries.get((index + 1) as usize))
                            .and_then(|entry| entry.get("id"))
                        {
                            let _ = client
                                .request(
                                    "Page.navigateToHistoryEntry",
                                    serde_json::json!({ "entryId": entry_id }),
                                )
                                .await;
                        }
                    }
                }
                "reload" => {
                    let _ = client
                        .request("Page.reload", serde_json::json!({ "ignoreCache": false }))
                        .await;
                }
                _ => {}
            }
        });
    }

    fn apply_settings_actions(&mut self, actions: Vec<SettingsAction>) {
        for action in actions {
            match action {
                SettingsAction::Close => {
                    self.settings_open = false;
                    self.pending_clear = None;
                    self.keybind_capture = None;
                    self.keybind_error = None;
                }
                SettingsAction::SelectSection(section) => {
                    self.settings_section = section;
                    self.pending_clear = None;
                    self.keybind_capture = None;
                    self.keybind_error = None;
                    if section == Some(SettingsSection::Privacy) {
                        self.refresh_cookies();
                    }
                }
                SettingsAction::SetTheme(mode) => {
                    self.settings.theme_mode = mode;
                    self.state_dirty = true;
                }
                SettingsAction::SetSidebarSide(side) => {
                    self.settings.sidebar_side = side;
                    self.state_dirty = true;
                }
                SettingsAction::SetSidebarVisible(visible) => {
                    self.settings.sidebar_visible = visible;
                    self.state_dirty = true;
                }
                SettingsAction::SetCompactTabs(compact) => {
                    self.settings.compact_tabs = compact;
                    self.state_dirty = true;
                }
                SettingsAction::SetBookmarksBarVisible(visible) => {
                    self.settings.bookmarks_bar_visible = visible;
                    self.state_dirty = true;
                }
                SettingsAction::SetSearchSuggestionsEnabled(enabled) => {
                    self.settings.search_suggestions_enabled = enabled;
                    if !enabled {
                        self.suggestions.remote_items.clear();
                        self.suggestions.remote_query.clear();
                    }
                    self.state_dirty = true;
                }
                SettingsAction::SetStartupBehavior(behavior) => {
                    self.settings.startup_behavior = behavior;
                    self.state_dirty = true;
                }
                SettingsAction::SetDefaultEngine(engine) => {
                    self.settings.default_engine = engine;
                    self.state_dirty = true;
                }
                SettingsAction::AddCustomEngine { name, url_template } => {
                    match sanitize_custom_engine(&name, &url_template) {
                        Ok(engine) => {
                            let id = engine.id.clone();
                            self.settings.custom_engines.push(engine);
                            self.settings.default_engine = EngineChoice::Custom(id);
                            self.new_engine_name.clear();
                            self.new_engine_url.clear();
                            self.new_engine_error = None;
                            self.state_dirty = true;
                        }
                        Err(err) => {
                            self.new_engine_error = Some(err.to_string());
                        }
                    }
                }
                SettingsAction::RemoveCustomEngine(id) => {
                    self.settings.custom_engines.retain(|e| e.id != id);
                    if self.settings.default_engine == EngineChoice::Custom(id) {
                        self.settings.default_engine = EngineChoice::Google;
                    }
                    self.state_dirty = true;
                }
                SettingsAction::OpenHistoryUrl(url) => {
                    self.settings_open = false;
                    self.request_new_tab_with_url(url);
                }
                SettingsAction::DeleteHistoryEntry(id) => {
                    self.history.retain(|entry| entry.id != id);
                    self.history_dirty = true;
                }
                SettingsAction::RequestClearHistory => {
                    self.pending_clear = Some(ClearRequest::History);
                }
                SettingsAction::RequestClearSiteData => {
                    self.pending_clear = Some(ClearRequest::SiteData);
                }
                SettingsAction::CancelClear => {
                    self.pending_clear = None;
                }
                SettingsAction::ConfirmClear(request) => {
                    self.pending_clear = None;
                    match request {
                        ClearRequest::History => {
                            self.history.clear();
                            for tab in &mut self.tabs {
                                tab.last_history_id = None;
                            }
                            self.history_dirty = true;
                            self.show_toast("Cleared browsing history");
                        }
                        ClearRequest::SiteData => {
                            self.cookies.clear();
                            for tab in &mut self.tabs {
                                tab.created_cookies.clear();
                            }
                            let origins = self.known_clear_origins();
                            let client = self.active_tab().page.client.clone();
                            self.runtime.spawn(async move {
                                if let Err(error) =
                                    client.clear_cookies_and_site_data(&origins).await
                                {
                                    eprintln!("Could not clear cookies and site data: {error:#}");
                                }
                            });
                            self.show_toast("Cleared cookies, site data, and cache");
                        }
                    }
                }
                SettingsAction::CancelDownload(guid) => {
                    let client = self.active_tab().page.client.clone();
                    self.runtime.spawn(async move {
                        let _ = client.cancel_download(&guid).await;
                    });
                }
                SettingsAction::RemoveDownload(guid) => {
                    self.downloads.retain(|d| d.guid != guid);
                    self.downloads_dirty = true;
                }
                SettingsAction::ClearFinishedDownloads => {
                    self.downloads
                        .retain(|d| d.state == DownloadState::InProgress);
                    self.downloads_dirty = true;
                }
                SettingsAction::OpenDownloadPath(path) => {
                    open_local_path(&path);
                }
                SettingsAction::SetDohEnabled(enabled) => {
                    self.settings.doh_enabled = enabled;
                    self.state_dirty = true;
                }
                SettingsAction::SetDefaultPermission {
                    permission,
                    decision,
                } => {
                    self.settings.permission_defaults.set(permission, decision);
                    self.state_dirty = true;
                }
                SettingsAction::SetSitePermission {
                    origin,
                    permission,
                    decision,
                } => {
                    self.set_site_permission_decision(origin, permission, decision);
                }
                SettingsAction::ResetSitePermissions(origin) => {
                    self.site_permissions.remove(&origin);
                    self.state_dirty = true;
                    let client = self.active_tab().page.client.clone();
                    self.runtime.spawn(async move {
                        for perm in SitePermission::ALL {
                            let _ = client.set_site_permission(&origin, perm, "denied").await;
                        }
                    });
                }
                SettingsAction::ResetAllSitePermissions => {
                    self.site_permissions.clear();
                    self.state_dirty = true;
                    let client = self.active_tab().page.client.clone();
                    self.runtime.spawn(async move {
                        let _ = client
                            .request("Browser.resetPermissions", serde_json::json!({}))
                            .await;
                    });
                    self.show_toast("Reset all site permissions");
                }
                SettingsAction::SetCheckUpdates(enabled) => {
                    self.settings.check_updates = enabled;
                    self.state_dirty = true;
                }
                SettingsAction::CheckForUpdatesNow => {
                    self.spawn_update_check();
                }
                SettingsAction::OpenUpdateUrl(url) => {
                    self.settings_open = false;
                    self.request_new_tab_with_url(url);
                }
                SettingsAction::StartKeybindCapture(action) => {
                    self.keybind_capture = Some(action);
                    self.keybind_error = None;
                }
                SettingsAction::CancelKeybindCapture => {
                    self.keybind_capture = None;
                    self.keybind_error = None;
                }
                SettingsAction::SetKeybind { action, chord } => {
                    if !chord.allows_binding() {
                        self.keybind_error = Some(
                            "Add Ctrl or Alt to this shortcut, or use a function key.".to_owned(),
                        );
                    } else if let Some(conflict) = KeybindAction::ALL.into_iter().find(|other| {
                        *other != action
                            && self
                                .settings
                                .keybinds
                                .chord(*other)
                                .is_same_binding(&chord)
                    }) {
                        self.keybind_error =
                            Some(format!("Already used for \"{}\".", conflict.label()));
                    } else {
                        self.settings.keybinds.set(action, chord);
                        self.keybind_capture = None;
                        self.keybind_error = None;
                        self.state_dirty = true;
                        self.show_toast(format!("{} shortcut updated", action.label()));
                    }
                }
                SettingsAction::ResetKeybind(action) => {
                    self.settings.keybinds.reset(action);
                    self.keybind_capture = None;
                    self.keybind_error = None;
                    self.state_dirty = true;
                }
                SettingsAction::ResetAllKeybinds => {
                    self.settings.keybinds.reset_all();
                    self.keybind_capture = None;
                    self.keybind_error = None;
                    self.state_dirty = true;
                    self.show_toast("Reset all keybinds");
                }
                SettingsAction::RejectKeybind(message) => {
                    self.keybind_error = Some(message);
                }
            }
        }
    }

    fn paint_window_glass(&self, ctx: &egui::Context, palette: &Palette) {
        let rect = ctx.screen_rect();
        let painter = ctx.layer_painter(egui::LayerId::background());
        painter.rect(
            rect,
            CornerRadius::same(WINDOW_RADIUS as u8),
            palette.glass,
            Stroke::new(1.0_f32, palette.glass_border),
            StrokeKind::Inside,
        );
    }

    fn sidebar_width_for(&self, screen: Rect) -> f32 {
        let max = SIDEBAR_MAX_WIDTH.min((screen.width() - 320.0).max(SIDEBAR_MIN_WIDTH));
        self.settings.sidebar_width.clamp(SIDEBAR_MIN_WIDTH, max)
    }

    fn sidebar_rect_for(&self, screen: Rect, progress: f32) -> Rect {
        let width = self.sidebar_width_for(screen);
        let slide = (1.0 - progress) * width;
        let (left, right) = match self.settings.sidebar_side {
            SidebarSide::Right => {
                // Center the sidebar UI between the main panel edge and the window edge.
                let panel_edge = screen.right() - MAIN_PANEL_GAP - width;
                (
                    panel_edge + SIDEBAR_PADDING + slide,
                    screen.right() - SIDEBAR_PADDING + slide,
                )
            }
            SidebarSide::Left => {
                let panel_edge = screen.left() + MAIN_PANEL_GAP + width;
                (
                    screen.left() + SIDEBAR_PADDING - slide,
                    panel_edge - SIDEBAR_PADDING - slide,
                )
            }
        };
        Rect::from_min_max(
            Pos2::new(left, screen.top() + 16.0),
            Pos2::new(right, screen.bottom() - 16.0),
        )
    }

    fn draw_sidebar(
        &mut self,
        ui: &mut egui::Ui,
        screen: Rect,
        progress: f32,
        palette: &Palette,
    ) -> Option<String> {
        let panel_width = self.sidebar_width_for(screen);
        let inner = self.sidebar_rect_for(screen, progress);
        let mut selected_tab = None;
        let mut closed_tab = None;
        let mut open_settings = false;
        let mut clear_hold_tab_id = None;
        let mut address_navigate = None;
        let mut mute_toggle_tab: Option<u64> = None;
        let mut context_menu_request: Option<(u64, Pos2)> = None;
        let pointer_down = ui.input(|i| i.pointer.primary_down());
        let pointer_pos = ui.input(|i| i.pointer.interact_pos());
        let focus_address = self.focus_address_requested && !self.settings_open;
        let active_tab_index = self.active_tab;
        let engine_label = self
            .settings
            .default_engine
            .label(&self.settings.custom_engines)
            .to_owned();
        let engine_choice = self.settings.default_engine.clone();
        let hint_new_tab = format!("New tab ({})", self.shortcut(KeybindAction::NewTab));
        let hint_new_private = format!(
            "New private window ({})",
            self.shortcut(KeybindAction::NewPrivateWindow)
        );
        let hint_bookmarks = format!(
            "Bookmarks & folders ({})",
            self.shortcut(KeybindAction::OpenBookmarks)
        );
        let hint_search_tabs = format!(
            "Search tabs ({})",
            self.shortcut(KeybindAction::SearchTabs)
        );
        let hint_settings = format!("Settings ({})", self.shortcut(KeybindAction::OpenSettings));
        let hint_bookmark = self.shortcut(KeybindAction::BookmarkPage);
        let hint_zoom = format!(
            "Page zoom ({})",
            [
                KeybindAction::ZoomIn,
                KeybindAction::ZoomOut,
                KeybindAction::ResetZoom
            ]
            .map(|action| self.shortcut(action))
            .join(" / ")
        );

        // Drag the visible panel/sidebar border to resize the sidebar.
        if progress >= 0.999 && !self.settings_open {
            let edge_x = match self.settings.sidebar_side {
                SidebarSide::Right => screen.right() - MAIN_PANEL_GAP - panel_width,
                SidebarSide::Left => screen.left() + MAIN_PANEL_GAP + panel_width,
            };
            let handle_rect = Rect::from_min_max(
                Pos2::new(edge_x - SIDEBAR_RESIZE_GRAB_HALF_WIDTH, screen.top() + 58.0),
                Pos2::new(edge_x + SIDEBAR_RESIZE_GRAB_HALF_WIDTH, screen.bottom() - 12.0),
            );
            let handle = ui.interact(
                handle_rect,
                Id::new("crow_sidebar_resize"),
                Sense::click_and_drag(),
            );
            let resizing = handle.dragged();
            if resizing {
                let edge_highlight = if palette.is_light {
                    Color32::from_rgba_unmultiplied(0, 0, 0, 46)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 64)
                };
                ui.painter().line_segment(
                    [
                        Pos2::new(edge_x, screen.top() + MAIN_PANEL_GAP + 1.0),
                        Pos2::new(edge_x, screen.bottom() - MAIN_PANEL_GAP - 1.0),
                    ],
                    Stroke::new(1.2_f32, edge_highlight),
                );
                let delta_x = ui.input(|i| i.pointer.delta().x);
                let direction = match self.settings.sidebar_side {
                    SidebarSide::Right => -1.0,
                    SidebarSide::Left => 1.0,
                };
                let new_width = (self.settings.sidebar_width + delta_x * direction)
                    .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                if (new_width - self.settings.sidebar_width).abs() > 0.01 {
                    self.settings.sidebar_width = new_width;
                    self.state_dirty = true;
                }
                ui.ctx().request_repaint();
            }
            if handle.drag_stopped() && self.state_dirty {
                self.persist_state_now();
            }
            let _ = handle.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
        }

        // Pill-shaped address bar at the top of the sidebar, below the header row.
        let address_rect = Rect::from_min_size(
            Pos2::new(inner.left(), inner.top() + 40.0),
            Vec2::new(inner.width(), 38.0),
        );
        let address_id = Id::new(("crow_address", active_tab_index));
        let address_was_focused = ui.memory(|memory| memory.has_focus(address_id));
        if focus_address {
            let full_address = self.active_tab().address.clone();
            self.active_tab_mut().address_input = full_address.clone();
            ui.ctx().memory_mut(|memory| memory.request_focus(address_id));
            let mut state = egui::widgets::text_edit::TextEditState::load(ui.ctx(), address_id)
                .unwrap_or_default();
            let address_len = full_address.chars().count();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(address_len),
            )));
            state.store(ui.ctx(), address_id);
        } else if !address_was_focused {
            let compact = compact_address(&self.active_tab().address);
            self.active_tab_mut().address_input = compact;
        }
        let address_focused =
            focus_address || ui.memory(|memory| memory.has_focus(address_id));
        let address_hovered = ui.rect_contains_pointer(address_rect);
        ui.painter().rect(
            address_rect,
            CornerRadius::same((address_rect.height() * 0.5).round() as u8),
            palette.field,
            Stroke::new(
                1.0_f32,
                if address_focused {
                    palette.field_focus
                } else if address_hovered {
                    theme::rgba_mix(palette.text, 36)
                } else {
                    palette.field_border
                },
            ),
            StrokeKind::Inside,
        );
        let engine_rect = Rect::from_center_size(
            Pos2::new(address_rect.left() + 22.0, address_rect.center().y),
            Vec2::splat(28.0),
        );
        let builtin_for_icon = engine_choice.as_builtin().unwrap_or(SearchEngine::Google);
        let engine_logo = engine_choice
            .as_builtin()
            .and_then(|b| self.engine_logo_texture(ui.ctx(), b));
        let engine_response = engine_button(
            ui,
            engine_rect,
            Id::new("crow_address_engine"),
            &engine_choice,
            builtin_for_icon,
            engine_logo,
            &engine_label,
            palette,
        );
        if engine_response.clicked() && !self.settings_open {
            self.tab_menu = None;
            self.engine_menu = if self.engine_menu.is_some() {
                None
            } else {
                Some(EngineMenuAnchor {
                    trigger: engine_rect,
                    edge: address_rect.bottom() + 8.0,
                    above: false,
                    selected: self.current_engine_menu_index(),
                    last_pointer: ui.input(|i| i.pointer.latest_pos()),
                })
            };
        }
        engine_response.on_hover_text("Change search engine");
        let active_web_url = {
            let tab = self.active_tab();
            let candidate = if !tab.address.is_empty() && tab.address != "about:blank" {
                tab.address.as_str()
            } else {
                tab.observed_url.as_str()
            };
            (candidate.starts_with("http://") || candidate.starts_with("https://"))
                .then(|| candidate.to_owned())
        };
        let is_bookmarked = active_web_url
            .as_deref()
            .is_some_and(|url| self.bookmark_for_url(url).is_some());
        let mut bookmark_star_clicked: Option<Rect> = None;
        let active_zoom = self.active_tab().zoom;
        let mut zoom_badge_clicked: Option<Rect> = None;
        let text_right = if active_web_url.is_some() {
            let star_rect = Rect::from_center_size(
                Pos2::new(address_rect.right() - 18.0, address_rect.center().y),
                Vec2::splat(26.0),
            );
            self.last_address_star_rect = Some(star_rect);
            let star_resp = ui.interact(star_rect, Id::new("crow_address_bookmark"), Sense::click());
            let star_hovered = star_resp.hovered();
            let star_pressed = star_resp.is_pointer_button_down_on();
            let star_fx = theme::PressFx::new(ui.ctx(), &star_resp);
            if star_hovered || star_pressed {
                ui.painter().rect_filled(
                    star_fx.scaled_rect(star_rect),
                    CornerRadius::same(8),
                    palette.hover,
                );
            }
            star_fx.paint_fill(ui.painter(), star_rect, CornerRadius::same(8), palette);
            bookmarks_ui::paint_star_icon(
                ui.painter(),
                star_rect.center(),
                6.4 * star_fx.scale(),
                is_bookmarked,
                if is_bookmarked {
                    palette.blue
                } else if star_hovered || star_pressed {
                    palette.text
                } else {
                    palette.muted
                },
            );
            star_fx.paint_pulse(ui.painter(), star_rect, CornerRadius::same(8), palette);
            if star_resp.clicked() && !self.settings_open {
                bookmark_star_clicked = Some(star_rect);
            }
            let _ = star_resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(if is_bookmarked {
                    format!("Edit bookmark ({hint_bookmark})")
                } else {
                    format!("Bookmark this page ({hint_bookmark})")
                });
            if (active_zoom - 1.0).abs() > 0.005 {
                let zoom_label = format!("{}%", (active_zoom * 100.0).round() as u32);
                let zoom_rect = Rect::from_center_size(
                    Pos2::new(star_rect.left() - 22.0, address_rect.center().y),
                    Vec2::new(40.0, 22.0),
                );
                let z_resp = ui.interact(zoom_rect, Id::new("crow_address_zoom"), Sense::click());
                ui.painter().rect_filled(
                    zoom_rect,
                    CornerRadius::same(7),
                    if z_resp.hovered() || self.zoom_popover.is_some() {
                        palette.active
                    } else {
                        palette.hover
                    },
                );
                ui.painter().text(
                    zoom_rect.center(),
                    Align2::CENTER_CENTER,
                    zoom_label,
                    FontId::proportional(10.5),
                    palette.blue,
                );
                if z_resp.clicked() && !self.settings_open {
                    zoom_badge_clicked = Some(zoom_rect);
                }
                let _ = z_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(&hint_zoom);
                zoom_rect.left() - 4.0
            } else {
                star_rect.left() - 4.0
            }
        } else {
            self.last_address_star_rect = None;
            address_rect.right() - 12.0
        };
        let text_rect = Rect::from_min_max(
            Pos2::new(address_rect.left() + 42.0, address_rect.top() + 6.0),
            Pos2::new(text_right, address_rect.bottom() - 6.0),
        );
        let hint = format!("Search with {engine_label}");
        let output = ui.put(
            text_rect,
            egui::TextEdit::singleline(&mut self.active_tab_mut().address_input)
                .id(address_id)
                .font(FontId::proportional(13.0))
                .text_color(palette.text)
                .horizontal_align(Align::Min)
                .vertical_align(Align::Center)
                .hint_text(egui::RichText::new(hint).color(palette.faint))
                .desired_width(text_rect.width())
                .frame(false)
                .margin(egui::Margin::symmetric(0, 0)),
        );
        if focus_address && !self.settings_open {
            output.request_focus();
        } else if output.gained_focus() {
            let full_address = self.active_tab().address.clone();
            self.active_tab_mut().address_input = full_address;
        }
        let current_input = self.active_tab().address_input.clone();
        let trimmed_input = current_input.trim().to_owned();
        if !self.settings_open
            && self.engine_menu.is_none()
            && self.tab_menu.is_none()
            && self.bookmark_editor.is_none()
        {
            if output.changed() {
                self.suggestions.query = current_input.clone();
                self.suggestions.selected = None;
                self.suggestions.dismissed_query = None;
                self.suggestions.last_typed_at = Instant::now();
                if trimmed_input.is_empty() {
                    self.suggestions.close();
                    self.suggestions.pending_fetch_query = None;
                } else {
                    self.suggestions.open = true;
                    self.suggestions.anchor = Some(address_rect);
                    self.suggestions.pending_fetch_query = Some(trimmed_input.clone());
                }
            } else if output.has_focus() {
                self.suggestions.anchor = Some(address_rect);
                if self.suggestions.query != current_input {
                    self.suggestions.query = current_input.clone();
                }
                if !trimmed_input.is_empty()
                    && self.suggestions.dismissed_query.as_deref() != Some(trimmed_input.as_str())
                {
                    self.suggestions.open = true;
                }
            } else if output.lost_focus() {
                // Keep popup open for one click frame if the pointer is interacting with it;
                // draw_address_suggestions closes it immediately on outside clicks.
                let clicked_popup = ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| {
                    p.x >= address_rect.left() - 8.0
                        && p.x <= address_rect.right() + 8.0
                        && p.y >= address_rect.bottom()
                        && p.y <= address_rect.bottom() + 320.0
                });
                if !clicked_popup {
                    self.suggestions.close();
                }
            }
        }
        let suggestion_selected = self.suggestions.open && self.suggestions.selected.is_some();
        if !self.settings_open
            && self.engine_menu.is_none()
            && self.tab_menu.is_none()
            && !suggestion_selected
            && (output.has_focus() || output.lost_focus())
            && ui.input(|input| input.key_pressed(egui::Key::Enter))
        {
            self.suggestions.close();
            address_navigate = Some(self.active_tab().address_input.clone());
        }
        if focus_address {
            self.focus_address_requested = false;
        }

        // New tab button sits directly under the address pill, paired with a compact Private window button.
        let private_btn_w = 36.0;
        let new_tab_rect = Rect::from_min_size(
            Pos2::new(inner.left(), address_rect.bottom() + 8.0),
            Vec2::new((inner.width() - private_btn_w - 6.0).max(120.0), 36.0),
        );
        let private_btn_rect = Rect::from_min_size(
            Pos2::new(new_tab_rect.right() + 6.0, address_rect.bottom() + 8.0),
            Vec2::new(private_btn_w, 36.0),
        );
        let new_tab_response = ui.interact(
            new_tab_rect,
            Id::new("crow_new_tab"),
            if self.replacement_pending {
                Sense::hover()
            } else {
                Sense::click()
            },
        );
        let new_tab_hovered = new_tab_response.hovered() && !self.replacement_pending;
        let new_tab_fx = theme::PressFx::new(ui.ctx(), &new_tab_response);
        if new_tab_hovered || new_tab_response.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(new_tab_rect, CornerRadius::same(9), palette.hover);
        }
        if !self.replacement_pending {
            new_tab_fx.paint_fill(
                ui.painter(),
                new_tab_rect,
                CornerRadius::same(9),
                palette,
            );
            new_tab_fx.paint_pulse(
                ui.painter(),
                new_tab_rect,
                CornerRadius::same(9),
                palette,
            );
        }
        let new_tab_icon_color = if self.replacement_pending {
            palette.faint
        } else {
            palette.text
        };
        paint_browser_icon(
            ui.painter(),
            new_tab_fx.icon_rect(new_tab_rect.left_center() + Vec2::new(18.0, 0.0), 17.0),
            BrowserIcon::Plus,
            new_tab_icon_color,
        );
        ui.painter().text(
            Pos2::new(new_tab_rect.left() + 38.0, new_tab_rect.center().y),
            Align2::LEFT_CENTER,
            if self.is_private {
                "New private tab"
            } else {
                "New tab"
            },
            FontId::proportional(14.0),
            new_tab_icon_color,
        );
        let open_tab = new_tab_response.clicked();
        let _ = new_tab_response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(&hint_new_tab);

        let private_resp = ui.interact(
            private_btn_rect,
            Id::new("crow_new_private_window"),
            Sense::click(),
        );
        let private_fx = theme::PressFx::new(ui.ctx(), &private_resp);
        if self.is_private {
            ui.painter().rect_filled(
                private_btn_rect,
                CornerRadius::same(9),
                theme::rgba_mix(palette.blue, 34),
            );
        } else if private_resp.hovered() || private_resp.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(private_btn_rect, CornerRadius::same(9), palette.hover);
        }
        private_fx.paint_fill(ui.painter(), private_btn_rect, CornerRadius::same(9), palette);
        private_fx.paint_pulse(ui.painter(), private_btn_rect, CornerRadius::same(9), palette);
        paint_browser_icon(
            ui.painter(),
            private_fx.icon_rect(private_btn_rect.center(), 17.0),
            BrowserIcon::Shield,
            if self.is_private {
                palette.blue
            } else if private_resp.hovered() {
                palette.text
            } else {
                palette.muted
            },
        );
        let launch_private = private_resp.clicked();
        let _ = private_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(&hint_new_private);

        // Bookmarks manager button directly under New tab.
        let bookmarks_btn_rect = Rect::from_min_size(
            Pos2::new(inner.left(), new_tab_rect.bottom() + 4.0),
            Vec2::new(inner.width(), 34.0),
        );
        let bookmarks_btn_resp =
            ui.interact(bookmarks_btn_rect, Id::new("crow_sidebar_bookmarks"), Sense::click());
        let bookmarks_btn_hovered = bookmarks_btn_resp.hovered();
        let bookmarks_btn_fx = theme::PressFx::new(ui.ctx(), &bookmarks_btn_resp);
        if self.bookmarks_page.open {
            ui.painter()
                .rect_filled(bookmarks_btn_rect, CornerRadius::same(9), palette.active);
        } else if bookmarks_btn_hovered || bookmarks_btn_resp.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(bookmarks_btn_rect, CornerRadius::same(9), palette.hover);
        }
        bookmarks_btn_fx.paint_fill(
            ui.painter(),
            bookmarks_btn_rect,
            CornerRadius::same(9),
            palette,
        );
        bookmarks_btn_fx.paint_pulse(
            ui.painter(),
            bookmarks_btn_rect,
            CornerRadius::same(9),
            palette,
        );
        bookmarks_ui::paint_star_icon(
            ui.painter(),
            Pos2::new(bookmarks_btn_rect.left() + 18.0, bookmarks_btn_rect.center().y),
            6.2 * bookmarks_btn_fx.scale(),
            self.bookmarks_page.open || !self.bookmarks.is_empty(),
            if self.bookmarks_page.open {
                palette.blue
            } else if bookmarks_btn_hovered {
                palette.text
            } else {
                palette.muted
            },
        );
        ui.painter().text(
            Pos2::new(bookmarks_btn_rect.left() + 38.0, bookmarks_btn_rect.center().y),
            Align2::LEFT_CENTER,
            "Bookmarks",
            FontId::proportional(13.5),
            if self.bookmarks_page.open || bookmarks_btn_hovered {
                palette.text
            } else {
                theme::mix(palette.text, palette.muted, 0.2)
            },
        );
        if !self.bookmarks.is_empty() {
            ui.painter().text(
                Pos2::new(bookmarks_btn_rect.right() - 12.0, bookmarks_btn_rect.center().y),
                Align2::RIGHT_CENTER,
                self.bookmarks.len().to_string(),
                FontId::proportional(11.5),
                palette.faint,
            );
        }
        let toggle_bookmarks_page = bookmarks_btn_resp.clicked();
        let _ = bookmarks_btn_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(&hint_bookmarks);

        let tabs_label_y = bookmarks_btn_rect.bottom() + 20.0;
        let tabs_heading = if self.tabs.len() > 1 {
            format!("Tabs ({})", self.tabs.len())
        } else {
            "Tabs".to_owned()
        };
        ui.painter().text(
            Pos2::new(inner.left() + 2.0, tabs_label_y),
            Align2::LEFT_CENTER,
            tabs_heading,
            FontId::proportional(12.0),
            palette.muted,
        );
        let tab_search_btn_rect = Rect::from_center_size(
            Pos2::new(inner.right() - 12.0, tabs_label_y),
            Vec2::splat(24.0),
        );
        let tab_search_btn = ui.interact(
            tab_search_btn_rect,
            Id::new("crow_tab_search_toggle"),
            Sense::click(),
        );
        if tab_search_btn.hovered() || self.tab_search_open {
            ui.painter().rect_filled(
                tab_search_btn_rect,
                CornerRadius::same(7),
                if self.tab_search_open {
                    palette.active
                } else {
                    palette.hover
                },
            );
        }
        paint_browser_icon(
            ui.painter(),
            Rect::from_center_size(tab_search_btn_rect.center(), Vec2::splat(14.5)),
            BrowserIcon::Search,
            if self.tab_search_open {
                palette.blue
            } else if tab_search_btn.hovered() {
                palette.text
            } else {
                palette.muted
            },
        );
        if tab_search_btn.clicked() && !self.settings_open {
            self.tab_search_open = !self.tab_search_open;
            if self.tab_search_open {
                self.tab_search_focus_requested = true;
                self.tab_search_selected = Some(0);
            } else {
                self.tab_search_query.clear();
                self.tab_search_selected = None;
            }
        }
        let _ = tab_search_btn
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(&hint_search_tabs);

        let footer_top = inner.bottom() - 40.0;
        let dl_btn_size = 40.0;
        let footer_gap = 8.0;
        let settings_rect = Rect::from_min_max(
            Pos2::new(inner.left(), footer_top),
            Pos2::new(inner.right() - dl_btn_size - footer_gap, inner.bottom()),
        );
        let downloads_btn_rect = Rect::from_min_max(
            Pos2::new(settings_rect.right() + footer_gap, footer_top),
            inner.max,
        );
        self.downloads_anchor = Some(downloads_btn_rect);

        let settings_response =
            ui.interact(settings_rect, Id::new("crow_settings"), Sense::click());
        let settings_hovered = settings_response.hovered();
        let settings_highlight = ui.ctx().animate_bool_with_time(
            Id::new("crow_settings_highlight"),
            settings_hovered || settings_response.is_pointer_button_down_on(),
            0.12,
        );
        let settings_fx = theme::PressFx::new(ui.ctx(), &settings_response);
        paint_settings_pill(
            ui.painter(),
            settings_rect,
            settings_highlight,
            palette,
        );
        settings_fx.paint_fill(
            ui.painter(),
            settings_rect,
            CornerRadius::same((settings_rect.height() * 0.5).round() as u8),
            palette,
        );
        paint_browser_icon(
            ui.painter(),
            settings_fx.icon_rect(
                Pos2::new(settings_rect.left() + 18.0, settings_rect.center().y),
                18.0,
            ),
            BrowserIcon::Settings,
            theme::mix(palette.muted, palette.text, settings_highlight),
        );
        settings_fx.paint_pulse(
            ui.painter(),
            settings_rect,
            CornerRadius::same((settings_rect.height() * 0.5).round() as u8),
            palette,
        );
        ui.painter().text(
            Pos2::new(settings_rect.left() + 38.0, settings_rect.center().y),
            Align2::LEFT_CENTER,
            "Settings",
            FontId::proportional(14.0),
            palette.text,
        );
        if settings_response.clicked() {
            open_settings = true;
        }
        settings_response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(&hint_settings);

        // Downloads toolbar button with live circular progress ring and completion dot.
        let dl_response = ui.interact(
            downloads_btn_rect,
            Id::new("crow_downloads_button"),
            Sense::click(),
        );
        let dl_hovered = dl_response.hovered();
        let dl_highlight = ui.ctx().animate_bool_with_time(
            Id::new("crow_downloads_highlight"),
            dl_hovered || dl_response.is_pointer_button_down_on() || self.downloads_panel_open,
            0.12,
        );
        let dl_fx = theme::PressFx::new(ui.ctx(), &dl_response);
        paint_settings_pill(ui.painter(), downloads_btn_rect, dl_highlight, palette);
        dl_fx.paint_fill(
            ui.painter(),
            downloads_btn_rect,
            CornerRadius::same((downloads_btn_rect.height() * 0.5).round() as u8),
            palette,
        );
        let dl_progress = aggregate_download_progress(&self.downloads);
        if let Some(progress) = dl_progress {
            ui.painter().circle_stroke(
                downloads_btn_rect.center(),
                17.5,
                Stroke::new(2.0_f32, theme::rgba_mix(palette.blue, 55)),
            );
            paint_arc_ring(
                ui.painter(),
                downloads_btn_rect.center(),
                17.5,
                progress.max(0.08),
                Stroke::new(2.2_f32, palette.blue),
            );
            ui.ctx().request_repaint();
        }
        paint_browser_icon(
            ui.painter(),
            dl_fx.icon_rect(downloads_btn_rect.center(), 18.0),
            BrowserIcon::Downloads,
            if dl_progress.is_some() || self.downloads_panel_open {
                palette.blue
            } else {
                theme::mix(palette.muted, palette.text, dl_highlight)
            },
        );
        if self.downloads_unseen_complete && dl_progress.is_none() {
            ui.painter().circle_filled(
                Pos2::new(
                    downloads_btn_rect.right() - 8.0,
                    downloads_btn_rect.top() + 8.0,
                ),
                3.5,
                palette.blue,
            );
        }
        dl_fx.paint_pulse(
            ui.painter(),
            downloads_btn_rect,
            CornerRadius::same((downloads_btn_rect.height() * 0.5).round() as u8),
            palette,
        );
        let toggle_downloads_panel = dl_response.clicked();
        let active_dl_count = self
            .downloads
            .iter()
            .filter(|d| d.state == DownloadState::InProgress)
            .count();
        let dl_shortcut = self.shortcut(KeybindAction::OpenDownloads);
        let dl_tooltip = if active_dl_count > 0 {
            format!("Downloads — {active_dl_count} in progress ({dl_shortcut})")
        } else {
            format!("Downloads ({dl_shortcut})")
        };
        dl_response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(dl_tooltip);

        let mut list_top = tabs_label_y + 18.0;
        let matching_tab_indices: Vec<usize> = if self.tab_search_open
            && !self.tab_search_query.trim().is_empty()
        {
            self.tabs
                .iter()
                .enumerate()
                .filter(|(_, tab)| tab_matches_search(tab, &self.tab_search_query))
                .map(|(idx, _)| idx)
                .collect()
        } else {
            (0..self.tabs.len()).collect()
        };
        if self.tab_search_open {
            let search_rect = Rect::from_min_size(
                Pos2::new(inner.left(), list_top),
                Vec2::new(inner.width(), 32.0),
            );
            ui.painter().rect(
                search_rect,
                CornerRadius::same(10),
                palette.field,
                Stroke::new(1.0_f32, palette.field_focus),
                StrokeKind::Inside,
            );
            let search_id = Id::new("crow_tab_search_input");
            let text_rect = Rect::from_min_max(
                Pos2::new(search_rect.left() + 10.0, search_rect.top() + 5.0),
                Pos2::new(search_rect.right() - 28.0, search_rect.bottom() - 5.0),
            );
            let edit = ui.put(
                text_rect,
                egui::TextEdit::singleline(&mut self.tab_search_query)
                    .id(search_id)
                    .font(FontId::proportional(12.5))
                    .text_color(palette.text)
                    .horizontal_align(Align::Min)
                    .vertical_align(Align::Center)
                    .hint_text(egui::RichText::new("Search open tabs…").color(palette.faint))
                    .desired_width(text_rect.width())
                    .frame(false)
                    .margin(egui::Margin::symmetric(0, 0)),
            );
            if self.tab_search_focus_requested {
                edit.request_focus();
                self.tab_search_focus_requested = false;
            }
            if edit.changed() {
                self.tab_search_selected = (!matching_tab_indices.is_empty()).then_some(0);
            }
            let clear_rect = Rect::from_center_size(
                Pos2::new(search_rect.right() - 14.0, search_rect.center().y),
                Vec2::splat(20.0),
            );
            let clear_resp = ui.interact(clear_rect, Id::new("crow_tab_search_clear"), Sense::click());
            paint_browser_icon(
                ui.painter(),
                Rect::from_center_size(clear_rect.center(), Vec2::splat(10.0)),
                BrowserIcon::Close,
                if clear_resp.hovered() {
                    palette.text
                } else {
                    palette.muted
                },
            );
            if clear_resp.clicked() {
                self.tab_search_open = false;
                self.tab_search_query.clear();
                self.tab_search_selected = None;
            }
            let _ = clear_resp.on_hover_cursor(egui::CursorIcon::PointingHand);

            if !self.settings_open && (edit.has_focus() || edit.lost_focus()) {
                let (esc, down, up, enter) = ui.input(|i| {
                    (
                        i.key_pressed(egui::Key::Escape),
                        i.key_pressed(egui::Key::ArrowDown),
                        i.key_pressed(egui::Key::ArrowUp),
                        i.key_pressed(egui::Key::Enter),
                    )
                });
                if esc {
                    self.tab_search_open = false;
                    self.tab_search_query.clear();
                    self.tab_search_selected = None;
                } else if !matching_tab_indices.is_empty() {
                    let enabled = vec![true; matching_tab_indices.len()];
                    if down {
                        self.tab_search_selected =
                            step_menu_selection(self.tab_search_selected, &enabled, 1);
                    } else if up {
                        self.tab_search_selected =
                            step_menu_selection(self.tab_search_selected, &enabled, -1);
                    } else if enter {
                        let pick = self
                            .tab_search_selected
                            .and_then(|pos| matching_tab_indices.get(pos).copied())
                            .or_else(|| matching_tab_indices.first().copied());
                        if let Some(idx) = pick {
                            selected_tab = Some(idx);
                            self.tab_search_open = false;
                            self.tab_search_query.clear();
                            self.tab_search_selected = None;
                        }
                    }
                }
            }
            list_top = search_rect.bottom() + 8.0;
        }
        let update_notice = match &self.update_status {
            update_check::UpdateCheckStatus::Available(info)
                if self.dismissed_update_version.as_deref() != Some(info.version.as_str()) =>
            {
                Some(info.clone())
            }
            _ => None,
        };
        let mut open_update_url: Option<String> = None;
        let mut dismiss_update_ver: Option<String> = None;
        let list_bottom = if let Some(info) = &update_notice {
            let notice_h = 32.0;
            let notice_rect = Rect::from_min_max(
                Pos2::new(inner.left(), settings_rect.top() - 10.0 - notice_h),
                Pos2::new(inner.right(), settings_rect.top() - 10.0),
            );
            let dismiss_rect = Rect::from_center_size(
                Pos2::new(notice_rect.right() - 14.0, notice_rect.center().y),
                Vec2::splat(20.0),
            );
            let click_rect = Rect::from_min_max(
                notice_rect.min,
                Pos2::new(dismiss_rect.left() - 2.0, notice_rect.bottom()),
            );
            let click_resp =
                ui.interact(click_rect, Id::new("crow_update_notice_open"), Sense::click());
            let dismiss_resp = ui.interact(
                dismiss_rect,
                Id::new("crow_update_notice_dismiss"),
                Sense::click(),
            );
            ui.painter().rect(
                notice_rect,
                CornerRadius::same(9),
                if click_resp.hovered() {
                    theme::rgba_mix(palette.blue, 38)
                } else {
                    theme::rgba_mix(palette.blue, 22)
                },
                Stroke::new(1.0_f32, theme::rgba_mix(palette.blue, 90)),
                StrokeKind::Inside,
            );
            ui.painter().circle_filled(
                Pos2::new(notice_rect.left() + 12.0, notice_rect.center().y),
                3.5,
                palette.blue,
            );
            ui.painter().text(
                Pos2::new(notice_rect.left() + 22.0, notice_rect.center().y),
                Align2::LEFT_CENTER,
                format!("Update v{} available", truncate(&info.version, 12)),
                FontId::proportional(11.5),
                palette.text,
            );
            paint_browser_icon(
                ui.painter(),
                Rect::from_center_size(dismiss_rect.center(), Vec2::splat(9.5)),
                BrowserIcon::Close,
                if dismiss_resp.hovered() {
                    palette.text
                } else {
                    palette.muted
                },
            );
            if click_resp.clicked() && !self.settings_open {
                open_update_url = Some(info.release_url.clone());
            }
            if dismiss_resp.clicked() && !self.settings_open {
                dismiss_update_ver = Some(info.version.clone());
            }
            let _ = click_resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Open release page");
            let _ = dismiss_resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Dismiss update notice");
            notice_rect.top() - 10.0
        } else {
            settings_rect.top() - 14.0
        };
        let list_rect = Rect::from_min_max(
            Pos2::new(inner.left(), list_top),
            Pos2::new(inner.right(), list_bottom.max(list_top)),
        );
        let row_height = if self.settings.compact_tabs { 30.0 } else { 36.0 };
        let sidebar_hit = self.sidebar_hit_rect_for(screen, progress);
        let dragging_id = self.tab_drag.as_ref().map(|drag| drag.tab_id);
        let frame_dt = ui.input(|input| input.stable_dt).clamp(0.0, 0.05);
        let mut row_centers: Vec<(usize, f32)> = Vec::with_capacity(self.tabs.len());
        let mut close_rects: Vec<(u64, Rect)> = Vec::with_capacity(self.tabs.len());
        let mut folder_header_rects: Vec<(u64, Rect)> = Vec::new();
        let mut folder_menu_request: Option<(u64, Pos2)> = None;
        let searching_tabs = self.tab_search_open && !self.tab_search_query.trim().is_empty();
        let sidebar_rows: Vec<SidebarListRow> = if searching_tabs {
            matching_tab_indices
                .iter()
                .map(|&index| SidebarListRow::Tab { index })
                .collect()
        } else {
            let mut rows = Vec::new();
            for (index, tab) in self.tabs.iter().enumerate() {
                if tab.pinned || self.tab_folder_id(tab).is_none() {
                    rows.push(SidebarListRow::Tab { index });
                }
            }
            for folder in &self.tab_folders {
                let count = self
                    .tabs
                    .iter()
                    .filter(|tab| !tab.pinned && tab.folder_id == Some(folder.id))
                    .count();
                if count == 0 {
                    continue;
                }
                rows.push(SidebarListRow::Folder {
                    id: folder.id,
                    name: folder.name.clone(),
                    collapsed: folder.collapsed,
                    count,
                });
                if !folder.collapsed {
                    for (index, tab) in self.tabs.iter().enumerate() {
                        if !tab.pinned && tab.folder_id == Some(folder.id) {
                            rows.push(SidebarListRow::Tab { index });
                        }
                    }
                }
            }
            rows
        };

        let tab_search_highlight_index = if self.tab_search_open {
            self.tab_search_selected
                .and_then(|pos| matching_tab_indices.get(pos).copied())
        } else {
            None
        };
        let mut list_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(list_rect)
                .layout(Layout::top_down(Align::Min)),
        );
        list_ui.set_clip_rect(list_rect.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical()
            .id_salt("crow_tabs_scroll")
            .auto_shrink([false, false])
            .show(&mut list_ui, |ui| {
                ui.spacing_mut().item_spacing = Vec2::new(0.0, TAB_ROW_GAP);
                if sidebar_rows.is_empty() {
                    ui.add_space(10.0);
                    ui.label(
                        egui::RichText::new("No matching tabs")
                            .size(12.5)
                            .color(palette.faint),
                    );
                    return;
                }
                let mut pending_shift = 0.0_f32;
                for row in &sidebar_rows {
                    if let SidebarListRow::Folder {
                        id: folder_id,
                        name,
                        collapsed,
                        count,
                    } = row
                    {
                        let header_h = if self.settings.compact_tabs { 26.0 } else { 30.0 };
                        let row_width = ui.available_width();
                        let (base_header_rect, _) = ui
                            .allocate_exact_size(Vec2::new(row_width, header_h), Sense::hover());
                        let header_rect =
                            base_header_rect.translate(Vec2::new(0.0, -pending_shift));
                        folder_header_rects.push((*folder_id, header_rect));
                        let drag_target = self
                            .tab_drag
                            .as_ref()
                            .and_then(|drag| drag.folder_drop_target)
                            == Some(*folder_id);
                        let chevron_center = Pos2::new(
                            header_rect.left() + 14.0,
                            header_rect.center().y,
                        );
                        let menu_btn_rect = Rect::from_center_size(
                            Pos2::new(header_rect.right() - 14.0, header_rect.center().y),
                            Vec2::splat(22.0),
                        );
                        let head_resp = ui.interact(
                            header_rect,
                            Id::new(("crow_folder_header", *folder_id)),
                            Sense::click(),
                        );
                        let menu_resp = ui.interact(
                            menu_btn_rect,
                            Id::new(("crow_folder_menu_btn", *folder_id)),
                            Sense::click(),
                        );
                        let hovered = head_resp.hovered() || menu_resp.hovered();
                        let painter = ui.painter().clone();
                        if drag_target {
                            painter.rect(
                                header_rect,
                                CornerRadius::same(9),
                                theme::rgba_mix(palette.blue, 46),
                                Stroke::new(1.5_f32, palette.blue),
                                StrokeKind::Inside,
                            );
                        } else if hovered || menu_resp.is_pointer_button_down_on() {
                            painter.rect_filled(header_rect, CornerRadius::same(9), palette.hover);
                        }
                        let chevron_color = if hovered {
                            palette.text
                        } else {
                            palette.muted
                        };
                        let chevron_stroke = Stroke::new(1.6_f32, chevron_color);
                        let cx = chevron_center.x;
                        let cy = chevron_center.y;
                        if *collapsed {
                            painter.line_segment(
                                [Pos2::new(cx - 2.5, cy - 4.0), Pos2::new(cx + 2.0, cy)],
                                chevron_stroke,
                            );
                            painter.line_segment(
                                [Pos2::new(cx + 2.0, cy), Pos2::new(cx - 2.5, cy + 4.0)],
                                chevron_stroke,
                            );
                        } else {
                            painter.line_segment(
                                [Pos2::new(cx - 4.0, cy - 2.0), Pos2::new(cx, cy + 2.5)],
                                chevron_stroke,
                            );
                            painter.line_segment(
                                [Pos2::new(cx, cy + 2.5), Pos2::new(cx + 4.0, cy - 2.0)],
                                chevron_stroke,
                            );
                        }
                        bookmarks_ui::paint_folder_icon(
                            &painter,
                            Pos2::new(header_rect.left() + 32.0, header_rect.center().y),
                            5.4,
                            if *collapsed {
                                palette.muted
                            } else {
                                palette.blue
                            },
                        );
                        painter.text(
                            Pos2::new(menu_btn_rect.left() - 4.0, header_rect.center().y),
                            Align2::RIGHT_CENTER,
                            count.to_string(),
                            FontId::proportional(11.0),
                            palette.faint,
                        );
                        for dx in [-3.5_f32, 0.0, 3.5] {
                            painter.circle_filled(
                                Pos2::new(menu_btn_rect.center().x + dx, menu_btn_rect.center().y),
                                1.2,
                                if menu_resp.hovered() {
                                    palette.text
                                } else {
                                    palette.muted
                                },
                            );
                        }
                        let name_left = header_rect.left() + 46.0;
                        let name_right = menu_btn_rect.left() - 24.0;
                        let max_chars = (((name_right - name_left) / 7.2).floor() as usize).max(4);
                        painter.text(
                            Pos2::new(name_left, header_rect.center().y),
                            Align2::LEFT_CENTER,
                            truncate(name, max_chars),
                            FontId::proportional(if self.settings.compact_tabs {
                                12.5
                            } else {
                                13.5
                            }),
                            palette.text,
                        );
                        if head_resp.clicked() && !menu_resp.clicked() {
                            self.toggle_folder_collapsed(*folder_id);
                            self.tab_menu = None;
                            self.folder_menu = None;
                        }
                        if head_resp.secondary_clicked() || menu_resp.clicked() {
                            let pos = ui
                                .input(|input| input.pointer.interact_pos())
                                .or(pointer_pos)
                                .unwrap_or_else(|| header_rect.right_bottom());
                            folder_menu_request = Some((*folder_id, pos));
                        }
                        let _ = head_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        let _ = menu_resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Folder options");
                        continue;
                    }
                    let SidebarListRow::Tab { index } = *row else {
                        continue;
                    };
                    let tab = &self.tabs[index];
                    let tab_id = tab.tab_id;
                    let pinned = tab.pinned;
                    let search_selected = tab_search_highlight_index == Some(index);
                    let snapshot = tab
                        .page
                        .snapshot
                        .try_read()
                        .ok()
                        .map(|value| value.clone())
                        .unwrap_or_default();
                    let title = if tab.is_home && snapshot.url == "about:blank" {
                        "New tab".to_owned()
                    } else if !snapshot.title.is_empty() {
                        snapshot.title.clone()
                    } else if snapshot.loading {
                        "Loading…".to_owned()
                    } else {
                        compact_address(&snapshot.url)
                    };
                    let active = index == self.active_tab;
                    let closing = tab.is_closing;
                    let is_dragged = dragging_id == Some(tab_id);
                    let appear_t = tab.appeared_at.map(|start| {
                        (start.elapsed().as_secs_f32() / TAB_CREATE_ANIMATION_SECONDS)
                            .clamp(0.0, 1.0)
                    });
                    let appear_animating = appear_t.is_some_and(|t| t < 1.0);
                    let appear_eased = appear_t
                        .map(egui::emath::easing::cubic_out)
                        .unwrap_or(1.0);
                    let appear_remaining = 1.0 - appear_eased;
                    let appear_alpha = appear_t
                        .map(|t| {
                            let f = (t / 0.65).clamp(0.0, 1.0);
                            f * f * (3.0 - 2.0 * f)
                        })
                        .unwrap_or(1.0);
                    let close_t = if closing {
                        tab.closing_started_at
                            .map(|start| {
                                (start.elapsed().as_secs_f32() / TAB_CLOSE_ANIMATION_SECONDS)
                                    .clamp(0.0, 1.0)
                            })
                            .unwrap_or(1.0)
                    } else {
                        0.0
                    };
                    let close_eased = egui::emath::easing::cubic_in_out(close_t);
                    let close_animating = closing && close_t < 1.0;
                    let row_alpha = appear_alpha * (1.0 - close_eased);

                    let row_width = ui.available_width();
                    let (base_row_rect, _) =
                        ui.allocate_exact_size(Vec2::new(row_width, row_height), Sense::hover());
                    let own_slide = if appear_t.is_some() {
                        -TAB_CREATE_SLIDE_OFFSET * appear_remaining
                    } else {
                        0.0
                    };
                    let row_rect = base_row_rect
                        .translate(Vec2::new(0.0, own_slide - pending_shift));
                    pending_shift +=
                        (row_height + TAB_ROW_GAP) * (appear_remaining + close_eased);
                    row_centers.push((index, row_rect.center().y));

                    // Smoothly animate each row toward its new slot when tabs reorder.
                    let desired_center = row_rect.center().y;
                    let visual_offset = if is_dragged {
                        self.tab_row_anim.insert(tab_id, desired_center);
                        0.0
                    } else {
                        let current = self.tab_row_anim.entry(tab_id).or_insert(desired_center);
                        let difference = desired_center - *current;
                        if difference.abs() > 0.25 {
                            let factor = 1.0 - (-20.0 * frame_dt).exp();
                            *current += difference * factor;
                            ui.ctx().request_repaint();
                            *current - desired_center
                        } else {
                            *current = desired_center;
                            0.0
                        }
                    };
                    let paint_rect = row_rect.translate(Vec2::new(0.0, visual_offset));
                    let fade = |color: Color32| fade_color(color, row_alpha);
                    let content_fade = |color: Color32| {
                        fade_color(
                            color,
                            if is_dragged { row_alpha * 0.22 } else { row_alpha },
                        )
                    };

                    let close_rect = Rect::from_center_size(
                        Pos2::new(paint_rect.right() - 18.0, paint_rect.center().y),
                        Vec2::splat(24.0),
                    );
                    let audible = snapshot.audible;
                    let muted = snapshot.muted;
                    let show_close = !pinned;
                    let audio_rect = Rect::from_center_size(
                        Pos2::new(
                            if show_close {
                                close_rect.left() - 13.0
                            } else {
                                paint_rect.right() - 18.0
                            },
                            paint_rect.center().y,
                        ),
                        Vec2::splat(24.0),
                    );
                    let title_right = if (audible || muted) && !closing {
                        audio_rect.left() - 2.0
                    } else if show_close {
                        close_rect.left() - 2.0
                    } else {
                        paint_rect.right() - 10.0
                    };
                    let title_rect = Rect::from_min_max(
                        paint_rect.min,
                        Pos2::new(title_right, paint_rect.bottom()),
                    );
                    if show_close {
                        close_rects.push((tab_id, close_rect));
                    }
                    let title_response = ui.interact(
                        title_rect,
                        ui.id().with(("tab_select", tab_id)),
                        if closing {
                            Sense::hover()
                        } else {
                            Sense::click_and_drag()
                        },
                    );
                    let close_response = ui.interact(
                        close_rect,
                        ui.id().with(("tab_close", tab_id)),
                        if closing || !show_close {
                            Sense::hover()
                        } else {
                            Sense::click()
                        },
                    );
                    let audio_response = if (audible || muted) && !closing {
                        Some(ui.interact(
                            audio_rect,
                            ui.id().with(("tab_audio", tab_id)),
                            Sense::click(),
                        ))
                    } else {
                        None
                    };
                    let title_fx = theme::PressFx::new(ui.ctx(), &title_response);
                    let close_fx = theme::PressFx::new(ui.ctx(), &close_response);

                    // Dragging anywhere outside the close 'X' starts a tab drag.
                    if title_response.drag_started_by(egui::PointerButton::Primary)
                        && !closing
                        && self.tab_drag.is_none()
                        && self.tab_menu.is_none()
                        && self.handoff_in_flight.is_none()
                        && self.detaching_tab_id.is_none()
                    {
                        self.tab_close_hold = None;
                        let pointer = ui
                            .input(|input| input.pointer.interact_pos())
                            .unwrap_or(paint_rect.center());
                        let (cursor_rx, cursor_stop) = multiwindow::spawn_cursor_poller();
                        self.tab_drag = Some(TabDragState {
                            tab_id,
                            started_at: Instant::now(),
                            grab_offset: pointer - paint_rect.center(),
                            cursor_rx,
                            cursor_stop,
                            global_pointer: None,
                            outside_sidebar: false,
                            last_ghost_center_y: paint_rect.center().y,
                            folder_drop_target: None,
                        });
                    }

                    // Hold the 'X' before the ring starts; a short click closes normally.
                    if !closing
                        && show_close
                        && pointer_down
                        && self.tab_drag.is_none()
                        && self.tab_close_hold.is_none()
                        && self.tab_menu.is_none()
                        && close_response.is_pointer_button_down_on()
                    {
                        self.tab_close_hold = Some(TabCloseHold {
                            tab_id,
                            started_at: Instant::now(),
                            triggered: false,
                        });
                    }

                    let hold_progress = self.tab_close_hold.as_ref().and_then(|hold| {
                        if hold.tab_id != tab_id {
                            return None;
                        }
                        let elapsed = hold.started_at.elapsed().as_secs_f32();
                        if elapsed < TAB_HOLD_RING_DELAY_SECONDS {
                            return None;
                        }
                        let span = TAB_HOLD_CLEAR_SECONDS - TAB_HOLD_RING_DELAY_SECONDS;
                        Some(((elapsed - TAB_HOLD_RING_DELAY_SECONDS) / span).clamp(0.0, 1.0))
                    });
                    if hold_progress.is_some() || appear_animating || close_animating {
                        ui.ctx().request_repaint();
                    }

                    let painter = if closing {
                        let visible_height = (row_height * (1.0 - close_eased)).max(0.0);
                        let clip = Rect::from_min_size(
                            paint_rect.min,
                            Vec2::new(paint_rect.width(), visible_height),
                        );
                        ui.painter().with_clip_rect(clip)
                    } else {
                        ui.painter().clone()
                    };
                    if is_dragged {
                        painter.rect(
                            paint_rect,
                            CornerRadius::same(9),
                            fade(palette.active),
                            Stroke::new(
                                1.0_f32,
                                fade(theme::rgba_mix(palette.blue, 150)),
                            ),
                            StrokeKind::Inside,
                        );
                    } else if active && !closing {
                        painter.rect_filled(paint_rect, CornerRadius::same(9), fade(palette.active));
                    } else if !closing
                        && (title_response.hovered()
                            || title_response.is_pointer_button_down_on()
                            || search_selected)
                    {
                        painter.rect_filled(paint_rect, CornerRadius::same(9), fade(palette.hover));
                    }
                    if search_selected && !closing {
                        painter.rect_stroke(
                            paint_rect,
                            CornerRadius::same(9),
                            Stroke::new(1.0_f32, fade(theme::rgba_mix(palette.blue, 160))),
                            StrokeKind::Inside,
                        );
                    }
                    if !closing {
                        if title_fx.press > 0.001 || title_fx.pulse > 0.001 {
                            painter.rect_filled(
                                paint_rect,
                                CornerRadius::same(9),
                                fade(title_fx.fill(palette)),
                            );
                        }
                        title_fx.paint_pulse(
                            &painter,
                            paint_rect,
                            CornerRadius::same(9),
                            palette,
                        );
                    }
                    let text_color = content_fade(palette.text);
                    let in_folder = self.tab_folder_id(tab).is_some();
                    let content_left = if in_folder {
                        paint_rect.left() + 12.0
                    } else {
                        paint_rect.left()
                    };
                    let tab_url = if !tab.address.is_empty() && tab.address != "about:blank" {
                        tab.address.as_str()
                    } else {
                        snapshot.url.as_str()
                    };
                    let tab_favicon = site_key_from_url(tab_url)
                        .and_then(|host| self.favicons.get(&host))
                        .map(egui::TextureHandle::id);
                    let icon_pos = Pos2::new(content_left + 18.0, paint_rect.center().y);
                    let icon_size = if self.settings.compact_tabs { 15.0 } else { 16.5 };
                    if let Some(tex) = tab_favicon {
                        painter.image(
                            tex,
                            title_fx.icon_rect(icon_pos, icon_size),
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            fade_color(Color32::WHITE, if is_dragged { row_alpha * 0.22 } else { row_alpha }),
                        );
                        if pinned {
                            painter.circle_filled(
                                Pos2::new(icon_pos.x + 6.5, icon_pos.y - 6.5),
                                2.6,
                                content_fade(palette.blue),
                            );
                        }
                    } else {
                        paint_browser_icon(
                            &painter,
                            title_fx.icon_rect(
                                icon_pos,
                                if self.settings.compact_tabs { 15.5 } else { 17.5 },
                            ),
                            if pinned {
                                BrowserIcon::Pin
                            } else {
                                BrowserIcon::Tab
                            },
                            if pinned {
                                content_fade(palette.blue)
                            } else {
                                text_color
                            },
                        );
                    }
                    let available =
                        (title_rect.right() - (content_left + 38.0) - 4.0).max(20.0);
                    let max_chars = ((available / 7.4).floor() as usize).max(3);
                    painter.text(
                        Pos2::new(content_left + 38.0, paint_rect.center().y),
                        Align2::LEFT_CENTER,
                        truncate(&title, max_chars),
                        FontId::proportional(if self.settings.compact_tabs {
                            13.0
                        } else {
                            14.0
                        }),
                        text_color,
                    );

                    if !closing
                        && let Some(response) = &audio_response
                    {
                        let audio_hovered = response.hovered();
                        let audio_pressed = response.is_pointer_button_down_on();
                        if audio_hovered || audio_pressed {
                            painter.circle_filled(
                                audio_rect.center(),
                                10.5,
                                fade(palette.active),
                            );
                        }
                        paint_browser_icon(
                            &painter,
                            Rect::from_center_size(audio_rect.center(), Vec2::splat(15.0)),
                            if muted {
                                BrowserIcon::AudioMuted
                            } else {
                                BrowserIcon::Audio
                            },
                            content_fade(if audio_hovered || audio_pressed {
                                palette.text
                            } else {
                                palette.muted
                            }),
                        );
                    }

                    if closing {
                        painter.text(
                            close_rect.center(),
                            Align2::CENTER_CENTER,
                            "…",
                            FontId::proportional(13.0),
                            content_fade(palette.muted),
                        );
                    } else if show_close {
                        let close_pressed = close_response.is_pointer_button_down_on();
                        if close_response.hovered() || close_pressed || hold_progress.is_some() {
                            painter.circle_filled(
                                close_rect.center(),
                                10.5 * close_fx.scale(),
                                fade(if close_pressed {
                                    theme::mix(palette.active, palette.text, 0.18)
                                } else {
                                    palette.active
                                }),
                            );
                        }
                        if close_fx.press > 0.001 || close_fx.pulse > 0.001 {
                            let close_visual = Rect::from_center_size(
                                close_rect.center(),
                                Vec2::splat(21.0),
                            );
                            if close_fx.press > 0.001 {
                                painter.circle_filled(
                                    close_rect.center(),
                                    10.5 * close_fx.scale(),
                                    fade(close_fx.fill(palette)),
                                );
                            }
                            close_fx.paint_pulse(
                                &painter,
                                close_visual,
                                CornerRadius::same(11),
                                palette,
                            );
                        }
                        if let Some(progress) = hold_progress {
                            // Track ring + smooth blue filling progress ring around tab 'X'.
                            painter.circle_stroke(
                                close_rect.center(),
                                10.5,
                                Stroke::new(2.0_f32, fade(theme::rgba_mix(palette.blue, 55))),
                            );
                            paint_arc_ring(
                                &painter,
                                close_rect.center(),
                                10.5,
                                progress,
                                Stroke::new(2.2_f32, fade(palette.blue)),
                            );
                        }
                        paint_browser_icon(
                            &painter,
                            close_fx.icon_rect(close_rect.center(), 11.5),
                            BrowserIcon::Close,
                            content_fade(if hold_progress.is_some() {
                                palette.blue
                            } else if close_response.hovered() || close_pressed {
                                palette.text
                            } else {
                                palette.muted
                            }),
                        );
                    }

                    if !closing
                        && title_response.clicked()
                        && self.tab_drag.is_none()
                        && self.tab_menu.is_none()
                    {
                        selected_tab = Some(index);
                    }
                    if !closing && title_response.secondary_clicked() {
                        let pos = ui
                            .input(|input| input.pointer.interact_pos())
                            .or(pointer_pos)
                            .unwrap_or_else(|| paint_rect.right_top());
                        context_menu_request = Some((tab_id, pos));
                    }
                    if let Some(response) = &audio_response {
                        if response.clicked() && self.tab_menu.is_none() {
                            mute_toggle_tab = Some(tab_id);
                        }
                        if response.secondary_clicked() {
                            let pos = ui
                                .input(|input| input.pointer.interact_pos())
                                .or(pointer_pos)
                                .unwrap_or_else(|| paint_rect.right_top());
                            context_menu_request = Some((tab_id, pos));
                        }
                    }
                    if !closing {
                        let _ = title_response
                            .on_hover_cursor(if is_dragged {
                                egui::CursorIcon::Grabbing
                            } else {
                                egui::CursorIcon::PointingHand
                            })
                            .on_hover_text(
                                "Click to switch • Right-click for options and folders • Drag to reorder, group, or detach",
                            );
                        let _ = close_response.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if let Some(response) = audio_response {
                            let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                            let _ = if muted {
                                response.on_hover_text("Unmute tab")
                            } else {
                                response.on_hover_text("Mute tab")
                            };
                        }
                    }
                }
            });
        let existing_tab_ids: HashSet<u64> = self.tabs.iter().map(|tab| tab.tab_id).collect();
        self.tab_row_anim
            .retain(|tab_id, _| existing_tab_ids.contains(tab_id));
        self.last_tab_row_centers = row_centers.iter().map(|(_, cy)| *cy).collect();

        // Highlight the sidebar when another Crow window's tab is hovering it.
        let drop_glow = ui.ctx().animate_bool_with_time(
            Id::new("crow_external_tab_drop"),
            self.external_drop_hover,
            0.12,
        );
        if drop_glow > 0.001 {
            let painter = ui.painter();
            let glow_rect = sidebar_hit.shrink(2.0);
            painter.rect_filled(
                glow_rect,
                CornerRadius::same(14),
                fade_color(palette.blue, 0.075 * drop_glow),
            );
            painter.rect_stroke(
                glow_rect,
                CornerRadius::same(14),
                Stroke::new(2.0_f32, fade_color(palette.blue, 0.85 * drop_glow)),
                StrokeKind::Inside,
            );
            let insert_idx = self
                .external_drop_local_y
                .map(|y| self.drop_insertion_index(y))
                .unwrap_or(0);
            let line_y = if row_centers.is_empty() || insert_idx == 0 {
                list_top - 4.0
            } else if insert_idx >= row_centers.len() {
                row_centers[row_centers.len() - 1].1 + row_height * 0.5 + TAB_ROW_GAP * 0.5
            } else {
                (row_centers[insert_idx - 1].1 + row_centers[insert_idx].1) * 0.5
            };
            let line_rect = Rect::from_min_max(
                Pos2::new(list_rect.left() + 4.0, line_y - 1.5),
                Pos2::new(list_rect.right() - 4.0, line_y + 1.5),
            );
            painter.rect_filled(
                line_rect,
                CornerRadius::same(2),
                fade_color(palette.blue, drop_glow),
            );
            let pill_rect = Rect::from_center_size(
                Pos2::new(list_rect.center().x, list_rect.bottom().min(screen.bottom() - 78.0) - 20.0),
                Vec2::new(176.0, 28.0),
            );
            painter.rect_filled(
                pill_rect,
                CornerRadius::same(14),
                fade_color(palette.blue, 0.92 * drop_glow),
            );
            painter.text(
                pill_rect.center(),
                Align2::CENTER_CENTER,
                "Drop to move tab here",
                FontId::proportional(12.0),
                fade_color(Color32::WHITE, drop_glow),
            );
        }

        // Cancel a hold if the pointer leaves the X button.
        let hold_left_close = self.tab_close_hold.as_ref().is_some_and(|hold| {
            pointer_down
                && pointer_pos.is_some_and(|pos| {
                    close_rects
                        .iter()
                        .find(|(id, _)| *id == hold.tab_id)
                        .is_some_and(|(_, rect)| !rect.expand(14.0).contains(pos))
                })
        });
        if hold_left_close {
            self.tab_close_hold = None;
        }

        // Track the active drag: reorder inside the sidebar or dispatch on release.
        let cancel_drag = self.tab_drag.is_some()
            && ui.input(|input| input.key_pressed(egui::Key::Escape));
        if cancel_drag {
            if let Some(drag) = self.tab_drag.take() {
                self.cancel_tab_drag(drag);
            }
        } else if self.tab_drag.is_some() {
            if pointer_down {
                let drag_tab_id = self
                    .tab_drag
                    .as_ref()
                    .map(|drag| drag.tab_id)
                    .unwrap_or_default();
                let global_pointer = self
                    .tab_drag
                    .as_ref()
                    .and_then(|drag| drag.global_pointer)
                    .or(self.drag_global_pointer)
                    .or_else(|| {
                        self.window_origin
                            .zip(pointer_pos)
                            .map(|(origin, local)| origin + local.to_vec2())
                    });
                let local_pointer = pointer_pos
                    .filter(|point| screen.expand(2.0).contains(*point))
                    .or_else(|| match (global_pointer, self.window_origin) {
                        (Some(global), Some(origin)) => {
                            Some(Pos2::new(global.x - origin.x, global.y - origin.y))
                        }
                        _ => None,
                    })
                    .or(pointer_pos);
                let inside_sidebar =
                    local_pointer.is_some_and(|pos| sidebar_hit.contains(pos));
                let dragged_pinned = self
                    .tabs
                    .iter()
                    .find(|t| t.tab_id == drag_tab_id)
                    .is_some_and(|t| t.pinned);
                let dragged_group = self
                    .tabs
                    .iter()
                    .find(|t| t.tab_id == drag_tab_id)
                    .map(|t| self.tab_group_key(t));
                let folder_target = if dragged_pinned || !inside_sidebar {
                    None
                } else {
                    local_pointer.and_then(|pos| {
                        folder_header_rects
                            .iter()
                            .find(|(id, rect)| {
                                rect.contains(pos)
                                    && self.tab_folders.iter().any(|f| f.id == *id)
                            })
                            .map(|(id, _)| *id)
                    })
                };
                if let Some(drag) = &mut self.tab_drag {
                    drag.outside_sidebar = !inside_sidebar;
                    drag.folder_drop_target = if inside_sidebar {
                        folder_target
                    } else {
                        None
                    };
                }
                let drag_folder_target = self
                    .tab_drag
                    .as_ref()
                    .and_then(|drag| drag.folder_drop_target);
                if inside_sidebar
                    && drag_folder_target.is_none()
                    && let Some(pos) = local_pointer
                    && let Some(from_idx) =
                        self.tabs.iter().position(|t| t.tab_id == drag_tab_id)
                    && let Some(dragged_group) = dragged_group
                {
                    let mut best_idx = from_idx;
                    let mut best_dist = f32::MAX;
                    for (idx, cy) in &row_centers {
                        if *idx == from_idx {
                            continue;
                        }
                        let same_group = self
                            .tabs
                            .get(*idx)
                            .is_some_and(|t| self.tab_group_key(t) == dragged_group);
                        if !same_group {
                            continue;
                        }
                        let d = (pos.y - *cy).abs();
                        if d < best_dist {
                            best_dist = d;
                            best_idx = *idx;
                        }
                    }
                    if best_idx != from_idx {
                        let active_id = self.tabs[self.active_tab].tab_id;
                        let item = self.tabs.remove(from_idx);
                        self.tabs.insert(best_idx, item);
                        if let Some(new_active) =
                            self.tabs.iter().position(|t| t.tab_id == active_id)
                        {
                            self.active_tab = new_active;
                        }
                        self.state_dirty = true;
                    }
                }
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                ui.ctx().request_repaint();
            } else if let Some(drag) = self.tab_drag.take() {
                let release_local = pointer_pos;
                let release_global = multiwindow::global_cursor_position()
                    .or(drag.global_pointer)
                    .or_else(|| {
                        self.window_origin
                            .zip(release_local)
                            .map(|(origin, local)| origin + local.to_vec2())
                    });
                let sidebar_hit_for_release = self.sidebar_hit_rect_for(screen, progress);
                self.finish_tab_drag(
                    drag,
                    release_local,
                    release_global,
                    sidebar_hit_for_release,
                );
            }
        }

        // Floating drag card for the tab being dragged, with a smooth detach/move hint.
        let mut updated_ghost_y = None;
        if let Some(drag) = &self.tab_drag {
            let drag_tab_id = drag.tab_id;
            let grab_offset = drag.grab_offset;
            let started_at = drag.started_at;
            let outside = drag.outside_sidebar;
            let global_pointer = drag.global_pointer;
            let local_pointer = pointer_pos
                .filter(|point| screen.expand(2.0).contains(*point))
                .or_else(|| match (global_pointer, self.window_origin) {
                    (Some(global), Some(origin)) => {
                        Some(Pos2::new(global.x - origin.x, global.y - origin.y))
                    }
                    _ => None,
                })
                .or(pointer_pos);
            if let (Some(local_pointer), Some(tab)) = (
                local_pointer,
                self.tabs.iter().find(|tab| tab.tab_id == drag_tab_id),
            ) {
                let title = tab_display_title(tab);
                let t = (started_at.elapsed().as_secs_f32() / 0.16).clamp(0.0, 1.0);
                let eased = egui::emath::easing::cubic_out(t);
                let outside_t = ui.ctx().animate_bool_with_time_and_easing(
                    Id::new("crow_tab_drag_outside"),
                    outside,
                    0.14,
                    egui::emath::easing::cubic_out,
                );
                let scale = 0.92 + 0.08 * eased + 0.02 * outside_t;
                let alpha = 0.45 + 0.55 * eased;
                let center = local_pointer - grab_offset + Vec2::new(0.0, 5.0 * eased);
                updated_ghost_y = Some(center.y);
                let card_rect = Rect::from_center_size(center, Vec2::new(232.0, 38.0) * scale);
                let shadow_rect = card_rect.translate(Vec2::new(0.0, 7.0 + 3.0 * outside_t));
                let painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    Id::new("crow_tab_drag_ghost"),
                ));
                painter.rect_filled(
                    shadow_rect.expand(2.0),
                    CornerRadius::same(13),
                    fade_color(Color32::from_black_alpha(120), alpha),
                );
                let fill = theme::mix(palette.active, palette.blue, 0.16 * outside_t);
                let border = theme::mix(
                    theme::rgba_mix(palette.blue, 150),
                    palette.blue,
                    outside_t,
                );
                painter.rect(
                    card_rect,
                    CornerRadius::same(11),
                    fade_color(fill, alpha),
                    Stroke::new(1.2_f32, fade_color(border, alpha)),
                    StrokeKind::Inside,
                );
                paint_browser_icon(
                    &painter,
                    Rect::from_center_size(
                        Pos2::new(card_rect.left() + 20.0, card_rect.center().y),
                        Vec2::splat(18.0),
                    ),
                    BrowserIcon::Tab,
                    fade_color(palette.text, alpha),
                );
                let max_chars = (((card_rect.width() - 52.0) / 7.4).floor() as usize).max(3);
                painter.text(
                    Pos2::new(card_rect.left() + 38.0, card_rect.center().y),
                    Align2::LEFT_CENTER,
                    truncate(&title, max_chars),
                    FontId::proportional(14.0),
                    fade_color(palette.text, alpha),
                );
                if outside_t > 0.01 {
                    let hint_text = if self.hovering_peer_sidebar {
                        "Release to move to Crow window"
                    } else if self.tabs.len() > 1 {
                        "Release to open in a new window"
                    } else {
                        "Drag to another Crow sidebar"
                    };
                    let hint_rect = Rect::from_center_size(
                        Pos2::new(card_rect.center().x, card_rect.bottom() + 18.0),
                        Vec2::new(220.0, 26.0) * (0.92 + 0.08 * outside_t),
                    );
                    painter.rect_filled(
                        hint_rect,
                        CornerRadius::same(13),
                        fade_color(palette.blue, 0.94 * alpha * outside_t),
                    );
                    painter.text(
                        hint_rect.center(),
                        Align2::CENTER_CENTER,
                        hint_text,
                        FontId::proportional(12.0),
                        fade_color(Color32::WHITE, alpha * outside_t),
                    );
                }
            }
        }
        if let (Some(y), Some(drag)) = (updated_ghost_y, &mut self.tab_drag) {
            drag.last_ghost_center_y = y;
        }

        // Resolve hold-to-clear progression or release.
        if let Some(hold) = &mut self.tab_close_hold {
            let elapsed = hold.started_at.elapsed().as_secs_f32();
            if elapsed >= TAB_HOLD_CLEAR_SECONDS && !hold.triggered {
                hold.triggered = true;
                clear_hold_tab_id = Some(hold.tab_id);
            } else if !pointer_down {
                let held_id = hold.tab_id;
                let triggered = hold.triggered;
                self.tab_close_hold = None;
                let released_on_close = pointer_pos.is_some_and(|pos| {
                    close_rects
                        .iter()
                        .find(|(id, _)| *id == held_id)
                        .is_some_and(|(_, rect)| rect.expand(6.0).contains(pos))
                });
                if !triggered
                    && elapsed < TAB_QUICK_CLICK_SECONDS
                    && released_on_close
                    && let Some(idx) = self.tabs.iter().position(|t| t.tab_id == held_id)
                {
                    closed_tab = Some(idx);
                }
            }
        }

        if let Some(tab_id) = clear_hold_tab_id {
            self.tab_close_hold = None;
            self.clear_tab_data_and_close(tab_id);
        }
        if let Some(tab_id) = mute_toggle_tab {
            self.toggle_tab_mute(tab_id);
        }
        if let Some((tab_id, pos)) = context_menu_request {
            self.tab_menu = Some(TabContextMenuState {
                tab_id,
                pos,
                selected: None,
                last_pointer: ui.input(|i| i.pointer.latest_pos()),
            });
            self.tab_close_hold = None;
            self.engine_menu = None;
            self.folder_menu = None;
        }
        if let Some((folder_id, pos)) = folder_menu_request {
            self.folder_menu = Some(FolderMenuState {
                folder_id,
                pos,
                last_pointer: ui.input(|i| i.pointer.latest_pos()),
            });
            self.tab_menu = None;
            self.tab_close_hold = None;
            self.engine_menu = None;
        }
        if let Some(star_rect) = bookmark_star_clicked {
            self.zoom_popover = None;
            self.open_or_create_bookmark_editor(star_rect);
        }
        if let Some(zoom_rect) = zoom_badge_clicked {
            self.bookmark_editor = None;
            self.engine_menu = None;
            self.tab_menu = None;
            self.zoom_popover = if self.zoom_popover.is_some() {
                None
            } else {
                Some(zoom_rect)
            };
        }
        if toggle_bookmarks_page && !self.settings_open {
            self.bookmarks_page.open = !self.bookmarks_page.open;
            self.bookmark_editor = None;
        }
        if let Some(index) = selected_tab {
            self.active_tab = index;
            self.bookmarks_page.open = false;
            self.state_dirty = true;
        }
        if let Some(index) = closed_tab {
            self.close_tab_at(index);
        }
        if open_tab {
            self.bookmarks_page.open = false;
            self.request_new_tab();
        }
        if launch_private && !self.settings_open {
            self.open_private_window();
        }
        if let Some(url) = open_update_url {
            self.request_new_tab_with_url(url);
        }
        if let Some(version) = dismiss_update_ver {
            self.dismissed_update_version = Some(version);
            self.state_dirty = true;
        }
        if toggle_downloads_panel && !self.settings_open {
            self.downloads_panel_open = !self.downloads_panel_open;
            if self.downloads_panel_open {
                self.downloads_unseen_complete = false;
                self.engine_menu = None;
                self.tab_menu = None;
                self.bookmark_editor = None;
            }
        }
        if open_settings {
            self.settings_open = true;
            self.settings_section = None;
            self.keybind_capture = None;
            self.keybind_error = None;
            self.engine_menu = None;
            self.tab_menu = None;
            self.folder_menu = None;
            self.folder_editor = None;
            self.downloads_panel_open = false;
            self.pending_clear = None;
        }
        address_navigate
    }

    fn draw_main(&mut self, ctx: &egui::Context, palette: &Palette, sidebar_progress: f32) {
        let mut navigate_to: Option<String> = None;
        let mut navigation_action: Option<&'static str> = None;
        let mut page_contrast_rect: Option<Rect> = None;
        let mut image_search = false;
        let mut settings_actions: Vec<SettingsAction> = Vec::new();
        let mut bookmark_actions: Vec<BookmarkAction> = Vec::new();
        let screen = ctx.screen_rect();
        let sidebar_width = self.sidebar_width_for(screen);
        let sidebar_animating = sidebar_progress > 0.0 && sidebar_progress < 1.0;
        let sidebar_side = self.settings.sidebar_side;
        let engine_label = self
            .settings
            .default_engine
            .label(&self.settings.custom_engines)
            .to_owned();

        let all_engine_logos = if self.settings_open {
            self.ensure_all_engine_logos(ctx)
        } else {
            [None, None, None]
        };

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT))
            .show(ctx, |ui| {
                let central = ui.max_rect();
                let (panel_rect, panel_radius) = if self.is_fullscreen {
                    (central, 0_u8)
                } else {
                    let (panel_left, panel_right) = match sidebar_side {
                        SidebarSide::Right => (
                            central.left() + MAIN_PANEL_GAP,
                            central.right() - MAIN_PANEL_GAP - sidebar_width * sidebar_progress,
                        ),
                        SidebarSide::Left => (
                            central.left() + MAIN_PANEL_GAP + sidebar_width * sidebar_progress,
                            central.right() - MAIN_PANEL_GAP,
                        ),
                    };
                    (
                        Rect::from_min_max(
                            Pos2::new(panel_left, central.top() + MAIN_PANEL_GAP),
                            Pos2::new(panel_right, central.bottom() - MAIN_PANEL_GAP),
                        ),
                        MAIN_PANEL_RADIUS as u8,
                    )
                };
                ui.painter().rect(
                    panel_rect,
                    CornerRadius::same(panel_radius),
                    palette.panel,
                    if self.is_fullscreen {
                        Stroke::NONE
                    } else {
                        Stroke::new(
                            if self.is_private { 1.4_f32 } else { 1.0_f32 },
                            if self.is_private {
                                theme::rgba_mix(palette.blue, 110)
                            } else {
                                palette.panel_border
                            },
                        )
                    },
                    StrokeKind::Inside,
                );
                let mut page_panel_rect = panel_rect;
                if let Some((ref crash_tabs, ref crash_folders, crash_active)) =
                    self.crash_restore_prompt.clone()
                    && !self.settings_open
                    && page_panel_rect.height() > 86.0
                {
                    let banner_h = 40.0;
                    let banner_rect = Rect::from_min_max(
                        page_panel_rect.min,
                        Pos2::new(page_panel_rect.right(), page_panel_rect.top() + banner_h),
                    );
                    ui.painter().rect_filled(
                        banner_rect,
                        CornerRadius {
                            nw: MAIN_PANEL_RADIUS as u8,
                            ne: MAIN_PANEL_RADIUS as u8,
                            sw: 0,
                            se: 0,
                        },
                        theme::rgba_mix(palette.blue, 24),
                    );
                    ui.painter().line_segment(
                        [
                            Pos2::new(banner_rect.left() + 8.0, banner_rect.bottom()),
                            Pos2::new(banner_rect.right() - 8.0, banner_rect.bottom()),
                        ],
                        Stroke::new(1.0_f32, theme::rgba_mix(palette.blue, 70)),
                    );
                    let restorable_count = crash_tabs
                        .iter()
                        .filter(|t| !t.url.is_empty() && t.url != "about:blank")
                        .count();
                    let label = if restorable_count == 1 {
                        "Crow closed unexpectedly — restore 1 tab from your last session?"
                            .to_owned()
                    } else {
                        format!(
                            "Crow closed unexpectedly — restore {restorable_count} tabs from your last session?"
                        )
                    };
                    ui.painter().text(
                        Pos2::new(banner_rect.left() + 16.0, banner_rect.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::proportional(12.5),
                        palette.text,
                    );
                    let dismiss_rect = Rect::from_center_size(
                        Pos2::new(banner_rect.right() - 46.0, banner_rect.center().y),
                        Vec2::new(68.0, 26.0),
                    );
                    let restore_rect = Rect::from_center_size(
                        Pos2::new(dismiss_rect.left() - 60.0, banner_rect.center().y),
                        Vec2::new(104.0, 26.0),
                    );
                    let restore_resp = ui.interact(
                        restore_rect,
                        Id::new("crow_crash_restore_accept"),
                        Sense::click(),
                    );
                    ui.painter().rect_filled(
                        restore_rect,
                        CornerRadius::same(7),
                        if restore_resp.hovered() {
                            theme::mix(palette.blue, Color32::WHITE, 0.12)
                        } else {
                            palette.blue
                        },
                    );
                    ui.painter().text(
                        restore_rect.center(),
                        Align2::CENTER_CENTER,
                        "Restore tabs",
                        FontId::proportional(12.0),
                        Color32::WHITE,
                    );
                    if restore_resp.clicked() {
                        self.restore_saved_session(
                            crash_tabs.clone(),
                            crash_folders.clone(),
                            crash_active,
                        );
                    }
                    let _ = restore_resp.on_hover_cursor(egui::CursorIcon::PointingHand);

                    let dismiss_resp = ui.interact(
                        dismiss_rect,
                        Id::new("crow_crash_restore_dismiss"),
                        Sense::click(),
                    );
                    if dismiss_resp.hovered() {
                        ui.painter()
                            .rect_filled(dismiss_rect, CornerRadius::same(7), palette.hover);
                    }
                    ui.painter().text(
                        dismiss_rect.center(),
                        Align2::CENTER_CENTER,
                        "Dismiss",
                        FontId::proportional(12.0),
                        palette.muted,
                    );
                    if dismiss_resp.clicked() {
                        self.crash_restore_prompt = None;
                    }
                    let _ = dismiss_resp.on_hover_cursor(egui::CursorIcon::PointingHand);

                    page_panel_rect = Rect::from_min_max(
                        Pos2::new(page_panel_rect.left(), banner_rect.bottom() + 1.0),
                        page_panel_rect.max,
                    );
                }
                // Permission prompt banner (camera, mic, location, notifications, clipboard).
                if let Some(prompt) = self.pending_permission_prompts.first().cloned()
                    && !self.settings_open
                    && page_panel_rect.height() > 96.0
                {
                    let banner_h = 46.0;
                    let banner_rect = Rect::from_min_max(
                        page_panel_rect.min,
                        Pos2::new(page_panel_rect.right(), page_panel_rect.top() + banner_h),
                    );
                    ui.painter().rect_filled(
                        banner_rect,
                        CornerRadius::ZERO,
                        theme::rgba_mix(palette.blue, 24),
                    );
                    ui.painter().line_segment(
                        [
                            Pos2::new(banner_rect.left() + 8.0, banner_rect.bottom()),
                            Pos2::new(banner_rect.right() - 8.0, banner_rect.bottom()),
                        ],
                        Stroke::new(1.0_f32, theme::rgba_mix(palette.blue, 80)),
                    );
                    let msg = format!(
                        "{} wants to access {}",
                        truncate(&prompt.origin, 34),
                        prompt.permission.label()
                    );
                    ui.painter().text(
                        Pos2::new(banner_rect.left() + 16.0, banner_rect.center().y),
                        Align2::LEFT_CENTER,
                        msg,
                        FontId::proportional(12.5),
                        palette.text,
                    );
                    let block_rect = Rect::from_center_size(
                        Pos2::new(banner_rect.right() - 42.0, banner_rect.center().y),
                        Vec2::new(62.0, 26.0),
                    );
                    let once_rect = Rect::from_center_size(
                        Pos2::new(block_rect.left() - 48.0, banner_rect.center().y),
                        Vec2::new(82.0, 26.0),
                    );
                    let allow_rect = Rect::from_center_size(
                        Pos2::new(once_rect.left() - 40.0, banner_rect.center().y),
                        Vec2::new(64.0, 26.0),
                    );

                    let allow_resp = ui
                        .interact(allow_rect, Id::new("crow_perm_allow"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().rect_filled(
                        allow_rect,
                        CornerRadius::same(7),
                        if allow_resp.hovered() {
                            theme::mix(palette.blue, Color32::WHITE, 0.12)
                        } else {
                            palette.blue
                        },
                    );
                    ui.painter().text(
                        allow_rect.center(),
                        Align2::CENTER_CENTER,
                        "Allow",
                        FontId::proportional(12.0),
                        Color32::WHITE,
                    );

                    let once_resp = ui
                        .interact(once_rect, Id::new("crow_perm_once"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().rect_filled(
                        once_rect,
                        CornerRadius::same(7),
                        if once_resp.hovered() {
                            palette.active
                        } else {
                            palette.hover
                        },
                    );
                    ui.painter().text(
                        once_rect.center(),
                        Align2::CENTER_CENTER,
                        "Allow once",
                        FontId::proportional(12.0),
                        palette.text,
                    );

                    let block_resp = ui
                        .interact(block_rect, Id::new("crow_perm_block"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().rect_filled(
                        block_rect,
                        CornerRadius::same(7),
                        if block_resp.hovered() {
                            theme::rgba_mix(palette.danger, 64)
                        } else {
                            theme::rgba_mix(palette.danger, 36)
                        },
                    );
                    ui.painter().text(
                        block_rect.center(),
                        Align2::CENTER_CENTER,
                        "Block",
                        FontId::proportional(12.0),
                        palette.danger,
                    );

                    if allow_resp.clicked() {
                        self.pending_permission_prompts.remove(0);
                        self.set_site_permission_decision(
                            prompt.origin.clone(),
                            prompt.permission,
                            PermissionDecision::Allow,
                        );
                        self.resolve_permission_event(&prompt, true);
                    } else if once_resp.clicked() {
                        self.pending_permission_prompts.remove(0);
                        self.resolve_permission_event(&prompt, true);
                    } else if block_resp.clicked() {
                        self.pending_permission_prompts.remove(0);
                        self.set_site_permission_decision(
                            prompt.origin.clone(),
                            prompt.permission,
                            PermissionDecision::Block,
                        );
                        self.resolve_permission_event(&prompt, false);
                    }

                    page_panel_rect = Rect::from_min_max(
                        Pos2::new(page_panel_rect.left(), banner_rect.bottom() + 1.0),
                        page_panel_rect.max,
                    );
                }

                // Download confirmation prompt banner.
                if let Some(dl_prompt) = self.pending_download_prompts.first().cloned()
                    && !self.settings_open
                    && page_panel_rect.height() > 96.0
                {
                    let banner_h = 48.0;
                    let banner_rect = Rect::from_min_max(
                        page_panel_rect.min,
                        Pos2::new(page_panel_rect.right(), page_panel_rect.top() + banner_h),
                    );
                    ui.painter().rect_filled(
                        banner_rect,
                        CornerRadius::ZERO,
                        theme::rgba_mix(palette.blue, 22),
                    );
                    ui.painter().line_segment(
                        [
                            Pos2::new(banner_rect.left() + 8.0, banner_rect.bottom()),
                            Pos2::new(banner_rect.right() - 8.0, banner_rect.bottom()),
                        ],
                        Stroke::new(1.0_f32, theme::rgba_mix(palette.blue, 76)),
                    );
                    let block_rect = Rect::from_center_size(
                        Pos2::new(banner_rect.right() - 42.0, banner_rect.center().y),
                        Vec2::new(62.0, 26.0),
                    );
                    let save_as_rect = Rect::from_center_size(
                        Pos2::new(block_rect.left() - 46.0, banner_rect.center().y),
                        Vec2::new(76.0, 26.0),
                    );
                    let save_rect = Rect::from_center_size(
                        Pos2::new(save_as_rect.left() - 38.0, banner_rect.center().y),
                        Vec2::new(60.0, 26.0),
                    );
                    let text_max_chars = (((save_rect.left() - banner_rect.left() - 28.0) / 7.0)
                        .floor() as usize)
                        .max(16);
                    let title_line = format!(
                        "Save \"{}\" from {}?",
                        truncate(&dl_prompt.filename, 28),
                        truncate(&dl_prompt.origin, 26)
                    );
                    ui.painter().text(
                        Pos2::new(banner_rect.left() + 16.0, banner_rect.center().y),
                        Align2::LEFT_CENTER,
                        truncate(&title_line, text_max_chars),
                        FontId::proportional(12.5),
                        palette.text,
                    );

                    let save_resp = ui
                        .interact(save_rect, Id::new("crow_dl_prompt_save"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().rect_filled(
                        save_rect,
                        CornerRadius::same(7),
                        if save_resp.hovered() {
                            theme::mix(palette.blue, Color32::WHITE, 0.12)
                        } else {
                            palette.blue
                        },
                    );
                    ui.painter().text(
                        save_rect.center(),
                        Align2::CENTER_CENTER,
                        "Save",
                        FontId::proportional(12.0),
                        Color32::WHITE,
                    );

                    let save_as_resp = ui
                        .interact(
                            save_as_rect,
                            Id::new("crow_dl_prompt_save_as"),
                            Sense::click(),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().rect_filled(
                        save_as_rect,
                        CornerRadius::same(7),
                        if save_as_resp.hovered() {
                            palette.active
                        } else {
                            palette.hover
                        },
                    );
                    ui.painter().text(
                        save_as_rect.center(),
                        Align2::CENTER_CENTER,
                        "Save as…",
                        FontId::proportional(12.0),
                        palette.text,
                    );

                    let block_resp = ui
                        .interact(block_rect, Id::new("crow_dl_prompt_block"), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.painter().rect_filled(
                        block_rect,
                        CornerRadius::same(7),
                        if block_resp.hovered() {
                            theme::rgba_mix(palette.danger, 64)
                        } else {
                            theme::rgba_mix(palette.danger, 36)
                        },
                    );
                    ui.painter().text(
                        block_rect.center(),
                        Align2::CENTER_CENTER,
                        "Block",
                        FontId::proportional(12.0),
                        palette.danger,
                    );

                    if save_resp.clicked() {
                        let dest = unique_destination_path(
                            &self.host.download_dir,
                            &dl_prompt.filename,
                        );
                        self.approve_pending_download(&dl_prompt.guid, dest);
                    } else if save_as_resp.clicked() {
                        let guid = dl_prompt.guid.clone();
                        let name = dl_prompt.filename.clone();
                        let start_dir = self.host.download_dir.clone();
                        let tx = self.save_as_tx.clone();
                        self.runtime.spawn(async move {
                            let dest = rfd::AsyncFileDialog::new()
                                .set_directory(&start_dir)
                                .set_file_name(&name)
                                .save_file()
                                .await
                                .map(|f| f.path().to_path_buf());
                            let _ = tx.send(DownloadSaveAsResult { guid, dest });
                        });
                    } else if block_resp.clicked() {
                        self.reject_pending_download(&dl_prompt.guid);
                        self.show_toast(format!("Blocked download: {}", dl_prompt.filename));
                    }

                    page_panel_rect = Rect::from_min_max(
                        Pos2::new(page_panel_rect.left(), banner_rect.bottom() + 1.0),
                        page_panel_rect.max,
                    );
                }

                let favicon_ids: HashMap<String, egui::TextureId> = self
                    .favicons
                    .iter()
                    .map(|(k, v)| (k.clone(), v.id()))
                    .collect();
                if !self.is_fullscreen
                    && self.settings.bookmarks_bar_visible
                    && !self.bookmarks.is_empty()
                    && page_panel_rect.height() > BOOKMARKS_BAR_HEIGHT + 40.0
                {
                    let bar_rect = Rect::from_min_max(
                        page_panel_rect.min,
                        Pos2::new(page_panel_rect.right(), page_panel_rect.top() + BOOKMARKS_BAR_HEIGHT),
                    );
                    bookmark_actions.extend(bookmarks_ui::draw_bookmarks_bar(
                        ui,
                        bar_rect,
                        &self.bookmarks,
                        &favicon_ids,
                        palette,
                        !self.settings_open,
                    ));
                    page_panel_rect = Rect::from_min_max(
                        Pos2::new(page_panel_rect.left(), bar_rect.bottom() + 1.0),
                        page_panel_rect.max,
                    );
                }
                let content_rect = Rect::from_min_max(
                    Pos2::new(page_panel_rect.left() + 12.0, page_panel_rect.top() + 8.0),
                    Pos2::new(page_panel_rect.right() - 10.0, page_panel_rect.bottom() - 10.0),
                );
                if self.bookmarks_page.open {
                    bookmark_actions.extend(bookmarks_ui::draw_bookmarks_page(
                        ui,
                        content_rect,
                        &mut self.bookmarks_page,
                        &self.bookmarks,
                        &favicon_ids,
                        self.settings.bookmarks_bar_visible,
                        palette,
                    ));
                } else if self.active_tab().is_home {
                    let (home_navigate, home_image) =
                        self.draw_home(ui, content_rect, palette, &engine_label);
                    if !self.settings_open {
                        if home_navigate.is_some() {
                            navigate_to = home_navigate;
                        }
                        if home_image {
                            image_search = true;
                        }
                    }
                } else if page_panel_rect.width() > 8.0 && page_panel_rect.height() > 8.0 {
                    let active_load_error = self
                        .active_tab()
                        .page
                        .snapshot
                        .try_read()
                        .ok()
                        .and_then(|snap| snap.load_error.clone());
                    let menu_open = self.engine_menu.is_some()
                        || self.tab_menu.is_some()
                        || self.bookmark_editor.is_some()
                        || self.downloads_panel_open
                        || self.zoom_popover.is_some();
                    if let Some(load_error) = active_load_error {
                        if let Some(action) = error_page::draw_error_page(
                            ui,
                            content_rect,
                            &load_error,
                            self.host.doh_active_on_launch,
                            palette,
                            !self.settings_open && !menu_open,
                        ) {
                            match action {
                                error_page::ErrorPageAction::Retry(url) => {
                                    navigate_to = Some(url);
                                }
                                error_page::ErrorPageAction::GoBack => {
                                    navigation_action = Some("back");
                                }
                            }
                        }
                    } else {
                        let find_focus = self.find_bar.open
                            && ui.memory(|m| m.has_focus(Id::new("crow_find_input")));
                        let pointer_in_find = self.find_bar.open
                            && ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| {
                                let bar_w = (page_panel_rect.width() - 28.0).clamp(240.0, 360.0);
                                Rect::from_min_size(
                                    Pos2::new(
                                        page_panel_rect.right() - bar_w - 14.0,
                                        page_panel_rect.top() + 14.0,
                                    ),
                                    Vec2::new(bar_w, 40.0),
                                )
                                .contains(p)
                            });
                        let settled_sidebar_w = if self.is_fullscreen || !self.settings.sidebar_visible {
                            0.0
                        } else {
                            sidebar_width
                        };
                        let settled_panel_w = if self.is_fullscreen {
                            central.width()
                        } else {
                            (central.width() - MAIN_PANEL_GAP * 2.0 - settled_sidebar_w).max(160.0)
                        };
                        let desired_viewport_size = if sidebar_animating {
                            if !self.settings.sidebar_visible {
                                // Closing sidebar: pre-resize Chromium to full width at t=0ms
                                // so the expanded page is already rendered as the sidebar slides away.
                                Some(Vec2::new(settled_panel_w, page_panel_rect.height()))
                            } else if sidebar_progress >= 0.82 {
                                // Opening sidebar: let the sidebar slide over the wider frame,
                                // then fire one clean shrink right as the sidebar lands.
                                Some(Vec2::new(settled_panel_w, page_panel_rect.height()))
                            } else {
                                None
                            }
                        } else {
                            Some(page_panel_rect.size())
                        };
                        self.draw_page(
                            ui,
                            page_panel_rect,
                            palette,
                            !sidebar_animating
                                && !self.settings_open
                                && !menu_open
                                && !find_focus
                                && !pointer_in_find,
                            desired_viewport_size,
                        );
                        page_contrast_rect = Some(page_panel_rect);
                        if !self.settings_open {
                            self.draw_find_bar(ui, page_panel_rect, palette);
                        }
                    }
                }

                if !self.is_fullscreen
                    && sidebar_progress > 0.0
                    && let Some(input) = self.draw_sidebar(ui, screen, sidebar_progress, palette)
                {
                    navigate_to = Some(input);
                }
                if self.is_fullscreen {
                    self.header_cluster_progress = 0.0;
                    let near_top = ui
                        .input(|i| i.pointer.latest_pos())
                        .is_some_and(|p| p.y <= screen.top() + 52.0);
                    let just_entered = self
                        .fullscreen_entered_at
                        .is_some_and(|t| t.elapsed() < Duration::from_secs(3));
                    if near_top || just_entered {
                        let pill_rect = Rect::from_center_size(
                            Pos2::new(screen.center().x, screen.top() + 26.0),
                            Vec2::new(210.0, 30.0),
                        );
                        let resp = ui.interact(
                            pill_rect,
                            Id::new("crow_exit_fullscreen_pill"),
                            Sense::click(),
                        );
                        ui.painter().rect(
                            pill_rect,
                            CornerRadius::same(15),
                            if resp.hovered() {
                                palette.active
                            } else {
                                theme::rgba_mix(palette.modal_surface, 224)
                            },
                            Stroke::new(1.0_f32, palette.modal_border),
                            StrokeKind::Inside,
                        );
                        ui.painter().text(
                            pill_rect.center(),
                            Align2::CENTER_CENTER,
                            "Exit full screen (F11)",
                            FontId::proportional(12.0),
                            palette.text,
                        );
                        if resp.clicked() {
                            self.set_fullscreen(ctx, false);
                        }
                        let _ = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                        if just_entered {
                            ctx.request_repaint_after(Duration::from_millis(200));
                        }
                    }
                } else {
                    self.draw_header_overlay(
                        ui,
                        screen,
                        page_contrast_rect,
                        sidebar_progress,
                        palette,
                        &mut navigation_action,
                    );
                }
                if !self.settings_open {
                    self.draw_engine_menu(ui, screen, palette);
                    self.draw_tab_menu(ui, screen, palette);
                    self.draw_folder_menu(ui, screen, palette);
                    if let Some(target) = self.draw_address_suggestions(ui, screen, palette) {
                        navigate_to = Some(target);
                    }
                    if let Some(mut editor) = self.bookmark_editor.take() {
                        let actions = bookmarks_ui::draw_bookmark_editor(
                            ui,
                            screen,
                            &mut editor,
                            &self.bookmarks,
                            palette,
                        );
                        let keep = !actions
                            .iter()
                            .any(|a| matches!(a, BookmarkAction::CloseEditor));
                        if keep {
                            self.bookmark_editor = Some(editor);
                        }
                        bookmark_actions.extend(actions);
                    }
                    self.draw_downloads_panel(ui, screen, palette);
                    self.draw_zoom_popover(ui, screen, palette);
                }

                // Render transient status toast (e.g. after hold-to-clear).
                if let Some(toast) = &self.toast {
                    if Instant::now() < toast.expires_at {
                        let font = FontId::proportional(12.5);
                        let galley = ui.painter().layout_no_wrap(
                            toast.message.clone(),
                            font.clone(),
                            palette.text,
                        );
                        let toast_rect = Rect::from_center_size(
                            Pos2::new(panel_rect.center().x, panel_rect.top() + 68.0),
                            Vec2::new(galley.size().x + 28.0, 32.0),
                        );
                        ui.painter().rect(
                            toast_rect,
                            CornerRadius::same(16),
                            palette.modal_surface,
                            Stroke::new(1.0_f32, palette.modal_border),
                            StrokeKind::Inside,
                        );
                        ui.painter().text(
                            toast_rect.center(),
                            Align2::CENTER_CENTER,
                            &toast.message,
                            font,
                            palette.text,
                        );
                        ctx.request_repaint_after(Duration::from_millis(120));
                    } else {
                        self.toast = None;
                    }
                }

                // (Settings overlay is rendered below in Order::Foreground so the GPU
                // backdrop blur captures the entire finished browser frame first.)
            });

        if self.settings_open {
            let download_dir_str = self.host.download_dir.to_string_lossy().into_owned();
            let backdrop_blur = self.backdrop_blur.clone();
            egui::Area::new(Id::new("crow_settings_layer"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .constrain(false)
                .show(ctx, |ui| {
                    ui.set_min_size(screen.size());
                    let mut view = SettingsViewContext {
                        active_section: self.settings_section,
                        theme_mode: self.settings.theme_mode,
                        sidebar_side: self.settings.sidebar_side,
                        sidebar_visible: self.settings.sidebar_visible,
                        compact_tabs: self.settings.compact_tabs,
                        bookmarks_bar_visible: self.settings.bookmarks_bar_visible,
                        search_suggestions_enabled: self.settings.search_suggestions_enabled,
                        startup_behavior: self.settings.startup_behavior,
                        default_engine: &self.settings.default_engine,
                        custom_engines: &self.settings.custom_engines,
                        history: &self.history,
                        history_filter: &mut self.history_filter,
                        downloads: &self.downloads,
                        download_dir: &download_dir_str,
                        cookies: &self.cookies,
                        cookies_loading: self.cookies_loading,
                        pending_clear: self.pending_clear,
                        vault_status: &self.vault.status,
                        storage_error: self.storage_error.as_deref(),
                        doh_enabled: self.settings.doh_enabled,
                        doh_active_on_launch: self.host.doh_active_on_launch,
                        permission_defaults: &self.settings.permission_defaults,
                        site_permissions: &self.site_permissions,
                        check_updates: self.settings.check_updates,
                        update_status: &self.update_status,
                        new_engine_name: &mut self.new_engine_name,
                        new_engine_url: &mut self.new_engine_url,
                        new_engine_error: &self.new_engine_error,
                        logo: self.logo.as_ref().map(egui::TextureHandle::id),
                        engine_logos: all_engine_logos,
                        keybinds: &self.settings.keybinds,
                        keybind_capture: self.keybind_capture,
                        keybind_error: self.keybind_error.as_deref(),
                        backdrop_blur,
                        window_radius: WINDOW_RADIUS,
                    };
                    settings_actions =
                        settings_ui::draw_settings_modal(ui, screen, palette, &mut view);
                });
        }

        if !self.settings_open {
            self.draw_folder_editor(ctx, screen, palette);
        }
        if !settings_actions.is_empty() {
            self.apply_settings_actions(settings_actions);
        }
        if !bookmark_actions.is_empty() {
            self.apply_bookmark_actions(bookmark_actions);
        }
        if image_search {
            self.choose_image_for_search();
        }
        if let Some(input) = navigate_to {
            self.bookmarks_page.open = false;
            self.navigate(&input);
        }
        if let Some(action) = navigation_action {
            self.navigate_action(action);
        }
    }

    fn draw_downloads_panel(&mut self, ui: &mut egui::Ui, screen: Rect, palette: &Palette) {
        if !self.downloads_panel_open || self.settings_open {
            return;
        }
        let width = 340.0;
        let ordered = sorted_download_indices(&self.downloads);
        let content_h = if ordered.is_empty() {
            68.0
        } else {
            (ordered.len().min(5) as f32 * 64.0 + 12.0).min(340.0)
        };
        let height = 46.0 + content_h + 36.0;
        let anchor = self.downloads_anchor.unwrap_or_else(|| {
            Rect::from_center_size(
                Pos2::new(screen.right() - 44.0, screen.bottom() - 44.0),
                Vec2::splat(40.0),
            )
        });
        let left = (anchor.right() - width).clamp(
            screen.left() + 10.0,
            (screen.right() - width - 10.0).max(screen.left() + 10.0),
        );
        let top = (anchor.top() - height - 10.0).clamp(
            screen.top() + 10.0,
            (screen.bottom() - height - 10.0).max(screen.top() + 10.0),
        );
        let panel_rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height));

        let pointer_pressed =
            ui.input(|i| i.pointer.primary_pressed() || i.pointer.secondary_pressed());
        let press_pos = ui.input(|i| i.pointer.interact_pos());
        let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if escape
            || (pointer_pressed
                && press_pos.is_some_and(|p| !panel_rect.contains(p) && !anchor.contains(p)))
        {
            self.downloads_panel_open = false;
            return;
        }

        let mut cancel_guids: Vec<String> = Vec::new();
        let mut remove_guids: Vec<String> = Vec::new();
        let mut open_paths: Vec<String> = Vec::new();
        let mut clear_finished = false;
        let mut open_settings_downloads = false;
        let download_dir_str = self.host.download_dir.to_string_lossy().into_owned();

        egui::Area::new(Id::new("crow_downloads_popover"))
            .order(egui::Order::Foreground)
            .fixed_pos(panel_rect.min)
            .constrain(false)
            .show(ui.ctx(), |ui| {
                ui.set_min_size(panel_rect.size());
                ui.painter().rect_filled(
                    panel_rect.translate(Vec2::new(0.0, 6.0)).expand(3.0),
                    CornerRadius::same(16),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 96),
                );
                ui.painter().rect(
                    panel_rect,
                    CornerRadius::same(14),
                    palette.modal_surface,
                    Stroke::new(1.0_f32, palette.modal_border),
                    StrokeKind::Inside,
                );
                let _shield =
                    ui.interact(panel_rect, Id::new("crow_downloads_popover_shield"), Sense::click());

                // Header
                let header_rect = Rect::from_min_size(panel_rect.min, Vec2::new(width, 44.0));
                ui.painter().text(
                    Pos2::new(header_rect.left() + 14.0, header_rect.center().y),
                    Align2::LEFT_CENTER,
                    "Downloads",
                    FontId::proportional(14.0),
                    palette.text,
                );
                let has_finished = self
                    .downloads
                    .iter()
                    .any(|d| d.state != DownloadState::InProgress);
                if has_finished {
                    let clr_rect = Rect::from_center_size(
                        Pos2::new(header_rect.right() - 56.0, header_rect.center().y),
                        Vec2::new(88.0, 24.0),
                    );
                    let clr_resp =
                        ui.interact(clr_rect, Id::new("crow_dl_pop_clear"), Sense::click());
                    if clr_resp.hovered() {
                        ui.painter()
                            .rect_filled(clr_rect, CornerRadius::same(6), palette.hover);
                    }
                    ui.painter().text(
                        clr_rect.center(),
                        Align2::CENTER_CENTER,
                        "Clear finished",
                        FontId::proportional(11.5),
                        if clr_resp.hovered() {
                            palette.text
                        } else {
                            palette.muted
                        },
                    );
                    if clr_resp.clicked() {
                        clear_finished = true;
                    }
                    let _ = clr_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                }
                ui.painter().line_segment(
                    [
                        Pos2::new(panel_rect.left() + 1.0, header_rect.bottom()),
                        Pos2::new(panel_rect.right() - 1.0, header_rect.bottom()),
                    ],
                    Stroke::new(1.0_f32, palette.card_border),
                );

                let footer_rect = Rect::from_min_max(
                    Pos2::new(panel_rect.left(), panel_rect.bottom() - 36.0),
                    panel_rect.max,
                );
                let list_rect = Rect::from_min_max(
                    Pos2::new(panel_rect.left() + 10.0, header_rect.bottom() + 6.0),
                    Pos2::new(panel_rect.right() - 10.0, footer_rect.top() - 6.0),
                );

                let mut list_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(list_rect)
                        .layout(Layout::top_down(Align::Min)),
                );
                list_ui.set_clip_rect(list_rect);
                egui::ScrollArea::vertical()
                    .id_salt("crow_downloads_popover_scroll")
                    .auto_shrink([false, false])
                    .show(&mut list_ui, |ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(0.0, 6.0);
                        if ordered.is_empty() {
                            ui.add_space(12.0);
                            ui.label(
                                egui::RichText::new("No downloads yet.")
                                    .size(12.5)
                                    .color(palette.muted),
                            );
                            return;
                        }
                        for index in ordered {
                            let item = &self.downloads[index];
                            let row_h = if item.state == DownloadState::InProgress {
                                58.0
                            } else {
                                52.0
                            };
                            let (row_rect, _) = ui.allocate_exact_size(
                                Vec2::new(ui.available_width(), row_h),
                                Sense::hover(),
                            );
                            ui.painter().rect(
                                row_rect,
                                CornerRadius::same(9),
                                palette.card,
                                Stroke::new(1.0_f32, palette.card_border),
                                StrokeKind::Inside,
                            );

                            let x_rect = Rect::from_center_size(
                                Pos2::new(row_rect.right() - 16.0, row_rect.top() + 20.0),
                                Vec2::splat(22.0),
                            );
                            let x_resp = ui.interact(
                                x_rect,
                                Id::new(("crow_dl_pop_x", &item.guid)),
                                Sense::click(),
                            );
                            if x_resp.hovered() {
                                ui.painter()
                                    .rect_filled(x_rect, CornerRadius::same(6), palette.hover);
                            }
                            paint_browser_icon(
                                ui.painter(),
                                Rect::from_center_size(x_rect.center(), Vec2::splat(10.5)),
                                BrowserIcon::Close,
                                if x_resp.hovered() {
                                    palette.text
                                } else {
                                    palette.muted
                                },
                            );
                            if x_resp.clicked() {
                                if item.state == DownloadState::InProgress {
                                    cancel_guids.push(item.guid.clone());
                                } else {
                                    remove_guids.push(item.guid.clone());
                                }
                            }
                            let _ = x_resp
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text(if item.state == DownloadState::InProgress {
                                    "Cancel"
                                } else {
                                    "Remove"
                                });

                            let mut action_left = x_rect.left() - 4.0;
                            if item.state == DownloadState::Done
                                && let Some(path) = &item.path
                            {
                                let folder_rect = Rect::from_center_size(
                                    Pos2::new(action_left - 24.0, row_rect.top() + 20.0),
                                    Vec2::new(44.0, 22.0),
                                );
                                let f_resp = ui.interact(
                                    folder_rect,
                                    Id::new(("crow_dl_pop_folder", &item.guid)),
                                    Sense::click(),
                                );
                                if f_resp.hovered() {
                                    ui.painter().rect_filled(
                                        folder_rect,
                                        CornerRadius::same(6),
                                        palette.active,
                                    );
                                }
                                ui.painter().text(
                                    folder_rect.center(),
                                    Align2::CENTER_CENTER,
                                    "Folder",
                                    FontId::proportional(11.0),
                                    if f_resp.hovered() {
                                        palette.text
                                    } else {
                                        palette.muted
                                    },
                                );
                                if f_resp.clicked() {
                                    open_paths.push(containing_folder_path(path, &download_dir_str));
                                }
                                let _ = f_resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("Show in folder");

                                let open_rect = Rect::from_center_size(
                                    Pos2::new(folder_rect.left() - 24.0, row_rect.top() + 20.0),
                                    Vec2::new(42.0, 22.0),
                                );
                                let o_resp = ui.interact(
                                    open_rect,
                                    Id::new(("crow_dl_pop_open", &item.guid)),
                                    Sense::click(),
                                );
                                ui.painter().rect_filled(
                                    open_rect,
                                    CornerRadius::same(6),
                                    if o_resp.hovered() {
                                        palette.active
                                    } else {
                                        palette.hover
                                    },
                                );
                                ui.painter().text(
                                    open_rect.center(),
                                    Align2::CENTER_CENTER,
                                    "Open",
                                    FontId::proportional(11.0),
                                    if o_resp.hovered() {
                                        palette.text
                                    } else {
                                        palette.muted
                                    },
                                );
                                if o_resp.clicked() {
                                    open_paths.push(path.clone());
                                }
                                let _ = o_resp
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text("Open file");
                                action_left = open_rect.left() - 6.0;
                            }

                            let max_name_chars =
                                (((action_left - (row_rect.left() + 10.0)) / 7.2).floor() as usize)
                                    .max(8);
                            ui.painter().text(
                                Pos2::new(row_rect.left() + 10.0, row_rect.top() + 16.0),
                                Align2::LEFT_CENTER,
                                truncate(&item.filename, max_name_chars),
                                FontId::proportional(12.5),
                                palette.text,
                            );

                            let (detail, detail_color) = match item.state {
                                DownloadState::InProgress => {
                                    let text = if item.total_bytes > 0 {
                                        format!(
                                            "{} / {}",
                                            format_bytes(item.received_bytes),
                                            format_bytes(item.total_bytes)
                                        )
                                    } else {
                                        format!("{} downloaded", format_bytes(item.received_bytes))
                                    };
                                    (text, palette.blue)
                                }
                                DownloadState::Failed => (
                                    item.error
                                        .clone()
                                        .unwrap_or_else(|| "Failed or canceled".into()),
                                    palette.danger,
                                ),
                                DownloadState::Done => {
                                    let size = if item.total_bytes > 0 {
                                        item.total_bytes
                                    } else {
                                        item.received_bytes
                                    };
                                    (
                                        format!(
                                            "{}  ·  {}",
                                            format_bytes(size),
                                            format_relative_time(item.started_at)
                                        ),
                                        palette.faint,
                                    )
                                }
                            };
                            ui.painter().text(
                                Pos2::new(row_rect.left() + 10.0, row_rect.top() + 34.0),
                                Align2::LEFT_CENTER,
                                truncate(&detail, 42),
                                FontId::proportional(11.0),
                                detail_color,
                            );

                            if item.state == DownloadState::InProgress {
                                let bar = Rect::from_min_max(
                                    Pos2::new(row_rect.left() + 10.0, row_rect.bottom() - 9.0),
                                    Pos2::new(row_rect.right() - 10.0, row_rect.bottom() - 5.0),
                                );
                                ui.painter()
                                    .rect_filled(bar, CornerRadius::same(2), palette.active);
                                let pct = if item.total_bytes > 0 {
                                    (item.received_bytes as f32 / item.total_bytes as f32)
                                        .clamp(0.03, 1.0)
                                } else {
                                    0.28
                                };
                                let fill = Rect::from_min_max(
                                    bar.min,
                                    Pos2::new(bar.left() + bar.width() * pct, bar.bottom()),
                                );
                                ui.painter()
                                    .rect_filled(fill, CornerRadius::same(2), palette.blue);
                            }
                        }
                    });

                // Footer row: open downloads folder & open Settings -> Downloads.
                ui.painter().line_segment(
                    [
                        Pos2::new(panel_rect.left() + 1.0, footer_rect.top()),
                        Pos2::new(panel_rect.right() - 1.0, footer_rect.top()),
                    ],
                    Stroke::new(1.0_f32, palette.card_border),
                );
                let dir_rect = Rect::from_center_size(
                    Pos2::new(footer_rect.left() + 74.0, footer_rect.center().y),
                    Vec2::new(124.0, 24.0),
                );
                let dir_resp =
                    ui.interact(dir_rect, Id::new("crow_dl_pop_open_dir"), Sense::click());
                if dir_resp.hovered() {
                    ui.painter()
                        .rect_filled(dir_rect, CornerRadius::same(6), palette.hover);
                }
                ui.painter().text(
                    dir_rect.center(),
                    Align2::CENTER_CENTER,
                    "Downloads folder",
                    FontId::proportional(11.5),
                    if dir_resp.hovered() {
                        palette.text
                    } else {
                        palette.muted
                    },
                );
                if dir_resp.clicked() {
                    open_paths.push(download_dir_str.clone());
                }
                let _ = dir_resp.on_hover_cursor(egui::CursorIcon::PointingHand);

                let all_rect = Rect::from_center_size(
                    Pos2::new(footer_rect.right() - 58.0, footer_rect.center().y),
                    Vec2::new(96.0, 24.0),
                );
                let all_resp =
                    ui.interact(all_rect, Id::new("crow_dl_pop_settings"), Sense::click());
                if all_resp.hovered() {
                    ui.painter()
                        .rect_filled(all_rect, CornerRadius::same(6), palette.hover);
                }
                ui.painter().text(
                    all_rect.center(),
                    Align2::CENTER_CENTER,
                    "All downloads",
                    FontId::proportional(11.5),
                    if all_resp.hovered() {
                        palette.text
                    } else {
                        palette.muted
                    },
                );
                if all_resp.clicked() {
                    open_settings_downloads = true;
                }
                let _ = all_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            });

        for guid in cancel_guids {
            let client = self.active_tab().page.client.clone();
            self.runtime.spawn(async move {
                let _ = client.cancel_download(&guid).await;
            });
        }
        if !remove_guids.is_empty() {
            self.downloads.retain(|d| !remove_guids.contains(&d.guid));
            self.downloads_dirty = true;
        }
        if clear_finished {
            self.downloads
                .retain(|d| d.state == DownloadState::InProgress);
            self.downloads_dirty = true;
        }
        for path in open_paths {
            open_local_path(&path);
        }
        if open_settings_downloads {
            self.downloads_panel_open = false;
            self.settings_open = true;
            self.settings_section = Some(SettingsSection::Downloads);
        }
    }

    /// Ink for a floating header control: the opposite of the page pixels behind
    /// `probe`, or the theme text color when no page texture is under it.
    fn header_ink_at(&self, probe: Rect, page_rect: Option<Rect>, palette: &Palette) -> Color32 {
        let tab = self.active_tab();
        if let Some(panel) = page_rect
            && let Some(grid) = &tab.contrast_grid
            && let Some(luma) = grid.sample_rect(probe, panel, tab.texture_logical_size)
        {
            return contrast_ink_for_luminance(luma);
        }
        palette.text
    }

    fn draw_header_overlay(
        &mut self,
        ui: &mut egui::Ui,
        screen: Rect,
        page_contrast_rect: Option<Rect>,
        sidebar_progress: f32,
        palette: &Palette,
        navigation_action: &mut Option<&'static str>,
    ) {
        let center_y = HEADER_CENTER_Y;
        if self.logo.is_none() {
            self.logo = load_icon_texture(
                ui.ctx(),
                "crow_logo",
                include_bytes!("../assets/crow-logo-light.png"),
                96,
            );
        }

        // Collapsed, the top-right corner is a single low-profile '<' against the
        // window edge. Hovering it unfolds the sidebar toggle and close buttons;
        // an open sidebar keeps them pinned open. Each glyph samples the page
        // behind it and switches to the opposite ink so it stays visible.
        let previous_layout = HeaderClusterLayout::new(screen, self.header_cluster_progress);
        let pointer = ui.input(|input| input.pointer.latest_pos());
        let reveal_hovered = pointer.is_some_and(|pos| previous_layout.hover_rect.contains(pos));
        let expanded_target = self.settings.sidebar_visible || reveal_hovered;
        let cluster_progress = ui.ctx().animate_bool_with_time_and_easing(
            Id::new("crow_header_cluster_animation"),
            expanded_target,
            HEADER_CLUSTER_ANIMATION_SECONDS,
            egui::emath::easing::cubic_out,
        );
        self.header_cluster_progress = cluster_progress;
        let layout = HeaderClusterLayout::new(screen, cluster_progress);
        let buttons_interactive = layout.progress > 0.35;
        let clicks_ready = layout.progress > 0.8;
        if ui.input(|input| input.pointer.primary_pressed()) {
            // A press that began before the buttons finished unfolding must not
            // activate whichever button slides under the pointer on release.
            self.header_controls_armed = clicks_ready;
        }
        let close_rect =
            Rect::from_center_size(layout.close_center, Vec2::splat(HEADER_CONTROL_SIZE));
        let toggle_rect =
            Rect::from_center_size(layout.toggle_center, Vec2::splat(HEADER_CONTROL_SIZE));
        let reserved_toggle_rect = layout.reserved_toggle_rect;
        let chevron_ink = self.header_ink_at(
            Rect::from_center_size(layout.chevron_center, Vec2::splat(HEADER_ICON_EXTENT)),
            page_contrast_rect,
            palette,
        );
        let close_ink = self.header_ink_at(
            Rect::from_center_size(layout.close_center, Vec2::splat(24.0)),
            page_contrast_rect,
            palette,
        );
        let toggle_ink = self.header_ink_at(
            Rect::from_center_size(layout.toggle_center, Vec2::splat(24.0)),
            page_contrast_rect,
            palette,
        );

        // Shield the edge control from the page underneath, then layer the two
        // buttons on top so they receive clicks while unfolded.
        let reveal_response = ui.interact(
            layout.hover_rect,
            Id::new("crow_header_reveal"),
            Sense::click(),
        );
        if layout.progress < 0.5 {
            let _ = reveal_response.on_hover_cursor(egui::CursorIcon::PointingHand);
        }

        if layout.chevron_alpha > 0.001 {
            paint_browser_icon(
                ui.painter(),
                Rect::from_center_size(layout.chevron_center, Vec2::splat(HEADER_ICON_EXTENT)),
                BrowserIcon::ChevronLeft,
                fade_color(chevron_ink, layout.chevron_alpha),
            );
        }

        let close_response = ui.interact(
            close_rect,
            Id::new(("crow_window", "close")),
            Sense::click(),
        );
        let toggle_response =
            ui.interact(toggle_rect, Id::new("crow_sidebar_toggle"), Sense::click());
        let buttons_alpha = layout.buttons_alpha;

        if buttons_alpha > 0.001 {
            let close_hovered = buttons_interactive && close_response.hovered();
            let close_pressed =
                buttons_interactive && close_response.is_pointer_button_down_on();
            let close_fx =
                buttons_interactive.then(|| theme::PressFx::new(ui.ctx(), &close_response));
            let close_scale = close_fx.as_ref().map_or(1.0, |fx| fx.scale());
            if close_hovered || close_pressed {
                ui.painter().circle_filled(
                    layout.close_center,
                    12.5 * close_scale,
                    fade_color(
                        theme::rgba_mix(close_ink, if close_pressed { 46 } else { 24 }),
                        buttons_alpha,
                    ),
                );
            }
            if let Some(fx) = &close_fx
                && (fx.press > 0.001 || fx.pulse > 0.001)
            {
                let fill_alpha = (56.0 * fx.press + 32.0 * fx.pulse * fx.pulse)
                    .clamp(0.0, 255.0) as u8;
                ui.painter().circle_filled(
                    layout.close_center,
                    12.5 * close_scale,
                    fade_color(theme::rgba_mix(close_ink, fill_alpha), buttons_alpha),
                );
            }
            ui.painter().circle_stroke(
                layout.close_center,
                12.0 * close_scale,
                Stroke::new(
                    1.15_f32,
                    fade_color(
                        theme::rgba_mix(
                            close_ink,
                            if close_hovered || close_pressed { 190 } else { 122 },
                        ),
                        buttons_alpha,
                    ),
                ),
            );
            let close_icon_rect = close_fx.as_ref().map_or(
                Rect::from_center_size(layout.close_center, Vec2::splat(13.5)),
                |fx| fx.icon_rect(layout.close_center, 13.5),
            );
            paint_browser_icon(
                ui.painter(),
                close_icon_rect,
                BrowserIcon::Close,
                fade_color(close_ink, buttons_alpha),
            );
            if let Some(fx) = &close_fx {
                paint_ink_pulse(
                    ui.painter(),
                    Rect::from_center_size(layout.close_center, Vec2::splat(25.0)),
                    CornerRadius::same(13),
                    close_ink,
                    fx.pulse,
                    buttons_alpha,
                );
            }

            let toggle_hovered = buttons_interactive && toggle_response.hovered();
            let toggle_pressed =
                buttons_interactive && toggle_response.is_pointer_button_down_on();
            let toggle_fx =
                buttons_interactive.then(|| theme::PressFx::new(ui.ctx(), &toggle_response));
            if toggle_hovered || toggle_pressed {
                ui.painter().rect_filled(
                    toggle_fx
                        .as_ref()
                        .map_or(toggle_rect, |fx| fx.scaled_rect(toggle_rect)),
                    CornerRadius::same(9),
                    fade_color(
                        theme::rgba_mix(toggle_ink, if toggle_pressed { 46 } else { 24 }),
                        buttons_alpha,
                    ),
                );
            }
            if let Some(fx) = &toggle_fx
                && (fx.press > 0.001 || fx.pulse > 0.001)
            {
                let fill_alpha = (56.0 * fx.press + 32.0 * fx.pulse * fx.pulse)
                    .clamp(0.0, 255.0) as u8;
                ui.painter().rect_filled(
                    fx.scaled_rect(toggle_rect),
                    CornerRadius::same(9),
                    fade_color(theme::rgba_mix(toggle_ink, fill_alpha), buttons_alpha),
                );
            }
            let toggle_icon_rect = toggle_fx.as_ref().map_or(
                Rect::from_center_size(layout.toggle_center, Vec2::splat(HEADER_ICON_EXTENT)),
                |fx| fx.icon_rect(layout.toggle_center, HEADER_ICON_EXTENT),
            );
            paint_browser_icon(
                ui.painter(),
                toggle_icon_rect,
                BrowserIcon::Sidebar,
                fade_color(toggle_ink, buttons_alpha),
            );
            if let Some(fx) = &toggle_fx {
                paint_ink_pulse(
                    ui.painter(),
                    toggle_rect,
                    CornerRadius::same(9),
                    toggle_ink,
                    fx.pulse,
                    buttons_alpha,
                );
            }
        }

        if close_response.clicked()
            && clicks_ready
            && self.header_controls_armed
            && !self.settings_open
        {
            self.flush_dirty_storage(true);
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if buttons_interactive {
            let _ = close_response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Close");
        }

        let sidebar_hint = if self.settings.sidebar_visible {
            "Hide sidebar"
        } else {
            "Show sidebar"
        };
        if toggle_response.clicked()
            && clicks_ready
            && self.header_controls_armed
            && !self.settings_open
        {
            self.settings.sidebar_visible = !self.settings.sidebar_visible;
            self.state_dirty = true;
        }
        if buttons_interactive {
            let _ = toggle_response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(sidebar_hint);
        }

        let sidebar_width = self.sidebar_width_for(screen);
        if sidebar_progress > 0.001 {
            let slide = (1.0 - sidebar_progress) * sidebar_width;
            let (logo_x, nav_start_x, drag_min_x, drag_max_x) = match self.settings.sidebar_side {
                SidebarSide::Right => {
                    let open_left = screen.right() - sidebar_width;
                    (
                        open_left + 30.0 + slide,
                        screen.right() - 189.0 + slide,
                        open_left + 60.0 + slide,
                        reserved_toggle_rect.left() - 4.0 + slide,
                    )
                }
                SidebarSide::Left => (
                    screen.left() + 38.0 - slide,
                    screen.left() + 106.0 - slide,
                    screen.left() + 60.0 - slide,
                    screen.left() + sidebar_width - 12.0 - slide,
                ),
            };

            // On the right sidebar, the moving header controls tuck in behind the
            // fixed sidebar toggle and fade out before they can touch it.
            let right_side = matches!(self.settings.sidebar_side, SidebarSide::Right);
            let header_clip = if right_side {
                Rect::from_min_max(
                    Pos2::new(screen.left(), screen.top()),
                    Pos2::new(
                        reserved_toggle_rect.left() - HEADER_SLIDE_CLIP_GAP,
                        screen.top() + 56.0,
                    ),
                )
            } else {
                Rect::from_min_max(
                    Pos2::new(screen.left(), screen.top()),
                    Pos2::new(screen.right(), screen.top() + 56.0),
                )
            };
            let edge_fade = |element_right: f32| -> f32 {
                if !right_side {
                    return 1.0;
                }
                let f = ((header_clip.right() - element_right) / HEADER_SLIDE_FADE_WIDTH)
                    .clamp(0.0, 1.0);
                f * f * (3.0 - 2.0 * f)
            };
            let header_painter = ui.painter().with_clip_rect(header_clip);

            let logo_rect =
                Rect::from_center_size(Pos2::new(logo_x, center_y), Vec2::splat(38.0));
            let logo_fade = edge_fade(logo_rect.right());
            if logo_fade > 0.001
                && let Some(logo) = &self.logo
            {
                let tint = if palette.is_light {
                    Color32::from_rgb(0x1E, 0x20, 0x26)
                } else {
                    Color32::WHITE
                };
                header_painter.image(
                    logo.id(),
                    logo_rect,
                    Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
                    fade_color(tint, logo_fade),
                );
            }

            let drag_rect = Rect::from_min_max(
                Pos2::new(drag_min_x, screen.top()),
                Pos2::new(drag_max_x, screen.top() + 56.0),
            )
            .intersect(header_clip);
            if drag_rect.is_positive() {
                let drag = ui.interact(
                    drag_rect,
                    Id::new("crow_sidebar_drag"),
                    Sense::click_and_drag(),
                );
                if drag.drag_started() && !self.settings_open {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() && !self.settings_open {
                    toggle_maximized(ui.ctx());
                }
            }

            for (i, (icon, action, tooltip)) in [
                (BrowserIcon::Back, "back", "Go back"),
                (BrowserIcon::Forward, "forward", "Go forward"),
                (BrowserIcon::Reload, "reload", "Reload page"),
            ]
            .into_iter()
            .enumerate()
            {
                let center_x = nav_start_x + i as f32 * 34.0;
                let button_rect =
                    Rect::from_center_size(Pos2::new(center_x, center_y), Vec2::splat(30.0));
                let fade = edge_fade(button_rect.right());
                let hit_rect = button_rect.intersect(header_clip);
                if fade <= 0.001 || !hit_rect.is_positive() {
                    continue;
                }
                let response = ui.interact(
                    hit_rect,
                    Id::new(("crow_header_nav", action)),
                    Sense::click(),
                );
                let hovered = response.hovered();
                let pressed = response.is_pointer_button_down_on();
                let nav_fx = theme::PressFx::new(ui.ctx(), &response);
                if hovered || pressed {
                    header_painter.rect_filled(
                        nav_fx.scaled_rect(button_rect),
                        CornerRadius::same(7),
                        fade_color(
                            if pressed {
                                theme::mix(palette.hover, palette.text, 0.12)
                            } else {
                                palette.hover
                            },
                            fade,
                        ),
                    );
                }
                if nav_fx.press > 0.001 || nav_fx.pulse > 0.001 {
                    header_painter.rect_filled(
                        button_rect,
                        CornerRadius::same(7),
                        fade_color(nav_fx.fill(palette), fade),
                    );
                }
                paint_browser_icon(
                    &header_painter,
                    nav_fx.icon_rect(button_rect.center(), HEADER_ICON_EXTENT),
                    icon,
                    fade_color(if hovered || pressed { palette.text } else { palette.muted }, fade),
                );
                if fade > 0.5 {
                    nav_fx.paint_pulse(&header_painter, button_rect, CornerRadius::same(7), palette);
                }
                if response.clicked() && !self.settings_open && fade > 0.5 {
                    *navigation_action = Some(action);
                }
                response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(tooltip);
            }
        }
    }

    fn current_engine_menu_index(&self) -> Option<usize> {
        let engines = SearchEngine::UI_ENGINES;
        for (i, engine) in engines.iter().enumerate() {
            if self.settings.default_engine == EngineChoice::from_builtin(*engine) {
                return Some(i);
            }
        }
        if let EngineChoice::Custom(id) = &self.settings.default_engine
            && let Some(pos) = self
                .settings
                .custom_engines
                .iter()
                .position(|custom| &custom.id == id)
        {
            return Some(engines.len() + pos);
        }
        Some(0)
    }

    fn draw_engine_menu(&mut self, ui: &mut egui::Ui, screen: Rect, palette: &Palette) {
        let Some(mut anchor) = self.engine_menu else {
            return;
        };
        let width = ENGINE_MENU_WIDTH;
        let row_height = 38.0;
        let padding = 5.0;
        let divider_height = 7.0;
        let engines = SearchEngine::UI_ENGINES;
        let custom_engines = self.settings.custom_engines.clone();
        let custom_count = custom_engines.len();
        let total_items = engines.len() + custom_count + 1;
        let enabled_flags = vec![true; total_items];
        let height = padding * 2.0
            + row_height * (engines.len() + custom_count) as f32
            + divider_height
            + row_height;
        let left = (anchor.trigger.center().x - width * 0.5).clamp(
            screen.left() + 8.0,
            (screen.right() - width - 8.0).max(screen.left() + 8.0),
        );
        let raw_top = if anchor.above {
            anchor.edge - height
        } else {
            anchor.edge
        };
        let top = raw_top.clamp(
            screen.top() + 8.0,
            (screen.bottom() - height - 8.0).max(screen.top() + 8.0),
        );
        let menu_rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height));

        let pointer_pressed = ui.input(|input| input.pointer.primary_pressed());
        let press_pos = ui.input(|input| input.pointer.interact_pos());
        let latest_pointer = ui.input(|input| input.pointer.latest_pos());
        let pointer_moved = latest_pointer != anchor.last_pointer && latest_pointer.is_some();
        if pointer_moved {
            anchor.last_pointer = latest_pointer;
        }
        let (escape, arrow_down, arrow_up, home_key, end_key, enter_key) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::Escape),
                input.key_pressed(egui::Key::ArrowDown),
                input.key_pressed(egui::Key::ArrowUp),
                input.key_pressed(egui::Key::Home),
                input.key_pressed(egui::Key::End),
                input.key_pressed(egui::Key::Enter),
            )
        });
        if escape
            || (pointer_pressed
                && press_pos.is_some_and(|pos| {
                    !menu_rect.contains(pos) && !anchor.trigger.contains(pos)
                }))
        {
            self.engine_menu = None;
            return;
        }

        if arrow_down {
            anchor.selected = step_menu_selection(anchor.selected, &enabled_flags, 1);
        } else if arrow_up {
            anchor.selected = step_menu_selection(anchor.selected, &enabled_flags, -1);
        } else if home_key {
            anchor.selected = first_enabled_menu_item(&enabled_flags);
        } else if end_key {
            anchor.selected = last_enabled_menu_item(&enabled_flags);
        }

        ui.painter().rect_filled(
            menu_rect.translate(Vec2::new(0.0, 4.0)).expand(2.0),
            CornerRadius::same(14),
            Color32::from_rgba_unmultiplied(0, 0, 0, 80),
        );
        ui.painter().rect(
            menu_rect,
            CornerRadius::same(13),
            theme::mix(palette.field, Color32::WHITE, if palette.is_light { 0.0 } else { 0.045 }),
            Stroke::new(1.0_f32, theme::rgba_mix(palette.text, 44)),
            StrokeKind::Inside,
        );

        let mut chosen: Option<EngineChoice> = None;
        let mut add_clicked = false;
        let current_engine = self.settings.default_engine.clone();
        let mut y = menu_rect.top() + padding;
        let mut item_idx = 0_usize;
        for engine in engines {
            let choice = EngineChoice::from_builtin(engine);
            let row_rect = Rect::from_min_size(
                Pos2::new(menu_rect.left() + padding, y),
                Vec2::new(menu_rect.width() - padding * 2.0, row_height),
            );
            let response = ui.interact(
                row_rect,
                Id::new(("crow_engine_option", engine.label())),
                Sense::click(),
            );
            let hovered = response.hovered();
            if pointer_moved && hovered {
                anchor.selected = Some(item_idx);
            }
            let selected = anchor.selected == Some(item_idx);
            let pressed = response.is_pointer_button_down_on();
            let fx = theme::PressFx::new(ui.ctx(), &response);
            let logo = self.engine_logo_texture(ui.ctx(), engine);
            let painter = ui.painter();
            if choice == current_engine {
                painter.rect_filled(
                    row_rect,
                    CornerRadius::same(9),
                    theme::rgba_mix(palette.text, 26),
                );
            } else if hovered || pressed || selected {
                painter.rect_filled(row_rect, CornerRadius::same(9), palette.hover);
            }
            if selected {
                painter.rect_stroke(
                    row_rect,
                    CornerRadius::same(9),
                    Stroke::new(1.0_f32, theme::rgba_mix(palette.blue, 170)),
                    StrokeKind::Inside,
                );
            }
            fx.paint_fill(painter, row_rect, CornerRadius::same(9), palette);
            fx.paint_pulse(painter, row_rect, CornerRadius::same(9), palette);
            paint_engine_icon(
                painter,
                fx.icon_rect(row_rect.center(), 20.0),
                engine,
                logo,
            );
            if response.clicked() || (enter_key && selected) {
                chosen = Some(choice);
            }
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(engine.label());
            y += row_height;
            item_idx += 1;
        }

        for custom in custom_engines {
            let choice = EngineChoice::Custom(custom.id.clone());
            let row_rect = Rect::from_min_size(
                Pos2::new(menu_rect.left() + padding, y),
                Vec2::new(menu_rect.width() - padding * 2.0, row_height),
            );
            let response = ui.interact(
                row_rect,
                Id::new(("crow_custom_engine_option", &custom.id)),
                Sense::click(),
            );
            let hovered = response.hovered();
            if pointer_moved && hovered {
                anchor.selected = Some(item_idx);
            }
            let selected = anchor.selected == Some(item_idx);
            let pressed = response.is_pointer_button_down_on();
            let fx = theme::PressFx::new(ui.ctx(), &response);
            if choice == current_engine {
                ui.painter().rect_filled(
                    row_rect,
                    CornerRadius::same(9),
                    theme::rgba_mix(palette.text, 26),
                );
            } else if hovered || pressed || selected {
                ui.painter()
                    .rect_filled(row_rect, CornerRadius::same(9), palette.hover);
            }
            if selected {
                ui.painter().rect_stroke(
                    row_rect,
                    CornerRadius::same(9),
                    Stroke::new(1.0_f32, theme::rgba_mix(palette.blue, 170)),
                    StrokeKind::Inside,
                );
            }
            fx.paint_fill(ui.painter(), row_rect, CornerRadius::same(9), palette);
            fx.paint_pulse(ui.painter(), row_rect, CornerRadius::same(9), palette);
            let initial = custom
                .name
                .chars()
                .next()
                .map(|c| c.to_ascii_uppercase().to_string())
                .unwrap_or_else(|| "?".into());
            ui.painter().circle_filled(
                row_rect.center(),
                10.0 * fx.scale(),
                palette.active,
            );
            ui.painter().text(
                row_rect.center(),
                Align2::CENTER_CENTER,
                initial,
                FontId::proportional(11.5),
                palette.text,
            );
            if response.clicked() || (enter_key && selected) {
                chosen = Some(choice);
            }
            response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(custom.name);
            y += row_height;
            item_idx += 1;
        }

        ui.painter().line_segment(
            [
                Pos2::new(menu_rect.left() + 11.0, y + divider_height * 0.5),
                Pos2::new(menu_rect.right() - 11.0, y + divider_height * 0.5),
            ],
            Stroke::new(1.0_f32, palette.field_border),
        );
        y += divider_height;

        let add_rect = Rect::from_min_size(
            Pos2::new(menu_rect.left() + padding, y),
            Vec2::new(menu_rect.width() - padding * 2.0, row_height),
        );
        let add_response = ui.interact(add_rect, Id::new("crow_engine_add"), Sense::click());
        let add_hovered = add_response.hovered();
        if pointer_moved && add_hovered {
            anchor.selected = Some(item_idx);
        }
        let add_selected = anchor.selected == Some(item_idx);
        let add_pressed = add_response.is_pointer_button_down_on();
        let add_fx = theme::PressFx::new(ui.ctx(), &add_response);
        if add_hovered || add_pressed || add_selected {
            ui.painter()
                .rect_filled(add_rect, CornerRadius::same(9), palette.hover);
        }
        if add_selected {
            ui.painter().rect_stroke(
                add_rect,
                CornerRadius::same(9),
                Stroke::new(1.0_f32, theme::rgba_mix(palette.blue, 170)),
                StrokeKind::Inside,
            );
        }
        add_fx.paint_fill(ui.painter(), add_rect, CornerRadius::same(9), palette);
        paint_browser_icon(
            ui.painter(),
            add_fx.icon_rect(add_rect.center(), 17.0),
            BrowserIcon::Plus,
            if add_hovered || add_pressed || add_selected {
                palette.text
            } else {
                palette.muted
            },
        );
        if add_response.clicked() || (enter_key && add_selected) {
            add_clicked = true;
        }
        add_response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Add search engine");

        add_fx.paint_pulse(ui.painter(), add_rect, CornerRadius::same(9), palette);
        if let Some(engine) = chosen {
            self.settings.default_engine = engine;
            self.state_dirty = true;
            self.engine_menu = None;
        } else if add_clicked {
            self.engine_menu = None;
            self.settings_open = true;
            self.settings_section = Some(SettingsSection::SearchEngines);
        } else {
            self.engine_menu = Some(anchor);
        }
    }

    fn draw_folder_menu(&mut self, ui: &mut egui::Ui, screen: Rect, palette: &Palette) {
        let Some(menu) = self.folder_menu else {
            return;
        };
        let Some(folder) = self
            .tab_folders
            .iter()
            .find(|folder| folder.id == menu.folder_id)
            .cloned()
        else {
            self.folder_menu = None;
            return;
        };
        #[derive(Clone, Copy)]
        enum FolderMenuAction {
            Rename,
            NewTab,
            Ungroup,
            CloseFolder,
        }
        let entries: [(&str, FolderMenuAction); 4] = [
            ("Rename…", FolderMenuAction::Rename),
            ("New tab in folder", FolderMenuAction::NewTab),
            ("Ungroup tabs", FolderMenuAction::Ungroup),
            ("Close folder", FolderMenuAction::CloseFolder),
        ];
        let width = 212.0;
        let row_height = 34.0;
        let padding = 6.0;
        let header_height = 24.0;
        let height = padding * 2.0 + header_height + row_height * entries.len() as f32;
        let left = menu.pos.x.clamp(
            screen.left() + 8.0,
            (screen.right() - width - 8.0).max(screen.left() + 8.0),
        );
        let top = if menu.pos.y + height <= screen.bottom() - 8.0 {
            menu.pos.y
        } else {
            (menu.pos.y - height).max(screen.top() + 8.0)
        };
        let menu_rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height));

        let pointer_pressed = ui.input(|input| {
            input.pointer.primary_pressed() || input.pointer.secondary_pressed()
        });
        let press_pos = ui.input(|input| input.pointer.interact_pos());
        let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
        if escape
            || (pointer_pressed && press_pos.is_some_and(|pos| !menu_rect.contains(pos)))
        {
            self.folder_menu = None;
            return;
        }

        ui.painter().rect_filled(
            menu_rect.translate(Vec2::new(0.0, 4.0)).expand(2.0),
            CornerRadius::same(14),
            Color32::from_rgba_unmultiplied(0, 0, 0, 80),
        );
        ui.painter().rect(
            menu_rect,
            CornerRadius::same(13),
            theme::mix(
                palette.field,
                Color32::WHITE,
                if palette.is_light { 0.0 } else { 0.045 },
            ),
            Stroke::new(1.0_f32, theme::rgba_mix(palette.text, 44)),
            StrokeKind::Inside,
        );
        ui.painter().text(
            Pos2::new(
                menu_rect.left() + 14.0,
                menu_rect.top() + padding + header_height * 0.5,
            ),
            Align2::LEFT_CENTER,
            truncate(&folder.name, 24),
            FontId::proportional(11.0),
            palette.faint,
        );
        let mut chosen: Option<FolderMenuAction> = None;
        let mut y = menu_rect.top() + padding + header_height;
        for (index, (label, action)) in entries.iter().enumerate() {
            let row_rect = Rect::from_min_size(
                Pos2::new(menu_rect.left() + padding, y),
                Vec2::new(menu_rect.width() - padding * 2.0, row_height),
            );
            let response = ui.interact(
                row_rect,
                Id::new(("crow_folder_menu_item", index)),
                Sense::click(),
            );
            if response.hovered() || response.is_pointer_button_down_on() {
                ui.painter()
                    .rect_filled(row_rect, CornerRadius::same(9), palette.hover);
            }
            ui.painter().text(
                Pos2::new(row_rect.left() + 12.0, row_rect.center().y),
                Align2::LEFT_CENTER,
                *label,
                FontId::proportional(13.0),
                if response.hovered() {
                    palette.text
                } else {
                    theme::mix(palette.text, palette.muted, 0.25)
                },
            );
            if response.clicked() {
                chosen = Some(*action);
            }
            let _ = response.on_hover_cursor(egui::CursorIcon::PointingHand);
            y += row_height;
        }
        let _ = menu.last_pointer;

        if let Some(action) = chosen {
            self.folder_menu = None;
            match action {
                FolderMenuAction::Rename => self.open_rename_folder(folder.id),
                FolderMenuAction::NewTab => self.request_new_tab_in_folder(folder.id),
                FolderMenuAction::Ungroup => {
                    self.ungroup_folder(folder.id);
                    self.show_toast(format!("Ungrouped \"{}\"", folder.name));
                }
                FolderMenuAction::CloseFolder => {
                    self.close_folder(folder.id);
                }
            }
        }
    }

    fn draw_folder_editor(&mut self, ctx: &egui::Context, screen: Rect, palette: &Palette) {
        let Some(mut editor) = self.folder_editor.take() else {
            return;
        };
        let creating = editor.folder_id.is_none();
        let card = Rect::from_center_size(screen.center(), Vec2::new(380.0, 176.0));
        let mut submit = false;
        let mut cancel = false;
        egui::Area::new(Id::new("crow_folder_editor_layer"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                let _shield = ui.interact(
                    screen,
                    Id::new("crow_folder_editor_shield"),
                    Sense::click(),
                );
                ui.painter().rect_filled(
                    screen,
                    CornerRadius::ZERO,
                    Color32::from_black_alpha(80),
                );
                ui.painter().rect_filled(
                    card.translate(Vec2::new(0.0, 6.0)).expand(3.0),
                    CornerRadius::same(14),
                    Color32::from_rgba_unmultiplied(0, 0, 0, 90),
                );
                ui.painter().rect(
                    card,
                    CornerRadius::same(12),
                    palette.modal_surface,
                    Stroke::new(1.0_f32, palette.modal_border),
                    StrokeKind::Inside,
                );
                ui.painter().text(
                    Pos2::new(card.left() + 20.0, card.top() + 24.0),
                    Align2::LEFT_CENTER,
                    if creating {
                        "New folder"
                    } else {
                        "Rename folder"
                    },
                    FontId::proportional(15.0),
                    palette.text,
                );
                let field_rect = Rect::from_min_size(
                    Pos2::new(card.left() + 20.0, card.top() + 48.0),
                    Vec2::new(card.width() - 40.0, 38.0),
                );
                ui.painter().rect(
                    field_rect,
                    CornerRadius::same(9),
                    palette.field,
                    Stroke::new(1.0_f32, palette.field_focus),
                    StrokeKind::Inside,
                );
                let text_rect = field_rect.shrink2(Vec2::new(10.0, 7.0));
                let edit = ui.put(
                    text_rect,
                    egui::TextEdit::singleline(&mut editor.name)
                        .id(Id::new("crow_folder_name_input"))
                        .font(FontId::proportional(13.5))
                        .text_color(palette.text)
                        .vertical_align(Align::Center)
                        .hint_text(egui::RichText::new("Folder name").color(palette.faint))
                        .desired_width(text_rect.width())
                        .frame(false)
                        .margin(egui::Margin::symmetric(0, 0)),
                );
                if editor.focus_requested {
                    edit.request_focus();
                    editor.focus_requested = false;
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    submit = true;
                }
                let button_y = card.bottom() - 22.0;
                let primary_rect = Rect::from_center_size(
                    Pos2::new(card.right() - 56.0, button_y),
                    Vec2::new(84.0, 30.0),
                );
                let cancel_rect = Rect::from_center_size(
                    Pos2::new(primary_rect.left() - 48.0, button_y),
                    Vec2::new(76.0, 30.0),
                );
                let primary_resp = ui.interact(
                    primary_rect,
                    Id::new("crow_folder_editor_primary"),
                    Sense::click(),
                );
                let cancel_resp = ui.interact(
                    cancel_rect,
                    Id::new("crow_folder_editor_cancel"),
                    Sense::click(),
                );
                if cancel_resp.hovered() {
                    ui.painter()
                        .rect_filled(cancel_rect, CornerRadius::same(8), palette.hover);
                }
                ui.painter().text(
                    cancel_rect.center(),
                    Align2::CENTER_CENTER,
                    "Cancel",
                    FontId::proportional(12.5),
                    if cancel_resp.hovered() {
                        palette.text
                    } else {
                        palette.muted
                    },
                );
                ui.painter().rect_filled(
                    primary_rect,
                    CornerRadius::same(8),
                    if primary_resp.hovered() {
                        theme::mix(palette.blue, Color32::WHITE, 0.12)
                    } else {
                        palette.blue
                    },
                );
                ui.painter().text(
                    primary_rect.center(),
                    Align2::CENTER_CENTER,
                    if creating { "Create" } else { "Save" },
                    FontId::proportional(12.5),
                    Color32::WHITE,
                );
                if primary_resp.clicked() {
                    submit = true;
                }
                if cancel_resp.clicked() {
                    cancel = true;
                }
                let _ = primary_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let _ = cancel_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let _ = edit;
            });
        if cancel {
            return;
        }
        if submit {
            self.commit_folder_editor(editor);
        } else {
            self.folder_editor = Some(editor);
        }
    }

    fn draw_tab_menu(&mut self, ui: &mut egui::Ui, screen: Rect, palette: &Palette) {
        let Some(mut menu) = self.tab_menu else {
            return;
        };
        let Some(tab_index) = self.tabs.iter().position(|tab| tab.tab_id == menu.tab_id) else {
            self.tab_menu = None;
            return;
        };
        let tab_id = menu.tab_id;
        let (muted, pinned, site_key, is_home, closing, has_other_unpinned, has_right_unpinned) = {
            let tab = &self.tabs[tab_index];
            let muted = tab
                .page
                .snapshot
                .try_read()
                .map(|snapshot| snapshot.muted)
                .unwrap_or(false);
            let site_key = Self::tab_site_key(tab);
            let has_other_unpinned = self
                .tabs
                .iter()
                .enumerate()
                .any(|(i, t)| i != tab_index && !t.pinned);
            let has_right_unpinned = self
                .tabs
                .iter()
                .skip(tab_index + 1)
                .any(|t| !t.pinned);
            (
                muted,
                tab.pinned,
                site_key,
                tab.is_home,
                tab.is_closing,
                has_other_unpinned,
                has_right_unpinned,
            )
        };
        let site_muted = site_key
            .as_ref()
            .is_some_and(|key| self.muted_sites.contains(key));
        let mut entries = vec![
            TabMenuEntry::Item {
                label: "New tab to the right".into(),
                action: TabMenuAction::NewTabRight(tab_id),
                shortcut: None,
                enabled: !closing,
            },
            TabMenuEntry::Item {
                label: "Duplicate".into(),
                action: TabMenuAction::Duplicate(tab_id),
                shortcut: None,
                enabled: !closing,
            },
            TabMenuEntry::Item {
                label: if pinned { "Unpin tab" } else { "Pin tab" }.into(),
                action: TabMenuAction::TogglePin(tab_id),
                shortcut: None,
                enabled: !closing,
            },
            TabMenuEntry::Item {
                label: "Move tab to new window".into(),
                action: TabMenuAction::Detach(tab_id),
                shortcut: None,
                enabled: !closing,
            },
        ];
        let tab_folder_id = self.tab_folder_id(&self.tabs[tab_index]);
        entries.push(TabMenuEntry::Separator);
        entries.push(TabMenuEntry::Item {
            label: "New folder with tab".into(),
            action: TabMenuAction::NewFolderWithTab(tab_id),
            shortcut: None,
            enabled: !closing && !pinned,
        });
        for folder in self
            .tab_folders
            .iter()
            .filter(|folder| Some(folder.id) != tab_folder_id)
            .take(8)
        {
            entries.push(TabMenuEntry::Item {
                label: format!("Move to folder: {}", truncate(&folder.name, 13)),
                action: TabMenuAction::MoveToFolder {
                    tab_id,
                    folder_id: folder.id,
                },
                shortcut: None,
                enabled: !closing && !pinned,
            });
        }
        if tab_folder_id.is_some() {
            entries.push(TabMenuEntry::Item {
                label: "Remove from folder".into(),
                action: TabMenuAction::RemoveFromFolder(tab_id),
                shortcut: None,
                enabled: !closing && !pinned,
            });
        }
        entries.extend([
            TabMenuEntry::Separator,
            TabMenuEntry::Item {
                label: "Reload".into(),
                action: TabMenuAction::Reload(tab_id),
                shortcut: Some(self.shortcut(KeybindAction::Reload)),
                enabled: !closing && !is_home,
            },
            TabMenuEntry::Item {
                label: "Print…".into(),
                action: TabMenuAction::Print(tab_id),
                shortcut: Some(self.shortcut(KeybindAction::Print)),
                enabled: !closing && !is_home,
            },
            TabMenuEntry::Item {
                label: if self.is_fullscreen {
                    "Exit full screen"
                } else {
                    "Full screen"
                }
                .into(),
                action: TabMenuAction::ToggleFullscreen,
                shortcut: Some(self.shortcut(KeybindAction::ToggleFullscreen)),
                enabled: true,
            },
            TabMenuEntry::Item {
                label: if muted { "Unmute tab" } else { "Mute tab" }.into(),
                action: TabMenuAction::ToggleMute(tab_id),
                shortcut: None,
                enabled: !closing,
            },
        ]);
        if let Some(key) = site_key {
            entries.push(TabMenuEntry::Item {
                label: if site_muted {
                    format!("Unmute site ({})", truncate(&key, 18))
                } else {
                    format!("Mute site ({})", truncate(&key, 18))
                },
                action: TabMenuAction::ToggleSiteMute(key),
                shortcut: None,
                enabled: !closing,
            });
        }
        entries.extend([
            TabMenuEntry::Separator,
            TabMenuEntry::Item {
                label: "Close".into(),
                action: TabMenuAction::Close(tab_id),
                shortcut: Some(self.shortcut(KeybindAction::CloseTab)),
                enabled: !closing,
            },
            TabMenuEntry::Item {
                label: "Close other tabs".into(),
                action: TabMenuAction::CloseOthers(tab_id),
                shortcut: None,
                enabled: !closing && has_other_unpinned,
            },
            TabMenuEntry::Item {
                label: "Close tabs to the right".into(),
                action: TabMenuAction::CloseRight(tab_id),
                shortcut: None,
                enabled: !closing && has_right_unpinned,
            },
            TabMenuEntry::Separator,
            TabMenuEntry::Item {
                label: "Reopen closed tab".into(),
                action: TabMenuAction::ReopenClosed,
                shortcut: Some(self.shortcut(KeybindAction::ReopenClosedTab)),
                enabled: !self.closed_tabs.is_empty(),
            },
            TabMenuEntry::Item {
                label: "Reopen last session".into(),
                action: TabMenuAction::ReopenLastSession,
                shortcut: None,
                enabled: !self.is_private && has_restorable_tabs(&self.last_session_tabs),
            },
        ]);

        let enabled_flags: Vec<bool> = entries
            .iter()
            .map(|entry| match entry {
                TabMenuEntry::Item { enabled, .. } => *enabled,
                TabMenuEntry::Separator => false,
            })
            .collect();
        if let Some(sel) = menu.selected
            && !enabled_flags.get(sel).copied().unwrap_or(false)
        {
            menu.selected = None;
        }

        let width = 242.0;
        let row_height = 34.0;
        let padding = 6.0;
        let separator_height = 9.0;
        let height = padding * 2.0
            + entries
                .iter()
                .map(|entry| match entry {
                    TabMenuEntry::Item { .. } => row_height,
                    TabMenuEntry::Separator => separator_height,
                })
                .sum::<f32>();
        let left = menu.pos.x.clamp(
            screen.left() + 8.0,
            (screen.right() - width - 8.0).max(screen.left() + 8.0),
        );
        let top = if menu.pos.y + height <= screen.bottom() - 8.0 {
            menu.pos.y
        } else {
            (menu.pos.y - height).max(screen.top() + 8.0)
        };
        let menu_rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height));

        let pointer_pressed = ui.input(|input| {
            input.pointer.primary_pressed() || input.pointer.secondary_pressed()
        });
        let press_pos = ui.input(|input| input.pointer.interact_pos());
        let latest_pointer = ui.input(|input| input.pointer.latest_pos());
        let pointer_moved = latest_pointer != menu.last_pointer && latest_pointer.is_some();
        if pointer_moved {
            menu.last_pointer = latest_pointer;
        }
        let (escape, arrow_down, arrow_up, home_key, end_key, enter_key) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::Escape),
                input.key_pressed(egui::Key::ArrowDown),
                input.key_pressed(egui::Key::ArrowUp),
                input.key_pressed(egui::Key::Home),
                input.key_pressed(egui::Key::End),
                input.key_pressed(egui::Key::Enter),
            )
        });
        if escape || (pointer_pressed && press_pos.is_some_and(|pos| !menu_rect.contains(pos))) {
            self.tab_menu = None;
            return;
        }

        if arrow_down {
            menu.selected = step_menu_selection(menu.selected, &enabled_flags, 1);
        } else if arrow_up {
            menu.selected = step_menu_selection(menu.selected, &enabled_flags, -1);
        } else if home_key {
            menu.selected = first_enabled_menu_item(&enabled_flags);
        } else if end_key {
            menu.selected = last_enabled_menu_item(&enabled_flags);
        }

        ui.painter().rect_filled(
            menu_rect.translate(Vec2::new(0.0, 4.0)).expand(2.0),
            CornerRadius::same(14),
            Color32::from_rgba_unmultiplied(0, 0, 0, 80),
        );
        ui.painter().rect(
            menu_rect,
            CornerRadius::same(13),
            theme::mix(
                palette.field,
                Color32::WHITE,
                if palette.is_light { 0.0 } else { 0.045 },
            ),
            Stroke::new(1.0_f32, theme::rgba_mix(palette.text, 44)),
            StrokeKind::Inside,
        );

        let mut chosen: Option<TabMenuAction> = None;
        let mut y = menu_rect.top() + padding;
        for (index, entry) in entries.iter().enumerate() {
            match entry {
                TabMenuEntry::Separator => {
                    ui.painter().line_segment(
                        [
                            Pos2::new(menu_rect.left() + 12.0, y + separator_height * 0.5),
                            Pos2::new(menu_rect.right() - 12.0, y + separator_height * 0.5),
                        ],
                        Stroke::new(1.0_f32, palette.field_border),
                    );
                    y += separator_height;
                }
                TabMenuEntry::Item {
                    label,
                    action,
                    shortcut,
                    enabled,
                } => {
                    let row_rect = Rect::from_min_size(
                        Pos2::new(menu_rect.left() + padding, y),
                        Vec2::new(menu_rect.width() - padding * 2.0, row_height),
                    );
                    let response = ui.interact(
                        row_rect,
                        Id::new(("crow_tab_menu_item", index)),
                        if *enabled {
                            Sense::click()
                        } else {
                            Sense::hover()
                        },
                    );
                    let hovered = *enabled && response.hovered();
                    if pointer_moved && hovered {
                        menu.selected = Some(index);
                    }
                    let selected = *enabled && menu.selected == Some(index);
                    let pressed = *enabled && response.is_pointer_button_down_on();
                    let fx = theme::PressFx::new(ui.ctx(), &response);
                    let painter = ui.painter();
                    if hovered || pressed || selected {
                        painter.rect_filled(row_rect, CornerRadius::same(9), palette.hover);
                    }
                    if selected {
                        painter.rect_stroke(
                            row_rect,
                            CornerRadius::same(9),
                            Stroke::new(1.0_f32, theme::rgba_mix(palette.blue, 140)),
                            StrokeKind::Inside,
                        );
                    }
                    fx.paint_fill(painter, row_rect, CornerRadius::same(9), palette);
                    if *enabled {
                        fx.paint_pulse(painter, row_rect, CornerRadius::same(9), palette);
                    }
                    painter.text(
                        Pos2::new(row_rect.left() + 12.0, row_rect.center().y),
                        Align2::LEFT_CENTER,
                        label.as_str(),
                        FontId::proportional(13.0),
                        if !*enabled {
                            palette.faint
                        } else if hovered || pressed || selected {
                            palette.text
                        } else {
                            theme::mix(palette.text, palette.muted, 0.25)
                        },
                    );
                    if let Some(shortcut) = shortcut {
                        painter.text(
                            Pos2::new(row_rect.right() - 10.0, row_rect.center().y),
                            Align2::RIGHT_CENTER,
                            shortcut.as_str(),
                            FontId::proportional(11.5),
                            if *enabled {
                                palette.muted
                            } else {
                                palette.faint
                            },
                        );
                    }
                    if *enabled && (response.clicked() || (enter_key && selected)) {
                        chosen = Some(action.clone());
                    }
                    if *enabled {
                        let _ = response.on_hover_cursor(egui::CursorIcon::PointingHand);
                    }
                    y += row_height;
                }
            }
        }

        if let Some(action) = chosen {
            self.tab_menu = None;
            match action {
                TabMenuAction::NewTabRight(tab_id) => {
                    if let Some(index) = self.tabs.iter().position(|tab| tab.tab_id == tab_id) {
                        let folder_id = self.tab_folder_id(&self.tabs[index]);
                        self.request_new_tab_at_in(index + 1, None, true, folder_id);
                    }
                }
                TabMenuAction::Duplicate(tab_id) => self.duplicate_tab(tab_id),
                TabMenuAction::TogglePin(tab_id) => self.toggle_pin_tab(tab_id),
                TabMenuAction::Detach(tab_id) => self.detach_tab_to_new_window(tab_id),
                TabMenuAction::Reload(tab_id) => self.reload_tab(tab_id),
                TabMenuAction::Print(tab_id) => self.print_tab(tab_id),
                TabMenuAction::ToggleFullscreen => {
                    let next = !self.is_fullscreen;
                    self.set_fullscreen(ui.ctx(), next);
                }
                TabMenuAction::ToggleMute(tab_id) => self.toggle_tab_mute(tab_id),
                TabMenuAction::ToggleSiteMute(site_key) => self.toggle_site_mute(site_key),
                TabMenuAction::Close(tab_id) => {
                    if let Some(index) = self.tabs.iter().position(|tab| tab.tab_id == tab_id) {
                        self.close_tab_at(index);
                    }
                }
                TabMenuAction::CloseOthers(tab_id) => self.close_other_tabs(tab_id),
                TabMenuAction::CloseRight(tab_id) => self.close_tabs_to_right(tab_id),
                TabMenuAction::ReopenClosed => self.reopen_closed_tab(),
                TabMenuAction::ReopenLastSession => {
                    let tabs = self.last_session_tabs.clone();
                    let folders = self.last_session_folders.clone();
                    let active = self.last_session_active_tab;
                    self.restore_saved_session(tabs, folders, active);
                }
                TabMenuAction::NewFolderWithTab(tab_id) => self.open_new_folder_for_tab(tab_id),
                TabMenuAction::MoveToFolder { tab_id, folder_id } => {
                    let name = self
                        .tab_folders
                        .iter()
                        .find(|folder| folder.id == folder_id)
                        .map(|folder| folder.name.clone())
                        .unwrap_or_default();
                    self.move_tab_to_folder(tab_id, Some(folder_id));
                    if !name.is_empty() {
                        self.show_toast(format!("Moved tab to \"{name}\""));
                    }
                }
                TabMenuAction::RemoveFromFolder(tab_id) => {
                    self.move_tab_to_folder(tab_id, None);
                }
            }
        } else {
            self.tab_menu = Some(menu);
        }
    }

    fn draw_home(
        &mut self,
        ui: &mut egui::Ui,
        content: Rect,
        palette: &Palette,
        engine_label: &str,
    ) -> (Option<String>, bool) {
        let active_index = self.active_tab;
        let engine_choice = self.settings.default_engine.clone();
        let builtin_for_icon = engine_choice.as_builtin().unwrap_or(SearchEngine::Google);
        let bar_width = (content.width() * 0.56)
            .clamp(380.0, 660.0)
            .min((content.width() - 24.0).max(200.0));
        let bar_height = 58.0;
        let bar_rect = Rect::from_center_size(
            content.center(),
            Vec2::new(bar_width, bar_height),
        );
        let input_id = Id::new(("home_search", active_index));
        let input_focused = ui.memory(|memory| memory.has_focus(input_id));
        let bar_hovered = ui.rect_contains_pointer(bar_rect);
        ui.painter().rect(
            bar_rect,
            CornerRadius::same(20),
            palette.field,
            Stroke::new(
                1.0_f32,
                if input_focused {
                    palette.field_focus
                } else if bar_hovered {
                    theme::rgba_mix(palette.text, 36)
                } else {
                    palette.field_border
                },
            ),
            StrokeKind::Inside,
        );

        let engine_rect = Rect::from_center_size(
            Pos2::new(bar_rect.left() + 30.0, bar_rect.center().y),
            Vec2::splat(32.0),
        );
        let engine_logo = engine_choice
            .as_builtin()
            .and_then(|b| self.engine_logo_texture(ui.ctx(), b));
        let engine_response = engine_button(
            ui,
            engine_rect,
            Id::new(("home_engine", active_index)),
            &engine_choice,
            builtin_for_icon,
            engine_logo,
            engine_label,
            palette,
        );
        if engine_response.clicked() && !self.settings_open {
            self.tab_menu = None;
            self.engine_menu = if self.engine_menu.is_some() {
                None
            } else {
                Some(EngineMenuAnchor {
                    trigger: engine_rect,
                    edge: bar_rect.top() - 8.0,
                    above: true,
                    selected: self.current_engine_menu_index(),
                    last_pointer: ui.input(|i| i.pointer.latest_pos()),
                })
            };
        }
        engine_response.on_hover_text("Change search engine");

        let image_rect = Rect::from_center_size(
            Pos2::new(bar_rect.right() - 68.0, bar_rect.center().y),
            Vec2::splat(32.0),
        );
        let image_response = ui.interact(
            image_rect,
            Id::new(("home_image_search", active_index)),
            Sense::click(),
        );
        let image_pressed = image_response.is_pointer_button_down_on();
        let image_fx = theme::PressFx::new(ui.ctx(), &image_response);
        if image_response.hovered() || image_pressed {
            ui.painter().rect_filled(
                image_fx.scaled_rect(image_rect),
                CornerRadius::same(9),
                if image_pressed {
                    theme::mix(palette.hover, palette.text, 0.12)
                } else {
                    palette.hover
                },
            );
        }
        image_fx.paint_fill(ui.painter(), image_rect, CornerRadius::same(9), palette);
        image_fx.paint_pulse(ui.painter(), image_rect, CornerRadius::same(9), palette);
        paint_browser_icon(
            ui.painter(),
            image_fx.icon_rect(image_rect.center(), 18.0),
            BrowserIcon::Image,
            if image_response.hovered() || image_pressed {
                palette.text
            } else {
                palette.muted
            },
        );
        let image_search = image_response.clicked();
        let _ = image_response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Search by image");

        let go_rect = Rect::from_center_size(
            Pos2::new(bar_rect.right() - 30.0, bar_rect.center().y),
            Vec2::splat(32.0),
        );
        let go_response = ui.interact(
            go_rect,
            Id::new(("home_search_button", active_index)),
            Sense::click(),
        );
        let go_pressed = go_response.is_pointer_button_down_on();
        let go_fx = theme::PressFx::new(ui.ctx(), &go_response);
        let go_fill = if go_pressed {
            theme::mix(palette.accent, Color32::BLACK, 0.2)
        } else if go_response.hovered() {
            theme::mix(palette.accent, Color32::BLACK, 0.12)
        } else {
            palette.accent
        };
        let go_radius = 14.0 * go_fx.scale();
        ui.painter().circle_filled(go_rect.center(), go_radius, go_fill);
        if go_fx.press > 0.001 || go_fx.pulse > 0.001 {
            ui.painter().circle_filled(
                go_rect.center(),
                go_radius,
                theme::rgba_mix(palette.on_accent, (58.0 * go_fx.press + 30.0 * go_fx.pulse * go_fx.pulse) as u8),
            );
        }
        paint_browser_icon(
            ui.painter(),
            go_fx.icon_rect(go_rect.center(), 14.0),
            BrowserIcon::Search,
            palette.on_accent,
        );
        go_fx.paint_pulse(
            ui.painter(),
            Rect::from_center_size(go_rect.center(), Vec2::splat(30.0)),
            CornerRadius::same(15),
            palette,
        );
        let mut submit = go_response.clicked();
        let _ = go_response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Search");

        let input_rect = Rect::from_min_max(
            Pos2::new(engine_rect.right() + 4.0, bar_rect.top() + 10.0),
            Pos2::new(image_rect.left() - 6.0, bar_rect.bottom() - 10.0),
        );
        let hint = format!("Search with {engine_label} or enter address");
        let tab = &mut self.tabs[active_index];
        let edit = ui.put(
            input_rect,
            egui::TextEdit::singleline(&mut tab.home_query)
                .id(input_id)
                .font(FontId::proportional(14.0))
                .text_color(palette.text)
                .horizontal_align(Align::Min)
                .vertical_align(Align::Center)
                .hint_text(egui::RichText::new(hint).color(palette.faint))
                .desired_width(input_rect.width())
                .frame(false)
                .margin(egui::Margin::symmetric(0, 0)),
        );
        if self.engine_menu.is_none()
            && self.tab_menu.is_none()
            && (edit.has_focus() || edit.lost_focus())
            && ui.input(|input| input.key_pressed(egui::Key::Enter))
        {
            submit = true;
        }
        let navigate = submit.then(|| tab.home_query.clone());
        if self.is_private {
            let badge_font = FontId::proportional(12.5);
            let badge_text_w = ui
                .painter()
                .layout_no_wrap("Private window".to_owned(), badge_font.clone(), palette.blue)
                .size()
                .x;
            let badge_w = badge_text_w + 42.0;
            let badge_rect = Rect::from_center_size(
                Pos2::new(bar_rect.center().x, bar_rect.top() - 34.0),
                Vec2::new(badge_w, 28.0),
            );
            ui.painter().rect(
                badge_rect,
                CornerRadius::same(14),
                theme::rgba_mix(palette.blue, 28),
                Stroke::new(1.0_f32, theme::rgba_mix(palette.blue, 96)),
                StrokeKind::Inside,
            );
            paint_browser_icon(
                ui.painter(),
                Rect::from_center_size(
                    Pos2::new(badge_rect.left() + 17.0, badge_rect.center().y),
                    Vec2::splat(15.0),
                ),
                BrowserIcon::Shield,
                palette.blue,
            );
            ui.painter().text(
                Pos2::new(badge_rect.left() + 29.0, badge_rect.center().y),
                Align2::LEFT_CENTER,
                "Private window",
                badge_font,
                palette.blue,
            );
        } else if self.crash_restore_prompt.is_none()
            && has_restorable_tabs(&self.last_session_tabs)
        {
            let restorable_count = self
                .last_session_tabs
                .iter()
                .filter(|t| !t.url.is_empty() && t.url != "about:blank")
                .count();
            let label = if restorable_count == 1 {
                "Reopen last session (1 tab)".to_owned()
            } else {
                format!("Reopen last session ({restorable_count} tabs)")
            };
            let btn_rect = Rect::from_center_size(
                Pos2::new(bar_rect.center().x, bar_rect.bottom() + 34.0),
                Vec2::new(212.0, 32.0),
            );
            let resp = ui.interact(btn_rect, Id::new("crow_home_reopen_session"), Sense::click());
            let fx = theme::PressFx::new(ui.ctx(), &resp);
            let vis = fx.scaled_rect(btn_rect);
            ui.painter().rect(
                vis,
                CornerRadius::same(16),
                if resp.hovered() {
                    palette.active
                } else {
                    palette.card
                },
                Stroke::new(1.0_f32, palette.card_border),
                StrokeKind::Inside,
            );
            ui.painter().text(
                vis.center(),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(12.0),
                if resp.hovered() {
                    palette.text
                } else {
                    palette.muted
                },
            );
            if resp.clicked() && !self.settings_open {
                let tabs = self.last_session_tabs.clone();
                let folders = self.last_session_folders.clone();
                let active = self.last_session_active_tab;
                self.restore_saved_session(tabs, folders, active);
            }
            let _ = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
        (navigate, image_search)
    }

    fn choose_image_for_search(&self) {
        let client = self.active_tab().page.client.clone();
        self.runtime.spawn(async move {
            let Some(file) = rfd::AsyncFileDialog::new()
                .add_filter("Image files", &["png", "jpg", "jpeg", "webp", "gif", "bmp"])
                .pick_file()
                .await
            else {
                return;
            };
            let path = file.path().to_path_buf();
            if let Err(error) = upload_image_to_lens(client, path).await {
                eprintln!("Image search failed: {error:#}");
            }
        });
    }

    fn draw_page(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        palette: &Palette,
        interactive: bool,
        desired_viewport_size: Option<Vec2>,
    ) {
        let is_fullscreen = self.is_fullscreen;
        let scroll_tx = self.scroll_tx.clone();
        let resize_tx = self.resize_tx.clone();
        let monitor_logical_size = self.host.monitor_logical_size;
        let tab = self.active_tab_mut();
        let client = tab.page.client.clone();
        let target_id = tab.page.target_id.clone();
        let window_id = tab.page.window_id;
        let chrome_inset = tab.page.chrome_inset;
        let corner_radius = CornerRadius::same(if is_fullscreen {
            0
        } else {
            MAIN_PANEL_RADIUS as u8
        });
        let web_content_id = ui.id().with("web_content");
        let response = if let Some(texture) = &tab.texture {
            let (dest, uv) = page_texture_draw_bounds(rect, tab.texture_logical_size);
            ui.painter().rect_filled(
                rect,
                corner_radius,
                tab.page_edge_color.unwrap_or(palette.panel),
            );
            let image = egui::Image::new(texture)
                .uv(uv)
                .maintain_aspect_ratio(false)
                .fit_to_exact_size(dest.size())
                .corner_radius(corner_radius);
            ui.put(dest, image);
            ui.interact(
                rect,
                web_content_id,
                if interactive {
                    egui::Sense::click_and_drag()
                } else {
                    egui::Sense::hover()
                },
            )
        } else {
            ui.painter().rect(
                rect,
                corner_radius,
                palette.field,
                Stroke::new(1.0_f32, palette.field_border),
                StrokeKind::Inside,
            );
            let response = ui.interact(
                rect,
                web_content_id,
                if interactive {
                    egui::Sense::click_and_drag()
                } else {
                    egui::Sense::hover()
                },
            );
            egui::Spinner::new()
                .size(28.0)
                .color(palette.muted)
                .paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(28.0)));
            response
        };
        // Keep arrow keys, Tab, and Escape inside the page while it has focus.
        // Without this, egui's directional focus navigation walks focus from the
        // page to the address bar after a few arrow presses.
        if response.has_focus() {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    web_content_id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: true,
                    },
                );
            });
        }
        let size = rect.size();
        // Synchronize Chromium's window bounds and CSS viewport via the single
        // in-flight coalescing resize driver so dragging the window or toggling
        // the sidebar never queues a backlog of resizes.
        let ppp = ui.ctx().pixels_per_point().clamp(1.0, 4.0);
        let ppp_milli = (ppp * 1000.0).round() as u32;
        let zoom = clamp_zoom(tab.zoom);
        let zoom_milli = (zoom * 1000.0).round() as u32;
        let effective_zoom = if let Some(target_size) = desired_viewport_size {
            let effective = effective_page_zoom(target_size.x, zoom);
            tab.effective_zoom = effective;
            effective
        } else {
            tab.effective_zoom
        };
        let effective_zoom_milli = (effective_zoom.max(0.1) * 1000.0).round() as u32;
        let effective_zoom_f64 = effective_zoom_milli as f64 / 1000.0;
        if let Some(target_size) = desired_viewport_size {
            let px = [
                target_size.x.max(1.0).round() as u32,
                target_size.y.max(1.0).round() as u32,
                ppp_milli,
                zoom_milli,
            ];
            if px != tab.last_viewport {
                tab.last_viewport = px;
                let panel_w = px[0].min(3840);
                let panel_h = px[1].min(2400);
                let dsf = ppp_milli as f64 / 1000.0;
                let css_w = ((panel_w as f64) / effective_zoom_f64).round().clamp(160.0, 3840.0) as u32;
                let css_h = ((panel_h as f64) / effective_zoom_f64).round().clamp(120.0, 2400.0) as u32;
                let eff_dsf = (dsf * effective_zoom_f64).clamp(0.5, 6.0);
                // Report the real desktop monitor size (not the narrow panel width) so
                // websites never mistake Crow for a mobile/small-screen device.
                let (screen_w, screen_h) = monitor_logical_size
                    .or_else(|| {
                        ui.ctx()
                            .input(|input| input.viewport().monitor_size)
                            .map(|m| (m.x.round() as u32, m.y.round() as u32))
                    })
                    .unwrap_or_else(|| (panel_w.max(1280), panel_h.max(720)));
                let _ = resize_tx.send(Some(ViewportResizeTarget {
                    client: client.clone(),
                    target_id: target_id.clone(),
                    window_id,
                    chrome_inset,
                    panel_w,
                    panel_h,
                    css_w,
                    css_h,
                    eff_dsf,
                    screen_w: screen_w.max(css_w),
                    screen_h: screen_h.max(css_h),
                    panel_size: target_size,
                    effective_zoom,
                    ctx: ui.ctx().clone(),
                }));
            }
        }
        let capture_target: Option<(String, Option<Vec2>)> =
            if !tab.is_home && !tab.initial_frame_requested && tab.texture.is_none() {
                tab.initial_frame_requested = true;
                Some((target_id.clone(), None))
            } else {
                None
            };
        if !interactive {
            let _ = scroll_tx.send(ScrollCommand::Cancel);
            if let Some((capture_id, logical_override)) = capture_target {
                self.request_page_frame(ui.ctx(), capture_id, client, logical_override);
            }
            return;
        }
        let input_scale = 1000.0 / effective_zoom_milli as f64;
        let events = ui.input(|input| input.events.clone());
        let to_page = |pos: Pos2| -> (f64, f64) {
            (
                (pos.x - rect.left()).clamp(0.0, size.x) as f64 * input_scale,
                (pos.y - rect.top()).clamp(0.0, size.y) as f64 * input_scale,
            )
        };
        for event in &events {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                } if rect.contains(*pos) => {
                    let (x, y) = to_page(*pos);
                    client.send(
                        "Input.dispatchMouseEvent",
                        serde_json::json!({
                            "type": "mouseMoved",
                            "x": x,
                            "y": y,
                            "button": "none",
                            "buttons": 0
                        }),
                    );
                    client.send(
                        "Input.dispatchMouseEvent",
                        serde_json::json!({
                            "type": "mousePressed",
                            "x": x,
                            "y": y,
                            "button": "left",
                            "buttons": 1,
                            "clickCount": 1
                        }),
                    );
                    if !response.has_focus() {
                        response.request_focus();
                    }
                    tab.mouse_down_on_page = true;
                    tab.pointer_inside_page = true;
                    let _ = scroll_tx.send(ScrollCommand::Cancel);
                }
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                } if tab.mouse_down_on_page => {
                    let (x, y) = to_page(*pos);
                    client.send(
                        "Input.dispatchMouseEvent",
                        serde_json::json!({
                            "type": "mouseReleased",
                            "x": x,
                            "y": y,
                            "button": "left",
                            "buttons": 0,
                            "clickCount": 1
                        }),
                    );
                    tab.mouse_down_on_page = false;
                }
                _ => {}
            }
        }
        if !ui.input(|input| input.pointer.primary_down()) {
            tab.mouse_down_on_page = false;
        }
        let pointer_pos = ui.input(|input| input.pointer.latest_pos());
        let pointer_inside = pointer_pos.is_some_and(|pos| rect.contains(pos));
        if let Some(pos) = pointer_pos.filter(|_| pointer_inside || tab.mouse_down_on_page) {
            let (x, y) = to_page(pos);
            let pointer_moved = ui.input(|input| input.pointer.delta() != egui::Vec2::ZERO);
            let left_down = tab.mouse_down_on_page && ui.input(|input| input.pointer.primary_down());
            let quantized = ((x * 2.0).round() as i32, (y * 2.0).round() as i32, left_down);
            if (pointer_moved || left_down) && tab.last_mouse_sent != Some(quantized) {
                tab.last_mouse_sent = Some(quantized);
                client.send(
                    "Input.dispatchMouseEvent",
                    serde_json::json!({
                        "type": "mouseMoved",
                        "x": x,
                        "y": y,
                        "button": if left_down { "left" } else { "none" },
                        "buttons": if left_down { 1 } else { 0 }
                    }),
                );
            }
            tab.pointer_inside_page = pointer_inside;
            if pointer_inside {
                let mut zoom_scroll_y = 0.0_f32;
                let mut immediate_scroll = Vec2::ZERO;
                let mut discrete_scroll = Vec2::ZERO;
                for event in &events {
                    if let egui::Event::MouseWheel {
                        unit,
                        delta,
                        modifiers,
                    } = event
                    {
                        match classify_wheel_event(
                            *unit,
                            *delta,
                            *modifiers,
                            size.y,
                            input_scale as f32,
                        ) {
                            WheelAction::Zoom(dy) => zoom_scroll_y += dy,
                            WheelAction::Immediate(px) => immediate_scroll += px,
                            WheelAction::Smooth(px) => discrete_scroll += px,
                        }
                    }
                }
                if zoom_scroll_y.abs() > 0.0 {
                    let _ = scroll_tx.send(ScrollCommand::Cancel);
                    let dir = if zoom_scroll_y > 0.0 { 1 } else { -1 };
                    let next = step_zoom(tab.zoom, dir);
                    tab.zoom = next;
                    let url_now = tab.address.clone();
                    if let Some(key) = site_key_from_url(&url_now) {
                        if (next - 1.0).abs() < 0.005 {
                            self.site_zooms.remove(&key);
                        } else {
                            self.site_zooms.insert(key, next);
                        }
                        self.state_dirty = true;
                    }
                    let pct = (next * 100.0).round() as u32;
                    self.show_toast_for(format!("Zoom {pct}%"), Duration::from_millis(1200));
                    return;
                }
                if immediate_scroll != Vec2::ZERO {
                    let _ = scroll_tx.send(ScrollCommand::Cancel);
                    dispatch_wheel_slice(&client, (x, y), immediate_scroll);
                }
                if discrete_scroll != Vec2::ZERO {
                    let _ = scroll_tx.send(ScrollCommand::Impulse {
                        client: client.clone(),
                        target_id: target_id.clone(),
                        delta: discrete_scroll,
                        anchor: (x, y),
                    });
                }
            }
        } else if tab.pointer_inside_page {
            client.send(
                "Input.dispatchMouseEvent",
                serde_json::json!({
                    "type": "mouseMoved",
                    "x": (size.x + 1.0) as f64 * input_scale,
                    "y": (size.y + 1.0) as f64 * input_scale,
                    "button": "none",
                    "buttons": 0
                }),
            );
            tab.pointer_inside_page = false;
        }
        if response.has_focus() {
            for event in events {
                match event {
                    egui::Event::Text(text) => {
                        client.send("Input.insertText", serde_json::json!({"text":text}));
                    }
                    egui::Event::Key {
                        key,
                        pressed: true,
                        repeat,
                        modifiers,
                        ..
                    } => {
                        if modifiers.command && key == egui::Key::Tab {
                            continue;
                        }
                        if let Some((key_name, code)) = cdp_key(key) {
                            let mut key_down = serde_json::json!({
                                "type":"keyDown",
                                "key":key_name,
                                "code":code,
                                "windowsVirtualKeyCode":virtual_key(key),
                                "modifiers":modifier_mask(modifiers)
                            });
                            if repeat {
                                key_down["autoRepeat"] = serde_json::json!(true);
                            }
                            client.send("Input.dispatchKeyEvent", key_down);
                            client.send(
                                "Input.dispatchKeyEvent",
                                serde_json::json!({
                                    "type":"keyUp",
                                    "key":key_name,
                                    "code":code,
                                    "windowsVirtualKeyCode":virtual_key(key),
                                    "modifiers":modifier_mask(modifiers)
                                }),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some((capture_id, logical_override)) = capture_target {
            self.request_page_frame(ui.ctx(), capture_id, client, logical_override);
        }
    }

    fn update_active_tab(&mut self, ctx: &egui::Context) {
        let address_focused =
            ctx.memory(|memory| memory.has_focus(egui::Id::new(("crow_address", self.active_tab))));
        let active_target_id = self.active_tab().page.target_id.clone();
        let mut latest_frame = None;
        while let Ok((target_id, image, logical)) = self.decoded_frame_rx.try_recv() {
            if target_id == active_target_id {
                latest_frame = Some((image, logical));
            }
        }
        if let Some((image, logical)) = latest_frame {
            let edge_color = sample_page_edge_color(&image);
            let contrast_grid = PageContrastGrid::from_image(&image);
            let latest_logical_slot = self.latest_frame_logical.clone();
            let tab = self.active_tab_mut();
            let zoom = tab.effective_zoom;
            let scaled_logical = logical.map(|s| s * zoom);
            tab.texture_logical_size = scaled_logical;
            if let Some(color) = edge_color {
                tab.page_edge_color = Some(color);
            }
            tab.contrast_grid = contrast_grid;
            if let Some(sz) = scaled_logical
                && let Ok(mut slot) = latest_logical_slot.lock()
            {
                *slot = Some((tab.page.target_id.clone(), sz));
            }
            if let Some(texture) = &mut tab.texture {
                texture.set(image, egui::TextureOptions::LINEAR);
            } else {
                tab.texture = Some(ctx.load_texture(
                    format!("chromium_page_{}", tab.page.target_id),
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        }

        // Observe URL, title, and load completions across ALL tabs so history & cookies stay accurate.
        let mut history_events: Vec<(u64, String, String)> = Vec::new();
        let mut cookie_captures: Vec<(u64, BrowserClient, Vec<String>)> = Vec::new();
        let mut favicon_requests: Vec<(BrowserClient, String)> = Vec::new();
        for (idx, tab) in self.tabs.iter_mut().enumerate() {
            let Some(snapshot) = tab
                .page
                .snapshot
                .try_read()
                .ok()
                .map(|state| state.clone())
            else {
                continue;
            };
            let url_changed = snapshot.url != tab.observed_url;
            let title_changed = snapshot.title != tab.observed_title;
            let finished_loading = tab.observed_loading && !snapshot.loading;
            tab.observed_loading = snapshot.loading;

            if url_changed {
                tab.observed_url = snapshot.url.clone();
                if snapshot.url != "about:blank" {
                    tab.address = snapshot.url.clone();
                    if !(idx == self.active_tab
                        && address_focused
                        && self.settings.sidebar_visible)
                    {
                        tab.address_input = compact_address(&snapshot.url);
                    }
                    tab.is_home = false;
                    tab.zoom = site_key_from_url(&snapshot.url)
                        .and_then(|key| self.site_zooms.get(&key).copied())
                        .map(clamp_zoom)
                        .unwrap_or(1.0);
                    let site_muted = site_key_from_url(&snapshot.url)
                        .is_some_and(|key| self.muted_sites.contains(&key));
                    let desired_muted = tab.user_muted || site_muted;
                    if snapshot.muted != desired_muted {
                        tab.page.client.set_tab_muted(desired_muted);
                    }
                    tab.record_visited_url(&snapshot.url);
                    history_events.push((tab.tab_id, snapshot.url.clone(), snapshot.title.clone()));
                } else {
                    tab.address.clear();
                    tab.address_input.clear();
                    tab.is_home = true;
                    tab.zoom = 1.0;
                }
                self.state_dirty = true;
            }

            if title_changed {
                tab.observed_title = snapshot.title.clone();
                if snapshot.url != "about:blank" && !snapshot.title.is_empty() {
                    history_events.push((tab.tab_id, snapshot.url.clone(), snapshot.title.clone()));
                }
                self.state_dirty = true;
            }

            if finished_loading && !tab.visited_urls.is_empty() {
                cookie_captures.push((
                    tab.tab_id,
                    tab.page.client.clone(),
                    tab.visited_urls.clone(),
                ));
            }
            if (finished_loading || url_changed)
                && (snapshot.url.starts_with("http://") || snapshot.url.starts_with("https://"))
                && let Some(host) = site_key_from_url(&snapshot.url)
                && !self.favicons.contains_key(&host)
                && !self.favicons_in_flight.contains(&host)
            {
                favicon_requests.push((tab.page.client.clone(), snapshot.url.clone()));
            }
        }
        for (tab_id, url, title) in history_events {
            self.record_history_visit(tab_id, &url, &title);
        }
        for (tab_id, client, urls) in cookie_captures {
            self.capture_tab_cookies(tab_id, client, urls);
        }
        for (client, url) in favicon_requests {
            self.request_favicon_for_tab(client, &url);
        }

    }
}

impl eframe::App for CrowBrowser {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive_tab_messages();
        self.finish_tab_closes();
        self.receive_download_events();
        self.receive_save_as_results();
        self.receive_permission_events();
        self.receive_find_results();
        self.receive_suggestion_results();
        self.receive_print_toasts();
        self.receive_update_status();
        self.receive_favicons(ctx);
        self.handle_shortcuts(ctx);
        if self.is_fullscreen
            && !self.settings_open
            && !self.find_bar.open
            && self.engine_menu.is_none()
            && self.tab_menu.is_none()
            && ctx.input(|i| i.key_pressed(egui::Key::Escape))
        {
            self.set_fullscreen(ctx, false);
        }
        let focused = ctx.input(|input| input.focused);
        self.sync_screencast(ctx);
        self.update_active_tab(ctx);
        self.sync_active_page();
        self.sync_selected_engine();
        self.flush_dirty_storage(false);

        let palette = theme::palette_for(self.settings.theme_mode);
        if self.applied_theme != Some(self.settings.theme_mode) {
            palette.apply(ctx);
            self.applied_theme = Some(self.settings.theme_mode);
        }

        let sidebar_progress = if self.is_fullscreen {
            0.0
        } else {
            ctx.animate_bool_with_time_and_easing(
                Id::new("crow_sidebar_animation"),
                self.settings.sidebar_visible,
                SIDEBAR_ANIMATION_SECONDS,
                egui::emath::easing::cubic_out,
            )
        };
        self.sync_multiwindow(ctx, sidebar_progress);
        if self.close_window_requested {
            self.close_window_requested = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.request_window_focus {
            self.request_window_focus = false;
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if !self.is_fullscreen {
            self.paint_window_glass(ctx, &palette);
        }
        self.draw_main(ctx, &palette, sidebar_progress);

        ctx.request_repaint_after(
            if self.tab_close_hold.is_some()
                || self.tab_drag.is_some()
                || self.external_drop_hover
                || self.handoff_in_flight.is_some()
                || self.detaching_tab_id.is_some()
                || self.adopt_in_flight > 0
            {
                Duration::from_millis(16)
            } else if focused {
                Duration::from_millis(120)
            } else {
                Duration::from_secs(2)
            },
        );
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.mark_clean_exit = true;
        self.flush_dirty_storage(true);
        self.host.sweep_staging_downloads();
        self.cleanup_multiwindow();
        if let Some(gl) = gl {
            backdrop_blur::destroy_blur(&self.backdrop_blur, gl);
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 0.0]
    }
}

/// Loads an embedded image, shrinks it to `size` with a high-quality filter and
/// keeps mipmaps so detailed logos stay crisp at small draw sizes.
fn load_window_icon() -> Option<egui::IconData> {
    let image = image::load_from_memory(include_bytes!("../assets/crow-icon.png")).ok()?;
    let rgba = image.to_rgba8();
    let resized = image::imageops::resize(&rgba, 256, 256, image::imageops::FilterType::Lanczos3);
    Some(egui::IconData {
        rgba: resized.into_raw(),
        width: 256,
        height: 256,
    })
}

fn load_icon_texture(
    ctx: &egui::Context,
    name: &str,
    bytes: &[u8],
    size: u32,
) -> Option<egui::TextureHandle> {
    let image = image::load_from_memory(bytes).ok()?;
    let rgba = image.to_rgba8();
    let resized = image::imageops::resize(&rgba, size, size, image::imageops::FilterType::Lanczos3);
    let color = egui::ColorImage::from_rgba_unmultiplied(
        [size as usize, size as usize],
        resized.as_raw(),
    );
    Some(ctx.load_texture(
        name,
        color,
        egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
    ))
}

fn lerp_alpha(a: u8, b: u8, t: f32) -> u8 {
    (a as f32 + (b as f32 - a as f32) * t.clamp(0.0, 1.0)).round() as u8
}

fn fade_color(color: Color32, alpha: f32) -> Color32 {
    let alpha = alpha.clamp(0.0, 1.0);
    Color32::from_rgba_unmultiplied(
        color.r(),
        color.g(),
        color.b(),
        (color.a() as f32 * alpha).round() as u8,
    )
}

/// Draws a smooth clockwise circular progress arc starting at 12 o'clock.
fn paint_arc_ring(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    progress: f32,
    stroke: Stroke,
) {
    let progress = progress.clamp(0.0, 1.0);
    if progress <= 0.001 {
        return;
    }
    let steps = ((progress * 48.0).ceil() as usize).max(2);
    let start = -std::f32::consts::FRAC_PI_2;
    let sweep = std::f32::consts::TAU * progress;
    let points: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let a = start + sweep * (i as f32 / steps as f32);
            Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())
        })
        .collect();
    painter.add(egui::Shape::line(points, stroke));
}

/// Clean frosted footer button: a flat translucent body, hairline rim, and a smooth hover wash.
fn paint_settings_pill(painter: &egui::Painter, rect: Rect, hover: f32, palette: &Palette) {
    let radius = CornerRadius::same((rect.height() * 0.5).round() as u8);
    let hover = hover.clamp(0.0, 1.0);
    // Soft contact shadow lifts the pill slightly off the glass without a heavy bevel.
    painter.rect_filled(
        Rect::from_min_max(
            Pos2::new(rect.left(), rect.top() + 2.0),
            Pos2::new(rect.right(), rect.bottom() + 4.0),
        ),
        radius,
        Color32::from_rgba_unmultiplied(0, 0, 0, if palette.is_light { 16 } else { 34 }),
    );
    let (rgb, base_fill, hover_fill, base_border, hover_border) = if palette.is_light {
        (0_u8, 10_u8, 24_u8, 28_u8, 84_u8)
    } else {
        (255_u8, 20_u8, 40_u8, 46_u8, 116_u8)
    };
    painter.rect_filled(
        rect,
        radius,
        Color32::from_rgba_unmultiplied(
            rgb,
            rgb,
            rgb,
            lerp_alpha(base_fill, hover_fill, hover),
        ),
    );
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(
                rgb,
                rgb,
                rgb,
                lerp_alpha(base_border, hover_border, hover),
            ),
        ),
        StrokeKind::Inside,
    );
}

fn paint_chevron_vertical(
    painter: &egui::Painter,
    center: Pos2,
    size: f32,
    up: bool,
    color: Color32,
) {
    let dir = if up { -1.0 } else { 1.0 };
    let pts = [
        Pos2::new(center.x - size, center.y - dir * size * 0.45),
        Pos2::new(center.x, center.y + dir * size * 0.55),
        Pos2::new(center.x + size, center.y - dir * size * 0.45),
    ];
    paint_round_polyline(painter, &pts, Stroke::new(1.3_f32, color), color);
}

fn format_find_count(query: &str, counts: FindMatchCount) -> String {
    if query.is_empty() {
        String::new()
    } else if counts.total == 0 {
        "0 / 0".to_owned()
    } else {
        format!("{} / {}", counts.active, counts.total)
    }
}

fn toggle_maximized(ctx: &egui::Context) {
    let maximized = ctx
        .input(|input| input.viewport().maximized)
        .unwrap_or(false);
    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
}

#[allow(clippy::too_many_arguments)]
fn engine_button(
    ui: &mut egui::Ui,
    rect: Rect,
    id: Id,
    choice: &EngineChoice,
    builtin_fallback: SearchEngine,
    logo: Option<egui::TextureId>,
    label: &str,
    palette: &Palette,
) -> egui::Response {
    let response = ui.interact(rect, id, Sense::click());
    let hovered = response.hovered();
    let pressed = response.is_pointer_button_down_on();
    let fx = theme::PressFx::new(ui.ctx(), &response);
    if hovered || pressed {
        ui.painter().rect_filled(
            fx.scaled_rect(rect),
            CornerRadius::same(9),
            if pressed {
                theme::mix(palette.hover, palette.text, 0.12)
            } else {
                palette.hover
            },
        );
    }
    fx.paint_fill(ui.painter(), rect, CornerRadius::same(9), palette);
    if matches!(choice, EngineChoice::Custom(_)) {
        let initial = label
            .chars()
            .next()
            .map(|c| c.to_ascii_uppercase().to_string())
            .unwrap_or_else(|| "?".into());
        ui.painter()
            .circle_filled(rect.center(), 9.0 * fx.scale(), palette.active);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            initial,
            FontId::proportional(11.0 * fx.scale()),
            palette.text,
        );
    } else {
        paint_engine_icon(
            ui.painter(),
            fx.icon_rect(rect.center(), 18.0),
            builtin_fallback,
            logo,
        );
    }
    fx.paint_pulse(ui.painter(), rect, CornerRadius::same(9), palette);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub(crate) fn paint_engine_icon(
    painter: &egui::Painter,
    rect: Rect,
    engine: SearchEngine,
    logo: Option<egui::TextureId>,
) {
    if let Some(texture) = logo {
        painter.image(
            texture,
            rect,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
        return;
    }
    let center = rect.center();
    let extent = rect.width().min(rect.height());
    let u = extent / 20.0;
    match engine {
        SearchEngine::Google => {
            let radius = extent * 0.335;
            let width = extent * 0.19;
            let arc = |from_deg: f32, to_deg: f32| {
                let mut points = Vec::new();
                let steps = 16;
                for i in 0..=steps {
                    let t =
                        (from_deg + (to_deg - from_deg) * i as f32 / steps as f32).to_radians();
                    points.push(Pos2::new(
                        center.x + radius * t.cos(),
                        center.y + radius * t.sin(),
                    ));
                }
                points
            };
            for (from, to, color) in [
                (-45.0, 45.0, Color32::from_rgb(0x42, 0x85, 0xF4)),
                (45.0, 135.0, Color32::from_rgb(0x34, 0xA8, 0x53)),
                (135.0, 215.0, Color32::from_rgb(0xFB, 0xBC, 0x05)),
                (215.0, 315.0, Color32::from_rgb(0xEA, 0x43, 0x35)),
            ] {
                painter.add(egui::Shape::line(
                    arc(from, to),
                    Stroke::new(width, color),
                ));
            }
            let bar = Rect::from_min_max(
                Pos2::new(center.x, center.y - width * 0.45),
                Pos2::new(center.x + radius + width * 0.5, center.y + width * 0.5),
            );
            painter.rect_filled(
                bar,
                CornerRadius::ZERO,
                Color32::from_rgb(0x42, 0x85, 0xF4),
            );
        }
        SearchEngine::DuckDuckGo => {
            painter.circle_filled(center, 9.6 * u, Color32::from_rgb(0xDE, 0x58, 0x33));
            let white = Color32::from_rgb(0xFF, 0xFF, 0xFF);
            painter.circle_filled(
                Pos2::new(center.x - 1.0 * u, center.y - 1.2 * u),
                4.1 * u,
                white,
            );
            painter.circle_filled(
                Pos2::new(center.x + 0.5 * u, center.y + 1.9 * u),
                4.3 * u,
                white,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![
                    Pos2::new(center.x + 2.5 * u, center.y - 2.8 * u),
                    Pos2::new(center.x + 6.7 * u, center.y - 1.4 * u),
                    Pos2::new(center.x + 2.5 * u, center.y - 0.1 * u),
                ],
                Color32::from_rgb(0xF4, 0xA3, 0x2A),
                Stroke::NONE,
            ));
            painter.circle_filled(
                Pos2::new(center.x + 0.7 * u, center.y - 2.0 * u),
                0.95 * u,
                Color32::from_rgb(0x24, 0x1C, 0x18),
            );
        }
        SearchEngine::Bing => {
            let blue = Color32::from_rgb(0x25, 0x82, 0xF2);
            paint_round_polyline(
                painter,
                &[
                    Pos2::new(center.x - 4.3 * u, center.y - 6.6 * u),
                    Pos2::new(center.x - 4.3 * u, center.y + 4.4 * u),
                ],
                Stroke::new(3.3 * u, blue),
                blue,
            );
            painter.circle_stroke(
                Pos2::new(center.x + 0.7 * u, center.y + 2.2 * u),
                4.4 * u,
                Stroke::new(3.0 * u, blue),
            );
        }
        SearchEngine::Brave => {
            let orange = Color32::from_rgb(0xFB, 0x54, 0x2B);
            painter.circle_filled(center, 9.4 * u, orange);
            let white = Color32::WHITE;
            paint_round_polyline(
                painter,
                &[
                    Pos2::new(center.x - 4.0 * u, center.y - 5.6 * u),
                    Pos2::new(center.x - 4.0 * u, center.y + 5.2 * u),
                ],
                Stroke::new(3.0 * u, white),
                white,
            );
            painter.circle_stroke(
                Pos2::new(center.x + 0.6 * u, center.y + 1.8 * u),
                3.8 * u,
                Stroke::new(2.8 * u, white),
            );
        }
    }
}

fn paint_round_polyline(
    painter: &egui::Painter,
    points: &[Pos2],
    stroke: Stroke,
    color: Color32,
) {
    if points.len() < 2 {
        return;
    }
    painter.add(egui::Shape::line(points.to_vec(), stroke));
    let radius = (stroke.width * 0.5).max(0.5);
    for point in points {
        painter.circle_filled(*point, radius, color);
    }
}

fn aggregate_download_progress(downloads: &[DownloadRecord]) -> Option<f32> {
    let mut active = 0_usize;
    let mut received = 0_u64;
    let mut total = 0_u64;
    for item in downloads {
        if item.state == DownloadState::InProgress {
            active += 1;
            received = received.saturating_add(item.received_bytes);
            total = total.saturating_add(item.total_bytes);
        }
    }
    if active == 0 {
        None
    } else if total > 0 {
        Some((received as f32 / total as f32).clamp(0.0, 1.0))
    } else {
        Some(0.25)
    }
}

fn sanitize_pdf_filename(title: &str, url: &str) -> String {
    let raw = if !title.trim().is_empty() {
        title.trim().to_owned()
    } else {
        let host = compact_address(url);
        if host.is_empty() {
            "page".to_owned()
        } else {
            host
        }
    };
    let mut cleaned: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '-',
            c if c.is_control() => ' ',
            other => other,
        })
        .collect();
    cleaned = cleaned.trim().trim_matches('.').to_owned();
    if cleaned.is_empty() {
        cleaned = "page".to_owned();
    }
    if cleaned.chars().count() > 80 {
        cleaned = cleaned.chars().take(80).collect();
    }
    if cleaned.to_ascii_lowercase().ends_with(".pdf") {
        cleaned
    } else {
        format!("{cleaned}.pdf")
    }
}

fn containing_folder_path(file_path: &str, fallback_dir: &str) -> String {
    std::path::Path::new(file_path)
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| fallback_dir.to_owned())
}

fn open_local_path(path: &str) {
    #[cfg(target_os = "linux")]
    let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    #[cfg(target_os = "macos")]
    let _ = std::process::Command::new("open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let _ = std::process::Command::new("cmd")
        .args(["/C", "start", "", path])
        .spawn();
}

async fn upload_image_to_lens(client: BrowserClient, path: PathBuf) -> Result<()> {
    client.request("DOM.enable", serde_json::json!({})).await?;
    client
        .request(
            "Page.navigate",
            serde_json::json!({ "url": "https://lens.google.com/upload" }),
        )
        .await?;

    for _ in 0..80 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let document = client
            .request(
                "DOM.getDocument",
                serde_json::json!({ "depth": -1, "pierce": true }),
            )
            .await?;
        let Some(root_id) = document
            .get("root")
            .and_then(|root| root.get("nodeId"))
            .and_then(serde_json::Value::as_i64)
        else {
            continue;
        };
        let input = client
            .request(
                "DOM.querySelector",
                serde_json::json!({ "nodeId": root_id, "selector": "input[type=file]" }),
            )
            .await?;
        let Some(node_id) = input
            .get("nodeId")
            .and_then(serde_json::Value::as_i64)
            .filter(|node_id| *node_id > 0)
        else {
            continue;
        };
        client
            .request(
                "DOM.setFileInputFiles",
                serde_json::json!({
                    "nodeId": node_id,
                    "files": [path.to_string_lossy()]
                }),
            )
            .await?;
        client
            .request(
                "Runtime.evaluate",
                serde_json::json!({
                    "expression": "document.querySelector('input[type=file]')?.dispatchEvent(new Event('change', {bubbles:true}))",
                    "userGesture": true
                }),
            )
            .await?;
        return Ok(());
    }
    anyhow::bail!("Google Lens did not expose an image upload control")
}

fn paint_browser_icon(painter: &egui::Painter, rect: Rect, icon: BrowserIcon, color: Color32) {
    let center = rect.center();
    let extent = rect.width().min(rect.height());
    let u = extent / 20.0;
    let p = |x: f32, y: f32| Pos2::new(center.x + x * u, center.y + y * u);
    let stroke = Stroke::new((extent * 0.055).clamp(0.85, 1.15), color);
    let thin = Stroke::new((extent * 0.045).clamp(0.75, 0.95), color);
    match icon {
        BrowserIcon::Back | BrowserIcon::Forward | BrowserIcon::ChevronLeft => {
            let dir = if matches!(icon, BrowserIcon::Back | BrowserIcon::ChevronLeft) {
                -1.0
            } else {
                1.0
            };
            paint_round_polyline(
                painter,
                &[
                    p(-dir * 3.2, -5.4),
                    p(dir * 3.9, 0.0),
                    p(-dir * 3.2, 5.4),
                ],
                stroke,
                color,
            );
        }
        BrowserIcon::Reload => {
            // Standard Material refresh glyph on a 24x24 grid: a 300-degree
            // ring open at the top-right with a square arrowhead.
            let s = extent / 24.0;
            let q = |x: f32, y: f32| {
                Pos2::new(center.x + (x - 12.0) * s, center.y + (y - 12.0) * s)
            };
            let radius = 7.0_f32;
            let start = -44.0_f32.to_radians();
            let sweep = 300.0_f32.to_radians();
            let segments = 48;
            let mut points = Vec::with_capacity(segments + 1);
            for i in 0..=segments {
                let t = start - sweep * i as f32 / segments as f32;
                points.push(q(12.0 + radius * t.cos(), 12.0 + radius * t.sin()));
            }
            painter.add(egui::Shape::line(points, Stroke::new(2.0 * s, color)));
            painter.add(egui::Shape::convex_polygon(
                vec![q(13.0, 11.0), q(20.0, 11.0), q(20.0, 4.0)],
                color,
                Stroke::NONE,
            ));
        }
        BrowserIcon::Sidebar => {
            let frame = Rect::from_min_max(p(-7.0, -5.8), p(7.0, 5.8));
            let radius = CornerRadius::same((2.6 * u).round().clamp(2.0, 5.0) as u8);
            painter.rect_stroke(frame, radius, stroke, StrokeKind::Inside);
            let divider_x = 2.3;
            painter.line_segment([p(divider_x, -4.4), p(divider_x, 4.4)], thin);
            let side = Rect::from_min_max(p(divider_x, -5.1), p(6.3, 5.1));
            let side_fill = Color32::from_rgba_unmultiplied(
                color.r(),
                color.g(),
                color.b(),
                (color.a() as f32 * 0.14) as u8,
            );
            painter.rect_filled(
                side,
                CornerRadius::same(((3.6 * u) * 0.6).round().clamp(1.0, 4.0) as u8),
                side_fill,
            );
        }
        BrowserIcon::Plus => {
            painter.line_segment([p(0.0, -4.6), p(0.0, 4.6)], stroke);
            painter.line_segment([p(-4.6, 0.0), p(4.6, 0.0)], stroke);
        }
        BrowserIcon::Close => {
            painter.line_segment([p(-4.4, -4.4), p(4.4, 4.4)], stroke);
            painter.line_segment([p(4.4, -4.4), p(-4.4, 4.4)], stroke);
        }
        BrowserIcon::Tab => {
            painter.circle_stroke(center, 5.8 * u, stroke);
            painter.line_segment([p(-5.8, 0.0), p(5.8, 0.0)], thin);
            let mut meridian = Vec::new();
            for i in 0..=24 {
                let t = std::f32::consts::TAU * i as f32 / 24.0;
                meridian.push(p(2.5 * t.sin(), -5.8 * t.cos()));
            }
            painter.add(egui::Shape::closed_line(meridian, thin));
        }
        BrowserIcon::Search => {
            painter.circle_stroke(p(-1.4, -1.4), 4.9 * u, stroke);
            painter.line_segment([p(2.1, 2.1), p(6.2, 6.2)], stroke);
        }
        BrowserIcon::Image => {
            let frame = Rect::from_min_max(p(-7.2, -5.8), p(7.2, 5.8));
            painter.rect_stroke(
                frame,
                CornerRadius::same((2.6 * u).round().clamp(2.0, 5.0) as u8),
                stroke,
                StrokeKind::Inside,
            );
            painter.circle_filled(p(3.3, -2.7), 1.2 * u, color);
            let mountain = vec![
                p(-4.9, 3.6),
                p(-1.5, 0.4),
                p(0.9, 2.6),
                p(3.0, 1.0),
                p(5.5, 3.4),
            ];
            painter.add(egui::Shape::line(mountain, thin));
        }
        BrowserIcon::Settings => {
            painter.circle_stroke(center, 2.1 * u, thin);
            painter.circle_stroke(center, 4.4 * u, thin);
            for i in 0..8 {
                let t = std::f32::consts::TAU * i as f32 / 8.0;
                let dir = Vec2::new(t.cos(), t.sin());
                painter.line_segment(
                    [
                        Pos2::new(center.x, center.y) + dir * 4.4 * u,
                        Pos2::new(center.x, center.y) + dir * 6.3 * u,
                    ],
                    thin,
                );
            }
        }
        BrowserIcon::Audio | BrowserIcon::AudioMuted => {
            let body = Rect::from_min_max(p(-7.0, -2.3), p(-3.7, 2.3));
            painter.rect_filled(
                body,
                CornerRadius::same((1.0 * u).round().max(1.0) as u8),
                color,
            );
            painter.add(egui::Shape::convex_polygon(
                vec![p(-3.9, -2.3), p(-0.4, -5.4), p(-0.4, 5.4), p(-3.9, 2.3)],
                color,
                Stroke::NONE,
            ));
            if matches!(icon, BrowserIcon::AudioMuted) {
                let slash = Stroke::new((extent * 0.075).clamp(1.0, 1.4), color);
                painter.line_segment([p(2.4, -2.6), p(6.4, 2.6)], slash);
                painter.line_segment([p(6.4, -2.6), p(2.4, 2.6)], slash);
            } else {
                for radius in [3.4_f32, 6.2_f32] {
                    let mut wave = Vec::new();
                    for step in 0..=10 {
                        let angle = (-48.0 + 96.0 * step as f32 / 10.0).to_radians();
                        wave.push(p(
                            1.1 + radius * angle.cos(),
                            radius * angle.sin(),
                        ));
                    }
                    paint_round_polyline(painter, &wave, thin, color);
                }
            }
        }
        BrowserIcon::Downloads => {
            painter.line_segment([p(0.0, -6.0), p(0.0, 2.2)], stroke);
            paint_round_polyline(
                painter,
                &[p(-3.6, -1.0), p(0.0, 2.6), p(3.6, -1.0)],
                stroke,
                color,
            );
            paint_round_polyline(
                painter,
                &[p(-5.6, 3.6), p(-5.6, 5.8), p(5.6, 5.8), p(5.6, 3.6)],
                stroke,
                color,
            );
        }
        BrowserIcon::Pin => {
            // Diagonal thumbtack pin icon.
            let head = vec![p(-1.5, -5.8), p(5.8, 1.5), p(3.8, 3.5), p(-3.5, -3.8)];
            painter.add(egui::Shape::closed_line(head, stroke));
            painter.line_segment([p(0.4, -0.4), p(-5.6, 5.6)], stroke);
        }
        BrowserIcon::Shield => {
            let shield = vec![
                p(0.0, -6.4),
                p(5.4, -4.1),
                p(4.7, 1.8),
                p(0.0, 6.4),
                p(-4.7, 1.8),
                p(-5.4, -4.1),
            ];
            painter.add(egui::Shape::closed_line(shield, stroke));
        }
    }
}

pub(crate) fn compact_address(address: &str) -> String {
    if address.is_empty() || address == "about:blank" {
        return String::new();
    }
    let Ok(url) = url::Url::parse(address) else {
        return address.to_owned();
    };
    let Some(host) = url.host_str() else {
        return address.to_owned();
    };
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

pub(crate) fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        format!(
            "{}…",
            s.chars().take(max.saturating_sub(1)).collect::<String>()
        )
    } else {
        s.to_string()
    }
}

fn cdp_key(key: egui::Key) -> Option<(&'static str, &'static str)> {
    Some(match key {
        egui::Key::Enter => ("Enter", "Enter"),
        egui::Key::Backspace => ("Backspace", "Backspace"),
        egui::Key::Tab => ("Tab", "Tab"),
        egui::Key::Escape => ("Escape", "Escape"),
        egui::Key::ArrowUp => ("ArrowUp", "ArrowUp"),
        egui::Key::ArrowDown => ("ArrowDown", "ArrowDown"),
        egui::Key::ArrowLeft => ("ArrowLeft", "ArrowLeft"),
        egui::Key::ArrowRight => ("ArrowRight", "ArrowRight"),
        egui::Key::Home => ("Home", "Home"),
        egui::Key::End => ("End", "End"),
        egui::Key::Delete => ("Delete", "Delete"),
        _ => return None,
    })
}

fn virtual_key(key: egui::Key) -> u32 {
    match key {
        egui::Key::Enter => 13,
        egui::Key::Backspace => 8,
        egui::Key::Tab => 9,
        egui::Key::Escape => 27,
        egui::Key::ArrowLeft => 37,
        egui::Key::ArrowUp => 38,
        egui::Key::ArrowRight => 39,
        egui::Key::ArrowDown => 40,
        egui::Key::Delete => 46,
        _ => 0,
    }
}

fn modifier_mask(modifiers: egui::Modifiers) -> u8 {
    (if modifiers.alt { 1 } else { 0 })
        | (if modifiers.ctrl { 2 } else { 0 })
        | (if modifiers.mac_cmd { 4 } else { 0 })
        | (if modifiers.shift { 8 } else { 0 })
}

fn collect_origins<'a>(urls: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut origins: HashSet<String> = urls
        .into_iter()
        .filter_map(browser::origin_from_url)
        .collect();
    let mut origins: Vec<String> = origins.drain().collect();
    origins.sort();
    origins
}

fn agent_api_enabled() -> bool {
    match std::env::var("CROW_AGENT_API") {
        Ok(value) => !matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "no"
        ),
        Err(_) => true,
    }
}

fn agent_api_token() -> String {
    std::env::var("CROW_AGENT_TOKEN")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(server::generate_token)
}

#[derive(Default)]
struct LaunchArgs {
    adopt_target: Option<String>,
    adopt_url: String,
    adopt_title: String,
    private_window: bool,
}

fn parse_launch_args() -> LaunchArgs {
    let mut parsed = LaunchArgs::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let (key, inline) = match arg.split_once('=') {
            Some((key, value)) => (key, Some(value.to_owned())),
            None => (arg.as_str(), None),
        };
        match key {
            "--crow-adopt-target" => {
                parsed.adopt_target = inline.or_else(|| args.next());
            }
            "--crow-adopt-url" => {
                parsed.adopt_url = inline.or_else(|| args.next()).unwrap_or_default();
            }
            "--crow-adopt-title" => {
                parsed.adopt_title = inline.or_else(|| args.next()).unwrap_or_default();
            }
            "--crow-private" | "--private" => {
                parsed.private_window = true;
            }
            _ => {}
        }
    }
    parsed
}

fn main() -> Result<()> {
    let runtime = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?,
    );
    browser::sweep_stale_private_profiles();
    let vault = Arc::new(Vault::open());
    eprintln!("Crow storage: {}", vault.status.summary());
    let mut storage_errors = Vec::new();
    let mut loaded_state = match load_state(&vault) {
        Ok(state) => state,
        Err(error) => {
            storage_errors.push(format!("settings/tabs: {error:#}"));
            PersistedState::default()
        }
    };
    let loaded_history = match load_history(&vault) {
        Ok(history) => history,
        Err(error) => {
            storage_errors.push(format!("history: {error:#}"));
            Vec::new()
        }
    };
    let loaded_bookmarks = match load_bookmarks(&vault) {
        Ok(bookmarks) => bookmarks,
        Err(error) => {
            storage_errors.push(format!("bookmarks: {error:#}"));
            Vec::new()
        }
    };
    let loaded_downloads = match load_downloads(&vault) {
        Ok(downloads) => downloads,
        Err(error) => {
            storage_errors.push(format!("downloads: {error:#}"));
            Vec::new()
        }
    };
    let storage_error = if storage_errors.is_empty() {
        None
    } else {
        let message = storage_errors.join("; ");
        eprintln!(
            "Crow storage: saved data could not be read safely; writes are disabled to avoid overwriting it: {message}"
        );
        Some(message)
    };
    let initial_engine = loaded_state
        .settings
        .default_engine
        .as_builtin()
        .unwrap_or(SearchEngine::Google);

    let launch_args = parse_launch_args();
    let is_private = launch_args.private_window;
    let own_pid = std::process::id();
    let mut is_primary = !is_private;
    let (host, initial_tab, download_rx, permission_rx) = if is_private {
        loaded_state.saved_tabs.clear();
        loaded_state.active_tab = 0;
        loaded_state.next_tab_id = 1;
        let (host, initial_tab, download_rx, permission_rx) =
            runtime.block_on(BrowserHost::launch_private(loaded_state.settings.doh_enabled))?;
        (Arc::new(host), initial_tab, download_rx, permission_rx)
    } else {
        let live_peers: Vec<multiwindow::WindowEntry> = multiwindow::live_windows()
            .into_iter()
            .filter(|window| window.pid != own_pid)
            .collect();
        let existing_session = multiwindow::load_session();
        let mut attached = None;
        if let Some(session) = existing_session.as_ref() {
            let has_live_peers = live_peers
                .iter()
                .any(|window| window.origin == session.debugger_origin);
            match runtime.block_on(BrowserHost::attach(
                session.debugger_origin.clone(),
                session.doh_active_on_launch,
            )) {
                Ok((host, download_rx, permission_rx)) => {
                    attached = Some((
                        host,
                        download_rx,
                        permission_rx,
                        has_live_peers,
                        session.chromium_pid,
                    ));
                }
                Err(error) => {
                    eprintln!(
                        "Could not attach to the existing Crow browser: {error:#}"
                    );
                    if !has_live_peers {
                        if let Some(pid) = session.chromium_pid
                            && multiwindow::process_alive(pid)
                            && multiwindow::is_crow_chromium(pid)
                        {
                            multiwindow::terminate_process(pid);
                        }
                        multiwindow::remove_session();
                    }
                }
            }
        }

        if let Some((host, download_rx, permission_rx, has_live_peers, session_chromium_pid)) =
            attached
        {
            let host = Arc::new(host);
            let origin = host.origin().to_owned();
            let doh_active_on_launch = existing_session
                .as_ref()
                .map(|session| session.doh_active_on_launch)
                .unwrap_or(loaded_state.settings.doh_enabled);
            if has_live_peers {
                is_primary = false;
                let tab = if let Some(target_id) = launch_args.adopt_target.as_deref() {
                    match runtime.block_on(host.attach_tab(target_id)) {
                        Ok(tab) => tab,
                        Err(error) => {
                            eprintln!(
                                "Could not adopt tab {target_id} ({}): {error:#}",
                                launch_args.adopt_title
                            );
                            let tab = runtime.block_on(host.new_tab())?;
                            if !launch_args.adopt_url.is_empty()
                                && launch_args.adopt_url != "about:blank"
                            {
                                let _ = runtime.block_on(tab.client.request(
                                    "Page.navigate",
                                    serde_json::json!({ "url": launch_args.adopt_url }),
                                ));
                            }
                            tab
                        }
                    }
                } else {
                    runtime.block_on(host.new_tab())?
                };
                if !launch_args.adopt_title.is_empty()
                    && let Ok(mut snapshot) = tab.snapshot.try_write()
                    && snapshot.title.is_empty()
                {
                    snapshot.title = launch_args.adopt_title.clone();
                }
                loaded_state.saved_tabs.clear();
                loaded_state.active_tab = 0;
                loaded_state.next_tab_id = 1;
                (host, tab, download_rx, permission_rx)
            } else {
                let tab = if let Some(target_id) = launch_args.adopt_target.as_deref() {
                    match runtime.block_on(host.attach_tab(target_id)) {
                        Ok(tab) => tab,
                        Err(error) => {
                            eprintln!("Could not adopt tab {target_id}: {error:#}");
                            runtime.block_on(host.new_tab())?
                        }
                    }
                } else {
                    runtime.block_on(host.new_tab())?
                };
                if let Err(error) = multiwindow::save_session(&multiwindow::SessionInfo {
                    debugger_origin: origin,
                    chromium_pid: session_chromium_pid.or(host.chromium_pid()),
                    doh_active_on_launch,
                }) {
                    eprintln!("Could not record Crow session: {error:#}");
                }
                (host, tab, download_rx, permission_rx)
            }
        } else {
            let (host, initial_tab, download_rx, permission_rx) =
                runtime.block_on(BrowserHost::launch(loaded_state.settings.doh_enabled))?;
            host.sweep_staging_downloads();
            let host = Arc::new(host);
            if let Err(error) = multiwindow::save_session(&multiwindow::SessionInfo {
                debugger_origin: host.origin().to_owned(),
                chromium_pid: host.chromium_pid(),
                doh_active_on_launch: host.doh_active_on_launch,
            }) {
                eprintln!("Could not record Crow session: {error:#}");
            }
            (host, initial_tab, download_rx, permission_rx)
        }
    };
    let loaded_history = if is_private {
        Vec::new()
    } else {
        loaded_history
    };
    let loaded_downloads = if is_private {
        Vec::new()
    } else {
        loaded_downloads
    };
    let local_token = server::generate_token();
    let (local_port, ipc_rx) = multiwindow::start_ipc_server(local_token.clone())?;
    let active_page = Arc::new(RwLock::new(initial_tab.active_page()));
    let selected_engine = Arc::new(RwLock::new(initial_engine));
    if agent_api_enabled() {
        let agent_token = agent_api_token();
        let (api_address, listener) = runtime.block_on(server::bind())?;
        eprintln!("Agent API listening at http://{api_address}");
        eprintln!("Agent API token: {agent_token}");
        let api_active_page = active_page.clone();
        let api_engine = selected_engine.clone();
        runtime.spawn(async move {
            if let Err(error) = axum::serve(
                listener,
                server::router(api_active_page, api_engine, agent_token),
            )
            .await
            {
                eprintln!("Agent API stopped: {error}");
            }
        });
    } else {
        eprintln!("Agent API disabled (CROW_AGENT_API=0).");
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1370.0, 880.0])
        .with_min_inner_size([860.0, 600.0])
        .with_decorations(false)
        .with_transparent(true);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        // Swap without vsync so hidden Wayland windows never block compositor pings.
        vsync: false,
        ..Default::default()
    };
    let app_name = if cfg!(debug_assertions) {
        "Crow (Dev)"
    } else {
        "Crow"
    };
    let window_title = if is_private {
        format!("{app_name} — Private")
    } else {
        app_name.to_owned()
    };
    eframe::run_native(
        &window_title,
        options,
        Box::new(move |_cc| {
            Ok(Box::new(CrowBrowser::new(
                runtime,
                host,
                vault,
                initial_tab,
                download_rx,
                permission_rx,
                active_page,
                selected_engine,
                loaded_state,
                loaded_history,
                loaded_bookmarks,
                loaded_downloads,
                storage_error,
                is_primary,
                is_private,
                local_port,
                local_token,
                ipc_rx,
            )))
        }),
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_selection_skips_disabled_and_wraps() {
        let enabled = [true, false, false, true, false, true];
        assert_eq!(step_menu_selection(None, &enabled, 1), Some(0));
        assert_eq!(step_menu_selection(Some(0), &enabled, 1), Some(3));
        assert_eq!(step_menu_selection(Some(3), &enabled, 1), Some(5));
        assert_eq!(step_menu_selection(Some(5), &enabled, 1), Some(0));
        assert_eq!(step_menu_selection(None, &enabled, -1), Some(5));
        assert_eq!(step_menu_selection(Some(0), &enabled, -1), Some(5));
        assert_eq!(step_menu_selection(Some(5), &enabled, -1), Some(3));
        assert_eq!(first_enabled_menu_item(&enabled), Some(0));
        assert_eq!(last_enabled_menu_item(&enabled), Some(5));
    }

    #[test]
    fn menu_selection_handles_empty_or_all_disabled() {
        assert_eq!(step_menu_selection(None, &[], 1), None);
        assert_eq!(step_menu_selection(Some(0), &[false, false], 1), None);
        assert_eq!(first_enabled_menu_item(&[false, false]), None);
        assert_eq!(last_enabled_menu_item(&[false, false]), None);
    }

    #[test]
    fn find_count_formatting_handles_empty_zero_and_matches() {
        assert_eq!(format_find_count("", FindMatchCount { active: 0, total: 0 }), "");
        assert_eq!(
            format_find_count("crow", FindMatchCount { active: 0, total: 0 }),
            "0 / 0"
        );
        assert_eq!(
            format_find_count("crow", FindMatchCount { active: 2, total: 9 }),
            "2 / 9"
        );
    }

    #[test]
    fn aggregate_download_progress_and_folder_path_work() {
        assert_eq!(aggregate_download_progress(&[]), None);
        let items = vec![
            DownloadRecord {
                guid: "a".into(),
                url: "https://example.com/a.zip".into(),
                filename: "a.zip".into(),
                path: Some("/tmp/Downloads/a.zip".into()),
                state: DownloadState::InProgress,
                received_bytes: 50,
                total_bytes: 200,
                started_at: 1,
                error: None,
            },
            DownloadRecord {
                guid: "b".into(),
                url: "https://example.com/b.zip".into(),
                filename: "b.zip".into(),
                path: Some("/tmp/Downloads/b.zip".into()),
                state: DownloadState::Done,
                received_bytes: 100,
                total_bytes: 100,
                started_at: 2,
                error: None,
            },
        ];
        assert_eq!(aggregate_download_progress(&items), Some(0.25));
        assert_eq!(
            containing_folder_path("/tmp/Downloads/a.zip", "/fallback"),
            "/tmp/Downloads"
        );
        assert_eq!(containing_folder_path("a.zip", "/fallback"), "/fallback");
    }

    #[test]
    fn tab_search_matches_title_and_url_case_insensitively() {
        assert!(tab_matches_search_fields(
            "Rust Documentation",
            "https://doc.rust-lang.org/std",
            "rust"
        ));
        assert!(tab_matches_search_fields(
            "Home",
            "https://github.com/JustFoura/Crow",
            "crow"
        ));
        assert!(!tab_matches_search_fields(
            "Example",
            "https://example.com",
            "mozilla"
        ));
    }

    #[test]
    fn pdf_filename_sanitizes_title_and_falls_back_to_host() {
        assert_eq!(
            sanitize_pdf_filename("Rust: A/B Guide?", "https://doc.rust-lang.org"),
            "Rust- A-B Guide-.pdf"
        );
        assert_eq!(
            sanitize_pdf_filename("   ", "https://example.com/docs"),
            "example.com.pdf"
        );
        assert_eq!(sanitize_pdf_filename("", ""), "page.pdf");
        assert_eq!(
            sanitize_pdf_filename("report.pdf", "https://example.com"),
            "report.pdf"
        );
    }

    #[test]
    fn narrow_page_panes_scale_down_to_keep_desktop_layout_width() {
        let narrow = effective_page_zoom(495.0, 1.0);
        assert!(narrow < 1.0);
        assert!((495.0 / narrow - MIN_PAGE_LAYOUT_WIDTH).abs() < 0.01);
        // Wide panes and very narrow panes keep sensible limits.
        assert_eq!(effective_page_zoom(900.0, 1.0), 1.0);
        assert!((effective_page_zoom(300.0, 1.0) - MIN_PAGE_FIT).abs() < 0.001);
        let zoomed = effective_page_zoom(495.0, 1.5);
        assert!((zoomed - 1.5 * 495.0 / MIN_PAGE_LAYOUT_WIDTH).abs() < 0.001);
    }

    #[test]
    fn header_ink_is_opposite_to_the_backdrop_luminance() {
        let on_dark = contrast_ink_for_luminance(0.01);
        let on_light = contrast_ink_for_luminance(0.95);
        assert_eq!(
            on_dark,
            Color32::from_rgb(
                HEADER_INK_LIGHT.0,
                HEADER_INK_LIGHT.1,
                HEADER_INK_LIGHT.2
            )
        );
        assert_eq!(
            on_light,
            Color32::from_rgb(HEADER_INK_DARK.0, HEADER_INK_DARK.1, HEADER_INK_DARK.2)
        );
        let dark_sum: u16 = on_dark.r() as u16 + on_dark.g() as u16 + on_dark.b() as u16;
        let light_sum: u16 = on_light.r() as u16 + on_light.g() as u16 + on_light.b() as u16;
        assert!(dark_sum > 600);
        assert!(light_sum < 200);
    }

    #[test]
    fn page_contrast_grid_samples_pixels_behind_a_probe() {
        let width = 96usize;
        let height = 48usize;
        let mut rgb = vec![0u8; width * height * 3];
        for y in 0..height {
            for x in width / 2..width {
                let i = (y * width + x) * 3;
                rgb[i] = 250;
                rgb[i + 1] = 250;
                rgb[i + 2] = 252;
            }
        }
        let image = egui::ColorImage::from_rgb([width, height], &rgb);
        let grid = PageContrastGrid::from_image(&image).expect("grid");
        let panel = Rect::from_min_size(Pos2::new(8.0, 8.0), Vec2::new(480.0, 240.0));
        let logical = Some(Vec2::new(480.0, 240.0));
        let left_probe =
            Rect::from_center_size(Pos2::new(8.0 + 60.0, 8.0 + 40.0), Vec2::splat(24.0));
        let right_probe =
            Rect::from_center_size(Pos2::new(8.0 + 440.0, 8.0 + 40.0), Vec2::splat(24.0));
        let left_luma = grid.sample_rect(left_probe, panel, logical).expect("left");
        let right_luma = grid.sample_rect(right_probe, panel, logical).expect("right");
        assert!(left_luma < 0.02, "dark side should stay dark, got {left_luma}");
        assert!(right_luma > 0.85, "light side should stay light, got {right_luma}");
        assert_eq!(
            contrast_ink_for_luminance(left_luma),
            contrast_ink_for_luminance(0.0)
        );
        assert_eq!(
            contrast_ink_for_luminance(right_luma),
            contrast_ink_for_luminance(1.0)
        );
        let outside =
            Rect::from_center_size(Pos2::new(8.0 + 700.0, 8.0 + 40.0), Vec2::splat(24.0));
        assert!(grid.sample_rect(outside, panel, logical).is_none());
    }

    #[test]
    fn header_cluster_unfolds_from_the_edge_to_the_two_buttons() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0));
        let collapsed = HeaderClusterLayout::new(screen, 0.0);
        assert!(collapsed.chevron_alpha > 0.99);
        assert!(collapsed.buttons_alpha < 0.01);
        assert!(collapsed.hover_rect.width() <= 48.0);
        let opened = HeaderClusterLayout::new(screen, 1.0);
        assert!(opened.chevron_alpha < 0.01);
        assert!(opened.buttons_alpha > 0.99);
        assert!((opened.close_center.x - (1200.0 - 28.0)).abs() < 0.01);
        assert!((opened.toggle_center.x - (1200.0 - 62.0)).abs() < 0.01);
        assert_eq!(opened.close_center.y, HEADER_CENTER_Y);
        assert_eq!(opened.toggle_center.y, HEADER_CENTER_Y);
        assert!(opened.hover_rect.width() > collapsed.hover_rect.width());
        let mid = HeaderClusterLayout::new(screen, 0.5);
        assert!(mid.buttons_alpha > 0.0 && mid.buttons_alpha < 1.0);
        assert!(mid.toggle_center.x > opened.toggle_center.x);
        assert!(mid.toggle_center.x < collapsed.chevron_center.x);
    }

    #[test]
    fn page_texture_draw_bounds_avoids_stretching_during_resize() {
        let panel = Rect::from_min_size(Pos2::new(8.0, 8.0), Vec2::new(900.0, 700.0));
        // Matching size fills exact panel rect.
        let (dest, uv) = page_texture_draw_bounds(panel, Some(Vec2::new(900.0, 700.0)));
        assert_eq!(dest, panel);
        assert_eq!(uv, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)));

        // Larger panel than previous frame keeps 1:1 top-left without stretching.
        let (dest, uv) = page_texture_draw_bounds(panel, Some(Vec2::new(600.0, 700.0)));
        assert_eq!(dest.size(), Vec2::new(600.0, 700.0));
        assert_eq!(uv.max.x, 1.0);

        // Smaller panel than previous frame crops UVs cleanly instead of squishing.
        let (dest, uv) = page_texture_draw_bounds(panel, Some(Vec2::new(1200.0, 700.0)));
        assert_eq!(dest.size(), Vec2::new(900.0, 700.0));
        assert!((uv.max.x - 0.75).abs() < 0.001);
    }

    #[test]
    fn smooth_scroll_eases_single_notch_over_multiple_frames_and_reverses_instantly() {
        let mut s = SmoothScrollState::default();
        let t0 = Instant::now();
        s.push_impulse(Vec2::new(0.0, 100.0), (500.0, 400.0));
        assert!(s.is_active());

        // First slice dispatches immediately (0ms lag) with a responsive ~21% step.
        let (_, first) = s.step(t0).expect("initial slice should dispatch immediately");
        assert!(first.y > 15.0 && first.y < 30.0);

        // Over 16.67ms frames, the notch eases smoothly to the exact 100px total.
        let mut total = first.y;
        let mut frames = 1;
        let mut now = t0;
        for _ in 0..40 {
            now += SMOOTH_SCROLL_TICK;
            if let Some((_, delta)) = s.step(now) {
                total += delta.y;
                frames += 1;
            }
            if !s.is_active() {
                break;
            }
        }
        assert!(!s.is_active());
        assert!(frames >= 8, "expected smooth multi-frame glide, got {frames}");
        assert!((total - 100.0).abs() < 0.01, "expected 100px total, got {total}");

        // Reversing direction cancels leftover opposite momentum immediately.
        s.push_impulse(Vec2::new(0.0, 200.0), (500.0, 400.0));
        s.push_impulse(Vec2::new(0.0, -100.0), (500.0, 400.0));
        assert_eq!(s.remaining.y, -100.0);
    }

    #[test]
    fn wayland_point_wheel_notches_are_smoothed_and_trackpad_deltas_pass_through() {
        // Hyprland/winit reports a discrete mouse wheel click as Point(0, -15.0).
        match classify_wheel_event(
            egui::MouseWheelUnit::Point,
            Vec2::new(0.0, -15.0),
            egui::Modifiers::NONE,
            900.0,
            1.0,
        ) {
            WheelAction::Smooth(px) => {
                assert!((px.y - 100.0).abs() < 0.1, "expected ~100px notch, got {}", px.y);
            }
            other => panic!("expected Smooth for Wayland 15px wheel notch, got {other:?}"),
        }

        // Precision trackpad micro-deltas (< 8px) pass through immediately.
        match classify_wheel_event(
            egui::MouseWheelUnit::Point,
            Vec2::new(0.0, -3.5),
            egui::Modifiers::NONE,
            900.0,
            1.0,
        ) {
            WheelAction::Immediate(px) => {
                assert!((px.y - 3.5).abs() < 0.01);
            }
            other => panic!("expected Immediate for precision trackpad, got {other:?}"),
        }

        // Ctrl+wheel triggers zoom.
        match classify_wheel_event(
            egui::MouseWheelUnit::Point,
            Vec2::new(0.0, 15.0),
            egui::Modifiers::COMMAND,
            900.0,
            1.0,
        ) {
            WheelAction::Zoom(dy) => assert_eq!(dy, 15.0),
            other => panic!("expected Zoom, got {other:?}"),
        }
    }
}
