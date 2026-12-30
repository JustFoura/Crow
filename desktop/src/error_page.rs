//! Native Crow error and offline page classification and rendering.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2,
};
use serde::{Deserialize, Serialize};

use crate::theme::{self, Palette};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageLoadError {
    pub url: String,
    pub error_code: String,
    pub is_offline: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorCopy {
    pub headline: &'static str,
    pub detail: String,
    pub is_offline: bool,
}

pub enum ErrorPageAction {
    Retry(String),
    GoBack,
}

pub fn is_offline_error_code(code: &str) -> bool {
    let upper = code.to_ascii_uppercase();
    upper.contains("ERR_INTERNET_DISCONNECTED")
        || upper.contains("ERR_NETWORK_CHANGED")
        || upper.contains("ERR_ADDRESS_UNREACHABLE")
        || upper.contains("ERR_NETWORK_IO_SUSPENDED")
}

pub fn classify_error(code: &str, doh_active: bool) -> ErrorCopy {
    let upper = code.to_ascii_uppercase();
    if is_offline_error_code(&upper) {
        return ErrorCopy {
            headline: "You appear to be offline",
            detail: "Check your internet connection, then try reloading this page.".into(),
            is_offline: true,
        };
    }
    if upper.contains("ERR_NAME_NOT_RESOLVED") || upper.contains("ERR_DNS_") {
        let detail = if doh_active {
            "Check the web address for typos, or verify your network allows encrypted DNS (Cloudflare DoH)."
        } else {
            "Check the web address for typos or verify your DNS connection."
        };
        return ErrorCopy {
            headline: "Couldn't find this site",
            detail: detail.into(),
            is_offline: false,
        };
    }
    if upper.contains("ERR_CONNECTION_REFUSED") {
        return ErrorCopy {
            headline: "Connection refused",
            detail: "The server actively refused the connection.".into(),
            is_offline: false,
        };
    }
    if upper.contains("ERR_TIMED_OUT") || upper.contains("ERR_CONNECTION_TIMED_OUT") {
        return ErrorCopy {
            headline: "Connection timed out",
            detail: "This site took too long to respond. It may be down or busy.".into(),
            is_offline: false,
        };
    }
    if upper.contains("ERR_CERT_") || upper.contains("ERR_SSL_") {
        return ErrorCopy {
            headline: "Connection isn't secure",
            detail: "Crow could not verify this site's security certificate.".into(),
            is_offline: false,
        };
    }
    if upper.contains("ERR_TOO_MANY_REDIRECTS") {
        return ErrorCopy {
            headline: "Too many redirects",
            detail: "This site redirected too many times and could not finish loading.".into(),
            is_offline: false,
        };
    }
    if upper.contains("ERR_CONNECTION_RESET")
        || upper.contains("ERR_CONNECTION_CLOSED")
        || upper.contains("ERR_EMPTY_RESPONSE")
    {
        return ErrorCopy {
            headline: "Connection interrupted",
            detail: "The connection to this site was closed unexpectedly.".into(),
            is_offline: false,
        };
    }
    ErrorCopy {
        headline: "This page couldn't load",
        detail: "Something went wrong while loading this address. Check the URL or try again."
            .into(),
        is_offline: false,
    }
}

pub fn draw_error_page(
    ui: &mut egui::Ui,
    content: Rect,
    error: &PageLoadError,
    doh_active: bool,
    palette: &Palette,
    interactive: bool,
) -> Option<ErrorPageAction> {
    let copy = classify_error(&error.error_code, doh_active);
    let card_w = (content.width() - 48.0).clamp(320.0, 500.0);
    let card_h = 256.0;
    let card_rect = Rect::from_center_size(content.center(), Vec2::new(card_w, card_h));

    ui.painter().rect(
        card_rect,
        CornerRadius::same(16),
        palette.card,
        Stroke::new(1.0_f32, palette.card_border),
        StrokeKind::Inside,
    );

    let icon_center = Pos2::new(card_rect.center().x, card_rect.top() + 44.0);
    let accent_color = if copy.is_offline {
        palette.muted
    } else {
        palette.danger
    };
    ui.painter()
        .circle_filled(icon_center, 22.0, theme::rgba_mix(accent_color, 26));
    paint_error_icon(ui.painter(), icon_center, copy.is_offline, accent_color);

    ui.painter().text(
        Pos2::new(card_rect.center().x, card_rect.top() + 86.0),
        Align2::CENTER_CENTER,
        copy.headline,
        FontId::proportional(18.0),
        palette.text,
    );

    let mut job = egui::text::LayoutJob::simple(
        copy.detail,
        FontId::proportional(13.0),
        palette.muted,
        card_w - 56.0,
    );
    job.halign = egui::Align::Center;
    let detail_galley = ui.painter().layout_job(job);
    ui.painter().galley(
        Pos2::new(card_rect.center().x, card_rect.top() + 106.0),
        detail_galley,
        palette.muted,
    );

    let url_display = crate::truncate(&error.url, 56);
    ui.painter().text(
        Pos2::new(card_rect.center().x, card_rect.top() + 154.0),
        Align2::CENTER_CENTER,
        url_display,
        FontId::proportional(11.5),
        palette.faint,
    );
    ui.painter().text(
        Pos2::new(card_rect.center().x, card_rect.top() + 174.0),
        Align2::CENTER_CENTER,
        &error.error_code,
        FontId::monospace(11.0),
        palette.faint,
    );

    let mut action = None;
    let btn_y = card_rect.bottom() - 34.0;
    let retry_rect = Rect::from_center_size(
        Pos2::new(card_rect.center().x - 58.0, btn_y),
        Vec2::new(108.0, 34.0),
    );
    let back_rect = Rect::from_center_size(
        Pos2::new(card_rect.center().x + 58.0, btn_y),
        Vec2::new(98.0, 34.0),
    );

    let retry_resp = ui.interact(
        retry_rect,
        Id::new("crow_error_retry"),
        if interactive { Sense::click() } else { Sense::hover() },
    );
    let retry_fx = theme::PressFx::new(ui.ctx(), &retry_resp);
    let retry_vis = retry_fx.scaled_rect(retry_rect);
    ui.painter().rect_filled(
        retry_vis,
        CornerRadius::same(9),
        if interactive && retry_resp.hovered() {
            theme::mix(palette.accent, Color32::BLACK, 0.12)
        } else {
            palette.accent
        },
    );
    ui.painter().text(
        retry_vis.center(),
        Align2::CENTER_CENTER,
        "Try again",
        FontId::proportional(13.0),
        palette.on_accent,
    );
    if interactive && retry_resp.clicked() {
        action = Some(ErrorPageAction::Retry(error.url.clone()));
    }
    if interactive {
        let _ = retry_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    let back_resp = ui.interact(
        back_rect,
        Id::new("crow_error_back"),
        if interactive { Sense::click() } else { Sense::hover() },
    );
    let back_fx = theme::PressFx::new(ui.ctx(), &back_resp);
    let back_vis = back_fx.scaled_rect(back_rect);
    ui.painter().rect(
        back_vis,
        CornerRadius::same(9),
        if interactive && back_resp.hovered() {
            palette.active
        } else {
            palette.hover
        },
        Stroke::new(1.0_f32, palette.card_border),
        StrokeKind::Inside,
    );
    ui.painter().text(
        back_vis.center(),
        Align2::CENTER_CENTER,
        "Go back",
        FontId::proportional(13.0),
        palette.text,
    );
    if interactive && back_resp.clicked() {
        action = Some(ErrorPageAction::GoBack);
    }
    if interactive {
        let _ = back_resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    action
}

fn paint_error_icon(painter: &egui::Painter, center: Pos2, is_offline: bool, color: Color32) {
    let stroke = Stroke::new(1.6_f32, color);
    if is_offline {
        // Wi-Fi arcs with a diagonal slash.
        for radius in [4.5_f32, 8.5_f32] {
            let mut arc = Vec::new();
            for step in 0..=12 {
                let angle = (-135.0 + 90.0 * step as f32 / 12.0).to_radians();
                arc.push(Pos2::new(
                    center.x + radius * angle.cos(),
                    center.y + 4.5 + radius * angle.sin(),
                ));
            }
            painter.add(egui::Shape::line(arc, stroke));
        }
        painter.circle_filled(Pos2::new(center.x, center.y + 5.5), 1.4, color);
        painter.line_segment(
            [
                Pos2::new(center.x - 8.0, center.y - 7.5),
                Pos2::new(center.x + 8.0, center.y + 7.5),
            ],
            stroke,
        );
    } else {
        // Exclamation inside circle.
        painter.circle_stroke(center, 9.0, stroke);
        painter.line_segment(
            [
                Pos2::new(center.x, center.y - 4.4),
                Pos2::new(center.x, center.y + 1.0),
            ],
            stroke,
        );
        painter.circle_filled(Pos2::new(center.x, center.y + 4.2), 1.15, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_offline_dns_tls_and_generic_errors() {
        let offline = classify_error("net::ERR_INTERNET_DISCONNECTED", false);
        assert!(offline.is_offline);
        assert_eq!(offline.headline, "You appear to be offline");

        let dns_doh = classify_error("net::ERR_NAME_NOT_RESOLVED", true);
        assert!(!dns_doh.is_offline);
        assert!(dns_doh.detail.contains("encrypted DNS"));

        let tls = classify_error("net::ERR_CERT_AUTHORITY_INVALID", false);
        assert_eq!(tls.headline, "Connection isn't secure");

        let timeout = classify_error("net::ERR_CONNECTION_TIMED_OUT", false);
        assert_eq!(timeout.headline, "Connection timed out");

        let unknown = classify_error("net::ERR_SOMETHING_UNUSUAL", false);
        assert_eq!(unknown.headline, "This page couldn't load");
    }
}
