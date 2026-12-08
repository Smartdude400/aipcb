//! Agent loop for any OpenAI-compatible chat endpoint: streams the reply (SSE), runs the model's
//! function calls against the project (read/edit files, run the pipeline) and reports everything as
//! the same AgentEvents the Claude Code backend produces, so the UI shows identical live tool cards.

use crate::agent::{AgentEvent, AgentRun};
use crate::providers::{self, Endpoint};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAX_TURNS: usize = 40;

pub fn system_prompt(root: &Path, board: &str, tools: bool) -> String {
    let rules = std::fs::read_to_string(root.join("CLAUDE.md")).unwrap_or_default();
    // the Studio-internal section is irrelevant to the model and costs context
    let rules = match rules.find("## aipcb Studio") {
        Some(i) => {
            let rest = &rules[i..];
            let end = rest[3..].find("\n## ").map(|j| i + 3 + j).unwrap_or(rules.len());
            format!("{}{}", &rules[..i], &rules[end..])
        }
        None => rules,
    };
    let how = if tools {
        "You act through the provided tools. To change the design: read circuits/<board>.py, edit it with edit_file \
         (exact text replacement), then run_pipeline build (args \"--place\" if you changed PLACEMENT), then run_pipeline \
         check. Use autoroute when routing is needed. Never invent tool results; call the tool. When the user only asks \
         to explain or review, do not modify files. For a new board, write_file circuits/<name>.py, then run_pipeline \
         build with board set to <name> and args \"--place\". In this app the uv run tools/parts.py and footprint.py \
         commands are the find_parts and check_footprint tools; use web_search and fetch_url for datasheets, pinouts, \
         LCSC numbers and package dimensions."
    } else {
        "This endpoint has no tool calling, so you cannot read or change files. Answer from the [aipcb context] and \
         the board data included with the message. If a change is needed, show the exact edit to circuits/<board>.py."
    };
    format!(
        "{}\n\n{how}\n\nCurrent board: {board}.\n\n# Project rules (CLAUDE.md)\n{rules}",
        crate::agent::SYSTEM_PROMPT
    )
}

fn tool_specs() -> Value {
    let f = |name: &str, desc: &str, props: Value, req: &[&str]| {
        json!({"type": "function", "function": {"name": name, "description": desc,
            "parameters": {"type": "object", "properties": props, "required": req}}})
    };
    json!([
        f("read_file", "Read a text file in the project. Paths are relative to the project root, e.g. circuits/example_ldo.py.",
          json!({"path": {"type": "string"}, "offset": {"type": "integer", "description": "first line, 1-based"}, "limit": {"type": "integer"}}), &["path"]),
        f("edit_file", "Replace one exact, unique occurrence of old_text with new_text in a file under circuits/, libs/ or boards/.",
          json!({"path": {"type": "string"}, "old_text": {"type": "string"}, "new_text": {"type": "string"}}), &["path", "old_text", "new_text"]),
        f("write_file", "Create or overwrite a file under circuits/, libs/ or boards/.",
          json!({"path": {"type": "string"}, "content": {"type": "string"}}), &["path", "content"]),
        f("list_files", "List project files. Optional directory and a filename filter like *.py.",
          json!({"dir": {"type": "string"}, "pattern": {"type": "string"}}), &[]),
        f("search", "Case-insensitive text search in project files. Returns path:line: text.",
          json!({"query": {"type": "string"}, "dir": {"type": "string"}}), &["query"]),
        f("run_pipeline", "Run a pipeline step: build (ERC, netlist, sync board; args --place applies PLACEMENT), check (DRC), autoroute (args e.g. --pour GND, --clean), render, fab. Runs on the current board unless board names another one (circuits/<board>.py must exist).",
          json!({"step": {"type": "string", "enum": ["build", "check", "autoroute", "render", "fab"]}, "args": {"type": "string"}, "board": {"type": "string", "description": "optional; default: the current board"}}), &["step"]),
        f("board_info", "Parts (value, footprint, LCSC, pin to net), nets, ERC and DRC results of the current board.",
          json!({}), &[]),
        f("find_parts", "Search the parts libraries. command: search (KiCad symbols and footprints matching all words), symbols, footprints, pins (query = Lib:Symbol; lists pin numbers and names to connect by), lcsc (JLCPCB/LCSC stock, price, basic or extended), import (query = LCSC number like C6186; adds its symbol, footprint and 3D model to libs/).",
          json!({"command": {"type": "string", "enum": ["search", "symbols", "footprints", "pins", "lcsc", "import"]}, "query": {"type": "string"}}), &["command", "query"]),
        f("check_footprint", "Load a footprint (e.g. a custom one in libs/footprints/<Lib>.pretty), list its pads and size, warn about problems and render a preview. Use after writing or editing a .kicad_mod.",
          json!({"footprint": {"type": "string", "description": "Lib:Name"}}), &["footprint"]),
        f("web_search", "Search the web: datasheets, pinouts, LCSC numbers, application circuits, footprint dimensions, anything. Returns titles, URLs and snippets.",
          json!({"query": {"type": "string"}}), &["query"]),
        f("fetch_url", "Fetch a web page as plain text (HTML is converted). Long pages come in parts: pass offset to read further.",
          json!({"url": {"type": "string"}, "offset": {"type": "integer"}}), &["url"]),
    ])
}

pub struct Request {
    pub ep: Endpoint,
    pub root: PathBuf,
    pub board: String,
    pub history: Vec<Value>,
    pub prompt: String,
    pub tools: bool,
    /// Compact the history when it grows past this many tokens (estimated); 0 = never.
    pub compact_tokens: usize,
    /// Only compact the history now (the Compact button); no prompt is sent.
    pub compact_only: bool,
}

pub fn start(req: Request, ctx: egui::Context) -> AgentRun {
    let (tx, rx) = channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let child = Arc::new(Mutex::new(None));
    {
        let cancel = cancel.clone();
        let child = child.clone();
        std::thread::spawn(move || {
            let t0 = Instant::now();
            let out = Out { tx: tx.clone(), ctx: ctx.clone() };
            out.send(AgentEvent::Session(format!("{}:{}", req.ep.id, req.ep.model)));
            // A panic here must still end the run, or the app would wait for an answer forever.
            let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run(&req, &out, &cancel, &child)));
            let (result, is_error, turns, history) = match ran {
                Ok(r) => r,
                Err(p) => {
                    let why = p
                        .downcast_ref::<&str>()
                        .map(|s| s.to_string())
                        .or_else(|| p.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "unknown error".into());
                    let msg = format!("The AI run failed inside Studio: {why}");
                    out.send(AgentEvent::Stderr(msg.clone()));
                    (msg, true, 0, req.history.clone())
                }
            };
            out.send(AgentEvent::History(history));
            out.send(AgentEvent::Done {
                result,
                is_error,
                cost_usd: 0.0,
                duration_ms: t0.elapsed().as_millis() as u64,
                turns: turns as u64,
            });
            out.send(AgentEvent::Exited(Some(if is_error { 1 } else { 0 })));
        });
    }
    AgentRun { rx, child, cancel }
}

struct Out {
    tx: Sender<AgentEvent>,
    ctx: egui::Context,
}

/// AIPCB_STREAM_LOG=<file>: append every streamed line, with its time, to a file (to debug servers).
struct StreamLog {
    file: Option<Mutex<std::fs::File>>,
    t0: Instant,
}
impl StreamLog {
    fn open() -> Self {
        let file = std::env::var_os("AIPCB_STREAM_LOG")
            .and_then(|p| std::fs::OpenOptions::new().create(true).append(true).open(p).ok())
            .map(Mutex::new);
        Self { file, t0: Instant::now() }
    }
    fn line(&self, turn: usize, text: &str) {
        if let Some(f) = &self.file {
            use std::io::Write;
            let mut cut = text.len().min(400);
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            if let Ok(mut f) = f.lock() {
                let _ = writeln!(f, "{:8.2}s turn {turn}: {}", self.t0.elapsed().as_secs_f64(), &text[..cut]);
            }
        }
    }
}
impl Out {
    fn send(&self, e: AgentEvent) {
        let _ = self.tx.send(e);
        self.ctx.request_repaint();
    }
}

fn run(
    req: &Request,
    out: &Out,
    cancel: &AtomicBool,
    child: &Arc<Mutex<Option<std::process::Child>>>,
) -> (String, bool, usize, Vec<Value>) {
    let mut messages = vec![json!({"role": "system", "content": system_prompt(&req.root, &req.board, req.tools)})];
    messages.extend(req.history.iter().cloned());
    if req.compact_only {
        let limit = if req.compact_tokens == 0 { DEFAULT_COMPACT } else { req.compact_tokens };
        let note = compact(&mut messages, limit, true, req, out);
        let msg = note.unwrap_or_else(|| "The conversation is already short; nothing to compact.".into());
        return (msg, false, 0, strip_system(messages));
    }
    let mut prompt = req.prompt.clone();
    if !req.tools {
        prompt = format!("{prompt}\n\n[board data]\n{}", board_info(&req.root, &req.board));
    }
    messages.push(json!({"role": "user", "content": prompt}));
    let key = req.ep.key();
    let http = providers::stream_agent();
    let mut last_text = String::new();
    let log = StreamLog::open();
    // run_pipeline may build the current board or one this run creates, never another existing project
    let existing: Vec<String> = crate::model::list_boards(&req.root).into_iter().filter(|b| *b != req.board).collect();
    log.line(0, &format!("start: {} model {}", req.ep.base_url, req.ep.model));

    for turn in 0..MAX_TURNS {
        if cancel.load(Ordering::SeqCst) {
            return ("Stopped".into(), true, turn, strip_system(messages));
        }
        if req.compact_tokens > 0 {
            if let Some(note) = compact(&mut messages, req.compact_tokens, false, req, out) {
                out.send(AgentEvent::Note(note));
            }
        }
        let msg_id = format!("oai-{turn}-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
        out.send(AgentEvent::MessageStart(msg_id.clone()));
        let mut body = json!({"model": req.ep.model, "messages": messages, "stream": true});
        if req.tools {
            body["tools"] = tool_specs();
        }
        let mut r = http.post(&providers::url(&req.ep.base_url, "chat/completions")).header("Content-Type", "application/json").header("Accept", "text/event-stream");
        if !key.is_empty() {
            r = r.header("Authorization", &format!("Bearer {key}"));
        }
        let resp = match r.send(serde_json::to_vec(&body).unwrap()) {
            Ok(r) => r,
            Err(e) => return (format!("Request failed: {e}"), true, turn, strip_system(messages)),
        };
        let status = resp.status().as_u16();
        let mut reader = resp.into_body().into_reader();
        if status >= 400 {
            let mut s = String::new();
            let _ = reader.read_to_string(&mut s);
            let v: Value = serde_json::from_str(&s).unwrap_or(Value::String(s.clone()));
            let m = v.get("error").map(|e| e.get("message").and_then(|m| m.as_str()).map(String::from).unwrap_or(e.to_string())).unwrap_or(s);
            let msg = format!("{} returned HTTP {status}: {}", req.ep.name, providers::short(&m, 400));
            out.send(AgentEvent::Text { msg_id, text: format!("⚠ {msg}") });
            return (msg, true, turn, strip_system(messages));
        }

        let mut stream = Stream::default();
        let mut buf = BufReader::new(reader);
        let mut line = String::new();
        let mut raw = String::new(); // for servers that ignore stream=true
        log.line(turn, &format!("request sent, HTTP {status}"));
        let end = loop {
            if cancel.load(Ordering::SeqCst) {
                break "cancelled";
            }
            line.clear();
            match buf.read_line(&mut line) {
                Ok(0) => break "stream closed",
                Ok(_) => {}
                Err(e) => {
                    out.send(AgentEvent::Stderr(format!("stream error: {e}")));
                    break "stream error";
                }
            }
            let l = line.trim();
            if !l.is_empty() {
                log.line(turn, l);
            }
            if let Some(data) = l.strip_prefix("data:") {
                let data = data.trim();
                if data == "[DONE]" {
                    break "[DONE]";
                }
                if let Ok(v) = serde_json::from_str::<Value>(data) {
                    if let Some(err) = v.get("error") {
                        out.send(AgentEvent::Stderr(err.to_string()));
                    }
                    if stream.chunk(&v, out) {
                        break "finish_reason"; // the message is complete, even if the server keeps the stream open
                    }
                }
            } else if !l.is_empty() && !l.starts_with(':') && !l.starts_with("event:") {
                raw.push_str(l);
            }
        };
        log.line(turn, &format!("end of message: {end}; {} chars of text, {} tool calls", stream.text.len(), stream.calls.len()));
        if !raw.is_empty() && stream.text.is_empty() && stream.calls.is_empty() {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                stream.whole(&v, out);
            }
        }
        stream.flush(out);
        let visible = strip_think(&stream.text);
        if !visible.trim().is_empty() {
            last_text = visible.clone();
        }
        let calls: Vec<Call> = stream.calls.into_iter().filter(|c| !c.name.is_empty()).collect();
        let mut assistant = json!({"role": "assistant", "content": if visible.is_empty() { Value::Null } else { Value::String(visible) }});
        if !calls.is_empty() {
            assistant["tool_calls"] = Value::Array(
                calls
                    .iter()
                    .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": if c.args.trim().is_empty() { "{}".to_string() } else { c.args.clone() }}}))
                    .collect(),
            );
        }
        messages.push(assistant);
        if calls.is_empty() || cancel.load(Ordering::SeqCst) {
            return (last_text, cancel.load(Ordering::SeqCst), turn + 1, strip_system(messages));
        }
        for c in calls {
            let args: Value = serde_json::from_str(&c.args).unwrap_or(json!({}));
            let (ui_name, ui_input) = ui_view(&c.name, &args, &req.board);
            out.send(AgentEvent::ToolUse { id: c.id.clone(), name: ui_name, input: ui_input });
            let (output, is_error) = execute(&c.name, &args, &req.root, &req.board, &existing, cancel, child);
            out.send(AgentEvent::ToolResult { id: c.id.clone(), output: output.clone(), is_error });
            messages.push(json!({"role": "tool", "tool_call_id": c.id, "content": clip(&output, 12000)}));
        }
    }
    let note = format!(
        "Stopped after {MAX_TURNS} steps without a final answer. Say \"continue\" to let it go on, or ask what it has done so far."
    );
    out.send(AgentEvent::Note(note.clone()));
    let result = if last_text.is_empty() { note } else { format!("{last_text}\n\n({note})") };
    (result, false, MAX_TURNS, strip_system(messages))
}

// ------------------------------------------------------------------------------------- compaction

pub const DEFAULT_COMPACT: usize = 24_000;

/// Rough token count of the conversation (about 4 characters per token, the same for every model).
pub fn estimate_tokens(m: &[Value]) -> usize {
    m.iter().filter(|v| v["role"] != "system").map(|v| v.to_string().len()).sum::<usize>() / 4
}

const SUMMARY_PROMPT: &str = "You compress a conversation between a user and an AI that designs printed circuit boards \
in a SKiDL + KiCad project, so the AI can continue the work without the full history. Write a compact summary in \
plain text: what the user asked for (their words where exact wording matters), decisions made, parts chosen (reference, \
value, footprint, LCSC number), files written or changed, the latest ERC/DRC state, open problems and the next steps. \
Keep numbers, names and paths exact. No preamble.";

fn text_of(v: &Value) -> String {
    match &v["content"] {
        Value::String(s) => s.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

/// Keep the history under `limit` tokens: first shorten old tool outputs, then replace the older part of the
/// conversation with a summary written by the model. Returns a note for the chat when something changed.
fn compact(messages: &mut Vec<Value>, limit: usize, force: bool, req: &Request, out: &Out) -> Option<String> {
    let before = estimate_tokens(messages);
    if !force && before <= limit {
        return None;
    }
    // 1. old tool results and file contents the model wrote are the bulk; the recent ones stay whole
    let keep_from = messages.len().saturating_sub(8);
    for m in messages[1..keep_from.max(1)].iter_mut() {
        if m["role"] == "tool" {
            let t = text_of(m);
            if t.len() > 600 {
                m["content"] = Value::String(format!("{} [shortened]", clip(&t, 600)));
            }
        }
        if let Some(calls) = m.get_mut("tool_calls").and_then(|c| c.as_array_mut()) {
            for c in calls {
                if let Some(a) = c["function"]["arguments"].as_str().filter(|a| a.len() > 600).map(String::from) {
                    c["function"]["arguments"] = Value::String(json!({"shortened": clip(&a, 500)}).to_string());
                }
            }
        }
    }
    let clipped = estimate_tokens(messages);
    if !force && clipped <= limit * 3 / 4 {
        return Some(format!("Conversation trimmed: about {}k → {}k tokens (old tool outputs shortened)", k(before), k(clipped)));
    }

    // 2. summarize everything before a cut that leaves about a third of the budget for the recent part
    let target = (limit / 3).min(if force { clipped / 3 } else { usize::MAX });
    let n = messages.len();
    let ok_cut = |i: usize| messages[i]["role"] == "user" || messages[i]["role"] == "assistant";
    let mut cut = None;
    for i in 2..n {
        if ok_cut(i) && estimate_tokens(&messages[i..]) <= target {
            cut = Some(i);
            break;
        }
    }
    let cut = cut.or_else(|| (2..n).rev().find(|&i| ok_cut(i)))?; // the last message alone is over the target
    out.send(AgentEvent::Status("Compacting the conversation…".into()));

    let mut transcript = String::new();
    for m in &messages[1..cut] {
        let role = m["role"].as_str().unwrap_or("?");
        let t = text_of(m);
        match role {
            "tool" => transcript += &format!("TOOL RESULT: {}\n", clip(&t, 800)),
            _ => {
                if !t.trim().is_empty() {
                    transcript += &format!("{}: {}\n", role.to_uppercase(), clip(&t, 4000));
                }
                for c in m["tool_calls"].as_array().into_iter().flatten() {
                    transcript += &format!("ASSISTANT CALLED {}({})\n", c["function"]["name"].as_str().unwrap_or("?"), clip(c["function"]["arguments"].as_str().unwrap_or(""), 300));
                }
            }
        }
    }
    let budget = limit * 3; // characters, about 3/4 of the token budget
    if transcript.len() > budget {
        let head = clip(&transcript, budget / 4);
        let t = tail(&transcript, budget * 3 / 4);
        transcript = format!("{head}\n[…]\n{t}");
    }
    let summary = match summarize(req, &transcript) {
        Ok(s) => s,
        Err(e) => {
            let asks: Vec<String> = messages[1..cut].iter().filter(|m| m["role"] == "user").map(|m| format!("- {}", clip(&text_of(m), 300))).collect();
            format!("(The earlier messages were dropped to save space; a summary could not be written: {e}.) The user had asked:\n{}", asks.join("\n"))
        }
    };
    let summary = format!("[Summary of the earlier conversation]\n{}\n[End of summary]", summary.trim());
    let mut rest: Vec<Value> = messages.drain(cut..).collect();
    messages.truncate(1);
    if rest.first().is_some_and(|m| m["role"] == "user") {
        let t = text_of(&rest[0]);
        rest[0]["content"] = Value::String(format!("{summary}\n\n{t}"));
    } else {
        messages.push(json!({"role": "user", "content": summary}));
    }
    messages.extend(rest);
    let after = estimate_tokens(messages);
    Some(format!("Conversation compacted: about {}k → {}k tokens (older messages summarized)", k(before), k(after)))
}

fn k(t: usize) -> String {
    format!("{:.1}", t as f64 / 1000.0).trim_end_matches(".0").to_string()
}

fn summarize(req: &Request, transcript: &str) -> Result<String, String> {
    let body = json!({"model": req.ep.model, "stream": false, "max_tokens": 1500, "messages": [
        {"role": "system", "content": SUMMARY_PROMPT},
        {"role": "user", "content": format!("Summarize this conversation:\n\n{transcript}")},
    ]});
    let ag = providers::agent(Some(Duration::from_secs(240)));
    let (status, v) = providers::post_json(&ag, &providers::url(&req.ep.base_url, "chat/completions"), &req.ep.key(), &body)?;
    if status >= 400 {
        return Err(format!("HTTP {status}"));
    }
    let text = strip_think(v["choices"][0]["message"]["content"].as_str().unwrap_or(""));
    if text.trim().is_empty() { Err("empty answer".into()) } else { Ok(text) }
}

fn strip_system(mut m: Vec<Value>) -> Vec<Value> {
    if m.first().is_some_and(|f| f["role"] == "system") {
        m.remove(0);
    }
    m
}

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    args: String,
}

/// Accumulates one streamed assistant message.
#[derive(Default)]
struct Stream {
    text: String,
    emitted: usize, // bytes of visible text already sent
    calls: Vec<Call>,
}

impl Stream {
    /// Returns true when this chunk ends the message.
    fn chunk(&mut self, v: &Value, out: &Out) -> bool {
        let Some(ch) = v["choices"].get(0) else { return false };
        let done = ch.get("finish_reason").is_some_and(|f| !f.is_null());
        let d = &ch["delta"];
        if d.get("reasoning_content").or(d.get("reasoning")).and_then(|r| r.as_str()).is_some_and(|r| !r.is_empty()) {
            out.send(AgentEvent::ThinkingDelta);
        }
        if let Some(t) = d.get("content").and_then(|c| c.as_str()) {
            self.text.push_str(t);
            self.emit(out);
        }
        if let Some(tcs) = d.get("tool_calls").and_then(|t| t.as_array()) {
            for tc in tcs {
                let idx = tc.get("index").and_then(|i| i.as_u64()).map(|i| i as usize).unwrap_or(self.calls.len().saturating_sub(1));
                while self.calls.len() <= idx {
                    self.calls.push(Call::default());
                }
                let c = &mut self.calls[idx];
                if let Some(id) = tc.get("id").and_then(|i| i.as_str()).filter(|i| !i.is_empty()) {
                    c.id = id.into();
                }
                if let Some(n) = tc["function"].get("name").and_then(|n| n.as_str()) {
                    c.name.push_str(n);
                }
                match tc["function"].get("arguments") {
                    Some(Value::String(a)) => c.args.push_str(a),
                    Some(o @ Value::Object(_)) => c.args = o.to_string(),
                    _ => {}
                }
            }
        }
        done
    }

    /// Non-streamed reply.
    fn whole(&mut self, v: &Value, out: &Out) {
        let m = &v["choices"][0]["message"];
        if let Some(t) = m.get("content").and_then(|c| c.as_str()) {
            self.text.push_str(t);
            self.emit(out);
        }
        if let Some(tcs) = m.get("tool_calls").and_then(|t| t.as_array()) {
            for tc in tcs {
                self.calls.push(Call {
                    id: tc["id"].as_str().unwrap_or_default().into(),
                    name: tc["function"]["name"].as_str().unwrap_or_default().into(),
                    args: match &tc["function"]["arguments"] {
                        Value::String(s) => s.clone(),
                        o => o.to_string(),
                    },
                });
            }
        }
    }

    fn emit(&mut self, out: &Out) {
        let vis = strip_think(&self.text);
        let thinking = self.text.contains("<think>") && !self.text.contains("</think>");
        if thinking {
            out.send(AgentEvent::ThinkingDelta);
        }
        // hold back a possible partial "<think>" tag at the end
        let mut end = vis.len();
        for k in 1..7 {
            // check the boundary first: slicing inside a multi-byte character (→, µ, Ω) panics
            if vis.len() >= k && vis.is_char_boundary(vis.len() - k) && "<think>".starts_with(&vis[vis.len() - k..]) {
                end = vis.len() - k;
            }
        }
        if end > self.emitted && vis.is_char_boundary(self.emitted) {
            out.send(AgentEvent::TextDelta { text: vis[self.emitted..end].to_string() });
            self.emitted = end;
        }
    }

    fn flush(&mut self, out: &Out) {
        let vis = strip_think(&self.text);
        if vis.len() > self.emitted && vis.is_char_boundary(self.emitted) {
            out.send(AgentEvent::TextDelta { text: vis[self.emitted..].to_string() });
            self.emitted = vis.len();
        }
        for (i, c) in self.calls.iter_mut().enumerate() {
            if c.id.is_empty() {
                c.id = format!("call_{i}_{}", Instant::now().elapsed().as_nanos());
            }
        }
    }
}

/// Remove <think>…</think> blocks (reasoning models put them in the content).
fn strip_think(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    loop {
        match rest.find("<think>") {
            Some(i) => {
                out.push_str(&rest[..i]);
                match rest[i..].find("</think>") {
                    Some(j) => rest = &rest[i + j + 8..],
                    None => break,
                }
            }
            None => {
                out.push_str(rest);
                break;
            }
        }
    }
    out.trim_start().to_string()
}

/// Map a tool call to the names the UI already knows, so it gets the same card titles and icons.
fn ui_view(name: &str, a: &Value, board: &str) -> (String, Value) {
    let s = |k: &str| a.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    match name {
        "read_file" => ("Read".into(), json!({"file_path": s("path")})),
        "edit_file" => ("Edit".into(), json!({"file_path": s("path"), "old_text": s("old_text"), "new_text": s("new_text")})),
        "write_file" => ("Write".into(), json!({"file_path": s("path"), "content": clip(&s("content"), 2000)})),
        "list_files" => ("Glob".into(), json!({"pattern": format!("{}/{}", s("dir"), s("pattern"))})),
        "search" => ("Grep".into(), json!({"pattern": s("query")})),
        "run_pipeline" => {
            let b = a.get("board").and_then(|v| v.as_str()).map(str::trim).filter(|b| !b.is_empty()).unwrap_or(board);
            ("Bash".into(), json!({"command": format!("uv run tools/{}.py {b} {}", s("step"), s("args")).trim().to_string()}))
        }
        "board_info" => ("BoardInfo".into(), json!({"board": board})),
        "find_parts" => ("Bash".into(), json!({"command": format!("uv run tools/parts.py {} {}", s("command"), s("query"))})),
        "check_footprint" => ("Bash".into(), json!({"command": format!("uv run tools/footprint.py check {}", s("footprint"))})),
        "web_search" => ("WebSearch".into(), json!({"query": s("query")})),
        "fetch_url" => ("WebFetch".into(), json!({"url": s("url")})),
        other => (other.to_string(), a.clone()),
    }
}

// ------------------------------------------------------------------------------------------ tools

const SKIP_DIRS: &[&str] = &[".venv", ".git", "target", "__pycache__", "render", "fab", "node_modules", "3d"];

fn resolve(root: &Path, p: &str) -> Result<PathBuf, String> {
    let p = p.trim().replace('\\', "/");
    let rel = Path::new(&p);
    if rel.is_absolute() {
        let abs = PathBuf::from(&p);
        return abs.strip_prefix(root).map(|r| root.join(r)).map_err(|_| "Path is outside the project".to_string());
    }
    if rel.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err("Paths may not contain ..".into());
    }
    Ok(root.join(rel))
}

fn writable(root: &Path, path: &Path) -> Result<(), String> {
    let rel = path.strip_prefix(root).map_err(|_| "outside the project")?;
    let first = rel.components().next().map(|c| c.as_os_str().to_string_lossy().to_string()).unwrap_or_default();
    if ["circuits", "libs", "boards"].contains(&first.as_str()) {
        Ok(())
    } else {
        Err("Only files under circuits/, libs/ and boards/ can be changed".into())
    }
}

fn execute(name: &str, a: &Value, root: &Path, board: &str, existing: &[String], cancel: &AtomicBool, child: &Arc<Mutex<Option<std::process::Child>>>) -> (String, bool) {
    let s = |k: &str| a.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let r: Result<String, String> = (|| match name {
        "read_file" => {
            let p = resolve(root, &s("path"))?;
            let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", s("path")))?;
            let off = a.get("offset").and_then(|v| v.as_u64()).unwrap_or(1).max(1) as usize;
            let lim = a.get("limit").and_then(|v| v.as_u64()).unwrap_or(800) as usize;
            let lines: Vec<String> = text.lines().enumerate().skip(off - 1).take(lim).map(|(i, l)| format!("{:>4}| {l}", i + 1)).collect();
            Ok(clip(&lines.join("\n"), 60000))
        }
        "edit_file" => {
            let p = resolve(root, &s("path"))?;
            writable(root, &p)?;
            let text = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", s("path")))?;
            let old = s("old_text");
            if old.is_empty() {
                return Err("old_text is empty".into());
            }
            // models often send \r\n-free text for a \r\n file: try both
            let (text_n, crlf) = if text.contains("\r\n") { (text.replace("\r\n", "\n"), true) } else { (text.clone(), false) };
            let old_n = old.replace("\r\n", "\n");
            match text_n.matches(&old_n).count() {
                0 => Err("old_text was not found. Read the file again and copy the text exactly.".into()),
                1 => {
                    let mut new = text_n.replacen(&old_n, &s("new_text").replace("\r\n", "\n"), 1);
                    if crlf {
                        new = new.replace('\n', "\r\n");
                    }
                    std::fs::write(&p, new).map_err(|e| e.to_string())?;
                    Ok(format!("Edited {}", s("path")))
                }
                n => Err(format!("old_text occurs {n} times. Include more surrounding text so it is unique.")),
            }
        }
        "write_file" => {
            let p = resolve(root, &s("path"))?;
            writable(root, &p)?;
            if let Some(d) = p.parent() {
                std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
            }
            let content = s("content");
            std::fs::write(&p, &content).map_err(|e| e.to_string())?;
            Ok(format!("Wrote {} ({} bytes)", s("path"), content.len()))
        }
        "list_files" => {
            let dir = resolve(root, &s("dir"))?;
            let pat = s("pattern").trim_start_matches('*').to_lowercase();
            let mut out = Vec::new();
            walk(&dir, &mut |p| {
                let rel = p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/");
                if pat.is_empty() || rel.to_lowercase().ends_with(&pat) || rel.to_lowercase().contains(&pat) {
                    out.push(rel);
                }
                out.len() < 400
            });
            Ok(if out.is_empty() { "No files.".into() } else { out.join("\n") })
        }
        "search" => {
            let q = s("query").to_lowercase();
            if q.is_empty() {
                return Err("query is empty".into());
            }
            let dir = resolve(root, &s("dir"))?;
            let mut hits = Vec::new();
            walk(&dir, &mut |p| {
                let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                if ["py", "md", "txt", "json", "kicad_sym", "kicad_mod", "toml", "csv"].contains(&ext.as_str()) {
                    if let Ok(t) = std::fs::read_to_string(p) {
                        for (i, l) in t.lines().enumerate() {
                            if l.to_lowercase().contains(&q) {
                                let rel = p.strip_prefix(root).unwrap_or(p).to_string_lossy().replace('\\', "/");
                                hits.push(format!("{rel}:{}: {}", i + 1, providers::short(l, 200)));
                            }
                        }
                    }
                }
                hits.len() < 150
            });
            Ok(if hits.is_empty() { "No matches.".into() } else { hits.join("\n") })
        }
        "run_pipeline" => {
            let step = s("step");
            if !["build", "check", "autoroute", "render", "fab"].contains(&step.as_str()) {
                return Err(format!("Unknown step {step}"));
            }
            let args: Vec<String> = s("args").split_whitespace().map(String::from).collect();
            if let Some(bad) = args.iter().find(|t| !t.chars().all(|c| c.is_ascii_alphanumeric() || "-_+.,=".contains(c))) {
                return Err(format!("Argument not allowed: {bad}"));
            }
            let target = match s("board").trim() {
                "" => board.to_string(),
                b => {
                    crate::model::valid_name(b)?;
                    if !root.join("circuits").join(format!("{b}.py")).is_file() {
                        return Err(format!("circuits/{b}.py does not exist. Write it first."));
                    }
                    if existing.iter().any(|e| e == b) {
                        return Err(format!("{b} is another existing project. Only the current board ({board}) or a board you create in this conversation can be built here; ask the user to open {b} first."));
                    }
                    b.to_string()
                }
            };
            let mut all = vec![target];
            all.extend(args);
            run_uv(root, &format!("tools/{step}.py"), &all, cancel, child)
        }
        "board_info" => Ok(board_info(root, board)),
        "find_parts" => {
            let cmd = s("command");
            if !["search", "symbols", "footprints", "pins", "lcsc", "import"].contains(&cmd.as_str()) {
                return Err(format!("Unknown command {cmd}"));
            }
            let words: Vec<String> = s("query").split_whitespace().map(String::from).collect();
            if words.is_empty() {
                return Err("query is empty".into());
            }
            if let Some(bad) = words.iter().find(|t| t.chars().any(|c| "\"'`|&<>^%$;".contains(c) || c.is_control())) {
                return Err(format!("Word not allowed: {bad}"));
            }
            let mut all = vec![cmd];
            all.extend(words);
            run_uv(root, "tools/parts.py", &all, cancel, child)
        }
        "check_footprint" => {
            let fp = s("footprint").trim().to_string();
            if !fp.contains(':') || !fp.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:+,()".contains(c)) {
                return Err("Give the footprint as Lib:Name".into());
            }
            run_uv(root, "tools/footprint.py", &["check".into(), fp], cancel, child)
        }
        "web_search" => crate::web::search(&s("query"), 8),
        "fetch_url" => {
            let off = a.get("offset").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            crate::web::fetch(&s("url"), off, 10000)
        }
        other => Err(format!("Unknown tool {other}")),
    })();
    match r {
        Ok(o) => (o, false),
        Err(e) => (e, true),
    }
}

fn walk(dir: &Path, f: &mut dyn FnMut(&Path) -> bool) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return true };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if SKIP_DIRS.contains(&name.as_str()) || name.starts_with('.') {
                continue;
            }
            if !walk(&p, f) {
                return false;
            }
        } else if !f(&p) {
            return false;
        }
    }
    true
}

fn run_uv(root: &Path, script: &str, args: &[String], cancel: &AtomicBool, slot: &Arc<Mutex<Option<std::process::Child>>>) -> Result<String, String> {
    let mut cmd = Command::new("uv");
    cmd.current_dir(root)
        .arg("run")
        .arg(script)
        .args(args)
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut c = cmd.spawn().map_err(|e| format!("Could not start uv: {e}"))?;
    let mut so = c.stdout.take().unwrap();
    let mut se = c.stderr.take().unwrap();
    let t1 = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = so.read_to_string(&mut s);
        s
    });
    let t2 = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = se.read_to_string(&mut s);
        s
    });
    *slot.lock().unwrap() = Some(c);
    let code = loop {
        if cancel.load(Ordering::SeqCst) {
            if let Some(c) = slot.lock().unwrap().as_mut() {
                crate::agent::kill_tree(c);
            }
        }
        let st = slot.lock().unwrap().as_mut().and_then(|c| c.try_wait().ok().flatten());
        if let Some(st) = st {
            break st.code().unwrap_or(-1);
        }
        std::thread::sleep(Duration::from_millis(150));
    };
    *slot.lock().unwrap() = None;
    let mut text = t1.join().unwrap_or_default();
    let err = t2.join().unwrap_or_default();
    // SKiDL is chatty on stderr; keep only lines that matter
    // on failure the reason is usually the last stderr lines (SystemExit messages); keep them whole
    let err: String = if code != 0 {
        tail(&err.lines().filter(|l| !l.contains("fp-lib-table file was not found")).collect::<Vec<_>>().join("\n"), 3000)
    } else {
        err.lines()
            .filter(|l| {
                let l = l.to_lowercase();
                l.contains("error") || l.contains("warning") || l.contains("traceback") || l.starts_with("  file")
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    if !err.trim().is_empty() {
        text.push_str("\n[stderr]\n");
        text.push_str(&err);
    }
    let tail = tail(&text, 8000);
    if code == 0 { Ok(tail) } else { Err(format!("exit code {code}\n{tail}")) }
}

fn tail(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let mut i = s.len() - n;
    while !s.is_char_boundary(i) {
        i += 1;
    }
    format!("…{}", &s[i..])
}

fn clip(s: &str, n: usize) -> String {
    if s.len() <= n {
        return s.to_string();
    }
    let mut i = n;
    while !s.is_char_boundary(i) {
        i -= 1;
    }
    format!("{}… ({} more bytes)", &s[..i], s.len() - i)
}

/// Compact board summary from build/<board>/netlist.json and drc.json.
pub fn board_info(root: &Path, board: &str) -> String {
    let b = root.join("build").join(board);
    let mut s = String::new();
    if let Ok(t) = std::fs::read_to_string(b.join("netlist.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&t) {
            s += &format!("ERC: {} errors, {} warnings\n", v["erc"]["errors"], v["erc"]["warnings"]);
            if let Some(bd) = v.get("board").filter(|b| !b.is_null()) {
                s += &format!("board outline: {bd}\n");
            }
            s += "parts:\n";
            for p in v["parts"].as_array().into_iter().flatten() {
                let pins: Vec<String> = p["pins"].as_object().map(|m| m.iter().map(|(k, n)| format!("{k}:{}", n.as_str().unwrap_or("nc"))).collect()).unwrap_or_default();
                s += &format!(
                    "- {} {} [{}] lcsc={} pins {}\n",
                    p["ref"].as_str().unwrap_or("?"),
                    p["value"].as_str().unwrap_or(""),
                    p["footprint"].as_str().unwrap_or(""),
                    p["lcsc"].as_str().unwrap_or("-"),
                    pins.join(" ")
                );
            }
            if let Some(pl) = v.get("placement").filter(|p| !p.is_null()) {
                s += &format!("PLACEMENT: {pl}\n");
            }
        }
    } else {
        s += "No netlist yet: run_pipeline build first.\n";
    }
    if let Ok(t) = std::fs::read_to_string(b.join("drc.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&t) {
            let viol = v["violations"].as_array().cloned().unwrap_or_default();
            let unc = v["unconnected_items"].as_array().cloned().unwrap_or_default();
            s += &format!("DRC: {} violations, {} unrouted\n", viol.len(), unc.len());
            for x in viol.iter().chain(unc.iter()).take(30) {
                let items: Vec<String> = x["items"].as_array().into_iter().flatten().filter_map(|i| i["description"].as_str().map(String::from)).collect();
                s += &format!("- [{}] {}: {} | {}\n", x["severity"].as_str().unwrap_or(""), x["type"].as_str().unwrap_or(""), x["description"].as_str().unwrap_or(""), items.join("; "));
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(chunks: &[&str]) -> String {
        let (tx, rx) = channel();
        let out = Out { tx, ctx: egui::Context::default() };
        let mut s = Stream::default();
        for c in chunks {
            let v = json!({"choices": [{"delta": {"content": c}, "finish_reason": null}]});
            assert!(!s.chunk(&v, &out));
        }
        assert!(s.chunk(&json!({"choices": [{"delta": {}, "finish_reason": "stop"}]}), &out));
        s.flush(&out);
        drop(out);
        rx.iter()
            .filter_map(|e| match e {
                AgentEvent::TextDelta { text } => Some(text),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn multibyte_chunk_ends_do_not_panic() {
        // a chunk ending in a multi-byte character used to panic and leave the app "Writing…" forever
        let text = feed(&["J1 (power in) →", " U1 →", " C2: 10 µ", "F, 1 kΩ", " at 25 °", "C"]);
        assert_eq!(text, "J1 (power in) → U1 → C2: 10 µF, 1 kΩ at 25 °C");
    }

    #[test]
    fn think_blocks_are_hidden_even_when_split() {
        let text = feed(&["<thi", "nk>plan → parts</th", "ink>Answer: 3.3 V →", " done"]);
        assert_eq!(text, "Answer: 3.3 V → done");
    }
}
