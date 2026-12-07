//! Data files produced by the Python pipeline (see tools/): view.json, drc.json, netlist.json.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub type P = [f32; 2];

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct View {
    pub name: String,
    pub bbox: [f32; 4],
    pub outline: Vec<Vec<P>>,
    pub footprints: Vec<Footprint>,
    pub tracks: Vec<Track>,
    pub vias: Vec<Via>,
    pub zones: Vec<Zone>,
    pub graphics: Vec<Graphic>,
    pub nets: Vec<String>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Footprint {
    #[serde(rename = "ref")]
    pub reference: String,
    pub value: String,
    pub footprint: String,
    pub description: String,
    pub side: String,
    pub pos: P,
    pub rot: f32,
    pub dnp: bool,
    pub fields: BTreeMap<String, String>,
    pub bbox: [f32; 4],
    pub courtyard: Vec<P>,
    pub ref_pos: P,
    pub ref_size: f32,
    pub ref_visible: bool,
    pub pads: Vec<Pad>,
    pub graphics: Vec<Graphic>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Pad {
    pub num: String,
    pub net: String,
    pub layers: String,
    pub poly: Vec<P>,
    pub pos: P,
    pub drill: f32,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Track {
    pub layer: String,
    pub net: String,
    pub w: f32,
    pub pts: Vec<P>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Via {
    pub pos: P,
    pub d: f32,
    pub drill: f32,
    pub net: String,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Zone {
    pub layer: String,
    pub net: String,
    pub name: String,
    pub polys: Vec<Vec<P>>,
    pub outline: Vec<P>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Graphic {
    pub layer: String,
    pub w: f32,
    pub pts: Vec<P>,
}

// ---------------------------------------------------------------- DRC report (kicad-cli json)

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Drc {
    pub violations: Vec<Violation>,
    pub unconnected_items: Vec<Violation>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Violation {
    #[serde(rename = "type")]
    pub kind: String,
    pub description: String,
    pub severity: String,
    pub items: Vec<DrcItem>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct DrcItem {
    pub description: String,
    pub pos: Option<XY>,
}

#[derive(Deserialize, Clone, Default, Debug, Copy)]
#[serde(default)]
pub struct XY {
    pub x: f32,
    pub y: f32,
}

impl Violation {
    /// Reference designators mentioned in the item descriptions ("Pad 1 [GND] of U1 on F.Cu", "Footprint C2").
    pub fn refs(&self) -> Vec<String> {
        let mut out = Vec::new();
        for it in &self.items {
            let d = &it.description;
            for marker in [" of ", "Footprint "] {
                if let Some(i) = d.find(marker) {
                    let tok: String = d[i + marker.len()..]
                        .chars()
                        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                        .collect();
                    if !tok.is_empty() && !out.contains(&tok) {
                        out.push(tok);
                    }
                }
            }
        }
        out
    }
    pub fn first_pos(&self) -> Option<P> {
        self.items.iter().find_map(|i| i.pos.map(|p| [p.x, p.y]))
    }
    pub fn net(&self) -> Option<String> {
        self.items.iter().find_map(|i| {
            let d = &i.description;
            let a = d.find('[')?;
            let b = d[a..].find(']')?;
            Some(d[a + 1..a + b].to_string())
        })
    }
}

impl Drc {
    pub fn count(&self, sev: &str) -> usize {
        self.violations.iter().filter(|v| v.severity == sev).count()
    }
}

// ---------------------------------------------------------------- netlist.json (from tools/build.py)

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Netlist {
    pub parts: Vec<NetPart>,
    pub erc: Erc,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct NetPart {
    #[serde(rename = "ref")]
    pub reference: String,
    pub symbol: String,
    pub value: String,
    pub lcsc: String,
    pub mpn: String,
}

#[derive(Deserialize, Clone, Default, Debug, Copy)]
#[serde(default)]
pub struct Erc {
    pub errors: usize,
    pub warnings: usize,
}

// ---------------------------------------------------------------- loading helpers

pub fn load_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn mtime(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Paths of one board inside the project.
#[derive(Clone, Debug)]
pub struct BoardFiles {
    #[allow(dead_code)]
    pub circuit: PathBuf,
    pub pcb: PathBuf,
    pub pro: PathBuf,
    pub view: PathBuf,
    pub drc: PathBuf,
    pub netlist: PathBuf,
    pub schematic: PathBuf,
    pub render_dir: PathBuf,
}

impl BoardFiles {
    pub fn new(root: &Path, name: &str) -> Self {
        let b = root.join("build").join(name);
        Self {
            circuit: root.join("circuits").join(format!("{name}.py")),
            pcb: root.join("boards").join(name).join(format!("{name}.kicad_pcb")),
            pro: root.join("boards").join(name).join(format!("{name}.kicad_pro")),
            view: b.join("view.json"),
            drc: b.join("drc.json"),
            netlist: b.join("netlist.json"),
            schematic: b.join("schematic").join(format!("{name}.svg")),
            render_dir: b.join("render"),
        }
    }
}

pub fn list_boards(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(root.join("circuits"))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let p = e.path();
                    (p.extension()? == "py").then(|| p.file_stem().unwrap_or_default().to_string_lossy().to_string())
                })
                .filter(|n| !n.starts_with('_'))
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

// ---------------------------------------------------------------- projects (one board = one project)

/// What the Home screen shows about a project, read from its circuit file and build outputs.
#[derive(Clone, Debug, Default)]
pub struct ProjectInfo {
    pub name: String,
    /// First line of the circuit file's docstring.
    pub title: String,
    pub modified: Option<std::time::SystemTime>,
    pub parts: usize,
    pub nets: usize,
    pub size: Option<(f32, f32)>,
    /// (errors, warnings, unrouted) from the last DRC, if one ran.
    pub drc: Option<(usize, usize, usize)>,
    pub erc_errors: usize,
    pub built: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct NetlistSummary {
    parts: Vec<serde_json::Value>,
    nets: Vec<String>,
    board: Option<BoardSize>,
    erc: Erc,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct BoardSize {
    width: f32,
    height: f32,
}

/// The first line of a Python module docstring.
pub fn docstring_title(src: &str) -> String {
    let t = src.trim_start();
    for q in ["\"\"\"", "'''"] {
        if let Some(rest) = t.strip_prefix(q) {
            return rest.lines().next().unwrap_or("").trim().trim_end_matches(q).trim().to_string();
        }
    }
    String::new()
}

pub fn scan_projects(root: &Path) -> Vec<ProjectInfo> {
    let mut out: Vec<ProjectInfo> = list_boards(root)
        .into_iter()
        .map(|name| {
            let f = BoardFiles::new(root, &name);
            let src = std::fs::read_to_string(&f.circuit).unwrap_or_default();
            let modified = [mtime(&f.circuit), mtime(&f.pcb), mtime(&f.view)].into_iter().flatten().max();
            let mut p = ProjectInfo { title: docstring_title(&src), modified, ..Default::default() };
            if let Some(n) = load_json::<NetlistSummary>(&f.netlist) {
                p.parts = n.parts.len();
                p.nets = n.nets.len();
                p.erc_errors = n.erc.errors;
                p.size = n.board.map(|b| (b.width, b.height));
                p.built = true;
            }
            if let Some(d) = load_json::<Drc>(&f.drc) {
                p.drc = Some((d.count("error"), d.count("warning"), d.unconnected_items.len()));
            }
            p.name = name;
            p
        })
        .collect();
    out.sort_by(|a, b| b.modified.cmp(&a.modified));
    out
}

/// A valid project name: lowercase letters, digits and underscores, starting with a letter.
pub fn valid_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("Give the project a name.".into());
    }
    if !name.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
        return Err("Start the name with a letter (a-z).".into());
    }
    if !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return Err("Use only a-z, 0-9 and _ (it becomes the file name).".into());
    }
    if name.len() > 40 {
        return Err("Keep the name under 40 characters.".into());
    }
    Ok(())
}

/// A project name from free text: "USB-C 5V power board" -> "usb_c_5v_power_board".
pub fn slugify(text: &str) -> String {
    const SKIP: &[&str] = &["a", "an", "the", "with", "and", "for", "to", "of", "make", "build", "design", "create", "me", "i", "want", "please", "that", "on"];
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(|w| w.to_ascii_lowercase())
        .filter(|w| !w.is_empty() && !SKIP.contains(&w.as_str()))
        .take(4)
        .collect();
    let mut s = words.join("_");
    if !s.chars().next().is_some_and(|c| c.is_ascii_lowercase()) {
        s = format!("board_{s}").trim_end_matches('_').to_string();
    }
    s.chars().take(32).collect::<String>().trim_end_matches('_').to_string()
}

/// `base`, or `base_2`, `base_3`, ... whichever is not taken yet.
pub fn unique_name(root: &Path, base: &str) -> String {
    let taken = |n: &str| root.join("circuits").join(format!("{n}.py")).exists() || root.join("boards").join(n).exists();
    if !taken(base) {
        return base.to_string();
    }
    (2..).map(|i| format!("{base}_{i}")).find(|n| !taken(n)).unwrap()
}

fn check_free(root: &Path, name: &str) -> Result<(), String> {
    valid_name(name)?;
    if root.join("circuits").join(format!("{name}.py")).exists() || root.join("boards").join(name).exists() {
        return Err(format!("A project named {name} already exists."));
    }
    Ok(())
}

/// Writes circuits/<name>.py: an empty SKiDL circuit with a board outline, ready to build.
pub fn create_project(root: &Path, name: &str, width: f32, height: f32, description: &str) -> Result<PathBuf, String> {
    check_free(root, name)?;
    let title = description.lines().next().unwrap_or("").trim();
    let title = if title.is_empty() { format!("{name}: new board.") } else { title.replace("\"\"\"", "'''") };
    let rest: String = description.lines().skip(1).collect::<Vec<_>>().join("\n").replace("\"\"\"", "'''");
    let doc = if rest.trim().is_empty() { title } else { format!("{title}\n\n{}", rest.trim()) };
    let src = format!(
        "\"\"\"{doc}\n\"\"\"\n\nfrom skidl import POWER, Net, Part  # noqa: F401\n\n\
         BOARD = {{\"width\": {width}, \"height\": {height}}}  # mm\n\n\
         # mm from board top-left: [x, y, rotation_deg, side]\n\
         PLACEMENT = {{}}\n\n\
         # Nets, for example:\n\
         # gnd = Net(\"GND\")\n\
         # gnd.drive = POWER\n\n\
         # Parts, for example:\n\
         # r1 = Part(\"Device\", \"R\", value=\"10k\", footprint=\"Resistor_SMD:R_0603_1608Metric\", lcsc=\"C25804\")\n\n\
         # Connections, for example:\n\
         # gnd += r1[2]\n"
    );
    let path = root.join("circuits").join(format!("{name}.py"));
    std::fs::create_dir_all(root.join("circuits")).map_err(|e| e.to_string())?;
    std::fs::write(&path, src).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Copies a project: the circuit file and the board layout (placement and routing). Build it afterwards.
pub fn duplicate_project(root: &Path, from: &str, to: &str) -> Result<(), String> {
    check_free(root, to)?;
    let src = BoardFiles::new(root, from);
    let dst = BoardFiles::new(root, to);
    std::fs::copy(&src.circuit, &dst.circuit).map_err(|e| format!("Copying the circuit failed: {e}"))?;
    if src.pcb.exists() {
        if let Some(d) = dst.pcb.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::copy(&src.pcb, &dst.pcb).map_err(|e| format!("Copying the board failed: {e}"))?;
    }
    Ok(())
}
