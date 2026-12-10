//! Motion and effects: hover easing, shimmering text, the living circuit backdrop, success bursts and the
//! typing dots. Everything checks `on()`: Settings → Appearance → Animations turns it all off (static frames,
//! no extra repaints).

use crate::theme::{self, with_alpha};
use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke};
use std::sync::atomic::{AtomicBool, Ordering};

static MOTION: AtomicBool = AtomicBool::new(true);

pub fn set_motion(on: bool) {
    MOTION.store(on, Ordering::Relaxed);
}

pub fn on() -> bool {
    MOTION.load(Ordering::Relaxed)
}

/// Ask for the next animation frame: ~30 fps while the window has focus, slower behind other windows.
pub fn tick(ctx: &egui::Context) {
    if !on() {
        return;
    }
    let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
    ctx.request_repaint_after(std::time::Duration::from_millis(if focused { 33 } else { 250 }));
}

/// 0..1, eased in and out, following `target` over `secs`. Without motion it jumps.
pub fn ease(ctx: &egui::Context, id: egui::Id, target: bool, secs: f32) -> f32 {
    if !on() {
        return if target { 1.0 } else { 0.0 };
    }
    let t = ctx.animate_bool_with_time(id, target, secs);
    t * t * (3.0 - 2.0 * t)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    theme::lerp(a, b, t.clamp(0.0, 1.0))
}

/// Text with a bright band sweeping across it every few seconds (titles, "working" lines).
pub fn shimmer(text: &str, size: f32, base: Color32, hi: Color32, time: f64) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let n = text.chars().count().max(1) as f32;
    let sweep = if on() { ((time * 0.32).fract() as f32) * 1.9 - 0.45 } else { -9.0 };
    for (i, ch) in text.chars().enumerate() {
        let x = i as f32 / n;
        let k = (-((x - sweep) / 0.09).powi(2)).exp();
        let mut buf = [0u8; 4];
        job.append(ch.encode_utf8(&mut buf), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(size), color: mix(base, hi, k), ..Default::default() });
    }
    job
}

/// Three dots bouncing in turn: "the AI is thinking".
pub fn typing_dots(ui: &mut egui::Ui, color: Color32, time: f64) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(26.0, 14.0), egui::Sense::hover());
    let p = ui.painter();
    for k in 0..3 {
        let ph = time as f32 * 7.0 - k as f32 * 0.9;
        let up = if on() { ph.sin().max(0.0) } else { 0.0 };
        let c = Pos2::new(rect.left() + 4.0 + k as f32 * 9.0, rect.center().y + 2.0 - up * 4.0);
        p.circle_filled(c, 2.6, with_alpha(color, (150.0 + 105.0 * up) as u8));
    }
}

// ------------------------------------------------------------------ living circuit backdrop

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Traces with pads and vias, and glowing pulses running along them like current. Deterministic for a size and
/// seed; it fades out towards the rect's edges, so content can sit on top.
pub fn circuit_backdrop(painter: &Painter, rect: Rect, time: f64, seed: u64, strength: f32) {
    let palette = [theme::ACCENT, theme::SELECT, theme::VIOLET, theme::ACCENT, theme::SELECT];
    let grid = 26.0f32;
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let count = ((rect.width() * rect.height()) / 9000.0).clamp(8.0, 46.0) as usize;
    // edge fade: 0 at the borders, 1 inside
    let fade = |p: Pos2| -> f32 {
        let fx = ((p.x - rect.left()) / (rect.width() * 0.12)).min((rect.right() - p.x) / (rect.width() * 0.12));
        let fy = ((p.y - rect.top()) / (rect.height() * 0.08)).min((rect.bottom() - p.y) / (rect.height() * 0.45));
        fx.min(fy).clamp(0.0, 1.0) * strength
    };
    let dirs = [(1.0f32, 0.0f32), (0.7071, 0.7071), (0.0, 1.0), (-0.7071, 0.7071), (-1.0, 0.0), (-0.7071, -0.7071), (0.0, -1.0), (0.7071, -0.7071)];
    for k in 0..count {
        let col = palette[k % palette.len()];
        let mut p = Pos2::new(
            rect.left() + (rng.next() * rect.width() / grid).floor() * grid,
            rect.top() + (rng.next() * rect.height() / grid).floor() * grid,
        );
        let mut d = if rng.next() < 0.7 { if rng.next() < 0.5 { 0 } else { 4 } } else { (rng.next() * 8.0) as usize % 8 };
        let mut pts = vec![p];
        for _ in 0..(3 + (rng.next() * 4.0) as usize) {
            let len = (2.0 + (rng.next() * 6.0).floor()) * grid;
            let (dx, dy) = dirs[d];
            p += egui::vec2(dx, dy) * len;
            pts.push(p);
            d = (d + if rng.next() < 0.5 { 1 } else { 7 }) % 8; // turn 45° either way
        }
        // the trace, then a pad at the start and a via at the end
        for s in pts.windows(2) {
            let a = fade(s[0].lerp(s[1], 0.5));
            if a > 0.01 {
                painter.line_segment([s[0], s[1]], Stroke::new(1.6, with_alpha(col, (34.0 * a) as u8)));
            }
        }
        let (a0, a1) = (fade(pts[0]), fade(*pts.last().unwrap()));
        painter.circle_stroke(pts[0], 3.6, Stroke::new(1.4, with_alpha(col, (70.0 * a0) as u8)));
        painter.circle_filled(*pts.last().unwrap(), 2.6, with_alpha(col, (60.0 * a1) as u8));

        // a pulse with a fading tail runs along it, now and then
        let lens: Vec<f32> = pts.windows(2).map(|s| s[0].distance(s[1])).collect();
        let total: f32 = lens.iter().sum();
        let speed = 90.0 + rng.next() * 110.0;
        let gap = 260.0 + rng.next() * 900.0;
        let offset = rng.next() * (total + gap);
        if !on() {
            continue;
        }
        let head = ((time as f32 * speed + offset) % (total + gap)) - 0.0;
        if head > total + 60.0 {
            continue;
        }
        let at = |dist: f32| -> Option<Pos2> {
            if dist < 0.0 || dist > total {
                return None;
            }
            let mut acc = 0.0;
            for (i, l) in lens.iter().enumerate() {
                if dist <= acc + l {
                    return Some(pts[i].lerp(pts[i + 1], (dist - acc) / l.max(0.001)));
                }
                acc += l;
            }
            None
        };
        for t in 0..14 {
            let dist = head - t as f32 * 5.0;
            if let Some(q) = at(dist) {
                let a = fade(q) * (1.0 - t as f32 / 14.0);
                if t == 0 {
                    painter.circle_filled(q, 7.0, with_alpha(col, (40.0 * a) as u8));
                    painter.circle_filled(q, 2.6, with_alpha(Color32::WHITE, (230.0 * a) as u8));
                } else {
                    painter.circle_filled(q, 2.2 - t as f32 * 0.1, with_alpha(col, (200.0 * a) as u8));
                }
            }
        }
    }
}

// ------------------------------------------------------------------ bursts

/// A short burst of particles where something finished well: a button, the Copilot header.
#[derive(Clone)]
pub struct Burst {
    pub pos: Pos2,
    pub born: f64,
    pub color: Color32,
    /// Confetti: more particles, falling (fab files exported).
    pub big: bool,
}

pub fn draw_bursts(ctx: &egui::Context, bursts: &mut Vec<Burst>, time: f64) {
    bursts.retain(|b| time - b.born < if b.big { 1.8 } else { 1.0 });
    if bursts.is_empty() || !on() {
        bursts.clear();
        return;
    }
    let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("bursts")));
    let colors = [theme::ACCENT, theme::SELECT, theme::VIOLET, theme::WARN, theme::PINK];
    for (bi, b) in bursts.iter().enumerate() {
        let age = (time - b.born) as f32;
        let life = if b.big { 1.8 } else { 1.0 };
        let k = (age / life).clamp(0.0, 1.0);
        // ring
        let ring = (age / 0.5).min(1.0);
        if ring < 1.0 {
            p.circle_stroke(b.pos, 6.0 + 40.0 * ring, Stroke::new(2.0 * (1.0 - ring), with_alpha(b.color, (220.0 * (1.0 - ring)) as u8)));
        }
        let n = if b.big { 70 } else { 22 };
        let mut rng = Rng(0x2545_F491_4F6C_DD1D ^ ((bi as u64 + 1) * 0x9E37_79B9) ^ (b.born.to_bits()));
        for i in 0..n {
            let ang = rng.next() * std::f32::consts::TAU;
            let sp = if b.big { 120.0 + rng.next() * 320.0 } else { 60.0 + rng.next() * 150.0 };
            let g = if b.big { 420.0 } else { 120.0 };
            let pos = b.pos + egui::vec2(ang.cos(), ang.sin()) * sp * age * (1.0 - 0.35 * k) + egui::vec2(0.0, 0.5 * g * age * age);
            let c = if i % 3 == 0 { b.color } else { colors[i % colors.len()] };
            let a = ((1.0 - k) * 255.0) as u8;
            if b.big && i % 2 == 0 {
                // a tumbling confetti strip
                let rot = age * (6.0 + rng.next() * 8.0);
                let (s, cs) = rot.sin_cos();
                let half = egui::vec2(cs * 4.0, s * 1.6);
                p.add(Shape::line_segment([pos - half, pos + half], Stroke::new(2.6, with_alpha(c, a))));
            } else {
                p.circle_filled(pos, 2.4 * (1.0 - 0.5 * k), with_alpha(c, a));
            }
        }
    }
    ctx.request_repaint();
}
