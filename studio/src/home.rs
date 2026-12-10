//! Home screen, shown at startup and from the logo: create or open projects, start from a template, settings.
//! A project is one board: circuits/<name>.py plus boards/<name>/ and build/<name>/.

use super::*;
use crate::canvas::Tess;
use crate::model::ProjectInfo;

const REPO: &str = "Smartdude400/aipcb";
const SITE: &str = "https://smartdude400.github.io/aipcb/";
const NAV_W: f32 = 236.0;
const CONTENT_MAX: f32 = 1180.0;

#[derive(PartialEq, Clone, Copy, Debug)]
pub(super) enum Page {
    Home,
    Projects,
    Templates,
    Settings,
}

#[derive(PartialEq, Clone)]
pub(super) enum Start {
    Blank,
    Copy(String),
    Ai,
}

/// State of the "New project" dialog.
pub(super) struct NewProject {
    pub name: String,
    pub name_edited: bool,
    pub start: Start,
    pub desc: String,
    pub w: f32,
    pub h: f32,
    pub error: String,
}

impl NewProject {
    pub fn new(start: Start) -> Self {
        Self { name: String::new(), name_edited: false, start, desc: String::new(), w: 50.0, h: 40.0, error: String::new() }
    }
}

/// A tool the pipeline needs, as found on this computer.
#[derive(Clone)]
pub(super) struct ToolStatus {
    pub name: &'static str,
    /// Key in aipcb.local.json / environment variable.
    pub key: &'static str,
    pub path: String,
    pub version: Option<String>,
    pub why: &'static str,
    pub required: bool,
}

pub(super) enum Update {
    Idle,
    Checking,
    Latest(String),
    Newer(String, String),
    Failed(String),
}

/// Board ideas for the AI: title, subtitle, prompt.
pub(super) const IDEAS: [(&str, &str, &str); 6] = [
    ("USB-C power board", "5 V from USB-C to a 3.3 V rail", "A small board that takes 5 V from a USB-C connector (with the 5.1k CC pull-down resistors), regulates it to 3.3 V with an LDO, has a power LED, and a 4-pin header with 5V, 3V3 and GND."),
    ("ESP32-C3 sensor board", "Wi-Fi microcontroller with I2C", "An ESP32-C3-MINI-1 module board powered from USB-C: 3.3 V regulator, BOOT and RESET buttons, a status LED, and a 4-pin I2C header (3V3, GND, SDA, SCL) with pull-ups."),
    ("555 LED blinker", "Classic timer circuit, about 1 Hz", "An NE555 astable LED blinker at about 1 Hz, powered by 5 V from a 2-pin header, with a current-limiting resistor for the LED."),
    ("Li-ion charger", "TP4056 with battery protection", "A single-cell Li-ion charger: USB-C input, TP4056 charger set to 500 mA, DW01A + FS8205A protection, charge and done LEDs, and JST-PH connectors for the battery and the output."),
    ("RP2040 minimal board", "MCU, flash, crystal and USB", "A minimal RP2040 board: USB-C, 3.3 V LDO, W25Q16 QSPI flash, 12 MHz crystal, BOOTSEL and RUN buttons, and 2.54 mm headers with the GPIOs."),
    ("12 V to 5 V buck", "2 A switching regulator", "A 12 V to 5 V, 2 A buck converter with screw terminals for input and output, input and output capacitors and a power LED. Keep the switching loop small."),
];

/// What a click on the Home screen asks for. Applied after drawing, when `self` is free again.
enum Act {
    Open(String),
    NewDialog(Start),
    Duplicate(String),
    ShowFolder(String),
    Kicad(String),
    Page(Page),
    CreateAi,
    Idea(&'static str),
    OpenUrl(String),
    Explorer(PathBuf),
    Rename(String),
    Delete(String),
}

/// Rename or delete confirmation for a project.
pub(super) enum ProjectDialog {
    Rename { from: String, to: String, err: String },
    Delete { name: String, err: String },
}

/// The prompt that asks the AI to design a new board from a description.
pub(super) fn create_prompt(name: &str, w: f32, h: f32, desc: &str) -> String {
    format!(
        "Design a new board in circuits/{name}.py. The file exists as an empty SKiDL circuit with a {w} x {h} mm \
         outline; change BOARD if the design needs another size.\n\nWhat to build: {desc}\n\nSteps: pick real parts \
         with stock KiCad symbols and footprints (add LCSC numbers for JLCPCB assembly where you know them) and check \
         their pinouts; write the circuit with nets, parts, connections, BOARD and PLACEMENT (connectors on the edges, \
         decoupling capacitors next to their pins); run `uv run tools/build.py {name} --place` and fix any ERC \
         errors; then `uv run tools/autoroute.py {name} --pour GND` and `uv run tools/check.py {name}`, and fix what \
         it finds. Finish with a short summary: the blocks, the key parts, and anything I should check before ordering."
    )
}

impl Studio {
    // ================================================================== screen

    pub(super) fn home_screen(&mut self, ui: &mut egui::Ui, time: f64) {
        self.refresh_projects(false);
        let page = self.home.unwrap_or(Page::Home);
        let mut acts: Vec<Act> = Vec::new();
        egui::Panel::left("home_nav")
            .exact_size(NAV_W)
            .resizable(false)
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(Margin { left: 14, right: 14, top: 16, bottom: 14 }))
            .show(ui, |ui| self.home_nav(ui, page, time, &mut acts));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt(("home_scroll", page as u8)).auto_shrink([false, false]).show(ui, |ui| {
                let full = ui.available_width();
                let w = (full - 64.0).min(CONTENT_MAX);
                let pad = ((full - w) / 2.0).max(24.0);
                ui.add_space(30.0);
                ui.horizontal(|ui| {
                    ui.add_space(pad);
                    ui.vertical(|ui| {
                        ui.set_width(w);
                        match page {
                            Page::Home => self.page_home(ui, time, &mut acts),
                            Page::Projects => self.page_projects(ui, &mut acts),
                            Page::Templates => self.page_templates(ui, &mut acts),
                            Page::Settings => self.page_settings(ui, time, &mut acts),
                        }
                    });
                });
                ui.add_space(40.0);
            });
        });
        for a in acts {
            self.home_act(a);
        }
    }

    fn home_act(&mut self, a: Act) {
        match a {
            Act::Open(name) => self.open_project(&name),
            Act::NewDialog(start) => {
                let mut np = NewProject::new(start.clone());
                if let Start::Copy(from) = &start {
                    np.name = model::unique_name(&self.root, &format!("{from}_copy"));
                    np.name_edited = true;
                }
                self.new_project = Some(np);
            }
            Act::Duplicate(from) => self.home_act(Act::NewDialog(Start::Copy(from))),
            Act::Rename(name) => self.project_dialog = Some(ProjectDialog::Rename { to: name.clone(), from: name, err: String::new() }),
            Act::Delete(name) => self.project_dialog = Some(ProjectDialog::Delete { name, err: String::new() }),
            Act::ShowFolder(name) => {
                let _ = std::process::Command::new("explorer").arg(self.root.join("boards").join(&name)).spawn();
            }
            Act::Kicad(name) => {
                let pro = model::BoardFiles::new(&self.root, &name).pro;
                if pro.exists() {
                    self.open_in_kicad(&pro);
                } else {
                    self.toast(format!("{name} has no KiCad project yet. Open it and press Build."), theme::WARN);
                }
            }
            Act::Page(p) => self.home = Some(p),
            Act::CreateAi => self.create_from_home(),
            Act::Idea(prompt) => {
                self.home = Some(Page::Home);
                self.home_prompt = prompt.to_string();
                self.home_name_edited = false;
            }
            Act::OpenUrl(u) => {
                let _ = std::process::Command::new("cmd").args(["/C", "start", "", &u]).spawn();
            }
            Act::Explorer(p) => {
                let _ = std::process::Command::new("explorer").arg(p).spawn();
            }
        }
    }

    /// Leave the editor for the Home screen.
    /// The rename / delete window. Rename moves the circuit, the board folder and its KiCad files; delete moves them to
    /// the Recycle Bin.
    pub(super) fn project_dialog_window(&mut self, ctx: &egui::Context) {
        let Some(d) = self.project_dialog.as_mut() else { return };
        let mut close = false;
        let mut run = false;
        let title = match d {
            ProjectDialog::Rename { .. } => "Rename project",
            ProjectDialog::Delete { .. } => "Delete project",
        };
        theme::scrim(ctx, "pd_dim");
        egui::Window::new(RichText::new(title).size(theme::size::SUBHEAD).strong())
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .frame(theme::modal_frame())
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
            ui.set_width(420.0);
            match d {
                ProjectDialog::Rename { from, to, err } => {
                    ui.label(format!("New name for {from} (letters, digits and _):"));
                    let r = ui.add(egui::TextEdit::singleline(to).desired_width(f32::INFINITY));
                    r.request_focus();
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        run = true;
                    }
                    ui.label(RichText::new("Renames circuits/<name>.py and boards/<name>/. Close the board in KiCad first.").size(12.0).color(theme::TEXT_DIM));
                    if !err.is_empty() {
                        ui.label(RichText::new(err.as_str()).color(theme::ERROR));
                    }
                }
                ProjectDialog::Delete { name, err } => {
                    ui.label(format!("Move {name} to the Recycle Bin?"));
                    ui.label(RichText::new(format!("circuits/{name}.py, boards/{name}/ and build/{name}/. You can restore them from the Recycle Bin.")).size(12.0).color(theme::TEXT_DIM));
                    if !err.is_empty() {
                        ui.label(RichText::new(err.as_str()).color(theme::ERROR));
                    }
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let (label, fill) = match d {
                    ProjectDialog::Rename { .. } => ("Rename", theme::ACCENT),
                    ProjectDialog::Delete { .. } => ("Move to Recycle Bin", theme::ERROR),
                };
                if ui.add(egui::Button::new(RichText::new(label).color(theme::BG).strong()).fill(fill)).clicked() {
                    run = true;
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
            });
        });
        if run {
            let res = match self.project_dialog.as_ref() {
                Some(ProjectDialog::Rename { from, to, .. }) => {
                    let (from, to) = (from.clone(), to.trim().to_string());
                    if from == to {
                        Ok(None)
                    } else {
                        model::rename_project(&self.root, &from, &to).map(|_| Some((from, to)))
                    }
                }
                Some(ProjectDialog::Delete { name, .. }) => {
                    let name = name.clone();
                    model::delete_project(&self.root, &name).map(|_| Some((name, String::new())))
                }
                None => Ok(None),
            };
            match res {
                Ok(done) => {
                    close = true;
                    if let Some((old, new)) = done {
                        let was_open = self.board == old;
                        if !new.is_empty() {
                            crate::chats::rename_board(&old, &new);
                        }
                        self.cfg.recent.retain(|r| *r != old);
                        if !new.is_empty() {
                            self.cfg.recent.insert(0, new.clone());
                        }
                        self.cfg.save();
                        self.boards = model::list_boards(&self.root);
                        if was_open {
                            // the open board is gone or has a new name: reopen it, or show Home
                            if new.is_empty() {
                                let next = self.boards.first().cloned().unwrap_or_default();
                                self.board.clear();
                                self.switch_board(next);
                                if self.home.is_none() {
                                    self.home = Some(Page::Projects);
                                }
                            } else {
                                self.board.clear();
                                self.switch_board(new.clone());
                            }
                        }
                        self.toast(if new.is_empty() { format!("{old} moved to the Recycle Bin") } else { format!("Renamed {old} to {new}") }, theme::ACCENT);
                        self.refresh_projects(true);
                    }
                }
                Err(e) => match self.project_dialog.as_mut() {
                    Some(ProjectDialog::Rename { err, .. }) | Some(ProjectDialog::Delete { err, .. }) => *err = e,
                    None => {}
                },
            }
        }
        if close {
            self.project_dialog = None;
        }
    }

    pub(super) fn go_home(&mut self, page: Page) {
        self.home = Some(page);
        self.refresh_projects(true);
    }

    /// Open a project in the editor and remember it in the recent list.
    pub(super) fn open_project(&mut self, name: &str) {
        self.boards = model::list_boards(&self.root);
        self.switch_board(name.to_string());
        self.home = None;
        self.remember(name);
    }

    pub(super) fn remember(&mut self, name: &str) {
        self.cfg.recent.retain(|r| r != name);
        self.cfg.recent.insert(0, name.to_string());
        self.cfg.recent.truncate(12);
        self.cfg.save();
    }

    pub(super) fn refresh_projects(&mut self, force: bool) {
        if !force && self.projects_scanned.elapsed().as_millis() < 1500 {
            return;
        }
        self.projects_scanned = Instant::now();
        let mut list = model::scan_projects(&self.root);
        // recently opened first, then by modification time
        let rank = |n: &str| self.cfg.recent.iter().position(|r| r == n).unwrap_or(usize::MAX);
        list.sort_by(|a, b| rank(&a.name).cmp(&rank(&b.name)).then(b.modified.cmp(&a.modified)));
        for p in &list {
            let f = model::BoardFiles::new(&self.root, &p.name);
            let stamp = model::mtime(&f.view);
            let fresh = self.thumbs.get(&p.name).is_some_and(|(s, _)| *s == stamp);
            if !fresh {
                let v = model::load_json::<View>(&f.view).map(|v| {
                    let c = Cache::build(&v);
                    (v, c)
                });
                self.thumbs.insert(p.name.clone(), (stamp, v));
            }
        }
        self.projects = list;
    }

    // ================================================================== navigation

    fn home_nav(&mut self, ui: &mut egui::Ui, page: Page, time: f64, acts: &mut Vec<Act>) {
        ui.horizontal(|ui| {
            logo(ui, 30.0);
            ui.add_space(4.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(RichText::new("aipcb Studio").size(theme::size::SUBHEAD).strong());
                ui.label(RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).size(theme::size::CAPTION).color(theme::TEXT_FAINT));
            });
        });
        ui.add_space(18.0);
        if theme::primary_button_sized(ui, "\u{E710}  New project", true, egui::vec2(ui.available_width(), 36.0)).on_hover_text("Start a blank board, copy one, or describe it to the AI").clicked() {
            acts.push(Act::NewDialog(Start::Blank));
        }
        ui.add_space(14.0);
        for (p, icon, label) in [
            (Page::Home, "\u{E80F}", "Home"),
            (Page::Projects, "\u{E8B7}", "Projects"),
            (Page::Templates, "\u{E8F1}", "Templates"),
            (Page::Settings, "\u{E713}", "Settings"),
        ] {
            let count = if p == Page::Projects { Some(self.projects.len()) } else { None };
            if nav_item(ui, icon, label, page == p, count) {
                acts.push(Act::Page(p));
            }
        }
        if !self.board.is_empty() && self.boards.contains(&self.board) {
            ui.add_space(14.0);
            ui.label(theme::section_label("OPEN"));
            ui.add_space(2.0);
            if nav_item(ui, "\u{E72B}", &format!("Back to {}", short(&self.board, 16)), false, None) {
                acts.push(Act::Open(self.board.clone()));
            }
        }

        // bottom: folder, links, AI status
        let bottom_h = 168.0;
        let space = ui.available_height() - bottom_h;
        if space > 0.0 {
            ui.add_space(space);
        }
        ui.separator();
        if nav_item(ui, "\u{E838}", "Project folder", false, None) {
            acts.push(Act::Explorer(self.root.clone()));
        }
        if nav_item(ui, "\u{E897}", "Documentation", false, None) {
            acts.push(Act::OpenUrl(SITE.into()));
        }
        if nav_item(ui, "\u{E8A7}", "GitHub", false, None) {
            acts.push(Act::OpenUrl(format!("https://github.com/{REPO}")));
        }
        ui.add_space(6.0);
        let (dot, state) = self.backend_ok();
        let pulse = if self.agent.is_some() { (180.0 + 75.0 * (time * 4.0).sin()) as u8 } else { 255 };
        let r = ui
            .horizontal(|ui| {
                ui.add_space(10.0);
                let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                ui.painter().circle_filled(r.center(), 4.0, with_alpha(dot, pulse));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new(providers::short(&self.backend_label(), 24)).size(12.0));
                    ui.label(RichText::new(state).size(theme::size::CAPTION).color(theme::TEXT_DIM));
                });
            })
            .response
            .interact(egui::Sense::click());
        if r.on_hover_text("AI connections").clicked() {
            self.show_connections = true;
            self.conn_sel = self.cfg.active.clone();
        }
    }

    // ================================================================== Home

    fn page_home(&mut self, ui: &mut egui::Ui, time: f64, acts: &mut Vec<Act>) {
        // the living circuit behind the hero: across the whole page width, scrolling with it
        let clip = ui.clip_rect();
        let top = ui.min_rect().top();
        crate::fx::circuit_backdrop(ui.painter(), Rect::from_min_size(egui::pos2(clip.left(), top - 30.0), egui::vec2(clip.width(), 470.0)), time, 3, 0.85);
        ui.label(crate::fx::shimmer("What do you want to build?", theme::size::DISPLAY, theme::TEXT, theme::ACCENT, time));
        ui.add_space(4.0);
        ui.label(
            RichText::new("Describe a board. The Copilot picks the parts, writes the circuit, places and routes it, and checks it.")
                .size(theme::size::SUBHEAD)
                .color(theme::TEXT_DIM),
        );
        ui.add_space(16.0);
        self.tool_banner(ui, acts);
        self.ai_composer(ui, time, acts);
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            ui.label(RichText::new("Try:").color(theme::TEXT_FAINT));
            for (title, _, prompt) in IDEAS.iter().take(4) {
                let b = egui::Button::new(RichText::new(*title).size(theme::size::SMALL).color(theme::TEXT_DIM))
                    .fill(theme::PANEL)
                    .stroke(Stroke::new(1.0, theme::BORDER))
                    .corner_radius(CornerRadius::same(theme::R_LG));
                if ui.add(b).on_hover_text(*prompt).clicked() {
                    acts.push(Act::Idea(*prompt));
                }
            }
        });

        ui.add_space(30.0);
        // quick actions
        let tiles: [(&str, &str, &str, Act); 4] = [
            ("\u{E710}", "New project", "Blank board, ready for parts", Act::NewDialog(Start::Blank)),
            ("\u{E8F1}", "From a template", "Copy an example or pick an idea", Act::Page(Page::Templates)),
            ("\u{E8B7}", "Open project", "All boards in this folder", Act::Page(Page::Projects)),
            ("\u{E838}", "Project folder", "circuits/, boards/ in Explorer", Act::Explorer(self.root.clone())),
        ];
        let gap = 12.0;
        let tw = ((ui.available_width() - gap * 3.0) / 4.0).floor();
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (k, (icon, title, sub, act)) in tiles.into_iter().enumerate() {
                if tile(ui, tw, icon, title, sub, TILE_TINTS[k % 4]) {
                    acts.push(act);
                }
            }
        });

        ui.add_space(30.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Recent projects").size(theme::size::TITLE).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !self.projects.is_empty() {
                    let b = egui::Button::new(RichText::new(format!("View all {} →", self.projects.len())).color(theme::ACCENT)).frame(false);
                    if ui.add(b).clicked() {
                        acts.push(Act::Page(Page::Projects));
                    }
                }
            });
        });
        ui.add_space(10.0);
        if self.projects.is_empty() {
            empty_state(ui, "No projects yet. Describe a board above, or press New project.");
        } else {
            // one row of recent projects; the rest are a click away
            let gap = 14.0;
            let cols = (((ui.available_width() + gap) / (270.0 + gap)).floor() as usize).clamp(1, 4);
            let list: Vec<ProjectInfo> = self.projects.iter().take(cols.max(2)).cloned().collect();
            self.project_grid(ui, &list, acts);
        }
    }

    /// The big "describe your board" box with the project name, AI backend and Create button.
    fn ai_composer(&mut self, ui: &mut egui::Ui, time: f64, acts: &mut Vec<Act>) {
        let busy = self.agent.is_some();
        egui::Frame::new()
            .fill(theme::PANEL)
            .stroke(Stroke::new(1.0, if self.home_prompt.trim().is_empty() { theme::BORDER } else { with_alpha(theme::ACCENT, 140) }))
            .corner_radius(CornerRadius::same(theme::R_LG))
            .inner_margin(Margin::symmetric(16, 14))
            .shadow(egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(90) })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                let te = egui::TextEdit::multiline(&mut self.home_prompt)
                    .hint_text("e.g. A USB-C powered board with an ESP32-C3, a temperature sensor on I2C and a status LED")
                    .desired_rows(3)
                    .frame(egui::Frame::NONE)
                    .font(egui::FontId::proportional(15.5))
                    .desired_width(f32::INFINITY);
                let r = ui.add(te);
                if r.changed() && !self.home_name_edited {
                    self.home_name = model::unique_name(&self.root, &model::slugify(&self.home_prompt));
                    if self.home_prompt.trim().is_empty() {
                        self.home_name.clear();
                    }
                }
                let enter = r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && (i.modifiers.ctrl || i.modifiers.command));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Name").size(theme::size::SMALL).color(theme::TEXT_DIM));
                    let n = egui::TextEdit::singleline(&mut self.home_name).hint_text("my_board").desired_width(190.0).font(egui::TextStyle::Monospace);
                    if ui.add(n).changed() {
                        self.home_name_edited = !self.home_name.is_empty();
                    }
                    ui.add_space(6.0);
                    self.backend_picker(ui, time);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ready = !self.home_prompt.trim().is_empty() && !busy;
                        let tip = if busy {
                            "The AI is still working on something. Wait or stop it first."
                        } else if self.home_prompt.trim().is_empty() {
                            "Describe the board in the box first"
                        } else {
                            "Create the project and let the Copilot design it (Ctrl+Enter)"
                        };
                        if theme::primary_button(ui, "\u{F4A5}  Create with AI", ready, 32.0).on_hover_text(tip).on_disabled_hover_text(tip).clicked() || (enter && ready) {
                            acts.push(Act::CreateAi);
                        }
                        ui.label(RichText::new("Ctrl+Enter").size(11.5).color(theme::TEXT_FAINT));
                    });
                });
                if !self.home_error.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(&self.home_error).size(theme::size::SMALL).color(theme::ERROR));
                }
            });
    }

    /// Creates the project named in the Home composer and hands the description to the Copilot.
    fn create_from_home(&mut self) {
        let desc = self.home_prompt.trim().to_string();
        let name = if self.home_name.trim().is_empty() { model::unique_name(&self.root, &model::slugify(&desc)) } else { self.home_name.trim().to_string() };
        match self.create_project(&name, &Start::Ai, &desc, 50.0, 40.0) {
            Ok(()) => {
                self.home_prompt.clear();
                self.home_name.clear();
                self.home_name_edited = false;
                self.home_error.clear();
            }
            Err(e) => self.home_error = e,
        }
    }

    /// Creates a project and opens it. Blank and copied projects are built right away; for an AI project the
    /// Copilot gets the description and builds the board itself.
    pub(super) fn create_project(&mut self, name: &str, start: &Start, desc: &str, w: f32, h: f32) -> Result<(), String> {
        if *start == Start::Ai && self.agent.is_some() {
            return Err("The AI is busy with another request. Wait for it or press Stop first.".into());
        }
        match start {
            Start::Copy(from) => model::duplicate_project(&self.root, from, name)?,
            _ => {
                model::create_project(&self.root, name, w, h, desc)?;
            }
        }
        self.open_project(name);
        self.new_chat();
        self.tab = Tab::Pcb;
        self.pcb_3d = false;
        self.refresh_projects(true);
        match start {
            Start::Ai => {
                self.chat.push(ChatItem::Note { text: format!("New project {name}. The Copilot designs it from your description."), color: theme::TEXT_DIM });
                self.send(create_prompt(name, w, h, desc));
                // the chat shows what the user wrote; the AI got the full instructions
                if let Some(ChatItem::User { text, .. }) = self.chat.iter_mut().rev().find(|c| matches!(c, ChatItem::User { .. })) {
                    *text = desc.to_string();
                }
            }
            Start::Copy(from) => {
                self.toast(format!("Copied {from} to {name}"), theme::ACCENT);
                self.run_tool("Build", "build.py", &[]);
            }
            Start::Blank => {
                self.toast(format!("Created {name}"), theme::ACCENT);
                self.run_tool("Build", "build.py", &["--place"]);
            }
        }
        Ok(())
    }

    /// A warning when a tool the pipeline needs is missing, with a way to fix it.
    fn tool_banner(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        let missing: Vec<&'static str> = self.tools.iter().filter(|t| t.required && t.version.is_none()).map(|t| t.name).collect();
        if missing.is_empty() {
            return;
        }
        egui::Frame::new()
            .fill(with_alpha(theme::WARN, 22))
            .stroke(Stroke::new(1.0, with_alpha(theme::WARN, 120)))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("⚠").color(theme::WARN));
                    ui.label(RichText::new(format!("{} not found. Building and checking boards won't work until it is set up.", missing.join(", "))).color(theme::TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Settings").clicked() {
                            acts.push(Act::Page(Page::Settings));
                        }
                    });
                });
            });
        ui.add_space(12.0);
    }

    // ================================================================== Projects

    fn page_projects(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("Projects").size(theme::size::DISPLAY).strong());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if theme::primary_button(ui, "\u{E710}  New project", true, 32.0).clicked() {
                    acts.push(Act::NewDialog(Start::Blank));
                }
                let s = egui::TextEdit::singleline(&mut self.project_filter).hint_text("\u{E721}  Search projects").desired_width(240.0);
                ui.add(s);
            });
        });
        ui.label(
            RichText::new(format!("Each project is a circuit file in circuits/ and a KiCad board in boards/, in {}", self.root.display()))
                .size(13.0)
                .color(theme::TEXT_DIM),
        );
        ui.add_space(16.0);
        let q = self.project_filter.to_lowercase();
        let list: Vec<ProjectInfo> =
            self.projects.iter().filter(|p| q.is_empty() || p.name.contains(&q) || p.title.to_lowercase().contains(&q)).cloned().collect();
        if list.is_empty() {
            empty_state(ui, if self.projects.is_empty() { "No projects yet. Press New project to start one." } else { "No project matches the search." });
        } else {
            self.project_grid(ui, &list, acts);
        }
    }

    fn project_grid(&mut self, ui: &mut egui::Ui, list: &[ProjectInfo], acts: &mut Vec<Act>) {
        let gap = 14.0;
        let avail = ui.available_width();
        let cols = (((avail + gap) / (270.0 + gap)).floor() as usize).clamp(1, 4);
        let cw = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        for row in list.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for p in row {
                    let thumb = self.thumbs.get(&p.name).and_then(|(_, v)| v.as_ref());
                    let open = self.board == p.name;
                    project_card(ui, cw, p, thumb, open, acts);
                }
            });
            ui.add_space(gap);
        }
    }

    // ================================================================== Templates

    fn page_templates(&mut self, ui: &mut egui::Ui, acts: &mut Vec<Act>) {
        ui.label(RichText::new("Templates").size(theme::size::DISPLAY).strong());
        ui.label(RichText::new("Start from a blank board, copy a project, or let the AI build one of these ideas.").size(14.0).color(theme::TEXT_DIM));
        ui.add_space(18.0);

        section_title(ui, "Start from");
        let gap = 12.0;
        let tw = ((ui.available_width() - gap * 3.0) / 4.0).floor();
        let mut starts: Vec<(String, String, String, Act)> =
            vec![("\u{E710}".into(), "Blank board".into(), "An empty outline, ready for parts".into(), Act::NewDialog(Start::Blank))];
        for p in self.projects.iter().filter(|p| p.name.starts_with("example")) {
            let sub = if p.title.is_empty() { plural(p.parts, "part") } else { strip_name(&p.title, &p.name) };
            starts.push(("\u{E8C8}".into(), format!("Copy of {}", p.name), sub, Act::Duplicate(p.name.clone())));
        }
        if let Some(first) = self.projects.first() {
            let n = self.projects.len();
            starts.push(("\u{E8B7}".into(), "Copy a project…".into(), format!("Start from any of your {}", plural(n, "project")), Act::NewDialog(Start::Copy(first.name.clone()))));
        }
        for row in starts.chunks(4) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (k, (icon, title, sub, act)) in row.iter().enumerate() {
                    if tile(ui, tw, icon, title, sub, TILE_TINTS[k % 4]) {
                        acts.push(match act {
                            Act::NewDialog(s) => Act::NewDialog(s.clone()),
                            Act::Duplicate(n) => Act::Duplicate(n.clone()),
                            _ => continue,
                        });
                    }
                }
            });
            ui.add_space(gap);
        }

        ui.add_space(14.0);
        section_title(ui, "Ideas for the AI");
        ui.label(RichText::new("Pick one to put it in the Home prompt. Change it as you like, then press Create with AI.").size(13.0).color(theme::TEXT_DIM));
        ui.add_space(10.0);
        let cols = 3;
        let cw = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
        for row in IDEAS.chunks(cols) {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for (title, sub, prompt) in row {
                    if idea_card(ui, cw, title, sub, prompt) {
                        acts.push(Act::Idea(*prompt));
                    }
                }
            });
            ui.add_space(gap);
        }
    }

    // ================================================================== Settings

    fn page_settings(&mut self, ui: &mut egui::Ui, time: f64, acts: &mut Vec<Act>) {
        ui.label(RichText::new("Settings").size(theme::size::DISPLAY).strong());
        ui.add_space(16.0);

        // ---- AI
        settings_card(ui, "AI", "The Copilot's backend. Claude Code uses your Claude login; any OpenAI-compatible endpoint works too.", |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Backend").color(theme::TEXT_DIM));
                ui.add_space(8.0);
                self.backend_picker(ui, time);
                ui.add_space(8.0);
                if ui.button("\u{E71B}  Connections…").clicked() {
                    self.show_connections = true;
                    self.conn_sel = self.cfg.active.clone();
                }
                if ui.button("\u{E72C}  Scan for local servers").clicked() && self.discover_rx.is_none() {
                    self.discover_rx = Some(providers::discover(self.ctx.clone()));
                }
            });
            let (c, s) = self.backend_ok();
            ui.label(RichText::new(format!("{}: {s}", self.backend_label())).size(theme::size::SMALL).color(c));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Summarize older messages after").color(theme::TEXT_DIM));
                let mut k = (self.cfg.compact_tokens / 1000) as u32;
                let r = ui.add(egui::DragValue::new(&mut k).range(0..=1000).suffix("k tokens").speed(1.0));
                if r.changed() {
                    self.cfg.compact_tokens = k as usize * 1000;
                    self.cfg.save();
                }
                ui.label(
                    RichText::new("Local and cloud models: older messages are summarized past this size (0 = never). Claude Code compacts by itself.")
                        .size(12.0)
                        .color(theme::TEXT_FAINT),
                );
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("Text editor").color(theme::TEXT_DIM));
                let r = ui.add(egui::TextEdit::singleline(&mut self.cfg.editor).hint_text("automatic: VS Code, Notepad++ or Notepad").desired_width(280.0));
                if r.lost_focus() {
                    self.cfg.save();
                }
                ui.label(RichText::new("Command for \"Open in editor\"; {file} and {line} are filled in, e.g. code --goto {file}:{line}").size(12.0).color(theme::TEXT_FAINT));
            });
        });

        // ---- Tools
        let mut save = false;
        let mut recheck = false;
        let mut run_setup = false;
        settings_card(ui, "Tools", "What the pipeline runs. Paths are saved in aipcb.local.json, the same file setup.cmd writes.", |ui| {
            if self.tools.is_empty() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Looking for the tools…").color(theme::TEXT_DIM));
                });
            }
            for (i, t) in self.tools.iter().enumerate() {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let (c, v) = match &t.version {
                        Some(v) => (theme::ACCENT, v.clone()),
                        None if t.required => (theme::ERROR, "not found".to_string()),
                        None => (theme::TEXT_FAINT, "not found (optional)".to_string()),
                    };
                    let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.5, c);
                    let left = Layout::left_to_right(Align::Center);
                    ui.allocate_ui_with_layout(egui::vec2(140.0, 20.0), left, |ui| {
                        ui.set_min_width(140.0);
                        ui.label(RichText::new(t.name).strong());
                    });
                    ui.allocate_ui_with_layout(egui::vec2(150.0, 20.0), left, |ui| {
                        ui.set_min_width(150.0);
                        ui.add(egui::Label::new(RichText::new(short(&v, 26)).size(theme::size::SMALL).color(c)).truncate());
                    });
                    if let Some(buf) = self.tool_edit.get_mut(i) {
                        let te = egui::TextEdit::singleline(buf).hint_text(t.why).font(egui::TextStyle::Monospace).desired_width(f32::INFINITY);
                        ui.add(te);
                    }
                });
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let changed = self.tools.iter().zip(&self.tool_edit).any(|(t, e)| t.path != *e);
                if ui.add_enabled(changed, egui::Button::new("Save paths")).on_hover_text("Write them to aipcb.local.json").on_disabled_hover_text("Change a path first").clicked() {
                    save = true;
                }
                if ui.add_enabled(self.tools_rx.is_none(), egui::Button::new("\u{E72C}  Check again")).clicked() {
                    recheck = true;
                }
                if ui.button("Run setup…").on_hover_text("Open setup.cmd: it finds or installs missing tools").clicked() {
                    run_setup = true;
                }
                if self.restart_needed {
                    ui.add_space(8.0);
                    ui.label(RichText::new("Restart Studio to use the new paths.").color(theme::WARN));
                    if ui.button("Restart now").clicked() {
                        self.restart();
                    }
                }
            });
        });
        if save {
            self.save_tool_paths();
        }
        if recheck {
            self.check_tools();
        }
        if run_setup {
            let setup = self.root.join("setup.cmd");
            if setup.exists() {
                let _ = std::process::Command::new("cmd").args(["/C", "start", "aipcb setup"]).arg(&setup).current_dir(&self.root).spawn();
            } else {
                self.toast("setup.cmd is not in the project folder", theme::ERROR);
            }
        }

        // ---- Appearance
        let mut anim = self.cfg.animations;
        settings_card(ui, "Appearance", "How lively Studio is.", |ui| {
            ui.checkbox(&mut anim, "Animations: the circuit backdrop, current flowing along nets, glows, bursts when something finishes");
            ui.label(RichText::new("Off keeps every screen still and uses less power on battery.").size(theme::size::SMALL).color(theme::TEXT_FAINT));
        });
        if anim != self.cfg.animations {
            self.cfg.animations = anim;
            crate::fx::set_motion(anim);
            self.cfg.save();
        }

        // ---- Projects
        let root = self.root.clone();
        let mut home_on_start = self.cfg.home_on_start;
        settings_card(ui, "Projects", "Where projects live and what Studio opens first.", |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Folder").color(theme::TEXT_DIM));
                ui.add_space(8.0);
                ui.label(RichText::new(root.display().to_string()).monospace().size(theme::size::SMALL));
                ui.add_space(8.0);
                if ui.button("Open").clicked() {
                    acts.push(Act::Explorer(root.clone()));
                }
                if ui.button("circuits/").clicked() {
                    acts.push(Act::Explorer(root.join("circuits")));
                }
                if ui.button("boards/").clicked() {
                    acts.push(Act::Explorer(root.join("boards")));
                }
            });
            ui.add_space(4.0);
            ui.checkbox(&mut home_on_start, "Show this Home screen when Studio starts (otherwise reopen the last project)");
        });
        if home_on_start != self.cfg.home_on_start {
            self.cfg.home_on_start = home_on_start;
            self.cfg.save();
        }

        // ---- About
        let mut check = false;
        settings_card(ui, "About", "", |ui| {
            ui.horizontal(|ui| {
                logo(ui, 22.0);
                ui.label(RichText::new(format!("aipcb Studio {}", env!("CARGO_PKG_VERSION"))).strong());
                ui.add_space(10.0);
                match &self.update {
                    Update::Idle => {}
                    Update::Checking => {
                        ui.spinner();
                    }
                    Update::Latest(v) => {
                        ui.label(RichText::new(format!("✓ Up to date ({v})")).color(theme::ACCENT));
                    }
                    Update::Newer(v, url) => {
                        ui.label(RichText::new(format!("{v} is available")).color(theme::WARN));
                        if ui.button("Download").clicked() {
                            acts.push(Act::OpenUrl(url.clone()));
                        }
                    }
                    Update::Failed(e) => {
                        ui.label(RichText::new(format!("Update check failed: {}", short(e, 60))).color(theme::TEXT_DIM));
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(!matches!(self.update, Update::Checking), egui::Button::new("Check for updates")).clicked() {
                    check = true;
                }
                if ui.button("Project page ↗").clicked() {
                    acts.push(Act::OpenUrl(SITE.into()));
                }
                if ui.button("GitHub ↗").clicked() {
                    acts.push(Act::OpenUrl(format!("https://github.com/{REPO}")));
                }
                if ui.button("Report a problem ↗").clicked() {
                    acts.push(Act::OpenUrl(format!("https://github.com/{REPO}/issues")));
                }
            });
        });
        if check {
            self.check_updates();
        }
    }

    // ================================================================== tools & updates

    /// Looks for KiCad, Freerouting, uv and Claude Code in the background.
    pub(super) fn check_tools(&mut self) {
        let kicad_home = self.kicad_cli.parent().and_then(|p| p.parent()).map(PathBuf::from).unwrap_or_default();
        let claude = self.claude.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(detect_tools(&kicad_home, claude));
            ctx.request_repaint();
        });
        self.tools_rx = Some(rx);
    }

    pub(super) fn pump_tools(&mut self) {
        if let Some(rx) = &self.tools_rx {
            if let Ok(t) = rx.try_recv() {
                self.tool_edit = t.iter().map(|t| t.path.clone()).collect();
                self.tools = t;
                self.tools_rx = None;
            }
        }
        if let Some(rx) = &self.update_rx {
            if let Ok(u) = rx.try_recv() {
                self.update = u;
                self.update_rx = None;
            }
        }
    }

    fn save_tool_paths(&mut self) {
        let file = self.root.join("aipcb.local.json");
        let mut map = std::fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Map<String, Value>>(s.trim_start_matches('\u{feff}')).ok())
            .unwrap_or_default();
        map.entry("_about").or_insert_with(|| {
            Value::from("Tool paths for this computer, written by setup.ps1. An environment variable with the same name overrides a value.")
        });
        for (t, e) in self.tools.iter().zip(&self.tool_edit) {
            let e = e.trim().trim_matches('"');
            if e.is_empty() {
                map.remove(t.key);
            } else {
                map.insert(t.key.to_string(), Value::from(e));
            }
        }
        match serde_json::to_string_pretty(&map).map(|s| std::fs::write(&file, s + "\n")) {
            Ok(Ok(())) => {
                self.restart_needed = true;
                for (t, e) in self.tools.iter_mut().zip(&self.tool_edit) {
                    t.path = e.clone();
                }
                self.toast("Saved the tool paths", theme::ACCENT);
            }
            Ok(Err(e)) => self.toast(format!("Could not save: {e}"), theme::ERROR),
            Err(e) => self.toast(format!("Could not save: {e}"), theme::ERROR),
        }
    }

    /// Starts a new Studio (which reads the saved paths) and closes this one.
    fn restart(&mut self) {
        let Ok(exe) = std::env::current_exe() else { return };
        let mut cmd = std::process::Command::new(exe);
        cmd.arg(&self.root);
        for k in ["KICAD_HOME", "FREEROUTING_CLI", "CLAUDE_BIN"] {
            cmd.env_remove(k); // they were set from the old aipcb.local.json at startup
        }
        if cmd.spawn().is_ok() {
            self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    pub(super) fn check_updates(&mut self) {
        self.update = Update::Checking;
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let ag = providers::agent(Some(std::time::Duration::from_secs(15)));
            let u = match providers::get_json(&ag, &format!("https://api.github.com/repos/{REPO}/releases/latest"), "") {
                Ok(v) => {
                    let tag = v["tag_name"].as_str().unwrap_or("").to_string();
                    let url = v["html_url"].as_str().unwrap_or("").to_string();
                    if version_key(&tag) > version_key(env!("CARGO_PKG_VERSION")) { Update::Newer(tag, url) } else { Update::Latest(tag) }
                }
                Err(e) => Update::Failed(e),
            };
            let _ = tx.send(u);
            ctx.request_repaint();
        });
        self.update_rx = Some(rx);
    }

    // ================================================================== New project dialog

    pub(super) fn new_project_window(&mut self, ctx: &egui::Context) {
        let Some(mut np) = self.new_project.take() else { return };
        let mut open = true;
        let mut cancel = false;
        let mut create = false;
        theme::scrim(ctx, "np_dim");
        let projects: Vec<String> = self.projects.iter().map(|p| p.name.clone()).collect();
        let busy = self.agent.is_some();
        egui::Window::new(RichText::new("New project").size(theme::size::SUBHEAD).strong())
            .id(egui::Id::unique("new_project"))
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, -30.0))
            .default_width(560.0)
            .frame(theme::modal_frame())
            .show(ctx, |ui| {
                ui.set_width(560.0);
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(RichText::new("Start from").color(theme::TEXT_DIM));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (s, label) in [(Start::Blank, "Blank board"), (Start::Ai, "Describe it to the AI")] {
                        if choice_chip(ui, np.start == s, label) {
                            np.start = s;
                        }
                    }
                    let copying = matches!(np.start, Start::Copy(_));
                    let cur = if let Start::Copy(f) = &np.start { format!("Copy of {f}") } else { "Copy a project".into() };
                    let mut pick = None;
                    let b = egui::Button::new(RichText::new(format!("{cur}  ▾")).color(if copying { theme::BG } else { theme::TEXT }))
                        .fill(if copying { theme::ACCENT } else { theme::PANEL })
                        .stroke(Stroke::new(1.0, if copying { theme::ACCENT } else { theme::BORDER }))
                        .corner_radius(CornerRadius::same(theme::R_LG));
                    egui::containers::menu::MenuButton::from_button(b).ui(ui, |ui| {
                        if projects.is_empty() {
                            ui.label(RichText::new("No projects yet").color(theme::TEXT_DIM));
                        }
                        for p in &projects {
                            if ui.selectable_label(false, p).clicked() {
                                pick = Some(p.clone());
                            }
                        }
                    });
                    if let Some(p) = pick {
                        if !np.name_edited || np.name.is_empty() {
                            np.name = model::unique_name(&self.root, &format!("{p}_copy"));
                        }
                        np.start = Start::Copy(p);
                    }
                });
                ui.add_space(4.0);
                if np.start == Start::Ai {
                    ui.label(RichText::new("What should it be?").color(theme::TEXT_DIM));
                    let te = egui::TextEdit::multiline(&mut np.desc)
                        .hint_text("e.g. A 12 V to 5 V buck converter, 2 A, with screw terminals and a power LED")
                        .desired_rows(4)
                        .desired_width(f32::INFINITY);
                    if ui.add(te).changed() && !np.name_edited {
                        np.name = model::unique_name(&self.root, &model::slugify(&np.desc));
                    }
                } else if np.start == Start::Blank {
                    ui.label(RichText::new("Description (optional)").color(theme::TEXT_DIM));
                    ui.add(egui::TextEdit::singleline(&mut np.desc).hint_text("What the board is for").desired_width(f32::INFINITY));
                }
                ui.label(RichText::new("Name").color(theme::TEXT_DIM));
                let n = egui::TextEdit::singleline(&mut np.name).hint_text("my_board").font(egui::TextStyle::Monospace).desired_width(f32::INFINITY);
                if ui.add(n).changed() {
                    np.name_edited = !np.name.is_empty();
                    np.error.clear();
                }
                let name_err = if np.name.is_empty() { None } else { model::valid_name(&np.name).err() };
                ui.label(
                    RichText::new(name_err.clone().unwrap_or_else(|| format!("Files: circuits/{0}.py, boards/{0}/", if np.name.is_empty() { "<name>" } else { &np.name })))
                        .size(12.0)
                        .color(if name_err.is_some() { theme::ERROR } else { theme::TEXT_FAINT }),
                );
                if !matches!(np.start, Start::Copy(_)) {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Board size").color(theme::TEXT_DIM));
                        ui.add(egui::DragValue::new(&mut np.w).range(5.0..=500.0).suffix(" mm").speed(0.5));
                        ui.label("×");
                        ui.add(egui::DragValue::new(&mut np.h).range(5.0..=500.0).suffix(" mm").speed(0.5));
                        if np.start == Start::Ai {
                            ui.label(RichText::new("(the AI may change it)").size(12.0).color(theme::TEXT_FAINT));
                        }
                    });
                }
                if !np.error.is_empty() {
                    ui.label(RichText::new(&np.error).color(theme::ERROR));
                }
                if np.start == Start::Ai && busy {
                    ui.label(RichText::new("The AI is busy with another request. Wait for it or press Stop first.").color(theme::WARN));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let ok = !np.name.is_empty() && name_err.is_none() && (np.start != Start::Ai || (!np.desc.trim().is_empty() && !busy));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = match np.start {
                            Start::Ai => "\u{F4A5}  Create with AI",
                            Start::Copy(_) => "Copy project",
                            Start::Blank => "Create project",
                        };
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter) && (i.modifiers.ctrl || i.modifiers.command));
                        if theme::primary_button(ui, label, ok, 34.0).clicked() || (enter && ok) {
                            create = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                });
            });
        if ui_escape(ctx) || cancel {
            open = false;
        }
        if create {
            let (name, start, desc, w, h) = (np.name.clone(), np.start.clone(), np.desc.trim().to_string(), np.w, np.h);
            match self.create_project(&name, &start, &desc, w, h) {
                Ok(()) => return,
                Err(e) => np.error = e,
            }
        }
        if open {
            self.new_project = Some(np);
        }
    }
}

// ====================================================================== widgets

fn ui_escape(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.key_pressed(egui::Key::Escape))
}

/// The aipcb logo: green rounded square with a chip.
pub(super) fn logo(ui: &mut egui::Ui, size: f32) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let p = ui.painter();
    let k = size / 32.0;
    p.add(theme::glow_shape(r, (8.0 * k) as u8, theme::ACCENT, 70));
    p.add(theme::brand_shape(ui.ctx(), r, (8.0 * k) as u8));
    let chip = Rect::from_min_size(r.min + egui::vec2(10.0 * k, 10.0 * k), egui::vec2(12.0 * k, 12.0 * k));
    p.rect_stroke(chip, CornerRadius::same((2.0 * k) as u8), Stroke::new(2.4 * k, theme::BG), egui::StrokeKind::Middle);
    for y in [13.0, 16.0, 19.0] {
        for (a, b) in [(5.0, 9.0), (23.0, 27.0)] {
            p.line_segment([r.min + egui::vec2(a * k, y * k), r.min + egui::vec2(b * k, y * k)], Stroke::new(2.0 * k, theme::BG));
        }
    }
}

fn nav_item(ui: &mut egui::Ui, icon: &str, label: &str, active: bool, count: Option<usize>) -> bool {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
    let p = ui.painter();
    if active {
        p.rect_filled(rect, CornerRadius::same(theme::R_MD), with_alpha(theme::ACCENT, 26));
    } else if r.hovered() {
        p.rect_filled(rect, CornerRadius::same(theme::R_MD), theme::HOVER);
    }
    let fg = if active { theme::ACCENT } else { theme::TEXT };
    p.text(egui::pos2(rect.left() + 14.0, rect.center().y), egui::Align2::CENTER_CENTER, icon, egui::FontId::proportional(14.0), if active { theme::ACCENT } else { theme::TEXT_DIM });
    p.text(egui::pos2(rect.left() + 32.0, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), fg);
    if let Some(n) = count {
        p.text(egui::pos2(rect.right() - 10.0, rect.center().y), egui::Align2::RIGHT_CENTER, n.to_string(), egui::FontId::proportional(12.0), theme::TEXT_FAINT);
    }
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r.clicked()
}

fn hover_outline(ui: &egui::Ui, r: &egui::Response, radius: u8) {
    if r.hovered() {
        ui.painter().rect_stroke(r.rect, CornerRadius::same(radius), Stroke::new(1.0, with_alpha(theme::ACCENT, 200)), egui::StrokeKind::Inside);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
}

/// Quick-action tile: icon, title, one line under it.
const TILE_TINTS: [Color32; 4] = [theme::ACCENT, theme::VIOLET, theme::SELECT, theme::WARN];

/// Quick-action tile: icon, title, one line under it.
fn tile(ui: &mut egui::Ui, w: f32, icon: &str, title: &str, sub: &str, tint: Color32) -> bool {
    let bg = ui.painter().add(egui::Shape::Noop);
    let r = egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(theme::R_LG))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(w - 28.0);
            ui.set_min_height(78.0);
            ui.vertical(|ui| {
                theme::icon_tile(ui, icon, tint, 34.0);
                ui.add_space(6.0);
                ui.add(egui::Label::new(RichText::new(title).strong()).truncate());
                ui.add(egui::Label::new(RichText::new(sub).size(12.0).color(theme::TEXT_DIM)).truncate());
            });
        })
        .response
        .interact(egui::Sense::click());
    let h = crate::fx::ease(ui.ctx(), egui::Id::unique(("tile", title)), r.hovered(), 0.18);
    if h > 0.01 {
        ui.painter().set(bg, theme::glow_shape(r.rect.translate(egui::vec2(0.0, -2.0 * h)), theme::R_LG, tint, (75.0 * h) as u8));
        ui.painter().rect_stroke(r.rect, CornerRadius::same(theme::R_LG), Stroke::new(1.0, with_alpha(tint, (210.0 * h) as u8)), egui::StrokeKind::Inside);
    }
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r.clicked()
}

/// At most `n` characters, with an ellipsis when cut.
fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n.saturating_sub(1)).collect::<String>())
    }
}

fn idea_card(ui: &mut egui::Ui, w: f32, title: &str, sub: &str, prompt: &str) -> bool {
    let r = egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(theme::R_LG))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(w - 28.0);
            ui.set_min_height(118.0);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("\u{F4A5}").color(theme::ACCENT));
                    ui.add(egui::Label::new(RichText::new(title).strong()).truncate());
                });
                ui.label(RichText::new(sub).size(theme::size::SMALL).color(theme::ACCENT));
                ui.add(egui::Label::new(RichText::new(prompt).size(12.0).color(theme::TEXT_DIM)).wrap());
            });
        })
        .response
        .interact(egui::Sense::click());
    hover_outline(ui, &r, 12);
    r.on_hover_text("Put this in the Home prompt").clicked()
}

fn choice_chip(ui: &mut egui::Ui, on: bool, label: &str) -> bool {
    let b = egui::Button::new(RichText::new(label).color(if on { theme::BG } else { theme::TEXT }))
        .fill(if on { theme::ACCENT } else { theme::PANEL })
        .stroke(Stroke::new(1.0, if on { theme::ACCENT } else { theme::BORDER }))
        .corner_radius(CornerRadius::same(theme::R_LG));
    ui.add(b).clicked()
}

fn section_title(ui: &mut egui::Ui, t: &str) {
    ui.label(RichText::new(t.to_uppercase()).size(11.5).strong().color(theme::TEXT_FAINT));
    ui.add_space(6.0);
}

fn empty_state(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(theme::R_LG))
        .inner_margin(Margin::symmetric(18, 26))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.vertical_centered(|ui| ui.label(RichText::new(text).color(theme::TEXT_DIM)));
        });
}

pub(super) fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

fn settings_card(ui: &mut egui::Ui, title: &str, sub: &str, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(theme::R_LG))
        .inner_margin(Margin::symmetric(18, 16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(16.0).strong());
            if !sub.is_empty() {
                ui.label(RichText::new(sub).size(theme::size::SMALL).color(theme::TEXT_DIM));
            }
            ui.add_space(10.0);
            add(ui);
        });
    ui.add_space(14.0);
}

fn ago(t: Option<std::time::SystemTime>) -> String {
    let Some(t) = t else { return String::new() };
    let s = std::time::SystemTime::now().duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86_399 => format!("{} h ago", s / 3600),
        86_400..=172_799 => "yesterday".into(),
        172_800..=2_591_999 => format!("{} days ago", s / 86_400),
        2_592_000..=5_183_999 => "1 month ago".into(),
        _ => format!("{} months ago", s / 2_592_000),
    }
}

/// A project card: board preview, name, description, stats and check state.
fn project_card(ui: &mut egui::Ui, w: f32, p: &ProjectInfo, thumb: Option<&(View, Cache)>, open: bool, acts: &mut Vec<Act>) {
    let thumb_h = (w * 0.56).clamp(120.0, 190.0);
    let resp = egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, if open { with_alpha(theme::ACCENT, 120) } else { theme::BORDER }))
        .corner_radius(CornerRadius::same(theme::R_LG))
        .show(ui, |ui| {
            ui.set_width(w);
            ui.vertical(|ui| {
            let (tr, _) = ui.allocate_exact_size(egui::vec2(w, thumb_h), egui::Sense::hover());
            let painter = ui.painter_at(tr);
            painter.rect_filled(tr, CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 }, theme::PANEL_2);
            // faint grid like the editor canvas
            let mut x = tr.left() + 12.0;
            while x < tr.right() {
                painter.vline(x, tr.y_range(), Stroke::new(1.0, with_alpha(theme::BORDER, 60)));
                x += 16.0;
            }
            match thumb {
                Some((v, c)) => paint_board(&painter, tr.shrink(16.0), v, c),
                None => {
                    painter.text(tr.center(), egui::Align2::CENTER_CENTER, if p.built { "No board view yet: open it and Build" } else { "Not built yet: open it and press Build" }, egui::FontId::proportional(theme::size::SMALL), theme::TEXT_FAINT);
                }
            }
            if open {
                let b = Rect::from_min_size(tr.min + egui::vec2(10.0, 10.0), egui::vec2(46.0, 20.0));
                painter.rect_filled(b, CornerRadius::same(10), theme::BG);
                painter.rect_stroke(b, CornerRadius::same(10), Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
                painter.text(b.center(), egui::Align2::CENTER_CENTER, "open", egui::FontId::proportional(11.0), theme::ACCENT);
            }

            egui::Frame::new().inner_margin(Margin { left: 14, right: 14, top: 10, bottom: 12 }).show(ui, |ui| {
                ui.set_width(w - 28.0);
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.horizontal(|ui| {
                    // every card action, always visible (the same as the right-click menu)
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.menu_button(RichText::new("⋯").size(theme::size::SUBHEAD), |ui| card_menu(ui, p, acts)).response.on_hover_text("Rename, duplicate, delete…");
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ui.add(egui::Label::new(RichText::new(&p.name).strong().size(theme::size::SUBHEAD)).truncate());
                        });
                    });
                });
                let title = if p.title.is_empty() { "No description".to_string() } else { strip_name(&p.title, &p.name).replace("->", "→") };
                ui.add(egui::Label::new(RichText::new(title).size(theme::size::SMALL).color(theme::TEXT_DIM)).truncate());
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let mut meta = vec![plural(p.parts, "part")];
                    if let Some((bw, bh)) = p.size {
                        meta.push(format!("{bw:.0}×{bh:.0} mm"));
                    }
                    meta.push(ago(p.modified));
                    ui.add(egui::Label::new(RichText::new(meta.join(" · ")).size(11.5).color(theme::TEXT_FAINT)).truncate());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let (txt, c) = match p.drc {
                            _ if p.erc_errors > 0 => (format!("✖ ERC {}", plural(p.erc_errors, "error")), theme::ERROR),
                            Some((0, 0, 0)) => ("✓ DRC ok".to_string(), theme::ACCENT),
                            Some((e, _, _)) if e > 0 => (format!("✖ DRC {}", plural(e, "error")), theme::ERROR),
                            Some((_, wn, u)) => (format!("⚠ DRC {}", wn + u), theme::WARN),
                            None => ("DRC not run".to_string(), theme::TEXT_FAINT),
                        };
                        let tip = match p.drc {
                            Some((e, wn, u)) => format!("Last design-rule check: {}, {}, {u} unrouted. ERC: {}.", plural(e, "error"), plural(wn, "warning"), plural(p.erc_errors, "error")),
                            None => "No design-rule check yet: open the project and press Check".to_string(),
                        };
                        ui.label(RichText::new(txt).size(11.5).color(c)).on_hover_text(tip);
                    });
                });
            });
            });
        })
        .response
        .interact(egui::Sense::click());
    hover_outline(ui, &resp, 12);
    let resp = resp.on_hover_text("Click to open. Right-click for more.");
    if resp.clicked() {
        acts.push(Act::Open(p.name.clone()));
    }
    resp.context_menu(|ui| card_menu(ui, p, acts));
}

fn card_menu(ui: &mut egui::Ui, p: &ProjectInfo, acts: &mut Vec<Act>) {
    if ui.button("\u{E950}  Open").clicked() {
        acts.push(Act::Open(p.name.clone()));
    }
    if ui.button("\u{E8A7}  Open in KiCad").clicked() {
        acts.push(Act::Kicad(p.name.clone()));
    }
    if ui.button("\u{E8C8}  Duplicate…").clicked() {
        acts.push(Act::Duplicate(p.name.clone()));
    }
    if ui.button("\u{E70F}  Rename…").clicked() {
        acts.push(Act::Rename(p.name.clone()));
    }
    if ui.button("\u{E838}  Show in folder").clicked() {
        acts.push(Act::ShowFolder(p.name.clone()));
    }
    ui.separator();
    if ui.button(RichText::new("\u{E74D}  Move to Recycle Bin…").color(theme::ERROR)).clicked() {
        acts.push(Act::Delete(p.name.clone()));
    }
}

fn fill_tess(painter: &egui::Painter, t: &Tess, f: &impl Fn(model::P) -> egui::Pos2, color: Color32) {
    if t.idx.is_empty() {
        return;
    }
    let mut m = egui::Mesh::default();
    for q in &t.pts {
        m.colored_vertex(f(*q), color);
    }
    m.indices = t.idx.clone();
    painter.add(egui::Shape::mesh(m));
}

/// A small, non-interactive drawing of a board: outline, pours, tracks, pads.
fn paint_board(painter: &egui::Painter, rect: Rect, v: &View, c: &Cache) {
    let bw = (v.bbox[2] - v.bbox[0]).max(1.0);
    let bh = (v.bbox[3] - v.bbox[1]).max(1.0);
    let s = (rect.width() / bw).min(rect.height() / bh);
    let o = rect.center() - egui::vec2(bw * s / 2.0, bh * s / 2.0);
    let f = |q: model::P| egui::pos2(o.x + (q[0] - v.bbox[0]) * s, o.y + (q[1] - v.bbox[1]) * s);
    let board = Color32::from_rgb(46, 34, 42);
    if c.outline.iter().any(|t| !t.idx.is_empty()) {
        for t in &c.outline {
            fill_tess(painter, t, &f, board);
        }
    } else {
        painter.rect_filled(Rect::from_min_max(f([v.bbox[0], v.bbox[1]]), f([v.bbox[2], v.bbox[3]])), 2.0, board);
    }
    for (layer, _, polys) in &c.zones {
        let col = if layer.starts_with('B') { with_alpha(theme::CU_BOT, 40) } else { with_alpha(theme::CU_TOP, 40) };
        for t in polys {
            fill_tess(painter, t, &f, col);
        }
    }
    for t in &v.tracks {
        let col = if t.layer.starts_with('B') { theme::CU_BOT } else { theme::CU_TOP };
        let pts: Vec<egui::Pos2> = t.pts.iter().map(|q| f(*q)).collect();
        painter.add(egui::Shape::line(pts, Stroke::new((t.w * s).max(1.0), col)));
    }
    for vi in &v.vias {
        painter.circle_filled(f(vi.pos), (vi.d * s / 2.0).max(1.0), theme::PAD);
    }
    for fp in &c.pads {
        for t in fp {
            fill_tess(painter, t, &f, theme::PAD);
        }
    }
    for o in &v.outline {
        let pts: Vec<egui::Pos2> = o.iter().map(|q| f(*q)).collect();
        if pts.len() > 1 {
            painter.add(egui::Shape::closed_line(pts, Stroke::new(1.2, theme::EDGE)));
        }
    }
}

/// "v0.1.2" / "0.1.2" -> (0, 1, 2) for comparing versions.
fn version_key(v: &str) -> (u32, u32, u32) {
    let mut n = v.trim_start_matches('v').split(['.', '-']).map(|x| x.parse::<u32>().unwrap_or(0));
    (n.next().unwrap_or(0), n.next().unwrap_or(0), n.next().unwrap_or(0))
}

fn run_quiet(exe: &std::path::Path, args: &[&str]) -> Option<String> {
    let mut c = std::process::Command::new(exe);
    c.args(args).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000);
    }
    let out = c.output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    out.status.success().then_some(s)
}

fn find_on_path(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// The tools the pipeline uses, with their paths and versions. Runs in a background thread.
fn detect_tools(kicad_home: &std::path::Path, claude: Option<PathBuf>) -> Vec<ToolStatus> {
    let mut out = Vec::new();
    let cli = kicad_home.join("bin").join("kicad-cli.exe");
    let v = run_quiet(&cli, &["version"]).map(|s| s.trim().to_string()).filter(|s| s.starts_with("10."));
    out.push(ToolStatus { name: "KiCad 10", key: "KICAD_HOME", path: kicad_home.display().to_string(), version: v, why: "KiCad 10 folder", required: true });

    let fr = std::env::var("FREEROUTING_CLI").map(PathBuf::from).unwrap_or_else(|_| {
        PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default()).join("Programs\\freerouting\\cli\\freerouting-cli.exe")
    });
    let v = run_quiet(&fr, &["--help"]).and_then(|s| {
        let i = s.find("Freerouting CLI v")? + "Freerouting CLI v".len();
        Some(s[i..].split_whitespace().next()?.to_string())
    });
    out.push(ToolStatus { name: "Freerouting CLI", key: "FREEROUTING_CLI", path: fr.display().to_string(), version: v, why: "freerouting-cli.exe", required: true });

    let uv = find_on_path(&["uv.exe"]);
    let v = uv.as_ref().and_then(|p| run_quiet(p, &["--version"])).and_then(|s| s.split_whitespace().nth(1).map(String::from));
    out.push(ToolStatus { name: "uv", key: "UV", path: uv.map(|p| p.display().to_string()).unwrap_or_default(), version: v, why: "uv.exe", required: true });

    let v = claude.as_ref().and_then(|p| run_quiet(p, &["--version"])).map(|s| s.lines().next().unwrap_or("").trim().to_string());
    out.push(ToolStatus {
        name: "Claude Code",
        key: "CLAUDE_BIN",
        path: claude.map(|p| p.display().to_string()).unwrap_or_default(),
        version: v,
        why: "claude.exe (optional with an OpenAI-compatible endpoint)",
        required: false,
    });
    out
}

/// "ben: ESP32-S3 dev board" → "ESP32-S3 dev board" on the card that already says "ben".
fn strip_name(title: &str, name: &str) -> String {
    let t = title.trim();
    match t.split_once(':') {
        Some((head, rest)) if head.trim().eq_ignore_ascii_case(name) => rest.trim().to_string(),
        _ => t.to_string(),
    }
}
