//! Lab → Simulate: run the board. Boards with an RP2040, ESP32 or STM32 run MicroPython firmware
//! (firmware/<board>/main.py) in tools/firmware.py, which drives the board's real parts; boards without one are
//! simulated as a circuit by tools/circuitsim.py (ngspice). Both play on the board view: LEDs glow, WS2812s show
//! their colours, servos turn, OLEDs draw, buttons can be pressed, and a logic analyser / scope runs underneath.

use super::*;
use crate::theme::icon;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::Arc;

#[derive(Default, PartialEq, Clone, Copy)]
pub(super) enum LabMode {
    #[default]
    Simulate,
    Parts,
}

#[derive(PartialEq, Clone, Copy)]
pub(crate) enum Engine {
    Firmware,
    Circuit,
}

struct SimProc {
    child: Child,
    stdin: Option<ChildStdin>,
    rx: Receiver<String>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct LedTrace {
    pub color: String,
    pub i: Vec<f64>,
}

#[derive(Deserialize, Default, Clone)]
#[serde(default)]
pub(super) struct CircuitRes {
    pub ok: bool,
    pub error: Option<String>,
    pub seconds: f64,
    pub t: Vec<f64>,
    pub leds: BTreeMap<String, LedTrace>,
    pub nets: BTreeMap<String, Vec<f64>>,
    pub notes: Vec<String>,
    pub deck: Vec<String>,
}

pub(super) struct SimState {
    pub mode: LabMode,
    proc: Option<SimProc>,
    hello: Option<Value>,
    devs: HashMap<String, Value>,
    pins: BTreeMap<String, Vec<(f64, u8)>>,
    pwm: HashMap<String, (f64, f64)>,
    console: Vec<(String, Color32)>,
    t_base: Option<Instant>,
    pub code: String,
    code_board: String,
    code_mtime: Option<SystemTime>,
    dirty: bool,
    err_line: Option<usize>,
    oled_tex: HashMap<String, (String, egui::TextureHandle)>,
    cam: Camera,
    cam_board: String,
    disk_board: String,
    circuit: Option<CircuitRes>,
    circuit_t0: Option<Instant>,
    circuit_job: Option<(Receiver<JobEvent>, Instant, String)>,
    pub seconds: f64,
    held: Vec<String>,
    ask: String,
    pressing: Option<String>,
    pots: HashMap<String, f64>,
    show_deck: bool,
    /// Start the simulation once the AI has finished writing (the Write it button).
    pub run_after_ai: bool,
    /// Test hook AIPCB_SIM=1: start the simulation as soon as the Lab opens.
    pub autorun: bool,
    /// Set with AIPCB_SIM: the screenshot waits until the run has shown something.
    pub hooked: bool,
    /// Test hook AIPCB_SIM_ASK: press Write it with this text once the Lab is open.
    pub ask_hook: Option<String>,
    /// main.py's modification time when Write it was pressed (run again once the AI changed it).
    ai_mtime: Option<SystemTime>,
}

impl Default for SimState {
    fn default() -> Self {
        Self {
            mode: LabMode::Simulate,
            proc: None,
            hello: None,
            devs: HashMap::new(),
            pins: BTreeMap::new(),
            pwm: HashMap::new(),
            console: vec![],
            t_base: None,
            code: String::new(),
            code_board: String::new(),
            code_mtime: None,
            dirty: false,
            err_line: None,
            oled_tex: HashMap::new(),
            cam: Camera::default(),
            cam_board: String::new(),
            disk_board: String::new(),
            circuit: None,
            circuit_t0: None,
            circuit_job: None,
            seconds: 6.0,
            held: vec![],
            ask: String::new(),
            pressing: None,
            pots: HashMap::new(),
            show_deck: false,
            run_after_ai: false,
            autorun: false,
            hooked: false,
            ask_hook: None,
            ai_mtime: None,
        }
    }
}

const PY_KEYWORDS: &[&str] = &[
    "and", "as", "assert", "break", "class", "continue", "def", "del", "elif", "else", "except", "False", "finally", "for",
    "from", "global", "if", "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise", "return",
    "True", "try", "while", "with", "yield",
];

/// Python colouring for the editor; the error line gets a red background.
fn py_layout(ui: &egui::Ui, text: &str, wrap: f32, err_line: Option<usize>) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::default();
    let font = egui::FontId::monospace(12.5);
    let fmt = |c: Color32, bg: Color32| egui::TextFormat { font_id: font.clone(), color: c, background: bg, ..Default::default() };
    for (ln, line) in text.split_inclusive('\n').enumerate() {
        let bg = if err_line == Some(ln + 1) { with_alpha(theme::ERROR, 45) } else { Color32::TRANSPARENT };
        let chars: Vec<char> = line.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            let start = i;
            let (color, end) = if c == '#' {
                (if line.trim_start().starts_with("# sim:") { theme::VIOLET } else { theme::TEXT_FAINT }, chars.len())
            } else if c == '"' || c == '\'' {
                let mut j = i + 1;
                while j < chars.len() && chars[j] != c {
                    if chars[j] == '\\' {
                        j += 1;
                    }
                    j += 1;
                }
                (theme::WARN, (j + 1).min(chars.len()))
            } else if c.is_ascii_digit() {
                let mut j = i;
                while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_' || chars[j] == '.') {
                    j += 1;
                }
                (theme::PINK, j)
            } else if c.is_alphabetic() || c == '_' {
                let mut j = i;
                while j < chars.len() && (chars[j].is_alphanumeric() || chars[j] == '_') {
                    j += 1;
                }
                let w: String = chars[i..j].iter().collect();
                let col = if PY_KEYWORDS.contains(&w.as_str()) {
                    theme::VIOLET
                } else if j < chars.len() && chars[j] == '(' {
                    theme::SELECT
                } else if w.chars().next().is_some_and(|x| x.is_uppercase()) {
                    theme::ACCENT
                } else {
                    theme::TEXT
                };
                (col, j)
            } else {
                (theme::TEXT_DIM, i + 1)
            };
            let s: String = chars[start..end].iter().collect();
            job.append(&s, 0.0, fmt(color, bg));
            i = end.max(start + 1);
        }
    }
    job.wrap.max_width = wrap;
    ui.fonts_mut(|f| f.layout_job(job))
}

fn led_rgb(name: &str) -> Color32 {
    match name.to_uppercase().as_str() {
        "GREEN" => Color32::from_rgb(60, 255, 90),
        "BLUE" => Color32::from_rgb(60, 120, 255),
        "WHITE" => Color32::from_rgb(240, 245, 255),
        "YELLOW" => Color32::from_rgb(255, 225, 40),
        "ORANGE" | "AMBER" => Color32::from_rgb(255, 150, 20),
        "PINK" => Color32::from_rgb(255, 90, 200),
        _ => Color32::from_rgb(255, 50, 40),
    }
}

/// A light: a soft halo and a bright core, scaled by brightness 0..1.
fn glow(p: &egui::Painter, at: egui::Pos2, color: Color32, b: f32, scale: f32) {
    let b = b.clamp(0.0, 1.0).sqrt();
    if b <= 0.01 {
        p.circle_filled(at, (scale * 0.5).clamp(2.5, 8.0), with_alpha(color, 50));
        return;
    }
    let r0 = (scale * 0.9).clamp(4.0, 22.0);
    for k in (1..=7).rev() {
        let r = r0 * (0.6 + k as f32 * 0.55);
        p.circle_filled(at, r, with_alpha(color, (b * 34.0 / k as f32 * 2.2) as u8));
    }
    p.circle_filled(at, r0 * 0.75, with_alpha(color, (b * 230.0) as u8));
    p.circle_filled(at, r0 * 0.35, with_alpha(theme::lerp(color, Color32::WHITE, 0.7), (b * 255.0) as u8));
}

impl Studio {
    /// Which engine fits this board: MicroPython for RP2040/RP2350/ESP32/STM32, else the circuit simulator.
    pub(super) fn sim_engine(&self) -> (Engine, String) {
        let Some(nl) = &self.netlist else {
            return (Engine::Circuit, String::new());
        };
        for p in &nl.parts {
            let s = p.symbol.to_uppercase();
            if s.starts_with("MCU_RASPBERRYPI") || s.contains("ESP32") || s.starts_with("MCU_ST_STM32") {
                return (Engine::Firmware, format!("{} {}", p.reference, p.value));
            }
        }
        let other = nl.parts.iter().find(|p| p.symbol.starts_with("MCU_")).map(|p| format!("{} {}", p.reference, p.value)).unwrap_or_default();
        (Engine::Circuit, other)
    }

    fn fw_path(&self) -> PathBuf {
        self.root.join("firmware").join(&self.board).join("main.py")
    }

    /// Loads main.py when the board changes, or when it changed on disk (the AI wrote it) and has no unsaved edits.
    fn sim_load_code(&mut self) {
        let path = self.fw_path();
        let mt = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let s = &mut self.lab.sim;
        if s.code_board != self.board || (mt != s.code_mtime && !s.dirty) {
            s.code_board = self.board.clone();
            s.code_mtime = mt;
            s.code = std::fs::read_to_string(&path).unwrap_or_default();
            s.dirty = false;
            s.err_line = None;
        }
        // Write it: once the AI is done, run what it wrote
        if self.lab.sim.run_after_ai && self.agent.is_none() {
            self.lab.sim.run_after_ai = false;
            if mt != self.lab.sim.ai_mtime || self.sim_engine().0 == Engine::Circuit {
                self.sim_run();
            }
        }
    }

    fn sim_save(&mut self) -> bool {
        let path = self.fw_path();
        if let Some(d) = path.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        match std::fs::write(&path, self.lab.sim.code.as_bytes()) {
            Ok(_) => {
                self.lab.sim.dirty = false;
                self.lab.sim.code_mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                true
            }
            Err(e) => {
                self.lab.sim.console.push((format!("Could not save {}: {e}", path.display()), theme::ERROR));
                false
            }
        }
    }

    /// For the AIPCB_SIM screenshot: firmware has run ~2.5 s, or the circuit result has played ~1.5 s.
    pub(super) fn sim_settled(&self) -> bool {
        let s = &self.lab.sim;
        if !s.hooked || self.tab != Tab::Lab {
            return true;
        }
        if s.autorun || s.circuit_job.is_some() || s.run_after_ai || s.ask_hook.is_some() {
            return false;
        }
        if let Some(t0) = s.circuit_t0 {
            return t0.elapsed().as_secs_f32() > 1.5;
        }
        if s.proc.is_some() {
            return s.hello.is_some() && s.t_base.is_some_and(|t| t.elapsed().as_secs_f32() > 2.5);
        }
        true
    }

    /// What the simulation showed, for the AI's context block (errors first).
    pub(super) fn sim_context(&self) -> String {
        let s = &self.lab.sim;
        let mut out = String::new();
        let errs: Vec<&str> = s.console.iter().filter(|c| c.1 == theme::ERROR).map(|c| c.0.as_str()).rev().take(3).collect();
        if !errs.is_empty() {
            out += &format!("simulation errors: {}\n", errs.join(" | "));
        }
        let prints: Vec<&str> = s.console.iter().filter(|c| c.1 == theme::TEXT).map(|c| c.0.as_str()).rev().take(4).collect();
        if !prints.is_empty() {
            out += &format!("simulation printed (latest first): {}\n", prints.join(" | "));
        }
        if let Some(r) = &s.circuit {
            out += &format!("circuit simulation: {}\n", r.notes.join("; "));
        }
        out
    }

    pub(super) fn sim_running(&self) -> bool {
        self.lab.sim.proc.is_some() || self.lab.sim.circuit_job.is_some()
    }

    pub(super) fn sim_run(&mut self) {
        self.sim_stop();
        if self.sim_engine().0 == Engine::Circuit {
            return self.circuit_run();
        }
        if self.lab.sim.code.trim().is_empty() {
            // a first program: blink the first LED the board has
            let _ = Command::new("uv").current_dir(&self.root).args(["run", "tools/firmware.py", &self.board, "new"]).env("PYTHONIOENCODING", "utf-8").stdout(Stdio::null()).stderr(Stdio::null()).status();
            self.lab.sim.code_board.clear();
            self.sim_load_code();
        } else if !self.sim_save() {
            return;
        }
        let mut cmd = Command::new("uv");
        cmd.current_dir(&self.root)
            .args(["run", "tools/firmware.py", &self.board, "run"])
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUNBUFFERED", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        match cmd.spawn() {
            Ok(mut child) => {
                let (tx, rx) = std::sync::mpsc::channel();
                let out = child.stdout.take().unwrap();
                let err = child.stderr.take().unwrap();
                let ctx = self.ctx.clone();
                let tx2 = tx.clone();
                let ctx2 = ctx.clone();
                std::thread::spawn(move || {
                    for l in BufReader::new(out).lines().map_while(Result::ok) {
                        let _ = tx.send(l);
                        ctx.request_repaint();
                    }
                });
                std::thread::spawn(move || {
                    for l in BufReader::new(err).lines().map_while(Result::ok) {
                        let _ = tx2.send(format!("\u{1}{l}"));
                        ctx2.request_repaint();
                    }
                });
                let s = &mut self.lab.sim;
                s.proc = Some(SimProc { stdin: child.stdin.take(), child, rx });
                s.hello = None;
                s.devs.clear();
                s.pins.clear();
                s.pwm.clear();
                s.console = vec![("Starting the simulation…".into(), theme::TEXT_FAINT)];
                s.err_line = None;
                s.t_base = Some(Instant::now());
            }
            Err(e) => self.lab.sim.console.push((format!("Could not start uv: {e}"), theme::ERROR)),
        }
    }

    pub(super) fn sim_stop(&mut self) {
        if let Some(mut p) = self.lab.sim.proc.take() {
            if let Some(si) = p.stdin.as_mut() {
                let _ = si.write_all(b"{\"k\":\"stop\"}\n");
            }
            crate::agent::kill_tree(&mut p.child);
            self.lab.sim.console.push(("Stopped.".into(), theme::TEXT_FAINT));
        }
        self.lab.sim.circuit_t0 = None;
    }

    fn sim_send(&mut self, v: Value) {
        if let Some(p) = self.lab.sim.proc.as_mut() {
            if let Some(si) = p.stdin.as_mut() {
                let _ = si.write_all(format!("{v}\n").as_bytes());
                let _ = si.flush();
            }
        }
    }

    /// Drains the firmware process's events (every frame).
    pub(super) fn sim_pump(&mut self) {
        if let Some((rx, _, _)) = &self.lab.sim.circuit_job {
            let mut code = None;
            let mut lines = vec![];
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    JobEvent::Line(l) => lines.push(l),
                    JobEvent::Exited(c) => code = Some(c),
                }
            }
            if let Some((_, _, log)) = &mut self.lab.sim.circuit_job {
                for l in lines {
                    log.push_str(&l);
                    log.push('\n');
                }
            }
            if let Some(c) = code {
                let (_, _, log) = self.lab.sim.circuit_job.take().unwrap();
                let res: Option<CircuitRes> = model::load_json(&self.root.join("build").join(&self.board).join("sim.json"));
                match res {
                    Some(r) if c == 0 && r.ok => {
                        self.lab.sim.circuit = Some(r);
                        self.lab.sim.circuit_t0 = Some(Instant::now());
                        self.lab.sim.console = vec![];
                    }
                    _ => {
                        let tail: Vec<&str> = log.lines().rev().take(8).collect::<Vec<_>>().into_iter().rev().collect();
                        self.lab.sim.console = vec![(format!("The circuit simulation failed: {}", tail.join(" ")), theme::ERROR)];
                    }
                }
            }
        }
        let Some(p) = self.lab.sim.proc.as_mut() else {
            return;
        };
        let mut evs = vec![];
        while let Ok(l) = p.rx.try_recv() {
            evs.push(l);
            if evs.len() > 4000 {
                break;
            }
        }
        let exited = matches!(p.child.try_wait(), Ok(Some(_)));
        for l in evs {
            if let Some(err) = l.strip_prefix('\u{1}') {
                if !err.trim().is_empty() && !err.contains("SyntaxWarning") {
                    self.lab.sim.console.push((err.to_string(), theme::ERROR));
                }
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&l) else {
                continue;
            };
            let s = &mut self.lab.sim;
            let t = v["t"].as_f64().unwrap_or(0.0);
            match v["k"].as_str().unwrap_or("") {
                "hello" => {
                    s.hello = Some(v.clone());
                    s.devs.clear();
                    s.pins.clear();
                    s.pwm.clear();
                    s.t_base = Some(Instant::now());
                    if s.console.first().is_some_and(|c| c.0.starts_with("Starting")) {
                        s.console.clear();
                    }
                    let mcu = format!("{} ({})", v["mcu"].as_str().unwrap_or("?"), v["family"].as_str().unwrap_or(""));
                    s.console.push((format!("Running on {mcu}. Press buttons on the board; Stop ends it."), theme::TEXT_FAINT));
                    for d in v["devices"].as_array().into_iter().flatten() {
                        if d["kind"] == "pot" {
                            s.pots.insert(d["id"].as_str().unwrap_or("").to_string(), d["v"].as_f64().unwrap_or(1.65));
                        }
                    }
                }
                "pin" => {
                    let g = v["g"].as_str().unwrap_or("").to_string();
                    s.pwm.remove(&g);
                    let e = s.pins.entry(g).or_default();
                    e.push((t, v["v"].as_u64().unwrap_or(0) as u8));
                    if e.len() > 600 {
                        e.drain(..200);
                    }
                }
                "pwm" => {
                    let g = v["g"].as_str().unwrap_or("").to_string();
                    s.pwm.insert(g.clone(), (v["f"].as_f64().unwrap_or(0.0), v["d"].as_f64().unwrap_or(0.0)));
                    s.pins.entry(g).or_default();
                }
                "dev" => {
                    let id = v["id"].as_str().unwrap_or("").to_string();
                    let e = s.devs.entry(id).or_insert_with(|| serde_json::json!({}));
                    if let (Some(dst), Some(src)) = (e.as_object_mut(), v.as_object()) {
                        for (k, x) in src {
                            dst.insert(k.clone(), x.clone());
                        }
                    }
                }
                "print" => s.console.push((v["text"].as_str().unwrap_or("").to_string(), theme::TEXT)),
                "error" => {
                    let line = v["line"].as_u64().map(|l| l as usize);
                    s.err_line = line;
                    let txt = v["text"].as_str().unwrap_or("").to_string();
                    s.console.push((if let Some(l) = line { format!("line {l}: {txt}") } else { txt }, theme::ERROR));
                }
                "end" => s.console.push(("The program ended.".into(), theme::TEXT_FAINT)),
                _ => {}
            }
            if s.console.len() > 300 {
                s.console.drain(..100);
            }
        }
        if exited {
            self.lab.sim.proc = None;
        }
    }

    fn circuit_run(&mut self) {
        let mut args = vec!["run".to_string(), "tools/circuitsim.py".to_string(), self.board.clone(), "--seconds".into(), format!("{}", self.lab.sim.seconds)];
        for h in &self.lab.sim.held {
            args.extend(["--press".to_string(), h.clone()]);
        }
        match jobs::spawn(&self.root, &PathBuf::from("uv"), &args, self.ctx.clone()) {
            Ok(rx) => {
                self.lab.sim.circuit_job = Some((rx, Instant::now(), String::new()));
                self.lab.sim.console = vec![("Simulating the circuit with ngspice…".into(), theme::TEXT_FAINT)];
            }
            Err(e) => self.lab.sim.console = vec![(format!("Could not start uv: {e}"), theme::ERROR)],
        }
    }

    // ------------------------------------------------------------------------------------------------ layout

    pub(super) fn sim_view(&mut self, ui: &mut egui::Ui, rect: Rect, time: f64) {
        // a new board stops the old run; a sim.json from an earlier run (or the AI) plays right away
        self.circuit_on_disk_once();
        self.sim_load_code();
        if std::mem::take(&mut self.lab.sim.autorun) {
            self.sim_run();
        }
        let left_w = (rect.width() * 0.4).clamp(330.0, 560.0);
        let left = Rect::from_min_size(rect.min, egui::vec2(left_w, rect.height()));
        let right = Rect::from_min_max(egui::pos2(left.right() + 1.0, rect.top()), rect.max);
        ui.painter().rect_filled(left, CornerRadius::ZERO, theme::PANEL);
        ui.painter().vline(left.right() + 0.5, rect.y_range(), Stroke::new(1.0, theme::BORDER));
        ui.scope_builder(egui::UiBuilder::new().max_rect(left.shrink2(egui::vec2(12.0, 10.0))).layout(Layout::top_down(Align::Min)), |ui| {
            if self.sim_engine().0 == Engine::Firmware {
                self.sim_firmware_panel(ui, time);
            } else {
                self.sim_circuit_panel(ui, time);
            }
        });
        let scope_h = (right.height() * 0.26).clamp(110.0, 210.0);
        let board = Rect::from_min_max(right.min, egui::pos2(right.right(), right.bottom() - scope_h));
        let scope = Rect::from_min_max(egui::pos2(right.left(), board.bottom()), right.max);
        self.sim_board(ui, board, time);
        ui.painter().rect_filled(scope, CornerRadius::ZERO, theme::PANEL);
        ui.painter().hline(scope.x_range(), scope.top() + 0.5, Stroke::new(1.0, theme::BORDER));
        if self.sim_engine().0 == Engine::Firmware {
            self.sim_logic(ui, scope.shrink2(egui::vec2(12.0, 8.0)));
        } else {
            self.sim_scope(ui, scope.shrink2(egui::vec2(12.0, 8.0)));
        }
        if self.sim_running() || self.lab.sim.circuit_t0.is_some() {
            ui.ctx().request_repaint();
        }
    }

    /// Loads build/<board>/sim.json once per board so an earlier run plays without simulating again.
    fn circuit_on_disk_once(&mut self) -> bool {
        if self.lab.sim.disk_board != self.board {
            // another board: stop what ran and forget its results
            self.lab.sim.disk_board = self.board.clone();
            self.sim_stop();
            let s = &mut self.lab.sim;
            s.circuit = None;
            s.circuit_t0 = None;
            s.hello = None;
            s.devs.clear();
            s.pins.clear();
            s.pwm.clear();
            s.console.clear();
            s.held.clear();
            s.pots.clear();
            if self.sim_engine().0 != Engine::Circuit {
                return false;
            }
            let r: Option<CircuitRes> = model::load_json(&self.root.join("build").join(&self.board).join("sim.json"));
            if let Some(r) = r.filter(|r| r.ok) {
                self.lab.sim.circuit = Some(r);
                self.lab.sim.circuit_t0 = Some(Instant::now());
                return true;
            }
        }
        false
    }

    fn sim_header(&self, ui: &mut egui::Ui, glyph: &str, title: &str, sub: &str) {
        ui.horizontal(|ui| {
            theme::icon_tile(ui, glyph, theme::ACCENT, 34.0);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(title).size(theme::size::SUBHEAD).strong().color(theme::TEXT));
                ui.label(RichText::new(sub).size(theme::size::CAPTION).color(theme::TEXT_DIM));
            });
        });
        ui.add_space(8.0);
    }

    fn sim_ask_row(&mut self, ui: &mut egui::Ui, hint: &str, prompt: impl Fn(&str, &str) -> String) {
        let who = self.backend_name();
        let idle = self.agent.is_none();
        let mut go = false;
        if idle {
            if let Some(t) = self.lab.sim.ask_hook.take() {
                self.lab.sim.ask = t;
                go = true;
            }
        }
        ui.horizontal(|ui| {
            let w = ui.available_width() - 92.0;
            let r = ui.add_sized([w.max(120.0), 28.0], egui::TextEdit::singleline(&mut self.lab.sim.ask).hint_text(format!("{}  {hint}", icon::SPARKLE)));
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                go = true;
            }
            if ui.add_enabled(idle && !self.lab.sim.ask.trim().is_empty(), egui::Button::new(RichText::new("Write it").strong()).min_size(egui::vec2(84.0, 28.0)))
                .on_hover_text(format!("{who} writes it, checks it in the simulator and the Lab runs it"))
                .clicked()
            {
                go = true;
            }
        });
        if go && idle && !self.lab.sim.ask.trim().is_empty() {
            let text = std::mem::take(&mut self.lab.sim.ask);
            let p = prompt(&self.board, text.trim());
            self.lab.sim.run_after_ai = true;
            self.lab.sim.ai_mtime = std::fs::metadata(self.fw_path()).and_then(|m| m.modified()).ok();
            self.send(p);
        }
    }

    fn sim_firmware_panel(&mut self, ui: &mut egui::Ui, time: f64) {
        let (_, mcu) = self.sim_engine();
        let running = self.lab.sim.proc.is_some();
        let rel = format!("firmware/{}/main.py", self.board);
        self.sim_header(ui, icon::CODE, &rel, &format!("MicroPython on {mcu} · the same file runs on the real board"));
        ui.horizontal(|ui| {
            if running {
                let b = egui::Button::new(RichText::new(format!("{}  Stop", icon::STOP)).strong().color(theme::BG)).fill(theme::ERROR).min_size(egui::vec2(96.0, 30.0));
                if ui.add(b).clicked() {
                    self.sim_stop();
                }
            } else if theme::primary_button(ui, &format!("{}  Run", icon::PLAY), true, 30.0).on_hover_text("Save and run on the simulated chip (Ctrl+Enter)").clicked() {
                self.sim_run();
            }
            if ui.add_enabled(self.lab.sim.dirty, egui::Button::new(format!("{}  Save", icon::DOWNLOAD)).min_size(egui::vec2(0.0, 30.0))).on_hover_text("Ctrl+S").clicked() {
                self.sim_save();
            }
            let busy = self.jobs.iter().any(|j| !j.silent);
            if ui
                .add_enabled(!busy && !self.lab.sim.code.trim().is_empty(), egui::Button::new(format!("{}  Flash to board", icon::BOLT)).min_size(egui::vec2(0.0, 30.0)))
                .on_hover_text("Copy main.py (and the libraries it imports) to a board running MicroPython over USB, with mpremote. The first time, uv downloads mpremote.")
                .clicked()
            {
                self.sim_save();
                self.run_tool("Flash firmware", "firmware.py", &["flash"]);
            }
            if running {
                fx::typing_dots(ui, theme::ACCENT, time);
            }
        });
        ui.add_space(6.0);
        self.sim_ask_row(ui, "What should the firmware do?", |b, t| {
            format!(
                "Write MicroPython firmware for this board in firmware/{b}/main.py: {t}\n\
                 First run `uv run tools/firmware.py {b} pins` to see what each GPIO drives, and read the current main.py. \
                 Use machine, time, neopixel, framebuf and the libraries in firmware/lib (ssd1306). For parts the board \
                 doesn't have, add `# sim: <connector, connector.pin or GPIO> = <led|button|servo|oled|neopixel N|pot|buzzer>` \
                 lines so the simulator plugs them in. Then run `uv run tools/firmware.py {b} check --seconds 5` (add `--press SW1@1.5` to press a \
                 button) and fix every error. Don't change the circuit. Say in two lines what the program does."
            )
        });
        ui.add_space(6.0);
        if ctrl_key(ui, egui::Key::S) {
            self.sim_save();
        }
        if ctrl_key(ui, egui::Key::Enter) {
            self.sim_run();
        }
        let pots: Vec<(String, f64)> = self.lab.sim.pots.iter().map(|(k, v)| (k.clone(), *v)).collect();
        let console_h = if pots.is_empty() { 130.0 } else { 160.0 };
        let ed_h = (ui.available_height() - console_h - 10.0).max(120.0);
        let err = self.lab.sim.err_line;
        egui::Frame::new().fill(theme::BG).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(theme::R_SM)).inner_margin(Margin::same(6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().id_salt("fw_code").max_height(ed_h - 12.0).min_scrolled_height(ed_h - 12.0).auto_shrink([false, false]).show(ui, |ui| {
                let mut lay = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| py_layout(ui, buf.as_str(), wrap, err);
                let empty = self.lab.sim.code.is_empty();
                let r = ui.add(
                    egui::TextEdit::multiline(&mut self.lab.sim.code)
                        .code_editor()
                        .frame(egui::Frame::NONE)
                        .desired_width(f32::INFINITY)
                        .desired_rows(((ed_h - 12.0) / 16.0) as usize)
                        .hint_text(if empty { "Press Run to start with a blink, or tell the AI above what it should do." } else { "" })
                        .layouter(&mut lay),
                );
                if r.changed() {
                    self.lab.sim.dirty = true;
                    self.lab.sim.err_line = None;
                }
            });
        });
        for (id, v) in pots {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{}  {}", icon::RULER, id.trim_start_matches("pot:"))).size(theme::size::SMALL).color(theme::TEXT_DIM));
                let mut x = v;
                if ui.add(egui::Slider::new(&mut x, 0.0..=3.3).suffix(" V").step_by(0.01)).changed() {
                    self.lab.sim.pots.insert(id.clone(), x);
                    self.sim_send(serde_json::json!({"k": "adc", "id": id, "v": x}));
                }
            });
        }
        ui.add_space(4.0);
        self.sim_console(ui);
    }

    fn sim_console(&mut self, ui: &mut egui::Ui) {
        ui.label(theme::section_label("Console"));
        egui::Frame::new().fill(theme::BG).corner_radius(CornerRadius::same(theme::R_SM)).inner_margin(Margin::same(6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().id_salt("fw_console").stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                if self.lab.sim.console.is_empty() {
                    ui.label(RichText::new("print() output and errors show here.").size(theme::size::CAPTION).monospace().color(theme::TEXT_FAINT));
                }
                for (l, c) in &self.lab.sim.console {
                    ui.add(egui::Label::new(RichText::new(l).size(theme::size::CAPTION).monospace().color(*c)).wrap());
                }
            });
        });
    }

    fn sim_circuit_panel(&mut self, ui: &mut egui::Ui, time: f64) {
        let (_, mcu) = self.sim_engine();
        let busy = self.lab.sim.circuit_job.is_some();
        self.sim_header(
            ui,
            icon::BOLT,
            "Circuit simulation",
            &if mcu.is_empty() { "No microcontroller: ngspice runs the board's parts as they are wired".to_string() } else { format!("{mcu} runs C, not MicroPython: the circuit around it is simulated") },
        );
        ui.horizontal(|ui| {
            if theme::primary_button(ui, &format!("{}  {}", icon::PLAY, if self.lab.sim.circuit.is_some() { "Simulate again" } else { "Power on" }), !busy, 30.0)
                .on_hover_text("Plug the board in: simulate the first seconds with ngspice and play them back")
                .clicked()
            {
                self.circuit_run();
            }
            ui.label(RichText::new("for").size(theme::size::SMALL).color(theme::TEXT_DIM));
            ui.add(egui::DragValue::new(&mut self.lab.sim.seconds).range(0.5..=60.0).speed(0.2).suffix(" s"));
            if busy {
                fx::typing_dots(ui, theme::ACCENT, time);
            }
        });
        let switches: Vec<String> = self.netlist.as_ref().map(|n| n.parts.iter().filter(|p| p.symbol.starts_with("Switch:")).map(|p| p.reference.clone()).collect()).unwrap_or_default();
        if !switches.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Hold down:").size(theme::size::SMALL).color(theme::TEXT_DIM));
                for s in switches {
                    let mut on = self.lab.sim.held.contains(&s);
                    if ui.checkbox(&mut on, &s).changed() {
                        if on {
                            self.lab.sim.held.push(s.clone());
                        } else {
                            self.lab.sim.held.retain(|h| h != &s);
                        }
                    }
                }
            });
        }
        ui.add_space(6.0);
        self.sim_ask_row(ui, "What should the circuit do differently?", |b, t| {
            format!(
                "{t}\nThis board has no microcontroller running MicroPython, so change the circuit: edit circuits/{b}.py, build, then run \
                 `uv run tools/circuitsim.py {b} --seconds 6` and check its notes (how the LEDs blink, currents). Repeat until it does what was asked. \
                 Explain the change in two lines."
            )
        });
        ui.add_space(8.0);
        if let Some(r) = self.lab.sim.circuit.clone() {
            ui.label(theme::section_label("What happens"));
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                for n in &r.notes {
                    ui.horizontal_top(|ui| {
                        let col = if n.contains("stays dark") || n.starts_with("Not simulated") { theme::WARN } else { theme::ACCENT };
                        ui.label(RichText::new(if n.contains("blinks") || n.contains("lights") { icon::BULB } else { icon::INFO }).size(12.0).color(col));
                        ui.add(egui::Label::new(RichText::new(n).size(theme::size::SMALL).color(theme::TEXT)).wrap());
                    });
                }
            });
            ui.add_space(6.0);
            if ui.add(egui::Button::new(RichText::new(if self.lab.sim.show_deck { "Hide the SPICE netlist" } else { "Show the SPICE netlist" }).size(theme::size::SMALL)).small()).clicked() {
                self.lab.sim.show_deck = !self.lab.sim.show_deck;
            }
            if self.lab.sim.show_deck {
                egui::ScrollArea::vertical().id_salt("cs_deck").max_height(ui.available_height() - 8.0).show(ui, |ui| {
                    ui.label(RichText::new(r.deck.join("\n")).size(theme::size::CAPTION).monospace().color(theme::TEXT_DIM));
                });
            }
        }
        for (l, c) in self.lab.sim.console.clone() {
            ui.add(egui::Label::new(RichText::new(l).size(theme::size::SMALL).color(c)).wrap());
        }
    }

    /// Playback time of the circuit simulation (loops).
    fn circuit_time(&self) -> Option<(f64, usize)> {
        let r = self.lab.sim.circuit.as_ref()?;
        let t0 = self.lab.sim.circuit_t0?;
        let dur = r.seconds.max(0.1);
        let t = t0.elapsed().as_secs_f64() % dur;
        let i = ((t / dur) * (r.t.len().saturating_sub(1)) as f64).round() as usize;
        Some((t, i.min(r.t.len().saturating_sub(1))))
    }

    fn sim_board(&mut self, ui: &mut egui::Ui, rect: Rect, time: f64) {
        let Some(v) = self.view.as_ref() else {
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, "Build the board first", egui::FontId::proportional(14.0), theme::TEXT_DIM);
            return;
        };
        if self.lab.sim.cam_board != self.board {
            self.lab.sim.cam_board = self.board.clone();
            self.lab.sim.cam.fit_now(rect, v.bbox, 30.0);
        }
        let empty = BTreeSet::new();
        let mut layers = self.layers;
        layers.ratsnest = false;
        layers.drc = false;
        layers.current = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
            canvas::show(
                ui,
                CanvasState {
                    view: v,
                    cache: &self.cache,
                    drc: None,
                    power: None,
                    heat: [None, None],
                    cam: &mut self.lab.sim.cam,
                    layers,
                    selection: &empty,
                    ai_focus: &empty,
                    hl_net: None,
                    focus_marker: None,
                    time,
                    sel_age: 99.0,
                    scan: None,
                },
            );
        });
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::ZERO, Color32::from_black_alpha(95));
        let cam = &self.lab.sim.cam;
        let pos = |r: &str| v.footprints.iter().find(|f| f.reference == r).map(|f| cam.to_screen(rect, f.pos));
        let mm = cam.scale;
        let mut press: Option<(String, bool)> = None;
        let pointer = ui.input(|i| (i.pointer.hover_pos(), i.pointer.primary_down()));
        let mut legend: Vec<(Color32, String)> = vec![];
        if self.sim_engine().0 == Engine::Circuit {
            if let (Some(r), Some((t, i))) = (self.lab.sim.circuit.as_ref(), self.circuit_time()) {
                for (rf, tr) in &r.leds {
                    if let Some(at) = pos(rf) {
                        let ma = tr.i.get(i).copied().unwrap_or(0.0);
                        glow(&p, at, led_rgb(&tr.color), (ma / 8.0) as f32, mm);
                        if mm > 6.0 && ma > 0.05 {
                            p.text(at + egui::vec2(0.0, (mm * 1.6).max(12.0)), egui::Align2::CENTER_TOP, format!("{ma:.1} mA"), egui::FontId::monospace(10.5), theme::TEXT);
                        }
                    }
                }
                legend.push((theme::ACCENT, format!("t = {t:.2} s of {:.1} s", r.seconds)));
            } else if self.lab.sim.circuit_job.is_none() {
                p.text(rect.center_top() + egui::vec2(0.0, 24.0), egui::Align2::CENTER_TOP, "Press Power on to see what the board does", egui::FontId::proportional(14.0), theme::TEXT_DIM);
            }
        } else if let Some(h) = self.lab.sim.hello.clone() {
            let servo_at: Vec<egui::Pos2> = h["devices"].as_array().into_iter().flatten().filter(|d| d["kind"] == "servo").filter_map(|d| pos(d["ref"].as_str().unwrap_or(""))).collect();
            let mut oled_k = 0;
            let servo_gap = servo_at.iter().enumerate().flat_map(|(i, a)| servo_at.iter().skip(i + 1).map(move |b| a.distance(*b))).filter(|d| *d > 1.0).reduce(f32::min);
            for d in h["devices"].as_array().into_iter().flatten() {
                let id = d["id"].as_str().unwrap_or("");
                let st = self.lab.sim.devs.get(id).cloned().unwrap_or_default();
                let rf = d["ref"].as_str().unwrap_or("");
                let virt = d["virtual"].as_bool().unwrap_or(false);
                let Some(mut at) = pos(rf) else { continue };
                if virt && d["kind"] != "oled" {
                    at += egui::vec2(0.0, -(mm * 4.0).max(28.0));
                }
                let kind = d["kind"].as_str().unwrap_or("");
                match kind {
                    "led" => {
                        let c = d["color"].as_array().map(|c| Color32::from_rgb(c[0].as_u64().unwrap_or(255) as u8, c[1].as_u64().unwrap_or(0) as u8, c[2].as_u64().unwrap_or(0) as u8)).unwrap_or(theme::ERROR);
                        glow(&p, at, c, st["b"].as_f64().unwrap_or(0.0) as f32, mm);
                        if virt {
                            p.text(at + egui::vec2(0.0, 14.0), egui::Align2::CENTER_TOP, "LED (sim)", egui::FontId::proportional(10.0), theme::TEXT_DIM);
                        }
                    }
                    "np" => {
                        let refs: Vec<String> = d["refs"].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
                        let cols = st["colors"].as_array().cloned().unwrap_or_default();
                        let n = d["n"].as_u64().unwrap_or(1) as usize;
                        for k in 0..n.max(refs.len()) {
                            let c = cols.get(k).and_then(|c| c.as_array()).map(|c| [c[0].as_u64().unwrap_or(0) as u8, c[1].as_u64().unwrap_or(0) as u8, c[2].as_u64().unwrap_or(0) as u8]).unwrap_or([0, 0, 0]);
                            let b = c.iter().copied().max().unwrap_or(0) as f32 / 255.0;
                            let col = if b > 0.0 { Color32::from_rgb((c[0] as f32 / b) as u8, (c[1] as f32 / b) as u8, (c[2] as f32 / b) as u8) } else { theme::TEXT_FAINT };
                            let at_k = refs.get(k).and_then(|r| pos(r)).unwrap_or(at + egui::vec2(k as f32 * (mm * 3.0).max(18.0), 0.0));
                            glow(&p, at_k, col, b, mm);
                        }
                    }
                    "servo" => {
                        // a dial on the connector; neighbours in a header row share the space
                        let gap = servo_gap.unwrap_or(80.0);
                        let r = (gap * 0.42).clamp(9.0, 34.0);
                        let ang = st["angle"].as_f64();
                        let c = at;
                        let hov = pointer.0.is_some_and(|q| q.distance(c) < r);
                        p.circle_filled(c, r, with_alpha(theme::BG, 200));
                        p.circle_stroke(c, r, Stroke::new(1.0, with_alpha(theme::INFO, if ang.is_some() { 200 } else { 70 })));
                        if let Some(a) = ang {
                            // 0..180 degrees sweeps the top half, left to right
                            let th = std::f32::consts::PI * (1.0 + a as f32 / 180.0);
                            let tip = c + egui::vec2(th.cos(), th.sin()) * r * 0.85;
                            p.line_segment([c, tip], Stroke::new((r * 0.22).clamp(2.0, 5.0), theme::TEXT));
                            p.circle_filled(c, (r * 0.18).max(2.0), theme::INFO);
                            if gap > 34.0 || hov {
                                p.text(c + egui::vec2(0.0, r + 2.0), egui::Align2::CENTER_TOP, format!("{a:.0}°"), egui::FontId::monospace(10.0), theme::TEXT);
                            }
                        }
                        if hov {
                            let txt = ang.map(|a| format!("{}: {a:.0}°, {} µs pulses", d["label"].as_str().unwrap_or(""), st["us"].as_u64().unwrap_or(0))).unwrap_or_else(|| format!("{}: no pulses", d["label"].as_str().unwrap_or("")));
                            p.text(c - egui::vec2(0.0, r + 4.0), egui::Align2::CENTER_BOTTOM, txt, egui::FontId::proportional(11.0), theme::TEXT);
                        }
                    }
                    "oled" => {
                        let bits = st["bits"].as_str().unwrap_or("").to_string();
                        let (w, hgt) = (d["w"].as_u64().unwrap_or(128) as usize, d["h"].as_u64().unwrap_or(64) as usize);
                        let on = st["on"].as_bool().unwrap_or(false);
                        let inv = st["inv"].as_bool().unwrap_or(false);
                        let key = format!("{on}{inv}{bits}");
                        if self.lab.sim.oled_tex.get(id).is_none_or(|(k, _)| *k != key) {
                            let raw = (0..bits.len() / 2).filter_map(|i| u8::from_str_radix(&bits[i * 2..i * 2 + 2], 16).ok()).collect::<Vec<u8>>();
                            let mut px = vec![Color32::from_rgb(4, 8, 12); w * hgt];
                            for y in 0..hgt {
                                for x in 0..w {
                                    let lit = raw.get((y / 8) * w + x).is_some_and(|b| b >> (y % 8) & 1 == 1) != inv;
                                    if lit && on {
                                        px[y * w + x] = Color32::from_rgb(170, 225, 255);
                                    }
                                }
                            }
                            let tex = ui.ctx().load_texture(format!("oled_{id}"), egui::ColorImage::new([w, hgt], px), egui::TextureOptions::NEAREST);
                            self.lab.sim.oled_tex.insert(id.to_string(), (key, tex));
                        }
                        if let Some((_, tex)) = self.lab.sim.oled_tex.get(id) {
                            // docked in the bottom-left corner (one above the other), a leader line to the connector
                            let dw = (rect.width() * 0.3).clamp(150.0, 260.0);
                            let dh = dw * hgt as f32 / w as f32;
                            let r = Rect::from_min_size(egui::pos2(rect.left() + 18.0, rect.bottom() - 30.0 - dh - oled_k as f32 * (dh + 40.0)), egui::vec2(dw, dh));
                            oled_k += 1;
                            let frame = r.expand(6.0);
                            let from = egui::pos2(frame.right(), frame.center().y);
                            p.add(egui::Shape::dashed_line(&[from, at], Stroke::new(1.0, with_alpha(theme::SELECT, 150)), 5.0, 4.0));
                            p.circle_filled(at, 3.5, theme::SELECT);
                            p.rect_filled(frame, CornerRadius::same(6), Color32::from_rgb(20, 24, 30));
                            p.rect_stroke(frame, CornerRadius::same(6), Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Inside);
                            p.add(egui::Shape::Rect(egui::epaint::RectShape::filled(r, CornerRadius::ZERO, Color32::WHITE).with_texture(tex.id(), Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)))));
                            p.add(theme::glow_shape(r, 2, Color32::from_rgb(120, 200, 255), if on { 50 } else { 0 }));
                            p.text(frame.left_bottom() + egui::vec2(0.0, 3.0), egui::Align2::LEFT_TOP, d["label"].as_str().unwrap_or(""), egui::FontId::proportional(10.0), theme::TEXT_DIM);
                        }
                    }
                    "btn" | "rst" => {
                        let down = st["down"].as_bool().unwrap_or(false) || self.lab.sim.pressing.as_deref() == Some(id);
                        let r = (mm * 1.8).clamp(9.0, 26.0);
                        let hov = pointer.0.is_some_and(|q| q.distance(at) < r + 4.0);
                        let col = if kind == "rst" { theme::WARN } else { theme::SELECT };
                        p.circle_filled(at, r, with_alpha(col, if down { 120 } else if hov { 60 } else { 26 }));
                        p.circle_stroke(at, r, Stroke::new(if hov { 2.0 } else { 1.2 }, col));
                        if hov || down {
                            p.text(at + egui::vec2(0.0, r + 3.0), egui::Align2::CENTER_TOP, if kind == "rst" { "press to reset" } else { "press" }, egui::FontId::proportional(10.0), theme::TEXT);
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if hov && pointer.1 && self.lab.sim.pressing.is_none() {
                            press = Some((id.to_string(), true));
                        }
                        if self.lab.sim.pressing.as_deref() == Some(id) && !pointer.1 {
                            press = Some((id.to_string(), false));
                        }
                    }
                    "buzz" => {
                        if st["on"].as_bool().unwrap_or(false) {
                            for k in 0..3 {
                                let ph = ((time * 2.0 + k as f64 / 3.0).fract()) as f32;
                                p.circle_stroke(at, 6.0 + ph * 30.0, Stroke::new(1.5, with_alpha(theme::WARN, ((1.0 - ph) * 200.0) as u8)));
                            }
                            p.text(at + egui::vec2(0.0, 22.0), egui::Align2::CENTER_TOP, format!("{:.0} Hz", st["hz"].as_f64().unwrap_or(0.0)), egui::FontId::monospace(10.0), theme::WARN);
                        }
                    }
                    _ => {}
                }
            }
            legend.push((theme::ACCENT, if self.lab.sim.proc.is_some() { "Running".into() } else { "Stopped".into() }));
        } else if self.lab.sim.proc.is_none() {
            p.text(rect.center_top() + egui::vec2(0.0, 24.0), egui::Align2::CENTER_TOP, "Press Run: the firmware drives this board's parts", egui::FontId::proportional(14.0), theme::TEXT_DIM);
        }
        for (k, (c, s)) in legend.iter().enumerate() {
            let at = egui::pos2(rect.left() + 12.0, rect.top() + 10.0 + k as f32 * 18.0);
            p.text(at, egui::Align2::LEFT_TOP, s, egui::FontId::proportional(theme::size::SMALL), *c);
        }
        if let Some((id, down)) = press {
            self.lab.sim.pressing = if down { Some(id.clone()) } else { None };
            self.sim_send(serde_json::json!({"k": "press", "id": id, "down": down}));
        }
    }

    /// Logic analyser: the pins that changed, over the last 4 seconds.
    fn sim_logic(&self, ui: &mut egui::Ui, rect: Rect) {
        let p = ui.painter_at(rect.expand(4.0));
        let s = &self.lab.sim;
        p.text(rect.left_top(), egui::Align2::LEFT_TOP, "LOGIC ANALYSER · last 4 s", egui::FontId::proportional(theme::size::CAPTION), theme::TEXT_FAINT);
        let now = s.t_base.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
        let win = 4.0;
        let label_w = 150.0;
        let rows: Vec<&String> = s.pins.keys().collect();
        if rows.is_empty() {
            p.text(rect.left_top() + egui::vec2(0.0, 22.0), egui::Align2::LEFT_TOP, "Pins the firmware drives show here.", egui::FontId::proportional(theme::size::SMALL), theme::TEXT_DIM);
            return;
        }
        let row_h = ((rect.height() - 18.0) / rows.len() as f32).clamp(14.0, 30.0);
        let what = |g: &str| -> String {
            s.hello.as_ref().and_then(|h| h["pins"].as_array().and_then(|ps| ps.iter().find(|r| r["gpio"] == g))).and_then(|r| r["what"].as_array().and_then(|w| w.first()).and_then(|w| w.as_str()).map(String::from).or_else(|| r["net"].as_str().map(String::from))).unwrap_or_default()
        };
        for (k, g) in rows.iter().enumerate() {
            let y0 = rect.top() + 18.0 + k as f32 * row_h;
            if y0 + row_h > rect.bottom() + 2.0 {
                break;
            }
            let lane = Rect::from_min_max(egui::pos2(rect.left() + label_w, y0 + row_h * 0.22), egui::pos2(rect.right(), y0 + row_h * 0.86));
            if k % 2 == 0 {
                p.rect_filled(Rect::from_min_max(egui::pos2(rect.left() - 4.0, y0), egui::pos2(rect.right() + 4.0, y0 + row_h)), 0.0, Color32::from_white_alpha(4));
            }
            let col = theme::net_color(g);
            p.text(egui::pos2(rect.left(), lane.center().y), egui::Align2::LEFT_CENTER, format!("{g}  {}", what(g)), egui::FontId::proportional(10.5), theme::TEXT_DIM);
            let x_of = |t: f64| lane.left() + ((t - (now - win)) / win) as f32 * lane.width();
            if let Some((f, d)) = s.pwm.get(*g) {
                let r = Rect::from_min_max(egui::pos2(lane.left(), lane.top()), egui::pos2(lane.right(), lane.bottom()));
                let n = ((*f * win) as usize).min((lane.width() / 3.0) as usize).max(8);
                for i in 0..n {
                    let x = r.left() + i as f32 / n as f32 * r.width();
                    let w = r.width() / n as f32 * *d as f32;
                    p.rect_filled(Rect::from_min_max(egui::pos2(x, r.top()), egui::pos2(x + w.max(0.6), r.bottom())), 0.0, with_alpha(col, 170));
                }
                p.text(r.right_center() - egui::vec2(4.0, 0.0), egui::Align2::RIGHT_CENTER, format!("PWM {} Hz {:.1} %", eng_hz(*f), d * 100.0), egui::FontId::monospace(10.0), theme::TEXT);
                continue;
            }
            let ev = &s.pins[*g];
            let mut pts = vec![];
            let mut level = ev.iter().rev().find(|e| e.0 <= now - win).map(|e| e.1).unwrap_or(0);
            let y = |v: u8| if v == 1 { lane.top() } else { lane.bottom() - 1.0 };
            pts.push(egui::pos2(lane.left(), y(level)));
            for (t, v) in ev.iter().filter(|e| e.0 > now - win) {
                let x = x_of(*t);
                pts.push(egui::pos2(x, y(level)));
                pts.push(egui::pos2(x, y(*v)));
                level = *v;
            }
            pts.push(egui::pos2(lane.right(), y(level)));
            p.add(egui::Shape::line(pts, Stroke::new(1.6, col)));
        }
    }

    /// Scope: the busiest nets of the circuit simulation over the whole run, with the playback cursor.
    fn sim_scope(&self, ui: &mut egui::Ui, rect: Rect) {
        let p = ui.painter_at(rect.expand(4.0));
        p.text(rect.left_top(), egui::Align2::LEFT_TOP, "SCOPE · the nets that change most", egui::FontId::proportional(theme::size::CAPTION), theme::TEXT_FAINT);
        let Some(r) = &self.lab.sim.circuit else {
            return;
        };
        let mut nets: Vec<(&String, f64)> = r
            .nets
            .iter()
            .filter_map(|(n, v)| {
                let (lo, hi) = v.iter().fold((f64::MAX, f64::MIN), |a, &x| (a.0.min(x), a.1.max(x)));
                if hi - lo < 0.2 {
                    return None;
                }
                // switching nets (clocks, outputs) first: swing times the number of mid-level crossings
                let mid = (hi + lo) / 2.0;
                let cross = v.windows(2).filter(|w| (w[0] - mid) * (w[1] - mid) < 0.0).count();
                Some((n, (hi - lo) * (1.0 + cross.min(40) as f64)))
            })
            .collect();
        nets.sort_by(|a, b| b.1.total_cmp(&a.1));
        nets.truncate(4);
        let plot = Rect::from_min_max(rect.left_top() + egui::vec2(0.0, 18.0), rect.right_bottom());
        let vmax = nets.iter().filter_map(|(n, _)| r.nets[*n].iter().copied().reduce(f64::max)).fold(1.0, f64::max);
        let n_pts = r.t.len().max(2);
        for (k, (n, _)) in nets.iter().enumerate() {
            let col = [theme::SELECT, theme::ACCENT, theme::VIOLET, theme::WARN][k % 4];
            let v = &r.nets[*n];
            let pts: Vec<egui::Pos2> = v.iter().enumerate().step_by((n_pts / plot.width().max(1.0) as usize).max(1)).map(|(i, y)| egui::pos2(plot.left() + i as f32 / (n_pts - 1) as f32 * plot.width(), plot.bottom() - (*y / vmax) as f32 * (plot.height() - 4.0))).collect();
            p.add(egui::Shape::line(pts, Stroke::new(1.5, col)));
            p.text(egui::pos2(plot.left() + 4.0 + k as f32 * 120.0, plot.top() + 2.0), egui::Align2::LEFT_TOP, format!("■ {n}"), egui::FontId::proportional(10.5), col);
        }
        if let Some((t, _)) = self.circuit_time() {
            let x = plot.left() + (t / r.seconds) as f32 * plot.width();
            p.vline(x, plot.y_range(), Stroke::new(1.0, theme::TEXT));
        }
        p.text(plot.right_bottom(), egui::Align2::RIGHT_BOTTOM, format!("{:.1} s · {:.1} V full scale", r.seconds, vmax), egui::FontId::proportional(10.0), theme::TEXT_FAINT);
    }
}

fn eng_hz(f: f64) -> String {
    if f >= 1000.0 { format!("{:.3}k", f / 1000.0).trim_end_matches('0').trim_end_matches('.').to_string() } else { format!("{f:.0}") }
}

fn ctrl_key(ui: &egui::Ui, k: egui::Key) -> bool {
    ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, k))
}
