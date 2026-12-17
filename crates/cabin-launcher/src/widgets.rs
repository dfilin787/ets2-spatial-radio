//! Custom widgets: cards, chips, iOS-style toggle, primary button, badges.

use crate::theme::{ACCENT, ACCENT_SOFT, GREEN, LINE, RED, SURFACE, SURFACE_2, TEXT, TEXT_DIM};
use eframe::egui::{self, Color32, Rounding, Sense, Stroke, Vec2};

/// Rounded card container.
pub fn card(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(crate::theme::CARD)
        .rounding(Rounding::same(12.0))
        .inner_margin(egui::Margin::same(16.0))
        .stroke(Stroke::new(1.0, LINE))
        .show(ui, add);
}

/// iOS-style toggle switch.
pub fn toggle(ui: &mut egui::Ui, on: &mut bool) -> egui::Response {
    let size = Vec2::new(44.0, 24.0);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let track = if *on { ACCENT } else { SURFACE_2 };
        let knob = if *on { Color32::WHITE } else { TEXT_DIM };
        let knob_x = if *on {
            rect.right() - 21.0
        } else {
            rect.left() + 3.0
        };
        ui.painter()
            .rect_filled(rect, Rounding::same(12.0), track);
        ui.painter().rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(knob_x, rect.top() + 2.0),
                Vec2::new(20.0, 20.0),
            ),
            Rounding::same(10.0),
            knob,
        );
    }
    response
}

/// Filled primary button.
pub fn primary_button(ui: &mut egui::Ui, text: &str, enabled: bool) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(text)
            .size(14.5)
            .strong()
            .color(if enabled { Color32::WHITE } else { TEXT_DIM }),
    )
    .fill(if enabled { ACCENT } else { SURFACE })
    .min_size(Vec2::new(ui.available_width(), 40.0))
    .rounding(Rounding::same(10.0));
    ui.add_enabled(enabled, btn).clicked()
}

/// Chip (preset selector).
pub fn chip(ui: &mut egui::Ui, text: &str, selected: bool) -> bool {
    let btn = egui::Button::new(
        egui::RichText::new(text)
            .size(13.0)
            .color(if selected { ACCENT } else { TEXT }),
    )
    .fill(if selected { ACCENT_SOFT } else { SURFACE })
    .stroke(if selected {
        Stroke::new(1.2, ACCENT)
    } else {
        Stroke::new(1.0, LINE)
    })
    .rounding(Rounding::same(8.0));
    ui.add(btn).clicked()
}

/// Status dot + text.
pub fn badge(ui: &mut egui::Ui, text: &str, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(7.0, 7.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, color);
    ui.label(egui::RichText::new(text).size(11.5).color(TEXT_DIM));
}

/// Thin divider.
pub fn divider(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().rect_filled(rect, Rounding::ZERO, LINE);
}
