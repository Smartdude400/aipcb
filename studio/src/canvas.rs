//! Interactive PCB view: pan/zoom, layers, selection, net highlight, DRC markers.

use crate::model::{Drc, P, Power, View};
use crate::theme::{self, with_alpha};
use egui::{Color32, Mesh, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use std::collections::BTreeSet;

/// Triangulated polygon in board millimetres.
#[derive(Clone, Default)]
pub struct Tess {
    pub pts: Vec<P>,
    pub idx: Vec<u32>,
}

impl Tess {
    pub fn new(poly: &[P]) -> Self {
        if poly.len() < 3 {
            return Self::default();
        }
        let flat: Vec<f64> = poly.iter().flat_map(|p| [p[0] as f64, p[1] as f64]).collect();
        let idx = earcutr::earcut(&flat, &[], 2).unwrap_or_default();
        Self { pts: poly.to_vec(), idx: idx.into_iter().map(|i| i as u32).collect() }
    }

    /// A polygon with holes (board cutouts): earcut leaves the holes open.
    pub fn with_holes(poly: &[P], holes: &[Vec<P>]) -> Self {
        if poly.len() < 3 {
            return Self::default();
        }
        let mut pts: Vec<P> = poly.to_vec();
        let mut starts = Vec::new();
        for h in holes.iter().filter(|h| h.len() >= 3) {
            starts.push(pts.len());
            pts.extend_from_slice(h);
        }
        let flat: Vec<f64> = pts.iter().flat_map(|p| [p[0] as f64, p[1] as f64]).collect();
        let idx = earcutr::earcut(&flat, &starts, 2).unwrap_or_default();
        Self { pts, idx: idx.into_iter().map(|i| i as u32).collect() }
    }
}

/// Geometry derived from a View once per load.
#[derive(Default)]
pub struct Cache {
    pub outline: Vec<Tess>,
    pub silk_fill: Vec<(String, Tess)>, // filled board graphics (text, logos): layer, shape
    pub zones: Vec<(String, String, Vec<Tess>)>, // layer, net, polys
    pub pads: Vec<Vec<Tess>>,                  // per footprint, per pad
}

impl Cache {
    pub fn build(v: &View) -> Self {
        Self {
            outline: v
                .outline
                .iter()
                .enumerate()
                .map(|(i, o)| Tess::with_holes(o, v.holes.get(i).map(|h| h.as_slice()).unwrap_or(&[])))
                .collect(),
            silk_fill: v.graphics.iter().filter(|g| g.fill).map(|g| (g.layer.clone(), Tess::new(&g.pts))).collect(),
            zones: v
                .zones
                .iter()
                .map(|z| {
                    let polys = z.polys.iter().enumerate().map(|(i, p)| Tess::with_holes(p, z.holes.get(i).map(|h| h.as_slice()).unwrap_or(&[]))).collect();
                    (z.layer.clone(), z.net.clone(), polys)
                })
                .collect(),
            pads: v.footprints.iter().map(|f| f.pads.iter().map(|p| Tess::new(&p.poly)).collect()).collect(),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Layers {
    pub top: bool,
    pub bottom: bool,
    pub zones: bool,
    pub silk: bool,
    pub ratsnest: bool,
    pub drc: bool,
    /// The current view: power.json drawn over the copper (heat map, current particles, hot spots).
    pub current: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Self { top: true, bottom: true, zones: true, silk: true, ratsnest: true, drc: true, current: false }
    }
}

pub struct Camera {
    pub center: P,
    pub scale: f32, // px per mm
    /// Where the camera is gliding to (smooth transitions).
    pub goal: Option<(P, f32)>,
}

impl Default for Camera {
    fn default() -> Self {
        Self { center: [0.0, 0.0], scale: 20.0, goal: None }
    }
}

impl Camera {
    pub fn to_screen(&self, rect: Rect, p: P) -> Pos2 {
        let c = rect.center();
        Pos2::new(c.x + (p[0] - self.center[0]) * self.scale, c.y + (p[1] - self.center[1]) * self.scale)
    }
    pub fn to_board(&self, rect: Rect, s: Pos2) -> P {
        let c = rect.center();
        [self.center[0] + (s.x - c.x) / self.scale, self.center[1] + (s.y - c.y) / self.scale]
    }
    /// Glide to fit `bbox`.
    pub fn fit(&mut self, rect: Rect, bbox: [f32; 4], margin: f32) {
        let (c, s) = (self.center, self.scale);
        self.fit_now(rect, bbox, margin);
        self.goal = Some((self.center, self.scale));
        self.center = c;
        self.scale = s;
    }
    /// Glide to centre on `p` at least at `scale`.
    pub fn glide_to(&mut self, p: P, scale: f32) {
        self.goal = Some((p, scale));
    }
    pub fn fit_now(&mut self, rect: Rect, bbox: [f32; 4], margin: f32) {
        let w = (bbox[2] - bbox[0]).max(1.0);
        let h = (bbox[3] - bbox[1]).max(1.0);
        self.center = [(bbox[0] + bbox[2]) / 2.0, (bbox[1] + bbox[3]) / 2.0];
        self.scale = ((rect.width() - margin * 2.0) / w).min((rect.height() - margin * 2.0) / h).clamp(0.5, 400.0);
    }
}

/// What the canvas reports back to the app each frame.
#[derive(Default)]
pub struct CanvasOut {
    pub clicked_ref: Option<(String, bool)>, // (ref, additive)
    pub clicked_net: Option<String>,
    pub clicked_empty: bool,
    pub double_clicked_ref: Option<String>,
    pub hovered: Option<String>,
    pub hovered_net: Option<String>,
    pub response: Option<egui::Response>,
}

pub struct CanvasState<'a> {
    pub view: &'a View,
    pub cache: &'a Cache,
    pub drc: Option<&'a Drc>,
    pub power: Option<&'a Power>,
    /// The pour current-density maps of power.json as textures (F, B).
    pub heat: [Option<egui::TextureId>; 2],
    pub cam: &'a mut Camera,
    pub layers: Layers,
    pub selection: &'a BTreeSet<String>,
    pub ai_focus: &'a BTreeSet<String>,
    pub hl_net: Option<&'a str>,
    pub focus_marker: Option<P>,
    pub time: f64,
    /// Seconds since the selection changed (the lock-on animation).
    pub sel_age: f32,
    /// A pipeline step is running: a scan line sweeps the board in its colour.
    pub scan: Option<Color32>,
}

fn point_in_poly(p: P, poly: &[P]) -> bool {
    let mut inside = false;
    let n = poly.len();
    let mut j = n.wrapping_sub(1);
    for i in 0..n {
        let (a, b) = (poly[i], poly[j]);
        if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < (b[0] - a[0]) * (p[1] - a[1]) / (b[1] - a[1] + 1e-12) + a[0] {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn dist_to_seg(p: P, a: P, b: P) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let (cx, cy) = (a[0] + t * dx, a[1] + t * dy);
    ((p[0] - cx).powi(2) + (p[1] - cy).powi(2)).sqrt()
}

fn add_tess(mesh: &mut Mesh, t: &Tess, cam: &Camera, rect: Rect, color: Color32) {
    if t.idx.is_empty() {
        return;
    }
    let base = mesh.vertices.len() as u32;
    for p in &t.pts {
        mesh.colored_vertex(cam.to_screen(rect, *p), color);
    }
    for tri in t.idx.chunks_exact(3) {
        mesh.add_triangle(base + tri[0], base + tri[1], base + tri[2]);
    }
}

fn polyline(painter: &egui::Painter, cam: &Camera, rect: Rect, pts: &[P], stroke: Stroke) {
    if pts.len() < 2 {
        return;
    }
    let v: Vec<Pos2> = pts.iter().map(|p| cam.to_screen(rect, *p)).collect();
    painter.add(Shape::line(v, stroke));
}

fn thick_line(painter: &egui::Painter, cam: &Camera, rect: Rect, pts: &[P], width_mm: f32, color: Color32) {
    let w = (width_mm * cam.scale).max(1.0);
    for seg in pts.windows(2) {
        let a = cam.to_screen(rect, seg[0]);
        let b = cam.to_screen(rect, seg[1]);
        painter.line_segment([a, b], Stroke::new(w, color));
        if w > 2.5 {
            painter.circle_filled(a, w / 2.0, color);
            painter.circle_filled(b, w / 2.0, color);
        }
    }
}

pub fn show(ui: &mut egui::Ui, st: CanvasState) -> CanvasOut {
    let mut out = CanvasOut::default();
    let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let rect = resp.rect;
    let cam = st.cam;

    // ---- input: zoom about cursor, pan with any drag
    if let Some(hp) = resp.hover_pos() {
        let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
        let factor = zoom * (scroll * 0.0018).exp();
        if (factor - 1.0).abs() > 1e-4 {
            cam.goal = None;
            let before = cam.to_board(rect, hp);
            cam.scale = (cam.scale * factor).clamp(0.5, 600.0);
            let after = cam.to_board(rect, hp);
            cam.center[0] += before[0] - after[0];
            cam.center[1] += before[1] - after[1];
        }
    }
    if resp.dragged() {
        let d = resp.drag_delta();
        cam.center[0] -= d.x / cam.scale;
        cam.center[1] -= d.y / cam.scale;
        cam.goal = None;
    }
    // ---- smooth camera transitions (fit, zoom to part, jump to DRC marker)
    if let Some((c, s)) = cam.goal {
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        let k = 1.0 - (-dt * 10.0).exp();
        // interpolate zoom in log space so it feels even
        let ls = cam.scale.ln() + (s.ln() - cam.scale.ln()) * k;
        cam.scale = ls.exp();
        cam.center[0] += (c[0] - cam.center[0]) * k;
        cam.center[1] += (c[1] - cam.center[1]) * k;
        let close = (cam.center[0] - c[0]).abs() * cam.scale < 0.5 && (cam.center[1] - c[1]).abs() * cam.scale < 0.5 && (cam.scale / s - 1.0).abs() < 0.002;
        if close {
            cam.center = c;
            cam.scale = s;
            cam.goal = None;
        }
        ui.ctx().request_repaint();
    }

    // ---- background: fine line grid, every 5th line brighter
    painter.rect_filled(rect, 0.0, theme::BG);
    {
        // radial glow centred on the board: a fan of triangles, green in the middle, clear at the rim
        let b = st.view.bbox;
        let c = cam.to_screen(rect, [(b[0] + b[2]) / 2.0, (b[1] + b[3]) / 2.0]);
        let rad = ((b[2] - b[0]).max(b[3] - b[1]) * cam.scale * 0.95).max(120.0);
        let mut m = Mesh::default();
        let inner = with_alpha(theme::ACCENT, 22);
        m.colored_vertex(c, inner);
        let n = 48u32;
        for k in 0..=n {
            let a = k as f32 / n as f32 * std::f32::consts::TAU;
            m.colored_vertex(c + egui::vec2(a.cos(), a.sin()) * rad, Color32::TRANSPARENT);
        }
        for k in 1..=n {
            m.add_triangle(0, k, k + 1);
        }
        painter.add(Shape::mesh(m));
    }
    let step_mm = [0.5f32, 1.0, 2.0, 5.0, 10.0, 20.0, 50.0]
        .into_iter()
        .find(|s| s * cam.scale >= 14.0)
        .unwrap_or(100.0);
    let tl = cam.to_board(rect, rect.min);
    let br = cam.to_board(rect, rect.max);
    let minor = Stroke::new(1.0, with_alpha(Color32::WHITE, 9));
    let major = Stroke::new(1.0, with_alpha(Color32::WHITE, 20));
    let mut i = (tl[0] / step_mm).floor() as i64;
    while (i as f32) * step_mm <= br[0] {
        let x = cam.to_screen(rect, [i as f32 * step_mm, 0.0]).x.round() + 0.5;
        painter.line_segment([Pos2::new(x, rect.top()), Pos2::new(x, rect.bottom())], if i % 5 == 0 { major } else { minor });
        i += 1;
    }
    let mut j = (tl[1] / step_mm).floor() as i64;
    while (j as f32) * step_mm <= br[1] {
        let y = cam.to_screen(rect, [0.0, j as f32 * step_mm]).y.round() + 0.5;
        painter.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], if j % 5 == 0 { major } else { minor });
        j += 1;
    }

    let v = st.view;
    let hl = st.hl_net.filter(|n| !n.is_empty());
    let dim = |net: &str, c: Color32| -> Color32 {
        match hl {
            Some(h) if h != net => with_alpha(c, (c.a() as f32 * 0.12) as u8), // the rest fades well back
            _ => c,
        }
    };

    // ---- substrate
    let mut sub = Mesh::default();
    for t in &st.cache.outline {
        add_tess(&mut sub, t, cam, rect, theme::SUBSTRATE);
    }
    painter.add(Shape::mesh(sub));

    // ---- copper, drawn bottom first
    let layer_order: Vec<(&str, bool, Color32)> =
        vec![("B", st.layers.bottom, theme::CU_BOT), ("F", st.layers.top, theme::CU_TOP)];
    for (layer, visible, color) in &layer_order {
        if !visible {
            continue;
        }
        if st.layers.zones {
            let mut m = Mesh::default();
            for (zl, net, polys) in &st.cache.zones {
                if zl == layer {
                    // Low alpha: overlapping top/bottom pours should read as dark copper, not a colour wash.
                    let base = if *layer == "F" { 34 } else { 20 };
                    let c = dim(net, with_alpha(*color, if hl == Some(net.as_str()) { base + 30 } else { base })); // a highlighted pour: a bit stronger, not a wash
                    for t in polys {
                        add_tess(&mut m, t, cam, rect, c);
                    }
                }
            }
            painter.add(Shape::mesh(m));
        }
        for t in v.tracks.iter().filter(|t| t.layer == *layer) {
            let c = if hl == Some(t.net.as_str()) { brighten(*color) } else { dim(&t.net, *color) };
            thick_line(&painter, cam, rect, &t.pts, t.w, c);
        }
    }
    // ---- the current view (tools/power.py): what the copper really carries
    let power = st.power.filter(|_| st.layers.current);
    if let Some(pw) = power {
        current_overlay(&painter, cam, rect, st.layers, pw, st.heat, st.time, hl);
        ui.ctx().request_repaint();
    }

    // ---- current flowing: along the highlighted net, or the nets of the selected parts
    let mut flow: Vec<(&str, Color32)> = Vec::new();
    if power.is_some() {
        // the current view shows the real flow instead
    } else if let Some(h) = hl {
        flow.push((h, Color32::WHITE));
    } else if !st.selection.is_empty() && st.selection.len() <= 4 && crate::fx::on() {
        let mut nets: BTreeSet<&str> = BTreeSet::new();
        for f in v.footprints.iter().filter(|f| st.selection.contains(&f.reference)) {
            for p in &f.pads {
                if !p.net.is_empty() && !p.net.starts_with("unconnected") {
                    nets.insert(p.net.as_str());
                }
            }
        }
        for n in nets {
            // a net with this many tracks is a power or ground net: lighting it all up says nothing
            if v.tracks.iter().filter(|t| t.net == n).count() <= 40 {
                flow.push((n, theme::net_color(n)));
            }
        }
    }
    for (h, dot) in flow {
        let spacing = 1.6f32;
        let phase = (st.time as f32 * 2.4).rem_euclid(spacing);
        for t in v.tracks.iter().filter(|t| t.net == h) {
            let visible = (t.layer == "F" && st.layers.top) || (t.layer == "B" && st.layers.bottom);
            if !visible {
                continue;
            }
            let r = (t.w * cam.scale * 0.32).clamp(1.2, 4.0);
            let mut carry = phase;
            for seg in t.pts.windows(2) {
                let (a, b) = (seg[0], seg[1]);
                let len = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
                let mut d = carry;
                while d < len {
                    let k = d / len;
                    let p = [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k];
                    let sp = cam.to_screen(rect, p);
                    painter.circle_filled(sp, r * 2.2, with_alpha(dot, 46));
                    painter.circle_filled(sp, r, with_alpha(dot, 235));
                    d += spacing;
                }
                carry = d - len;
            }
        }
        ui.ctx().request_repaint();
    }

    // ---- net names along the longest straight run of each track
    for t in &v.tracks {
        let visible = (t.layer == "F" && st.layers.top) || (t.layer == "B" && st.layers.bottom);
        let w_px = t.w * cam.scale;
        if !visible || t.net.is_empty() || w_px < 8.0 || t.pts.len() < 2 {
            continue;
        }
        let Some(seg) = t.pts.windows(2).max_by(|a, b| seg_len(a).total_cmp(&seg_len(b))) else { continue };
        let (a, b) = (cam.to_screen(rect, seg[0]), cam.to_screen(rect, seg[1]));
        let font = egui::FontId::proportional((w_px * 0.8).clamp(8.5, 12.0));
        let col = if hl.is_some_and(|h| h != t.net) { with_alpha(Color32::WHITE, 50) } else { with_alpha(Color32::WHITE, 215) };
        let galley = painter.layout_no_wrap(t.net.clone(), font, col);
        let len = (b - a).length();
        if len < galley.size().x + 14.0 || !rect.contains(a.lerp(b, 0.5)) {
            continue;
        }
        let mut ang = (b.y - a.y).atan2(b.x - a.x);
        if ang > std::f32::consts::FRAC_PI_2 + 0.01 || ang < -std::f32::consts::FRAC_PI_2 - 0.01 {
            ang += std::f32::consts::PI; // keep text upright
        }
        let c = a.lerp(b, 0.5);
        let half = galley.size() / 2.0;
        let (s, co) = ang.sin_cos();
        let off = Vec2::new(-half.x * co + half.y * s, -half.x * s - half.y * co);
        painter.add(egui::epaint::TextShape::new(c + off, galley, col).with_angle(ang));
    }

    // ---- pads
    let mut pad_mesh = Mesh::default();
    for (fi, f) in v.footprints.iter().enumerate() {
        for (pi, pad) in f.pads.iter().enumerate() {
            let on_visible = (pad.layers.contains('F') && st.layers.top) || (pad.layers.contains('B') && st.layers.bottom);
            if !on_visible {
                continue;
            }
            let base = if pad.layers == "B" { brighten(theme::CU_BOT) } else { theme::PAD };
            let c = if hl.is_some() && hl == Some(pad.net.as_str()) { brighten(brighten(base)) } else { dim(&pad.net, base) };
            if let Some(t) = st.cache.pads.get(fi).and_then(|p| p.get(pi)) {
                add_tess(&mut pad_mesh, t, cam, rect, c);
            }
        }
    }
    painter.add(Shape::mesh(pad_mesh));
    for f in &v.footprints {
        for pad in &f.pads {
            if pad.drill > 0.0 {
                painter.circle_filled(cam.to_screen(rect, pad.pos), pad.drill * cam.scale / 2.0, theme::BG);
            }
        }
    }
    for via in &v.vias {
        let p = cam.to_screen(rect, via.pos);
        painter.circle_filled(p, via.d * cam.scale / 2.0, dim(&via.net, Color32::from_rgb(200, 200, 210)));
        painter.circle_filled(p, via.drill * cam.scale / 2.0, theme::BG);
    }

    // ---- pad numbers once pads are big enough to read
    for f in &v.footprints {
        for pad in &f.pads {
            let on_visible = (pad.layers.contains('F') && st.layers.top) || (pad.layers.contains('B') && st.layers.bottom);
            if !on_visible || pad.num.is_empty() || pad.poly.len() < 3 {
                continue;
            }
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for q in &pad.poly {
                x0 = x0.min(q[0]);
                y0 = y0.min(q[1]);
                x1 = x1.max(q[0]);
                y1 = y1.max(q[1]);
            }
            let px = (x1 - x0).min(y1 - y0) * cam.scale;
            if px < 13.0 {
                continue;
            }
            let size = (px * 0.45).clamp(8.0, 15.0);
            let pos = cam.to_screen(rect, [(x0 + x1) / 2.0, (y0 + y1) / 2.0]);
            painter.text(pos, egui::Align2::CENTER_CENTER, &pad.num, egui::FontId::proportional(size), Color32::from_black_alpha(190));
        }
    }

    // ---- silkscreen / fab
    if st.layers.silk {
        for f in &v.footprints {
            let back = f.side == "B";
            if (back && !st.layers.bottom) || (!back && !st.layers.top) {
                continue;
            }
            for g in &f.graphics {
                let is_silk = g.layer.contains("Silkscreen");
                let c = if is_silk { with_alpha(theme::SILK, if back { 90 } else { 200 }) } else { with_alpha(theme::FAB, 110) };
                polyline(&painter, cam, rect, &g.pts, Stroke::new((g.w * cam.scale).clamp(0.6, 3.0), c));
            }
        }
        let board_color = |layer: &str| -> Option<Color32> {
            let back = layer.starts_with('B');
            if (back && !st.layers.bottom) || (!back && !st.layers.top) {
                return None;
            }
            let base = if layer.contains(".Cu") { if back { theme::CU_BOT } else { theme::CU_TOP } } else { theme::SILK };
            Some(with_alpha(base, if back { 90 } else { 210 }))
        };
        let mut fill = Mesh::default();
        for (layer, t) in &st.cache.silk_fill {
            if let Some(c) = board_color(layer) {
                add_tess(&mut fill, t, cam, rect, c);
            }
        }
        painter.add(Shape::mesh(fill));
        for g in v.graphics.iter().filter(|g| !g.fill || g.w > 0.0) {
            if let Some(c) = board_color(&g.layer) {
                polyline(&painter, cam, rect, &g.pts, Stroke::new((g.w * cam.scale).clamp(0.6, 3.0), c));
            }
        }
    }

    // ---- board edge, holes and cutouts included
    for o in v.outline.iter().chain(v.holes.iter().flatten()) {
        let mut pts = o.clone();
        if let Some(f) = o.first() {
            pts.push(*f);
        }
        polyline(&painter, cam, rect, &pts, Stroke::new(2.0, theme::EDGE));
    }

    // ---- a scan line sweeps the board while Build / Route / Check / Export runs
    if let (Some(col), true) = (st.scan, crate::fx::on()) {
        let b = v.bbox;
        let br = Rect::from_two_pos(cam.to_screen(rect, [b[0], b[1]]), cam.to_screen(rect, [b[2], b[3]]));
        let k = (st.time as f32 * 0.55).fract();
        let x = br.left() + k * br.width();
        for i in 0..24 {
            let xx = x - i as f32 * 3.0;
            if xx < br.left() {
                break;
            }
            let a = (1.0 - i as f32 / 24.0).powi(2);
            painter.line_segment([Pos2::new(xx, br.top()), Pos2::new(xx, br.bottom())], Stroke::new(3.0, with_alpha(col, (26.0 * a) as u8)));
        }
        painter.line_segment([Pos2::new(x, br.top() - 6.0), Pos2::new(x, br.bottom() + 6.0)], Stroke::new(1.6, with_alpha(col, 230)));
        painter.circle_filled(Pos2::new(x, br.top() - 6.0), 3.0, col);
        painter.circle_filled(Pos2::new(x, br.bottom() + 6.0), 3.0, col);
        ui.ctx().request_repaint();
    }

    // ---- board name and size above the outline
    {
        let p = cam.to_screen(rect, [v.bbox[2], v.bbox[1]]);
        let label = format!("{}   {:.1} × {:.1} mm", v.name, v.bbox[2] - v.bbox[0], v.bbox[3] - v.bbox[1]);
        painter.text(p + Vec2::new(0.0, -10.0), egui::Align2::RIGHT_BOTTOM, label, egui::FontId::proportional(12.5), theme::TEXT_DIM);
    }

    // ---- ratsnest (unrouted connections from DRC)
    if st.layers.ratsnest {
        if let Some(drc) = st.drc {
            for u in &drc.unconnected_items {
                let mut ps: Vec<(P, Option<String>)> = u
                    .items
                    .iter()
                    .filter_map(|i| {
                        // KiCad gives a zone's first corner as its position: aim at the nearest point of its fill instead
                        let zone = i.description.strip_prefix("Zone '").and_then(|r| r.split('\'').next()).map(String::from);
                        i.pos.map(|p| ([p.x, p.y], zone))
                    })
                    .collect();
                if ps.len() >= 2 {
                    for k in 0..2 {
                        if let Some(name) = ps[k].1.clone() {
                            let other = ps[1 - k].0;
                            let near = v
                                .zones
                                .iter()
                                .filter(|z| z.name == name)
                                .flat_map(|z| z.polys.iter().flatten())
                                .min_by(|a, b| {
                                    let d = |p: &&P| (p[0] - other[0]).powi(2) + (p[1] - other[1]).powi(2);
                                    d(a).total_cmp(&d(b))
                                });
                            ps[k].0 = near.copied().unwrap_or(other);
                        }
                    }
                    dashed(&painter, cam.to_screen(rect, ps[0].0), cam.to_screen(rect, ps[1].0), with_alpha(Color32::WHITE, 170));
                }
            }
        }
    }

    // ---- hover / hit test
    let pointer = resp.hover_pos().map(|p| cam.to_board(rect, p));
    let mut hover_fp: Option<usize> = None;
    let mut hover_net: Option<String> = None;
    if let Some(p) = pointer {
        let mut best: Option<(usize, f32)> = None;
        for (i, f) in v.footprints.iter().enumerate() {
            if (f.side == "B" && !st.layers.bottom) || (f.side != "B" && !st.layers.top) {
                continue;
            }
            let hit = if f.courtyard.len() >= 3 {
                point_in_poly(p, &f.courtyard)
            } else {
                p[0] >= f.bbox[0] && p[0] <= f.bbox[2] && p[1] >= f.bbox[1] && p[1] <= f.bbox[3]
            };
            if hit {
                let area = (f.bbox[2] - f.bbox[0]) * (f.bbox[3] - f.bbox[1]);
                if best.map_or(true, |(_, a)| area < a) {
                    best = Some((i, area));
                }
            }
        }
        hover_fp = best.map(|b| b.0);
        // pads first, then tracks, for net hover
        'outer: for f in &v.footprints {
            for pad in &f.pads {
                if !pad.net.is_empty() && pad.poly.len() >= 3 && point_in_poly(p, &pad.poly) {
                    hover_net = Some(pad.net.clone());
                    break 'outer;
                }
            }
        }
        if hover_net.is_none() {
            for t in &v.tracks {
                if t.pts.windows(2).any(|s| dist_to_seg(p, s[0], s[1]) <= t.w / 2.0 + 2.0 / cam.scale) {
                    hover_net = Some(t.net.clone());
                    break;
                }
            }
        }
    }

    // ---- selection & AI-focus outlines
    let pulse = (0.5 + 0.5 * (st.time * 3.0).sin()) as f32;
    for f in &v.footprints {
        let selected = st.selection.contains(&f.reference);
        let focused = st.ai_focus.contains(&f.reference);
        if !selected && !focused {
            continue;
        }
        let ring = if f.courtyard.len() >= 3 { f.courtyard.clone() } else { bbox_poly(f.bbox) };
        let mut pts: Vec<Pos2> = ring.iter().map(|p| cam.to_screen(rect, *p)).collect();
        if let Some(first) = pts.first().copied() {
            pts.push(first);
        }
        if selected {
            let breathe = if crate::fx::on() { 0.5 + 0.5 * (st.time as f32 * 2.2).sin() } else { 0.5 };
            painter.add(Shape::convex_polygon(pts.clone(), with_alpha(theme::SELECT, (20.0 + 22.0 * breathe) as u8), Stroke::NONE));
            painter.add(Shape::line(pts.clone(), Stroke::new(2.0, theme::SELECT)));
            // corner brackets that close in on the part when it is selected
            let lock = if crate::fx::on() { (st.sel_age / 0.35).clamp(0.0, 1.0) } else { 1.0 };
            let e = 1.0 - (1.0 - lock).powi(3);
            let b = f.bbox;
            let r0 = Rect::from_two_pos(cam.to_screen(rect, [b[0], b[1]]), cam.to_screen(rect, [b[2], b[3]])).expand(6.0 + 26.0 * (1.0 - e));
            let arm = (r0.width().min(r0.height()) * 0.28).clamp(5.0, 16.0);
            let st_b = Stroke::new(2.0, with_alpha(theme::SELECT, (255.0 * e) as u8));
            for (c, dx, dy) in [(r0.left_top(), 1.0, 1.0), (r0.right_top(), -1.0, 1.0), (r0.left_bottom(), 1.0, -1.0), (r0.right_bottom(), -1.0, -1.0)] {
                painter.add(Shape::line(vec![c + egui::vec2(arm * dx, 0.0), c, c + egui::vec2(0.0, arm * dy)], st_b));
            }
            if lock < 1.0 {
                ui.ctx().request_repaint();
            }
        }
        if focused {
            let a = (90.0 + 120.0 * pulse) as u8;
            painter.add(Shape::line(pts, Stroke::new(2.5, with_alpha(theme::ACCENT, a))));
        }
    }
    if let Some(i) = hover_fp {
        let f = &v.footprints[i];
        if !st.selection.contains(&f.reference) {
            let ring = if f.courtyard.len() >= 3 { f.courtyard.clone() } else { bbox_poly(f.bbox) };
            let mut pts: Vec<Pos2> = ring.iter().map(|p| cam.to_screen(rect, *p)).collect();
            if let Some(first) = pts.first().copied() {
                pts.push(first);
            }
            painter.add(Shape::line(pts, Stroke::new(1.2, with_alpha(Color32::WHITE, 150))));
        }
    }

    // ---- reference labels
    if st.layers.silk {
        for f in &v.footprints {
            if (f.side == "B" && !st.layers.bottom) || (f.side != "B" && !st.layers.top) {
                continue;
            }
            let size = (f.ref_size.max(0.8) * cam.scale).clamp(0.0, 40.0);
            if size < 7.0 {
                continue;
            }
            let selected = st.selection.contains(&f.reference);
            // a hidden reference isn't printed: show it faintly in the part's middle, only when zoomed in or selected
            if !f.ref_visible && !selected && size < 12.0 {
                continue;
            }
            let pos = if f.ref_visible { f.ref_pos } else { f.pos };
            let alpha = if !f.ref_visible { 70 } else if f.side == "B" { 110 } else { 230 };
            let c = if selected { theme::SELECT } else { with_alpha(theme::SILK, alpha) };
            painter.text(cam.to_screen(rect, pos), egui::Align2::CENTER_CENTER, &f.reference, egui::FontId::proportional(size), c);
        }
    }

    // ---- DRC markers
    if st.layers.drc {
        if let Some(drc) = st.drc {
            for vi in &drc.violations {
                if let Some(p) = vi.first_pos() {
                    let c = if vi.severity == "error" { theme::ERROR } else { theme::WARN };
                    let s = cam.to_screen(rect, p);
                    painter.circle_stroke(s, 7.0 + 3.0 * pulse, Stroke::new(2.0, c));
                    painter.circle_filled(s, 3.0, c);
                }
            }
        }
    }
    // ---- current view: voltage drop at the loads, hot spots, a legend
    if let Some(pw) = power {
        current_labels(&painter, cam, rect, pw, st.selection, pulse);
    }
    if let Some(p) = st.focus_marker {
        let s = cam.to_screen(rect, p);
        painter.circle_stroke(s, 14.0 + 6.0 * pulse, Stroke::new(2.0, theme::SELECT));
    }

    // ---- tooltip (in the current view: amps, density and heating under the pointer)
    let current_tip = match (power, pointer) {
        (Some(pw), Some(p)) => current_at(pw, p, st.layers, cam.scale, hover_fp.map(|i| v.footprints[i].reference.as_str())),
        _ => None,
    };
    if let Some(i) = hover_fp {
        let f = &v.footprints[i];
        out.hovered = Some(f.reference.clone());
        let fp_short = f.footprint.split(':').next_back().unwrap_or("");
        let net_line = hover_net.as_ref().map(|n| format!("\nnet {n}")).unwrap_or_default();
        let cur = current_tip.map(|t| format!("\n{t}")).unwrap_or_default();
        resp.clone().on_hover_text_at_pointer(format!("{}  {}\n{}{}{}", f.reference, f.value, fp_short, net_line, cur));
    } else if let Some(t) = current_tip {
        resp.clone().on_hover_text_at_pointer(t);
    } else if let Some(n) = &hover_net {
        resp.clone().on_hover_text_at_pointer(format!("net {n}"));
    }

    // ---- clicks
    if resp.clicked() {
        let additive = ui.input(|i| i.modifiers.shift || i.modifiers.ctrl);
        if let Some(i) = hover_fp {
            out.clicked_ref = Some((v.footprints[i].reference.clone(), additive));
            out.clicked_net = hover_net.clone();
        } else if let Some(n) = &hover_net {
            out.clicked_net = Some(n.clone());
        } else {
            out.clicked_empty = true;
        }
    }
    if resp.double_clicked() {
        if let Some(i) = hover_fp {
            out.double_clicked_ref = Some(v.footprints[i].reference.clone());
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(if resp.dragged() {
            egui::CursorIcon::Grabbing
        } else if hover_fp.is_some() {
            egui::CursorIcon::PointingHand
        } else {
            egui::CursorIcon::Default
        });
    }
    out.hovered_net = hover_net;
    out.response = Some(resp);
    out
}

fn seg_len(s: &[P]) -> f32 {
    ((s[1][0] - s[0][0]).powi(2) + (s[1][1] - s[0][1]).powi(2)).sqrt()
}

fn brighten(c: Color32) -> Color32 {
    let f = |x: u8| (x as f32 + (255.0 - x as f32) * 0.35) as u8;
    Color32::from_rgb(f(c.r()), f(c.g()), f(c.b()))
}

fn bbox_poly(b: [f32; 4]) -> Vec<P> {
    vec![[b[0], b[1]], [b[2], b[1]], [b[2], b[3]], [b[0], b[3]]]
}

fn dashed(painter: &egui::Painter, a: Pos2, b: Pos2, c: Color32) {
    let d: Vec2 = b - a;
    let len = d.length();
    if len < 1.0 {
        return;
    }
    let dir = d / len;
    let (on, off) = (6.0, 4.0);
    let mut t = 0.0;
    while t < len {
        let e = (t + on).min(len);
        painter.line_segment([a + dir * t, a + dir * e], Stroke::new(1.2, c));
        t += on + off;
    }
}


// ---------------------------------------------------------------- the current view

/// Current density (A/mm²) -> colour, the same log scale as tools/power.py's heat maps (0.3 .. 40 A/mm²).
pub fn heat_color(j: f32, alpha: f32) -> Color32 {
    const STOPS: [[f32; 3]; 7] = [[30., 64., 175.], [37., 99., 235.], [34., 211., 238.], [52., 226., 150.], [251., 189., 72.], [248., 96., 112.], [255., 255., 255.]];
    let t = ((j.max(1e-6) / 0.3).ln() / (40.0f32 / 0.3).ln()).clamp(0.0, 1.0);
    let k = t * (STOPS.len() - 1) as f32;
    let i = (k.floor() as usize).min(STOPS.len() - 2);
    let f = k - i as f32;
    let c = |n: usize| (STOPS[i][n] * (1.0 - f) + STOPS[i + 1][n] * f) as u8;
    Color32::from_rgba_unmultiplied(c(0), c(1), c(2), (alpha * 255.0) as u8)
}

/// Particle speed (mm/s on the board) for a current density: slow trickles, fast rivers.
fn flow_speed(j: f32) -> f32 {
    (0.6 + 0.45 * j.max(0.0).sqrt()).min(9.0)
}

fn layer_on(layers: Layers, l: &str) -> bool {
    (l == "F" && layers.top) || (l == "B" && layers.bottom)
}

#[allow(clippy::too_many_arguments)]
fn current_overlay(painter: &egui::Painter, cam: &Camera, rect: Rect, layers: Layers, pw: &Power, heat: [Option<egui::TextureId>; 2], time: f64, hl: Option<&str>) {
    let t = time as f32;
    let motion = crate::fx::on();
    let net_alpha = |net: &str| if hl.is_some_and(|h| h != net) { 0.18 } else { 1.0 };
    // pours: the current-density map, bottom under top
    for (k, layer) in [(1usize, "B"), (0, "F")] {
        let (Some(tex), Some(h)) = (heat[k], pw.heat.get(layer)) else { continue };
        if !layer_on(layers, layer) {
            continue;
        }
        let a = if layer == "B" && layers.top { 0.38 } else { 0.8 };
        let r = Rect::from_two_pos(
            cam.to_screen(rect, h.origin),
            cam.to_screen(rect, [h.origin[0] + h.w as f32 * h.h, h.origin[1] + h.hgt as f32 * h.h]),
        );
        painter.image(tex, r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::from_white_alpha((a * 255.0) as u8));
    }
    // pours: particles drifting along the local current direction
    for (layer, samples) in &pw.flow {
        if !layer_on(layers, layer) {
            continue;
        }
        let cell = 1.2f32;
        for (x, y, ux, uy, j, net) in samples {
            if *j < 0.4 {
                continue;
            }
            let na = net_alpha(net);
            let seed = (x * 12.9898 + y * 78.233).sin() * 43758.547;
            let ph = if motion { (t * flow_speed(*j) + seed.fract().abs() * cell).rem_euclid(cell) } else { cell * 0.5 };
            let off = ph - cell * 0.5;
            let fade = (std::f32::consts::PI * ph / cell).sin();
            let p = [x + ux * off, y + uy * off];
            let tail = [p[0] - ux * 0.5, p[1] - uy * 0.5];
            let strength = ((j / 0.4).ln() / (100.0f32).ln()).clamp(0.25, 1.0);
            let a = fade * strength * na * if layer == "B" && layers.top { 0.5 } else { 1.0 };
            let w = (cam.scale * 0.09).clamp(1.2, 2.6);
            let (s0, s1) = (cam.to_screen(rect, tail), cam.to_screen(rect, p));
            // a dark halo keeps the streak visible on the bright (dense) parts of the map
            painter.line_segment([s0, s1], Stroke::new(w + 2.0, with_alpha(theme::BG, (150.0 * a) as u8)));
            painter.line_segment([s0, s1], Stroke::new(w, with_alpha(Color32::WHITE, (235.0 * a) as u8)));
        }
    }
    // tracks: coloured by their current density, with particles moving the way the current flows
    for tr in &pw.tracks {
        if !layer_on(layers, &tr.layer) {
            continue;
        }
        let na = net_alpha(&tr.net);
        thick_line(painter, cam, rect, &[tr.a, tr.b], tr.w, heat_color(tr.j, 0.9 * na));
        let len = ((tr.b[0] - tr.a[0]).powi(2) + (tr.b[1] - tr.a[1]).powi(2)).sqrt();
        if len < 1e-3 || tr.j < 0.2 {
            continue;
        }
        let spacing = 1.0f32;
        let v = flow_speed(tr.j);
        let mut d = if motion { (t * v).rem_euclid(spacing) } else { spacing * 0.5 };
        let r = (tr.w * cam.scale * 0.28).clamp(1.0, 3.6);
        while d < len {
            let k = d / len;
            let sp = cam.to_screen(rect, [tr.a[0] + (tr.b[0] - tr.a[0]) * k, tr.a[1] + (tr.b[1] - tr.a[1]) * k]);
            painter.circle_filled(sp, r * 2.0, with_alpha(Color32::WHITE, (40.0 * na) as u8));
            painter.circle_filled(sp, r, with_alpha(Color32::WHITE, (235.0 * na) as u8));
            d += spacing;
        }
    }
    // vias that carry current: a ring in the colour of what they carry
    for vi in &pw.vias {
        if vi.i < 0.01 {
            continue;
        }
        let c = cam.to_screen(rect, vi.pos);
        let j = vi.i / 0.03; // a 0.3 mm barrel's cross-section is about 0.026 mm²
        painter.circle_stroke(c, (0.42 * cam.scale).max(3.0), Stroke::new(2.0, heat_color(j, 0.95 * net_alpha(&vi.net))));
    }
}

fn pill(painter: &egui::Painter, at: Pos2, text: &str, color: Color32, anchor: egui::Align2) {
    let g = painter.layout_no_wrap(text.to_string(), egui::FontId::proportional(11.5), color);
    let r = anchor.anchor_size(at, g.size()).expand2(Vec2::new(6.0, 2.0));
    painter.rect(r, 4.0, with_alpha(theme::BG, 225), Stroke::new(1.0, with_alpha(color, 120)), egui::StrokeKind::Inside);
    painter.galley(r.min + Vec2::new(6.0, 2.0), g, color);
}

fn current_labels(painter: &egui::Painter, cam: &Camera, rect: Rect, pw: &Power, selection: &BTreeSet<String>, pulse: f32) {
    // the drop each load sees: the worst of each rail always, the rest when zoomed in or selected
    for r in pw.rails.iter() {
        for l in &r.loads {
            let Some(at) = l.at else { continue };
            let worst = r.worst_load.as_deref() == Some(l.reference.as_str());
            if !(worst && cam.scale > 5.0 || cam.scale > 16.0 || selection.contains(&l.reference)) || l.drop_mv < 0.05 {
                continue;
            }
            let s = cam.to_screen(rect, at);
            if !rect.contains(s) {
                continue;
            }
            let pct = l.pct.filter(|p| *p >= 0.1).map(|p| format!(" ({p:.1} %)")).unwrap_or_default();
            let (sign, col) = if r.ground { ("+", theme::TEXT_DIM) } else { ("\u{2212}", if l.pct.unwrap_or(0.0) > 2.5 { theme::WARN } else { theme::TEXT }) };
            let text = if l.drop_mv >= 10.0 { format!("{} {sign}{:.0} mV{pct}", r.net, l.drop_mv) } else { format!("{} {sign}{:.1} mV{pct}", r.net, l.drop_mv) };
            pill(painter, s + Vec2::new(0.0, -10.0), &text, col, egui::Align2::CENTER_BOTTOM);
        }
    }
    // hot spots
    for f in &pw.findings {
        let Some(p) = f.pos else { continue };
        let c = if f.severity == "error" { theme::ERROR } else { theme::WARN };
        let s = cam.to_screen(rect, p);
        painter.circle_stroke(s, 9.0 + 4.0 * pulse, Stroke::new(2.0, c));
        painter.text(s, egui::Align2::CENTER_CENTER, crate::theme::icon::BOLT, egui::FontId::proportional(12.0), c);
    }
    // legend (top-right, under the zoom readout: the bottom corners hold the view bar, hint and checks pill)
    let w = 210.0;
    let r = Rect::from_min_size(Pos2::new(rect.right() - 12.0 - w, rect.top() + 48.0), Vec2::new(w, 54.0));
    painter.rect(r, 8.0, with_alpha(theme::PANEL, 235), Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Inside);
    painter.text(r.min + Vec2::new(10.0, 8.0), egui::Align2::LEFT_TOP, format!("{}  CURRENT DENSITY", crate::theme::icon::BOLT), egui::FontId::proportional(10.5), theme::TEXT_DIM);
    let bar = Rect::from_min_size(r.min + Vec2::new(10.0, 26.0), Vec2::new(w - 20.0, 7.0));
    let mut m = Mesh::default();
    let n = 24;
    for k in 0..=n {
        let f = k as f32 / n as f32;
        let j = 0.3 * (40.0f32 / 0.3).powf(f);
        let c = heat_color(j, 1.0);
        let x = bar.left() + bar.width() * f;
        m.colored_vertex(Pos2::new(x, bar.top()), c);
        m.colored_vertex(Pos2::new(x, bar.bottom()), c);
        if k > 0 {
            let b = (k as u32) * 2;
            m.add_triangle(b - 2, b - 1, b);
            m.add_triangle(b - 1, b, b + 1);
        }
    }
    painter.add(Shape::mesh(m));
    for (f, label) in [(0.0, "0.3"), (0.465, "3"), (1.0, "40 A/mm\u{b2}")] {
        let x = bar.left() + bar.width() * f;
        let al = if f == 0.0 { egui::Align2::LEFT_TOP } else if f == 1.0 { egui::Align2::RIGHT_TOP } else { egui::Align2::CENTER_TOP };
        painter.text(Pos2::new(x, bar.bottom() + 3.0), al, label, egui::FontId::proportional(10.0), theme::TEXT_FAINT);
    }
}

/// What the copper under `p` carries, for the tooltip.
fn current_at(pw: &Power, p: P, layers: Layers, scale: f32, part: Option<&str>) -> Option<String> {
    if let Some(r) = part {
        let lines: Vec<String> = pw
            .rails
            .iter()
            .flat_map(|rail| rail.loads.iter().filter(|l| l.reference == r).map(move |l| (rail, l)))
            .map(|(rail, l)| {
                let est = if l.assumed { " (estimated)" } else { "" };
                if rail.ground {
                    format!("returns {:.3} A to {}{est}, which sits {:.1} mV above the source", l.a, rail.net, l.drop_mv)
                } else {
                    format!("draws {:.3} A from {}{est}, sees {:.1} mV less", l.a, rail.net, l.drop_mv)
                }
            })
            .chain(pw.parts.iter().filter(|x| x.reference == r).map(|x| format!("burns {:.2} W, about {:.0} \u{b0}C inside", x.p_w, x.tj)))
            .collect();
        return (!lines.is_empty()).then(|| lines.join("\n"));
    }
    let slack = 3.0 / scale;
    let hit = pw
        .tracks
        .iter()
        .filter(|t| layer_on(layers, &t.layer) && dist_to_seg(p, t.a, t.b) <= t.w / 2.0 + slack)
        .max_by(|a, b| a.i.total_cmp(&b.i));
    if let Some(t) = hit {
        return Some(format!("{}  {:.3} A in {:.2} mm\n{:.1} A/mm\u{b2}, +{:.1} \u{b0}C (IPC-2221)", t.net, t.i, t.w, t.j, t.dt));
    }
    let mut best: Option<(f32, &(f32, f32, f32, f32, f32, String), &str)> = None;
    for (layer, samples) in &pw.flow {
        if !layer_on(layers, layer) {
            continue;
        }
        for s in samples {
            let d = (s.0 - p[0]).powi(2) + (s.1 - p[1]).powi(2);
            if d < 0.8 && best.is_none_or(|b| d < b.0) {
                best = Some((d, s, layer.as_str()));
            }
        }
    }
    best.map(|(_, s, layer)| format!("{} pour ({layer}.Cu)  about {:.1} A/mm\u{b2}", s.5, s.4))
}
