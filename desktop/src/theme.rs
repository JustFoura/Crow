//! Color tokens for the desktop chrome.
//!
//! Every color the UI paints comes from one `Palette`. Both dark and light
//! themes share the calm monochrome aesthetic with subtle frosted glass and a
//! crisp blue accent for active progress indicators.

use std::{collections::HashMap, time::Instant};

use eframe::egui::{
    self, Color32, CornerRadius, Id, Pos2, Rect, Response, Stroke, StrokeKind, Vec2,
};

use crate::store::ThemeMode;

/// Fast, tactile press/pulse timing shared by every clickable control.
const PRESS_ANIMATION_SECONDS: f32 = 0.045;
const CLICK_PULSE_SECONDS: f32 = 0.18;

/// Immediate press feedback and a short release pulse for an interaction.
#[derive(Clone, Copy, Debug)]
pub struct PressFx {
    /// 0 (released) .. 1 (held down), animated in a few frames.
    pub press: f32,
    /// 1 right after a click, decaying quickly to 0.
    pub pulse: f32,
}

impl PressFx {
    /// Samples the fast press and click-pulse state for `response`.
    pub fn new(ctx: &egui::Context, response: &Response) -> Self {
        let press = ctx.animate_bool_with_time(
            response.id.with("press_fx"),
            response.is_pointer_button_down_on(),
            PRESS_ANIMATION_SECONDS,
        );
        let clicked = response.clicked();
        let response_id = response.id;
        let pulse = ctx.memory_mut(|memory| {
            let pulses = memory
                .data
                .get_temp_mut_or_default::<HashMap<Id, Instant>>(Id::new(
                    "press_fx_pulse_registry",
                ));
            pulses.retain(|_, started| started.elapsed().as_secs_f32() < CLICK_PULSE_SECONDS);
            if clicked {
                pulses.insert(response_id, Instant::now());
            }
            pulses
                .get(&response_id)
                .map(|started| {
                    (1.0 - started.elapsed().as_secs_f32() / CLICK_PULSE_SECONDS).clamp(0.0, 1.0)
                })
                .unwrap_or(0.0)
        });
        if pulse > 0.0 {
            ctx.request_repaint();
        }
        Self { press, pulse }
    }

    /// Slight squish while held, with a tiny pop on release.
    pub fn scale(&self) -> f32 {
        1.0 - 0.065 * self.press + 0.025 * self.pulse
    }

    /// Scales a control rect around its own center for pressed feedback.
    pub fn scaled_rect(&self, rect: Rect) -> Rect {
        Rect::from_center_size(rect.center(), rect.size() * self.scale())
    }

    /// Scales an icon rect around `center` a little more than its button.
    pub fn icon_rect(&self, center: Pos2, size: f32) -> Rect {
        let scale = 1.0 - 0.14 * self.press + 0.04 * self.pulse;
        Rect::from_center_size(center, Vec2::splat(size * scale))
    }

    /// Pressed/clicked wash drawn over a control's normal hover/active fill.
    pub fn fill(&self, palette: &Palette) -> Color32 {
        let alpha = (62.0 * self.press + 34.0 * self.pulse * self.pulse).clamp(0.0, 255.0);
        rgba_mix(palette.text, alpha as u8)
    }

    /// Paints the fast press wash inside `rect`.
    pub fn paint_fill(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        rounding: CornerRadius,
        palette: &Palette,
    ) {
        if self.press > 0.001 || self.pulse > 0.001 {
            painter.rect_filled(rect, rounding, self.fill(palette));
        }
    }

    /// Paints a quick expanding click ring around `rect`.
    pub fn paint_pulse(
        &self,
        painter: &egui::Painter,
        rect: Rect,
        rounding: CornerRadius,
        palette: &Palette,
    ) {
        if self.pulse <= 0.001 {
            return;
        }
        let fade = self.pulse * self.pulse;
        let expand = 1.0 + 3.0 * (1.0 - self.pulse);
        let expanded = rect.expand(expand);
        painter.rect_stroke(
            expanded,
            CornerRadius::same(rounding.nw.saturating_add((expand * 0.5).round() as u8)),
            Stroke::new(1.2_f32, rgba_mix(palette.text, (72.0 * fade) as u8)),
            StrokeKind::Inside,
        );
    }
}

/// The painting tokens for the chrome. The window itself is translucent glass
/// over the desktop (blurred by the compositor); the main panel is opaque.
#[derive(Clone, Copy)]
pub struct Palette {
    pub is_light: bool,
    /// Solid main panel.
    pub panel: Color32,
    pub panel_border: Color32,
    /// Translucent glass tint for the window and sidebar.
    pub glass: Color32,
    pub glass_border: Color32,
    /// Solid inner Settings window surface & its left section sidebar.
    pub modal_surface: Color32,
    pub modal_sidebar: Color32,
    pub modal_border: Color32,
    /// Input fields (address bar, composer, search) and their borders.
    pub field: Color32,
    pub field_border: Color32,
    pub field_focus: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    /// Translucent hover and active row fills.
    pub hover: Color32,
    pub active: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    /// Blue accent used for the tab hold-to-clear progress ring and progress bars.
    pub blue: Color32,
    /// Status hues for downloads and privacy indicators.
    pub danger: Color32,
    pub success: Color32,
    /// Soft card surface inside Settings sections.
    pub card: Color32,
    pub card_border: Color32,
}

pub fn palette_for(mode: ThemeMode) -> Palette {
    match mode {
        ThemeMode::Dark => dark_palette(),
        ThemeMode::Light => light_palette(),
    }
}

/// The default black-and-white dark palette.
pub fn dark_palette() -> Palette {
    Palette {
        is_light: false,
        panel: rgb(0x0F0F11),
        panel_border: rgba(0xFFFFFF, 16),
        glass: rgba(0x111318, 128),
        glass_border: rgba(0xFFFFFF, 28),
        modal_surface: rgb(0x0F0F11),
        modal_sidebar: rgb(0x161619),
        modal_border: rgba(0xFFFFFF, 34),
        field: rgb(0x1B1B1E),
        field_border: rgba(0xFFFFFF, 16),
        field_focus: rgba(0xFFFFFF, 72),
        text: rgb(0xF2F2F3),
        muted: rgb(0xA4A4A8),
        faint: rgb(0x747479),
        hover: rgba(0xFFFFFF, 20),
        active: rgba(0xFFFFFF, 38),
        accent: rgb(0xF2F2F3),
        on_accent: rgb(0x111113),
        blue: rgb(0x3B82F6),
        danger: rgb(0xF87171),
        success: rgb(0x4ADE80),
        card: rgba(0xFFFFFF, 9),
        card_border: rgba(0xFFFFFF, 18),
    }
}

/// Clean calm light palette.
pub fn light_palette() -> Palette {
    Palette {
        is_light: true,
        panel: rgb(0xF7F7F9),
        panel_border: rgba(0x000000, 18),
        glass: rgba(0xE8EAF0, 178),
        glass_border: rgba(0xFFFFFF, 160),
        modal_surface: rgb(0xFFFFFF),
        modal_sidebar: rgb(0xF1F2F5),
        modal_border: rgba(0x000000, 28),
        field: rgb(0xFFFFFF),
        field_border: rgba(0x000000, 24),
        field_focus: rgba(0x000000, 96),
        text: rgb(0x141518),
        muted: rgb(0x52555E),
        faint: rgb(0x7E828C),
        hover: rgba(0x000000, 13),
        active: rgba(0x000000, 24),
        accent: rgb(0x141518),
        on_accent: rgb(0xFFFFFF),
        blue: rgb(0x2563EB),
        danger: rgb(0xDC2626),
        success: rgb(0x16A34A),
        card: rgba(0x000000, 6),
        card_border: rgba(0x000000, 16),
    }
}

impl Palette {
    /// Applies the palette to egui's built-in widgets (text edits, tooltips).
    pub fn apply(&self, ctx: &egui::Context) {
        let mut visuals = if self.is_light {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        };
        visuals.override_text_color = Some(self.text);
        visuals.panel_fill = Color32::TRANSPARENT;
        visuals.window_fill = self.field;
        visuals.window_stroke = Stroke::new(1.0_f32, self.modal_border);
        visuals.window_corner_radius = CornerRadius::same(12);
        visuals.extreme_bg_color = self.field;
        visuals.faint_bg_color = self.card;
        visuals.hyperlink_color = self.blue;
        visuals.selection.bg_fill = rgba_mix(self.blue, 88);
        visuals.selection.stroke = Stroke::new(1.0_f32, self.blue);
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, self.field_border);
        visuals.widgets.inactive.bg_fill = self.field;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, self.field_border);
        visuals.widgets.hovered.bg_fill = self.field;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, self.field_focus);
        visuals.widgets.active.bg_fill = self.field;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, self.field_focus);
        ctx.set_visuals(visuals);
    }
}

fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb(
        ((hex >> 16) & 0xFF) as u8,
        ((hex >> 8) & 0xFF) as u8,
        (hex & 0xFF) as u8,
    )
}

fn rgba(hex: u32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(
        ((hex >> 16) & 0xFF) as u8,
        ((hex >> 8) & 0xFF) as u8,
        (hex & 0xFF) as u8,
        alpha,
    )
}

/// Returns the same color with a new alpha value.
pub fn rgba_mix(color: Color32, alpha: u8) -> Color32 {
    let [r, g, b, _] = color.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, alpha)
}

/// Linearly blends two opaque colors.
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()))
}
