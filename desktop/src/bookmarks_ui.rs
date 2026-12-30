//! Bookmarks UI: bookmarks bar, address-bar bookmark editor popover,
//! and the responsive full-panel Bookmarks & Folders manager page.

use std::collections::HashMap;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Id, Layout, Pos2, Rect, Sense, Stroke,
    StrokeKind, Vec2,
};

use crate::{
    store::{
        Bookmark, DEFAULT_BOOKMARK_FOLDER, bookmark_folders, normalize_bookmark_folder,
        site_key_from_url,
    },
    theme::{self, Palette},
};

pub const BOOKMARKS_BAR_HEIGHT: f32 = 34.0;

#[derive(Clone, Debug)]
pub struct BookmarkEditorState {
    pub bookmark_id: u64,
    pub title: String,
    pub folder: String,
    pub anchor: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct BookmarksPageState {
    pub open: bool,
    /// `None` means "All Bookmarks", `Some(folder)` filters to that folder.
    pub selected_folder: Option<String>,
    pub search: String,
    pub add_open: bool,
    pub new_title: String,
    pub new_url: String,
    pub new_folder: String,
    pub add_error: Option<String>,
}

pub enum BookmarkAction {
    OpenUrl { url: String, new_tab: bool },
    OpenPage { folder: Option<String> },
    ClosePage,
    ToggleBar,
    SaveEdit { id: u64, title: String, folder: String },
    Delete(u64),
    AddNew { title: String, url: String, folder: String },
    CloseEditor,
    SelectFolder(Option<String>),
}

fn favicon_for_url(
    url: &str,
    favicons: &HashMap<String, egui::TextureId>,
) -> Option<egui::TextureId> {
    site_key_from_url(url).and_then(|host| favicons.get(&host).copied())
}

/// Renders the horizontal Bookmarks Bar along the top of the main panel.
pub fn draw_bookmarks_bar(
    ui: &mut egui::Ui,
    bar_rect: Rect,
    bookmarks: &[Bookmark],
    favicons: &HashMap<String, egui::TextureId>,
    palette: &Palette,
    interactive: bool,
) -> Vec<BookmarkAction> {
    let mut actions = Vec::new();

    ui.painter().line_segment(
        [
            Pos2::new(bar_rect.left() + 8.0, bar_rect.bottom()),
            Pos2::new(bar_rect.right() - 8.0, bar_rect.bottom()),
        ],
        Stroke::new(1.0_f32, palette.panel_border),
    );

    let all_btn_w = 86.0;
    let all_rect = Rect::from_center_size(
        Pos2::new(bar_rect.right() - 10.0 - all_btn_w * 0.5, bar_rect.center().y),
        Vec2::new(all_btn_w, 24.0),
    );
    let all_resp = ui.interact(
        all_rect,
        Id::new("crow_bookmarks_bar_all"),
        if interactive {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let all_hovered = interactive && all_resp.hovered();
    let all_fx = theme::PressFx::new(ui.ctx(), &all_resp);
    if all_hovered || all_resp.is_pointer_button_down_on() {
        ui.painter()
            .rect_filled(all_rect, CornerRadius::same(7), palette.hover);
    }
    all_fx.paint_fill(ui.painter(), all_rect, CornerRadius::same(7), palette);
    ui.painter().text(
        all_rect.center(),
        Align2::CENTER_CENTER,
        "Bookmarks",
        FontId::proportional(11.5),
        if all_hovered {
            palette.text
        } else {
            palette.muted
        },
    );
    if interactive && all_resp.clicked() {
        actions.push(BookmarkAction::OpenPage { folder: None });
    }
    if interactive {
        let _ = all_resp
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Open Bookmarks (Ctrl+Shift+O)");
    }

    let items_right = all_rect.left() - 8.0;
    let mut x = bar_rect.left() + 12.0;
    let cy = bar_rect.center().y;
    let font = FontId::proportional(12.0);

    let bar_items: Vec<&Bookmark> = bookmarks
        .iter()
        .filter(|bm| normalize_bookmark_folder(&bm.folder) == DEFAULT_BOOKMARK_FOLDER)
        .collect();

    for bm in bar_items {
        let label = crate::truncate(
            if bm.title.trim().is_empty() {
                &bm.url
            } else {
                &bm.title
            },
            22,
        );
        let galley = ui
            .painter()
            .layout_no_wrap(label.clone(), font.clone(), palette.text);
        let pill_w = (galley.size().x + 30.0).min(176.0);
        if x + pill_w > items_right {
            break;
        }
        let rect =
            Rect::from_center_size(Pos2::new(x + pill_w * 0.5, cy), Vec2::new(pill_w, 24.0));
        let resp = ui.interact(
            rect,
            Id::new(("crow_bm_bar_item", bm.id)),
            if interactive {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let hovered = interactive && resp.hovered();
        let fx = theme::PressFx::new(ui.ctx(), &resp);
        if hovered || resp.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(7), palette.hover);
        }
        fx.paint_fill(ui.painter(), rect, CornerRadius::same(7), palette);
        let icon_center = Pos2::new(rect.left() + 12.0, cy);
        if let Some(tex) = favicon_for_url(&bm.url, favicons) {
            ui.painter().image(
                tex,
                Rect::from_center_size(icon_center, Vec2::splat(13.0)),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else {
            paint_star_icon(
                ui.painter(),
                icon_center,
                4.8,
                true,
                if hovered { palette.blue } else { palette.muted },
            );
        }
        ui.painter().text(
            Pos2::new(rect.left() + 23.0, cy),
            Align2::LEFT_CENTER,
            label,
            font.clone(),
            if hovered {
                palette.text
            } else {
                theme::mix(palette.text, palette.muted, 0.18)
            },
        );
        if interactive {
            if resp.clicked() {
                actions.push(BookmarkAction::OpenUrl {
                    url: bm.url.clone(),
                    new_tab: false,
                });
            } else if resp.middle_clicked() {
                actions.push(BookmarkAction::OpenUrl {
                    url: bm.url.clone(),
                    new_tab: true,
                });
            }
            let _ = resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("{}\n{}", bm.title, bm.url));
        }
        x += pill_w + 4.0;
    }

    for folder in bookmark_folders(bookmarks) {
        if folder == DEFAULT_BOOKMARK_FOLDER {
            continue;
        }
        let label = crate::truncate(&folder, 18);
        let galley = ui
            .painter()
            .layout_no_wrap(label.clone(), font.clone(), palette.text);
        let pill_w = (galley.size().x + 30.0).min(156.0);
        if x + pill_w > items_right {
            break;
        }
        let rect =
            Rect::from_center_size(Pos2::new(x + pill_w * 0.5, cy), Vec2::new(pill_w, 24.0));
        let resp = ui.interact(
            rect,
            Id::new(("crow_bm_bar_folder", &folder)),
            if interactive {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let hovered = interactive && resp.hovered();
        let fx = theme::PressFx::new(ui.ctx(), &resp);
        ui.painter().rect(
            rect,
            CornerRadius::same(7),
            if hovered { palette.hover } else { palette.card },
            Stroke::new(1.0_f32, palette.card_border),
            StrokeKind::Inside,
        );
        fx.paint_fill(ui.painter(), rect, CornerRadius::same(7), palette);
        paint_folder_icon(
            ui.painter(),
            Pos2::new(rect.left() + 12.0, cy),
            5.2,
            if hovered { palette.text } else { palette.muted },
        );
        ui.painter().text(
            Pos2::new(rect.left() + 23.0, cy),
            Align2::LEFT_CENTER,
            label,
            font.clone(),
            if hovered { palette.text } else { palette.muted },
        );
        if interactive && resp.clicked() {
            actions.push(BookmarkAction::OpenPage {
                folder: Some(folder.clone()),
            });
        }
        if interactive {
            let _ = resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(format!("Open folder \"{folder}\""));
        }
        x += pill_w + 4.0;
    }

    actions
}

/// Floating popover anchored below the address-bar star button to edit or remove a bookmark.
pub fn draw_bookmark_editor(
    ui: &mut egui::Ui,
    screen: Rect,
    editor: &mut BookmarkEditorState,
    bookmarks: &[Bookmark],
    palette: &Palette,
) -> Vec<BookmarkAction> {
    let mut actions = Vec::new();
    let width = 286.0;
    let height = 212.0;
    let left = (editor.anchor.right() - width).clamp(
        screen.left() + 10.0,
        (screen.right() - width - 10.0).max(screen.left() + 10.0),
    );
    let top = (editor.anchor.bottom() + 8.0).clamp(
        screen.top() + 10.0,
        (screen.bottom() - height - 10.0).max(screen.top() + 10.0),
    );
    let rect = Rect::from_min_size(Pos2::new(left, top), Vec2::new(width, height));

    let pointer_pressed =
        ui.input(|i| i.pointer.primary_pressed() || i.pointer.secondary_pressed());
    let press_pos = ui.input(|i| i.pointer.interact_pos());
    let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
    if escape
        || (pointer_pressed
            && press_pos.is_some_and(|p| !rect.contains(p) && !editor.anchor.contains(p)))
    {
        actions.push(BookmarkAction::SaveEdit {
            id: editor.bookmark_id,
            title: editor.title.clone(),
            folder: editor.folder.clone(),
        });
        actions.push(BookmarkAction::CloseEditor);
        return actions;
    }

    ui.painter().rect_filled(
        rect.translate(Vec2::new(0.0, 5.0)).expand(3.0),
        CornerRadius::same(16),
        Color32::from_rgba_unmultiplied(0, 0, 0, 88),
    );
    ui.painter().rect(
        rect,
        CornerRadius::same(14),
        palette.modal_surface,
        Stroke::new(1.0_f32, palette.modal_border),
        StrokeKind::Inside,
    );
    let _shield = ui.interact(rect, Id::new("crow_bookmark_editor_shield"), Sense::click());

    let inner = rect.shrink2(Vec2::new(14.0, 12.0));
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::top_down(Align::Min)),
    );
    child.spacing_mut().item_spacing = Vec2::new(6.0, 8.0);
    child.label(
        egui::RichText::new("Bookmark saved")
            .size(13.5)
            .strong()
            .color(palette.text),
    );
    let title_resp = child.add(
        egui::TextEdit::singleline(&mut editor.title)
            .hint_text("Name")
            .desired_width(inner.width())
            .margin(egui::Margin::symmetric(8, 6)),
    );
    let folder_resp = child.add(
        egui::TextEdit::singleline(&mut editor.folder)
            .hint_text("Folder (e.g. Bookmarks Bar)")
            .desired_width(inner.width())
            .margin(egui::Margin::symmetric(8, 6)),
    );

    let folders = bookmark_folders(bookmarks);
    child.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
        for folder in folders.into_iter().take(4) {
            let active = normalize_bookmark_folder(&editor.folder) == folder;
            let btn = ui.add(
                egui::Button::new(
                    egui::RichText::new(crate::truncate(&folder, 14))
                        .size(11.0)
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
                .corner_radius(CornerRadius::same(6)),
            );
            if btn.clicked() {
                editor.folder = folder;
            }
        }
    });

    let enter_pressed = (title_resp.has_focus() || folder_resp.has_focus())
        && ui.input(|i| i.key_pressed(egui::Key::Enter));

    child.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let done = ui.add(
            egui::Button::new(
                egui::RichText::new("Done")
                    .size(12.0)
                    .color(palette.on_accent),
            )
            .fill(palette.accent)
            .corner_radius(CornerRadius::same(8)),
        );
        let remove = ui.add(
            egui::Button::new(
                egui::RichText::new("Remove")
                    .size(12.0)
                    .color(palette.danger),
            )
            .fill(theme::rgba_mix(palette.danger, 28))
            .stroke(Stroke::new(1.0_f32, theme::rgba_mix(palette.danger, 95)))
            .corner_radius(CornerRadius::same(8)),
        );
        if done.clicked() || enter_pressed {
            actions.push(BookmarkAction::SaveEdit {
                id: editor.bookmark_id,
                title: editor.title.clone(),
                folder: editor.folder.clone(),
            });
            actions.push(BookmarkAction::CloseEditor);
        }
        if remove.clicked() {
            actions.push(BookmarkAction::Delete(editor.bookmark_id));
            actions.push(BookmarkAction::CloseEditor);
        }
    });

    actions
}

/// Responsive full-panel Bookmarks & Folders manager page rendered inside `content`.
#[allow(clippy::too_many_arguments)]
pub fn draw_bookmarks_page(
    ui: &mut egui::Ui,
    content: Rect,
    state: &mut BookmarksPageState,
    bookmarks: &[Bookmark],
    favicons: &HashMap<String, egui::TextureId>,
    bookmarks_bar_visible: bool,
    palette: &Palette,
) -> Vec<BookmarkAction> {
    let mut actions = Vec::new();
    let folders = bookmark_folders(bookmarks);
    let two_column = content.width() >= 680.0;

    let main_rect = if two_column {
        let left_w = (content.width() * 0.24).clamp(184.0, 224.0);
        let left_rect = Rect::from_min_max(
            Pos2::new(content.left() + 8.0, content.top() + 8.0),
            Pos2::new(content.left() + 8.0 + left_w, content.bottom() - 8.0),
        );
        ui.painter().rect(
            left_rect,
            CornerRadius::same(12),
            palette.card,
            Stroke::new(1.0_f32, palette.card_border),
            StrokeKind::Inside,
        );
        let left_inner = left_rect.shrink2(Vec2::new(10.0, 12.0));
        let mut left_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(left_inner)
                .layout(Layout::top_down(Align::Min)),
        );
        left_ui.set_clip_rect(left_inner);
        left_ui.spacing_mut().item_spacing = Vec2::new(0.0, 4.0);
        left_ui.label(
            egui::RichText::new("FOLDERS")
                .size(10.5)
                .color(palette.faint),
        );
        left_ui.add_space(4.0);
        if folder_nav_row(
            &mut left_ui,
            "All Bookmarks",
            bookmarks.len(),
            state.selected_folder.is_none(),
            palette,
        ) {
            actions.push(BookmarkAction::SelectFolder(None));
        }
        for folder in &folders {
            let count = bookmarks
                .iter()
                .filter(|bm| normalize_bookmark_folder(&bm.folder) == *folder)
                .count();
            let selected = state.selected_folder.as_deref() == Some(folder.as_str());
            if folder_nav_row(&mut left_ui, folder, count, selected, palette) {
                actions.push(BookmarkAction::SelectFolder(Some(folder.clone())));
            }
        }
        Rect::from_min_max(
            Pos2::new(left_rect.right() + 20.0, content.top() + 10.0),
            Pos2::new(content.right() - 16.0, content.bottom() - 10.0),
        )
    } else {
        content.shrink2(Vec2::new(14.0, 10.0))
    };

    let mut right_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(main_rect)
            .layout(Layout::top_down(Align::Min)),
    );
    right_ui.set_clip_rect(main_rect);
    right_ui.spacing_mut().item_spacing = Vec2::new(8.0, 12.0);
    let col_w = main_rect.width().min(760.0);

    // Header row: heading on left, + Add / Bar toggle / Done cleanly aligned on right.
    right_ui.allocate_ui_with_layout(
        Vec2::new(col_w, 34.0),
        Layout::left_to_right(Align::Center),
        |ui| {
            let heading = state
                .selected_folder
                .as_deref()
                .unwrap_or("All Bookmarks");
            ui.label(
                egui::RichText::new(heading)
                    .size(18.0)
                    .strong()
                    .color(palette.text),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let done_btn = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new("Done")
                                .size(12.5)
                                .color(palette.text),
                        )
                        .fill(palette.hover)
                        .stroke(Stroke::new(1.0_f32, palette.card_border))
                        .corner_radius(CornerRadius::same(8)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if done_btn.clicked() {
                    actions.push(BookmarkAction::ClosePage);
                }

                let bar_btn = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(if bookmarks_bar_visible {
                                "Hide bar"
                            } else {
                                "Show bar"
                            })
                            .size(12.0)
                            .color(palette.muted),
                        )
                        .fill(palette.card)
                        .stroke(Stroke::new(1.0_f32, palette.card_border))
                        .corner_radius(CornerRadius::same(8)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if bar_btn.clicked() {
                    actions.push(BookmarkAction::ToggleBar);
                }

                let add_toggle = ui
                    .add(
                        egui::Button::new(
                            egui::RichText::new(if state.add_open { "Close" } else { "+ Add" })
                                .size(12.5)
                                .color(if state.add_open {
                                    palette.text
                                } else {
                                    palette.on_accent
                                }),
                        )
                        .fill(if state.add_open {
                            palette.active
                        } else {
                            palette.accent
                        })
                        .corner_radius(CornerRadius::same(8)),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                if add_toggle.clicked() {
                    state.add_open = !state.add_open;
                    state.add_error = None;
                }
            });
        },
    );

    // Compact horizontal folder chips in narrow single-column mode.
    if !two_column {
        right_ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
            let all_sel = state.selected_folder.is_none();
            if folder_chip(ui, &format!("All ({})", bookmarks.len()), all_sel, palette) {
                actions.push(BookmarkAction::SelectFolder(None));
            }
            for folder in &folders {
                let count = bookmarks
                    .iter()
                    .filter(|bm| normalize_bookmark_folder(&bm.folder) == *folder)
                    .count();
                let sel = state.selected_folder.as_deref() == Some(folder.as_str());
                if folder_chip(ui, &format!("{folder} ({count})"), sel, palette) {
                    actions.push(BookmarkAction::SelectFolder(Some(folder.clone())));
                }
            }
        });
    }

    // Search field spanning full column cleanly.
    right_ui.add(
        egui::TextEdit::singleline(&mut state.search)
            .hint_text("Search bookmarks by title, URL, or folder…")
            .desired_width(col_w)
            .margin(egui::Margin::symmetric(12, 9)),
    );

    // Collapsible responsive 2-row Add Bookmark form — never clips horizontally.
    if state.add_open {
        egui::Frame::new()
            .fill(palette.card)
            .stroke(Stroke::new(1.0_f32, palette.card_border))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(egui::Margin::symmetric(14, 12))
            .show(&mut right_ui, |ui| {
                ui.set_width((col_w - 28.0).max(200.0));
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                let inner_w = ui.available_width();
                let title_w = (inner_w * 0.56 - 4.0).max(100.0);
                let folder_w = (inner_w - title_w - 8.0).max(90.0);
                let mut enter_submit = false;
                ui.horizontal(|ui| {
                    let t = ui.add(
                        egui::TextEdit::singleline(&mut state.new_title)
                            .hint_text("Title")
                            .desired_width(title_w)
                            .margin(egui::Margin::symmetric(10, 7)),
                    );
                    let f = ui.add(
                        egui::TextEdit::singleline(&mut state.new_folder)
                            .hint_text(
                                state
                                    .selected_folder
                                    .as_deref()
                                    .unwrap_or(DEFAULT_BOOKMARK_FOLDER),
                            )
                            .desired_width(folder_w)
                            .margin(egui::Margin::symmetric(10, 7)),
                    );
                    if (t.has_focus() || f.has_focus())
                        && ui.input(|i| i.key_pressed(egui::Key::Enter))
                    {
                        enter_submit = true;
                    }
                });
                ui.horizontal(|ui| {
                    let btn_w = 88.0;
                    let url_w = (inner_w - btn_w - 10.0).max(120.0);
                    let u = ui.add(
                        egui::TextEdit::singleline(&mut state.new_url)
                            .hint_text("https://example.com")
                            .desired_width(url_w)
                            .margin(egui::Margin::symmetric(10, 7)),
                    );
                    if u.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        enter_submit = true;
                    }
                    let save_btn = ui
                        .add_sized(
                            Vec2::new(btn_w, 32.0),
                            egui::Button::new(
                                egui::RichText::new("Save")
                                    .size(12.5)
                                    .color(palette.on_accent),
                            )
                            .fill(palette.accent)
                            .corner_radius(CornerRadius::same(8)),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if save_btn.clicked() || enter_submit {
                        let folder = if state.new_folder.trim().is_empty() {
                            state
                                .selected_folder
                                .clone()
                                .unwrap_or_else(|| DEFAULT_BOOKMARK_FOLDER.to_owned())
                        } else {
                            state.new_folder.clone()
                        };
                        actions.push(BookmarkAction::AddNew {
                            title: state.new_title.clone(),
                            url: state.new_url.clone(),
                            folder,
                        });
                    }
                });
                if let Some(error) = &state.add_error {
                    ui.label(egui::RichText::new(error).size(11.5).color(palette.danger));
                }
            });
    }

    let filter = state.search.trim().to_ascii_lowercase();
    let visible: Vec<&Bookmark> = bookmarks
        .iter()
        .rev()
        .filter(|bm| {
            let folder_ok = state.selected_folder.as_deref().is_none_or(|folder| {
                normalize_bookmark_folder(&bm.folder) == folder
            });
            if !folder_ok {
                return false;
            }
            filter.is_empty()
                || bm.title.to_ascii_lowercase().contains(&filter)
                || bm.url.to_ascii_lowercase().contains(&filter)
                || bm.folder.to_ascii_lowercase().contains(&filter)
        })
        .collect();

    egui::ScrollArea::vertical()
        .id_salt("crow_bookmarks_page_scroll")
        .auto_shrink([false, false])
        .show(&mut right_ui, |ui| {
            ui.set_max_width(col_w);
            ui.spacing_mut().item_spacing = Vec2::new(0.0, 8.0);
            if visible.is_empty() {
                egui::Frame::new()
                    .fill(palette.card)
                    .stroke(Stroke::new(1.0_f32, palette.card_border))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::symmetric(24, 28))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.vertical_centered(|ui| {
                            let (icon_rect, _) =
                                ui.allocate_exact_size(Vec2::splat(40.0), Sense::hover());
                            ui.painter().circle_filled(
                                icon_rect.center(),
                                20.0,
                                theme::rgba_mix(palette.blue, 24),
                            );
                            paint_star_icon(
                                ui.painter(),
                                icon_rect.center(),
                                8.0,
                                false,
                                palette.blue,
                            );
                            ui.add_space(6.0);
                            ui.label(
                                egui::RichText::new(if bookmarks.is_empty() {
                                    "No bookmarks"
                                } else {
                                    "No matching bookmarks"
                                })
                                .size(15.0)
                                .strong()
                                .color(palette.text),
                            );
                            if bookmarks.is_empty() && !state.add_open {
                                ui.add_space(6.0);
                                if ui
                                    .add(
                                        egui::Button::new(
                                            egui::RichText::new("+ Add bookmark")
                                                .size(12.5)
                                                .color(palette.on_accent),
                                        )
                                        .fill(palette.accent)
                                        .corner_radius(CornerRadius::same(8)),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                {
                                    state.add_open = true;
                                }
                            }
                        });
                    });
                return;
            }
            for bm in visible {
                let (row_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::hover());
                let del_rect = Rect::from_center_size(
                    Pos2::new(row_rect.right() - 18.0, row_rect.center().y),
                    Vec2::splat(26.0),
                );
                let new_tab_rect = Rect::from_center_size(
                    Pos2::new(del_rect.left() - 36.0, row_rect.center().y),
                    Vec2::new(58.0, 24.0),
                );
                let open_rect = Rect::from_min_max(
                    row_rect.min,
                    Pos2::new(new_tab_rect.left() - 8.0, row_rect.bottom()),
                );
                let open_resp =
                    ui.interact(open_rect, Id::new(("bm_page_open", bm.id)), Sense::click());
                let hovered = open_resp.hovered();
                let fx = theme::PressFx::new(ui.ctx(), &open_resp);
                ui.painter().rect(
                    row_rect,
                    CornerRadius::same(11),
                    if hovered { palette.hover } else { palette.card },
                    Stroke::new(1.0_f32, palette.card_border),
                    StrokeKind::Inside,
                );
                fx.paint_fill(ui.painter(), row_rect, CornerRadius::same(11), palette);

                let icon_center = Pos2::new(row_rect.left() + 20.0, row_rect.center().y);
                if let Some(tex) = favicon_for_url(&bm.url, favicons) {
                    ui.painter().image(
                        tex,
                        Rect::from_center_size(icon_center, Vec2::splat(16.0)),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    paint_star_icon(ui.painter(), icon_center, 5.5, true, palette.blue);
                }

                let text_avail = (open_rect.right() - (row_rect.left() + 40.0)).max(60.0);
                let max_title_chars = ((text_avail / 7.4).floor() as usize).max(12);
                let display_title = if bm.title.trim().is_empty() {
                    crate::compact_address(&bm.url)
                } else {
                    bm.title.clone()
                };
                ui.painter().text(
                    Pos2::new(row_rect.left() + 38.0, row_rect.center().y - 8.5),
                    Align2::LEFT_CENTER,
                    crate::truncate(&display_title, max_title_chars),
                    FontId::proportional(13.5),
                    palette.text,
                );
                let sub = format!("{}  ·  {}", bm.folder, crate::compact_address(&bm.url));
                ui.painter().text(
                    Pos2::new(row_rect.left() + 38.0, row_rect.center().y + 9.0),
                    Align2::LEFT_CENTER,
                    crate::truncate(&sub, max_title_chars + 8),
                    FontId::proportional(11.0),
                    palette.faint,
                );
                if open_resp.clicked() {
                    actions.push(BookmarkAction::OpenUrl {
                        url: bm.url.clone(),
                        new_tab: false,
                    });
                } else if open_resp.middle_clicked() {
                    actions.push(BookmarkAction::OpenUrl {
                        url: bm.url.clone(),
                        new_tab: true,
                    });
                }
                let _ = open_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(&bm.url);

                let nt_resp = ui.interact(
                    new_tab_rect,
                    Id::new(("bm_page_newtab", bm.id)),
                    Sense::click(),
                );
                if nt_resp.hovered() {
                    ui.painter()
                        .rect_filled(new_tab_rect, CornerRadius::same(6), palette.active);
                }
                ui.painter().text(
                    new_tab_rect.center(),
                    Align2::CENTER_CENTER,
                    "New tab",
                    FontId::proportional(11.0),
                    if nt_resp.hovered() {
                        palette.text
                    } else {
                        palette.muted
                    },
                );
                if nt_resp.clicked() {
                    actions.push(BookmarkAction::OpenUrl {
                        url: bm.url.clone(),
                        new_tab: true,
                    });
                }
                let _ = nt_resp.on_hover_cursor(egui::CursorIcon::PointingHand);

                let del_resp =
                    ui.interact(del_rect, Id::new(("bm_page_del", bm.id)), Sense::click());
                if del_resp.hovered() {
                    ui.painter().rect_filled(
                        del_rect,
                        CornerRadius::same(6),
                        theme::rgba_mix(palette.danger, 40),
                    );
                }
                ui.painter().text(
                    del_rect.center(),
                    Align2::CENTER_CENTER,
                    "×",
                    FontId::proportional(15.0),
                    if del_resp.hovered() {
                        palette.danger
                    } else {
                        palette.faint
                    },
                );
                if del_resp.clicked() {
                    actions.push(BookmarkAction::Delete(bm.id));
                }
                let _ = del_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Delete bookmark");
            }
        });

    actions
}

fn folder_chip(ui: &mut egui::Ui, label: &str, selected: bool, palette: &Palette) -> bool {
    let resp = ui
        .add(
            egui::Button::new(
                egui::RichText::new(label)
                    .size(12.0)
                    .color(if selected {
                        palette.on_accent
                    } else {
                        palette.muted
                    }),
            )
            .fill(if selected {
                palette.accent
            } else {
                palette.card
            })
            .stroke(Stroke::new(1.0_f32, palette.card_border))
            .corner_radius(CornerRadius::same(8)),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.clicked()
}

fn folder_nav_row(
    ui: &mut egui::Ui,
    label: &str,
    count: usize,
    selected: bool,
    palette: &Palette,
) -> bool {
    let (rect, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());
    let hovered = resp.hovered();
    if selected {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), palette.active);
    } else if hovered {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), palette.hover);
    }
    paint_folder_icon(
        ui.painter(),
        Pos2::new(rect.left() + 14.0, rect.center().y),
        5.5,
        if selected || hovered {
            palette.text
        } else {
            palette.muted
        },
    );
    ui.painter().text(
        Pos2::new(rect.left() + 27.0, rect.center().y),
        Align2::LEFT_CENTER,
        crate::truncate(label, 16),
        FontId::proportional(13.0),
        if selected || hovered {
            palette.text
        } else {
            palette.muted
        },
    );
    ui.painter().text(
        Pos2::new(rect.right() - 10.0, rect.center().y),
        Align2::RIGHT_CENTER,
        count.to_string(),
        FontId::proportional(11.0),
        palette.faint,
    );
    let clicked = resp.clicked();
    let _ = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    clicked
}

pub fn paint_star_icon(
    painter: &egui::Painter,
    center: Pos2,
    radius: f32,
    filled: bool,
    color: Color32,
) {
    let inner = radius * 0.44;
    let mut points = Vec::with_capacity(10);
    for i in 0..10 {
        let r = if i % 2 == 0 { radius } else { inner };
        let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * std::f32::consts::PI / 5.0;
        points.push(Pos2::new(
            center.x + r * angle.cos(),
            center.y + r * angle.sin(),
        ));
    }
    if filled {
        let mut mesh = egui::Mesh::default();
        let center_idx = mesh.vertices.len() as u32;
        mesh.colored_vertex(center, color);
        for p in &points {
            mesh.colored_vertex(*p, color);
        }
        let n = points.len() as u32;
        for i in 0..n {
            mesh.add_triangle(
                center_idx,
                center_idx + 1 + i,
                center_idx + 1 + ((i + 1) % n),
            );
        }
        painter.add(egui::Shape::mesh(mesh));
    } else {
        painter.add(egui::Shape::closed_line(
            points,
            Stroke::new(1.2_f32, color),
        ));
    }
}

pub fn paint_folder_icon(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let s = radius / 6.0;
    let pts = vec![
        Pos2::new(center.x - 6.0 * s, center.y - 4.5 * s),
        Pos2::new(center.x - 1.5 * s, center.y - 4.5 * s),
        Pos2::new(center.x, center.y - 2.6 * s),
        Pos2::new(center.x + 6.0 * s, center.y - 2.6 * s),
        Pos2::new(center.x + 6.0 * s, center.y + 4.5 * s),
        Pos2::new(center.x - 6.0 * s, center.y + 4.5 * s),
    ];
    painter.add(egui::Shape::closed_line(pts, Stroke::new(1.15_f32, color)));
}
