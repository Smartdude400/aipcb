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
