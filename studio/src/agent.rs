//! Runs Claude Code headless (`claude -p --output-format stream-json`) in the project folder and turns
//! its event stream into UI events, so the user can watch every tool call as it happens.

use serde_json::Value;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub enum AgentEvent {
    Session(String),
    /// Start of a new assistant message (streamed).
    MessageStart(String),
    TextDelta { text: String },
    /// Full text block of a message that was not streamed.
    Text { msg_id: String, text: String },
    ThinkingDelta,
    ToolUse { id: String, name: String, input: Value },
    ToolResult { id: String, output: String, is_error: bool },
    Done { result: String, is_error: bool, cost_usd: f64, duration_ms: u64, turns: u64 },
    Stderr(String),
    /// Conversation so far (OpenAI-compatible backends keep history in the app).
    History(Vec<Value>),
    /// Real token counts of the last request, from the server (prompt includes system prompt, tools and history).
    Usage { prompt: usize, completion: usize },
    /// The model's context window in tokens, when the server says.
    Window(usize),
    /// Generation speed: tokens per second while writing (live estimate) or for a finished reply (`exact` when the
    /// server or CLI reported the token count).
    Speed { tps: f32, tokens: usize, secs: f32, exact: bool, done: bool },
    /// Shown in the activity line while running (e.g. "Compacting the conversation…").
    Status(String),
    /// A note for the chat (e.g. "Conversation compacted: 31k -> 7k tokens").
    Note(String),
    Exited(Option<i32>),
}

pub struct AgentRun {
    pub rx: Receiver<AgentEvent>,
    pub child: Arc<Mutex<Option<Child>>>,
    pub cancel: Arc<std::sync::atomic::AtomicBool>,
}

impl AgentRun {
    /// Stop now: cancel the loop and kill the process with everything it started.
    pub fn stop(&self) {
        self.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(c) = self.child.lock().unwrap().as_mut() {
            kill_tree(c);
        }
    }

    /// The answer is complete. Give the process a moment to exit on its own, then make sure it is gone,
    /// so a lingering CLI (or a helper holding its output pipe) can never keep the app "working".
    pub fn finish(&self) {
        let child = self.child.clone();
        std::thread::spawn(move || {
            for _ in 0..30 {
                let done = child.lock().unwrap().as_mut().is_none_or(|c| c.try_wait().ok().flatten().is_some());
                if done {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            if let Some(c) = child.lock().unwrap().as_mut() {
                kill_tree(c);
            }
        });
    }
}

/// Kill a process and all its children. `claude.cmd` runs as cmd.exe -> node.exe, and killing only
/// cmd.exe leaves node running with our pipes open.
pub fn kill_tree(c: &mut Child) {
    #[cfg(windows)]
    {
        let mut k = Command::new("taskkill");
        k.args(["/PID", &c.id().to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
        no_window(&mut k);
        let _ = k.status();
    }
    let _ = c.kill();
}

pub const SYSTEM_PROMPT: &str = "You are the AI engineer inside aipcb Studio, a desktop app. The user watches your \
tool calls live, and the board view refreshes automatically whenever boards/ or build/ files change. Follow CLAUDE.md. \
Use the project's pipeline (uv run tools/build.py, autoroute.py, check.py, render.py). After changing a circuit file, \
run build (add --place if you changed PLACEMENT), then check. Always refer to parts by reference designator \
(U1, C2, J1) so the app can link them, and to nets by name (+3V3, GND). Keep answers concise and concrete: short \
paragraphs or bullets. When the user only asks to explain or review, do not modify files. Each user message starts \
with an [aipcb context] block describing the board and the user's current selection in the app. \
To start a NEW board (when the user asks for a new or separate design), pick a short lowercase name (a-z, 0-9, _; \
not an existing board), write circuits/<name>.py as a SKiDL circuit with BOARD and PLACEMENT like the other \
circuits, then run uv run tools/build.py <name> --place. The app opens the new board by itself once it is built. \
A board you were asked to design from a description starts as an empty circuit file: fill it in. You can do much more than wire parts: PARTS: find symbols, footprints and pinouts with uv run tools/parts.py search|symbols|footprints|pins <words or Lib:Symbol>, and JLCPCB stock with parts.py lcsc <words> (prefer basic parts). parts.py import C12345 brings an LCSC part's symbol, footprint and 3D model into libs/. Search the web whenever you need a datasheet, pinout, LCSC number, reference circuit or package drawing; check pinouts against the datasheet. CUSTOM FOOTPRINTS: write libs/footprints/<Lib>.pretty/<Name>.kicad_mod (KiCad s-expression, start from a similar stock footprint), use footprint=\"<Lib>:<Name>\", then run uv run tools/footprint.py check <Lib>:<Name>. Pad numbers must match the symbol's pin numbers. Custom symbols go in libs/symbols/<Lib>.kicad_sym. BOARD SHAPE: BOARD = {\"width\", \"height\", \"corner_radius\", \"shape\": \"rect\"|\"circle\" (\"diameter\")|\"polygon\" (\"points\"), \"holes\": [{\"at\": [x, y], \"d\": 3.2}], \"cutouts\": [...], \"thickness\"} in mm. SILKSCREEN = [{\"text\": \"MyBoard v1.0\", \"at\": [x, y], \"size\": 1.2, \"side\": \"bottom\"}, {\"rect\": [x1, y1, x2, y2]}, {\"line\": [[x, y], [x, y]]}, {\"circle\": [x, y, r], \"fill\": True}, {\"poly\": [[x, y], ...], \"fill\": True}] draws titles, logos, version and connector pin labels; LABELS = {\"size\": 0.8, \"hide\": [\"C*\"]} sets reference designator text. ROUTING: RULES = {\"track\": 0.2, \"clearance\": 0.15} sets the default net class (fine enough for 0.4 mm QFN \
pitch); NETCLASSES = {\"Power\": {\"nets\": [\"VBUS\", \"V+\"], \"track\": 1.0, \"clearance\": 0.25}} gives power \
nets wide tracks the autorouter follows; POURS = [{\"net\": \"GND\", \"layers\": [\"top\", \"bottom\"], \"stitch\": 5}, \
{\"net\": \"V+\", \"layer\": \"top\", \"area\": [x1, y1, x2, y2], \"priority\": 1}] makes copper pours for any net \
(stitch adds GND vias after routing). Size high-current paths with NETCLASSES or POURS instead of scripting tracks, \
then autoroute (--clean to start over). BOARD holes are drilled mounting holes (MH1..). \
The full keys are in the docstring of tools/build.py. The user can undo your last change with one button, but \
still change only what was asked. \
EDITING THE BOARD: never write Python/pcbnew scripts or edit the .kicad_pcb text to inspect or change the board. Use \
uv run tools/edit.py <board> info [REF..] (positions, sizes, pad nets), move REF X Y [ROT] [top|bottom], nudge REF DX DY, \
rotate REF DEG, flip REF, lock/unlock REF, align x|y REF.., distribute x|y REF.., unroute NET|REF, or --json '[ops]' \
for several at once. It saves the board and keeps PLACEMENT in the circuit file in step. Moving a part removes its \
tracks, so run autoroute afterwards, then check. Parts, values, footprints and connections still change in \
circuits/<board>.py (then build). \
SCHEMATIC: group the schematic into readable blocks with SCHEMATIC = {\"groups\": {\"USB-C\": \"J1 R1 R2\", \
\"Servo outputs\": \"J1? R2?\"}, \"columns\": [[\"USB-C\"], [\"MCU\"]]} in the circuit file (refs or globs; \
the rest is grouped automatically). Name blocks by function when you design a board. \
FAB: fab.py leaves parts without an LCSC number (or dnp=True) out of the BOM and CPL: say which ones the user must \
solder. Silkscreen and label text must be at least 0.8 mm. If JLCPCB's placement preview shows a part turned, add \
ROTATIONS = {\"U3\": 180, \"SOT-23*\": 180} (degrees added in the CPL, by ref or footprint glob). check.py --strict \
also refuses unconnected pins from the ERC: connect them or tie them to NC. \
POWER: check.py also solves the current in the copper (tools/power.py: tracks, pours and vias as one resistor \
network per rail) and prints each rail's current, the voltage drop its loads see, copper that runs hot (IPC-2221) \
and what linear regulators burn; build/<board>/power.json has the details and uv run tools/power.py <board> the full \
report. Give real currents in the circuit file with CURRENTS = {\"+3V3\": {\"source\": \"U3\", \"loads\": {\"U1\": 0.05}}, \
\"V+\": {\"source\": \"Q1\", \"loads\": {\"J1?\": 1.5}}} (amps, globs allowed; \"copper\": 70 for 2 oz); without it \
they are estimated. Fix power findings with wider tracks (NETCLASSES), pours, more vias or shorter paths, then \
check again and compare the drops before and after. \
PARTS LAB: check.py also checks every part tools/partlab.py knows (RP2040, ESP32, ATmega, STM32, displays, LEDs, \
WS2812, LDOs, sensors, USB-C, crystals...) against its datasheet: supply range, decoupling, pins that must be tied, \
pull-ups, LED current, I2C rise time, crystal load capacitance, USB-C CC resistors, regulator heat, most of it \
simulated with ngspice; build/<board>/partlab.json has the details and uv run tools/partlab.py board <board> prints \
them. uv run tools/partlab.py list shows the catalog; uv run tools/partlab.py run <part> [--bench <type> --set k=v] \
tests one part on its own (e.g. --bench led --set vs=5 --set r=150). When you add a catalog part, use its symbol, \
footprint and LCSC number from the catalog and fix what the part checks report.

FIRMWARE AND SIMULATION: the Lab tab's Simulate mode runs the board. With an RP2040/RP2350, ESP32 or STM32 the \
program is MicroPython in firmware/<board>/main.py (libraries in firmware/lib/, e.g. ssd1306.py); it runs on a \
simulated chip whose pins drive the board's real LEDs, buttons, servo headers, WS2812 chains, I2C OLEDs and sensors, \
and the same file runs on the real board. Before writing it run uv run tools/firmware.py <board> pins (what each GPIO \
drives); after writing it run uv run tools/firmware.py <board> check --seconds 5 (add --press SW1@1.5 to press a button \
at 1.5 s) and fix every error it reports. \
Parts the board lacks can be plugged in for the simulation with comment lines such as # sim: J4 = oled, \
# sim: GPIO6 = neopixel 8, # sim: J3.2 = led green, # sim: IO5 = button. Never add a loop without a sleep. \
Boards without such a chip (555 blinkers, logic counters, transistors) are simulated as a circuit: \
uv run tools/circuitsim.py <board> --seconds 6 [--press SW1] reports how each LED blinks and its current; to change \
what such a board does, change the circuit and simulate again.

COMMANDS: run each pipeline command on its own, exactly as uv run tools/<script>.py ... (PYTHONIOENCODING is already \
set): no environment-variable prefix, no ; && or | chaining, no cd. Anything else waits for a permission prompt that \
nobody answers here. Read files with the Read tool instead of cat or Get-Content.";

/// Locate a Claude Code executable that can run headless with the user's own login.
pub fn find_claude() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("CLAUDE_BIN") {
        let p = PathBuf::from(p);
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            for name in ["claude.exe", "claude.cmd", "claude"] {
                let c = dir.join(name);
                if c.is_file() {
                    return Some(c);
                }
            }
        }
    }
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    for c in [
        format!("{home}\\.local\\bin\\claude.exe"),
        format!("{home}\\AppData\\Roaming\\npm\\claude.cmd"),
    ] {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn no_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
}

pub fn start(
    claude: &Path,
    root: &Path,
    prompt: &str,
    resume: Option<&str>,
    effort: Option<&str>,
    ctx: egui::Context,
) -> std::io::Result<AgentRun> {
    let mut cmd = if claude.extension().is_some_and(|e| e == "cmd") {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(claude);
        c
    } else {
        Command::new(claude)
    };
    cmd.current_dir(root)
        // The prompt goes in on stdin: multi-line text can't pass through a .cmd shim's argv,
        // and stdin has no command-line length limit.
        .arg("-p")
        .args(["--output-format", "stream-json", "--verbose", "--include-partial-messages"])
        .args(["--permission-mode", "acceptEdits"])
        .args(["--allowedTools", "Bash(uv run tools/*)", "PowerShell(uv run tools/*)", "Read", "Edit", "Write", "Glob", "Grep", "WebSearch", "WebFetch"])
        .args(["--append-system-prompt", SYSTEM_PROMPT]);
    if let Some(id) = resume {
        cmd.args(["--resume", id]);
    }
    if let Some(e) = effort.filter(|e| !e.is_empty()) {
        cmd.args(["--effort", e]); // low, medium, high, xhigh, max
    }
    cmd.env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    no_window(&mut cmd);

    let mut child = cmd.spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let prompt = prompt.to_string();
        // write on a thread so a slow reader can never block the UI; dropping stdin sends EOF
        std::thread::spawn(move || {
            let _ = stdin.write_all(prompt.as_bytes());
        });
    }
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let child = Arc::new(Mutex::new(Some(child)));
    let (tx, rx) = channel();

    {
        let tx = tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if !line.trim().is_empty() {
                    let _ = tx.send(AgentEvent::Stderr(line));
                    ctx.request_repaint();
                }
            }
        });
    }
    {
        let tx = tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    parse(&v, &tx);
                    ctx.request_repaint();
                }
            }
        });
    }
    {
        // Watch the process itself, not the pipe: a child process can keep the pipe open after claude exits.
        // Poll without holding the lock, so stop() is never blocked.
        let child = child.clone();
        std::thread::spawn(move || {
            let code = loop {
                let st = child.lock().unwrap().as_mut().map(|c| c.try_wait());
                match st {
                    Some(Ok(Some(s))) => break s.code(),
                    Some(Ok(None)) => {}
                    _ => break None,
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            };
            // let the reader drain the last lines
            std::thread::sleep(std::time::Duration::from_millis(300));
            let _ = tx.send(AgentEvent::Exited(code));
            ctx.request_repaint();
        });
    }
    Ok(AgentRun { rx, child, cancel: Default::default() })
}

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or_default().to_string()
}

fn parse(v: &Value, tx: &Sender<AgentEvent>) {
    match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
        "system" if s(v, "subtype") == "init" => {
            let _ = tx.send(AgentEvent::Session(s(v, "session_id")));
        }
        "stream_event" => {
            let ev = &v["event"];
            match ev.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                "message_start" => {
                    let _ = tx.send(AgentEvent::MessageStart(s(&ev["message"], "id")));
                }
                "content_block_delta" => {
                    let d = &ev["delta"];
                    match d.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                        "text_delta" => {
                            let _ = tx.send(AgentEvent::TextDelta { text: s(d, "text") });
                        }
                        "thinking_delta" => {
                            let _ = tx.send(AgentEvent::ThinkingDelta);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        "assistant" => {
            let msg = &v["message"];
            let msg_id = s(msg, "id");
            if let Some(content) = msg.get("content").and_then(|c| c.as_array()) {
                for c in content {
                    match c.get("type").and_then(|t| t.as_str()).unwrap_or("") {
                        "tool_use" => {
                            let _ = tx.send(AgentEvent::ToolUse {
                                id: s(c, "id"),
                                name: s(c, "name"),
                                input: c.get("input").cloned().unwrap_or(Value::Null),
                            });
                        }
                        "text" => {
                            let _ = tx.send(AgentEvent::Text { msg_id: msg_id.clone(), text: s(c, "text") });
                        }
                        _ => {}
                    }
                }
            }
        }
        "user" => {
            if let Some(content) = v["message"].get("content").and_then(|c| c.as_array()) {
                for c in content {
                    if c.get("type").and_then(|t| t.as_str()) == Some("tool_result") {
                        let output = match c.get("content") {
                            Some(Value::String(t)) => t.clone(),
                            Some(Value::Array(parts)) => parts
                                .iter()
                                .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                                .collect::<Vec<_>>()
                                .join("\n"),
                            _ => String::new(),
                        };
                        let _ = tx.send(AgentEvent::ToolResult {
                            id: s(c, "tool_use_id"),
                            output,
                            is_error: c.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false),
                        });
                    }
                }
            }
        }
        "result" => {
            // output tokens over the time spent in the API: Claude's speed for this request
            let toks = v["usage"]["output_tokens"].as_u64().unwrap_or(0) as usize;
            let api_s = v.get("duration_api_ms").and_then(|c| c.as_u64()).unwrap_or(0) as f32 / 1000.0;
            if toks > 0 && api_s > 0.2 {
                let _ = tx.send(AgentEvent::Speed { tps: toks as f32 / api_s, tokens: toks, secs: api_s, exact: true, done: true });
            }
            let _ = tx.send(AgentEvent::Done {
                result: s(v, "result"),
                is_error: v.get("is_error").and_then(|e| e.as_bool()).unwrap_or(false),
                cost_usd: v.get("total_cost_usd").and_then(|c| c.as_f64()).unwrap_or(0.0),
                duration_ms: v.get("duration_ms").and_then(|c| c.as_u64()).unwrap_or(0),
                turns: v.get("num_turns").and_then(|c| c.as_u64()).unwrap_or(0),
            });
        }
        _ => {}
    }
}

/// One-line, human-readable summary of a tool call.
pub fn describe_tool(name: &str, input: &Value) -> (String, String) {
    let g = |k: &str| input.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let short_path = |p: String| {
        let p = p.replace('\\', "/");
        match p.find("aipcb/") {
            Some(i) => p[i + 6..].to_string(),
            None => p,
        }
    };
    match name {
        "Bash" | "PowerShell" => {
            let cmd = g("command");
            let title = if cmd.contains("tools/build.py") {
                "Building board"
            } else if cmd.contains("tools/autoroute.py") {
                "Autorouting"
            } else if cmd.contains("tools/check.py") {
                "Running design-rule check"
            } else if cmd.contains("tools/render.py") {
                "Rendering"
            } else if cmd.contains("tools/fab.py") {
                "Exporting fab files"
            } else if cmd.contains("tools/parts.py lcsc") {
                "Looking up LCSC parts"
            } else if cmd.contains("tools/parts.py import") {
                "Importing LCSC part"
            } else if cmd.contains("tools/parts.py") {
                "Finding parts"
            } else if cmd.contains("tools/footprint.py") {
                "Checking footprint"
            } else if cmd.contains("tools/edit.py") && cmd.contains(" info") {
                "Reading the board"
            } else if cmd.contains("tools/edit.py") {
                "Editing the board"
            } else {
                "Running command"
            };
            (title.into(), cmd)
        }
        "Edit" | "MultiEdit" => ("Editing".into(), short_path(g("file_path"))),
        "Write" => ("Writing".into(), short_path(g("file_path"))),
        "Read" => ("Reading".into(), short_path(g("file_path"))),
        "Glob" => ("Finding files".into(), g("pattern")),
        "Grep" => ("Searching".into(), g("pattern")),
        "WebSearch" => ("Searching the web".into(), g("query")),
        "WebFetch" => ("Fetching page".into(), g("url")),
        "TodoWrite" => ("Updating plan".into(), String::new()),
        "BoardInfo" => ("Reading board data".into(), g("board")),
        other => (other.to_string(), String::new()),
    }
}
