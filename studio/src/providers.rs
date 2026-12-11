//! AI backends: Claude Code (the CLI) or any OpenAI-compatible endpoint. Finds local servers
//! (Ollama, LM Studio, llama.cpp, vLLM, Jan, ...) by probing their default ports, detects cloud API
//! keys in environment variables, and auto-configures an endpoint (models, default model, tool calling).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub base_url: &'static str,
    pub local: bool,
    /// Environment variable that holds the API key (cloud).
    pub key_env: &'static str,
    /// Where to get a key.
    pub key_url: &'static str,
    pub blurb: &'static str,
}

pub const PRESETS: &[Preset] = &[
    Preset { id: "ollama", name: "Ollama", base_url: "http://127.0.0.1:11434/v1", local: true, key_env: "", key_url: "https://ollama.com/download", blurb: "Local models, port 11434" },
    Preset { id: "lmstudio", name: "LM Studio", base_url: "http://127.0.0.1:1234/v1", local: true, key_env: "", key_url: "https://lmstudio.ai", blurb: "Local server, port 1234" },
    Preset { id: "llamacpp", name: "llama.cpp / LocalAI", base_url: "http://127.0.0.1:8080/v1", local: true, key_env: "", key_url: "https://github.com/ggml-org/llama.cpp", blurb: "llama-server, port 8080" },
    Preset { id: "vllm", name: "vLLM", base_url: "http://127.0.0.1:8000/v1", local: true, key_env: "", key_url: "https://docs.vllm.ai", blurb: "OpenAI server, port 8000" },
    Preset { id: "jan", name: "Jan", base_url: "http://127.0.0.1:1337/v1", local: true, key_env: "", key_url: "https://jan.ai", blurb: "Local API server, port 1337" },
    Preset { id: "tgwui", name: "text-generation-webui", base_url: "http://127.0.0.1:5000/v1", local: true, key_env: "", key_url: "https://github.com/oobabooga/text-generation-webui", blurb: "OpenAI extension, port 5000" },
    Preset { id: "kobold", name: "KoboldCpp", base_url: "http://127.0.0.1:5001/v1", local: true, key_env: "", key_url: "https://github.com/LostRuins/koboldcpp", blurb: "Port 5001" },
    Preset { id: "openai", name: "OpenAI", base_url: "https://api.openai.com/v1", local: false, key_env: "OPENAI_API_KEY", key_url: "https://platform.openai.com/api-keys", blurb: "GPT models" },
    Preset { id: "anthropic", name: "Anthropic API", base_url: "https://api.anthropic.com/v1", local: false, key_env: "ANTHROPIC_API_KEY", key_url: "https://console.anthropic.com/settings/keys", blurb: "Claude via the OpenAI-compatible API" },
    Preset { id: "openrouter", name: "OpenRouter", base_url: "https://openrouter.ai/api/v1", local: false, key_env: "OPENROUTER_API_KEY", key_url: "https://openrouter.ai/keys", blurb: "Hundreds of models, one key" },
    Preset { id: "groq", name: "Groq", base_url: "https://api.groq.com/openai/v1", local: false, key_env: "GROQ_API_KEY", key_url: "https://console.groq.com/keys", blurb: "Very fast inference" },
    Preset { id: "gemini", name: "Google Gemini", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", local: false, key_env: "GEMINI_API_KEY", key_url: "https://aistudio.google.com/apikey", blurb: "OpenAI-compatible endpoint" },
    Preset { id: "mistral", name: "Mistral", base_url: "https://api.mistral.ai/v1", local: false, key_env: "MISTRAL_API_KEY", key_url: "https://console.mistral.ai/api-keys", blurb: "Mistral and Codestral" },
    Preset { id: "deepseek", name: "DeepSeek", base_url: "https://api.deepseek.com/v1", local: false, key_env: "DEEPSEEK_API_KEY", key_url: "https://platform.deepseek.com/api_keys", blurb: "DeepSeek chat and reasoner" },
    Preset { id: "together", name: "Together AI", base_url: "https://api.together.xyz/v1", local: false, key_env: "TOGETHER_API_KEY", key_url: "https://api.together.ai/settings/api-keys", blurb: "Open models in the cloud" },
    Preset { id: "xai", name: "xAI", base_url: "https://api.x.ai/v1", local: false, key_env: "XAI_API_KEY", key_url: "https://console.x.ai", blurb: "Grok models" },
    Preset { id: "fireworks", name: "Fireworks", base_url: "https://api.fireworks.ai/inference/v1", local: false, key_env: "FIREWORKS_API_KEY", key_url: "https://fireworks.ai/account/api-keys", blurb: "Open models in the cloud" },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

// ------------------------------------------------------------------------------------------ config

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Endpoint {
    pub id: String,
    pub name: String,
    pub base_url: String,
    /// Stored in the user's config file. Empty means "use key_env if set".
    pub api_key: String,
    pub key_env: String,
    pub model: String,
    pub models: Vec<String>,
    /// None = not tested yet.
    pub tools: Option<bool>,
    pub local: bool,
}

impl Endpoint {
    pub fn from_preset(p: &Preset) -> Self {
        Self {
            id: p.id.into(),
            name: p.name.into(),
            base_url: p.base_url.into(),
            key_env: p.key_env.into(),
            local: p.local,
            ..Default::default()
        }
    }
    pub fn key(&self) -> String {
        if !self.api_key.trim().is_empty() {
            return self.api_key.trim().to_string();
        }
        if !self.key_env.is_empty() {
            if let Ok(k) = std::env::var(&self.key_env) {
                return k.trim().to_string();
            }
        }
        String::new()
    }
    pub fn needs_key(&self) -> bool {
        !self.is_local() && self.key().is_empty()
    }
    /// A server on this machine or the local network: a local preset, or a custom endpoint whose address is
    /// localhost, 127.x, ::1, a private LAN range or a .local/.lan name. Thinking controls differ for these.
    pub fn is_local(&self) -> bool {
        self.local || is_local_url(&self.base_url)
    }
}

pub fn is_local_url(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let hostport = rest.split('/').next().unwrap_or("");
    let host = if let Some(h) = hostport.strip_prefix('[') { h.split(']').next().unwrap_or("") } else { hostport.rsplit_once(':').map_or(hostport, |(h, _)| h) };
    let host = host.to_ascii_lowercase();
    if host == "localhost" || host == "::1" || host.ends_with(".localhost") || host.ends_with(".local") || host.ends_with(".lan") {
        return true;
    }
    match host.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod local_tests {
    use super::is_local_url;
    #[test]
    fn local_urls() {
        for u in ["http://127.0.0.1:8085/v1", "http://localhost:11434", "http://192.168.1.20:8080/v1", "http://10.0.0.5/v1", "http://[::1]:8000/v1", "http://gpu-box.local:8080"] {
            assert!(is_local_url(u), "{u}");
        }
        for u in ["https://api.openai.com/v1", "https://openrouter.ai/api/v1", "http://8.8.8.8/v1", ""] {
            assert!(!is_local_url(u), "{u}");
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    /// "claude-code" or an endpoint id.
    pub active: String,
    pub endpoints: Vec<Endpoint>,
    pub explode: f32,
    /// Projects opened in Studio, most recent first.
    pub recent: Vec<String>,
    /// Show the Home screen at startup (otherwise reopen the last project).
    pub home_on_start: bool,
    /// OpenAI-compatible backends: compact the chat history past this many tokens (estimated); 0 = never.
    pub compact_tokens: usize,
    /// Text editor command for "Open in editor" ({file} and {line} are filled in); empty = VS Code, Notepad++ or Notepad.
    pub editor: String,
    /// Thinking level per AI backend id ("claude-code" or an endpoint id): off, low, medium, high, max; missing = default.
    pub thinking: std::collections::BTreeMap<String, String>,
    /// Motion: the living backdrops, current flow, bursts and hover easing (Settings → Appearance).
    pub animations: bool,
    /// The window as it was when Studio last closed (size in points; position isn't kept: a monitor may be gone).
    pub window: Option<WindowState>,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default)]
#[serde(default)]
pub struct WindowState {
    pub size: [f32; 2],
    pub maximized: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            active: "claude-code".into(),
            endpoints: Vec::new(),
            explode: 0.0,
            recent: Vec::new(),
            home_on_start: true,
            compact_tokens: crate::oai_agent::DEFAULT_COMPACT,
            editor: String::new(),
            thinking: Default::default(),
            animations: true,
            window: None,
        }
    }
}

pub fn config_path() -> PathBuf {
    if let Ok(p) = std::env::var("AIPCB_CONFIG") {
        return PathBuf::from(p);
    }
    dirs::config_dir().unwrap_or_else(std::env::temp_dir).join("aipcb-studio").join("config.json")
}

impl Config {
    pub fn load() -> Self {
        std::fs::read_to_string(config_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self) {
        let p = config_path();
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, s);
        }
    }
    pub fn active_endpoint(&self) -> Option<&Endpoint> {
        self.endpoints.iter().find(|e| e.id == self.active)
    }
    pub fn endpoint_mut(&mut self, id: &str) -> &mut Endpoint {
        if !self.endpoints.iter().any(|e| e.id == id) {
            let e = preset(id).map(Endpoint::from_preset).unwrap_or_else(|| Endpoint { id: id.into(), name: id.into(), ..Default::default() });
            self.endpoints.push(e);
        }
        self.endpoints.iter_mut().find(|e| e.id == id).unwrap()
    }
}

// ------------------------------------------------------------------------------------------ http

pub fn agent(total: Option<Duration>) -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_global(total)
        .http_status_as_error(false)
        .build()
        .into()
}

pub fn url(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'))
}

pub fn get_json(ag: &ureq::Agent, url: &str, key: &str) -> Result<Value, String> {
    let mut req = ag.get(url);
    if !key.is_empty() {
        req = req.header("Authorization", &format!("Bearer {key}"));
    }
    let mut resp = req.call().map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    if status >= 400 {
        return Err(format!("HTTP {status}: {}", short(&body, 200)));
    }
    serde_json::from_str(&body).map_err(|e| format!("not JSON ({e})"))
}

pub fn post_json(ag: &ureq::Agent, url: &str, key: &str, body: &Value) -> Result<(u16, Value), String> {
    let mut req = ag.post(url).header("Content-Type", "application/json");
    if !key.is_empty() {
        req = req.header("Authorization", &format!("Bearer {key}"));
    }
    let mut resp = req.send(serde_json::to_vec(body).unwrap()).map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let text = resp.body_mut().read_to_string().map_err(|e| e.to_string())?;
    let v = serde_json::from_str(&text).unwrap_or(Value::String(text));
    Ok((status, v))
}

pub fn short(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n).collect::<String>()) }
}

pub fn list_models(base: &str, key: &str, timeout: Duration) -> Result<Vec<String>, String> {
    let v = get_json(&agent(Some(timeout)), &url(base, "models"), key)?;
    let arr = v.get("data").or_else(|| v.get("models")).and_then(|d| d.as_array()).ok_or("no model list in the reply")?;
    let mut out: Vec<String> = arr
        .iter()
        .filter_map(|m| m.get("id").or_else(|| m.get("name")).and_then(|i| i.as_str()))
        .map(|s| s.trim_start_matches("models/").to_string())
        .filter(|id| is_chat_model(id))
        .collect();
    out.sort();
    out.dedup();
    Ok(out)
}

fn is_chat_model(id: &str) -> bool {
    let l = id.to_lowercase();
    ![
        "embed", "whisper", "tts", "dall-e", "moderation", "audio", "transcribe", "image", "rerank", "davinci", "babbage", "realtime",
        "search", "imagen", "veo", "aqa", "guard",
    ]
    .iter()
    .any(|b| l.contains(b))
}

/// Pick a sensible default model: strong tool-calling coders first.
pub fn rank_model(id: &str) -> i32 {
    let l = id.to_lowercase();
    const PREF: &[&str] = &[
        "claude-sonnet", "claude-opus", "gpt-5", "gpt-4.1", "gemini-2.5-pro", "qwen3-coder", "gpt-oss", "devstral", "qwen2.5-coder",
        "kimi-k2", "glm-4", "deepseek-chat", "deepseek-v3", "qwen3", "llama-3.3", "llama3.3", "mistral-large", "codestral",
        "mistral-small", "gemini-2.5-flash", "gpt-4o", "llama-3.1", "llama3.1", "qwen2.5", "grok", "command-r", "llama", "mistral",
    ];
    let mut score = PREF.iter().position(|p| l.contains(p)).map(|i| 1000 - i as i32 * 10).unwrap_or(0);
    for bad in ["mini", "nano", "tiny", "0.5b", "1b", "1.5b", "3b", "vision", "preview", "lite", "instruct-awq"] {
        if l.contains(bad) {
            score -= 3;
        }
    }
    score
}

pub fn best_model(models: &[String]) -> Option<String> {
    models.iter().max_by_key(|m| (rank_model(m), std::cmp::Reverse(m.len()))).cloned()
}

// ------------------------------------------------------------------------------------------ discovery

#[derive(Clone, Debug)]
pub struct Found {
    pub id: String,
    pub base_url: String,
    pub models: Vec<String>,
    pub latency_ms: u64,
}

pub enum DiscoverEvent {
    Found(Found),
    Done,
}

/// Probe every local preset in parallel. Results arrive as they come in.
pub fn discover(ctx: egui::Context) -> Receiver<DiscoverEvent> {
    let (tx, rx) = channel();
    let locals: Vec<&Preset> = PRESETS.iter().filter(|p| p.local).collect();
    let n = locals.len();
    let done = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for p in locals {
        let tx = tx.clone();
        let ctx = ctx.clone();
        let done = done.clone();
        std::thread::spawn(move || {
            let t = Instant::now();
            if let Ok(models) = list_models(p.base_url, "", Duration::from_millis(1500)) {
                let _ = tx.send(DiscoverEvent::Found(Found {
                    id: p.id.into(),
                    base_url: p.base_url.into(),
                    models,
                    latency_ms: t.elapsed().as_millis() as u64,
                }));
            }
            if done.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 == n {
                let _ = tx.send(DiscoverEvent::Done);
            }
            ctx.request_repaint();
        });
    }
    rx
}

/// Cloud presets whose API key is set in the environment.
pub fn env_keys() -> Vec<&'static str> {
    PRESETS
        .iter()
        .filter(|p| !p.key_env.is_empty() && std::env::var(p.key_env).is_ok_and(|k| !k.trim().is_empty()))
        .map(|p| p.id)
        .collect()
}

// ------------------------------------------------------------------------------------------ auto-config

#[derive(Debug, Clone)]
pub enum ConfigStep {
    Models(Vec<String>, String),
    Testing(String),
    Tools(bool, String),
    Failed(String),
}

/// Fetch the model list, choose a model, then check tool calling. Runs in the background.
pub fn auto_configure(ep: Endpoint, ctx: egui::Context) -> Receiver<ConfigStep> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let send = |s: ConfigStep| {
            let _ = tx.send(s);
            ctx.request_repaint();
        };
        let key = ep.key();
        if ep.needs_key() {
            send(ConfigStep::Failed(format!("Needs an API key{}", if ep.key_env.is_empty() { String::new() } else { format!(" (or set {})", ep.key_env) })));
            return;
        }
        let models = match list_models(&ep.base_url, &key, Duration::from_secs(12)) {
            Ok(m) if !m.is_empty() => m,
            Ok(_) => {
                send(ConfigStep::Failed("Connected, but the server lists no chat models. Load or pull a model first.".into()));
                return;
            }
            Err(e) => {
                send(ConfigStep::Failed(format!("Can't reach {}: {e}", ep.base_url)));
                return;
            }
        };
        let model = if models.contains(&ep.model) { ep.model.clone() } else { best_model(&models).unwrap_or_default() };
        send(ConfigStep::Models(models, model.clone()));
        send(ConfigStep::Testing(model.clone()));
        let (ok, note) = probe_tools(&ep, &key, &model);
        send(ConfigStep::Tools(ok, note));
    });
    rx
}

/// Does this model do OpenAI-style function calling? Ollama reports it directly; elsewhere ask once.
pub fn probe_tools(ep: &Endpoint, key: &str, model: &str) -> (bool, String) {
    if ep.id == "ollama" {
        let root = ep.base_url.trim_end_matches('/').trim_end_matches("/v1");
        if let Ok((200, v)) = post_json(&agent(Some(Duration::from_secs(10))), &format!("{root}/api/show"), "", &json!({"model": model})) {
            if let Some(caps) = v.get("capabilities").and_then(|c| c.as_array()) {
                let ok = caps.iter().any(|c| c == "tools");
                return (ok, if ok { "Model supports tools".into() } else { "This model has no tool support: chat only".into() });
            }
        }
    }
    let body = json!({
        "model": model,
        "messages": [
            {"role": "system", "content": "You are a test harness. Always answer by calling a tool."},
            {"role": "user", "content": "Call the ping tool with ok=true."}
        ],
        "tools": [{"type": "function", "function": {"name": "ping", "description": "Health check", "parameters": {"type": "object", "properties": {"ok": {"type": "boolean"}}, "required": ["ok"]}}}],
        "max_tokens": 200,
        "stream": false
    });
    // a local server may need to load the model first: be patient
    match post_json(&agent(Some(Duration::from_secs(180))), &url(&ep.base_url, "chat/completions"), key, &body) {
        Ok((200, v)) => {
            let msg = &v["choices"][0]["message"];
            let called = msg.get("tool_calls").and_then(|t| t.as_array()).is_some_and(|a| !a.is_empty());
            if called {
                (true, "Tool calling works".into())
            } else {
                (false, "The model answered without calling the tool: chat only".into())
            }
        }
        Ok((status, v)) => {
            let m = v.get("error").and_then(|e| e.get("message").or(Some(e))).map(|e| e.to_string()).unwrap_or_else(|| v.to_string());
            (false, format!("HTTP {status}: {}", short(&m, 160)))
        }
        Err(e) => (false, short(&e, 160)),
    }
}

/// HTTP client for streamed chat: no total limit, but a stream that goes quiet for 5 minutes is dropped.
pub fn stream_agent() -> ureq::Agent {
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_connect(Some(Duration::from_secs(8)))
        .timeout_per_read(Some(Duration::from_secs(300)))
        .http_status_as_error(false)
        .build()
        .into()
}
