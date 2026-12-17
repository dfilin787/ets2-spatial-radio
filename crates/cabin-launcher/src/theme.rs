//! Visual identity: fonts, palette, base styles.

use eframe::egui;
use egui::{Color32, FontDefinitions, Rounding, Stroke, Vec2};

// ── Palette ──
pub const BG: Color32 = Color32::from_rgb(0x12, 0x14, 0x19);
pub const CARD: Color32 = Color32::from_rgb(0x1B, 0x1F, 0x26);
pub const SURFACE: Color32 = Color32::from_rgb(0x24, 0x29, 0x33);
pub const SURFACE_2: Color32 = Color32::from_rgb(0x2C, 0x32, 0x3D);
pub const TEXT: Color32 = Color32::from_rgb(0xEC, 0xEF, 0xF3);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x94, 0x9C, 0xAB);
pub const ACCENT: Color32 = Color32::from_rgb(0x3D, 0x8B, 0xFF);
pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0x1B, 0x33, 0x55);
pub const GREEN: Color32 = Color32::from_rgb(0x4A, 0xD1, 0x8C);
pub const RED: Color32 = Color32::from_rgb(0xE5, 0x6B, 0x6B);
pub const LINE: Color32 = Color32::from_rgb(0x2E, 0x34, 0x3F);

pub fn apply(ctx: &egui::Context) {
    load_fonts(ctx);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = BG;
    v.extreme_bg_color = Color32::from_rgb(0x0C, 0x0E, 0x11);
    v.faint_bg_color = CARD;
    v.override_text_color = Some(TEXT);
    v.window_shadow = egui::epaint::Shadow::NONE;

    let r = Rounding::same(10.0);
    for s in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
    ] {
        s.rounding = r;
    }
    v.widgets.noninteractive.bg_fill = CARD;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_DIM);
    v.widgets.inactive.bg_fill = SURFACE;
    v.widgets.inactive.weak_bg_fill = SURFACE;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.bg_fill = SURFACE_2;
    v.widgets.hovered.weak_bg_fill = SURFACE_2;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    v.widgets.active.bg_fill = ACCENT_SOFT;
    v.widgets.active.weak_bg_fill = ACCENT_SOFT;
    v.widgets.active.fg_stroke = Stroke::new(1.2, ACCENT);

    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);

    v.slider_trailing_fill = true;
    ctx.set_visuals(v);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = Vec2::new(10.0, 10.0);
    style.spacing.button_padding = Vec2::new(14.0, 8.0);
    style.spacing.slider_width = 220.0;
    ctx.set_style(style);
}

fn load_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    for path in [
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("winsky".to_owned(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .entry(egui::FontFamily::Proportional)
                .or_default()
                .insert(0, "winsky".to_owned());
            break;
        }
    }
    ctx.set_fonts(fonts);
}

// ── Text helpers ──
pub fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(18.0).strong().color(TEXT));
}

pub fn section(ui: &mut egui::Ui, text: &str) {
    ui.label(
        egui::RichText::new(text.to_uppercase())
            .size(11.0)
            .strong()
            .extra_letter_spacing(1.0)
            .color(TEXT_DIM),
    );
}

pub fn caption(ui: &mut egui::Ui, text: &str) {
    ui.label(egui::RichText::new(text).size(12.0).color(TEXT_DIM));
}
