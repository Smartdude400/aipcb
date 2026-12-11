//! aipcb Studio: main window.

use crate::agent::{self, AgentEvent, AgentRun};
use crate::canvas::{self, Cache, Camera, CanvasState, Layers};
use crate::jobs::{self, Job, JobEvent};
use crate::model::{self, BoardFiles, Drc, Netlist, View};
use crate::oai_agent;
use crate::providers::{self, Config, ConfigStep, DiscoverEvent, Found};
use crate::viewer3d::{Preset, Viewer3d};
use serde_json::Value;
use std::sync::mpsc::Receiver;
use crate::theme::{self, with_alpha};
use crate::fx;
use egui::{Align, Color32, CornerRadius, Layout, Margin, Rect, RichText, Stroke};
use std::collections::BTreeSet;
use home::plural;
use std::path::PathBuf;
use std::time::{Instant, SystemTime};

// ------------------------------------------------------------------ chat model

#[derive(Clone, Copy, PartialEq)]
enum Status {
    Running,
    Ok,
    Failed,
}

enum ChatItem {
    User { text: String, refs: Vec<String> },
    Assistant { text: String, msg_id: String },
    Tool { id: String, title: String, detail: String, input: String, output: String, status: Status, by_user: bool },
    Note { text: String, color: Color32 },
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Schematic,
    Code,
    Pcb,
    Render,
    Lab,
}

#[derive(PartialEq, Clone, Copy)]
enum RightTab {
    Objects,
    Nets,
    Checks,
}

pub struct Studio {
    root: PathBuf,
    ctx: egui::Context,
    boards: Vec<String>,
    board: String,
    files: BoardFiles,

    view: Option<View>,
    cache: Cache,
    drc: Option<Drc>,
    /// tools/power.py results (check.py writes them after DRC) and the pour heat maps as textures (F, B)
    pub(crate) power: Option<model::Power>,
    pub(crate) heat_tex: [Option<egui::TextureHandle>; 2],
    netlist: Option<Netlist>,
    mtimes: [Option<SystemTime>; 6], // view, drc, netlist, pcb, build status, power
    /// The last build.py run's result (failed builds keep the old netlist, so this says so).
    build_status: Option<model::BuildStatus>,
    /// Scroll the Code tab to this line (1-based) on the next frame.
    code_jump: Option<usize>,
    last_poll: Instant,
    need_fit: bool,
    fit_glide: bool,
    pending_ask: Option<String>,

    cam: Camera,
    layers: Layers,
    selection: BTreeSet<String>,
    hl_net: Option<String>,
    focus_marker: Option<model::P>,
    ai_focus: BTreeSet<String>,
    pending_zoom: Option<String>,

    tab: Tab,
    right_tab: RightTab,
    fold_inspect: bool,
    fold_project: bool,
    pcb_3d: bool, // the PCB tab last showed 3D
    // circuits/<board>.py, for the Code tab and the project description: (line, starts inside a """ string)
    code: Vec<(String, bool)>,
    code_stamp: Option<SystemTime>,
    project_desc: String,
    render_view: &'static str,
    sch_scale: f32,
    sch_pan: egui::Vec2,
    sch_sheet: egui::Vec2,
    sch_index: Option<(std::time::SystemTime, std::sync::Arc<dialogs::SchIndex>)>,
    search: String,
    nets_search: String,
    /// The chat history window is open.
    show_history: bool,
    /// Parts Lab tab (lab.rs): catalog, results, bench edits, the board's part checks.
    lab: lab::LabState,
    /// The saved conversation this chat belongs to (chats.rs); None until the first answer is saved.
    chat_id: Option<String>,
    /// The History window's list (read when it opens).
    history_list: Vec<crate::chats::SavedChat>,
    /// The PCB layer list is unfolded (it can cover part of a large board).
    layers_open: bool,
    /// The 3D camera preset last picked (highlighted in the presets list).
    preset3d: Option<Preset>,
    /// The keyboard shortcut sheet (? in the view bar, F1).
    show_keys: bool,
    /// Particle bursts where something just finished well, and where the buttons that start things are.
    bursts: Vec<fx::Burst>,
    btn_rects: std::collections::HashMap<String, Rect>,
    /// When each chat item first appeared (for its fade-in), and when the selection last changed.
    chat_seen: Vec<f64>,
    sel_key: String,
    sel_since: f64,
    /// Circuit diffs of AI runs, by the chat index of their summary note ("View changes"), and the one shown.
    change_diffs: std::collections::HashMap<usize, Vec<(char, String)>>,
    show_diff: Option<usize>,
    /// DRC errors and unrouted connections when the AI run started (for "DRC 0 → 2 errors").
    drc_before: Option<(usize, usize)>,
    /// Measure mode on the PCB (M): up to two points in board mm.
    measure_on: bool,
    measure_pts: Vec<[f32; 2]>,
    /// Cursor position in board mm (from the outline's top-left) and zoom relative to "fit", for the readout.
    cursor_mm: Option<[f32; 2]>,
    zoom_pct: f32,

    chat: Vec<ChatItem>,
    input: String,
    claude: Option<PathBuf>,
    agent: Option<AgentRun>,
    session: Option<String>,
    streamed_msgs: BTreeSet<String>,
    cur_msg: String,
    activity: String,
    got_result: bool,
    stderr_tail: Vec<String>,
    auth_problem: bool,
    run_started: Option<Instant>,

    jobs: Vec<Job>,
    kicad_py: PathBuf,
    kicad_cli: PathBuf,

    /// The window's normal (not maximized) size and whether it is maximized, saved when Studio closes.
    win: Option<crate::providers::WindowState>,

    // AI backends
    cfg: Config,
    discovered: Vec<Found>,
    discover_rx: Option<Receiver<DiscoverEvent>>,
    env_keys: Vec<&'static str>,
    config_rx: Option<(String, Receiver<ConfigStep>)>,
    config_status: std::collections::HashMap<String, (String, Color32)>,
    show_connections: bool,
    conn_sel: String,
    oai_history: Vec<Value>,
    /// The running agent only compacts the history (Compact button).
    compact_run: bool,
    /// Real prompt + completion tokens of the last request (OpenAI-compatible servers that report usage).
    last_usage: Option<usize>,
    /// The active model's context window, when its server reports it.
    model_window: Option<usize>,
    /// Tokens per second: (live or last reply's rate, exact). Shown under the composer.
    speed: Option<(f32, bool)>,
    /// This run's generated tokens and generation seconds, for the average in the Done line.
    run_gen: (usize, f32, bool),
    /// (board, tools) -> estimated tokens of system prompt + tool definitions.
    overhead_cache: Option<(String, bool, usize)>,
    /// Snapshot taken before the running AI request (board, dir); dropped afterwards if nothing changed.
    pending_snapshot: Option<(String, PathBuf)>,
    /// Events still arriving from a run the user stopped.
    stopping: Option<(std::sync::mpsc::Receiver<AgentEvent>, Instant)>,

    // 3D
    viewer: Viewer3d,
    live3d: bool,
    last_glb_try: Option<Instant>,

    // command palette, toasts, context menu
    palette_open: bool,
    palette_query: String,
    palette_idx: usize,
    toasts: Vec<(String, Color32, Instant)>,
    menu_ref: Option<String>,
    menu_net: Option<String>,

    // AIPCB_SCREENSHOT=<png>: save a screenshot of the window after it settles, then quit (for testing).
    img_cache: std::collections::HashMap<PathBuf, (u128, std::sync::Arc<[u8]>)>,
    frame_no: u64,
    shot_requested: bool,
    settle_until: Option<Instant>,
    screenshot: Option<PathBuf>,
    stop_after: Option<f32>, // AIPCB_STOP_AFTER=<s>: press Stop after s seconds (testing)
    shot_done: std::sync::Arc<std::sync::atomic::AtomicBool>,

    // Home screen (home.rs): None = the board editor is showing
    home: Option<home::Page>,
    projects: Vec<model::ProjectInfo>,
    projects_scanned: Instant,
    thumbs: std::collections::HashMap<String, (Option<SystemTime>, Option<(View, Cache)>)>,
    new_project: Option<home::NewProject>,
    project_dialog: Option<home::ProjectDialog>,
    home_prompt: String,
    home_name: String,
    home_name_edited: bool,
    home_error: String,
    project_filter: String,
    tools: Vec<home::ToolStatus>,
    tools_rx: Option<Receiver<Vec<home::ToolStatus>>>,
    tool_edit: Vec<String>,
    restart_needed: bool,
    update: home::Update,
    update_rx: Option<Receiver<home::Update>>,
    // boards that existed when the current AI run started: a new one it builds is opened when ready
    boards_before_run: Option<BTreeSet<String>>,
    boards_scanned: Instant,
}

impl Studio {
    pub fn new(root: PathBuf, ctx: egui::Context) -> Self {
        let boards = model::list_boards(&root);
        let cfg = Config::load();
        fx::set_motion(cfg.animations);
        // the last board opened, if it still exists
        let board = cfg
            .recent
            .iter()
            .find(|r| boards.contains(r))
            .or(boards.first())
            .cloned()
            .unwrap_or_default();
        let kicad_home = std::env::var("KICAD_HOME").map(PathBuf::from).unwrap_or_else(|_| {
            // Per-user install first, then the all-users one.
            let per_user = PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("Programs\\KiCad\\10.0");
            let all_users = PathBuf::from(std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into()))
                .join("KiCad\\10.0");
            if !per_user.join("bin\\kicad-cli.exe").exists() && all_users.join("bin\\kicad-cli.exe").exists() {
                all_users
            } else {
                per_user
            }
        });
        let mut s = Self {
            files: BoardFiles::new(&root, &board),
            root,
            ctx,
            boards,
            board,
            view: None,
            cache: Cache::default(),
            drc: None,
            power: None,
            heat_tex: [None, None],
            netlist: None,
            mtimes: [None; 6],
            build_status: None,
            code_jump: None,
            nets_search: String::new(),
            show_history: false,
            lab: Default::default(),
            chat_id: None,
            history_list: Vec::new(),
            layers_open: true,
            preset3d: Some(Preset::Iso),
            show_keys: false,
            bursts: Vec::new(),
            btn_rects: Default::default(),
            chat_seen: Vec::new(),
            sel_key: String::new(),
            sel_since: 0.0,
            change_diffs: Default::default(),
            show_diff: None,
            drc_before: None,
            measure_on: false,
            measure_pts: Vec::new(),
            cursor_mm: None,
            zoom_pct: 100.0,
            last_poll: Instant::now() - std::time::Duration::from_secs(10),
            need_fit: true,
            fit_glide: false,
            pending_ask: None,
            cam: Camera::default(),
            layers: Layers::default(),
            selection: BTreeSet::new(),
            hl_net: None,
            focus_marker: None,
            ai_focus: BTreeSet::new(),
            pending_zoom: None,
            tab: Tab::Pcb,
            right_tab: RightTab::Objects,
            fold_inspect: true,
            fold_project: true,
            pcb_3d: false,
            code: Vec::new(),
            code_stamp: None,
            project_desc: String::new(),
            render_view: "iso",
            sch_scale: 0.0,
            sch_pan: egui::Vec2::ZERO,
            sch_sheet: egui::Vec2::ZERO,
            sch_index: None,
            search: String::new(),
            chat: Vec::new(),
            input: String::new(),
            claude: agent::find_claude(),
            agent: None,
            session: None,
            streamed_msgs: BTreeSet::new(),
            cur_msg: String::new(),
            activity: String::new(),
            got_result: false,
            stderr_tail: Vec::new(),
            auth_problem: false,
            run_started: None,
            jobs: Vec::new(),
            kicad_py: kicad_home.join("bin\\python.exe"),
            kicad_cli: kicad_home.join("bin\\kicad-cli.exe"),
            cfg,
            discovered: Vec::new(),
            discover_rx: None,
            env_keys: providers::env_keys(),
            config_rx: None,
            config_status: Default::default(),
            show_connections: false,
            conn_sel: String::new(),
            oai_history: Vec::new(),
            compact_run: false,
            stopping: None,
            pending_snapshot: None,
            last_usage: None,
            model_window: None,
            speed: None,
            run_gen: (0, 0.0, true),
            overhead_cache: None,
            viewer: Viewer3d::default(),
            live3d: true,
            last_glb_try: None,
            palette_open: false,
            palette_query: String::new(),
            palette_idx: 0,
            toasts: Vec::new(),
            menu_ref: None,
            menu_net: None,
            img_cache: Default::default(),
            frame_no: 0,
            shot_requested: false,
            settle_until: None,
            screenshot: std::env::var("AIPCB_SCREENSHOT").ok().map(PathBuf::from),
            stop_after: std::env::var("AIPCB_STOP_AFTER").ok().and_then(|s| s.parse().ok()),
            shot_done: Default::default(),
            home: None,
            projects: Vec::new(),
            projects_scanned: Instant::now() - std::time::Duration::from_secs(10),
            thumbs: Default::default(),
            new_project: None,
            project_dialog: None,
            home_prompt: String::new(),
            home_name: String::new(),
            home_name_edited: false,
            home_error: String::new(),
            project_filter: String::new(),
            tools: Vec::new(),
            tools_rx: None,
            win: None,
            tool_edit: Vec::new(),
            restart_needed: false,
            update: home::Update::Idle,
            update_rx: None,
            boards_before_run: None,
            boards_scanned: Instant::now(),
        };
        s.check_tools();
        s.poll_files(true);
        if let Ok(sel) = std::env::var("AIPCB_SELECT") {
            s.selection = sel.split(',').map(|r| r.trim().to_string()).filter(|r| !r.is_empty()).collect();
        }
        if let Ok(net) = std::env::var("AIPCB_NET") {
            s.hl_net = Some(net);
        }
        if std::env::var("AIPCB_CURRENT").is_ok() {
            s.layers.current = true;
        }
        match std::env::var("AIPCB_TAB").as_deref() {
            Ok("schematic") => s.tab = Tab::Schematic,
            Ok("3d") => s.tab = Tab::Render,
            Ok("code") => s.tab = Tab::Code,
            Ok("lab") => s.tab = Tab::Lab,
            _ => {}
        }
        match std::env::var("AIPCB_RIGHT").as_deref() {
            Ok("objects") => s.right_tab = RightTab::Objects,
            Ok("nets") => s.right_tab = RightTab::Nets,
            Ok("checks") => s.right_tab = RightTab::Checks,
            _ => {}
        }
        // Studio crashed last time: say so once, with where the details are
        if let Some(dir) = providers::config_path().parent() {
            let marker = dir.join("crashed");
            if let Ok(what) = std::fs::read_to_string(&marker) {
                let _ = std::fs::remove_file(&marker);
                let first = what.lines().last().unwrap_or("").chars().take(160).collect::<String>();
                s.chat.push(ChatItem::Note {
                    text: format!(
                        "Studio closed unexpectedly last time ({first}). The details are in {}. Please attach that file when you report the problem on GitHub.",
                        dir.join("crash.log").display()
                    ),
                    color: theme::WARN,
                });
            }
        }
        if let Ok(id) = std::env::var("AIPCB_LAB") {
            s.lab.selected = id;
            s.tab = Tab::Lab;
            s.lab.sim.mode = labsim::LabMode::Parts;
        }
        // AIPCB_SIM=1: the Lab's Simulate mode, started right away (the screenshot waits a few seconds into the run)
        if std::env::var_os("AIPCB_SIM").is_some() {
            s.tab = Tab::Lab;
            s.lab.sim.mode = labsim::LabMode::Simulate;
            s.lab.sim.autorun = true;
            s.lab.sim.hooked = true;
        }
        if let Ok(t) = std::env::var("AIPCB_SIM_ASK") {
            s.tab = Tab::Lab;
            s.lab.sim.mode = labsim::LabMode::Simulate;
            s.lab.sim.ask_hook = Some(t);
            s.lab.sim.hooked = true;
        }
        // AIPCB_LAB_SET=led:vs=5,r=47 : simulate that bench of the selected part with these values (test hook)
        if let Ok(spec) = std::env::var("AIPCB_LAB_SET") {
            s.lab.hook = lab::parse_hook(&spec);
        }
        let editor_hook = ["AIPCB_LAB", "AIPCB_SIM", "AIPCB_SIM_ASK", "AIPCB_SELECT", "AIPCB_NET", "AIPCB_TAB", "AIPCB_RIGHT", "AIPCB_RUN", "AIPCB_ASK", "AIPCB_DEMO_CHAT", "AIPCB_EXPLODE", "AIPCB_STOP_AFTER", "AIPCB_UNDO", "AIPCB_HISTORY"]
            .iter()
            .any(|k| std::env::var_os(k).is_some());
        match std::env::var("AIPCB_HOME").as_deref() {
            Ok("projects") => s.home = Some(home::Page::Projects),
            Ok("templates") => s.home = Some(home::Page::Templates),
            Ok("settings") => s.home = Some(home::Page::Settings),
            Ok("new") => {
                s.home = Some(home::Page::Home);
                s.new_project = Some(home::NewProject::new(home::Start::Ai));
            }
            Ok("0") | Ok("off") => {}
            Ok(_) => s.home = Some(home::Page::Home),
            Err(_) if s.cfg.home_on_start && !editor_hook => s.home = Some(home::Page::Home),
            Err(_) => {}
        }
        if s.boards.is_empty() && s.home.is_none() && !editor_hook {
            s.home = Some(home::Page::Home); // nothing to edit yet
        }
        s.discover_rx = Some(providers::discover(s.ctx.clone()));
        s.conn_sel = s.cfg.active.clone();
        if std::env::var("AIPCB_CONNECT").is_ok() {
            s.show_connections = true;
        }
        if let Ok(q) = std::env::var("AIPCB_PALETTE") {
            s.palette_open = true;
            s.palette_query = q;
        }
        if let Ok(id) = std::env::var("AIPCB_ENDPOINT") {
            // test hook: select and auto-configure an endpoint at startup
            s.select_endpoint(&id);
        }
        if std::env::var("AIPCB_EXPLODE").is_ok() {
            s.viewer.explode = 0.7;
            s.viewer.xray = true;
        }
        if std::env::var("AIPCB_DEMO_CHAT").is_ok() {
            s.demo_chat();
        }
        // Test hooks: AIPCB_UNDO=1 presses Undo (last AI change), AIPCB_RUN=check|build|... runs a pipeline step,
        // AIPCB_ASK="..." sends a prompt.
        if std::env::var_os("AIPCB_HISTORY").is_some() {
            s.show_history = true; // test hook: open the chat history window
        }
        if std::env::var_os("AIPCB_UNDO").is_some() {
            s.undo_ai();
        }
        if let Ok(step) = std::env::var("AIPCB_RUN") {
            s.run_tool(&format!("{}{}", step[..1].to_uppercase(), &step[1..]), &format!("{step}.py"), &[]);
        }
        // AIPCB_CREATE=blank:<name> | copy:<from>:<name> | ai:<name>:<description> creates a project (testing)
        if let Ok(spec) = std::env::var("AIPCB_CREATE") {
            let parts: Vec<&str> = spec.splitn(3, ':').collect();
            let r = match parts.as_slice() {
                ["blank", name] => s.create_project(name, &home::Start::Blank, "", 50.0, 40.0),
                ["copy", from, name] => s.create_project(name, &home::Start::Copy(from.to_string()), "", 50.0, 40.0),
                ["ai", name, desc] => s.create_project(name, &home::Start::Ai, desc, 50.0, 40.0),
                _ => Err(format!("bad AIPCB_CREATE: {spec}")),
            };
            if let Err(e) = r {
                eprintln!("AIPCB_CREATE: {e}");
            }
        }
        if let Ok(q) = std::env::var("AIPCB_ASK") {
            if std::env::var("AIPCB_ENDPOINT").is_ok() {
                s.pending_ask = Some(q); // sent once the endpoint is configured
            } else {
                s.send(q);
            }
        }
        s
    }

    /// Sample conversation used for visual testing (AIPCB_DEMO_CHAT=1).
    fn demo_chat(&mut self) {
        self.chat = vec![
            ChatItem::User { text: "Explain U1: what it does and why it's this part.".into(), refs: vec!["U1".into()] },
            ChatItem::Tool { id: "1".into(), title: "Reading".into(), detail: "circuits/example_ldo.py".into(), input: "{}".into(), output: String::new(), status: Status::Ok, by_user: false },
            ChatItem::Assistant {
                text: "**U1** is an `AMS1117-3.3` linear regulator. It drops the **+5V** input from J1 to a steady **+3V3** rail.\n\n- C1 (10 µF) on the input and C2 (10 µF) on the output keep it stable; the AMS1117 needs ≥10 µF on its output.\n- The tab is pin 2 (VO), so the large pad also carries +3V3 and spreads heat.\n- At 5 V in it burns (5 − 3.3) × I, about 0.17 W at 100 mA. Fine for SOT-223.".into(),
                msg_id: "m1".into(),
            },
            ChatItem::Note { text: "Done · 2 turns · 9.4s".into(), color: theme::TEXT_DIM },
            ChatItem::User { text: "Move C2 closer to the regulator output and re-route.".into(), refs: vec!["C2".into()] },
            ChatItem::Tool { id: "2".into(), title: "Editing".into(), detail: "circuits/example_ldo.py".into(), input: "{}".into(), output: String::new(), status: Status::Ok, by_user: false },
            ChatItem::Tool { id: "3".into(), title: "Building board".into(), detail: "uv run tools/build.py example_ldo --place".into(), input: "{}".into(), output: "BUILD example_ldo: 6 parts".into(), status: Status::Ok, by_user: false },
            ChatItem::Tool { id: "4".into(), title: "Autorouting".into(), detail: "uv run tools/autoroute.py example_ldo --pour GND".into(), input: "{}".into(), output: String::new(), status: Status::Running, by_user: false },
        ];
    }

    pub(crate) fn switch_board(&mut self, name: String) {
        if name == self.board {
            return;
        }
        self.board = name;
        self.remember(&self.board.clone());
        self.files = BoardFiles::new(&self.root, &self.board);
        self.view = None;
        self.drc = None;
        self.power = None;
        self.heat_tex = [None, None];
        self.netlist = None;
        self.mtimes = [None; 6];
        self.build_status = None;
        self.selection.clear();
        self.hl_net = None;
        self.session = None; // a fresh AI conversation per board
        self.chat_id = None;
        self.need_fit = true;
        self.poll_files(true);
        self.ctx.forget_all_images();
    }

    /// While the AI runs, look for boards it creates (new circuits/<name>.py) and open each one as soon as its
    /// view exists, keeping the conversation going.
    fn watch_new_boards(&mut self) {
        let running = self.agent.is_some();
        if !running && self.boards_before_run.is_none() {
            return;
        }
        if running && self.boards_before_run.is_none() {
            self.boards_before_run = Some(model::list_boards(&self.root).into_iter().collect());
            self.boards_scanned = Instant::now();
            return;
        }
        if running && self.boards_scanned.elapsed().as_millis() < 1000 {
            return;
        }
        self.boards_scanned = Instant::now();
        let now = model::list_boards(&self.root);
        let before = self.boards_before_run.clone().unwrap_or_default();
        let mut opened = None;
        for b in now.iter().filter(|b| !before.contains(*b)) {
            // only a board this run worked on (its name is in one of the AI's tool calls), not one another program made
            let ours = self.chat.iter().any(|c| matches!(c, ChatItem::Tool { input, by_user: false, .. } if input.contains(b.as_str())));
            if ours && BoardFiles::new(&self.root, b).view.exists() {
                opened = Some(b.clone());
            }
        }
        if now != self.boards {
            self.boards = now;
        }
        if let Some(b) = opened {
            if let Some(set) = &mut self.boards_before_run {
                set.insert(b.clone());
            }
            if b != self.board {
                let session = self.session.take();
                self.switch_board(b.clone());
                self.session = session; // same conversation, now about the new board
                self.home = None;
                self.chat.push(ChatItem::Note { text: format!("Opened the new board {b}."), color: theme::ACCENT });
                self.toast(format!("Opened {b}"), theme::ACCENT);
            }
        }
        if !running {
            self.boards_before_run = None;
        }
    }

    // -------------------------------------------------------------- file watching

    fn poll_files(&mut self, force: bool) {
        if !force && self.last_poll.elapsed().as_millis() < 500 {
            return;
        }
        self.last_poll = Instant::now();
        let f = &self.files;
        let now = [model::mtime(&f.view), model::mtime(&f.drc), model::mtime(&f.netlist), model::mtime(&f.pcb), model::mtime(&f.status), model::mtime(&f.power)];
        if now[4] != self.mtimes[4] {
            self.build_status = model::load_json(&f.status);
        }
        if now[0] != self.mtimes[0] {
            if let Some(v) = model::load_json::<View>(&f.view) {
                self.cache = Cache::build(&v);
                if self.view.is_none() {
                    self.need_fit = true;
                }
                let refs: BTreeSet<String> = v.footprints.iter().map(|f| f.reference.clone()).collect();
                self.selection.retain(|r| refs.contains(r));
                self.view = Some(v);
            }
        }
        if now[1] != self.mtimes[1] {
            self.drc = model::load_json(&f.drc);
        }
        if now[5] != self.mtimes[5] {
            self.power = model::load_json(&f.power);
            self.heat_tex = [None, None];
            if let Some(p) = &self.power {
                let dir = f.power.parent().map(|d| d.to_path_buf()).unwrap_or_default();
                for (k, layer) in ["F", "B"].into_iter().enumerate() {
                    let Some(h) = p.heat.get(layer) else { continue };
                    let Ok(img) = image::open(dir.join(&h.png)) else { continue };
                    let img = img.to_rgba8();
                    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                    self.heat_tex[k] = Some(self.ctx.load_texture(format!("heat_{layer}"), ci, egui::TextureOptions::LINEAR));
                }
            }
        }
        if now[2] != self.mtimes[2] {
            self.netlist = model::load_json(&f.netlist);
            self.ctx.forget_all_images(); // schematic SVG is regenerated with the netlist
        }
        // Board changed (e.g. edited in KiCad) but the view is stale -> re-export quietly.
        let stale = match (now[3], now[0]) {
            (Some(pcb), Some(view)) => pcb > view,
            (Some(_), None) => true,
            _ => false,
        };
        let busy = self.jobs.iter().any(|j| j.silent) || self.agent_tool_running();
        if stale && !busy && self.kicad_py.exists() {
            let args = vec![self.root.join("tools/kicad_view.py").to_string_lossy().to_string(), self.board.clone()];
            if let Ok(rx) = jobs::spawn(&self.root, &self.kicad_py.clone(), &args, self.ctx.clone()) {
                self.jobs.push(Job { title: "Refreshing view".into(), rx, chat_index: usize::MAX, silent: true, snapshot: None });
            }
        }
        self.mtimes = now;
        self.load_code();
    }

    /// The current view on or off; without power.json yet it runs the check, which writes it.
    pub(crate) fn toggle_current(&mut self) {
        self.layers.current = !self.layers.current;
        if self.layers.current && self.power.is_none() && !self.jobs.iter().any(|j| j.title == "Checking quietly") {
            self.run_quiet_check();
            self.toast("Solving the current in the copper…", theme::INFO);
        }
    }

    fn agent_tool_running(&self) -> bool {
        self.agent.is_some()
            && self.chat.iter().any(|c| matches!(c, ChatItem::Tool { status: Status::Running, by_user: false, .. }))
    }

    // -------------------------------------------------------------- pipeline jobs

    fn run_tool(&mut self, title: &str, script: &str, extra: &[&str]) {
        // board-changing jobs get an undo snapshot, like AI runs (dropped again if the job changes nothing)
        let changes = matches!(script, "edit.py" | "autoroute.py") || (script == "build.py" && extra.contains(&"--place"));
        let snapshot = if changes { model::snapshot(&self.root, &self.board, title) } else { None };
        let mut args = vec!["run".to_string(), format!("tools/{script}"), self.board.clone()];
        args.extend(extra.iter().map(|s| s.to_string()));
        let detail = format!("uv {}", args.join(" "));
        match jobs::spawn(&self.root, &PathBuf::from("uv"), &args, self.ctx.clone()) {
            Ok(rx) => {
                self.chat.push(ChatItem::Tool {
                    id: String::new(),
                    title: title.into(),
                    detail,
                    input: String::new(),
                    output: String::new(),
                    status: Status::Running,
                    by_user: true,
                });
                let idx = self.chat.len() - 1;
                self.jobs.push(Job { title: title.into(), rx, chat_index: idx, silent: false, snapshot });
            }
            Err(e) => self.chat.push(ChatItem::Note { text: format!("Could not start uv: {e}"), color: theme::ERROR }),
        }
    }

    /// check.py in the background: no chat entry, no toast; drc.json is reloaded when it finishes.
    fn run_quiet_check(&mut self) {
        let args = vec!["run".to_string(), "tools/check.py".to_string(), self.board.clone()];
        if let Ok(rx) = jobs::spawn(&self.root, &PathBuf::from("uv"), &args, self.ctx.clone()) {
            self.jobs.push(Job { title: "Checking quietly".into(), rx, chat_index: usize::MAX, silent: true, snapshot: None });
        }
    }

    fn pump_jobs(&mut self) {
        let mut finished = Vec::new();
        let mut toasts = Vec::new();
        for (ji, job) in self.jobs.iter().enumerate() {
            while let Ok(ev) = job.rx.try_recv() {
                match ev {
                    JobEvent::Line(l) => {
                        if let Some(ChatItem::Tool { output, .. }) = self.chat.get_mut(job.chat_index) {
                            output.push_str(&l);
                            output.push('\n');
                        }
                    }
                    JobEvent::Exited(code) => {
                        if let Some(ChatItem::Tool { status, .. }) = self.chat.get_mut(job.chat_index) {
                            *status = if code == 0 { Status::Ok } else { Status::Failed };
                        }
                        if !job.silent && code == 0 && job.title == "Check" {
                            // the result is shown once drc.json is loaded, below
                        } else if !job.silent {
                            toasts.push(if code == 0 && job.snapshot.is_some() {
                                (format!("✓ {} · Ctrl+Z undoes it", job.title), theme::ACCENT)
                            } else if code == 0 {
                                (format!("✓ {} finished", job.title), theme::ACCENT)
                            } else {
                                (format!("✗ {} failed", job.title), theme::ERROR)
                            });
                        } else if job.title == "Exporting 3D" && code != 0 {
                            toasts.push(("✗ 3D export failed".to_string(), theme::ERROR));
                        }
                        finished.push(ji);
                    }
                }
            }
        }
        for (t, c) in toasts {
            self.toast(t, c);
        }
        for &ji in &finished {
            let j = &self.jobs[ji];
            if j.silent || !self.chat.get(j.chat_index).is_some_and(|c| matches!(c, ChatItem::Tool { status: Status::Ok, .. })) {
                continue;
            }
            let big = j.title == "Export fab files";
            let color = match j.title.as_str() {
                "Autoroute" => theme::SELECT,
                "Check" => theme::WARN,
                "Render" => theme::VIOLET,
                _ => theme::ACCENT,
            };
            let screen = self.ctx.content_rect();
            let pos = self.btn_rects.get(j.title.as_str()).map(|r| r.center()).unwrap_or(egui::pos2(screen.center().x, screen.top() + 40.0));
            let pos = if big { egui::pos2(screen.center().x, screen.top() + 60.0) } else { pos };
            self.bursts.push(fx::Burst { pos, born: self.ctx.input(|i| i.time), color, big });
        }
        for ji in finished.into_iter().rev() {
            let j = self.jobs.remove(ji);
            if j.title == "Render" {
                self.ctx.forget_all_images();
            }
            if let Some(dir) = &j.snapshot {
                if !model::snapshot_differs(&self.root, &self.board, dir) {
                    let _ = std::fs::remove_dir_all(dir);
                }
            }
            self.poll_files(true);
            let ok = matches!(self.chat.get(j.chat_index), Some(ChatItem::Tool { status: Status::Ok, .. }));
            // a Build or an edit changes what is connected: re-check quietly, so the ratsnest and the
            // ERC/DRC status stay current without pressing Run DRC (Autoroute checks by itself)
            let changed_board = j.title == "Build" || j.snapshot.is_some() && !j.title.starts_with("Autoroute");
            if ok && changed_board && self.agent.is_none() && !self.jobs.iter().any(|x| x.title == "Checking quietly") {
                self.run_quiet_check();
            }
            if j.title == "Check" && ok {
                let t = match &self.drc {
                    Some(d) => format!("DRC: {} · {} · {} unrouted", plural(d.count("error"), "error"), plural(d.count("warning"), "warning"), d.unconnected_items.len()),
                    None => "Check finished".into(),
                };
                let clean = self.drc.as_ref().is_some_and(|d| d.violations.is_empty() && d.unconnected_items.is_empty());
                self.toast(format!("{} {t}", if clean { "✓" } else { "⚠" }), if clean { theme::ACCENT } else { theme::WARN });
            }
        }
    }

    // -------------------------------------------------------------- AI

    fn context_block(&self) -> String {
        let mut s = String::from("[aipcb context]\n");
        let power = self.power.as_ref().map(|p| {
            let rails: Vec<String> = p
                .supply()
                .filter(|r| r.note.is_none())
                .map(|r| format!("{} {:.2} A, -{:.1} mV at {}", r.net, r.current, r.max_drop_mv, r.worst_load.as_deref().unwrap_or("-")))
                .collect();
            format!("power: {}; {} errors, {} warnings{}\n", rails.join("; "), p.count("error"), p.count("warning"), if p.assumed.is_empty() { "" } else { " (some currents estimated)" })
        });
        s += &format!(
            "board: {b} (circuit circuits/{b}.py, layout boards/{b}/{b}.kicad_pcb)\n",
            b = self.board
        );
        if let Some(b) = self.lab.board.as_ref().filter(|b| !b.checks.is_empty()) {
            let bad: Vec<&str> = b.checks.iter().filter(|c| c.status == "fail" || c.status == "warn").map(|c| c.what.as_str()).take(6).collect();
            s += &format!("part checks: {} errors, {} warnings{}\n", b.count("fail"), b.count("warn"), if bad.is_empty() { String::new() } else { format!(": {}", bad.join("; ")) });
        }
        let fw = self.root.join("firmware").join(&self.board).join("main.py");
        match self.sim_engine() {
            (labsim::Engine::Firmware, mcu) => s += &format!(
                "firmware: {} MicroPython on {mcu}{} (tools/firmware.py {} pins | check)\n",
                format_args!("firmware/{}/main.py", self.board),
                if fw.exists() { "" } else { ", not written yet" },
                self.board
            ),
            (_, _) if self.tab == Tab::Lab => s += &format!("simulation: no MicroPython chip, the circuit is simulated (tools/circuitsim.py {})\n", self.board),
            _ => {}
        }
        if self.tab == Tab::Lab && self.lab.sim.mode == labsim::LabMode::Simulate {
            s += &self.sim_context();
        }
        if self.tab == Tab::Lab && self.lab.sim.mode == labsim::LabMode::Parts && !self.lab.selected.is_empty() {
            s += &format!("open in the Parts Lab: {} (tools/partlab.py run {})\n", self.lab.selected, self.lab.selected);
        }
        let others: Vec<&str> = self.boards.iter().filter(|b| **b != self.board).map(|b| b.as_str()).collect();
        if !others.is_empty() {
            s += &format!("other boards: {}\n", others.join(", "));
        }
        if let Some(v) = &self.view {
            s += &format!(
                "board size: {:.1} x {:.1} mm, {} parts, {} nets\n",
                v.bbox[2] - v.bbox[0],
                v.bbox[3] - v.bbox[1],
                v.footprints.len(),
                v.nets.len()
            );
        }
        if let Some(d) = &self.drc {
            s += &format!(
                "last DRC: {} errors, {} warnings, {} unrouted\n",
                d.count("error"),
                d.count("warning"),
                d.unconnected_items.len()
            );
        }
        if let Some(n) = &self.netlist {
            s += &format!("last ERC: {} errors, {} warnings\n", n.erc.errors, n.erc.warnings);
        }
        if let Some(p) = power {
            s += &p;
        }
        if self.selection.is_empty() {
            s += "selected in the app: nothing\n";
        } else {
            s += "selected in the app:\n";
            if let Some(v) = &self.view {
                for f in v.footprints.iter().filter(|f| self.selection.contains(&f.reference)) {
                    let mut pads: Vec<String> = Vec::new();
                    for p in &f.pads {
                        let s = format!("{}:{}", p.num, if p.net.is_empty() { "nc" } else { &p.net });
                        if !pads.contains(&s) {
                            pads.push(s);
                        }
                    }
                    let lcsc = f.fields.get("LCSC").map(|c| format!(", LCSC {c}")).unwrap_or_default();
                    s += &format!(
                        "- {} = {}, footprint {}, {} side, at ({:.2}, {:.2}) mm from board top-left, rot {}°{}; pads {}\n",
                        f.reference,
                        f.value,
                        f.footprint,
                        if f.side == "B" { "bottom" } else { "top" },
                        f.pos[0] - v.bbox[0],
                        f.pos[1] - v.bbox[1],
                        f.rot,
                        lcsc,
                        pads.join(" ")
                    );
                }
            }
        }
        if let Some(n) = &self.hl_net {
            s += &format!("highlighted net: {n}\n");
        }
        s += "[/aipcb context]\n\n";
        s
    }

    fn send(&mut self, text: String) {
        let text = text.trim().to_string();
        if text.is_empty() || self.agent.is_some() {
            return;
        }
        if self.cfg.active != "claude-code" {
            self.send_oai(text);
            return;
        }
        let Some(claude) = self.claude.clone() else {
            self.chat.push(ChatItem::User { text, refs: vec![] });
            self.chat.push(ChatItem::Note {
                text: "Claude Code CLI not found. Install it, then restart the app (see the banner above).".into(),
                color: theme::ERROR,
            });
            return;
        };
        let refs: Vec<String> = self.selection.iter().cloned().collect();
        let prompt = format!("{}{}", self.context_block(), text);
        self.begin_snapshot(&text);
        self.chat.push(ChatItem::User { text, refs: refs.clone() });
        self.ai_focus = refs.into_iter().collect();
        self.streamed_msgs.clear();
        self.got_result = false;
        self.stderr_tail.clear();
        self.activity = "Starting Claude…".into();
        self.run_started = Some(Instant::now());
        let effort = self.thinking();
        match agent::start(&claude, &self.root, &prompt, self.session.as_deref(), Some(effort.as_str()), self.ctx.clone()) {
            Ok(run) => self.agent = Some(run),
            Err(e) => {
                self.chat.push(ChatItem::Note { text: format!("Could not start Claude: {e}"), color: theme::ERROR });
            }
        }
    }

    fn send_oai(&mut self, text: String) {
        let Some(ep) = self.cfg.active_endpoint().cloned() else {
            self.show_connections = true;
            return;
        };
        let refs: Vec<String> = self.selection.iter().cloned().collect();
        self.chat.push(ChatItem::User { text: text.clone(), refs: refs.clone() });
        if ep.model.is_empty() {
            self.chat.push(ChatItem::Note { text: format!("{} has no model selected yet. Pick one in Connections.", ep.name), color: theme::WARN });
            self.show_connections = true;
            self.conn_sel = ep.id.clone();
            return;
        }
        if ep.needs_key() {
            self.chat.push(ChatItem::Note { text: format!("{} needs an API key. Add it in Connections.", ep.name), color: theme::WARN });
            self.show_connections = true;
            self.conn_sel = ep.id.clone();
            return;
        }
        self.ai_focus = refs.into_iter().collect();
        self.begin_snapshot(&text);
        self.streamed_msgs.clear();
        self.got_result = false;
        self.stderr_tail.clear();
        self.activity = format!("Asking {}…", ep.model);
        self.run_started = Some(Instant::now());
        let req = oai_agent::Request {
            tools: ep.tools.unwrap_or(true),
            ep,
            root: self.root.clone(),
            board: self.board.clone(),
            history: self.oai_history.clone(),
            prompt: format!("{}{}", self.context_block(), text),
            compact_tokens: self.cfg.compact_tokens,
            compact_only: false,
            thinking: self.thinking(),
        };
        self.compact_run = false;
        self.agent = Some(oai_agent::start(req, self.ctx.clone()));
    }

    /// Save the current board's files so the AI's change can be undone.
    fn begin_snapshot(&mut self, prompt: &str) {
        self.drc_before = self.drc.as_ref().map(|d| (d.count("error"), d.unconnected_items.len()));
        let label: String = prompt.chars().take(80).collect();
        self.pending_snapshot = model::snapshot(&self.root, &self.board, &label).map(|d| (self.board.clone(), d));
    }

    /// After a run: keep the snapshot only if the AI changed something.
    fn end_snapshot(&mut self) {
        if let Some((board, dir)) = self.pending_snapshot.take() {
            if !model::snapshot_differs(&self.root, &board, &dir) {
                let _ = std::fs::remove_dir_all(&dir);
            } else if board == self.board {
                self.change_note(&dir);
            }
        }
    }

    /// After an AI run that changed something: what changed, in one line, with the circuit diff behind
    /// "View changes" (the snapshot is the state before the run).
    fn change_note(&mut self, dir: &std::path::Path) {
        let old_c = std::fs::read_to_string(dir.join("circuit.py")).unwrap_or_default();
        let new_c = std::fs::read_to_string(&self.files.circuit).unwrap_or_default();
        let ops = model::line_diff(&old_c, &new_c);
        let (add, del) = (ops.iter().filter(|o| o.0 == '+').count(), ops.iter().filter(|o| o.0 == '-').count());
        let old_b = std::fs::read_to_string(dir.join("board.kicad_pcb")).unwrap_or_default();
        let new_b = std::fs::read_to_string(&self.files.pcb).unwrap_or_default();
        let mut parts: Vec<String> = Vec::new();
        if add + del > 0 {
            parts.push(format!("circuits/{}.py +{add} −{del}", self.board));
        }
        if old_b != new_b {
            let moved = model::moved_parts(&old_b, &new_b);
            let (t0, t1) = (old_b.matches("(segment").count(), new_b.matches("(segment").count());
            let mut b = Vec::new();
            if !moved.is_empty() {
                b.push(format!("{} moved", plural(moved.len(), "part")));
            }
            if t0 != t1 {
                b.push(format!("tracks {t0} → {t1}"));
            }
            parts.push(if b.is_empty() { "board layout changed".into() } else { b.join(" · ") });
        }
        if let (Some((e0, u0)), Some(d)) = (self.drc_before, self.drc.as_ref()) {
            let (e1, u1) = (d.count("error"), d.unconnected_items.len());
            if (e0, u0) != (e1, u1) {
                parts.push(format!("DRC {e0} → {e1} errors, {u0} → {u1} unrouted"));
            }
        }
        if parts.is_empty() {
            return;
        }
        self.chat.push(ChatItem::Note { text: format!("Changed: {}", parts.join(" · ")), color: theme::INFO });
        if add + del > 0 {
            self.change_diffs.insert(self.chat.len() - 1, ops);
        }
    }

    /// The newest undoable AI change of the current board.
    pub(crate) fn last_snapshot(&self) -> Option<model::Snapshot> {
        model::snapshots(&self.root, &self.board).into_iter().next()
    }

    /// Undo (or, pressed again, redo) the last change to the board, by the AI or by a board-changing job:
    /// restore the files, then rebuild.
    pub(crate) fn undo_ai(&mut self) {
        if self.agent.is_some() || self.jobs.iter().any(|j| !j.silent) {
            return;
        }
        let Some(snap) = self.last_snapshot() else { return };
        let redo = snap.label.starts_with("Redo: ");
        match model::restore_snapshot(&self.root, &self.board, &snap) {
            Ok(_) => {
                let what = snap.label.trim_start_matches("Redo: ").to_string();
                let text = if redo { format!("Redid “{what}”.") } else { format!("Undid “{what}”. Press Undo (Ctrl+Z) again to redo it.") };
                self.chat.push(ChatItem::Note { text, color: theme::INFO });
                self.toast(if redo { "Redone".to_string() } else { "Undone".to_string() }, theme::ACCENT);
                self.run_tool("Build", "build.py", &[]);
            }
            Err(e) => self.chat.push(ChatItem::Note { text: format!("Undo failed: {e}"), color: theme::ERROR }),
        }
    }

    /// Estimated size of the chat history in tokens (OpenAI-compatible backends; Claude Code manages its own).
    /// Tokens the next request will carry: (count, exact). Exact when the server reported usage for the last
    /// request; otherwise system prompt + tool definitions + history, estimated.
    pub(crate) fn context_tokens(&mut self) -> (usize, bool) {
        if let Some(u) = self.last_usage {
            return (u, true);
        }
        let tools = self.cfg.active_endpoint().and_then(|e| e.tools).unwrap_or(true);
        let fresh = matches!(&self.overhead_cache, Some((b, t, _)) if *b == self.board && *t == tools);
        if !fresh {
            self.overhead_cache = Some((self.board.clone(), tools, oai_agent::overhead_estimate(&self.root, &self.board, tools)));
        }
        let overhead = self.overhead_cache.as_ref().map(|c| c.2).unwrap_or(0);
        (overhead + oai_agent::estimate_tokens(&self.oai_history), false)
    }

    /// The compaction limit in effect: the setting, capped by the model's window.
    pub(crate) fn context_limit(&self) -> usize {
        oai_agent::effective_limit(self.cfg.compact_tokens, self.model_window)
    }

    /// Summarize the older part of the conversation now (the Compact button).
    pub(crate) fn compact_now(&mut self) {
        if self.agent.is_some() || self.cfg.active == "claude-code" || self.oai_history.is_empty() {
            return;
        }
        let Some(ep) = self.cfg.active_endpoint().cloned() else { return };
        self.streamed_msgs.clear();
        self.got_result = false;
        self.stderr_tail.clear();
        self.activity = "Compacting the conversation…".into();
        self.run_started = Some(Instant::now());
        let req = oai_agent::Request {
            tools: ep.tools.unwrap_or(true),
            ep,
            root: self.root.clone(),
            board: self.board.clone(),
            history: self.oai_history.clone(),
            prompt: String::new(),
            compact_tokens: self.cfg.compact_tokens,
            compact_only: true,
            thinking: String::new(),
        };
        self.compact_run = true;
        self.agent = Some(oai_agent::start(req, self.ctx.clone()));
    }

    /// Display name of the active AI backend, e.g. "Claude Code" or "Ollama · qwen3-coder".
    /// What the AI is called in replies and buttons: the connection's name, or its model when the name says
    /// nothing (a number or a couple of letters).
    pub(crate) fn backend_name(&self) -> String {
        match self.cfg.active_endpoint() {
            Some(e) if self.cfg.active != "claude-code" => {
                let named = e.name.chars().filter(|c| c.is_alphabetic()).count() >= 3;
                if named || e.model.is_empty() { e.name.clone() } else { e.model.clone() }
            }
            _ => "Claude".into(),
        }
    }

    /// A different model or connection starts without the conversation: say so when there is one.
    pub(crate) fn forget_model_memory(&mut self) {
        let had = !self.oai_history.is_empty() || self.session.is_some();
        self.oai_history.clear();
        self.last_usage = None;
        self.session = None;
        if had && self.chat.iter().any(|c| matches!(c, ChatItem::User { .. })) {
            self.chat.push(ChatItem::Note {
                text: "New AI connection: it doesn't see the messages above. Press + New for a clean chat.".into(),
                color: theme::INFO,
            });
        }
    }

    fn backend_label(&self) -> String {
        match self.cfg.active_endpoint() {
            Some(e) if self.cfg.active != "claude-code" => {
                if e.model.is_empty() { e.name.clone() } else { format!("{} · {}", e.name, e.model) }
            }
            _ => "Claude Code".into(),
        }
    }

    fn toast(&mut self, text: impl Into<String>, color: Color32) {
        if std::env::var("AIPCB_QUIET").is_ok() {
            return; // test hook: no toasts in screenshots
        }
        self.toasts.push((text.into(), color, Instant::now()));
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    // -------------------------------------------------------------- endpoints

    fn pump_backends(&mut self) {
        if let Some(rx) = &self.discover_rx {
            let mut done = false;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    DiscoverEvent::Found(f) => {
                        self.discovered.retain(|d| d.id != f.id);
                        self.discovered.push(f);
                    }
                    DiscoverEvent::Done => done = true,
                }
            }
            if done {
                self.discover_rx = None;
                // nothing configured yet but a local server is running: offer it
                let n = self.discovered.len();
                if n > 0 && self.cfg.endpoints.is_empty() && self.claude.is_none() {
                    let id = self.discovered[0].id.clone();
                    self.select_endpoint(&id);
                } else if n > 0 {
                    let names: Vec<&str> = self.discovered.iter().filter_map(|d| providers::preset(&d.id).map(|p| p.name)).collect();
                    self.toast(format!("Found {}", names.join(", ")), theme::ACCENT);
                }
            }
        }
        if let Some((id, rx)) = &self.config_rx {
            let id = id.clone();
            let mut finished = false;
            let mut toasts = Vec::new();
            while let Ok(step) = rx.try_recv() {
                let ep = self.cfg.endpoint_mut(&id);
                let name = ep.name.clone();
                let status = match step {
                    ConfigStep::Models(models, model) => {
                        ep.models = models;
                        if !model.is_empty() {
                            ep.model = model.clone();
                        }
                        self.cfg.active = id.clone();
                        self.cfg.save();
                        toasts.push((format!("Connected to {name} · {model}"), theme::ACCENT));
                        (format!("Connected · {} models", self.cfg.endpoint_mut(&id).models.len()), theme::ACCENT)
                    }
                    ConfigStep::Testing(m) => (format!("Testing tool calling with {m}…"), theme::INFO),
                    ConfigStep::Tools(ok, note) => {
                        ep.tools = Some(ok);
                        self.cfg.save();
                        finished = true;
                        (note, if ok { theme::ACCENT } else { theme::WARN })
                    }
                    ConfigStep::Failed(e) => {
                        finished = true;
                        (e, theme::ERROR)
                    }
                };
                self.config_status.insert(id.clone(), status);
            }
            for (t, c) in toasts {
                self.toast(t, c);
            }
            if finished {
                self.config_rx = None;
            }
        }
    }

    /// Select a backend. Endpoints configure themselves: models, default model, tool support.
    fn select_endpoint(&mut self, id: &str) {
        self.conn_sel = id.to_string();
        if id == "claude-code" {
            self.cfg.active = id.into();
            self.cfg.save();
            self.forget_model_memory();
            return;
        }
        if let Some(found) = self.discovered.iter().find(|d| d.id == id).cloned() {
            let ep = self.cfg.endpoint_mut(id);
            ep.base_url = found.base_url;
        }
        let ep = self.cfg.endpoint_mut(id).clone();
        if ep.needs_key() {
            self.config_status.insert(id.into(), (format!("Paste an API key{}", if ep.key_env.is_empty() { String::new() } else { format!(" or set {}", ep.key_env) }), theme::WARN));
            return;
        }
        self.forget_model_memory();
        self.config_status.insert(id.into(), ("Connecting…".into(), theme::INFO));
        self.config_rx = Some((id.to_string(), providers::auto_configure(ep, self.ctx.clone())));
    }

    fn pump_agent(&mut self) {
        let mut save_after = false;
        if let Some((rx, t)) = &self.stopping {
            let mut done = t.elapsed().as_secs() > 10;
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    AgentEvent::History(h) => self.oai_history = h,
                    AgentEvent::Exited(_) => done = true,
                    _ => {}
                }
            }
            if done {
                self.stopping = None;
            }
        }
        let Some(run) = &self.agent else { return };
        let mut events = Vec::new();
        // Disconnected: every sender is gone, so nothing more can arrive (e.g. the agent thread died).
        let lost = loop {
            match run.rx.try_recv() {
                Ok(ev) => events.push(ev),
                Err(std::sync::mpsc::TryRecvError::Empty) => break false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break true,
            }
        };
        let mut exited = false;
        for ev in events {
            match ev {
                AgentEvent::Session(id) => self.session = Some(id),
                AgentEvent::MessageStart(id) => {
                    self.cur_msg = id;
                    self.activity = "Thinking…".into();
                }
                AgentEvent::ThinkingDelta => self.activity = "Thinking…".into(),
                AgentEvent::TextDelta { text, .. } => {
                    self.activity = "Writing…".into();
                    let cur = self.cur_msg.clone();
                    self.streamed_msgs.insert(cur.clone());
                    match self.chat.last_mut() {
                        Some(ChatItem::Assistant { text: t, msg_id }) if *msg_id == cur => t.push_str(&text),
                        _ => self.chat.push(ChatItem::Assistant { text, msg_id: cur }),
                    }
                    self.update_mentions();
                }
                AgentEvent::Text { msg_id, text } => {
                    if !self.streamed_msgs.contains(&msg_id) && !text.trim().is_empty() {
                        if text.contains("Failed to authenticate") || text.contains("Please run /login") {
                            self.auth_problem = true;
                        }
                        self.chat.push(ChatItem::Assistant { text, msg_id });
                        self.update_mentions();
                    }
                }
                AgentEvent::ToolUse { id, name, input } => {
                    let (title, detail) = agent::describe_tool(&name, &input);
                    self.activity = format!("{title} {detail}");
                    let pretty = serde_json::to_string_pretty(&input).unwrap_or_default();
                    self.chat.push(ChatItem::Tool {
                        id,
                        title,
                        detail,
                        input: pretty,
                        output: String::new(),
                        status: Status::Running,
                        by_user: false,
                    });
                }
                AgentEvent::ToolResult { id, output, is_error } => {
                    for c in self.chat.iter_mut().rev() {
                        if let ChatItem::Tool { id: tid, output: o, status, .. } = c {
                            if *tid == id {
                                *o = output;
                                *status = if is_error { Status::Failed } else { Status::Ok };
                                break;
                            }
                        }
                    }
                    self.activity = "Thinking…".into();
                    self.poll_files(true);
                }
                AgentEvent::Done { result, is_error, cost_usd, duration_ms, turns } => {
                    self.got_result = true;
                    exited = true; // the answer is complete: don't wait for the process to close its pipes
                    // a tool whose result never arrived is over now too
                    for c in self.chat.iter_mut() {
                        if let ChatItem::Tool { status, by_user: false, .. } = c {
                            if *status == Status::Running {
                                *status = if is_error { Status::Failed } else { Status::Ok };
                            }
                        }
                    }
                    self.end_snapshot();
                    let shown = self.chat.iter().rev().take(4).any(|c| matches!(c, ChatItem::Assistant { text, .. } if text.contains(result.trim())));
                    if is_error && !self.compact_run && !result.trim().is_empty() && result.trim() != "Stopped" && !shown {
                        self.chat.push(ChatItem::Note { text: result.trim().to_string(), color: theme::ERROR });
                    }
                    if self.compact_run {
                        self.chat.push(ChatItem::Note { text: result, color: if is_error { theme::ERROR } else { theme::INFO } });
                        continue;
                    }
                    if result.contains("Failed to authenticate") || result.contains("/login") {
                        self.auth_problem = true;
                    }
                    if !is_error {
                        let who = self.backend_name();
                        self.toast(format!("{who} finished"), theme::ACCENT);
                        if let Some(r) = self.btn_rects.get("copilot") {
                            self.bursts.push(fx::Burst { pos: r.center(), born: self.ctx.input(|i| i.time), color: theme::ACCENT, big: false });
                        }
                    }
                    save_after = true;
                    let secs = duration_ms as f64 / 1000.0;
                    let cost = if cost_usd > 0.0 { format!(" · ${cost_usd:.3}") } else { String::new() };
                    let (gt, gs, exact) = std::mem::replace(&mut self.run_gen, (0, 0.0, true));
                    let tps = if gt > 0 && gs > 0.0 { format!(" · {}{:.0} tok/s", if exact { "" } else { "~" }, gt as f32 / gs) } else { String::new() };
                    self.chat.push(ChatItem::Note {
                        text: format!("{} · {} · {secs:.1}s{tps}{cost}", if is_error { "Stopped with an error" } else { "Done" }, plural(turns as usize, "turn")),
                        color: if is_error { theme::ERROR } else { theme::TEXT_DIM },
                    });
                }
                AgentEvent::Stderr(l) => {
                    if l.contains("login") || l.contains("authenticate") {
                        self.auth_problem = true;
                    }
                    self.stderr_tail.push(l);
                    if self.stderr_tail.len() > 8 {
                        self.stderr_tail.remove(0);
                    }
                }
                AgentEvent::History(h) => self.oai_history = h,
                AgentEvent::Status(t) => self.activity = t,
                AgentEvent::Usage { prompt, completion } => self.last_usage = Some(prompt + completion),
                AgentEvent::Window(w) => self.model_window = Some(w),
                AgentEvent::Speed { tps, tokens, secs, exact, done } => {
                    self.speed = Some((tps, exact));
                    if done {
                        self.run_gen.0 += tokens;
                        self.run_gen.1 += secs;
                        self.run_gen.2 &= exact;
                    }
                }
                AgentEvent::Note(t) => {
                    if t.starts_with("Conversation") {
                        self.last_usage = None; // compacted: the next request reports the new size
                    }
                    self.chat.push(ChatItem::Note { text: t, color: theme::INFO })
                }
                AgentEvent::Exited(code) => {
                    exited = true;
                    if !self.got_result {
                        let tail = self.stderr_tail.join("\n");
                        self.chat.push(ChatItem::Note {
                            text: format!(
                                "{} exited ({}){}",
                                self.backend_name(),
                                code.map(|c| c.to_string()).unwrap_or("killed".into()),
                                if tail.is_empty() { String::new() } else { format!(":\n{tail}") }
                            ),
                            color: theme::ERROR,
                        });
                    }
                }
            }
        }
        if lost && !exited {
            // the run ended without saying so: never leave the app "working"
            self.chat.push(ChatItem::Note {
                text: format!("{} stopped responding. Ask again, or try another model.", self.backend_name()),
                color: theme::ERROR,
            });
            exited = true;
        }
        if exited {
            if let Some(a) = &self.agent {
                a.finish();
            }
            for c in self.chat.iter_mut() {
                if let ChatItem::Tool { status, by_user: false, .. } = c {
                    if *status == Status::Running {
                        *status = Status::Failed;
                    }
                }
            }
            self.agent = None;
            self.activity.clear();
            self.poll_files(true);
        }
        if exited || save_after {
            self.save_chat();
        }
    }

    /// Stop the AI right away. The UI never waits for the process.
    fn stop_agent(&mut self) {
        let Some(a) = self.agent.take() else { return };
        a.stop();
        self.end_snapshot();
        // the stopped run still sends its conversation so far (OpenAI-compatible backends); keep listening for it
        self.stopping = Some((a.rx, Instant::now()));
        for c in self.chat.iter_mut() {
            if let ChatItem::Tool { status, by_user: false, .. } = c {
                if *status == Status::Running {
                    *status = Status::Failed;
                }
            }
        }
        self.chat.push(ChatItem::Note { text: "Stopped".into(), color: theme::WARN });
        self.activity.clear();
        self.poll_files(true);
    }

    fn update_mentions(&mut self) {
        if let (Some(v), Some(ChatItem::Assistant { text, .. })) = (&self.view, self.chat.last()) {
            for r in mentioned_refs(text, v) {
                self.ai_focus.insert(r);
            }
        }
    }

    /// Save the conversation (after each answer). Chats without a question of the user's are not saved.
    pub(crate) fn save_chat(&mut self) {
        use crate::chats::{SavedChat, SavedItem};
        let Some(title) = self.chat.iter().find_map(|c| if let ChatItem::User { text, .. } = c { Some(text.clone()) } else { None }) else {
            return;
        };
        let id = self.chat_id.get_or_insert_with(crate::chats::new_id).clone();
        let items = self
            .chat
            .iter()
            .map(|c| match c {
                ChatItem::User { text, refs } => SavedItem::User { text: text.clone(), refs: refs.clone() },
                ChatItem::Assistant { text, .. } => SavedItem::Assistant { text: text.clone() },
                ChatItem::Tool { title, detail, output, status, by_user, .. } => {
                    SavedItem::Tool { title: title.clone(), detail: detail.clone(), output: providers::short(output, 20_000), ok: *status != Status::Failed, by_user: *by_user }
                }
                ChatItem::Note { text, color } => SavedItem::Note { text: text.clone(), rgba: color.to_array() },
            })
            .collect();
        let chat = SavedChat {
            id,
            board: self.board.clone(),
            title: providers::short(title.trim(), 90),
            updated: crate::chats::now_secs(),
            backend: self.cfg.active.clone(),
            session: self.session.clone(),
            history: self.oai_history.clone(),
            items,
        };
        if let Err(e) = crate::chats::save(&chat) {
            self.stderr_tail.push(format!("could not save the chat: {e}"));
        }
    }

    /// Reopen a saved conversation: the messages, the Claude session to resume and the model history.
    pub(crate) fn open_chat(&mut self, c: crate::chats::SavedChat) {
        use crate::chats::SavedItem;
        self.chat = c
            .items
            .into_iter()
            .map(|i| match i {
                SavedItem::User { text, refs } => ChatItem::User { text, refs },
                SavedItem::Assistant { text } => ChatItem::Assistant { text, msg_id: String::new() },
                SavedItem::Tool { title, detail, output, ok, by_user } => {
                    ChatItem::Tool { id: String::new(), title, detail, input: String::new(), output, status: if ok { Status::Ok } else { Status::Failed }, by_user }
                }
                SavedItem::Note { text, rgba } => ChatItem::Note { text, color: Color32::from_rgba_premultiplied(rgba[0], rgba[1], rgba[2], rgba[3]) },
            })
            .collect();
        self.session = c.session;
        self.oai_history = c.history;
        self.chat_id = Some(c.id);
        self.last_usage = None;
        self.ai_focus.clear();
        if c.backend != self.cfg.active {
            let who = if c.backend == "claude-code" { "Claude Code".to_string() } else { self.cfg.endpoints.iter().find(|e| e.id == c.backend).map(|e| e.name.clone()).unwrap_or(c.backend.clone()) };
            self.chat.push(ChatItem::Note {
                text: format!("This chat was with {who}. Switch to it to continue with its memory; {} only sees the messages above if you mention them.", self.backend_name()),
                color: theme::INFO,
            });
        }
    }

    /// Start a new conversation (the current one is already saved).
    pub(crate) fn new_chat(&mut self) {
        self.chat.clear();
        self.session = None;
        self.oai_history.clear();
        self.last_usage = None;
        self.ai_focus.clear();
        self.chat_id = None;
        self.change_diffs.clear();
        self.show_diff = None;
    }

    /// Thinking levels the active backend understands ("" = the model's default).
    pub(crate) fn thinking_levels(&self) -> &'static [&'static str] {
        if self.cfg.active == "claude-code" {
            &["", "low", "medium", "high", "xhigh", "max"]
        } else if self.cfg.active_endpoint().is_some_and(|e| e.is_local()) {
            &["", "off", "low", "medium", "high"]
        } else {
            &["", "low", "medium", "high"]
        }
    }

    /// The thinking level chosen for the active backend ("" = default).
    pub(crate) fn thinking(&self) -> String {
        let l = self.cfg.thinking.get(&self.cfg.active).cloned().unwrap_or_default();
        if self.thinking_levels().contains(&l.as_str()) { l } else { String::new() }
    }

    /// Move/rotate/flip parts through tools/edit.py (saves the board and PLACEMENT; the view reloads by itself).
    pub(crate) fn run_edit(&mut self, title: &str, ops_json: &str) {
        self.run_tool(title, "edit.py", &["--json", ops_json]);
    }

    /// Open the board in KiCad 10 by program path (file associations are unreliable).
    pub(crate) fn open_in_kicad(&mut self, pro: &std::path::Path) {
        if let Err(e) = crate::launch::open_kicad(&self.kicad_cli, pro) {
            self.toast(e, theme::WARN);
        }
    }

    /// Open the circuit file in a text editor, at a line when possible.
    pub(crate) fn open_in_editor(&mut self, line: Option<usize>) {
        match crate::launch::open_editor(&self.cfg.editor, &self.files.circuit, line) {
            Ok(name) => self.toast(format!("Opened in {name}"), theme::INFO),
            Err(e) => self.toast(e, theme::ERROR),
        }
    }

    // -------------------------------------------------------------- selection helpers

    pub(crate) fn select_only(&mut self, r: &str) {
        self.selection.clear();
        self.selection.insert(r.to_string());
        self.fold_inspect = true;
    }

    fn zoom_to_ref(&mut self, r: &str, rect: egui::Rect) {
        if let Some(f) = self.view.as_ref().and_then(|v| v.footprints.iter().find(|f| f.reference == r)) {
            let b = f.bbox;
            let pad = 6.0;
            self.cam.fit(rect, [b[0] - pad, b[1] - pad, b[2] + pad, b[3] + pad], 40.0);
        }
    }
}

// ------------------------------------------------------------------ helpers

fn mentioned_refs(text: &str, v: &View) -> Vec<String> {
    let mut out = Vec::new();
    for tok in text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if !tok.is_empty() && v.footprints.iter().any(|f| f.reference == tok) && !out.iter().any(|o| o == tok) {
            out.push(tok.to_string());
        }
    }
    out
}

fn spinner_char(t: f64) -> &'static str {
    const F: [&str; 4] = ["◐", "◓", "◑", "◒"];
    F[((t * 8.0) as usize) % F.len()]
}

/// Minimal markdown: headings, bullets, code fences, **bold**, `code`.
fn markdown(ui: &mut egui::Ui, text: &str) {
    let mut in_code = false;
    let mut code = String::new();
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            if in_code {
                egui::Frame::new()
                    .fill(Color32::from_rgb(20, 20, 22))
                    .corner_radius(CornerRadius::same(theme::R_SM))
                    .inner_margin(Margin::same(8))
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(code.trim_end()).monospace().color(theme::TEXT)).wrap());
                    });
                code.clear();
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            code.push_str(line);
            code.push('\n');
            continue;
        }
        let t = line.trim_end();
        if t.trim().is_empty() {
            ui.add_space(2.0);
            continue;
        }
        let stripped = t.trim_start();
        if let Some(h) = stripped.strip_prefix("### ").or(stripped.strip_prefix("## ")).or(stripped.strip_prefix("# ")) {
            ui.add_space(2.0);
            ui.label(RichText::new(h).strong().size(14.5));
            continue;
        }
        let indent = (t.len() - stripped.len()) as f32 * 4.0;
        let bullet = ["- ", "* ", "• "].iter().find_map(|b| stripped.strip_prefix(b));
        let numbered = stripped
            .split_once(". ")
            .filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        let (marker, body) = if let Some(b) = bullet {
            (Some("•".to_string()), b)
        } else if let Some((n, rest)) = numbered {
            (Some(format!("{n}.")), rest)
        } else {
            (None, stripped)
        };
        match marker {
            // a fixed marker column, so wrapped lines start under the text, not under the bullet
            Some(m) => {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(indent);
                    let w = if m == "•" { 14.0 } else { 22.0 };
                    ui.allocate_ui_with_layout(egui::vec2(w, 18.0), Layout::left_to_right(Align::Min), |ui| {
                        ui.set_min_width(w);
                        ui.label(RichText::new(m).color(theme::ACCENT).size(theme::size::BODY));
                    });
                    ui.vertical(|ui| inline(ui, body));
                });
            }
            None => {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.add_space(indent);
                    inline(ui, body);
                });
            }
        }
    }
}

/// Text without bold or code: `*word*` becomes italic (a lone `*`, as in "2 * 3" or "R*", stays as it is).
fn plain(job: &mut egui::text::LayoutJob, s: &str, body: &egui::TextFormat) {
    let italic = egui::TextFormat { italics: true, ..body.clone() };
    let mut rest = s;
    while let Some(i) = rest.find('*') {
        let after = &rest[i + 1..];
        let open = after.chars().next().is_some_and(|c| !c.is_whitespace() && c != '*') && rest[..i].chars().last().is_none_or(|c| !c.is_alphanumeric());
        let close = after.find('*').filter(|&e| e > 0 && !after[..e].ends_with(char::is_whitespace) && after[e + 1..].chars().next().is_none_or(|c| !c.is_alphanumeric()));
        match (open, close) {
            (true, Some(e)) => {
                job.append(&rest[..i], 0.0, body.clone());
                job.append(&after[..e], 0.0, italic.clone());
                rest = &after[e + 1..];
            }
            _ => {
                job.append(&rest[..=i], 0.0, body.clone());
                rest = after;
            }
        }
    }
    job.append(rest, 0.0, body.clone());
}

fn inline(ui: &mut egui::Ui, s: &str) {
    let mut job = egui::text::LayoutJob::default();
    let body = egui::TextFormat { font_id: egui::FontId::proportional(theme::size::BODY), color: theme::TEXT, ..Default::default() };
    let bold = egui::TextFormat { color: Color32::WHITE, ..body.clone() };
    let code = egui::TextFormat {
        font_id: egui::FontId::monospace(12.5),
        color: theme::ACCENT,
        background: Color32::from_rgb(40, 40, 44),
        ..Default::default()
    };
    let mut rest = s;
    while !rest.is_empty() {
        let b = rest.find("**");
        let c = rest.find('`');
        match (b, c) {
            (Some(bi), ci) if ci.is_none_or(|ci| bi < ci) => {
                plain(&mut job, &rest[..bi], &body);
                let after = &rest[bi + 2..];
                if let Some(end) = after.find("**") {
                    job.append(&after[..end], 0.0, bold.clone());
                    rest = &after[end + 2..];
                } else {
                    job.append(after, 0.0, body.clone());
                    rest = "";
                }
            }
            (_, Some(ci)) => {
                plain(&mut job, &rest[..ci], &body);
                let after = &rest[ci + 1..];
                if let Some(end) = after.find('`') {
                    job.append(&after[..end], 0.0, code.clone());
                    rest = &after[end + 1..];
                } else {
                    job.append(after, 0.0, body.clone());
                    rest = "";
                }
            }
            _ => {
                plain(&mut job, rest, &body);
                rest = "";
            }
        }
    }
    job.wrap.max_width = ui.available_width();
    ui.label(job);
}

fn chip(ui: &mut egui::Ui, text: impl Into<String>, color: Color32) -> egui::Response {
    let text = text.into();
    let b = egui::Button::new(RichText::new(text).size(theme::size::SMALL).color(color))
        .fill(with_alpha(color, 26))
        .stroke(Stroke::new(1.0, with_alpha(color, 70)))
        .corner_radius(CornerRadius::same(255));
    ui.add(b)
}

fn tool_icon(title: &str) -> &'static str {
    match title {
        t if t.starts_with("Edit") || t.starts_with("Writ") => "\u{E70F}",
        t if t.starts_with("Read") || t.starts_with("Find") || t.starts_with("Search") || t.starts_with("List") => "\u{E721}",
        t if t.starts_with("Web") || t.starts_with("Fetch") => "\u{E774}",
        t if t.starts_with("Build") => "\u{E768}",
        t if t.starts_with("Autorout") || t.starts_with("Route") => "\u{E8F0}",
        t if t.contains("check") || t.starts_with("Check") => "\u{E9D5}",
        t if t.starts_with("Render") => "\u{E722}",
        t if t.contains("fab") || t.starts_with("Export") => "\u{E896}",
        _ => "›",
    }
}

// ------------------------------------------------------------------ UI

impl eframe::App for Studio {
    /// Closing: stop the AI, the simulation and the read-only jobs (board-writing jobs finish on their own) and
    /// remember the window size.
    fn on_exit(&mut self) {
        if let Some(a) = self.agent.take() {
            a.stop();
        }
        self.sim_stop();
        jobs::stop_on_exit();
        let test_run = ["AIPCB_HIDDEN", "AIPCB_SIZE", "AIPCB_SCREENSHOT"].iter().any(|k| std::env::var_os(k).is_some());
        if let (Some(w), false) = (self.win, test_run) {
            // reload first: another Studio window may have saved settings since this one started
            let mut cfg = Config::load();
            cfg.window = Some(w);
            cfg.save();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let (inner, maximized) = ui.ctx().input(|i| (i.viewport().inner_rect, i.viewport().maximized.unwrap_or(false)));
        let normal = if maximized { self.win.map(|w| w.size) } else { inner.map(|r| [r.width(), r.height()]) };
        if let Some(size) = normal.filter(|s| s[0] >= 200.0 && s[1] >= 200.0) {
            self.win = Some(crate::providers::WindowState { size, maximized });
        }
        self.pump_agent();
        self.pump_jobs();
        self.lab_pump();
        self.pump_backends();
        self.poll_files(false);
        self.pump_tools();
        if self.home.is_none() {
            self.ensure_glb();
        }
        self.watch_new_boards();
        if self.pending_ask.is_some() && self.config_rx.is_none() && self.discover_rx.is_none() {
            let q = self.pending_ask.take().unwrap();
            self.send(q);
        }
        if let (Some(s), Some(t)) = (self.stop_after, self.run_started) {
            if self.agent.is_some() && t.elapsed().as_secs_f32() >= s {
                self.stop_agent();
            }
        }
        let time = ui.input(|i| i.time);
        let key: String = self.selection.iter().cloned().collect::<Vec<_>>().join(",");
        if key != self.sel_key {
            self.sel_key = key;
            self.sel_since = time;
        }
        // things that move by themselves: the Home backdrop, the Copilot welcome, current flow on the board
        let lively = matches!(self.home, Some(home::Page::Home))
            || (self.home.is_none() && (self.chat.is_empty() || !self.selection.is_empty() || self.hl_net.is_some()))
            || !self.bursts.is_empty();
        if lively {
            fx::tick(ui.ctx());
        }
        let busy = self.agent.is_some() || !self.jobs.is_empty() || self.discover_rx.is_some() || self.config_rx.is_some();
        if busy || !self.ai_focus.is_empty() || self.focus_marker.is_some() || !self.toasts.is_empty() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(600));
        }
        let (esc, palette_key) = ui.input(|i| (i.key_pressed(egui::Key::Escape), (i.modifiers.command || i.modifiers.ctrl) && (i.key_pressed(egui::Key::K) || i.key_pressed(egui::Key::P))));
        let typing = ui.ctx().egui_wants_keyboard_input();
        let undo_key = ui.input(|i| (i.modifiers.command || i.modifiers.ctrl) && (i.key_pressed(egui::Key::Z) || i.key_pressed(egui::Key::Y)));
        if undo_key && !typing && self.home.is_none() && !self.palette_open {
            self.undo_ai(); // pressed again it redoes
        }
        if palette_key {
            self.palette_open = !self.palette_open;
            self.palette_query.clear();
            self.palette_idx = 0;
        }
        let tab_key = ui.input(|i| {
            if !(i.modifiers.command || i.modifiers.ctrl) {
                return None;
            }
            [(egui::Key::Num1, Tab::Schematic), (egui::Key::Num2, Tab::Code), (egui::Key::Num3, Tab::Pcb), (egui::Key::Num4, Tab::Render), (egui::Key::Num5, Tab::Lab)]
                .into_iter()
                .find(|(k, _)| i.key_pressed(*k))
                .map(|(_, t)| t)
        });
        if let Some(t) = tab_key.filter(|_| self.home.is_none()) {
            self.tab = t;
        }
        if esc && !self.palette_open && !self.show_connections && !self.show_history && self.home.is_none() && self.new_project.is_none() {
            self.selection.clear();
            self.hl_net = None;
            self.focus_marker = None;
        }

        if self.home.is_some() {
            self.home_screen(ui, time);
        } else {
            self.top_bar(ui, time);
            self.chat_panel(ui, time);
            if self.tab != Tab::Lab {
                self.right_panel(ui);
            }
            let rs = frame.wgpu_render_state().cloned();
            self.center(ui, time, rs.as_ref());
        }
        self.new_project_window(ui.ctx());
        self.project_dialog_window(ui.ctx());
        self.history_window(ui.ctx());
        self.diff_window(ui.ctx());
        self.connections_window(ui.ctx(), time);
        self.palette(ui.ctx());
        self.draw_toasts(ui.ctx());
        fx::draw_bursts(ui.ctx(), &mut self.bursts, time);

        self.frame_no += 1;
        if self.frame_no == 10 && std::env::var_os("AIPCB_PANIC").is_some() {
            panic!("AIPCB_PANIC test hook");
        }
        if let Some(path) = self.screenshot.clone() {
            if self.shot_done.load(std::sync::atomic::Ordering::SeqCst) {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            } else if self.frame_no >= 40 && !self.shot_requested && self.tools_rx.is_none() && self.jobs.is_empty() && self.lab_idle() && self.agent.is_none() && self.config_rx.is_none() && self.discover_rx.is_none() && self.pending_ask.is_none() && !self.viewer.is_loading() {
                // wait until any startup job / agent run has finished, then let the UI settle
                if self.settle_until.is_none() {
                    self.settle_until = Some(Instant::now() + std::time::Duration::from_millis(700));
                    if std::env::var("AIPCB_FX").is_ok() {
                        // test hook: catch the effects mid-flight in the screenshot
                        let screen = ui.ctx().content_rect();
                        self.bursts.push(fx::Burst { pos: egui::pos2(screen.center().x, screen.top() + 60.0), born: time - 0.25, color: theme::ACCENT, big: true });
                        if let Some(r) = self.btn_rects.get("Build") {
                            self.bursts.push(fx::Burst { pos: r.center(), born: time - 0.1, color: theme::ACCENT, big: false });
                        }
                    }
                }
            }
            if !self.shot_requested && self.settle_until.is_some_and(|t| Instant::now() >= t) {
                self.shot_requested = true;
                let done = self.shot_done.clone();
                let ctx = ui.ctx().clone();
                ui.ctx().request_screenshot(move |img| {
                    let [w, h] = img.resolution();
                    let bytes: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
                    let _ = image::save_buffer(&path, &bytes, w as u32, h as u32, image::ColorType::Rgba8);
                    done.store(true, std::sync::atomic::Ordering::SeqCst);
                    ctx.request_repaint();
                });
            }
            ui.ctx().request_repaint();
        }
    }
}


#[path = "ui.rs"]
mod ui;
#[path = "dialogs.rs"]
mod dialogs;
#[path = "home.rs"]
mod home;
#[path = "lab.rs"]
mod lab;
#[path = "labsim.rs"]
mod labsim;

#[cfg(test)]
mod md_tests {
    fn parts(s: &str) -> Vec<(String, bool)> {
        let mut job = egui::text::LayoutJob::default();
        super::plain(&mut job, s, &egui::TextFormat::default());
        job.sections.iter().filter(|x| !x.byte_range.is_empty()).map(|x| (job.text[x.byte_range.start.0..x.byte_range.end.0].to_string(), x.format.italics)).collect()
    }
    #[test]
    fn italics() {
        assert_eq!(parts("the 555 *sinks* the LED"), [("the 555 ".into(), false), ("sinks".into(), true), (" the LED".into(), false)]);
        assert!(parts("2 * 3 * 4").iter().all(|p| !p.1));
        assert!(parts("R* and C*").iter().all(|p| !p.1));
    }
}
