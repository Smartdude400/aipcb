//! Real-time 3D board viewer. Loads the GLB that `kicad-cli pcb export glb` writes (component models
//! included, each part a node named by its reference), renders it with wgpu into an offscreen texture
//! and shows that texture in egui. Orbit, pan, zoom, click to select, explode and x-ray.

use eframe::egui_wgpu::{self, wgpu};
use egui::{Color32, Pos2, Rect, Sense, Vec2};
use glam::{Mat3, Mat4, Vec3, Vec4};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::SystemTime;
use wgpu::util::DeviceExt;

const MSAA: u32 = 4;
const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 3],
    nrm: [f32; 3],
    col: [f32; 4],
    pbr: [f32; 2], // metallic, roughness
    part: u32,
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Uniforms {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    light: [f32; 4],
    params: [f32; 4], // explode, time, xray alpha, unused
    grid: [f32; 4],   // plane y, spacing, fade radius, unused
    center: [f32; 4], // scene centre (x, y, z), radius
}

pub struct Part {
    pub name: String,
    min: Vec3,
    max: Vec3,
    bottom: bool,
}

/// Geometry loaded from a GLB, ready to upload.
struct MeshData {
    vertices: Vec<Vertex>,
    /// index ranges: parts (opaque), board (opaque), transparent
    indices: Vec<u32>,
    ranges: [std::ops::Range<u32>; 3],
    parts: Vec<Part>, // index 0 = board
    min: Vec3,
    max: Vec3,
}

struct GpuScene {
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    flags: wgpu::Buffer,
    bind: wgpu::BindGroup,
    ranges: [std::ops::Range<u32>; 3],
}

struct Gpu {
    rs: egui_wgpu::RenderState,
    bgl: wgpu::BindGroupLayout,
    ubuf: wgpu::Buffer,
    bg_pipe: wgpu::RenderPipeline,
    opaque_pipe: wgpu::RenderPipeline,
    blend_pipe: wgpu::RenderPipeline,
    target: Option<Target>,
    tex_id: Option<egui::TextureId>,
    scene: Option<GpuScene>,
    empty_flags: wgpu::Buffer,
}

struct Target {
    size: [u32; 2],
    msaa: wgpu::TextureView,
    resolve: wgpu::TextureView,
    depth: wgpu::TextureView,
}

/// Smooth orbit camera (z-up is y in glTF): yaw/pitch around a target point.
#[derive(Clone, Copy)]
pub struct Orbit {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
}

impl Orbit {
    fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(cp * sy, sp, cp * cy) * self.dist
    }
    fn lerp(&mut self, g: &Orbit, k: f32) {
        self.target = self.target.lerp(g.target, k);
        // shortest way round for yaw
        let mut dy = g.yaw - self.yaw;
        while dy > std::f32::consts::PI {
            dy -= std::f32::consts::TAU;
        }
        while dy < -std::f32::consts::PI {
            dy += std::f32::consts::TAU;
        }
        self.yaw += dy * k;
        self.pitch += (g.pitch - self.pitch) * k;
        self.dist += (g.dist - self.dist) * k;
    }
    fn close_to(&self, g: &Orbit) -> bool {
        (self.target - g.target).length() < 0.01
            && (self.yaw - g.yaw).abs() < 0.0005
            && (self.pitch - g.pitch).abs() < 0.0005
            && (self.dist - g.dist).abs() < 0.01
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Preset {
    Iso,
    Top,
    Bottom,
    Front,
    Side,
}

#[derive(Default)]
pub struct Out3d {
    pub clicked: Option<(String, bool)>,
    pub clicked_empty: bool,
    pub double_clicked: Option<String>,
    pub hovered: Option<String>,
    pub context_menu_ref: Option<String>,
    pub response: Option<egui::Response>,
}

pub struct Viewer3d {
    gpu: Option<Gpu>,
    data: Option<MeshData>,
    loading: Option<Receiver<Result<MeshData, String>>>,
    loaded: Option<(PathBuf, SystemTime)>,
    pub error: Option<String>,
    cam: Orbit,
    goal: Orbit,
    pub explode: f32,
    explode_now: f32,
    pub xray: bool,
    xray_now: f32,
    pub show_parts: bool,
    pub auto_rotate: bool,
    hovered: Option<usize>,
    flags_cache: Vec<u32>,
    need_fit: bool,
}

impl Default for Viewer3d {
    fn default() -> Self {
        let o = Orbit { target: Vec3::ZERO, yaw: 0.6, pitch: 0.75, dist: 80.0 };
        Self {
            gpu: None,
            data: None,
            loading: None,
            loaded: None,
            error: None,
            cam: o,
            goal: o,
            explode: 0.0,
            explode_now: 0.0,
            xray: false,
            xray_now: 0.0,
            show_parts: true,
            auto_rotate: false,
            hovered: None,
            flags_cache: Vec::new(),
            need_fit: true,
        }
    }
}

impl Viewer3d {
    pub fn is_loading(&self) -> bool {
        self.loading.is_some()
    }
    pub fn part_count(&self) -> usize {
        self.data.as_ref().map(|d| d.parts.len().saturating_sub(1)).unwrap_or(0)
    }

    /// Start loading `glb` in the background when it is new or changed.
    pub fn watch(&mut self, glb: &Path, ctx: &egui::Context) {
        if self.loading.is_some() {
            return;
        }
        let Some(stamp) = crate::model::mtime(glb) else { return };
        if self.loaded.as_ref().is_some_and(|(p, s)| p == glb && *s == stamp) {
            return;
        }
        let first = self.loaded.as_ref().is_none_or(|(p, _)| p != glb);
        if first {
            self.need_fit = true;
        }
        self.loaded = Some((glb.to_path_buf(), stamp));
        let (tx, rx) = channel();
        let path = glb.to_path_buf();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(load_glb(&path));
            ctx.request_repaint();
        });
        self.loading = Some(rx);
    }

    pub fn preset(&mut self, p: Preset) {
        let Some(d) = &self.data else { return };
        let c = (d.min + d.max) * 0.5;
        let r = (d.max - d.min).length().max(5.0);
        let (yaw, pitch) = match p {
            Preset::Iso => (0.6, 0.72),
            Preset::Top => (0.0, 1.5607),
            Preset::Bottom => (0.0, -1.5607),
            Preset::Front => (0.0, 0.12),
            Preset::Side => (std::f32::consts::FRAC_PI_2, 0.12),
        };
        self.goal = Orbit { target: c, yaw, pitch, dist: r * 1.9 };
    }

    pub fn focus_part(&mut self, name: &str) {
        let Some(d) = &self.data else { return };
        if let Some(p) = d.parts.iter().find(|p| p.name == name) {
            let c = (p.min + p.max) * 0.5;
            let r = (p.max - p.min).length().max(2.0);
            self.goal.target = c;
            self.goal.dist = (r * 3.2).max(8.0);
        }
    }

    pub fn ui(
        &mut self,
        ui: &mut egui::Ui,
        rs: Option<&egui_wgpu::RenderState>,
        selection: &BTreeSet<String>,
        ai_focus: &BTreeSet<String>,
        time: f64,
    ) -> Out3d {
        let mut out = Out3d::default();
        // finished background load?
        if let Some(rx) = &self.loading {
            if let Ok(res) = rx.try_recv() {
                self.loading = None;
                match res {
                    Ok(d) => {
                        self.error = None;
                        self.data = Some(d);
                        if let Some(g) = &mut self.gpu {
                            g.scene = None; // re-upload
                        }
                        if self.need_fit {
                            self.need_fit = false;
                            self.preset(Preset::Iso);
                            // fly in from further away
                            self.cam = self.goal;
                            self.cam.dist *= 2.2;
                            self.cam.yaw -= 0.9;
                        }
                    }
                    Err(e) => self.error = Some(e),
                }
            }
        }

        let (resp, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        let rect = resp.rect;
        let Some(rs) = rs else {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, "3D needs the wgpu renderer", egui::FontId::proportional(15.0), Color32::GRAY);
            return out;
        };
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new(rs));
        }

        // ---------------------------------------------------------------- input
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        let (shift, ctrl) = ui.input(|i| (i.modifiers.shift, i.modifiers.ctrl || i.modifiers.command));
        let pan_drag = resp.dragged_by(egui::PointerButton::Secondary)
            || resp.dragged_by(egui::PointerButton::Middle)
            || (resp.dragged_by(egui::PointerButton::Primary) && shift);
        if resp.dragged() {
            let d = resp.drag_delta();
            if pan_drag {
                let (right, up) = self.cam_axes();
                let k = self.goal.dist * 0.0016;
                self.goal.target += (-right * d.x + up * d.y) * k;
            } else {
                self.goal.yaw -= d.x * 0.008;
                self.goal.pitch = (self.goal.pitch + d.y * 0.008).clamp(-1.5607, 1.5607);
            }
            self.auto_rotate = false;
            // follow the mouse directly while dragging: no lag
            self.cam = Orbit { target: self.goal.target, ..self.cam };
            self.cam.yaw = self.goal.yaw;
            self.cam.pitch = self.goal.pitch;
        }
        if resp.hovered() {
            let (scroll, zoom) = ui.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
            let f = zoom.recip() * (-scroll * 0.0022).exp();
            if (f - 1.0).abs() > 1e-4 {
                let max = self.data.as_ref().map(|d| (d.max - d.min).length() * 6.0).unwrap_or(500.0);
                self.goal.dist = (self.goal.dist * f).clamp(2.0, max.max(20.0));
            }
            if !ui.ctx().egui_wants_keyboard_input() {
                ui.input(|i| {
                    if i.key_pressed(egui::Key::F) || i.key_pressed(egui::Key::Home) {
                        self.need_preset(Preset::Iso);
                    }
                    if i.key_pressed(egui::Key::T) {
                        self.need_preset(Preset::Top);
                    }
                    if i.key_pressed(egui::Key::B) {
                        self.need_preset(Preset::Bottom);
                    }
                });
            }
        }
        if self.auto_rotate {
            self.goal.yaw += dt * 0.35;
        }
        let k = 1.0 - (-dt * 11.0).exp();
        self.cam.lerp(&self.goal, k);
        let explode_goal = if self.explode > 0.0 { self.explode } else { 0.0 };
        self.explode_now += (explode_goal - self.explode_now) * k;
        let xg = if self.xray { 1.0 } else { 0.0 };
        self.xray_now += (xg - self.xray_now) * k;
        let animating = !self.cam.close_to(&self.goal)
            || (self.explode_now - explode_goal).abs() > 0.001
            || (self.xray_now - xg).abs() > 0.002
            || self.auto_rotate
            || !ai_focus.is_empty()
            || self.loading.is_some();
        if animating {
            ui.ctx().request_repaint();
        }

        // ---------------------------------------------------------------- picking
        let ppp = ui.ctx().pixels_per_point();
        let size = [((rect.width() * ppp) as u32).max(1), ((rect.height() * ppp) as u32).max(1)];
        let aspect = size[0] as f32 / size[1] as f32;
        let (view_proj, eye) = self.matrices(aspect);
        self.hovered = None;
        if let (Some(p), Some(d)) = (resp.hover_pos(), &self.data) {
            if self.show_parts {
                self.hovered = pick(d, view_proj, rect, p, self.explode_now);
            }
        }
        if let Some(h) = self.hovered {
            let name = self.data.as_ref().unwrap().parts[h].name.clone();
            out.hovered = Some(name.clone());
            if resp.clicked() {
                out.clicked = Some((name.clone(), shift || ctrl));
            }
            if resp.double_clicked() {
                out.double_clicked = Some(name.clone());
                self.focus_part(&name);
            }
            if resp.secondary_clicked() {
                out.context_menu_ref = Some(name);
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        } else if resp.clicked() {
            out.clicked_empty = true;
        }
        if resp.dragged() {
            ui.ctx().set_cursor_icon(if pan_drag { egui::CursorIcon::Move } else { egui::CursorIcon::Grabbing });
        }

        // ---------------------------------------------------------------- render
        let gpu = self.gpu.as_mut().unwrap();
        if gpu.scene.is_none() {
            if let Some(d) = &self.data {
                gpu.upload(d);
                self.flags_cache.clear();
            }
        }
        if let Some(d) = &self.data {
            let pulse = ((time * 4.0).sin() * 0.5 + 0.5) > 0.5;
            let flags: Vec<u32> = d
                .parts
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let mut f = 0u32;
                    if i > 0 && selection.contains(&p.name) {
                        f |= 1;
                    }
                    if Some(i) == self.hovered {
                        f |= 2;
                    }
                    if p.bottom {
                        f |= 4;
                    }
                    if i > 0 && ai_focus.contains(&p.name) && pulse {
                        f |= 8;
                    }
                    f
                })
                .collect();
            if flags != self.flags_cache {
                if let Some(s) = &gpu.scene {
                    gpu.rs.queue.write_buffer(&s.flags, 0, bytemuck::cast_slice(&flags));
                }
                self.flags_cache = flags;
            }
        }
        let (center, radius, plane) = match &self.data {
            Some(d) => ((d.min + d.max) * 0.5, (d.max - d.min).length() * 0.5, d.min.y - 0.6),
            None => (Vec3::ZERO, 40.0, -1.0),
        };
        let light = (Vec3::new(0.35, 1.0, 0.55)).normalize();
        let u = Uniforms {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: view_proj.inverse().to_cols_array_2d(),
            eye: [eye.x, eye.y, eye.z, 1.0],
            light: [light.x, light.y, light.z, 0.0],
            params: [self.explode_now, time as f32, self.xray_now, 0.0],
            grid: [plane, if radius > 60.0 { 10.0 } else { 5.0 }, radius * 6.0, 0.0],
            center: [center.x, center.y, center.z, radius],
        };
        let tex = gpu.render(size, &u, self.show_parts);
        painter.image(tex, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);

        if let Some(e) = &self.error {
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, e, egui::FontId::proportional(14.0), crate::theme::ERROR);
        } else if self.data.is_none() {
            let msg = if self.loading.is_some() { "Loading 3D model…" } else { "Exporting 3D model from KiCad…" };
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, msg, egui::FontId::proportional(15.0), crate::theme::TEXT_DIM);
        }
        out.response = Some(resp);
        out
    }

    fn need_preset(&mut self, p: Preset) {
        self.preset(p);
    }

    fn cam_axes(&self) -> (Vec3, Vec3) {
        let eye = self.cam.eye();
        let fwd = (self.cam.target - eye).normalize();
        let right = fwd.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(fwd).normalize();
        (right, up)
    }

    fn matrices(&self, aspect: f32) -> (Mat4, Vec3) {
        let eye = self.cam.eye();
        let up = if self.cam.pitch.abs() > 1.55 { Vec3::new(-self.cam.yaw.sin(), 0.0, -self.cam.yaw.cos()) * self.cam.pitch.signum() } else { Vec3::Y };
        let view = look_at(eye, self.cam.target, up);
        let near = (self.cam.dist * 0.02).max(0.05);
        let proj = perspective(0.62, aspect.max(0.1), near, self.cam.dist * 20.0 + 500.0);
        (proj * view, eye)
    }
}

/// Ray-cast the mouse against the parts' bounding boxes, nearest hit wins.
fn pick(d: &MeshData, view_proj: Mat4, rect: Rect, p: Pos2, explode: f32) -> Option<usize> {
    let ndc = Vec2::new((p.x - rect.left()) / rect.width() * 2.0 - 1.0, 1.0 - (p.y - rect.top()) / rect.height() * 2.0);
    let inv = view_proj.inverse();
    let a = inv * Vec4::new(ndc.x, ndc.y, 0.0, 1.0);
    let b = inv * Vec4::new(ndc.x, ndc.y, 1.0, 1.0);
    let o = a.truncate() / a.w;
    let dir = (b.truncate() / b.w - o).normalize();
    let mut best: Option<(usize, f32)> = None;
    for (i, part) in d.parts.iter().enumerate().skip(1) {
        let off = Vec3::Y * explode_offset(i as u32, part.bottom, explode);
        if let Some(t) = ray_box(o, dir, part.min + off, part.max + off) {
            if best.is_none_or(|(_, bt)| t < bt) {
                best = Some((i, t));
            }
        }
    }
    best.map(|(i, _)| i)
}

fn explode_offset(part: u32, bottom: bool, explode: f32) -> f32 {
    // keep in sync with the vertex shader
    let dir = if bottom { -1.0 } else { 1.0 };
    dir * explode * (4.0 + (part % 3) as f32 * 2.0)
}

fn ray_box(o: Vec3, d: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let inv = d.recip();
    let t1 = (min - o) * inv;
    let t2 = (max - o) * inv;
    let tmin = t1.min(t2).max_element();
    let tmax = t1.max(t2).min_element();
    (tmax >= tmin.max(0.0)).then_some(tmin.max(0.0))
}

// ------------------------------------------------------------------------------------------ loading

fn load_glb(path: &Path) -> Result<MeshData, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Can't read {}: {e}", path.display()))?;
    let gltf = gltf::Gltf::from_slice(&bytes).map_err(|e| format!("Bad GLB: {e}"))?;
    let blob = gltf.blob.clone();
    let doc = &gltf.document;
    let scene = doc.default_scene().or_else(|| doc.scenes().next()).ok_or("GLB has no scene")?;

    let mut parts = vec![Part { name: String::new(), min: Vec3::splat(f32::MAX), max: Vec3::splat(f32::MIN), bottom: false }];
    // three buckets of triangles: parts opaque, board opaque, transparent
    let mut buckets: [Vec<u32>; 3] = Default::default();
    let mut vertices: Vec<Vertex> = Vec::new();
    // metres (glTF) -> millimetres
    let root = Mat4::from_scale(Vec3::splat(1000.0));

    struct Ctx<'a> {
        blob: Option<&'a [u8]>,
        vertices: &'a mut Vec<Vertex>,
        buckets: &'a mut [Vec<u32>; 3],
        parts: &'a mut Vec<Part>,
    }
    fn walk(c: &mut Ctx, node: gltf::Node, parent: Mat4, part: u32, depth: usize) {
        let m = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        // a named child of the root is a component, e.g. "U1"; "=>[0:1:1:3]" nodes are mesh instances
        let mut part = part;
        if part == 0 && depth <= 1 {
            if let Some(n) = node.name().filter(|n| !n.is_empty() && !n.starts_with("=>")) {
                c.parts.push(Part { name: n.to_string(), min: Vec3::splat(f32::MAX), max: Vec3::splat(f32::MIN), bottom: false });
                part = (c.parts.len() - 1) as u32;
            }
        }
        if let Some(mesh) = node.mesh() {
            let nm = Mat3::from_mat4(m).inverse().transpose();
            for prim in mesh.primitives() {
                if prim.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let mat = prim.material();
                let pbr = mat.pbr_metallic_roughness();
                let mut col = pbr.base_color_factor();
                let translucent = col[3] < 0.88;
                if translucent {
                    // solder mask: mostly opaque so the board reads as a real green board
                    col[3] = col[3].max(0.93);
                }
                let reader = prim.reader(|b| match b.source() {
                    gltf::buffer::Source::Bin => c.blob,
                    _ => None,
                });
                let Some(pos) = reader.read_positions() else { continue };
                let pos: Vec<[f32; 3]> = pos.collect();
                let nrm: Vec<[f32; 3]> = reader.read_normals().map(|n| n.collect()).unwrap_or_default();
                let base = c.vertices.len() as u32;
                let p = &mut c.parts[part as usize];
                for (i, v) in pos.iter().enumerate() {
                    let w = m.transform_point3(Vec3::from(*v));
                    p.min = p.min.min(w);
                    p.max = p.max.max(w);
                    let n = nrm.get(i).map(|n| (nm * Vec3::from(*n)).normalize_or(Vec3::Y)).unwrap_or(Vec3::Y);
                    c.vertices.push(Vertex {
                        pos: w.into(),
                        nrm: n.into(),
                        col,
                        pbr: [pbr.metallic_factor(), pbr.roughness_factor()],
                        part,
                    });
                }
                let bucket = if translucent { 2 } else if part == 0 { 1 } else { 0 };
                match reader.read_indices() {
                    Some(ix) => c.buckets[bucket].extend(ix.into_u32().map(|i| i + base)),
                    None => c.buckets[bucket].extend(base..base + pos.len() as u32),
                }
            }
        }
        for ch in node.children() {
            walk(c, ch, m, part, depth + 1);
        }
    }
    {
        let mut c = Ctx { blob: blob.as_deref(), vertices: &mut vertices, buckets: &mut buckets, parts: &mut parts };
        for n in scene.nodes() {
            walk(&mut c, n, root, 0, 0);
        }
    }
    if vertices.is_empty() {
        return Err("The 3D model is empty".into());
    }
    let board = &parts[0];
    let (bmin, bmax) = if board.min.x <= board.max.x { (board.min, board.max) } else { (Vec3::ZERO, Vec3::ONE) };
    let mid = (bmin.y + bmax.y) * 0.5;
    let mut min = bmin;
    let mut max = bmax;
    for p in parts.iter_mut().skip(1) {
        if p.min.x > p.max.x {
            // a part without a 3D model: give it a small box at its origin so it can still be picked
            p.min = Vec3::ZERO;
            p.max = Vec3::ZERO;
        }
        p.bottom = (p.min.y + p.max.y) * 0.5 < mid;
        min = min.min(p.min);
        max = max.max(p.max);
    }
    let mut indices = Vec::new();
    let mut ranges: [std::ops::Range<u32>; 3] = Default::default();
    for (i, b) in buckets.iter().enumerate() {
        let s = indices.len() as u32;
        indices.extend_from_slice(b);
        ranges[i] = s..indices.len() as u32;
    }
    Ok(MeshData { vertices, indices, ranges, parts, min, max })
}

// ------------------------------------------------------------------------------------------ GPU

const SHADER: &str = r#"
struct U {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light: vec4<f32>,
    params: vec4<f32>,
    grid: vec4<f32>,
    center: vec4<f32>,
};
@group(0) @binding(0) var<uniform> u: U;
@group(0) @binding(1) var<storage, read> flags: array<u32>;

struct VIn {
    @location(0) pos: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) col: vec4<f32>,
    @location(3) pbr: vec2<f32>,
    @location(4) part: u32,
};
struct VOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) nrm: vec3<f32>,
    @location(2) col: vec4<f32>,
    @location(3) pbr: vec2<f32>,
    @location(4) @interpolate(flat) part: u32,
};

@vertex
fn vs_main(v: VIn) -> VOut {
    var p = v.pos;
    if (v.part > 0u) {
        let f = flags[v.part];
        let dir = select(1.0, -1.0, (f & 4u) != 0u);
        p.y = p.y + dir * u.params.x * (4.0 + f32(v.part % 3u) * 2.0);
    }
    var o: VOut;
    o.clip = u.view_proj * vec4<f32>(p, 1.0);
    o.world = p;
    o.nrm = v.nrm;
    o.col = v.col;
    o.pbr = v.pbr;
    o.part = v.part;
    return o;
}

fn sky(d: vec3<f32>) -> vec3<f32> {
    let t = clamp(d.y * 0.5 + 0.5, 0.0, 1.0);
    return mix(vec3<f32>(0.02, 0.025, 0.03), vec3<f32>(0.55, 0.62, 0.72), t * t);
}

fn to_srgb(c: vec3<f32>) -> vec3<f32> {
    return pow(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
}

fn shade(i: VOut, front: bool) -> vec4<f32> {
    var n = normalize(i.nrm);
    let v = normalize(u.eye.xyz - i.world);
    if (dot(n, v) < 0.0) { n = -n; }
    let l = normalize(u.light.xyz);
    let l2 = normalize(vec3<f32>(-0.5, 0.45, -0.7));
    let h = normalize(l + v);
    let metal = i.pbr.x;
    let rough = clamp(i.pbr.y, 0.08, 1.0);
    let base = i.col.rgb;
    let diff = max(dot(n, l), 0.0);
    let diff2 = max(dot(n, l2), 0.0) * 0.35;
    let hemi = mix(vec3<f32>(0.05, 0.055, 0.07), vec3<f32>(0.30, 0.34, 0.40), n.y * 0.5 + 0.5);
    let shin = mix(160.0, 8.0, rough);
    let spec = pow(max(dot(n, h), 0.0), shin) * mix(0.25, 1.4, metal) * (1.0 - rough * 0.6);
    let fres = pow(1.0 - max(dot(n, v), 0.0), 4.0);
    let env = sky(reflect(-v, n));
    var c = base * (hemi + vec3<f32>(1.0, 0.97, 0.92) * diff * 1.1 + diff2) * (1.0 - metal * 0.6);
    c = c + mix(vec3<f32>(spec), base * spec, metal);
    c = c + env * mix(0.04 + fres * 0.25, 0.55, metal) * (1.0 - rough * 0.7) * mix(vec3<f32>(1.0), base, metal);

    let f = flags[i.part];
    let rim = pow(1.0 - max(dot(n, v), 0.0), 2.5);
    if ((f & 1u) != 0u) {
        let sel = vec3<f32>(0.13, 0.83, 0.93);
        c = mix(c, sel * 0.6, 0.35) + sel * (0.15 + rim * 1.6);
    } else if ((f & 8u) != 0u) {
        let ai = vec3<f32>(0.24, 0.86, 0.59);
        c = c + ai * (0.2 + rim * 1.4);
    }
    if ((f & 2u) != 0u) {
        c = c + vec3<f32>(0.9, 0.95, 1.0) * (0.08 + rim * 0.6);
    }
    var a = i.col.a;
    if (i.part == 0u) {
        a = a * (1.0 - u.params.z * 0.78);
    }
    return vec4<f32>(to_srgb(c), a);
}

@fragment
fn fs_main(i: VOut, @builtin(front_facing) ff: bool) -> @location(0) vec4<f32> {
    return shade(i, ff);
}

// ---- background: gradient + infinite fading grid under the board
struct BgOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_bg(@builtin(vertex_index) vi: u32) -> BgOut {
    let p = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u)) * 2.0 - 1.0;
    var o: BgOut;
    o.clip = vec4<f32>(p, 0.0, 1.0);
    o.ndc = p;
    return o;
}

@fragment
fn fs_bg(i: BgOut) -> @location(0) vec4<f32> {
    let a = u.inv_view_proj * vec4<f32>(i.ndc, 0.0, 1.0);
    let b = u.inv_view_proj * vec4<f32>(i.ndc, 1.0, 1.0);
    let o = a.xyz / a.w;
    let d = normalize(b.xyz / b.w - o);
    // dark studio gradient with a soft vignette
    let g = i.ndc.y * 0.5 + 0.5;
    var c = mix(vec3<f32>(0.035, 0.040, 0.050), vec3<f32>(0.075, 0.085, 0.105), g);
    c = c * (1.0 - 0.35 * dot(i.ndc * 0.7, i.ndc * 0.7));
    let plane = u.grid.x;
    if (d.y < -0.0001 && u.eye.y > plane) {
        let t = (plane - o.y) / d.y;
        let hit = o + d * t;
        let s = u.grid.y;
        let q = hit.xz / s;
        let fw = fwidth(q);
        let gl = abs(fract(q - 0.5) - 0.5) / max(fw, vec2<f32>(1e-4));
        let line = 1.0 - min(min(gl.x, gl.y), 1.0);
        let q5 = hit.xz / (s * 5.0);
        let fw5 = fwidth(q5);
        let gl5 = abs(fract(q5 - 0.5) - 0.5) / max(fw5, vec2<f32>(1e-4));
        let line5 = 1.0 - min(min(gl5.x, gl5.y), 1.0);
        let dist = length(hit.xz - u.center.xz);
        let fade = exp(-dist / max(u.grid.z * 0.35, 1.0));
        c = c + vec3<f32>(0.24, 0.86, 0.59) * (line * 0.05 + line5 * 0.10) * fade;
        // soft contact glow under the board
        let glow = exp(-dist * dist / max(u.center.w * u.center.w * 0.9, 1.0));
        c = c + vec3<f32>(0.10, 0.35, 0.26) * glow * 0.22;
    }
    return vec4<f32>(c, 1.0);
}
"#;

impl Gpu {
    fn new(rs: &egui_wgpu::RenderState) -> Self {
        let device = &rs.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("viewer3d"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("viewer3d_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("viewer3d_layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let vlayout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2, 4 => Uint32],
        };
        let make = |label: &str, vs: &str, fs: &str, with_vb: bool, depth_write: bool, compare: wgpu::CompareFunction, blend: Option<wgpu::BlendState>| {
            let buffers = if with_vb { vec![Some(vlayout.clone())] } else { vec![] };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vs),
                    buffers: &buffers,
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(compare),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState { count: MSAA, mask: !0, alpha_to_coverage_enabled: false },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    targets: &[Some(wgpu::ColorTargetState { format: COLOR_FORMAT, blend, write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let bg_pipe = make("viewer3d_bg", "vs_bg", "fs_bg", false, false, wgpu::CompareFunction::Always, None);
        let opaque_pipe = make("viewer3d_opaque", "vs_main", "fs_main", true, true, wgpu::CompareFunction::LessEqual, None);
        let blend_pipe = make(
            "viewer3d_blend",
            "vs_main",
            "fs_main",
            true,
            false,
            wgpu::CompareFunction::LessEqual,
            Some(wgpu::BlendState::ALPHA_BLENDING),
        );
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewer3d_uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let empty_flags = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewer3d_flags_empty"),
            contents: bytemuck::cast_slice(&[0u32; 4]),
            usage: wgpu::BufferUsages::STORAGE,
        });
        Self { rs: rs.clone(), bgl, ubuf, bg_pipe, opaque_pipe, blend_pipe, target: None, tex_id: None, scene: None, empty_flags }
    }

    fn upload(&mut self, d: &MeshData) {
        let device = &self.rs.device;
        let vbuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewer3d_vertices"),
            contents: bytemuck::cast_slice(&d.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let ibuf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("viewer3d_indices"),
            contents: bytemuck::cast_slice(&d.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let n = d.parts.len().max(4);
        let flags = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewer3d_flags"),
            size: (n * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = self.bind_group(&flags);
        self.scene = Some(GpuScene { vbuf, ibuf, flags, bind, ranges: d.ranges.clone() });
    }

    fn bind_group(&self, flags: &wgpu::Buffer) -> wgpu::BindGroup {
        self.rs.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("viewer3d_bind"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: self.ubuf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: flags.as_entire_binding() },
            ],
        })
    }

    fn ensure_target(&mut self, size: [u32; 2]) {
        if self.target.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let device = &self.rs.device;
        let ext = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        let tex = |label: &str, format, samples, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: ext,
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let msaa = tex("viewer3d_msaa", COLOR_FORMAT, MSAA, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let resolve = tex(
            "viewer3d_resolve",
            COLOR_FORMAT,
            1,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth = tex("viewer3d_depth", DEPTH_FORMAT, MSAA, wgpu::TextureUsages::RENDER_ATTACHMENT);
        {
            let mut r = self.rs.renderer.write();
            match self.tex_id {
                Some(id) => r.update_egui_texture_from_wgpu_texture(device, &resolve, wgpu::FilterMode::Linear, id),
                None => self.tex_id = Some(r.register_native_texture(device, &resolve, wgpu::FilterMode::Linear)),
            }
        }
        self.target = Some(Target { size, msaa, resolve, depth });
    }

    fn render(&mut self, size: [u32; 2], u: &Uniforms, show_parts: bool) -> egui::TextureId {
        self.ensure_target(size);
        let queue = &self.rs.queue;
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(u));
        let t = self.target.as_ref().unwrap();
        let empty_bind;
        let bind = match &self.scene {
            Some(s) => &s.bind,
            None => {
                empty_bind = self.bind_group(&self.empty_flags);
                &empty_bind
            }
        };
        let mut enc = self.rs.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("viewer3d") });
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewer3d_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &t.msaa,
                    resolve_target: Some(&t.resolve),
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Discard },
                    depth_slice: None,
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_bind_group(0, bind, &[]);
            pass.set_pipeline(&self.bg_pipe);
            pass.draw(0..3, 0..1);
            if let Some(s) = &self.scene {
                pass.set_vertex_buffer(0, s.vbuf.slice(..));
                pass.set_index_buffer(s.ibuf.slice(..), wgpu::IndexFormat::Uint32);
                let xray = u.params[2] > 0.01;
                pass.set_pipeline(&self.opaque_pipe);
                if show_parts && !s.ranges[0].is_empty() {
                    pass.draw_indexed(s.ranges[0].clone(), 0, 0..1);
                }
                if !xray && !s.ranges[1].is_empty() {
                    pass.draw_indexed(s.ranges[1].clone(), 0, 0..1);
                }
                pass.set_pipeline(&self.blend_pipe);
                if xray && !s.ranges[1].is_empty() {
                    pass.draw_indexed(s.ranges[1].clone(), 0, 0..1);
                }
                if !s.ranges[2].is_empty() {
                    pass.draw_indexed(s.ranges[2].clone(), 0, 0..1);
                }
            }
        }
        queue.submit([enc.finish()]);
        self.tex_id.unwrap()
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        if let Some(id) = self.tex_id {
            self.rs.renderer.write().free_texture(&id);
        }
    }
}

/// Right-handed view matrix.
fn look_at(eye: Vec3, center: Vec3, up: Vec3) -> Mat4 {
    let f = (center - eye).normalize();
    let s = f.cross(up).normalize();
    let u = s.cross(f);
    Mat4::from_cols(
        Vec4::new(s.x, u.x, -f.x, 0.0),
        Vec4::new(s.y, u.y, -f.y, 0.0),
        Vec4::new(s.z, u.z, -f.z, 0.0),
        Vec4::new(-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0),
    )
}

/// Right-handed perspective with wgpu's 0..1 depth range.
fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov_y * 0.5).tan();
    let r = far / (near - far);
    Mat4::from_cols(
        Vec4::new(f / aspect, 0.0, 0.0, 0.0),
        Vec4::new(0.0, f, 0.0, 0.0),
        Vec4::new(0.0, 0.0, r, -1.0),
        Vec4::new(0.0, 0.0, r * near, 0.0),
    )
}
