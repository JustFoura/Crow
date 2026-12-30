use std::collections::HashMap;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Vec2,
};

use crate::{
    backdrop_blur::{self, SharedBackdropBlur},
    keybinds::{KeyChord, KeybindAction, Keybinds},
    navigation::SearchEngine,
    store::{
        CLOUDFLARE_DOH_URL, CookieInfo, CustomSearchEngine, DownloadRecord, DownloadState,
        EngineChoice, HistoryEntry, PermissionDecision, PermissionDefaults, SidebarSide,
        SitePermission, StartupBehavior, ThemeMode, format_bytes, format_relative_time,
        sorted_download_indices,
    },
    theme::{self, Palette},
    update_check::UpdateCheckStatus,
    vault::VaultStatus,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    Appearance,
    Sidebar,
    Keybinds,
    SearchEngines,
    History,
    Downloads,
    Permissions,
    Privacy,
    About,
}

impl SettingsSection {
    pub const TOP_SECTIONS: [Self; 8] = [
        Self::Appearance,
        Self::Sidebar,
        Self::Keybinds,
        Self::SearchEngines,
        Self::History,
        Self::Downloads,
        Self::Permissions,
        Self::Privacy,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::Sidebar => "Sidebar",
            Self::Keybinds => "Keybinds",
            Self::SearchEngines => "Search Engines",
            Self::History => "History",
            Self::Downloads => "Downloads",
            Self::Permissions => "Permissions",
            Self::Privacy => "Privacy",
            Self::About => "About",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClearRequest {
    History,
    SiteData,
}

pub enum SettingsAction {
    Close,
    SelectSection(Option<SettingsSection>),
    SetTheme(ThemeMode),
    SetSidebarSide(SidebarSide),
    SetSidebarVisible(bool),
    SetCompactTabs(bool),
    SetBookmarksBarVisible(bool),
    SetSearchSuggestionsEnabled(bool),
    SetStartupBehavior(StartupBehavior),
    SetDefaultEngine(EngineChoice),
    AddCustomEngine { name: String, url_template: String },
    RemoveCustomEngine(String),
    OpenHistoryUrl(String),
    DeleteHistoryEntry(u64),
    RequestClearHistory,
    RequestClearSiteData,
    ConfirmClear(ClearRequest),
    CancelClear,
    CancelDownload(String),
    RemoveDownload(String),
    ClearFinishedDownloads,
    OpenDownloadPath(String),
    SetDohEnabled(bool),
    SetDefaultPermission {
        permission: SitePermission,
        decision: PermissionDecision,
    },
    SetSitePermission {
        origin: String,
        permission: SitePermission,
        decision: PermissionDecision,
    },
    ResetSitePermissions(String),
    ResetAllSitePermissions,
    SetCheckUpdates(bool),
    CheckForUpdatesNow,
    OpenUpdateUrl(String),
    StartKeybindCapture(KeybindAction),
    CancelKeybindCapture,
    SetKeybind { action: KeybindAction, chord: KeyChord },
    ResetKeybind(KeybindAction),
    ResetAllKeybinds,
    RejectKeybind(String),
}

pub struct SettingsViewContext<'a> {
    pub active_section: Option<SettingsSection>,
    pub theme_mode: ThemeMode,
    pub sidebar_side: SidebarSide,
    pub sidebar_visible: bool,
    pub compact_tabs: bool,
    pub bookmarks_bar_visible: bool,
    pub search_suggestions_enabled: bool,
    pub startup_behavior: StartupBehavior,
    pub default_engine: &'a EngineChoice,
    pub custom_engines: &'a [CustomSearchEngine],
    pub history: &'a [HistoryEntry],
    pub history_filter: &'a mut String,
    pub downloads: &'a [DownloadRecord],
    pub download_dir: &'a str,
    pub cookies: &'a [CookieInfo],
    pub cookies_loading: bool,
    pub pending_clear: Option<ClearRequest>,
    pub vault_status: &'a VaultStatus,
    pub storage_error: Option<&'a str>,
    pub doh_enabled: bool,
    pub doh_active_on_launch: bool,
    pub permission_defaults: &'a PermissionDefaults,
    pub site_permissions: &'a HashMap<String, HashMap<SitePermission, PermissionDecision>>,
    pub check_updates: bool,
    pub update_status: &'a UpdateCheckStatus,
    pub new_engine_name: &'a mut String,
    pub new_engine_url: &'a mut String,
    pub new_engine_error: &'a Option<String>,
    pub logo: Option<egui::TextureId>,
    pub engine_logos: [Option<egui::TextureId>; 3],
    pub keybinds: &'a Keybinds,
    pub keybind_capture: Option<KeybindAction>,
    pub keybind_error: Option<&'a str>,
    pub backdrop_blur: SharedBackdropBlur,
    pub window_radius: f32,
}

pub fn draw_settings_modal(
    ui: &mut egui::Ui,
    screen: Rect,
    palette: &Palette,
    view: &mut SettingsViewContext<'_>,
) -> Vec<SettingsAction> {
    let mut actions = Vec::new();

    // Real multi-pass GPU Gaussian frosted-glass blur over the ENTIRE browser UI behind Settings,
    // keeping alpha translucent like the sidebar so the wallpaper blur barely shows through too.
    backdrop_blur::paint_frosted_backdrop(
        ui.painter(),
        screen,
        view.backdrop_blur.clone(),
        view.window_radius,
        palette.is_light,
    );

    // Block clicks from leaking into the browser behind the modal and close on backdrop click.
    let backdrop_response = ui.interact(screen, Id::new("settings_modal_backdrop"), Sense::click());

    // Solid inner Settings window: slightly smaller than the browser window, centered inside
    // the frosted glass surround.
    let modal_w = (screen.width() * 0.72)
        .clamp(760.0, 1140.0)
        .min((screen.width() - 64.0).max(520.0));
    let modal_h = (screen.height() * 0.76)
        .clamp(500.0, 660.0)
        .min((screen.height() - 64.0).max(380.0));
    let modal_rect = Rect::from_center_size(screen.center(), Vec2::new(modal_w, modal_h));

    if backdrop_response.clicked()
        && view.pending_clear.is_none()
        && let Some(pos) = backdrop_response.interact_pointer_pos()
        && !modal_rect.contains(pos)
    {
        actions.push(SettingsAction::Close);
    }
    if let Some(action) = view.keybind_capture {
        // Capture the next key press as the new shortcut for this action.
        let captured = ui.input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => Some((*key, *modifiers)),
                _ => None,
            })
        });
        if let Some((key, modifiers)) = captured {
            if key == egui::Key::Escape {
                actions.push(SettingsAction::CancelKeybindCapture);
            } else if let Some(chord) = KeyChord::from_egui(key, modifiers) {
                if chord.allows_binding() {
                    actions.push(SettingsAction::SetKeybind { action, chord });
                } else {
                    actions.push(SettingsAction::RejectKeybind(
                        "Add Ctrl or Alt to this shortcut, or use a function key."
                            .to_owned(),
                    ));
                }
            }
        }
    } else {
        if ui.input(|input| input.key_pressed(egui::Key::Escape)) {
            if view.pending_clear.is_some() {
                actions.push(SettingsAction::CancelClear);
            } else {
                actions.push(SettingsAction::Close);
            }
        }
        // Allow keyboard navigation across Settings sections when not typing in a field.
        if view.pending_clear.is_none() && !ui.ctx().wants_keyboard_input() {
            let all_sections = [
                SettingsSection::Appearance,
                SettingsSection::Sidebar,
                SettingsSection::Keybinds,
                SettingsSection::SearchEngines,
                SettingsSection::History,
                SettingsSection::Downloads,
                SettingsSection::Permissions,
                SettingsSection::Privacy,
                SettingsSection::About,
            ];
            if ui.input(|i| i.key_pressed(egui::Key::ArrowDown)) {
                let next = match view.active_section.and_then(|s| all_sections.iter().position(|x| *x == s)) {
                    None => all_sections[0],
                    Some(idx) => all_sections[(idx + 1) % all_sections.len()],
                };
                actions.push(SettingsAction::SelectSection(Some(next)));
            } else if ui.input(|i| i.key_pressed(egui::Key::ArrowUp)) {
                let prev = match view.active_section.and_then(|s| all_sections.iter().position(|x| *x == s)) {
                    None => all_sections[all_sections.len() - 1],
                    Some(idx) => all_sections[(idx + all_sections.len() - 1) % all_sections.len()],
                };
                actions.push(SettingsAction::SelectSection(Some(prev)));
            }
        }
    }

    // Smooth multi-step drop shadow so the 100% solid Settings window floats cleanly with zero banding.
    let steps = 12;
    for i in (1..=steps).rev() {
        let t = i as f32 / steps as f32;
        let expand = t * 22.0;
        let offset_y = 2.0 + t * 14.0;
        let alpha = ((1.0 - t * 0.72) * if palette.is_light { 7.0 } else { 15.0 }).round() as u8;
        ui.painter().rect_filled(
            modal_rect.translate(Vec2::new(0.0, offset_y)).expand(expand),
            CornerRadius::same((18.0 + expand * 0.75).round() as u8),
            Color32::from_rgba_unmultiplied(0, 0, 0, alpha),
        );
    }
    ui.painter().rect_filled(
        modal_rect,
        CornerRadius::same(18),
        palette.modal_surface,
    );

    // Eat pointer interactions inside the modal window so they never hit the backdrop.
    let _modal_shield = ui.interact(modal_rect, Id::new("settings_modal_shield"), Sense::click());

    // Vouy/Crow two-column structure: full-height solid left section sidebar, and solid right
    // panel with the clickable "Settings / <Section>" breadcrumb and ringed close button at top.
    let header_height = 54.0;
    let sidebar_width = (modal_rect.width() * 0.21).clamp(192.0, 236.0);
    let left_rect = Rect::from_min_max(
        modal_rect.min,
        Pos2::new(modal_rect.left() + sidebar_width, modal_rect.bottom()),
    );
    let header_rect = Rect::from_min_max(
        Pos2::new(left_rect.right(), modal_rect.top()),
        Pos2::new(modal_rect.right(), modal_rect.top() + header_height),
    );
    let right_rect = Rect::from_min_max(
        Pos2::new(left_rect.right(), header_rect.bottom()),
        modal_rect.max,
    );

    // Full-height solid left sidebar background (rounded left corners).
    ui.painter().rect_filled(
        left_rect,
        CornerRadius {
            nw: 18,
            ne: 0,
            sw: 18,
            se: 0,
        },
        palette.modal_sidebar,
    );
    // Clean title anchored at the top-left of the sidebar (matching Crow / Vouy).
    ui.painter().text(
        Pos2::new(left_rect.left() + 22.0, modal_rect.top() + header_height * 0.5),
        Align2::LEFT_CENTER,
        "Settings",
        FontId::proportional(15.5),
        palette.text,
    );
    // Subtle vertical divider between sidebar and right panel, and subtle header divider in right panel.
    ui.painter().line_segment(
        [
            Pos2::new(left_rect.right(), modal_rect.top() + 1.0),
            Pos2::new(left_rect.right(), modal_rect.bottom() - 1.0),
        ],
        Stroke::new(1.0_f32, palette.card_border),
    );
    ui.painter().line_segment(
        [
            Pos2::new(left_rect.right(), header_rect.bottom()),
            Pos2::new(modal_rect.right() - 1.0, header_rect.bottom()),
        ],
        Stroke::new(1.0_f32, palette.card_border),
    );

    // Leave header space above the section list inside the left sidebar.
    let sections_rect = Rect::from_min_max(
        Pos2::new(left_rect.left(), header_rect.bottom()),
        left_rect.max,
    );

    // Breadcrumb header at top of the right panel: hidden when bare (since "Settings" is already
    // anchored in the sidebar), and shows clickable "Settings / <Section>" when a section is open.
    let crumb_y = header_rect.center().y;
    if let Some(section) = view.active_section {
        let settings_label = "Settings";
        let settings_font = FontId::proportional(14.5);
        let settings_galley = ui.painter().layout_no_wrap(
            settings_label.to_owned(),
            settings_font.clone(),
            palette.text,
        );
        let settings_rect = Rect::from_min_size(
            Pos2::new(header_rect.left() + 20.0, crumb_y - 14.0),
            Vec2::new(settings_galley.size().x + 16.0, 28.0),
        );
        let settings_resp = ui.interact(
            settings_rect,
            Id::new("settings_breadcrumb_root"),
            Sense::click(),
        );
        let crumb_pressed = settings_resp.is_pointer_button_down_on();
        let crumb_fx = theme::PressFx::new(ui.ctx(), &settings_resp);
        if settings_resp.hovered() || crumb_pressed {
            ui.painter().rect_filled(
                crumb_fx.scaled_rect(settings_rect),
                CornerRadius::same(7),
                if crumb_pressed {
                    theme::mix(palette.hover, palette.text, 0.12)
                } else {
                    palette.hover
                },
            );
        }
        crumb_fx.paint_fill(ui.painter(), settings_rect, CornerRadius::same(7), palette);
        crumb_fx.paint_pulse(ui.painter(), settings_rect, CornerRadius::same(7), palette);
        ui.painter().text(
            Pos2::new(settings_rect.left() + 8.0, crumb_y),
            Align2::LEFT_CENTER,
            settings_label,
            settings_font,
            if settings_resp.hovered() || crumb_pressed {
                palette.text
            } else {
                palette.muted
            },
        );
        if settings_resp.clicked() {
            actions.push(SettingsAction::SelectSection(None));
        }
        settings_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Back to sections");

        let slash_x = settings_rect.right() + 6.0;
        ui.painter().text(
            Pos2::new(slash_x, crumb_y),
            Align2::LEFT_CENTER,
            "/",
            FontId::proportional(14.5),
            palette.faint,
        );
        ui.painter().text(
            Pos2::new(slash_x + 16.0, crumb_y),
            Align2::LEFT_CENTER,
            section.label(),
            FontId::proportional(14.5),
            palette.text,
        );
    }

    // Inner Settings close 'X' button in the top-right corner with a tiny ring around it.
    let close_rect = Rect::from_center_size(
        Pos2::new(header_rect.right() - 28.0, crumb_y),
        Vec2::splat(28.0),
    );
    let close_resp = ui.interact(close_rect, Id::new("settings_modal_close"), Sense::click());
    let close_hovered = close_resp.hovered();
    let close_pressed = close_resp.is_pointer_button_down_on();
    let close_fx = theme::PressFx::new(ui.ctx(), &close_resp);
    if close_hovered || close_pressed {
        ui.painter().circle_filled(
            close_rect.center(),
            12.0 * close_fx.scale(),
            if close_pressed {
                theme::mix(palette.hover, palette.text, 0.12)
            } else {
                palette.hover
            },
        );
    }
    if close_fx.press > 0.001 || close_fx.pulse > 0.001 {
        ui.painter().circle_filled(
            close_rect.center(),
            12.0 * close_fx.scale(),
            close_fx.fill(palette),
        );
    }
    // Tiny ring around the 'X'.
    ui.painter().circle_stroke(
        close_rect.center(),
        11.5 * close_fx.scale(),
        Stroke::new(
            1.15_f32,
            if close_hovered || close_pressed {
                theme::rgba_mix(palette.text, 150)
            } else {
                theme::rgba_mix(palette.muted, 95)
            },
        ),
    );
    paint_tiny_x(
        ui.painter(),
        close_rect.center(),
        4.2 * close_fx.scale(),
        if close_hovered || close_pressed {
            palette.text
        } else {
            palette.muted
        },
    );
    close_fx.paint_pulse(
        ui.painter(),
        Rect::from_center_size(close_rect.center(), Vec2::splat(24.0)),
        CornerRadius::same(12),
        palette,
    );
    if close_resp.clicked() {
        actions.push(SettingsAction::Close);
    }
    close_resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Close settings (Esc)");

    // Outer rounded border drawn after left_rect so all four corners wrap seamlessly.
    ui.painter().rect_stroke(
        modal_rect,
        CornerRadius::same(18),
        Stroke::new(1.0_f32, palette.modal_border),
        StrokeKind::Inside,
    );

    // Left section list (General/Look & Feel, Browsing/Data, About pinned at bottom).
    draw_settings_sidebar(ui, sections_rect, palette, view.active_section, &mut actions);

    // Right pane: bare when no section selected, otherwise the active section UI.
    match view.active_section {
        None => draw_bare_landing(ui.painter(), right_rect, palette, view.logo),
        Some(SettingsSection::Appearance) => {
            draw_appearance_section(ui, right_rect, palette, view.theme_mode, &mut actions);
        }
        Some(SettingsSection::Sidebar) => {
            draw_sidebar_section(ui, right_rect, palette, view, &mut actions);
        }
        Some(SettingsSection::Keybinds) => {
            draw_keybinds_section(ui, right_rect, palette, view, &mut actions);
        }
        Some(SettingsSection::SearchEngines) => {
            draw_search_engines_section(ui, right_rect, palette, view, &mut actions);
        }
        Some(SettingsSection::History) => {
            draw_history_section(ui, right_rect, palette, view, &mut actions);
        }
        Some(SettingsSection::Downloads) => {
            draw_downloads_section(ui, right_rect, palette, view, &mut actions);
        }
        Some(SettingsSection::Permissions) => {
            draw_permissions_section(ui, right_rect, palette, view, &mut actions);
        }
        Some(SettingsSection::Privacy) => {
            draw_privacy_section(ui, right_rect, palette, view, &mut actions);
        }
        Some(SettingsSection::About) => {
            draw_about_section(ui, right_rect, palette, view, &mut actions);
        }
    }

    if let Some(request) = view.pending_clear {
        draw_clear_confirmation(ui, screen, palette, request, &mut actions);
    }

    actions
}

fn draw_settings_sidebar(
    ui: &mut egui::Ui,
    rect: Rect,
    palette: &Palette,
    active: Option<SettingsSection>,
    actions: &mut Vec<SettingsAction>,
) {
    let pad = 12.0;
    let row_h = 34.0;
    let mut y = rect.top() + 14.0;

    // Group 1 label
    ui.painter().text(
        Pos2::new(rect.left() + pad + 10.0, y + 6.0),
        Align2::LEFT_CENTER,
        "GENERAL",
        FontId::proportional(10.5),
        palette.faint,
    );
    y += 20.0;

    for section in &SettingsSection::TOP_SECTIONS[..4] {
        y = draw_section_row(ui, rect, pad, y, row_h, *section, active == Some(*section), palette, actions);
    }

    y += 14.0;
    ui.painter().text(
        Pos2::new(rect.left() + pad + 10.0, y + 6.0),
        Align2::LEFT_CENTER,
        "BROWSING & DATA",
        FontId::proportional(10.5),
        palette.faint,
    );
    y += 20.0;

    for section in &SettingsSection::TOP_SECTIONS[4..] {
        y = draw_section_row(ui, rect, pad, y, row_h, *section, active == Some(*section), palette, actions);
    }

    // About pinned at the bottom with a subtle divider above it.
    let about_y = rect.bottom() - pad - row_h;
    ui.painter().line_segment(
        [
            Pos2::new(rect.left() + pad + 6.0, about_y - 10.0),
            Pos2::new(rect.right() - pad - 6.0, about_y - 10.0),
        ],
        Stroke::new(1.0_f32, palette.card_border),
    );
    draw_section_row(
        ui,
        rect,
        pad,
        about_y,
        row_h,
        SettingsSection::About,
        active == Some(SettingsSection::About),
        palette,
        actions,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_section_row(
    ui: &mut egui::Ui,
    sidebar: Rect,
    pad: f32,
    y: f32,
    row_h: f32,
    section: SettingsSection,
    selected: bool,
    palette: &Palette,
    actions: &mut Vec<SettingsAction>,
) -> f32 {
    let row = Rect::from_min_size(
        Pos2::new(sidebar.left() + pad, y),
        Vec2::new(sidebar.width() - pad * 2.0, row_h),
    );
    let resp = ui.interact(row, Id::new(("settings_nav", section.label())), Sense::click());
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let fx = theme::PressFx::new(ui.ctx(), &resp);
    if selected {
        ui.painter()
            .rect_filled(row, CornerRadius::same(9), palette.active);
    } else if hovered || pressed {
        ui.painter()
            .rect_filled(row, CornerRadius::same(9), palette.hover);
    }
    fx.paint_fill(ui.painter(), row, CornerRadius::same(9), palette);
    fx.paint_pulse(ui.painter(), row, CornerRadius::same(9), palette);
    paint_section_icon(
        ui.painter(),
        Pos2::new(row.left() + 18.0, row.center().y),
        section,
        if selected || hovered || pressed {
            palette.text
        } else {
            palette.muted
        },
    );
    ui.painter().text(
        Pos2::new(row.left() + 36.0, row.center().y),
        Align2::LEFT_CENTER,
        section.label(),
        FontId::proportional(13.5),
        if selected || hovered || pressed {
            palette.text
        } else {
            palette.muted
        },
    );
    if resp.clicked() {
        actions.push(SettingsAction::SelectSection(Some(section)));
    }
    let _ = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    y + row_h + 3.0
}

fn draw_bare_landing(
    painter: &egui::Painter,
    rect: Rect,
    palette: &Palette,
    logo: Option<egui::TextureId>,
) {
    let center = rect.center();
    if let Some(tex) = logo {
        let logo_rect = Rect::from_center_size(center, Vec2::splat(44.0));
        painter.image(
            tex,
            logo_rect,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::from_rgba_unmultiplied(
                255,
                255,
                255,
                if palette.is_light { 120 } else { 70 },
            ),
        );
    }
}

fn section_scroll(
    ui: &mut egui::Ui,
    rect: Rect,
    salt: &str,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let inner = rect.shrink2(Vec2::new(28.0, 22.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(inner);
    egui::ScrollArea::vertical()
        .id_salt(salt)
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            ui.set_max_width(inner.width().min(920.0));
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 12.0);
            add_contents(ui);
        });
}

fn settings_card(ui: &mut egui::Ui, palette: &Palette, add_contents: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(palette.card)
        .stroke(Stroke::new(1.0_f32, palette.card_border))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui);
        });
}

fn toggle_switch(ui: &mut egui::Ui, id: Id, on: bool, palette: &Palette) -> bool {
    let size = Vec2::new(42.0, 24.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let anim = ui
        .ctx()
        .animate_bool_with_time(id, on, 0.14);
    let fx = theme::PressFx::new(ui.ctx(), &resp);
    let scale = fx.scale();
    let visual = Rect::from_center_size(rect.center(), size * scale);
    let off_fill = if palette.is_light {
        Color32::from_rgba_unmultiplied(0, 0, 0, 56)
    } else {
        Color32::from_rgba_unmultiplied(255, 255, 255, 62)
    };
    let bg = lerp_color(off_fill, palette.blue, anim);
    ui.painter().rect_filled(
        visual,
        CornerRadius::same((visual.height() * 0.5).round() as u8),
        bg,
    );
    if fx.press > 0.001 || fx.pulse > 0.001 {
        ui.painter().rect_filled(
            visual,
            CornerRadius::same((visual.height() * 0.5).round() as u8),
            theme::rgba_mix(
                palette.text,
                (54.0 * fx.press + 30.0 * fx.pulse * fx.pulse) as u8,
            ),
        );
    }
    let knob_x = visual.left() + 12.0 * scale + anim * (visual.width() - 24.0 * scale);
    ui.painter().circle_filled(
        Pos2::new(knob_x, visual.center().y),
        9.0 * scale,
        Color32::WHITE,
    );
    fx.paint_pulse(
        ui.painter(),
        Rect::from_center_size(rect.center(), size),
        CornerRadius::same(12),
        palette,
    );
    let clicked = resp.clicked();
    let _ = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    clicked
}

fn pill_button(
    ui: &mut egui::Ui,
    label: &str,
    palette: &Palette,
    danger: bool,
    primary: bool,
) -> egui::Response {
    let font = FontId::proportional(12.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), palette.text);
    let size = Vec2::new(galley.size().x + 24.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let fx = theme::PressFx::new(ui.ctx(), &resp);
    let visual = fx.scaled_rect(rect);
    let (fill, stroke_col, text_col) = if primary {
        (
            if pressed {
                theme::mix(palette.accent, Color32::BLACK, 0.18)
            } else if hovered {
                theme::mix(palette.accent, Color32::BLACK, 0.1)
            } else {
                palette.accent
            },
            Color32::TRANSPARENT,
            palette.on_accent,
        )
    } else if danger {
        (
            if pressed {
                theme::rgba_mix(palette.danger, 68)
            } else if hovered {
                theme::rgba_mix(palette.danger, 48)
            } else {
                theme::rgba_mix(palette.danger, 26)
            },
            theme::rgba_mix(palette.danger, 95),
            palette.danger,
        )
    } else {
        (
            if pressed {
                theme::mix(palette.active, palette.text, 0.1)
            } else if hovered {
                palette.active
            } else {
                palette.hover
            },
            palette.card_border,
            palette.text,
        )
    };
    ui.painter().rect(
        visual,
        CornerRadius::same(8),
        fill,
        Stroke::new(1.0_f32, stroke_col),
        StrokeKind::Inside,
    );
    if fx.press > 0.001 || fx.pulse > 0.001 {
        ui.painter().rect_filled(
            visual,
            CornerRadius::same(8),
            theme::rgba_mix(
                palette.text,
                (48.0 * fx.press + 28.0 * fx.pulse * fx.pulse) as u8,
            ),
        );
    }
    fx.paint_pulse(ui.painter(), rect, CornerRadius::same(8), palette);
    ui.painter()
        .text(visual.center(), Align2::CENTER_CENTER, label, font, text_col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn draw_appearance_section(
    ui: &mut egui::Ui,
    rect: Rect,
    palette: &Palette,
    current: ThemeMode,
    actions: &mut Vec<SettingsAction>,
) {
    section_scroll(ui, rect, "settings_appearance_scroll", |ui| {
        ui.label(
            egui::RichText::new("Theme")
                .size(16.0)
                .strong()
                .color(palette.text),
        );

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            for (mode, title, bg_swatch, card_swatch, bar_swatch) in [
                (
                    ThemeMode::Dark,
                    "Dark",
                    Color32::from_rgb(0x0F, 0x0F, 0x11),
                    Color32::from_rgb(0x1B, 0x1B, 0x1E),
                    Color32::from_rgb(0x2D, 0x30, 0x3A),
                ),
                (
                    ThemeMode::Light,
                    "Light",
                    Color32::from_rgb(0xF7, 0xF7, 0xF9),
                    Color32::from_rgb(0xFF, 0xFF, 0xFF),
                    Color32::from_rgb(0xDC, 0xDF, 0xE8),
                ),
            ] {
                let selected = current == mode;
                let (card_rect, resp) =
                    ui.allocate_exact_size(Vec2::new(190.0, 122.0), Sense::click());
                let hovered = resp.hovered();
                let pressed = resp.is_pointer_button_down_on();
                let fx = theme::PressFx::new(ui.ctx(), &resp);
                let draw_rect = fx.scaled_rect(card_rect);
                ui.painter().rect(
                    draw_rect,
                    CornerRadius::same(14),
                    palette.card,
                    Stroke::new(
                        if selected { 2.0_f32 } else { 1.0_f32 },
                        if selected {
                            palette.blue
                        } else if pressed || hovered {
                            palette.field_focus
                        } else {
                            palette.card_border
                        },
                    ),
                    StrokeKind::Inside,
                );
                fx.paint_fill(ui.painter(), draw_rect, CornerRadius::same(14), palette);
                fx.paint_pulse(ui.painter(), card_rect, CornerRadius::same(14), palette);
                // Mini preview of browser chrome.
                let preview = Rect::from_min_size(
                    draw_rect.min + Vec2::new(12.0, 12.0),
                    Vec2::new(draw_rect.width() - 24.0, 66.0),
                );
                ui.painter()
                    .rect_filled(preview, CornerRadius::same(8), bg_swatch);
                let side_bar = Rect::from_min_max(
                    Pos2::new(preview.right() - 46.0, preview.top() + 6.0),
                    Pos2::new(preview.right() - 6.0, preview.bottom() - 6.0),
                );
                ui.painter()
                    .rect_filled(side_bar, CornerRadius::same(5), bar_swatch);
                let addr = Rect::from_min_max(
                    Pos2::new(preview.left() + 8.0, preview.top() + 8.0),
                    Pos2::new(side_bar.left() - 8.0, preview.top() + 20.0),
                );
                ui.painter()
                    .rect_filled(addr, CornerRadius::same(4), card_swatch);

                ui.painter().text(
                    Pos2::new(draw_rect.left() + 14.0, draw_rect.bottom() - 20.0),
                    Align2::LEFT_CENTER,
                    title,
                    FontId::proportional(13.5),
                    palette.text,
                );
                if selected {
                    ui.painter().circle_filled(
                        Pos2::new(draw_rect.right() - 20.0, draw_rect.bottom() - 20.0),
                        5.5,
                        palette.blue,
                    );
                }
                if resp.clicked() {
                    actions.push(SettingsAction::SetTheme(mode));
                }
                let _ = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
        });
    });
}

fn draw_sidebar_section(
    ui: &mut egui::Ui,
    rect: Rect,
    palette: &Palette,
    view: &SettingsViewContext<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    section_scroll(ui, rect, "settings_sidebar_scroll", |ui| {
        ui.label(
            egui::RichText::new("Sidebar")
                .size(16.0)
                .strong()
                .color(palette.text),
        );

        settings_card(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Left-leaning sidebar")
                        .size(13.5)
                        .strong()
                        .color(palette.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let is_left = view.sidebar_side == SidebarSide::Left;
                    if toggle_switch(ui, Id::new("settings_sidebar_side_toggle"), is_left, palette)
                    {
                        actions.push(SettingsAction::SetSidebarSide(if is_left {
                            SidebarSide::Right
                        } else {
                            SidebarSide::Left
                        }));
                    }
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(if is_left { "Left" } else { "Right" })
                            .size(12.0)
                            .color(palette.muted),
                    );
                });
            });
        });

        settings_card(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Show sidebar")
                        .size(13.5)
                        .strong()
                        .color(palette.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if toggle_switch(
                        ui,
                        Id::new("settings_sidebar_visible_toggle"),
                        view.sidebar_visible,
                        palette,
                    ) {
                        actions.push(SettingsAction::SetSidebarVisible(!view.sidebar_visible));
                    }
                });
            });
        });

        settings_card(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Compact tab rows")
                        .size(13.5)
                        .strong()
                        .color(palette.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if toggle_switch(
                        ui,
                        Id::new("settings_compact_tabs_toggle"),
                        view.compact_tabs,
                        palette,
                    ) {
                        actions.push(SettingsAction::SetCompactTabs(!view.compact_tabs));
                    }
                });
            });
        });

        settings_card(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Show bookmarks bar")
                        .size(13.5)
                        .strong()
                        .color(palette.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if toggle_switch(
                        ui,
                        Id::new("settings_bookmarks_bar_toggle"),
                        view.bookmarks_bar_visible,
                        palette,
                    ) {
                        actions.push(SettingsAction::SetBookmarksBarVisible(
                            !view.bookmarks_bar_visible,
                        ));
                    }
                });
            });
        });

        settings_card(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Reopen last session on startup")
                        .size(13.5)
                        .strong()
                        .color(palette.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let reopen = view.startup_behavior == StartupBehavior::ReopenLastSession;
                    if toggle_switch(
                        ui,
                        Id::new("settings_startup_reopen_toggle"),
                        reopen,
                        palette,
                    ) {
                        actions.push(SettingsAction::SetStartupBehavior(if reopen {
                            StartupBehavior::StartFresh
                        } else {
                            StartupBehavior::ReopenLastSession
                        }));
                    }
                });
            });
        });
    });
}

fn draw_keybinds_section(
    ui: &mut egui::Ui,
    rect: Rect,
    palette: &Palette,
    view: &SettingsViewContext<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    section_scroll(ui, rect, "settings_keybinds_scroll", |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Keybinds")
                    .size(16.0)
                    .strong()
                    .color(palette.text),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if view.keybinds.any_customized()
                    && pill_button(ui, "Reset all", palette, true, false).clicked()
                {
                    actions.push(SettingsAction::ResetAllKeybinds);
                }
            });
        });
        ui.label(
            egui::RichText::new("Click a shortcut, then press the new keys. Press Esc to cancel.")
                .size(12.0)
                .color(palette.muted),
        );
        if let Some(error) = view.keybind_error {
            ui.label(
                egui::RichText::new(error)
                    .size(12.0)
                    .color(palette.danger),
            );
        }

        settings_card(ui, palette, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for action in KeybindAction::ALL {
                let (row_rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), 36.0),
                    Sense::hover(),
                );
                let capturing = view.keybind_capture == Some(action);
                let painter = ui.painter().clone();
                painter.text(
                    Pos2::new(row_rect.left() + 4.0, row_rect.center().y),
                    Align2::LEFT_CENTER,
                    action.label(),
                    FontId::proportional(13.0),
                    palette.text,
                );

                let chord_rect = Rect::from_min_size(
                    Pos2::new(row_rect.right() - 132.0, row_rect.top() + 4.0),
                    Vec2::new(128.0, 28.0),
                );
                let resp = ui.interact(
                    chord_rect,
                    Id::new(("keybind_chord", action.label())),
                    Sense::click(),
                );
                let hovered = resp.hovered();
                let pressed = resp.is_pointer_button_down_on();
                painter.rect(
                    chord_rect,
                    CornerRadius::same(8),
                    if capturing {
                        theme::rgba_mix(palette.blue, 34)
                    } else if hovered || pressed {
                        palette.active
                    } else {
                        palette.hover
                    },
                    Stroke::new(
                        1.0_f32,
                        if capturing {
                            theme::rgba_mix(palette.blue, 150)
                        } else {
                            palette.card_border
                        },
                    ),
                    StrokeKind::Inside,
                );
                let chord_label = if capturing {
                    "Press keys…".to_owned()
                } else {
                    view.keybinds.chord(action).display()
                };
                painter.text(
                    chord_rect.center(),
                    Align2::CENTER_CENTER,
                    chord_label,
                    FontId::proportional(12.0),
                    if capturing {
                        palette.blue
                    } else if hovered || pressed {
                        palette.text
                    } else {
                        palette.muted
                    },
                );
                if resp.clicked() {
                    actions.push(if capturing {
                        SettingsAction::CancelKeybindCapture
                    } else {
                        SettingsAction::StartKeybindCapture(action)
                    });
                }
                let _ = resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Click, then press the new shortcut");

                if view.keybinds.is_customized(action) && !capturing {
                    let reset_rect = Rect::from_min_size(
                        Pos2::new(chord_rect.left() - 62.0, row_rect.top() + 6.0),
                        Vec2::new(56.0, 24.0),
                    );
                    let reset_resp = ui.interact(
                        reset_rect,
                        Id::new(("keybind_reset", action.label())),
                        Sense::click(),
                    );
                    if reset_resp.hovered() {
                        painter.rect_filled(reset_rect, CornerRadius::same(6), palette.hover);
                    }
                    painter.text(
                        reset_rect.center(),
                        Align2::CENTER_CENTER,
                        "Reset",
                        FontId::proportional(11.0),
                        if reset_resp.hovered() {
                            palette.text
                        } else {
                            palette.muted
                        },
                    );
                    if reset_resp.clicked() {
                        actions.push(SettingsAction::ResetKeybind(action));
                    }
                    let _ = reset_resp
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text(format!(
                            "Restore default ({})",
                            action.default_chord().display()
                        ));
                }
            }
        });
    });
}

fn draw_search_engines_section(
    ui: &mut egui::Ui,
    rect: Rect,
    palette: &Palette,
    view: &mut SettingsViewContext<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    section_scroll(ui, rect, "settings_engines_scroll", |ui| {
        ui.label(
            egui::RichText::new("Search Engines")
                .size(16.0)
                .strong()
                .color(palette.text),
        );

        settings_card(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Address bar search suggestions")
                        .size(13.5)
                        .strong()
                        .color(palette.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if toggle_switch(
                        ui,
                        Id::new("settings_search_suggestions_toggle"),
                        view.search_suggestions_enabled,
                        palette,
                    ) {
                        actions.push(SettingsAction::SetSearchSuggestionsEnabled(
                            !view.search_suggestions_enabled,
                        ));
                    }
                });
            });
        });

        settings_card(ui, palette, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            for (idx, engine) in [
                SearchEngine::Google,
                SearchEngine::DuckDuckGo,
                SearchEngine::Bing,
                SearchEngine::Brave,
            ]
            .into_iter()
            .enumerate()
            {
                let choice = EngineChoice::from_builtin(engine);
                let is_default = view.default_engine == &choice;
                let row_h = 40.0;
                let (row_rect, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::click());
                let hovered = resp.hovered();
                let pressed = resp.is_pointer_button_down_on();
                let fx = theme::PressFx::new(ui.ctx(), &resp);
                if is_default {
                    ui.painter()
                        .rect_filled(row_rect, CornerRadius::same(9), palette.active);
                } else if hovered || pressed {
                    ui.painter()
                        .rect_filled(row_rect, CornerRadius::same(9), palette.hover);
                }
                fx.paint_fill(ui.painter(), row_rect, CornerRadius::same(9), palette);
                fx.paint_pulse(ui.painter(), row_rect, CornerRadius::same(9), palette);
                let logo = if idx < 3 { view.engine_logos[idx] } else { None };
                crate::paint_engine_icon(
                    ui.painter(),
                    fx.icon_rect(
                        Pos2::new(row_rect.left() + 22.0, row_rect.center().y),
                        20.0,
                    ),
                    engine,
                    logo,
                );
                ui.painter().text(
                    Pos2::new(row_rect.left() + 44.0, row_rect.center().y),
                    Align2::LEFT_CENTER,
                    engine.label(),
                    FontId::proportional(13.5),
                    palette.text,
                );
                if is_default {
                    paint_badge(
                        ui.painter(),
                        Pos2::new(row_rect.right() - 14.0, row_rect.center().y),
                        "Default",
                        palette.blue,
                    );
                }
                if resp.clicked() {
                    actions.push(SettingsAction::SetDefaultEngine(choice));
                }
                let _ = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
            }

            if !view.custom_engines.is_empty() {
                ui.add_space(4.0);
                let sep = ui.available_rect_before_wrap();
                ui.painter().line_segment(
                    [
                        Pos2::new(sep.left(), sep.top()),
                        Pos2::new(sep.right(), sep.top()),
                    ],
                    Stroke::new(1.0_f32, palette.card_border),
                );
                ui.add_space(4.0);
            }

            for engine in view.custom_engines {
                let choice = EngineChoice::Custom(engine.id.clone());
                let is_default = view.default_engine == &choice;
                let (row_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.0), Sense::hover());
                let del_rect = Rect::from_center_size(
                    Pos2::new(row_rect.right() - 18.0, row_rect.center().y),
                    Vec2::splat(24.0),
                );
                let select_rect = Rect::from_min_max(
                    row_rect.min,
                    Pos2::new(del_rect.left() - 6.0, row_rect.bottom()),
                );
                let select_resp = ui.interact(
                    select_rect,
                    Id::new(("custom_engine_select", &engine.id)),
                    Sense::click(),
                );
                let select_hovered = select_resp.hovered();
                let select_pressed = select_resp.is_pointer_button_down_on();
                let select_fx = theme::PressFx::new(ui.ctx(), &select_resp);
                if is_default {
                    ui.painter()
                        .rect_filled(row_rect, CornerRadius::same(9), palette.active);
                } else if select_hovered || select_pressed {
                    ui.painter()
                        .rect_filled(row_rect, CornerRadius::same(9), palette.hover);
                }
                select_fx.paint_fill(ui.painter(), row_rect, CornerRadius::same(9), palette);
                select_fx.paint_pulse(ui.painter(), row_rect, CornerRadius::same(9), palette);
                ui.painter().text(
                    Pos2::new(row_rect.left() + 14.0, row_rect.center().y - 7.0),
                    Align2::LEFT_CENTER,
                    &engine.name,
                    FontId::proportional(13.5),
                    palette.text,
                );
                ui.painter().text(
                    Pos2::new(row_rect.left() + 14.0, row_rect.center().y + 9.0),
                    Align2::LEFT_CENTER,
                    crate::truncate(&engine.url_template, 56),
                    FontId::proportional(11.0),
                    palette.faint,
                );
                if is_default {
                    paint_badge(
                        ui.painter(),
                        Pos2::new(del_rect.left() - 12.0, row_rect.center().y),
                        "Default",
                        palette.blue,
                    );
                }
                let del_resp = ui.interact(
                    del_rect,
                    Id::new(("custom_engine_del", &engine.id)),
                    Sense::click(),
                );
                let del_hovered = del_resp.hovered();
                let del_pressed = del_resp.is_pointer_button_down_on();
                let del_fx = theme::PressFx::new(ui.ctx(), &del_resp);
                if del_hovered || del_pressed {
                    ui.painter().rect_filled(
                        del_rect,
                        CornerRadius::same(6),
                        theme::rgba_mix(palette.danger, if del_pressed { 58 } else { 40 }),
                    );
                }
                del_fx.paint_fill(ui.painter(), del_rect, CornerRadius::same(6), palette);
                del_fx.paint_pulse(ui.painter(), del_rect, CornerRadius::same(6), palette);
                paint_tiny_x(
                    ui.painter(),
                    del_rect.center(),
                    3.8 * del_fx.scale(),
                    if del_hovered || del_pressed {
                        palette.danger
                    } else {
                        palette.muted
                    },
                );
                if select_resp.clicked() {
                    actions.push(SettingsAction::SetDefaultEngine(choice));
                }
                if del_resp.clicked() {
                    actions.push(SettingsAction::RemoveCustomEngine(engine.id.clone()));
                }
                let _ = select_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                let _ = del_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Remove engine");
            }
        });

        settings_card(ui, palette, |ui| {
            ui.label(
                egui::RichText::new("Add custom search engine")
                    .size(13.5)
                    .strong()
                    .color(palette.text),
            );
            ui.label(
                egui::RichText::new("Use %s or {query} where the search term goes.")
                    .size(12.0)
                    .color(palette.muted),
            );
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::singleline(view.new_engine_name)
                    .hint_text("Name (e.g. Kagi)")
                    .desired_width(ui.available_width())
                    .margin(egui::Margin::symmetric(10, 8)),
            );
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(view.new_engine_url)
                    .hint_text("URL (e.g. https://kagi.com/search?q=%s)")
                    .desired_width(ui.available_width())
                    .margin(egui::Margin::symmetric(10, 8)),
            );
            if let Some(error) = view.new_engine_error {
                ui.add_space(2.0);
                ui.label(egui::RichText::new(error).size(12.0).color(palette.danger));
            }
            ui.add_space(6.0);
            if pill_button(ui, "Add engine", palette, false, true).clicked() {
                actions.push(SettingsAction::AddCustomEngine {
                    name: view.new_engine_name.clone(),
                    url_template: view.new_engine_url.clone(),
                });
            }
        });
    });
}

fn draw_history_section(
    ui: &mut egui::Ui,
    rect: Rect,
    palette: &Palette,
    view: &mut SettingsViewContext<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    section_scroll(ui, rect, "settings_history_scroll", |ui| {
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("History")
                    .size(16.0)
                    .strong()
                    .color(palette.text),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !view.history.is_empty()
                    && pill_button(ui, "Clear all", palette, true, false).clicked()
                {
                    actions.push(SettingsAction::RequestClearHistory);
                }
            });
        });

        ui.add(
            egui::TextEdit::singleline(view.history_filter)
                .hint_text("Filter history by title, URL, or search query…")
                .desired_width(ui.available_width())
                .margin(egui::Margin::symmetric(10, 8)),
        );

        let filter = view.history_filter.trim().to_ascii_lowercase();
        let filtered: Vec<&HistoryEntry> = view
            .history
            .iter()
            .rev()
            .filter(|entry| {
                filter.is_empty()
                    || entry.title.to_ascii_lowercase().contains(&filter)
                    || entry.url.to_ascii_lowercase().contains(&filter)
                    || entry
                        .query
                        .as_deref()
                        .is_some_and(|q| q.to_ascii_lowercase().contains(&filter))
            })
            .collect();

        if filtered.is_empty() {
            settings_card(ui, palette, |ui| {
                ui.label(
                    egui::RichText::new(if view.history.is_empty() {
                        "No browsing or search history yet."
                    } else {
                        "No history entries match your filter."
                    })
                    .size(13.0)
                    .color(palette.muted),
                );
            });
            return;
        }

        settings_card(ui, palette, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            for entry in filtered {
                let (row_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), Sense::hover());
                let del_rect = Rect::from_center_size(
                    Pos2::new(row_rect.right() - 18.0, row_rect.center().y),
                    Vec2::splat(24.0),
                );
                let open_rect = Rect::from_min_max(
                    row_rect.min,
                    Pos2::new(del_rect.left() - 6.0, row_rect.bottom()),
                );
                let open_resp =
                    ui.interact(open_rect, Id::new(("history_open", entry.id)), Sense::click());
                let open_hovered = open_resp.hovered();
                let open_pressed = open_resp.is_pointer_button_down_on();
                let open_fx = theme::PressFx::new(ui.ctx(), &open_resp);
                if open_hovered || open_pressed {
                    ui.painter()
                        .rect_filled(row_rect, CornerRadius::same(8), palette.hover);
                }
                open_fx.paint_fill(ui.painter(), row_rect, CornerRadius::same(8), palette);
                open_fx.paint_pulse(ui.painter(), row_rect, CornerRadius::same(8), palette);

                let headline = if let Some(query) = &entry.query {
                    format!("Search: {query}")
                } else if !entry.title.trim().is_empty() {
                    entry.title.clone()
                } else {
                    crate::compact_address(&entry.url)
                };
                ui.painter().text(
                    Pos2::new(row_rect.left() + 12.0, row_rect.center().y - 8.0),
                    Align2::LEFT_CENTER,
                    crate::truncate(&headline, 62),
                    FontId::proportional(13.0),
                    palette.text,
                );
                let sub = format!(
                    "{}  ·  {}",
                    crate::compact_address(&entry.url),
                    format_relative_time(entry.visited_at)
                );
                ui.painter().text(
                    Pos2::new(row_rect.left() + 12.0, row_rect.center().y + 9.0),
                    Align2::LEFT_CENTER,
                    crate::truncate(&sub, 68),
                    FontId::proportional(11.0),
                    palette.faint,
                );

                let del_resp =
                    ui.interact(del_rect, Id::new(("history_del", entry.id)), Sense::click());
                let del_hovered = del_resp.hovered();
                let del_pressed = del_resp.is_pointer_button_down_on();
                let del_fx = theme::PressFx::new(ui.ctx(), &del_resp);
                if del_hovered || del_pressed {
                    ui.painter().rect_filled(
                        del_rect,
                        CornerRadius::same(6),
                        theme::rgba_mix(palette.danger, if del_pressed { 54 } else { 36 }),
                    );
                }
                del_fx.paint_fill(ui.painter(), del_rect, CornerRadius::same(6), palette);
                del_fx.paint_pulse(ui.painter(), del_rect, CornerRadius::same(6), palette);
                paint_tiny_x(
                    ui.painter(),
                    del_rect.center(),
                    3.6 * del_fx.scale(),
                    if del_hovered || del_pressed {
                        palette.danger
                    } else {
                        palette.faint
                    },
                );

                if open_resp.clicked() {
                    actions.push(SettingsAction::OpenHistoryUrl(entry.url.clone()));
                }
                if del_resp.clicked() {
                    actions.push(SettingsAction::DeleteHistoryEntry(entry.id));
                }
                let _ = open_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(&entry.url);
                let _ = del_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Remove from history");
            }
        });
    });
}

fn draw_downloads_section(
    ui: &mut egui::Ui,
    rect: Rect,
    palette: &Palette,
    view: &SettingsViewContext<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    section_scroll(ui, rect, "settings_downloads_scroll", |ui| {
        let has_finished = view
            .downloads
            .iter()
            .any(|d| d.state != DownloadState::InProgress);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Downloads")
                    .size(16.0)
                    .strong()
                    .color(palette.text),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if has_finished
                    && pill_button(ui, "Clear finished", palette, false, false).clicked()
                {
                    actions.push(SettingsAction::ClearFinishedDownloads);
                }
            });
        });
        ui.label(
            egui::RichText::new(format!("Saving to {}", view.download_dir))
                .size(12.0)
                .color(palette.faint),
        );

        if view.downloads.is_empty() {
            settings_card(ui, palette, |ui| {
                ui.label(
                    egui::RichText::new("No downloads.")
                        .size(13.0)
                        .color(palette.muted),
                );
            });
            return;
        }

        // Single unified list ordered strictly: Current (top) -> Failed -> Done.
        let ordered = sorted_download_indices(view.downloads);
        settings_card(ui, palette, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            for index in ordered {
                let item = &view.downloads[index];
                let row_h = if item.state == DownloadState::InProgress {
                    60.0
                } else {
                    50.0
                };
                let (row_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), row_h), Sense::hover());
                ui.painter().rect_filled(
                    row_rect,
                    CornerRadius::same(9),
                    if palette.is_light {
                        Color32::from_rgba_unmultiplied(0, 0, 0, 8)
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 6)
                    },
                );

                let (status_label, status_color) = match item.state {
                    DownloadState::InProgress => ("Current", palette.blue),
                    DownloadState::Failed => ("Failed", palette.danger),
                    DownloadState::Done => ("Done", palette.success),
                };

                let right_btn_rect = Rect::from_center_size(
                    Pos2::new(row_rect.right() - 18.0, row_rect.top() + 22.0),
                    Vec2::splat(24.0),
                );
                let action_resp = ui.interact(
                    right_btn_rect,
                    Id::new(("download_action", &item.guid)),
                    Sense::click(),
                );
                let action_hovered = action_resp.hovered();
                let action_pressed = action_resp.is_pointer_button_down_on();
                let action_fx = theme::PressFx::new(ui.ctx(), &action_resp);
                if action_hovered || action_pressed {
                    ui.painter().rect_filled(
                        right_btn_rect,
                        CornerRadius::same(6),
                        if action_pressed {
                            theme::mix(palette.hover, palette.text, 0.12)
                        } else {
                            palette.hover
                        },
                    );
                }
                action_fx.paint_fill(
                    ui.painter(),
                    right_btn_rect,
                    CornerRadius::same(6),
                    palette,
                );
                action_fx.paint_pulse(
                    ui.painter(),
                    right_btn_rect,
                    CornerRadius::same(6),
                    palette,
                );
                paint_tiny_x(
                    ui.painter(),
                    right_btn_rect.center(),
                    3.8 * action_fx.scale(),
                    if action_hovered || action_pressed {
                        palette.text
                    } else {
                        palette.muted
                    },
                );
                if action_resp.clicked() {
                    if item.state == DownloadState::InProgress {
                        actions.push(SettingsAction::CancelDownload(item.guid.clone()));
                    } else {
                        actions.push(SettingsAction::RemoveDownload(item.guid.clone()));
                    }
                }
                let _ = action_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(if item.state == DownloadState::InProgress {
                        "Cancel download"
                    } else {
                        "Remove from list"
                    });

                let mut badge_right = right_btn_rect.left() - 8.0;
                if item.state == DownloadState::Done
                    && let Some(path) = &item.path
                {
                    let open_rect = Rect::from_center_size(
                        Pos2::new(badge_right - 26.0, row_rect.top() + 22.0),
                        Vec2::new(48.0, 22.0),
                    );
                    let open_resp = ui.interact(
                        open_rect,
                        Id::new(("download_open", &item.guid)),
                        Sense::click(),
                    );
                    let open_hovered = open_resp.hovered();
                    let open_pressed = open_resp.is_pointer_button_down_on();
                    let open_fx = theme::PressFx::new(ui.ctx(), &open_resp);
                    let open_visual = open_fx.scaled_rect(open_rect);
                    ui.painter().rect_filled(
                        open_visual,
                        CornerRadius::same(6),
                        if open_pressed {
                            theme::mix(palette.active, palette.text, 0.1)
                        } else if open_hovered {
                            palette.active
                        } else {
                            palette.hover
                        },
                    );
                    open_fx.paint_fill(ui.painter(), open_visual, CornerRadius::same(6), palette);
                    open_fx.paint_pulse(ui.painter(), open_rect, CornerRadius::same(6), palette);
                    ui.painter().text(
                        open_visual.center(),
                        Align2::CENTER_CENTER,
                        "Open",
                        FontId::proportional(11.0),
                        if open_hovered || open_pressed {
                            palette.text
                        } else {
                            palette.muted
                        },
                    );
                    if open_resp.clicked() {
                        actions.push(SettingsAction::OpenDownloadPath(path.clone()));
                    }
                    let _ = open_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    badge_right = open_rect.left() - 8.0;
                }

                paint_badge(
                    ui.painter(),
                    Pos2::new(badge_right, row_rect.top() + 22.0),
                    status_label,
                    status_color,
                );

                ui.painter().text(
                    Pos2::new(row_rect.left() + 12.0, row_rect.top() + 18.0),
                    Align2::LEFT_CENTER,
                    crate::truncate(&item.filename, 48),
                    FontId::proportional(13.0),
                    palette.text,
                );

                let detail = match item.state {
                    DownloadState::InProgress => {
                        if item.total_bytes > 0 {
                            format!(
                                "{} / {}",
                                format_bytes(item.received_bytes),
                                format_bytes(item.total_bytes)
                            )
                        } else {
                            format!("{} downloaded", format_bytes(item.received_bytes))
                        }
                    }
                    DownloadState::Failed => item
                        .error
                        .clone()
                        .unwrap_or_else(|| "Download failed or canceled".into()),
                    DownloadState::Done => {
                        let size = if item.total_bytes > 0 {
                            item.total_bytes
                        } else {
                            item.received_bytes
                        };
                        format!(
                            "{}  ·  {}",
                            format_bytes(size),
                            format_relative_time(item.started_at)
                        )
                    }
                };
                ui.painter().text(
                    Pos2::new(row_rect.left() + 12.0, row_rect.top() + 36.0),
                    Align2::LEFT_CENTER,
                    crate::truncate(&detail, 64),
                    FontId::proportional(11.0),
                    palette.faint,
                );

                if item.state == DownloadState::InProgress {
                    let bar = Rect::from_min_max(
                        Pos2::new(row_rect.left() + 12.0, row_rect.bottom() - 10.0),
                        Pos2::new(row_rect.right() - 12.0, row_rect.bottom() - 6.0),
                    );
                    ui.painter()
                        .rect_filled(bar, CornerRadius::same(2), palette.active);
                    let pct = if item.total_bytes > 0 {
                        (item.received_bytes as f32 / item.total_bytes as f32).clamp(0.03, 1.0)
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
    });
}

fn draw_permissions_section(
    ui: &mut egui::Ui,
    rect: Rect,
    palette: &Palette,
    view: &SettingsViewContext<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    section_scroll(ui, rect, "settings_permissions_scroll", |ui| {
        ui.label(
            egui::RichText::new("Permissions")
                .size(16.0)
                .strong()
                .color(palette.text),
        );

        // Default permission behavior card.
        settings_card(ui, palette, |ui| {
            ui.label(
                egui::RichText::new("Default site permissions")
                    .size(13.5)
                    .strong()
                    .color(palette.text),
            );
            ui.add_space(4.0);
            for perm in SitePermission::ALL {
                let current = view.permission_defaults.get(perm);
                let choices: &[PermissionDecision] = if perm == SitePermission::Downloads {
                    &[
                        PermissionDecision::Ask,
                        PermissionDecision::Allow,
                        PermissionDecision::Block,
                    ]
                } else {
                    &[PermissionDecision::Ask, PermissionDecision::Block]
                };
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(perm.label())
                            .size(13.0)
                            .strong()
                            .color(palette.text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        for &choice in choices.iter().rev() {
                            let active = current == choice;
                            let btn = ui.add(
                                egui::Button::new(
                                    egui::RichText::new(choice.label())
                                        .size(11.5)
                                        .color(if active {
                                            palette.on_accent
                                        } else {
                                            palette.muted
                                        }),
                                )
                                .fill(if active {
                                    palette.accent
                                } else {
                                    palette.hover
                                })
                                .corner_radius(CornerRadius::same(7)),
                            );
                            if btn.clicked() && !active {
                                actions.push(SettingsAction::SetDefaultPermission {
                                    permission: perm,
                                    decision: choice,
                                });
                            }
                        }
                    });
                });
                ui.add_space(4.0);
            }
        });

        // Per-site overrides card.
        let mut origins: Vec<&String> = view
            .site_permissions
            .iter()
            .filter(|(_, map)| !map.is_empty())
            .map(|(origin, _)| origin)
            .collect();
        origins.sort();

        settings_card(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Per-site overrides")
                        .size(13.5)
                        .strong()
                        .color(palette.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !origins.is_empty()
                        && pill_button(ui, "Reset all", palette, true, false).clicked()
                    {
                        actions.push(SettingsAction::ResetAllSitePermissions);
                    }
                });
            });
            if origins.is_empty() {
                ui.label(
                    egui::RichText::new("No site-specific permissions.")
                        .size(12.0)
                        .color(palette.muted),
                );
                return;
            }
            for origin in origins {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(origin)
                            .size(12.5)
                            .strong()
                            .color(palette.text),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let reset_btn = ui.add(
                            egui::Button::new(
                                egui::RichText::new("Reset")
                                    .size(11.0)
                                    .color(palette.muted),
                            )
                            .fill(palette.hover)
                            .corner_radius(CornerRadius::same(6)),
                        );
                        if reset_btn.clicked() {
                            actions.push(SettingsAction::ResetSitePermissions(origin.clone()));
                        }
                    });
                });
                if let Some(map) = view.site_permissions.get(origin) {
                    let mut pairs: Vec<(SitePermission, PermissionDecision)> =
                        map.iter().map(|(&k, &v)| (k, v)).collect();
                    pairs.sort_by_key(|(k, _)| *k);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for (perm, decision) in pairs {
                            let color = match decision {
                                PermissionDecision::Allow => palette.success,
                                PermissionDecision::Block => palette.danger,
                                PermissionDecision::Ask => palette.muted,
                            };
                            let label = format!("{}: {}", perm.label(), decision.label());
                            let btn = ui.add(
                                egui::Button::new(
                                    egui::RichText::new(label).size(11.5).color(color),
                                )
                                .fill(theme::rgba_mix(color, 26))
                                .stroke(Stroke::new(1.0_f32, theme::rgba_mix(color, 95)))
                                .corner_radius(CornerRadius::same(7)),
                            );
                            if btn.clicked() {
                                let next = match decision {
                                    PermissionDecision::Allow => PermissionDecision::Block,
                                    PermissionDecision::Block => PermissionDecision::Ask,
                                    PermissionDecision::Ask => PermissionDecision::Allow,
                                };
                                actions.push(SettingsAction::SetSitePermission {
                                    origin: origin.clone(),
                                    permission: perm,
                                    decision: next,
                                });
                            }
                            let _ = btn.on_hover_text("Click to cycle Allow / Block / Ask");
                        }
                    });
                }
            }
        });
    });
}

fn draw_privacy_section(
    ui: &mut egui::Ui,
    rect: Rect,
    palette: &Palette,
    view: &SettingsViewContext<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    section_scroll(ui, rect, "settings_privacy_scroll", |ui| {
        ui.label(
            egui::RichText::new("Privacy")
                .size(16.0)
                .strong()
                .color(palette.text),
        );

        // Storage encryption status card (OS keyring envelope encryption).
        settings_card(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Local data encryption")
                        .size(13.5)
                        .strong()
                        .color(palette.text),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (label, color) = if view.storage_error.is_some() {
                        ("Attention", palette.danger)
                    } else if view.vault_status.is_persistent() {
                        ("Protected", palette.success)
                    } else {
                        ("Memory only", palette.muted)
                    };
                    let (r, _) = ui.allocate_exact_size(Vec2::new(86.0, 20.0), Sense::hover());
                    paint_badge(ui.painter(), Pos2::new(r.right(), r.center().y), label, color);
                });
            });
            let summary = if view.storage_error.is_some() {
                "Read/write paused: saved data was left untouched.".to_owned()
            } else {
                view.vault_status.summary()
            };
            ui.label(
                egui::RichText::new(summary)
                    .size(12.5)
                    .color(if view.storage_error.is_some() {
                        palette.danger
                    } else {
                        palette.muted
                    }),
            );
            if let Some(error) = view.storage_error {
                ui.label(
                    egui::RichText::new(format!("Storage error: {error}"))
                        .size(11.5)
                        .color(palette.danger),
                );
            }
        });

        // Encrypted DNS (Cloudflare Firefox DoH resolver, encrypted-only mode).
        settings_card(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Encrypted DNS (Cloudflare)")
                            .size(13.5)
                            .strong()
                            .color(palette.text),
                    );
                    ui.label(
                        egui::RichText::new(format!("Encrypted-only mode via {CLOUDFLARE_DOH_URL} with no plaintext fallback."))
                            .size(12.0)
                            .color(palette.muted),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if toggle_switch(
                        ui,
                        Id::new("settings_doh_toggle"),
                        view.doh_enabled,
                        palette,
                    ) {
                        actions.push(SettingsAction::SetDohEnabled(!view.doh_enabled));
                    }
                });
            });
            let note = if view.doh_enabled != view.doh_active_on_launch {
                "Restart Crow to apply this DNS setting."
            } else if view.doh_active_on_launch {
                "Configured at Chromium launch. Encrypted DNS does not hide destination IP addresses or guarantee ECH on every site."
            } else {
                "Currently off (uses system DNS). Encrypted DNS does not hide destination IP addresses or guarantee ECH on every site."
            };
            ui.label(
                egui::RichText::new(note)
                    .size(11.5)
                    .color(if view.doh_enabled != view.doh_active_on_launch {
                        palette.blue
                    } else {
                        palette.faint
                    }),
            );
        });

        // History quick clear.
        settings_card(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Crow browsing history")
                            .size(13.5)
                            .strong()
                            .color(palette.text),
                    );
                    let count = view.history.len();
                    ui.label(
                        egui::RichText::new(if count == 1 {
                            "1 saved entry in Crow".to_owned()
                        } else {
                            format!("{count} saved entries in Crow")
                        })
                        .size(12.0)
                        .color(palette.muted),
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !view.history.is_empty()
                        && pill_button(ui, "Clear history", palette, true, false).clicked()
                    {
                        actions.push(SettingsAction::RequestClearHistory);
                    }
                });
            });
        });

        // Cookies and site data card. Cookie details are never shown.
        settings_card(ui, palette, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Cookies & site data")
                            .size(13.5)
                            .strong()
                            .color(palette.text),
                    );
                    let subtitle = if view.cookies_loading {
                        "Refreshing browser data…".to_owned()
                    } else if view.cookies.is_empty() {
                        "No cookies stored by Chromium.".to_owned()
                    } else {
                        format!("{} cookies stored by Chromium", view.cookies.len())
                    };
                    ui.label(egui::RichText::new(subtitle).size(12.0).color(palette.muted));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !view.cookies_loading
                        && pill_button(ui, "Clear site data", palette, true, false).clicked()
                    {
                        actions.push(SettingsAction::RequestClearSiteData);
                    }
                });
            });
            ui.label(
                egui::RichText::new("Clears cookies, cache, and site storage. Saved passwords stay.")
                    .size(11.5)
                    .color(palette.faint),
            );
        });
    });
}

fn draw_clear_confirmation(
    ui: &mut egui::Ui,
    screen: Rect,
    palette: &Palette,
    request: ClearRequest,
    actions: &mut Vec<SettingsAction>,
) {
    ui.painter().rect_filled(
        screen,
        CornerRadius::ZERO,
        Color32::from_rgba_unmultiplied(0, 0, 0, if palette.is_light { 80 } else { 120 }),
    );
    let dialog_rect = Rect::from_center_size(screen.center(), Vec2::new(430.0, 178.0));
    let backdrop = ui.interact(screen, Id::new("clear_confirm_backdrop"), Sense::click());
    if backdrop.clicked()
        && backdrop
            .interact_pointer_pos()
            .is_some_and(|pos| !dialog_rect.contains(pos))
    {
        actions.push(SettingsAction::CancelClear);
    }
    ui.painter().rect_filled(
        dialog_rect.translate(Vec2::new(0.0, 8.0)).expand(8.0),
        CornerRadius::same(22),
        Color32::from_rgba_unmultiplied(0, 0, 0, if palette.is_light { 18 } else { 55 }),
    );
    ui.painter().rect(
        dialog_rect,
        CornerRadius::same(16),
        palette.modal_surface,
        Stroke::new(1.0_f32, palette.modal_border),
        StrokeKind::Inside,
    );
    let _dialog_shield = ui.interact(dialog_rect, Id::new("clear_confirm_shield"), Sense::click());

    let (title, body, confirm_label) = match request {
        ClearRequest::History => (
            "Clear Crow browsing history?",
            "This removes every saved history entry in Crow. Open tabs stay open; Chromium's separate profile history is not changed.",
            "Clear history",
        ),
        ClearRequest::SiteData => (
            "Clear cookies and site data?",
            "This removes cookies, cache, and site storage for sites Crow knows about. Sites will sign you out; saved passwords stay.",
            "Clear site data",
        ),
    };
    ui.painter().text(
        Pos2::new(dialog_rect.left() + 24.0, dialog_rect.top() + 34.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(16.0),
        palette.text,
    );
    let body_galley = ui.painter().layout(
        body.to_owned(),
        FontId::proportional(12.5),
        palette.muted,
        dialog_rect.width() - 48.0,
    );
    ui.painter().galley(
        Pos2::new(dialog_rect.left() + 24.0, dialog_rect.top() + 58.0),
        body_galley,
        palette.muted,
    );

    let confirm_w = 128.0;
    let cancel_w = 86.0;
    let btn_h = 34.0;
    let btn_y = dialog_rect.bottom() - 22.0 - btn_h;
    let confirm_rect = Rect::from_min_size(
        Pos2::new(dialog_rect.right() - 24.0 - confirm_w, btn_y),
        Vec2::new(confirm_w, btn_h),
    );
    let cancel_rect = Rect::from_min_size(
        Pos2::new(confirm_rect.left() - 10.0 - cancel_w, btn_y),
        Vec2::new(cancel_w, btn_h),
    );

    let cancel_resp = ui.interact(cancel_rect, Id::new("clear_confirm_cancel"), Sense::click());
    let cancel_pressed = cancel_resp.is_pointer_button_down_on();
    let cancel_fx = theme::PressFx::new(ui.ctx(), &cancel_resp);
    let cancel_visual = cancel_fx.scaled_rect(cancel_rect);
    ui.painter().rect(
        cancel_visual,
        CornerRadius::same(9),
        if cancel_pressed {
            theme::mix(palette.active, palette.text, 0.1)
        } else if cancel_resp.hovered() {
            palette.active
        } else {
            palette.hover
        },
        Stroke::new(1.0_f32, palette.card_border),
        StrokeKind::Inside,
    );
    cancel_fx.paint_fill(ui.painter(), cancel_visual, CornerRadius::same(9), palette);
    cancel_fx.paint_pulse(ui.painter(), cancel_rect, CornerRadius::same(9), palette);
    ui.painter().text(
        cancel_visual.center(),
        Align2::CENTER_CENTER,
        "Cancel",
        FontId::proportional(12.5),
        palette.text,
    );
    if cancel_resp.clicked() {
        actions.push(SettingsAction::CancelClear);
    }
    let _ = cancel_resp.on_hover_cursor(egui::CursorIcon::PointingHand);

    let confirm_resp = ui.interact(confirm_rect, Id::new("clear_confirm_accept"), Sense::click());
    let confirm_pressed = confirm_resp.is_pointer_button_down_on();
    let confirm_fx = theme::PressFx::new(ui.ctx(), &confirm_resp);
    let confirm_visual = confirm_fx.scaled_rect(confirm_rect);
    let (fill, stroke_col) = if confirm_pressed {
        (theme::rgba_mix(palette.danger, 88), theme::rgba_mix(palette.danger, 200))
    } else if confirm_resp.hovered() {
        (theme::rgba_mix(palette.danger, 70), theme::rgba_mix(palette.danger, 170))
    } else {
        (theme::rgba_mix(palette.danger, 44), theme::rgba_mix(palette.danger, 110))
    };
    ui.painter().rect(
        confirm_visual,
        CornerRadius::same(9),
        fill,
        Stroke::new(1.0_f32, stroke_col),
        StrokeKind::Inside,
    );
    confirm_fx.paint_fill(
        ui.painter(),
        confirm_visual,
        CornerRadius::same(9),
        palette,
    );
    confirm_fx.paint_pulse(
        ui.painter(),
        confirm_rect,
        CornerRadius::same(9),
        palette,
    );
    ui.painter().text(
        confirm_visual.center(),
        Align2::CENTER_CENTER,
        confirm_label,
        FontId::proportional(12.5),
        palette.danger,
    );
    if confirm_resp.clicked() {
        actions.push(SettingsAction::ConfirmClear(request));
    }
    let _ = confirm_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
}

fn draw_about_section(
    ui: &mut egui::Ui,
    rect: Rect,
    palette: &Palette,
    view: &SettingsViewContext<'_>,
    actions: &mut Vec<SettingsAction>,
) {
    let center_x = rect.center().x;
    let center_y = rect.center().y - 68.0;
    if let Some(tex) = view.logo {
        let logo_rect = Rect::from_center_size(Pos2::new(center_x, center_y - 34.0), Vec2::splat(64.0));
        ui.painter().image(
            tex,
            logo_rect,
            Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    ui.painter().text(
        Pos2::new(center_x, center_y + 18.0),
        Align2::CENTER_CENTER,
        if cfg!(debug_assertions) {
            "Crow (Dev)"
        } else {
            "Crow"
        },
        FontId::proportional(20.0),
        palette.text,
    );
    ui.painter().text(
        Pos2::new(center_x, center_y + 42.0),
        Align2::CENTER_CENTER,
        concat!("Version ", env!("CARGO_PKG_VERSION")),
        FontId::proportional(12.5),
        palette.muted,
    );

    // Update status and manual check controls.
    let status_y = center_y + 74.0;
    let status_display = match view.update_status {
        UpdateCheckStatus::Idle => None,
        UpdateCheckStatus::Checking => Some(("Checking for updates…".to_owned(), palette.muted)),
        UpdateCheckStatus::UpToDate => Some(("Up to date".to_owned(), palette.success)),
        UpdateCheckStatus::Available(info) => Some((
            format!("Newer build available: v{}", info.version),
            palette.blue,
        )),
        UpdateCheckStatus::Failed(err) => Some((
            format!("Update check failed: {}", crate::truncate(err, 42)),
            palette.muted,
        )),
    };
    if let Some((status_text, status_color)) = status_display {
        ui.painter().text(
            Pos2::new(center_x, status_y),
            Align2::CENTER_CENTER,
            status_text,
            FontId::proportional(12.0),
            status_color,
        );
    }

    let update_btn_y = status_y + 30.0;
    if let UpdateCheckStatus::Available(info) = view.update_status {
        let open_rect = Rect::from_center_size(
            Pos2::new(center_x, update_btn_y),
            Vec2::new(152.0, 32.0),
        );
        let resp = ui.interact(open_rect, Id::new("about_open_update"), Sense::click());
        let fx = theme::PressFx::new(ui.ctx(), &resp);
        let vis = fx.scaled_rect(open_rect);
        ui.painter().rect_filled(
            vis,
            CornerRadius::same(9),
            if resp.hovered() {
                theme::mix(palette.blue, Color32::WHITE, 0.12)
            } else {
                palette.blue
            },
        );
        ui.painter().text(
            vis.center(),
            Align2::CENTER_CENTER,
            "View release",
            FontId::proportional(12.5),
            Color32::WHITE,
        );
        if resp.clicked() {
            actions.push(SettingsAction::OpenUpdateUrl(info.release_url.clone()));
        }
        let _ = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    } else {
        let checking = matches!(view.update_status, UpdateCheckStatus::Checking);
        let check_rect = Rect::from_center_size(
            Pos2::new(center_x, update_btn_y),
            Vec2::new(152.0, 32.0),
        );
        let resp = ui.interact(
            check_rect,
            Id::new("about_check_updates"),
            if checking { Sense::hover() } else { Sense::click() },
        );
        let fx = theme::PressFx::new(ui.ctx(), &resp);
        let vis = fx.scaled_rect(check_rect);
        ui.painter().rect(
            vis,
            CornerRadius::same(9),
            if resp.hovered() && !checking {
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
            if checking { "Checking…" } else { "Check for updates" },
            FontId::proportional(12.5),
            if checking { palette.muted } else { palette.text },
        );
        if resp.clicked() && !checking {
            actions.push(SettingsAction::CheckForUpdatesNow);
        }
        if !checking {
            let _ = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        }
    }

    let auto_rect = Rect::from_center_size(
        Pos2::new(center_x, update_btn_y + 38.0),
        Vec2::new(250.0, 28.0),
    );
    let mut auto_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(auto_rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    auto_ui.label(
        egui::RichText::new("Check for updates on launch")
            .size(12.0)
            .color(palette.muted),
    );
    auto_ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        if toggle_switch(
            ui,
            Id::new("settings_auto_update_toggle"),
            view.check_updates,
            palette,
        ) {
            actions.push(SettingsAction::SetCheckUpdates(!view.check_updates));
        }
    });
}

fn paint_badge(painter: &egui::Painter, right_center: Pos2, label: &str, color: Color32) {
    let font = FontId::proportional(10.5);
    let galley = painter.layout_no_wrap(label.to_owned(), font.clone(), color);
    let size = Vec2::new(galley.size().x + 14.0, 20.0);
    let rect = Rect::from_min_size(
        Pos2::new(right_center.x - size.x, right_center.y - size.y * 0.5),
        size,
    );
    painter.rect(
        rect,
        CornerRadius::same(10),
        theme::rgba_mix(color, 28),
        Stroke::new(1.0_f32, theme::rgba_mix(color, 90)),
        StrokeKind::Inside,
    );
    painter.text(rect.center(), Align2::CENTER_CENTER, label, font, color);
}

fn paint_tiny_x(painter: &egui::Painter, center: Pos2, half: f32, color: Color32) {
    let stroke = Stroke::new(1.4_f32, color);
    painter.line_segment(
        [
            Pos2::new(center.x - half, center.y - half),
            Pos2::new(center.x + half, center.y + half),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(center.x + half, center.y - half),
            Pos2::new(center.x - half, center.y + half),
        ],
        stroke,
    );
}

fn paint_section_icon(
    painter: &egui::Painter,
    center: Pos2,
    section: SettingsSection,
    color: Color32,
) {
    let stroke = Stroke::new(1.3_f32, color);
    match section {
        SettingsSection::Appearance => {
            painter.circle_stroke(center, 5.5, stroke);
            painter.circle_filled(Pos2::new(center.x + 2.0, center.y), 2.3, color);
        }
        SettingsSection::Sidebar => {
            let r = Rect::from_center_size(center, Vec2::new(12.0, 10.0));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment(
                [Pos2::new(center.x + 2.0, r.top() + 1.0), Pos2::new(center.x + 2.0, r.bottom() - 1.0)],
                stroke,
            );
        }
        SettingsSection::Keybinds => {
            // Keyboard key with two dots.
            let r = Rect::from_center_size(center, Vec2::new(12.5, 9.0));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
            for dx in [-3.0_f32, 0.0, 3.0] {
                painter.circle_filled(Pos2::new(center.x + dx, center.y), 0.9, color);
            }
        }
        SettingsSection::SearchEngines => {
            painter.circle_stroke(Pos2::new(center.x - 1.2, center.y - 1.2), 4.0, stroke);
            painter.line_segment(
                [Pos2::new(center.x + 1.8, center.y + 1.8), Pos2::new(center.x + 5.2, center.y + 5.2)],
                stroke,
            );
        }
        SettingsSection::History => {
            painter.circle_stroke(center, 5.4, stroke);
            painter.line_segment([center, Pos2::new(center.x, center.y - 3.0)], stroke);
            painter.line_segment([center, Pos2::new(center.x + 2.6, center.y + 1.4)], stroke);
        }
        SettingsSection::Downloads => {
            painter.line_segment(
                [Pos2::new(center.x, center.y - 5.0), Pos2::new(center.x, center.y + 2.0)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x - 3.2, center.y - 0.8), Pos2::new(center.x, center.y + 2.4)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x + 3.2, center.y - 0.8), Pos2::new(center.x, center.y + 2.4)],
                stroke,
            );
            painter.line_segment(
                [Pos2::new(center.x - 5.0, center.y + 5.0), Pos2::new(center.x + 5.0, center.y + 5.0)],
                stroke,
            );
        }
        SettingsSection::Permissions => {
            // Crisp padlock icon for Permissions.
            let body = Rect::from_min_max(
                Pos2::new(center.x - 4.5, center.y - 0.5),
                Pos2::new(center.x + 4.5, center.y + 5.2),
            );
            painter.rect_stroke(body, CornerRadius::same(2), stroke, StrokeKind::Inside);
            let mut shackle = Vec::new();
            for step in 0..=10 {
                let angle = std::f32::consts::PI + std::f32::consts::PI * step as f32 / 10.0;
                shackle.push(Pos2::new(
                    center.x + 2.8 * angle.cos(),
                    center.y - 0.5 + 3.4 * angle.sin(),
                ));
            }
            painter.add(egui::Shape::line(shackle, stroke));
        }
        SettingsSection::Privacy => {
            let pts = vec![
                Pos2::new(center.x, center.y - 5.6),
                Pos2::new(center.x + 4.8, center.y - 3.6),
                Pos2::new(center.x + 4.2, center.y + 1.6),
                Pos2::new(center.x, center.y + 5.8),
                Pos2::new(center.x - 4.2, center.y + 1.6),
                Pos2::new(center.x - 4.8, center.y - 3.6),
            ];
            painter.add(egui::Shape::closed_line(pts, stroke));
        }
        SettingsSection::About => {
            painter.circle_stroke(center, 5.5, stroke);
            painter.circle_filled(Pos2::new(center.x, center.y - 2.4), 0.9, color);
            painter.line_segment(
                [Pos2::new(center.x, center.y - 0.4), Pos2::new(center.x, center.y + 3.4)],
                stroke,
            );
        }
    }
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, aa] = a.to_srgba_unmultiplied();
    let [br, bg, bb, ba] = b.to_srgba_unmultiplied();
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(l(ar, br), l(ag, bg), l(ab, bb), l(aa, ba))
}
