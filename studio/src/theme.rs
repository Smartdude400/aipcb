//! Colours, fonts and widget styling.

use egui::{Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Margin, Stroke};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(9, 11, 15);
pub const PANEL: Color32 = Color32::from_rgb(17, 20, 26);
pub const PANEL_2: Color32 = Color32::from_rgb(24, 28, 36);
pub const CARD: Color32 = Color32::from_rgb(31, 36, 46);
pub const BORDER: Color32 = Color32::from_rgb(40, 46, 58);
pub const TEXT: Color32 = Color32::from_rgb(237, 240, 245);
pub const TEXT_DIM: Color32 = Color32::from_rgb(150, 159, 176);
pub const ACCENT: Color32 = Color32::from_rgb(52, 226, 150); // green
pub const ACCENT_DIM: Color32 = Color32::from_rgb(20, 74, 54);
pub const SELECT: Color32 = Color32::from_rgb(34, 211, 238); // cyan
pub const VIOLET: Color32 = Color32::from_rgb(167, 139, 250);
pub const PINK: Color32 = Color32::from_rgb(244, 114, 182);
pub const ERROR: Color32 = Color32::from_rgb(248, 96, 112);
pub const WARN: Color32 = Color32::from_rgb(251, 189, 72);
pub const INFO: Color32 = Color32::from_rgb(96, 165, 250);
pub const BUBBLE: Color32 = Color32::from_rgb(24, 46, 44); // user chat bubble: a deep teal
pub const TEXT_FAINT: Color32 = Color32::from_rgb(102, 111, 128);
pub const HOVER: Color32 = Color32::from_rgb(38, 44, 57);

// Board colours
pub const SUBSTRATE: Color32 = Color32::from_rgb(18, 26, 24);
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
    for path in ["C:\\Windows\\Fonts\\SegoeIcons.ttf", "C:\\Windows\\Fonts\\segmdl2.ttf"] {
        if let Ok(bytes) = std::fs::read(path) {
            let tweak = egui::FontTweak { scale: 0.95, y_offset_factor: 0.16, ..Default::default() };
            fonts.font_data.insert("icons".into(), Arc::new(FontData::from_owned(bytes).tweak(tweak)));
            for fam in [FontFamily::Proportional, FontFamily::Monospace] {
                fonts.families.entry(fam).or_default().push("icons".into());
            }
            break;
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
        v.extreme_bg_color = Color32::from_rgb(13, 16, 21);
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
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::from_rgb(70, 82, 102));
        v.widgets.active.bg_fill = Color32::from_rgb(48, 56, 72);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(48, 56, 72);
        v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        v.popup_shadow = egui::Shadow { offset: [0, 4], blur: 12, spread: 0, color: Color32::from_black_alpha(90) };
        v.window_shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) };
    });
}

/// Text sizes: use these instead of literals so neighbouring labels don't differ by half a pixel.
pub mod size {
    pub const CAPTION: f32 = 11.0;
    pub const SMALL: f32 = 12.5;
    pub const BODY: f32 = 13.5;
    pub const SUBHEAD: f32 = 15.0;
    pub const TITLE: f32 = 18.0;
    pub const DISPLAY: f32 = 28.0;
}

/// Corner radii: controls, cards, dialogs.
pub const R_SM: u8 = 6;
pub const R_MD: u8 = 8;
pub const R_LG: u8 = 12;

/// Every dialog (connections, new project, history, rename/delete, palette) uses this frame.
pub fn modal_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(R_LG))
        .inner_margin(Margin::same(18))
        .shadow(egui::Shadow { offset: [0, 14], blur: 44, spread: 0, color: Color32::from_black_alpha(190) })
}

/// The dimmed backdrop behind a dialog.
pub fn scrim(ctx: &egui::Context, id: &str) {
    let screen = ctx.content_rect();
    ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique(id))).rect_filled(screen, 0.0, Color32::from_black_alpha(150));
}

/// Small capital section label ("LAYERS", "PADS", "START FROM"): one style everywhere.
pub fn section_label(text: &str) -> egui::RichText {
    egui::RichText::new(text.to_uppercase()).size(size::CAPTION).strong().color(TEXT_FAINT)
}

pub fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(R_MD))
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

/// Pad chips in Inspect: neutral, with power rails orange and ground grey, so colour means something.
pub fn pin_color(net: &str) -> Color32 {
    let n = net.to_ascii_uppercase();
    if n.contains("GND") || n == "VSS" || n.starts_with("AGND") {
        Color32::from_rgb(150, 150, 156)
    } else if n.starts_with('+') || n.starts_with("VCC") || n.starts_with("VDD") || n.starts_with("VBUS") || n.starts_with("VSYS") || n.starts_with("VIN") || n.starts_with("3V3") || n.starts_with("5V") {
        Color32::from_rgb(230, 150, 70)
    } else {
        TEXT
    }
}

/// Icons from Segoe Fluent Icons / Segoe MDL2 Assets (shipped with Windows; loaded in `setup`). Use them inside any
/// text: "{icon::PLAY} Build".
#[allow(dead_code)] // the full set, so new buttons pick from it rather than reaching for an emoji
pub mod icon {
    pub const ADD: &str = "\u{E710}";
    pub const BACK: &str = "\u{E72B}";
    pub const BOLT: &str = "\u{E945}";
    pub const BULB: &str = "\u{EA80}";
    pub const CAMERA: &str = "\u{E722}";
    pub const CHAT: &str = "\u{E8BD}";
    pub const CHECK: &str = "\u{E73E}";
    pub const CHECKLIST: &str = "\u{E9D5}";
    pub const CHIP: &str = "\u{E950}";
    pub const CLOSE: &str = "\u{E711}";
    pub const CLOUD: &str = "\u{E753}";
    pub const CODE: &str = "\u{E943}";
    pub const COPY: &str = "\u{E8C8}";
    pub const CUBE: &str = "\u{F158}";
    pub const CUT: &str = "\u{E8C6}";
    pub const DELETE: &str = "\u{E74D}";
    pub const DOC: &str = "\u{E8A5}";
    pub const DOWNLOAD: &str = "\u{E896}";
    pub const EDIT: &str = "\u{E70F}";
    pub const ERROR: &str = "\u{EA39}";
    pub const EYE: &str = "\u{E7B3}";
    pub const FILTER: &str = "\u{E71C}";
    pub const FIT: &str = "\u{E9A6}";
    pub const FLIP: &str = "\u{E8AB}";
    pub const FOLDER: &str = "\u{E8B7}";
    pub const FOLDER_OPEN: &str = "\u{E838}";
    pub const GLOBE: &str = "\u{E774}";
    pub const GRID: &str = "\u{E80A}";
    pub const HELP: &str = "\u{E897}";
    pub const HISTORY: &str = "\u{E81C}";
    pub const HOME: &str = "\u{E80F}";
    pub const INFO: &str = "\u{E946}";
    pub const KEYBOARD: &str = "\u{E765}";
    pub const LAYERS: &str = "\u{E81E}";
    pub const LIBRARY: &str = "\u{E8F1}";
    pub const LINK: &str = "\u{E71B}";
    pub const LOCK: &str = "\u{E72E}";
    pub const MORE: &str = "\u{E712}";
    pub const NETS: &str = "\u{F003}";
    pub const OPEN: &str = "\u{E8A7}";
    pub const PARTS: &str = "\u{F0E2}";
    pub const PLAY: &str = "\u{E768}";
    pub const REDO: &str = "\u{E7A6}";
    pub const REFRESH: &str = "\u{E72C}";
    pub const ROTATE: &str = "\u{E7AD}";
    pub const ROUTE: &str = "\u{E8F0}";
    pub const RULER: &str = "\u{EB3C}";
    pub const SCHEMATIC: &str = "\u{F22C}";
    pub const SEARCH: &str = "\u{E721}";
    pub const SEND: &str = "\u{E724}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const SPARKLE: &str = "\u{F4A5}";
    pub const STOP: &str = "\u{E71A}";
    pub const UNDO: &str = "\u{E7A7}";
    pub const UNLOCK: &str = "\u{E785}";
    pub const WARNING: &str = "\u{E7BA}";
    pub const WRENCH: &str = "\u{E90F}";
    pub const ZOOM_IN: &str = "\u{E8A3}";
    pub const ZOOM_OUT: &str = "\u{E71F}";
}

/// The brand gradient (green to cyan) as a 1-pixel-high texture, made once. Rounded rectangles drawn with it keep
/// their corners, which a vertex-coloured mesh would not.
fn gradient_texture(ctx: &egui::Context, name: &str, a: Color32, b: Color32) -> egui::TextureId {
    let id = egui::Id::unique(("aipcb_gradient", name));
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t.id();
    }
    let n = 64;
    let px: Vec<Color32> = (0..n).map(|i| lerp(a, b, i as f32 / (n - 1) as f32)).collect();
    let img = egui::ColorImage::new([n, 1], px);
    let t = ctx.load_texture(format!("gradient_{name}"), img, egui::TextureOptions::LINEAR);
    let tid = t.id();
    ctx.data_mut(|d| d.insert_temp(id, t));
    tid
}

pub fn lerp(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgba_unmultiplied(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()), f(a.a(), b.a()))
}

/// A rounded rectangle filled with the brand gradient (green to cyan, left to right).
pub fn brand_shape(ctx: &egui::Context, rect: egui::Rect, radius: u8) -> egui::Shape {
    let tex = gradient_texture(ctx, "brand", ACCENT, SELECT);
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    egui::Shape::Rect(egui::epaint::RectShape::filled(rect, CornerRadius::same(radius), Color32::WHITE).with_texture(tex, uv))
}

/// The brand gradient, see-through: `alpha` 0..255 (thin accent lines).
pub fn brand_shape_alpha(ctx: &egui::Context, rect: egui::Rect, radius: u8, alpha: u8) -> egui::Shape {
    let tex = gradient_texture(ctx, "brand", ACCENT, SELECT);
    let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    egui::Shape::Rect(egui::epaint::RectShape::filled(rect, CornerRadius::same(radius), Color32::from_white_alpha(alpha)).with_texture(tex, uv))
}

/// An icon-only button: no frame until hovered. Disabled: faint and not clickable.
pub fn icon_button(ui: &mut egui::Ui, glyph: &str, color: Color32, enabled: bool, tip: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    let p = ui.painter();
    if enabled && r.hovered() {
        p.rect_filled(rect, CornerRadius::same(R_SM), HOVER);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    p.text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(15.0), if enabled { color } else { TEXT_FAINT });
    r.on_hover_text(tip)
}

/// A soft coloured glow under a rectangle.
pub fn glow_shape(rect: egui::Rect, radius: u8, color: Color32, strength: u8) -> egui::Shape {
    egui::Shadow { offset: [0, 3], blur: 16, spread: 0, color: Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), strength) }
        .as_shape(rect, CornerRadius::same(radius))
        .into()
}

/// The main button of a screen: brand gradient, dark text, a green glow. Disabled: flat and dim.
pub fn primary_button(ui: &mut egui::Ui, text: &str, enabled: bool, min_h: f32) -> egui::Response {
    primary_button_sized(ui, text, enabled, egui::vec2(0.0, min_h))
}

pub fn primary_button_sized(ui: &mut egui::Ui, text: &str, enabled: bool, min: egui::Vec2) -> egui::Response {
    let bg = ui.painter().add(egui::Shape::Noop);
    let fg = if enabled { Color32::from_rgb(6, 24, 18) } else { TEXT_FAINT };
    let b = egui::Button::new(egui::RichText::new(text).strong().color(fg))
        .fill(if enabled { Color32::TRANSPARENT } else { CARD })
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(R_SM))
        .min_size(min);
    let r = ui.add_enabled(enabled, b);
    if enabled {
        let t = crate::fx::ease(ui.ctx(), r.id.with("hover"), r.hovered(), 0.16);
        let rect = r.rect.expand(t * 1.0);
        let glow = glow_shape(rect, R_SM, ACCENT, (70.0 + 90.0 * t) as u8);
        let mut shapes = vec![glow, brand_shape(ui.ctx(), rect, R_SM)];
        if t > 0.01 && crate::fx::on() {
            // a light sheen slides across while the pointer rests on it
            let time = ui.input(|i| i.time) as f32;
            let x = rect.left() - 30.0 + (time * 0.9).fract() * (rect.width() + 60.0);
            let band = [
                egui::pos2(x - 10.0, rect.bottom()),
                egui::pos2(x + 4.0, rect.top()),
                egui::pos2(x + 18.0, rect.top()),
                egui::pos2(x + 4.0, rect.bottom()),
            ];
            let clipped: Vec<egui::Pos2> = band.iter().map(|p| egui::pos2(p.x.clamp(rect.left() + 2.0, rect.right() - 2.0), p.y)).collect();
            shapes.push(egui::Shape::convex_polygon(clipped, Color32::from_white_alpha((46.0 * t) as u8), Stroke::NONE));
            ui.ctx().request_repaint();
        }
        ui.painter().set(bg, egui::Shape::Vec(shapes));
    }
    r
}

/// A small square icon tile in a tinted colour (suggestion cards, part kinds, settings rows).
pub fn icon_tile(ui: &mut egui::Ui, glyph: &str, color: Color32, size: f32) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(R_SM), Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 34));
    p.rect_stroke(rect, CornerRadius::same(R_SM), Stroke::new(1.0, Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 70)), egui::StrokeKind::Inside);
    p.text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(size * 0.5), color);
    r
}
