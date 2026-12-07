//! Colours, fonts and widget styling.

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Margin, Stroke};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(13, 13, 14);
pub const PANEL: Color32 = Color32::from_rgb(27, 27, 29);
pub const PANEL_2: Color32 = Color32::from_rgb(35, 35, 38);
pub const CARD: Color32 = Color32::from_rgb(42, 42, 46);
pub const BORDER: Color32 = Color32::from_rgb(52, 52, 56);
pub const TEXT: Color32 = Color32::from_rgb(234, 234, 236);
pub const TEXT_DIM: Color32 = Color32::from_rgb(152, 152, 160);
pub const ACCENT: Color32 = Color32::from_rgb(72, 208, 140); // green
pub const ACCENT_DIM: Color32 = Color32::from_rgb(30, 72, 52);
pub const SELECT: Color32 = Color32::from_rgb(34, 211, 238); // cyan
pub const ERROR: Color32 = Color32::from_rgb(244, 91, 105);
pub const WARN: Color32 = Color32::from_rgb(245, 179, 66);
pub const INFO: Color32 = Color32::from_rgb(96, 165, 250);
pub const BUBBLE: Color32 = Color32::from_rgb(36, 74, 128); // user chat bubble
pub const TEXT_FAINT: Color32 = Color32::from_rgb(110, 110, 118);
pub const HOVER: Color32 = Color32::from_rgb(50, 50, 55);

// Board colours
pub const SUBSTRATE: Color32 = Color32::from_rgb(20, 24, 22);
pub const EDGE: Color32 = Color32::from_rgb(222, 196, 92);
pub const CU_TOP: Color32 = Color32::from_rgb(242, 84, 91);
pub const CU_BOT: Color32 = Color32::from_rgb(79, 140, 255);
pub const PAD: Color32 = Color32::from_rgb(224, 184, 79);
pub const SILK: Color32 = Color32::from_rgb(236, 234, 228);
pub const FAB: Color32 = Color32::from_rgb(96, 104, 118);

pub fn setup(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    // Prefer Segoe UI (Windows) for a cleaner look, keep egui's fonts as fallback for symbols.
    let candidates = [
        ("segoe", "C:\\Windows\\Fonts\\segoeui.ttf", FontFamily::Proportional),
        ("segoe_sym", "C:\\Windows\\Fonts\\seguisym.ttf", FontFamily::Proportional),
        ("cascadia", "C:\\Windows\\Fonts\\CascadiaMono.ttf", FontFamily::Monospace),
        ("consolas", "C:\\Windows\\Fonts\\consola.ttf", FontFamily::Monospace),
    ];
    let mut inserted_mono = false;
    for (i, (name, path, fam)) in candidates.iter().enumerate() {
        if let Ok(bytes) = std::fs::read(path) {
            if *fam == FontFamily::Monospace && inserted_mono {
                continue;
            }
            fonts.font_data.insert(name.to_string(), Arc::new(FontData::from_owned(bytes)));
            let list = fonts.families.entry(fam.clone()).or_default();
            if *name == "segoe_sym" {
                list.push(name.to_string()); // fallback only
            } else {
                list.insert(if i == 0 { 0 } else { 0 }, name.to_string());
            }
            if *fam == FontFamily::Monospace {
                inserted_mono = true;
            }
        }
    }
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.spacing.item_spacing = egui::vec2(6.0, 5.0);
        s.spacing.button_padding = egui::vec2(9.0, 4.0);
        s.spacing.interact_size.y = 24.0;
        s.text_styles.insert(egui::TextStyle::Body, egui::FontId::proportional(13.5));
        s.text_styles.insert(egui::TextStyle::Button, egui::FontId::proportional(13.5));
        s.text_styles.insert(egui::TextStyle::Small, egui::FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Heading, egui::FontId::proportional(16.0));
        s.text_styles.insert(egui::TextStyle::Monospace, egui::FontId::monospace(12.5));

        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = PANEL;
        v.window_fill = PANEL_2;
        v.extreme_bg_color = Color32::from_rgb(20, 20, 22);
        v.faint_bg_color = PANEL_2;
        v.override_text_color = Some(TEXT);
        v.hyperlink_color = ACCENT;
        v.selection.bg_fill = ACCENT_DIM;
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(8);
        v.menu_corner_radius = CornerRadius::same(6);
        let r = CornerRadius::same(6);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = r;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.inactive.bg_fill = CARD;
        v.widgets.inactive.weak_bg_fill = CARD;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.hovered.bg_fill = HOVER;
        v.widgets.hovered.weak_bg_fill = HOVER;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(78, 78, 84));
        v.widgets.active.bg_fill = Color32::from_rgb(60, 60, 66);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(60, 60, 66);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        v.popup_shadow = egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(90) };
        v.window_shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) };
    });
}

pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(8))
        .stroke(Stroke::new(1.0, BORDER))
        .inner_margin(Margin::same(10))
}


pub fn pill(fill: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(10, 4))
}

pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// Stable, pleasant colour per net name (used for net chips and highlights).
pub fn net_color(net: &str) -> Color32 {
    match net {
        "GND" | "GNDA" | "GNDD" => Color32::from_rgb(150, 158, 172),
        n if n.starts_with('+') || n.starts_with("VCC") || n.starts_with("VDD") || n.contains("V3") => {
            Color32::from_rgb(245, 140, 80)
        }
        _ => {
            let mut h: u32 = 2166136261;
            for b in net.bytes() {
                h = (h ^ b as u32).wrapping_mul(16777619);
            }
            let hue = (h % 360) as f32 / 360.0;
            egui::ecolor::Hsva::new(hue, 0.55, 0.9, 1.0).into()
        }
    }
}

