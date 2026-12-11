//! Parts Lab tab: test popular parts in software. tools/partlab.py does the work (library checks, ngspice benches,
//! board rules); this screen lists the catalog, runs a part, lets you change a bench's values and re-simulate, draws
//! the result, and shows what the board rules found on the open board.

use super::*;
use crate::theme::icon;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Param {
    pub key: String,
    pub label: String,
    pub unit: String,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub log: bool,
    pub choices: Option<Vec<Value>>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Metric {
    pub name: String,
    pub value: Option<f64>,
    pub unit: String,
    pub status: String,
    pub limit: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Mark {
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub label: String,
    pub status: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Axis {
    pub label: String,
    pub unit: String,
    pub log: bool,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Series {
    pub name: String,
    pub pts: Vec<[f64; 2]>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Plot {
    pub title: String,
    pub x: Axis,
    pub y: Axis,
    pub series: Vec<Series>,
    pub hlines: Vec<Mark>,
    pub vlines: Vec<Mark>,
    pub dot: Option<[f64; 2]>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Bench {
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub params: Vec<Param>,
    pub metrics: Vec<Metric>,
    pub notes: Vec<String>,
    pub plot: Option<Plot>,
    pub deck: Vec<String>,
    pub engine: String,
    pub status: String,
    pub error: Option<String>,
    pub ms: f64,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct LibTest {
    pub name: String,
    pub status: String,
    pub detail: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct PartResult {
    pub id: String,
    pub library: Vec<LibTest>,
    pub benches: Vec<Bench>,
    pub status: String,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct CatPart {
    pub id: String,
    pub name: String,
    pub category: String,
    pub maker: String,
    pub summary: String,
    pub datasheet: String,
    pub symbol: String,
    pub footprint: String,
    pub lcsc: String,
    pub benches: Vec<String>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Catalog {
    pub categories: Vec<String>,
    pub parts: Vec<CatPart>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct SuiteEntry {
    pub status: String,
    pub fails: Vec<String>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct Suite {
    pub time: f64,
    pub parts: BTreeMap<String, SuiteEntry>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(crate) struct BenchRef {
    #[serde(rename = "type")]
    pub kind: String,
    pub params: BTreeMap<String, f64>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(crate) struct BoardCheck {
    pub status: String,
    pub refs: Vec<String>,
    pub what: String,
    pub rule: String,
    pub part: Option<String>,
    pub bench: Option<BenchRef>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct BoardLab {
    pub board: Option<String>,
    pub matched: BTreeMap<String, String>,
    pub checks: Vec<BoardCheck>,
}

impl BoardLab {
    pub fn count(&self, s: &str) -> usize {
        self.checks.iter().filter(|c| c.status == s).count()
    }
}

#[derive(Clone, PartialEq)]
enum Run {
    Catalog,
    Suite,
    Part(String),
    Bench(String, usize),
    Board,
}

/// The board report's pseudo part id in the list.
const BOARD_ID: &str = "_board";

#[derive(Default)]
pub(super) struct LabState {
    catalog: Option<Catalog>,
    suite: Option<Suite>,
    results: HashMap<String, PartResult>,
    pub selected: String,
    query: String,
    running: Option<(Run, Receiver<JobEvent>, Instant, String)>,
    queued: Option<Run>,
    /// Bench values being edited: (part, bench index) -> values in the bench's parameter order.
    edits: HashMap<(String, usize), Vec<f64>>,
    pub board: Option<BoardLab>,
    board_mtime: Option<SystemTime>,
    board_name: String,
    show_deck: HashSet<(String, usize)>,
    error: Option<String>,
    tried: HashSet<String>,
    last_poll: Option<Instant>,
    /// Test hook AIPCB_LAB_SET: a bench run to start once the selected part has loaded.
    pub hook: Option<BenchRef>,
    /// Simulate mode: firmware or circuit simulation of the whole board (labsim.rs).
    pub sim: super::labsim::SimState,
}

/// "led:vs=5,r=47" -> BenchRef { kind: led, params: {vs: 5, r: 47} }.
pub(super) fn parse_hook(spec: &str) -> Option<BenchRef> {
    let (kind, rest) = spec.split_once(':').unwrap_or((spec, ""));
    let params = rest.split(',').filter_map(|kv| kv.split_once('=')).filter_map(|(k, v)| Some((k.trim().to_string(), v.trim().parse().ok()?))).collect();
    Some(BenchRef { kind: kind.trim().to_string(), params })
}

pub(super) fn st_color(s: &str) -> Color32 {
    match s {
        "pass" => theme::ACCENT,
        "warn" => theme::WARN,
        "fail" => theme::ERROR,
        _ => theme::TEXT_FAINT,
    }
}

fn st_icon(s: &str) -> &'static str {
    match s {
        "pass" => icon::CHECK,
        "warn" => icon::WARNING,
        "fail" => icon::ERROR,
        _ => icon::INFO,
    }
}

fn cat_icon(c: &str) -> &'static str {
    match c {
        "Microcontroller" => icon::CHIP,
        "Display" => icon::EYE,
        "LED" => icon::BULB,
        "Power" => icon::BOLT,
        "Sensor" => icon::RULER,
        "Interface" => icon::LINK,
        "Memory" => icon::LIBRARY,
        "Timing" => icon::HISTORY,
        "Driver" => icon::ROTATE,
        _ => icon::PARTS,
    }
}

/// 1234.5 -> "1.23 k" (engineering prefixes, three digits).
pub(super) fn eng(x: f64) -> String {
    if x.abs() < 1e-15 || !x.is_finite() {
        return "0".into();
    }
    let a = x.abs();
    for (f, p) in [(1e9, "G"), (1e6, "M"), (1e3, "k"), (1.0, ""), (1e-3, "m"), (1e-6, "µ"), (1e-9, "n"), (1e-12, "p")] {
        if a >= f * 0.9995 {
            let v = x / f;
            let s = if v.abs() >= 100.0 { format!("{v:.0}") } else if v.abs() >= 10.0 { format!("{v:.1}") } else { format!("{v:.2}") };
            let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
            return format!("{s}{}{p}", if p.is_empty() { "" } else { " " });
        }
    }
    format!("{x:.3e}")
}

fn value_text(v: f64) -> String {
    let a = v.abs();
    if a == 0.0 {
        "0".into()
    } else if (v - v.round()).abs() < 1e-9 && a < 1e7 {
        format!("{v:.0}")
    } else if a >= 1000.0 {
        format!("{v:.0}")
    } else if a >= 100.0 {
        format!("{v:.1}")
    } else if a >= 1.0 {
        format!("{v:.3}").trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        format!("{v:.4}").trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn load<T: for<'de> Deserialize<'de>>(p: &std::path::Path) -> Option<T> {
    serde_json::from_str(&std::fs::read_to_string(p).ok()?).ok()
}

impl Studio {
    fn lab_dir(&self) -> PathBuf {
        self.root.join("build").join("_partlab")
    }

    fn lab_start(&mut self, run: Run) {
        if self.lab.running.is_some() {
            self.lab.queued = Some(run);
            return;
        }
        let mut args = vec!["run".to_string(), "tools/partlab.py".to_string()];
        let label;
        match &run {
            Run::Catalog => {
                args.push("catalog".into());
                label = "Loading the catalog".to_string();
            }
            Run::Suite => {
                args.push("test".into());
                label = "Running every test".to_string();
            }
            Run::Part(id) => {
                args.extend(["run".to_string(), id.clone()]);
                label = "Testing".to_string();
            }
            Run::Bench(id, i) => {
                let Some(b) = self.lab.results.get(id).and_then(|r| r.benches.get(*i)) else {
                    return;
                };
                args.extend(["run".to_string(), id.clone(), "--bench".into(), b.kind.clone()]);
                let vals = self.lab.edits.get(&(id.clone(), *i)).cloned().unwrap_or_else(|| b.params.iter().map(|p| p.value).collect());
                for (p, v) in b.params.iter().zip(vals) {
                    args.extend(["--set".to_string(), format!("{}={}", p.key, v)]);
                }
                label = "Simulating".to_string();
            }
            Run::Board => {
                args.extend(["board".to_string(), self.board.clone(), "--quiet".into()]);
                label = "Checking the board's parts".to_string();
            }
        }
        match jobs::spawn(&self.root, &PathBuf::from("uv"), &args, self.ctx.clone()) {
            Ok(rx) => {
                self.lab.error = None;
                self.lab.running = Some((run, rx, Instant::now(), label));
            }
            Err(e) => self.lab.error = Some(format!("Could not start uv: {e}")),
        }
    }

    /// Reads the running partlab.py's output; when it ends, loads what it wrote.
    pub(super) fn lab_pump(&mut self) {
        self.sim_pump();
        if self.lab.last_poll.is_none_or(|t| t.elapsed().as_secs_f32() > 1.0) {
            self.lab.last_poll = Some(Instant::now());
            self.lab_poll_board();
        }
        let Some((run, rx, _, _)) = &self.lab.running else {
            return;
        };
        let mut done = None;
        let mut lines = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            match ev {
                JobEvent::Line(l) => lines.push(l),
                JobEvent::Exited(c) => done = Some(c),
            }
        }
        let run = run.clone();
        if let Some((_, _, _, label)) = &mut self.lab.running {
            if let Some(last) = lines.iter().rev().find(|l| !l.trim().is_empty()) {
                if last.starts_with("PARTS LAB") || last.starts_with("PARTS ") {
                    *label = last.clone();
                }
            }
        }
        let tail: String = lines.iter().rev().take(6).rev().cloned().collect::<Vec<_>>().join("\n");
        let Some(code) = done else {
            return;
        };
        self.lab.running = None;
        let dir = self.lab_dir();
        match &run {
            Run::Catalog => {
                self.lab.catalog = load(&dir.join("catalog.json"));
                if self.lab.catalog.is_none() {
                    self.lab.error = Some(format!("The catalog did not load (exit {code}). {tail}"));
                }
            }
            Run::Suite => {
                self.lab.suite = load(&dir.join("results.json"));
                self.lab.results.clear();
                self.lab.edits.clear();
                self.lab.tried.clear();
                let (p, w, f) = self.lab.suite.as_ref().map(|s| {
                    let n = |k: &str| s.parts.values().filter(|e| e.status == k).count();
                    (n("pass"), n("warn"), n("fail"))
                }).unwrap_or_default();
                self.toast(format!("Parts Lab: {p} pass, {w} warn, {f} fail"), if f > 0 { theme::ERROR } else { theme::ACCENT });
            }
            Run::Part(id) => match load::<PartResult>(&dir.join("parts").join(format!("{id}.json"))) {
                Some(r) => {
                    self.lab.results.insert(id.clone(), r);
                }
                None => self.lab.error = Some(format!("{id}: the test did not finish (exit {code}). {tail}")),
            },
            Run::Bench(id, i) => match load::<PartResult>(&dir.join("bench.json")) {
                Some(mut r) if r.id == *id && !r.benches.is_empty() => {
                    if let Some(res) = self.lab.results.get_mut(id) {
                        if let Some(slot) = res.benches.get_mut(*i) {
                            *slot = r.benches.remove(0);
                        }
                        res.library = r.library;
                        let rank = |s: &str| match s {
                            "fail" => 2,
                            "warn" => 1,
                            _ => 0,
                        };
                        let worst = res.library.iter().map(|t| t.status.as_str()).chain(res.benches.iter().map(|b| b.status.as_str())).max_by_key(|s| rank(s)).unwrap_or("pass");
                        res.status = if rank(worst) == 0 { "pass".into() } else { worst.to_string() };
                    }
                }
                _ => self.lab.error = Some(format!("The simulation did not finish (exit {code}). {tail}")),
            },
            Run::Board => {
                self.lab.board_mtime = None; // reload below
            }
        }
        if let Some(q) = self.lab.queued.take() {
            self.lab_start(q);
        }
    }

    /// Loads files on first use and when they change; called every frame while the Lab tab is open.
    fn lab_refresh(&mut self) {
        let dir = self.lab_dir();
        if self.lab.catalog.is_none() && self.lab.running.is_none() && !self.lab.tried.contains("_catalog") {
            self.lab.tried.insert("_catalog".into());
            let cat = dir.join("catalog.json");
            let src = self.root.join("tools").join("partlab_catalog.py");
            let fresh = match (std::fs::metadata(&cat).and_then(|m| m.modified()), std::fs::metadata(&src).and_then(|m| m.modified())) {
                (Ok(a), Ok(b)) => a >= b,
                _ => false,
            };
            self.lab.catalog = if fresh { load(&cat) } else { None };
            self.lab.suite = load(&dir.join("results.json"));
            if self.lab.catalog.is_none() {
                self.lab_start(Run::Catalog);
            }
        }
        self.lab_poll_board();
        if self.lab.selected.is_empty() {
            self.lab.selected = if self.lab.board.as_ref().is_some_and(|b| !b.checks.is_empty()) { BOARD_ID.into() } else { "rp2040".into() };
        }
        let id = self.lab.selected.clone();
        if self.lab.results.contains_key(&id) && self.lab.running.is_none() {
            if let Some(h) = self.lab.hook.take() {
                self.lab_open_bench(&id, &h);
            }
        }
        if id != BOARD_ID && !self.lab.results.contains_key(&id) && !self.lab.tried.contains(&id) {
            self.lab.tried.insert(id.clone());
            match load::<PartResult>(&dir.join("parts").join(format!("{id}.json"))) {
                Some(r) => {
                    self.lab.results.insert(id, r);
                }
                None => self.lab_start(Run::Part(id)),
            }
        }
    }

    /// (id, name, category) of every catalog part, for the command palette (empty until the Lab has loaded once).
    pub(super) fn lab_catalog_names(&self) -> Vec<(String, String, String)> {
        let cat = self.lab.catalog.clone().or_else(|| load::<Catalog>(&self.lab_dir().join("catalog.json")));
        cat.map(|c| c.parts.into_iter().map(|p| (p.id, p.name, p.category)).collect()).unwrap_or_default()
    }

    pub(super) fn lab_check_board(&mut self) {
        self.lab_start(Run::Board);
    }

    /// build/<board>/partlab.json (written by every check.py): reloaded when it changes or the board switches.
    fn lab_poll_board(&mut self) {
        if self.lab.board_name != self.board {
            self.lab.board_name = self.board.clone();
            self.lab.board = None;
            self.lab.board_mtime = None;
        }
        let bf = self.root.join("build").join(&self.board).join("partlab.json");
        let mt = std::fs::metadata(&bf).and_then(|m| m.modified()).ok();
        if mt != self.lab.board_mtime {
            self.lab.board_mtime = mt;
            self.lab.board = load(&bf);
        }
    }

    /// Nothing running or about to run (the screenshot hook waits for this).
    pub(super) fn lab_idle(&self) -> bool {
        self.lab.running.is_none() && self.lab.queued.is_none() && (self.lab.hook.is_none() || self.tab != Tab::Lab) && self.sim_settled()
    }

    fn lab_busy(&self) -> bool {
        self.lab.running.is_some()
    }

    pub(super) fn lab_view(&mut self, ui: &mut egui::Ui, time: f64) {
        use super::labsim::LabMode;
        let all = ui.max_rect();
        let bar = Rect::from_min_size(all.min, egui::vec2(all.width(), 40.0));
        ui.painter().rect_filled(bar, CornerRadius::ZERO, theme::PANEL);
        ui.painter().hline(bar.x_range(), bar.bottom() - 0.5, Stroke::new(1.0, theme::BORDER));
        ui.scope_builder(egui::UiBuilder::new().max_rect(bar.shrink2(egui::vec2(12.0, 6.0))).layout(Layout::left_to_right(Align::Center)), |ui| {
            for (m, glyph, label, tip) in [
                (LabMode::Simulate, icon::PLAY, "Simulate", "Run the board: firmware on the microcontroller, or the circuit itself with ngspice"),
                (LabMode::Parts, icon::PARTS, "Part tests", "Test single parts: library checks and simulated benches"),
            ] {
                let on = self.lab.sim.mode == m;
                let b = egui::Button::new(RichText::new(format!("{glyph}  {label}")).size(theme::size::BODY).color(if on { theme::TEXT } else { theme::TEXT_DIM }).strong())
                    .fill(if on { with_alpha(theme::ACCENT, 34) } else { Color32::TRANSPARENT })
                    .stroke(Stroke::new(1.0, if on { with_alpha(theme::ACCENT, 140) } else { Color32::TRANSPARENT }))
                    .corner_radius(CornerRadius::same(theme::R_SM))
                    .min_size(egui::vec2(124.0, 28.0));
                if ui.add(b).on_hover_text(tip).clicked() {
                    self.lab.sim.mode = m;
                }
            }
            ui.add_space(10.0);
            let (eng, mcu) = self.sim_engine();
            let what = match (self.lab.sim.mode, eng) {
                (LabMode::Simulate, super::labsim::Engine::Firmware) => format!("{} · {mcu} runs your MicroPython; its pins drive the board's real parts", self.board),
                (LabMode::Simulate, _) => format!("{} · the whole circuit in ngspice: what happens when you plug it in", self.board),
                _ => "37 popular parts: symbols, footprints, datasheet pins, stock and SPICE benches".to_string(),
            };
            ui.label(RichText::new(what).size(theme::size::SMALL).color(theme::TEXT_FAINT));
        });
        let full = Rect::from_min_max(egui::pos2(all.left(), bar.bottom()), all.max);
        if self.lab.sim.mode == LabMode::Simulate {
            self.sim_view(ui, full, time);
            return;
        }
        self.lab_refresh();
        let list_w = if full.width() > 900.0 { 250.0 } else { 214.0 };
        let list = Rect::from_min_size(full.min, egui::vec2(list_w, full.height()));
        let main = Rect::from_min_max(egui::pos2(list.right() + 1.0, full.top()), full.max);
        ui.painter().rect_filled(list, CornerRadius::ZERO, theme::PANEL);
        ui.painter().vline(list.right() + 0.5, full.y_range(), Stroke::new(1.0, theme::BORDER));
        ui.scope_builder(egui::UiBuilder::new().max_rect(list.shrink2(egui::vec2(8.0, 8.0))).layout(Layout::top_down(Align::Min)), |ui| {
            self.lab_list(ui);
        });
        ui.scope_builder(egui::UiBuilder::new().max_rect(main).layout(Layout::top_down(Align::Min)), |ui| {
            egui::ScrollArea::vertical().id_salt("lab_main").auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(Margin { left: 18, right: 18, top: 14, bottom: 24 }).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some(e) = self.lab.error.clone() {
                        egui::Frame::new().fill(with_alpha(theme::ERROR, 24)).corner_radius(CornerRadius::same(theme::R_SM)).inner_margin(Margin::same(8)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(e).size(theme::size::SMALL).color(theme::ERROR));
                        });
                        ui.add_space(8.0);
                    }
                    if self.lab.selected == BOARD_ID {
                        self.lab_board_page(ui, time);
                    } else {
                        self.lab_part_page(ui, time);
                    }
                });
            });
        });
        if self.lab_busy() {
            ui.ctx().request_repaint();
        }
    }

    fn lab_list(&mut self, ui: &mut egui::Ui) {
        let busy = self.lab_busy();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}  Parts Lab", icon::PARTS)).size(theme::size::SUBHEAD).strong().color(theme::TEXT));
        });
        ui.add_space(6.0);
        ui.add(egui::TextEdit::singleline(&mut self.lab.query).hint_text(format!("{}  Search parts", icon::SEARCH)).desired_width(f32::INFINITY));
        ui.add_space(6.0);
        let label = if matches!(self.lab.running.as_ref().map(|r| &r.0), Some(Run::Suite)) { "Running every test…" } else { "Run every test" };
        if theme::primary_button_sized(ui, label, !busy, egui::vec2(ui.available_width(), 30.0))
            .on_hover_text("tools/partlab.py test: symbols, footprints, datasheet pins, LCSC stock and every simulated bench, for each part")
            .clicked()
        {
            self.lab_start(Run::Suite);
        }
        if let Some(s) = &self.lab.suite {
            let n = |k: &str| s.parts.values().filter(|e| e.status == k).count();
            ui.label(RichText::new(format!("{} passed · {} warnings · {} failed", n("pass"), n("warn"), n("fail"))).size(theme::size::CAPTION).color(theme::TEXT_DIM));
        }
        ui.add_space(6.0);
        let q = self.lab.query.to_lowercase();
        let Some(cat) = self.lab.catalog.clone() else {
            ui.label(RichText::new("Loading the catalog…").size(theme::size::SMALL).color(theme::TEXT_DIM));
            return;
        };
        let mut pick = None;
        egui::ScrollArea::vertical().id_salt("lab_list").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            // this board first
            if let Some(b) = &self.lab.board {
                if q.is_empty() || "board".contains(&q) {
                    ui.label(theme::section_label(&format!("This board · {}", self.board)));
                    let st = if b.count("fail") > 0 { "fail" } else if b.count("warn") > 0 { "warn" } else { "pass" };
                    let txt = format!("{} known parts, {} checks", b.matched.len(), b.checks.len());
                    if self.lab_row(ui, BOARD_ID, icon::CHECKLIST, "Board check", &txt, st) {
                        pick = Some(BOARD_ID.to_string());
                    }
                    ui.add_space(6.0);
                }
            }
            for c in &cat.categories {
                let parts: Vec<&CatPart> = cat
                    .parts
                    .iter()
                    .filter(|p| &p.category == c)
                    .filter(|p| q.is_empty() || format!("{} {} {} {}", p.name, p.id, p.maker, p.summary).to_lowercase().contains(&q))
                    .collect();
                if parts.is_empty() {
                    continue;
                }
                ui.label(theme::section_label(c));
                for p in parts {
                    let st = self
                        .lab
                        .results
                        .get(&p.id)
                        .map(|r| r.status.clone())
                        .or_else(|| self.lab.suite.as_ref().and_then(|s| s.parts.get(&p.id)).map(|e| e.status.clone()))
                        .unwrap_or_default();
                    let on_board: Vec<&String> = self.lab.board.as_ref().map(|b| b.matched.iter().filter(|(_, id)| **id == p.id).map(|(r, _)| r).collect()).unwrap_or_default();
                    let sub = if on_board.is_empty() { p.maker.clone() } else { format!("on board: {}", on_board.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")) };
                    if self.lab_row(ui, &p.id, cat_icon(&p.category), &p.name, &sub, &st) {
                        pick = Some(p.id.clone());
                    }
                }
                ui.add_space(6.0);
            }
        });
        if let Some(id) = pick {
            self.lab.selected = id;
        }
    }

    /// One list row; true when clicked.
    fn lab_row(&self, ui: &mut egui::Ui, id: &str, glyph: &str, name: &str, sub: &str, status: &str) -> bool {
        let w = ui.available_width();
        let (r, resp) = ui.allocate_exact_size(egui::vec2(w, 36.0), egui::Sense::click());
        let sel = self.lab.selected == id;
        let p = ui.painter();
        let hov = fx::ease(ui.ctx(), egui::Id::unique(("labrow", id)), resp.hovered(), 0.15);
        if sel {
            p.rect_filled(r, CornerRadius::same(theme::R_SM), with_alpha(theme::ACCENT, 26));
            p.rect_filled(Rect::from_min_size(r.min + egui::vec2(0.0, 7.0), egui::vec2(2.5, r.height() - 14.0)), 1.0, theme::ACCENT);
        } else if hov > 0.0 {
            p.rect_filled(r, CornerRadius::same(theme::R_SM), with_alpha(theme::HOVER, (hov * 255.0) as u8));
        }
        p.text(egui::pos2(r.left() + 16.0, r.center().y), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(13.0), if sel { theme::ACCENT } else { theme::TEXT_DIM });
        let clip = Rect::from_min_max(egui::pos2(r.left() + 30.0, r.top()), egui::pos2(r.right() - 18.0, r.bottom()));
        let pc = p.with_clip_rect(clip);
        pc.text(egui::pos2(clip.left(), r.top() + 11.0), egui::Align2::LEFT_CENTER, name, egui::FontId::proportional(theme::size::SMALL), theme::TEXT);
        pc.text(egui::pos2(clip.left(), r.top() + 25.0), egui::Align2::LEFT_CENTER, sub, egui::FontId::proportional(theme::size::CAPTION), theme::TEXT_FAINT);
        if !status.is_empty() {
            p.circle_filled(egui::pos2(r.right() - 9.0, r.center().y), 3.5, st_color(status));
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        resp.clicked()
    }

    fn lab_running_line(&self, ui: &mut egui::Ui, time: f64) {
        if let Some((_, _, t0, label)) = &self.lab.running {
            ui.horizontal(|ui| {
                fx::typing_dots(ui, theme::ACCENT, time);
                ui.label(RichText::new(format!("{label}… {:.1} s", t0.elapsed().as_secs_f32())).size(theme::size::SMALL).color(theme::TEXT_DIM));
            });
        }
    }

    fn lab_part_page(&mut self, ui: &mut egui::Ui, time: f64) {
        let id = self.lab.selected.clone();
        let Some(part) = self.lab.catalog.as_ref().and_then(|c| c.parts.iter().find(|p| p.id == id)).cloned() else {
            self.lab_running_line(ui, time);
            return;
        };
        let busy = self.lab_busy();
        let res = self.lab.results.get(&id).cloned();
        // header
        ui.horizontal(|ui| {
            theme::icon_tile(ui, cat_icon(&part.category), theme::SELECT, 44.0);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(&part.name).size(theme::size::TITLE).strong().color(theme::TEXT));
                ui.label(RichText::new(format!("{} · {}", part.maker, part.category)).size(theme::size::SMALL).color(theme::TEXT_DIM));
            });
            if let Some(r) = &res {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let s = &r.status;
                    let word = match s.as_str() {
                        "pass" => "All tests pass",
                        "warn" => "Passes with warnings",
                        "fail" => "Tests fail",
                        _ => "",
                    };
                    theme::pill(with_alpha(st_color(s), 30)).show(ui, |ui| {
                        ui.label(RichText::new(format!("{}  {word}", st_icon(s))).size(theme::size::SMALL).strong().color(st_color(s)));
                    });
                });
            }
        });
        ui.add_space(6.0);
        ui.label(RichText::new(&part.summary).size(theme::size::BODY).color(theme::TEXT));
        ui.add_space(8.0);
        let mut send = None;
        ui.horizontal_wrapped(|ui| {
            if theme::primary_button(ui, &format!("{}  Run tests", icon::PLAY), !busy, 30.0).on_hover_text("Library checks and every bench with the datasheet values").clicked() {
                self.lab.edits.retain(|k, _| k.0 != id);
                self.lab_start(Run::Part(id.clone()));
            }
            let who = self.backend_name();
            if ui
                .add_enabled(self.agent.is_none(), egui::Button::new(format!("{}  Ask {who} to add it", icon::SPARKLE)).min_size(egui::vec2(0.0, 30.0)))
                .on_hover_text("The AI adds this part to circuits/<board>.py with the parts its datasheet asks for")
                .clicked()
            {
                send = Some(format!(
                    "Add a {} to this board ({}). Use symbol {} and footprint {}{}. Add what its datasheet asks for around it \
                     (decoupling, pull-ups, crystal or other support parts), connect it sensibly to what is already there, build, \
                     then run `uv run tools/partlab.py board {}` and fix what it reports.",
                    part.name,
                    self.board,
                    part.symbol,
                    part.footprint,
                    if part.lcsc.is_empty() { String::new() } else { format!(", LCSC {}", part.lcsc) },
                    self.board
                ));
            }
            if !part.datasheet.is_empty() && ui.add(egui::Button::new(format!("{}  Datasheet", icon::DOC)).min_size(egui::vec2(0.0, 30.0))).on_hover_text(&part.datasheet).clicked() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&part.datasheet));
            }
        });
        ui.add_space(4.0);
        self.lab_running_line(ui, time);
        ui.add_space(6.0);
        // what the board rules found for this part on the open board
        self.lab_on_board(ui, &id, &mut send);
        // library
        ui.label(theme::section_label("Library"));
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            let chips = [("Symbol", part.symbol.clone()), ("Footprint", part.footprint.clone()), ("LCSC", part.lcsc.clone())];
            for (k, v) in chips.iter().filter(|(_, v)| !v.is_empty()) {
                ui.horizontal(|ui| {
                    ui.add_sized([70.0, 16.0], egui::Label::new(RichText::new(*k).size(theme::size::CAPTION).color(theme::TEXT_FAINT)));
                    if *k == "LCSC" {
                        ui.hyperlink_to(RichText::new(v).size(theme::size::SMALL).monospace(), format!("https://www.lcsc.com/product-detail/{v}.html"));
                    } else {
                        ui.label(RichText::new(v).size(theme::size::SMALL).monospace().color(theme::TEXT));
                    }
                });
            }
            if let Some(r) = &res {
                ui.separator();
                for t in &r.library {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(st_icon(&t.status)).size(12.0).color(st_color(&t.status)));
                        ui.label(RichText::new(&t.name).size(theme::size::SMALL).strong().color(theme::TEXT));
                        ui.add(egui::Label::new(RichText::new(&t.detail).size(theme::size::SMALL).color(theme::TEXT_DIM)).wrap());
                    });
                }
            } else {
                ui.label(RichText::new("Not tested yet.").size(theme::size::SMALL).color(theme::TEXT_FAINT));
            }
        });
        ui.add_space(12.0);
        if let Some(r) = res {
            for (i, b) in r.benches.iter().enumerate() {
                self.lab_bench(ui, &id, i, b, time);
                ui.add_space(12.0);
            }
        }
        if let Some(s) = send {
            self.send(s);
        }
    }

    fn lab_on_board(&mut self, ui: &mut egui::Ui, id: &str, send: &mut Option<String>) {
        let Some(b) = self.lab.board.clone() else {
            return;
        };
        let refs: Vec<String> = b.matched.iter().filter(|(_, p)| *p == id).map(|(r, _)| r.clone()).collect();
        let checks: Vec<&BoardCheck> = b.checks.iter().filter(|c| c.part.as_deref() == Some(id) || c.refs.iter().any(|r| refs.contains(r))).collect();
        if refs.is_empty() && checks.is_empty() {
            return;
        }
        ui.label(theme::section_label(&format!("On your board · {}", refs.join(", "))));
        theme::card().fill(with_alpha(theme::SELECT, 14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            self.lab_checks(ui, &checks, send);
        });
        ui.add_space(12.0);
    }

    /// Board check rows: click shows the parts on the PCB; a check with bench values opens them on the bench.
    fn lab_checks(&mut self, ui: &mut egui::Ui, checks: &[&BoardCheck], _send: &mut Option<String>) {
        let mut show: Option<Vec<String>> = None;
        let mut bench: Option<(String, BenchRef)> = None;
        ui.spacing_mut().item_spacing.y = 3.0;
        let mut sorted: Vec<&&BoardCheck> = checks.iter().collect();
        sorted.sort_by_key(|c| match c.status.as_str() {
            "fail" => 0,
            "warn" => 1,
            "info" => 2,
            _ => 3,
        });
        for c in sorted {
            let row = ui.horizontal(|ui| {
                ui.label(RichText::new(st_icon(&c.status)).size(12.0).color(st_color(&c.status)));
                let what = c.what.replace(" kohm", " kΩ").replace(" ohm", " Ω");
                ui.add(egui::Label::new(RichText::new(what).size(theme::size::SMALL).color(if c.status == "pass" { theme::TEXT_DIM } else { theme::TEXT })).wrap());
            });
            let resp = row.response.interact(egui::Sense::click()).on_hover_text("Show on the board");
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                ui.painter().rect_filled(resp.rect.expand(2.0), CornerRadius::same(4), with_alpha(theme::HOVER, 120));
            }
            if resp.clicked() {
                show = Some(c.refs.clone());
            }
            if let (Some(br), Some(pid)) = (&c.bench, c.part.clone().or_else(|| self.lab_default_part(&c.bench.as_ref().unwrap().kind))) {
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    if ui
                        .add_enabled(!self.lab_busy(), egui::Button::new(RichText::new(format!("{}  Try on the bench", icon::PLAY)).size(theme::size::CAPTION)).small())
                        .on_hover_text("Open the bench with your board's values and simulate")
                        .clicked()
                    {
                        bench = Some((pid, br.clone()));
                    }
                });
            }
        }
        if let Some(refs) = show {
            self.selection = refs.iter().cloned().collect();
            if let Some(pos) = self.view.as_ref().and_then(|v| v.footprints.iter().find(|f| refs.first() == Some(&f.reference)).map(|f| f.pos)) {
                self.cam.glide_to(pos, self.cam.scale.max(30.0));
            }
            self.tab = Tab::Pcb;
        }
        if let Some((pid, br)) = bench {
            self.lab_open_bench(&pid, &br);
        }
    }

    /// A catalog part that has a bench of this type (for board checks on generic parts: LEDs, I2C, crystals).
    fn lab_default_part(&self, kind: &str) -> Option<String> {
        let pref = match kind {
            "led" => "led_red_0603",
            "i2c" => "ssd1306_i2c",
            "crystal" => "crystal_12mhz",
            "usbc" => "usb_c_16p",
            "ldo" => "ams1117_33",
            "ws2812" => "ws2812b",
            _ => "",
        };
        self.lab.catalog.as_ref()?.parts.iter().find(|p| p.id == pref || (pref.is_empty() && p.benches.iter().any(|b| b == kind))).map(|p| p.id.clone())
    }

    fn lab_open_bench(&mut self, pid: &str, br: &BenchRef) {
        self.lab.selected = pid.to_string();
        self.tab = Tab::Lab;
        self.lab.sim.mode = super::labsim::LabMode::Parts;
        let Some(res) = self.lab.results.get(pid).cloned() else {
            // not loaded yet: load the stored result first, then apply
            if let Some(r) = load::<PartResult>(&self.lab_dir().join("parts").join(format!("{pid}.json"))) {
                self.lab.results.insert(pid.to_string(), r);
                return self.lab_open_bench(pid, br);
            }
            self.lab_start(Run::Part(pid.to_string()));
            return;
        };
        if let Some((i, b)) = res.benches.iter().enumerate().find(|(_, b)| b.kind == br.kind) {
            let vals = b.params.iter().map(|p| br.params.get(&p.key).copied().unwrap_or(p.value)).collect();
            self.lab.edits.insert((pid.to_string(), i), vals);
            self.lab_start(Run::Bench(pid.to_string(), i));
        }
    }

    fn lab_bench(&mut self, ui: &mut egui::Ui, id: &str, i: usize, b: &Bench, time: f64) {
        let key = (id.to_string(), i);
        let busy = self.lab_busy();
        let mine = matches!(self.lab.running.as_ref().map(|r| &r.0), Some(Run::Bench(p, j)) if p == id && *j == i);
        let mut vals = self.lab.edits.get(&key).cloned().unwrap_or_else(|| b.params.iter().map(|p| p.value).collect());
        let mut changed = false;
        let mut commit = false;
        let mut reset = false;
        let st = if mine { "" } else { b.status.as_str() };
        egui::Frame::new()
            .fill(theme::CARD)
            .corner_radius(CornerRadius::same(theme::R_MD))
            .stroke(Stroke::new(1.0, if st.is_empty() { theme::BORDER } else { with_alpha(st_color(st), 90) }))
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                // title row
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if mine { icon::REFRESH } else { st_icon(st) }).size(14.0).color(if mine { theme::SELECT } else { st_color(st) }));
                    ui.label(RichText::new(&b.title).size(theme::size::SUBHEAD).strong().color(theme::TEXT));
                    let eng_txt = if b.engine == "ngspice" { format!("ngspice · {} ms", b.ms as i64) } else { "closed form".to_string() };
                    theme::pill(theme::PANEL_2).show(ui, |ui| {
                        ui.label(RichText::new(eng_txt).size(theme::size::CAPTION).color(theme::TEXT_DIM));
                    });
                    if mine {
                        fx::typing_dots(ui, theme::SELECT, time);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !b.deck.is_empty() {
                            let open = self.lab.show_deck.contains(&key);
                            if ui.add(egui::Button::new(RichText::new(if open { "Hide netlist" } else { "Netlist" }).size(theme::size::SMALL)).small()).on_hover_text("The SPICE deck ngspice ran").clicked() {
                                if open {
                                    self.lab.show_deck.remove(&key);
                                } else {
                                    self.lab.show_deck.insert(key.clone());
                                }
                            }
                        }
                        if ui.add_enabled(!busy && self.lab.edits.contains_key(&key), egui::Button::new(RichText::new("Reset").size(theme::size::SMALL)).small()).on_hover_text("Back to the datasheet values").clicked() {
                            reset = true;
                        }
                        if ui.add_enabled(!busy, egui::Button::new(RichText::new(format!("{}  Simulate", icon::PLAY)).size(theme::size::SMALL).color(theme::ACCENT)).small()).clicked() {
                            commit = true;
                        }
                    });
                });
                if let Some(e) = &b.error {
                    ui.label(RichText::new(e).size(theme::size::SMALL).color(theme::ERROR));
                }
                ui.add_space(6.0);
                let wide = ui.available_width() > 620.0;
                let mut params_ui = |ui: &mut egui::Ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    egui::Grid::new(("lab_params", id, i)).num_columns(2).spacing([8.0, 3.0]).show(ui, |ui| {
                        for (k, p) in b.params.iter().enumerate() {
                            let v = &mut vals[k];
                            ui.label(RichText::new(&p.label).size(theme::size::SMALL).color(theme::TEXT_DIM));
                            if let Some(ch) = &p.choices {
                                let names: Vec<String> = ch.iter().map(|c| c.as_str().map(|s| s.to_string()).unwrap_or_else(|| value_text(c.as_f64().unwrap_or(0.0)))).collect();
                                let numeric = ch.iter().all(|c| c.is_number());
                                let cur = if numeric { ch.iter().position(|c| (c.as_f64().unwrap_or(0.0) - *v).abs() < 1e-9).unwrap_or(0) } else { (*v as usize).min(names.len().saturating_sub(1)) };
                                let mut sel = cur;
                                egui::ComboBox::from_id_salt(("lab_choice", id, i, k))
                                    .width(130.0)
                                    .selected_text(format!("{}{}", names.get(cur).cloned().unwrap_or_default(), if p.unit.is_empty() { String::new() } else { format!(" {}", p.unit) }))
                                    .show_ui(ui, |ui| {
                                        for (n, name) in names.iter().enumerate() {
                                            ui.selectable_value(&mut sel, n, name);
                                        }
                                    });
                                if sel != cur {
                                    *v = if numeric { ch[sel].as_f64().unwrap_or(0.0) } else { sel as f64 };
                                    changed = true;
                                    commit = true;
                                }
                            } else {
                                let speed = if p.log { (*v).abs().max(1.0) * 0.01 } else if p.step > 0.0 { p.step } else { ((p.max - p.min) / 300.0).max(1e-6) };
                                let r = ui.add(
                                    egui::DragValue::new(v)
                                        .range(p.min..=p.max)
                                        .speed(speed)
                                        .custom_formatter(|x, _| value_text(x))
                                        .suffix(if p.unit.is_empty() { String::new() } else { format!(" {}", p.unit.replace("ohm", "Ω").replace("uF", "µF").replace("uH", "µH")) }),
                                );
                                if r.changed() {
                                    changed = true;
                                }
                                if r.drag_stopped() || r.lost_focus() {
                                    commit = true;
                                }
                            }
                            ui.end_row();
                        }
                    });
                };
                if wide {
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(egui::vec2(270.0, 10.0), Layout::top_down(Align::Min), |ui| {
                            params_ui(ui);
                            ui.add_space(8.0);
                            lab_metrics(ui, &b.metrics);
                        });
                        ui.add_space(10.0);
                        ui.vertical(|ui| {
                            if let Some(p) = &b.plot {
                                lab_plot(ui, p, 230.0, (id, i));
                            }
                        });
                    });
                } else {
                    params_ui(ui);
                    ui.add_space(8.0);
                    if let Some(p) = &b.plot {
                        lab_plot(ui, p, 200.0, (id, i));
                        ui.add_space(6.0);
                    }
                    lab_metrics(ui, &b.metrics);
                }
                if !b.notes.is_empty() {
                    ui.add_space(6.0);
                    for n in &b.notes {
                        ui.horizontal_top(|ui| {
                            ui.label(RichText::new(icon::BULB).size(12.0).color(theme::WARN));
                            let n = n.replace(" kohm", " kΩ").replace(" mohm", " mΩ").replace(" ohm", " Ω");
                            ui.add(egui::Label::new(RichText::new(n).size(theme::size::SMALL).color(theme::TEXT_DIM)).wrap());
                        });
                    }
                }
                if self.lab.show_deck.contains(&key) && !b.deck.is_empty() {
                    ui.add_space(6.0);
                    egui::Frame::new().fill(theme::BG).corner_radius(CornerRadius::same(theme::R_SM)).inner_margin(Margin::same(8)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(b.deck.join("\n")).size(theme::size::CAPTION).monospace().color(theme::TEXT_DIM));
                    });
                }
            });
        if reset {
            self.lab.edits.remove(&key);
            self.lab_start(Run::Part(id.to_string()));
            return;
        }
        if changed || self.lab.edits.contains_key(&key) {
            self.lab.edits.insert(key.clone(), vals);
        }
        if commit && !busy {
            if !self.lab.edits.contains_key(&key) {
                self.lab.edits.insert(key.clone(), b.params.iter().map(|p| p.value).collect());
            }
            self.lab_start(Run::Bench(id.to_string(), i));
        }
    }

    fn lab_board_page(&mut self, ui: &mut egui::Ui, time: f64) {
        let busy = self.lab_busy();
        let b = self.lab.board.clone().unwrap_or_default();
        ui.horizontal(|ui| {
            theme::icon_tile(ui, icon::CHECKLIST, theme::ACCENT, 44.0);
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(format!("Parts on {}", self.board)).size(theme::size::TITLE).strong().color(theme::TEXT));
                ui.label(
                    RichText::new(format!("{} known parts · {} errors · {} warnings · {} passed", b.matched.len(), b.count("fail"), b.count("warn"), b.count("pass")))
                        .size(theme::size::SMALL)
                        .color(theme::TEXT_DIM),
                );
            });
        });
        ui.add_space(6.0);
        ui.label(
            RichText::new("Every part the Lab knows is checked against its datasheet: supply range, decoupling, the pins it needs tied, pull-ups, LED currents, crystal load and USB-C CC, each simulated with your board's values.")
                .size(theme::size::BODY)
                .color(theme::TEXT),
        );
        ui.add_space(8.0);
        let mut send = None;
        ui.horizontal_wrapped(|ui| {
            if theme::primary_button(ui, &format!("{}  Check this board", icon::PLAY), !busy, 30.0).on_hover_text("uv run tools/partlab.py board (it also runs with every Check)").clicked() {
                self.lab_start(Run::Board);
            }
            let who = self.backend_name();
            let bad = b.count("fail") + b.count("warn");
            if ui
                .add_enabled(self.agent.is_none() && bad > 0, egui::Button::new(format!("{}  Ask {who} to fix", icon::SPARKLE)).min_size(egui::vec2(0.0, 30.0)))
                .on_hover_text(if bad > 0 { "The AI fixes what the part checks found" } else { "Nothing to fix" })
                .clicked()
            {
                send = Some(format!(
                    "Fix what the part checks found on this board: run `uv run tools/partlab.py board {}` (datasheet rules for each known part, \
                     simulated LED currents, I2C rise times, crystal load, USB-C CC and regulator heat). Change circuits/{}.py, build, and run it again \
                     until the errors are gone. Explain each fix in one line.",
                    self.board, self.board
                ));
            }
        });
        ui.add_space(4.0);
        self.lab_running_line(ui, time);
        ui.add_space(8.0);
        if b.checks.is_empty() {
            ui.label(RichText::new("No part checks yet: press Check this board.").size(theme::size::SMALL).color(theme::TEXT_FAINT));
        } else {
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let all: Vec<&BoardCheck> = b.checks.iter().collect();
                self.lab_checks(ui, &all, &mut send);
            });
        }
        if let Some(s) = send {
            self.send(s);
        }
    }
}

fn lab_metrics(ui: &mut egui::Ui, ms: &[Metric]) {
    ui.spacing_mut().item_spacing.y = 2.0;
    for m in ms {
        let Some(v) = m.value else {
            ui.horizontal(|ui| {
                ui.label(RichText::new(st_icon(&m.status)).size(11.0).color(st_color(&m.status)));
                ui.label(RichText::new(format!("{}: none", m.name)).size(theme::size::SMALL).color(theme::TEXT_DIM));
            });
            continue;
        };
        let row = ui.horizontal(|ui| {
            ui.label(RichText::new(st_icon(&m.status)).size(11.0).color(st_color(&m.status)));
            ui.label(RichText::new(&m.name).size(theme::size::SMALL).color(theme::TEXT_DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let unit = m.unit.replace("ohm", "Ω");
                ui.label(RichText::new(format!("{} {unit}", value_text(v))).size(theme::size::SMALL).monospace().strong().color(if m.status == "pass" { theme::TEXT } else { st_color(&m.status) }));
            });
        });
        if !m.limit.is_empty() {
            row.response.on_hover_text(&m.limit);
        }
    }
}

/// A line plot with linear or log axes, limit lines, a marker for the operating point and a hover readout.
fn lab_plot(ui: &mut egui::Ui, p: &Plot, h: f32, salt: (&str, usize)) {
    let w = ui.available_width().max(160.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, h), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, CornerRadius::same(theme::R_SM), theme::BG);
    let plot = Rect::from_min_max(rect.min + egui::vec2(52.0, 24.0), rect.max - egui::vec2(12.0, 26.0));
    let small = egui::FontId::proportional(theme::size::CAPTION);
    painter.text(rect.min + egui::vec2(10.0, 6.0), egui::Align2::LEFT_TOP, &p.title, egui::FontId::proportional(theme::size::SMALL), theme::TEXT);
    let tx = |v: f64, log: bool| if log { v.max(1e-30).log10() } else { v };
    let mut xs: Vec<f64> = p.series.iter().flat_map(|s| s.pts.iter().map(|q| tx(q[0], p.x.log))).collect();
    let mut ys: Vec<f64> = p.series.iter().flat_map(|s| s.pts.iter().map(|q| tx(q[1], p.y.log))).collect();
    if xs.is_empty() {
        return;
    }
    for m in &p.vlines {
        if let Some(x) = m.x {
            xs.push(tx(x, p.x.log));
        }
    }
    for m in &p.hlines {
        if let Some(y) = m.y {
            ys.push(tx(y, p.y.log));
        }
    }
    let (mut x0, mut x1) = xs.iter().fold((f64::MAX, f64::MIN), |a, &v| (a.0.min(v), a.1.max(v)));
    let (mut y0, mut y1) = ys.iter().fold((f64::MAX, f64::MIN), |a, &v| (a.0.min(v), a.1.max(v)));
    if x1 - x0 < 1e-12 {
        x0 -= 1.0;
        x1 += 1.0;
    }
    if y1 - y0 < 1e-12 {
        y0 -= 1.0;
        y1 += 1.0;
    }
    let pad = (y1 - y0) * 0.08;
    y1 += pad;
    if !p.y.log && y0 >= 0.0 && y0 < (y1 - y0) * 0.3 {
        y0 = 0.0;
    } else {
        y0 -= pad;
    }
    let sx = |v: f64| plot.left() + ((v - x0) / (x1 - x0)) as f32 * plot.width();
    let sy = |v: f64| plot.bottom() - ((v - y0) / (y1 - y0)) as f32 * plot.height();
    // grid and tick labels
    let ticks = |a: f64, b: f64, log: bool| -> Vec<f64> {
        if log {
            (a.floor() as i64..=b.ceil() as i64).map(|d| d as f64).filter(|d| *d >= a - 1e-9 && *d <= b + 1e-9).collect()
        } else {
            let raw = (b - a) / 5.0;
            let mag = 10f64.powf(raw.log10().floor());
            let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|s| *s >= raw).unwrap_or(raw);
            let mut t = (a / step).ceil() * step;
            let mut out = vec![];
            while t <= b + step * 1e-6 {
                out.push(t);
                t += step;
            }
            out
        }
    };
    let label = |v: f64, log: bool| if log { eng(10f64.powf(v)) } else { eng(v) };
    for t in ticks(x0, x1, p.x.log) {
        let x = sx(t);
        painter.vline(x, plot.y_range(), Stroke::new(1.0, with_alpha(theme::BORDER, 140)));
        painter.text(egui::pos2(x, plot.bottom() + 4.0), egui::Align2::CENTER_TOP, label(t, p.x.log), small.clone(), theme::TEXT_FAINT);
    }
    for t in ticks(y0, y1, p.y.log) {
        let y = sy(t);
        painter.hline(plot.x_range(), y, Stroke::new(1.0, with_alpha(theme::BORDER, 140)));
        painter.text(egui::pos2(plot.left() - 6.0, y), egui::Align2::RIGHT_CENTER, label(t, p.y.log), small.clone(), theme::TEXT_FAINT);
    }
    let unit = |a: &Axis| if a.unit.is_empty() { a.label.clone() } else { format!("{} ({})", a.label, a.unit.replace("ohm", "Ω")) };
    painter.text(egui::pos2(plot.right(), rect.bottom() - 4.0), egui::Align2::RIGHT_BOTTOM, unit(&p.x), small.clone(), theme::TEXT_DIM);
    painter.text(egui::pos2(rect.right() - 10.0, rect.top() + 7.0), egui::Align2::RIGHT_TOP, unit(&p.y), small.clone(), theme::TEXT_DIM);
    let dash = |a: egui::Pos2, b: egui::Pos2, c: Color32| {
        painter.extend(egui::Shape::dashed_line(&[a, b], Stroke::new(1.2, c), 5.0, 4.0));
    };
    for m in &p.hlines {
        if let Some(y) = m.y {
            let yy = sy(tx(y, p.y.log));
            let c = match m.status.as_str() {
                "fail" => theme::ERROR,
                "warn" => theme::WARN,
                _ => theme::TEXT_FAINT,
            };
            dash(egui::pos2(plot.left(), yy), egui::pos2(plot.right(), yy), with_alpha(c, 200));
            painter.text(egui::pos2(plot.right() - 4.0, yy - 2.0), egui::Align2::RIGHT_BOTTOM, &m.label, small.clone(), c);
        }
    }
    for m in &p.vlines {
        if let Some(x) = m.x {
            let xx = sx(tx(x, p.x.log));
            dash(egui::pos2(xx, plot.top()), egui::pos2(xx, plot.bottom()), with_alpha(theme::TEXT_DIM, 160));
            painter.text(egui::pos2(xx + 3.0, plot.bottom() - 2.0), egui::Align2::LEFT_BOTTOM, &m.label, small.clone(), theme::TEXT_DIM);
        }
    }
    let colors = [theme::SELECT, theme::ACCENT, theme::VIOLET, theme::PINK];
    let painter = painter.with_clip_rect(plot.expand(1.0));
    for (k, s) in p.series.iter().enumerate() {
        let c = colors[k % colors.len()];
        let line: Vec<egui::Pos2> = s.pts.iter().map(|q| egui::pos2(sx(tx(q[0], p.x.log)), sy(tx(q[1], p.y.log)))).collect();
        painter.add(egui::Shape::line(line.clone(), Stroke::new(5.0, with_alpha(c, 40))));
        painter.add(egui::Shape::line(line, Stroke::new(1.8, c)));
    }
    if let Some([x, y]) = p.dot {
        let at = egui::pos2(sx(tx(x, p.x.log)), sy(tx(y, p.y.log)));
        painter.circle_filled(at, 7.0, with_alpha(theme::ACCENT, 50));
        painter.circle_filled(at, 3.5, theme::ACCENT);
    }
    // hover readout on the first series
    if let (Some(pos), Some(s)) = (resp.hover_pos(), p.series.first()) {
        if plot.contains(pos) && !s.pts.is_empty() {
            let best = s.pts.iter().min_by(|a, b| (sx(tx(a[0], p.x.log)) - pos.x).abs().total_cmp(&(sx(tx(b[0], p.x.log)) - pos.x).abs())).unwrap();
            let at = egui::pos2(sx(tx(best[0], p.x.log)), sy(tx(best[1], p.y.log)));
            painter.vline(at.x, plot.y_range(), Stroke::new(1.0, with_alpha(theme::TEXT, 60)));
            painter.circle_stroke(at, 4.5, Stroke::new(1.5, theme::TEXT));
            let txt = format!("{} {}  ·  {} {}", eng(best[0]), p.x.unit.replace("ohm", "Ω"), eng(best[1]), p.y.unit.replace("ohm", "Ω"));
            let galley = painter.layout_no_wrap(txt, egui::FontId::monospace(theme::size::CAPTION), theme::TEXT);
            let mut box_at = at + egui::vec2(10.0, -26.0);
            if box_at.x + galley.size().x + 12.0 > plot.right() {
                box_at.x = at.x - galley.size().x - 22.0;
            }
            box_at.y = box_at.y.max(plot.top());
            let bg = Rect::from_min_size(box_at, galley.size() + egui::vec2(12.0, 8.0));
            painter.rect_filled(bg, CornerRadius::same(4), with_alpha(theme::PANEL_2, 240));
            painter.galley(box_at + egui::vec2(6.0, 4.0), galley, theme::TEXT);
        }
    }
    let _ = salt;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every result tools/partlab.py has written must load (skipped before the suite has run once).
    #[test]
    fn partlab_results_parse() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../build/_partlab");
        let Ok(rd) = std::fs::read_dir(dir.join("parts")) else {
            return;
        };
        let mut n = 0;
        for e in rd.flatten() {
            let text = std::fs::read_to_string(e.path()).unwrap();
            let r: PartResult = serde_json::from_str(&text).unwrap_or_else(|err| panic!("{}: {err}", e.path().display()));
            assert!(!r.library.is_empty(), "{}", e.path().display());
            for b in &r.benches {
                assert!(b.error.is_none(), "{} {}: {:?}", r.id, b.kind, b.error);
                assert!(!b.params.is_empty() && !b.metrics.is_empty());
            }
            n += 1;
        }
        let cat: Option<Catalog> = load(&dir.join("catalog.json"));
        assert!(n == 0 || cat.is_some_and(|c| c.parts.len() >= n));
    }

    #[test]
    fn number_formats() {
        assert_eq!(eng(4700.0), "4.7 k");
        assert_eq!(eng(-0.0), "0");
        assert_eq!(eng(0.000_33), "330 µ");
        assert_eq!(value_text(330.0), "330");
        assert_eq!(value_text(3.3), "3.3");
        assert_eq!(value_text(0.055), "0.055");
    }
}
