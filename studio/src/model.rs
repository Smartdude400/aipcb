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
    /// Holes and cutouts per outline (same order as `outline`).
    #[serde(default)]
    pub holes: Vec<Vec<Vec<P>>>,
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

impl Footprint {
    /// A mounting hole drawn from BOARD holes (MH1..): not a part, not in the BOM.
    pub fn is_hole(&self) -> bool {
        self.fields.get("aipcb").is_some_and(|v| v == "hole")
    }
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
    /// Holes of each fill polygon (fills are exported unfractured since this version; empty for older view.json).
    pub holes: Vec<Vec<Vec<P>>>,
    pub outline: Vec<P>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Graphic {
    pub layer: String,
    pub w: f32,
    pub pts: Vec<P>,
    #[serde(default)]
    pub fill: bool,
}

// ---------------------------------------------------------------- power analysis (tools/power.py)

/// build/<board>/power.json: current through the copper of every rail, IR drop, heating.
#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Power {
    pub copper_um: f32,
    pub rails: Vec<PowerRail>,
    pub tracks: Vec<PowerTrack>,
    pub vias: Vec<PowerVia>,
    pub parts: Vec<PowerPart>,
    /// "F" / "B" -> current-density image of the pours
    pub heat: BTreeMap<String, HeatMap>,
    /// "F" / "B" -> sample points in the pours: [x, y, ux, uy, A/mm2, net]
    pub flow: BTreeMap<String, Vec<(f32, f32, f32, f32, f32, String)>>,
    pub findings: Vec<PowerFinding>,
    pub jmax: f32,
    pub assumed: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct PowerRail {
    pub net: String,
    pub v: Option<f32>,
    pub sources: Vec<String>,
    pub current: f32,
    pub loads: Vec<PowerLoad>,
    pub max_drop_mv: f32,
    pub worst_load: Option<String>,
    pub loss_w: f32,
    pub ground: bool,
    pub assumed: Vec<String>,
    pub unreached: Vec<String>,
    pub note: Option<String>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct PowerLoad {
    #[serde(rename = "ref")]
    pub reference: String,
    pub a: f32,
    pub assumed: bool,
    pub drop_mv: f32,
    pub pct: Option<f32>,
    pub at: Option<P>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct PowerTrack {
    pub net: String,
    pub layer: String,
    pub w: f32,
    /// current flows from a to b
    pub a: P,
    pub b: P,
    pub i: f32,
    pub j: f32,
    pub dt: f32,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct PowerVia {
    pub net: String,
    pub pos: P,
    pub i: f32,
    pub dt: f32,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct PowerPart {
    #[serde(rename = "ref")]
    pub reference: String,
    pub p_w: f32,
    pub tj: f32,
    pub linear: bool,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct HeatMap {
    pub png: String,
    pub origin: P,
    pub h: f32,
    pub w: u32,
    pub hgt: u32,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct PowerFinding {
    pub severity: String,
    pub net: String,
    pub refs: Vec<String>,
    pub pos: Option<P>,
    pub what: String,
}

impl Power {
    pub fn count(&self, sev: &str) -> usize {
        self.findings.iter().filter(|f| f.severity == sev).count()
    }
    /// The supply rails (not ground) that carry current.
    pub fn supply(&self) -> impl Iterator<Item = &PowerRail> {
        self.rails.iter().filter(|r| !r.ground)
    }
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

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Erc {
    pub errors: usize,
    pub warnings: usize,
    /// Every ERC message (build.py keeps them since this version).
    pub messages: Vec<ErcMsg>,
    /// The "Unconnected pin" warnings: check.py --strict refuses them.
    pub unconnected: Vec<String>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct ErcMsg {
    pub level: String,
    pub message: String,
}

/// build/<board>/build_status.json, written by every build.py run (from Studio, the AI or a terminal).
#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct BuildStatus {
    pub ok: bool,
    pub message: String,
    /// Line in the circuit file, when the error happened there.
    pub line: Option<usize>,
}

/// Natural order for references and names: C2 before C10.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    fn split(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.chars() {
            let d = c.is_ascii_digit();
            match out.last_mut() {
                Some((ld, t)) if *ld == d => t.push(c),
                _ => out.push((d, c.to_string())),
            }
        }
        out
    }
    let (x, y) = (split(a), split(b));
    for ((dx, tx), (dy, ty)) in x.iter().zip(y.iter()) {
        let o = if *dx && *dy {
            tx.trim_start_matches('0').len().cmp(&ty.trim_start_matches('0').len()).then_with(|| tx.trim_start_matches('0').cmp(ty.trim_start_matches('0')))
        } else {
            tx.to_lowercase().cmp(&ty.to_lowercase())
        };
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    x.len().cmp(&y.len())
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
    pub power: PathBuf,
    pub netlist: PathBuf,
    pub schematic: PathBuf,
    pub render_dir: PathBuf,
    pub status: PathBuf,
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
            power: b.join("power.json"),
            netlist: b.join("netlist.json"),
            schematic: b.join("schematic").join(format!("{name}.svg")),
            render_dir: b.join("render"),
            status: b.join("build_status.json"),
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
    let text = std::fs::read_to_string(&src.circuit).map_err(|e| format!("Reading the circuit failed: {e}"))?;
    // the copy says where it came from, so its card doesn't look like the original
    let text = match text.trim_start().strip_prefix("\"\"\"") {
        Some(rest) => format!("\"\"\"Copy of {from}: {}", rest.trim_start()),
        None => format!("\"\"\"Copy of {from}.\"\"\"\n{text}"),
    };
    std::fs::write(&dst.circuit, text).map_err(|e| format!("Writing the copy failed: {e}"))?;
    if src.pcb.exists() {
        if let Some(d) = dst.pcb.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::copy(&src.pcb, &dst.pcb).map_err(|e| format!("Copying the board failed: {e}"))?;
    }
    Ok(())
}

/// Rename a project: its circuit file, board folder and the KiCad files in it. Build outputs are dropped (the next
/// build makes them again).
pub fn rename_project(root: &Path, from: &str, to: &str) -> Result<(), String> {
    valid_name(to)?;
    check_free(root, to)?;
    let src = BoardFiles::new(root, from);
    let dst = BoardFiles::new(root, to);
    if !src.circuit.exists() {
        return Err(format!("{from} has no circuit file"));
    }
    let old_dir = root.join("boards").join(from);
    let new_dir = root.join("boards").join(to);
    if old_dir.exists() {
        std::fs::rename(&old_dir, &new_dir).map_err(|e| format!("Renaming the board folder failed (is it open in KiCad?): {e}"))?;
        for ext in ["kicad_pcb", "kicad_pro", "kicad_prl", "kicad_dru"] {
            let f = new_dir.join(format!("{from}.{ext}"));
            if f.exists() {
                std::fs::rename(&f, new_dir.join(format!("{to}.{ext}"))).map_err(|e| e.to_string())?;
            }
        }
    }
    std::fs::rename(&src.circuit, &dst.circuit).map_err(|e| format!("Renaming the circuit failed: {e}"))?;
    let _ = std::fs::remove_dir_all(root.join("build").join(from));
    Ok(())
}

/// Move a project's circuit, board folder and build outputs to the Recycle Bin.
pub fn delete_project(root: &Path, name: &str) -> Result<(), String> {
    valid_name(name)?;
    let f = BoardFiles::new(root, name);
    for p in [f.circuit.clone(), root.join("boards").join(name), root.join("build").join(name)] {
        if p.exists() {
            recycle(&p)?;
        }
    }
    Ok(())
}

/// Send a file or folder to the Windows Recycle Bin (the path goes in an environment variable, never in the command).
pub fn recycle(path: &Path) -> Result<(), String> {
    let script = "Add-Type -AssemblyName Microsoft.VisualBasic; $p = $env:AIPCB_RECYCLE; \
        if (Test-Path -LiteralPath $p -PathType Container) { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($p, 'OnlyErrorDialogs', 'SendToRecycleBin') } \
        else { [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p, 'OnlyErrorDialogs', 'SendToRecycleBin') }";
    let mut cmd = std::process::Command::new("powershell");
    cmd.args(["-NoProfile", "-NonInteractive", "-Command", script]).env("AIPCB_RECYCLE", path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // no console window
    }
    let out = cmd.output().map_err(|e| format!("Could not start PowerShell: {e}"))?;
    if !out.status.success() || path.exists() {
        return Err(format!("Could not move {} to the Recycle Bin: {}", path.display(), String::from_utf8_lossy(&out.stderr).trim()));
    }
    Ok(())
}

// ------------------------------------------------------------------------------------ AI undo history

/// A copy of a board's source files (circuit, board, project) taken before an AI run, in
/// build/<board>/history/<millis>/. Restoring swaps it with the current files, so pressing Undo again redoes.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub dir: PathBuf,
    pub label: String,
}

const SNAP_FILES: [&str; 3] = ["circuit.py", "board.kicad_pcb", "board.kicad_pro"];
const SNAP_KEEP: usize = 20;

fn snap_targets(root: &Path, board: &str) -> [PathBuf; 3] {
    let f = BoardFiles::new(root, board);
    [f.circuit, f.pcb, f.pro]
}

fn history_dir(root: &Path, board: &str) -> PathBuf {
    root.join("build").join(board).join("history")
}

/// Line diff of two texts: ('=', line) unchanged, ('-', line) removed, ('+', line) added. Common head and tail are
/// trimmed first, then an LCS table over the middle (circuit files are small).
pub fn line_diff(a: &str, b: &str) -> Vec<(char, String)> {
    let (a, b): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (am, bm) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let mut out: Vec<(char, String)> = a[..head].iter().map(|l| ('=', l.to_string())).collect();
    if am.len() * bm.len() > 4_000_000 {
        out.extend(am.iter().map(|l| ('-', l.to_string())));
        out.extend(bm.iter().map(|l| ('+', l.to_string())));
    } else {
        let (n, m) = (am.len(), bm.len());
        let mut t = vec![0u32; (n + 1) * (m + 1)];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                t[i * (m + 1) + j] = if am[i] == bm[j] { t[(i + 1) * (m + 1) + j + 1] + 1 } else { t[(i + 1) * (m + 1) + j].max(t[i * (m + 1) + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n || j < m {
            if i < n && j < m && am[i] == bm[j] {
                out.push(('=', am[i].to_string()));
                i += 1;
                j += 1;
            } else if i < n && (j == m || t[(i + 1) * (m + 1) + j] >= t[i * (m + 1) + j + 1]) {
                out.push(('-', am[i].to_string())); // removals first, as diffs usually show them
                i += 1;
            } else {
                out.push(('+', bm[j].to_string()));
                j += 1;
            }
        }
    }
    out.extend(a[a.len() - tail..].iter().map(|l| ('=', l.to_string())));
    out
}

/// References whose position or rotation differs between two .kicad_pcb texts.
pub fn moved_parts(old: &str, new: &str) -> Vec<String> {
    fn places(s: &str) -> std::collections::HashMap<String, String> {
        let mut m = std::collections::HashMap::new();
        for block in s.split("\n\t(footprint ").skip(1) {
            let at = block.find("(at ").map(|i| block[i..].split(')').next().unwrap_or("").to_string()).unwrap_or_default();
            const KEY: &str = "(property \"Reference\" \"";
            if let Some(i) = block.find(KEY) {
                let r = block[i + KEY.len()..].split('"').next().unwrap_or("").to_string();
                m.insert(r, at);
            }
        }
        m
    }
    let (a, b) = (places(old), places(new));
    let mut v: Vec<String> = b.iter().filter(|(r, at)| a.get(*r).is_some_and(|x| x != *at)).map(|(r, _)| r.clone()).collect();
    v.sort_by(|x, y| natural_cmp(x, y));
    v
}

/// Save the board's files before the AI changes them. None when the board has no files yet.
pub fn snapshot(root: &Path, board: &str, label: &str) -> Option<PathBuf> {
    let targets = snap_targets(root, board);
    if !targets[0].exists() {
        return None;
    }
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let dir = history_dir(root, board).join(ms.to_string());
    std::fs::create_dir_all(&dir).ok()?;
    for (src, name) in targets.iter().zip(SNAP_FILES) {
        if src.exists() {
            std::fs::copy(src, dir.join(name)).ok()?;
        }
    }
    std::fs::write(dir.join("label.txt"), label).ok()?;
    let all = snapshots(root, board);
    for old in all.iter().skip(SNAP_KEEP) {
        let _ = std::fs::remove_dir_all(&old.dir);
    }
    Some(dir)
}

/// Newest first.
pub fn snapshots(root: &Path, board: &str) -> Vec<Snapshot> {
    let mut v: Vec<(u128, Snapshot)> = std::fs::read_dir(history_dir(root, board))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let ms: u128 = e.file_name().to_string_lossy().parse().ok()?;
            let label = std::fs::read_to_string(e.path().join("label.txt")).unwrap_or_default();
            Some((ms, Snapshot { dir: e.path(), label }))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().map(|x| x.1).collect()
}

/// Did the board's files change since the snapshot?
pub fn snapshot_differs(root: &Path, board: &str, dir: &Path) -> bool {
    snap_targets(root, board).iter().zip(SNAP_FILES).any(|(cur, name)| std::fs::read(cur).ok() != std::fs::read(dir.join(name)).ok())
}

/// Put the snapshot's files back and keep the current ones in their place (Undo twice = Redo).
pub fn restore_snapshot(root: &Path, board: &str, snap: &Snapshot) -> Result<String, String> {
    let targets = snap_targets(root, board);
    let current: Vec<Option<Vec<u8>>> = targets.iter().map(|t| std::fs::read(t).ok()).collect();
    for (t, name) in targets.iter().zip(SNAP_FILES) {
        match std::fs::read(snap.dir.join(name)) {
            Ok(bytes) => std::fs::write(t, bytes).map_err(|e| format!("{}: {e}", t.display()))?,
            Err(_) => {
                let _ = std::fs::remove_file(t); // the file didn't exist before the AI run
            }
        }
    }
    for (cur, name) in current.into_iter().zip(SNAP_FILES) {
        match cur {
            Some(bytes) => std::fs::write(snap.dir.join(name), bytes).map_err(|e| e.to_string())?,
            None => {
                let _ = std::fs::remove_file(snap.dir.join(name));
            }
        }
    }
    let label = match snap.label.strip_prefix("Redo: ") {
        Some(l) => l.to_string(),
        None => format!("Redo: {}", snap.label),
    };
    std::fs::write(snap.dir.join("label.txt"), &label).map_err(|e| e.to_string())?;
    Ok(label)
}

#[cfg(test)]
mod diff_tests {
    use super::*;
    #[test]
    fn line_diff_and_moved_parts() {
        let d = line_diff("a
b
c
d", "a
B
c
d
e");
        assert_eq!(d.iter().map(|x| x.0).collect::<String>(), "=-+==+");
        let added: Vec<&str> = d.iter().filter(|x| x.0 == '+').map(|x| x.1.as_str()).collect();
        assert_eq!(added, ["B", "e"]);
        let old = "(kicad_pcb
	(footprint \"R\"
		(at 10 20)
		(property \"Reference\" \"R1\")
	)
	(footprint \"C\"
		(at 5 5)
		(property \"Reference\" \"C1\")
	)";
        let new = old.replace("(at 10 20)", "(at 11 20)");
        assert_eq!(moved_parts(old, &new), ["R1"]);
    }
}

#[cfg(test)]
mod project_tests {
    use super::*;
    #[test]
    fn rename_moves_circuit_board_and_kicad_files() {
        let root = std::env::temp_dir().join(format!("aipcb_rename_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("circuits")).unwrap();
        std::fs::create_dir_all(root.join("boards/a1")).unwrap();
        std::fs::create_dir_all(root.join("build/a1")).unwrap();
        std::fs::write(root.join("circuits/a1.py"), "x").unwrap();
        std::fs::write(root.join("boards/a1/a1.kicad_pcb"), "p").unwrap();
        std::fs::write(root.join("boards/a1/a1.kicad_pro"), "j").unwrap();
        rename_project(&root, "a1", "b2").unwrap();
        assert!(root.join("circuits/b2.py").exists() && !root.join("circuits/a1.py").exists());
        assert!(root.join("boards/b2/b2.kicad_pcb").exists() && root.join("boards/b2/b2.kicad_pro").exists());
        assert!(!root.join("build/a1").exists());
        assert!(rename_project(&root, "b2", "bad name").is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    #[ignore] // touches the real Recycle Bin: cargo test -- --ignored
    fn delete_goes_to_recycle_bin() {
        let root = std::env::temp_dir().join(format!("aipcb_delete_{}", std::process::id()));
        std::fs::create_dir_all(root.join("circuits")).unwrap();
        std::fs::create_dir_all(root.join("boards/zz_del")).unwrap();
        std::fs::write(root.join("circuits/zz_del.py"), "x").unwrap();
        delete_project(&root, "zz_del").unwrap();
        assert!(!root.join("circuits/zz_del.py").exists() && !root.join("boards/zz_del").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod natural_tests {
    use super::natural_cmp;
    #[test]
    fn orders_numbers_by_value() {
        let mut v = vec!["C10", "C2", "C1", "R1", "C20", "U1", "c3"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["C1", "C2", "c3", "C10", "C20", "R1", "U1"]);
    }
}

#[cfg(test)]
mod undo_tests {
    use super::*;

    #[test]
    fn snapshot_restore_and_redo() {
        let root = std::env::temp_dir().join(format!("aipcb_undo_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let f = BoardFiles::new(&root, "b");
        std::fs::create_dir_all(f.circuit.parent().unwrap()).unwrap();
        std::fs::create_dir_all(f.pcb.parent().unwrap()).unwrap();
        std::fs::write(&f.circuit, "v1").unwrap();
        std::fs::write(&f.pcb, "pcb1").unwrap();
        let dir = snapshot(&root, "b", "make it blue").unwrap();
        assert!(!snapshot_differs(&root, "b", &dir));
        std::fs::write(&f.circuit, "v2").unwrap();
        std::fs::write(&f.pro, "pro2").unwrap(); // a file the AI created
        assert!(snapshot_differs(&root, "b", &dir));
        let s = snapshots(&root, "b").remove(0);
        assert_eq!(restore_snapshot(&root, "b", &s).unwrap(), "Redo: make it blue");
        assert_eq!(std::fs::read_to_string(&f.circuit).unwrap(), "v1");
        assert!(!f.pro.exists());
        let s = snapshots(&root, "b").remove(0);
        assert_eq!(restore_snapshot(&root, "b", &s).unwrap(), "make it blue");
        assert_eq!(std::fs::read_to_string(&f.circuit).unwrap(), "v2");
        assert_eq!(std::fs::read_to_string(&f.pro).unwrap(), "pro2");
        let _ = std::fs::remove_dir_all(&root);
    }
}
