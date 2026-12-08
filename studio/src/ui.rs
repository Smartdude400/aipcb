//! Layout of the main window: top bar, Copilot on the left, the canvas with its overlays in the centre,
//! Objects / Nets / Checks with Inspect and Project on the right. Every action has a visible button.

use super::dialogs::{clip, hover_card};
use super::*;
use egui::text::LayoutJob;

const TOP_H: f32 = 52.0;

// prompts used by buttons and suggestions
const P_EXPLAIN_BOARD: &str = "Explain what this board does, block by block.";
const P_REVIEW_BOARD: &str = "Review this board for electrical, layout and manufacturing issues. List them by severity. Don't change anything.";
const P_ORDER: &str = "Is this board ready to order from JLCPCB with assembly? Check DRC, part numbers and anything else missing.";
const P_PLACEMENT: &str = "Improve the component placement (update PLACEMENT, rebuild with --place, re-route, check) and explain what you changed.";
const P_FIX_DRC: &str = "Fix the DRC problems on this board (see build/<board>/drc.json via tools/check.py). Explain each fix briefly, then re-run the check.";
const P_FIX_ERC: &str = "Fix the ERC errors in the circuit (run tools/build.py to see them). Explain each fix briefly.";

fn p_explain(list: &str) -> String {
    format!("Explain {list}: its role in this circuit, why this part/value, and how it's placed and routed.")
}
fn p_review(list: &str) -> String {
    format!("Review {list} for problems (footprint vs datasheet pinout, value, ratings, placement, routing). Don't change anything.")
}

impl Studio {
    // ================================================================== top bar

    pub(super) fn top_bar(&mut self, ui: &mut egui::Ui, time: f64) {
        let working = self.jobs.iter().any(|j| !j.silent) || self.agent.is_some();
        let resp = egui::Panel::top("top")
            .exact_size(TOP_H)
            .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(Margin::symmetric(12, 0)))
            .show(ui, |ui| {
                let full = ui.max_rect();
                let left_end = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(full).layout(Layout::left_to_right(Align::Center)), |ui| {
                        self.brand(ui, time);
                        ui.min_rect().right()
                    })
                    .inner;
                let right_start = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(full).layout(Layout::right_to_left(Align::Center)), |ui| {
                        self.actions(ui, time);
                        ui.min_rect().left()
                    })
                    .inner;
                let w = 3.0 * 92.0 + 6.0;
                let lo = left_end + 16.0;
                let hi = (right_start - 16.0 - w).max(lo);
                let x = (full.center().x - w / 2.0).clamp(lo, hi);
                let r = Rect::from_min_size(egui::pos2(x, full.center().y - 16.0), egui::vec2(w, 32.0));
                self.view_switch(ui, r);
            });
        let r = resp.response.rect;
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("topline")));
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, theme::BORDER));
        if working {
            // a short bar sweeps along the bottom edge while something runs
            let w = r.width() * 0.18;
            let x = r.left() - w + ((time * 0.5).fract() as f32) * (r.width() + w);
            let seg = Rect::from_min_max(egui::pos2(x.max(r.left()), r.bottom() - 2.0), egui::pos2((x + w).min(r.right()), r.bottom()));
            p.rect_filled(seg, CornerRadius::ZERO, theme::ACCENT);
        }
    }

    /// Logo, "aipcb / board ▾" and a status line under it.
    fn brand(&mut self, ui: &mut egui::Ui, time: f64) {
        let (r, logo_resp) = ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::click());
        let logo_resp = logo_resp.on_hover_text("Home: projects, templates and settings");
        if logo_resp.clicked() {
            self.go_home(home::Page::Home);
        }
        let p = ui.painter();
        if logo_resp.hovered() {
            p.rect_stroke(r.expand(2.5), CornerRadius::same(9), Stroke::new(1.5, with_alpha(theme::ACCENT, 160)), egui::StrokeKind::Middle);
        }
        p.rect_filled(r, CornerRadius::same(7), theme::ACCENT);
        let chip = Rect::from_center_size(r.center(), egui::vec2(11.0, 11.0));
        p.rect_stroke(chip, CornerRadius::same(2), Stroke::new(1.8, theme::BG), egui::StrokeKind::Middle);
        for k in [-3.0f32, 0.0, 3.0] {
            for (a, b) in [
                (egui::pos2(chip.left() - 4.0, chip.center().y + k), egui::pos2(chip.left() - 1.0, chip.center().y + k)),
                (egui::pos2(chip.right() + 1.0, chip.center().y + k), egui::pos2(chip.right() + 4.0, chip.center().y + k)),
            ] {
                p.line_segment([a, b], Stroke::new(1.4, theme::BG));
            }
        }
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let home_btn = egui::Button::new(RichText::new("aipcb").color(theme::TEXT_DIM)).frame(false);
                if ui.add(home_btn).on_hover_text("Home: projects, templates and settings").clicked() {
                    self.go_home(home::Page::Home);
                }
                ui.label(RichText::new("/").color(theme::TEXT_FAINT));
                let mut chosen = None;
                let mut rescan = false;
                let mut go: Option<home::Page> = None;
                let mut new_project = false;
                let b = egui::Button::new(RichText::new(format!("{}  ▾", self.board)).strong()).frame(false);
                egui::containers::menu::MenuButton::from_button(b).ui(ui, |ui| {
                    ui.set_min_width(200.0);
                    ui.label(RichText::new("BOARDS").size(10.5).strong().color(theme::TEXT_DIM));
                    for b in &self.boards {
                        if ui.selectable_label(*b == self.board, b).clicked() {
                            chosen = Some(b.clone());
                        }
                    }
                    ui.separator();
                    if ui.button("＋ New project…").clicked() {
                        new_project = true;
                    }
                    if ui.button("▦ All projects").clicked() {
                        go = Some(home::Page::Projects);
                    }
                    if ui.button("⌂ Home").clicked() {
                        go = Some(home::Page::Home);
                    }
                    if ui.button("⟳ Rescan circuits/").clicked() {
                        rescan = true;
                    }
                });
                if let Some(b) = chosen {
                    self.switch_board(b);
                }
                if let Some(p) = go {
                    self.go_home(p);
                }
                if new_project {
                    self.new_project = Some(home::NewProject::new(home::Start::Blank));
                }
                if rescan {
                    self.boards = model::list_boards(&self.root);
                }
            });
            let (s, c) = self.status_line(time);
            ui.label(RichText::new(s).size(11.5).color(c));
        });
    }

    /// One short line: what is running, or the ERC/DRC state.
    fn status_line(&self, time: f64) -> (String, Color32) {
        if let Some(j) = self.jobs.iter().find(|j| !j.silent) {
            return (format!("{} {}…", spinner_char(time), j.title), theme::ACCENT);
        }
        if self.agent.is_some() {
            return (format!("{} {} is working", spinner_char(time), self.backend_name()), theme::ACCENT);
        }
        if self.jobs.iter().any(|j| j.title == "Exporting 3D") {
            return (format!("{} Updating 3D model", spinner_char(time)), theme::TEXT_DIM);
        }
        let mut parts = Vec::new();
        let (mut bad, mut warn) = (false, false);
        if let Some(n) = &self.netlist {
            bad |= n.erc.errors > 0;
            parts.push(if n.erc.errors > 0 { format!("ERC {} errors", n.erc.errors) } else { "ERC ok".into() });
        }
        if let Some(d) = &self.drc {
            let (e, w, u) = (d.count("error"), d.count("warning"), d.unconnected_items.len());
            bad |= e > 0;
            warn |= w + u > 0;
            let mut s = Vec::new();
            if e > 0 {
                s.push(format!("{e} errors"));
            }
            if w > 0 {
                s.push(format!("{w} warnings"));
            }
            if u > 0 {
                s.push(format!("{u} unrouted"));
            }
            parts.push(if s.is_empty() { "DRC ok".into() } else { format!("DRC {}", s.join(", ")) });
        }
        if parts.is_empty() {
            return ("Not built yet".into(), theme::TEXT_DIM);
        }
        let c = if bad { theme::ERROR } else if warn { theme::WARN } else { theme::ACCENT };
        (parts.join(" · "), c)
    }

    /// Right side of the top bar. Built right to left: the first button is the rightmost.
    fn actions(&mut self, ui: &mut egui::Ui, time: f64) {
        ui.spacing_mut().item_spacing.x = 6.0;
        let busy = self.jobs.iter().any(|j| !j.silent);
        let running_titles: Vec<String> = self.jobs.iter().filter(|j| !j.silent).map(|j| j.title.clone()).collect();
        let running = |t: &str| running_titles.iter().any(|x| x == t);
        let (fab_on, r_on, c_on, a_on, b_on) = (running("Export fab files"), running("Render"), running("Check"), running("Autoroute"), running("Build"));
        let label = |icon: &str, text: &str, on: bool| if on { format!("{} {text}", spinner_char(time)) } else { format!("{icon} {text}") };

        if tb_button(ui, &label("⬇", "Export", fab_on), !busy, true, fab_on, "Gerbers, drill, BOM and placement for JLCPCB (needs a clean DRC)") {
            self.run_tool("Export fab files", "fab.py", &[]);
        }
        if tb_button(ui, "KiCad ↗", true, false, false, "Open the board in KiCad") {
            let _ = std::process::Command::new("cmd").args(["/C", "start", ""]).arg(&self.files.pro).spawn();
        }
        ui.add_space(4.0);
        if tb_button(ui, &label("◐", "Render", r_on), !busy, false, r_on, "Ray-traced pictures (build/<board>/render)") {
            self.run_tool("Render", "render.py", &[]);
        }
        if tb_button(ui, &label("✓", "Check", c_on), !busy, false, c_on, "Design-rule check") {
            self.run_tool("Check", "check.py", &[]);
        }
        if tb_button(ui, &label("⇢", "Route", a_on), !busy, false, a_on, "Autoroute with Freerouting and a GND pour") {
            self.run_tool("Autoroute", "autoroute.py", &["--pour", "GND"]);
        }
        if tb_button(ui, &label("▶", "Build", b_on), !busy, false, b_on, "Run the circuit, ERC, and sync the board") {
            self.run_tool("Build", "build.py", &[]);
        }
        ui.add_space(4.0);
        let pal = egui::Button::new(RichText::new("⌕  Search   Ctrl K").size(12.5).color(theme::TEXT_DIM))
            .fill(theme::BG)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(CornerRadius::same(6))
            .min_size(egui::vec2(0.0, 28.0));
        if ui.add(pal).on_hover_text("Commands, parts, nets, AI backends").clicked() {
            self.palette_open = true;
            self.palette_query.clear();
        }
    }

    /// Schematic | Code | PCB, centred in the top bar.
    fn view_switch(&mut self, ui: &mut egui::Ui, outer: Rect) {
        let tabs = [("Schematic", 0usize), ("Code", 1), ("PCB", 2)];
        let idx = match self.tab {
            Tab::Schematic => 0,
            Tab::Code => 1,
            Tab::Pcb | Tab::Render => 2,
        };
        let w = (outer.width() - 6.0) / 3.0;
        let p = ui.painter().clone();
        p.rect_filled(outer, CornerRadius::same(8), theme::BG);
        p.rect_stroke(outer, CornerRadius::same(8), Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Inside);
        let x = ui.ctx().animate_value_with_time(egui::Id::unique("tab_slider"), idx as f32, 0.18);
        let hl = Rect::from_min_size(egui::pos2(outer.left() + 3.0 + x * w, outer.top() + 3.0), egui::vec2(w, outer.height() - 6.0));
        p.rect_filled(hl, CornerRadius::same(6), theme::CARD);
        for (label, i) in tabs {
            let r = Rect::from_min_size(egui::pos2(outer.left() + 3.0 + i as f32 * w, outer.top() + 3.0), egui::vec2(w, outer.height() - 6.0));
            let resp = ui.interact(r, egui::Id::unique(("viewtab", i)), egui::Sense::click());
            let col = if i == idx { theme::ACCENT } else if resp.hovered() { theme::TEXT } else { theme::TEXT_DIM };
            p.text(r.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(13.5), col);
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                self.tab = match i {
                    0 => Tab::Schematic,
                    1 => Tab::Code,
                    _ if matches!(self.tab, Tab::Pcb | Tab::Render) => self.tab,
                    _ if self.pcb_3d => Tab::Render,
                    _ => Tab::Pcb,
                };
            }
        }
    }

    // ================================================================== Copilot (left)

    pub(super) fn chat_panel(&mut self, ui: &mut egui::Ui, time: f64) {
        egui::Panel::left("chat")
            .default_size(340.0)
            .size_range(300.0..=560.0)
            .resizable(true)
            .frame(egui::Frame::new().fill(theme::PANEL))
            .show(ui, |ui| {
                // header: + New · Copilot · Connections
                let head = egui::Frame::new().inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.set_height(28.0);
                    let full = ui.max_rect();
                    ui.horizontal_centered(|ui| {
                        let new = egui::Button::new(RichText::new("+ New").color(theme::ACCENT).strong()).frame(false);
                        if ui.add_enabled(self.agent.is_none(), new).on_hover_text("Start a new conversation").clicked() {
                            self.chat.clear();
                            self.session = None;
                            self.oai_history.clear();
                            self.ai_focus.clear();
                        }
                        let snap = self.last_snapshot();
                        let idle = self.agent.is_none() && !self.jobs.iter().any(|j| !j.silent);
                        let redo = snap.as_ref().is_some_and(|s| s.label.starts_with("Redo: "));
                        let can = idle && snap.is_some();
                        let label = if redo { "↷ Redo" } else { "↶ Undo" };
                        let b = egui::Button::new(RichText::new(label).color(if can { theme::TEXT_DIM } else { theme::TEXT_FAINT })).frame(false);
                        let hover = match &snap {
                            Some(s) if redo => format!("Redo the AI change “{}”", s.label.trim_start_matches("Redo: ")),
                            Some(s) => format!("Undo the AI change “{}”: restores the circuit and board files and rebuilds", s.label),
                            None => String::new(),
                        };
                        if ui.add_enabled(can, b).on_hover_text(hover).on_disabled_hover_text(if snap.is_none() { "Nothing to undo: the AI hasn't changed this board yet" } else { "Wait for the AI or the running job to finish" }).clicked() {
                            self.undo_ai();
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (dot, what) = self.backend_ok();
                            let b = egui::Button::new(RichText::new("Connections").size(12.5).color(theme::TEXT_DIM)).frame(false);
                            let r = ui.add(b).on_hover_text(format!("AI backends ({what})"));
                            ui.add_space(8.0); // room for the status dot
                            ui.painter().circle_filled(egui::pos2(r.rect.left() - 6.0, r.rect.center().y), 3.5, dot);
                            if r.clicked() {
                                self.show_connections = true;
                                self.conn_sel = self.cfg.active.clone();
                            }
                        });
                    });
                    ui.painter().text(full.center(), egui::Align2::CENTER_CENTER, "Copilot", egui::FontId::proportional(14.0), theme::TEXT);
                });
                let r = head.response.rect;
                ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, theme::BORDER));

                egui::Panel::bottom("chat_input")
                    .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(Margin { left: 10, right: 10, top: 8, bottom: 10 }))
                    .show(ui, |ui| self.chat_input(ui, time));

                egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(Margin::symmetric(12, 10))).show(ui, |ui| {
                    self.claude_banner(ui);
                    if self.chat.is_empty() {
                        self.welcome(ui);
                        return;
                    }
                    egui::ScrollArea::vertical().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                        self.chat_items(ui, time);
                    });
                });
            });
    }

    pub(super) fn claude_banner(&mut self, ui: &mut egui::Ui) {
        if self.cfg.active != "claude-code" {
            return;
        }
        let msg = if self.claude.is_none() {
            Some("Claude Code CLI not found. Install it (PowerShell: irm https://claude.ai/install.ps1 | iex), run `claude` once to sign in, then restart Studio. Or set CLAUDE_BIN.")
        } else if self.auth_problem {
            Some("Claude Code isn't signed in. Open a terminal, run `claude`, sign in, then try again.")
        } else {
            None
        };
        let Some(m) = msg else { return };
        egui::Frame::new()
            .fill(with_alpha(theme::WARN, 18))
            .stroke(Stroke::new(1.0, with_alpha(theme::WARN, 80)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(m).color(theme::WARN).size(12.5)).wrap());
                ui.horizontal_wrapped(|ui| {
                    if self.auth_problem && ui.button("I've signed in").clicked() {
                        self.auth_problem = false;
                        self.claude = agent::find_claude();
                    }
                    if ui.button("Use a local or cloud model →").clicked() {
                        self.show_connections = true;
                    }
                });
            });
        ui.add_space(8.0);
    }

    pub(super) fn welcome(&mut self, ui: &mut egui::Ui) {
        ui.add_space(24.0);
        ui.label(RichText::new("What should we work on?").size(18.0).strong());
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new("Select parts on the board, then ask about them or ask for a change. Every step the AI takes shows up here, and the board updates live.")
                    .color(theme::TEXT_DIM),
            )
            .wrap(),
        );
        ui.add_space(14.0);
        // None: open the New project dialog instead of sending a prompt
        let prompts = [
            ("Explain this board", "What each block does", Some(P_EXPLAIN_BOARD)),
            ("Find issues", "Electrical, layout and manufacturing review", Some(P_REVIEW_BOARD)),
            ("Improve placement", "Move parts, re-route and check", Some(P_PLACEMENT)),
            ("Ready to order?", "DRC, part numbers, JLCPCB assembly", Some(P_ORDER)),
            ("Start a new board", "Describe it; the Copilot designs it", None),
        ];
        let mut send = None;
        let mut new_board = false;
        for (title, sub, prompt) in prompts {
            let r = egui::Frame::new()
                .fill(theme::PANEL_2)
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.label(RichText::new(title).strong());
                            ui.label(RichText::new(sub).size(12.0).color(theme::TEXT_DIM));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new("→").color(theme::TEXT_DIM));
                        });
                    });
                })
                .response
                .interact(egui::Sense::click());
            if r.hovered() {
                ui.painter().rect_stroke(r.rect, CornerRadius::same(8), Stroke::new(1.0, theme::ACCENT), egui::StrokeKind::Inside);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() {
                match prompt {
                    Some(p) => send = Some(p.to_string()),
                    None => new_board = true,
                }
            }
            ui.add_space(6.0);
        }
        if let Some(p) = send {
            self.send(p);
        }
        if new_board {
            self.new_project = Some(home::NewProject::new(home::Start::Ai));
        }
    }

    pub(super) fn chat_items(&mut self, ui: &mut egui::Ui, time: f64) {
        let who = self.backend_name();
        let mut clicked_ref: Option<String> = None;
        let view_refs: Vec<String> = self.view.as_ref().map(|v| v.footprints.iter().map(|f| f.reference.clone()).collect()).unwrap_or_default();
        let n = self.chat.len();
        let mut i = 0;
        while i < n {
            match &self.chat[i] {
                ChatItem::Tool { by_user: false, .. } => {
                    let start = i;
                    while i < n && matches!(self.chat[i], ChatItem::Tool { by_user: false, .. }) {
                        i += 1;
                    }
                    tool_group(ui, &self.chat[start..i], start, time);
                    ui.add_space(8.0);
                    continue;
                }
                ChatItem::User { text, refs } => {
                    ui.with_layout(Layout::top_down(Align::Max), |ui| {
                        if !refs.is_empty() {
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    for r in refs.iter().rev() {
                                        if chip(ui, r.as_str(), theme::SELECT).on_hover_text("Select on board").clicked() {
                                            clicked_ref = Some(r.clone());
                                        }
                                    }
                                });
                            });
                        }
                        egui::Frame::new()
                            .fill(theme::BUBBLE)
                            .corner_radius(CornerRadius { nw: 10, ne: 10, sw: 10, se: 3 })
                            .inner_margin(Margin::symmetric(11, 7))
                            .show(ui, |ui| {
                                ui.set_max_width(ui.available_width() * 0.86);
                                ui.add(egui::Label::new(RichText::new(text).color(Color32::WHITE)).wrap());
                            });
                    });
                    ui.add_space(10.0);
                }
                ChatItem::Assistant { text, .. } => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(4), theme::ACCENT_DIM);
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "◈", egui::FontId::proportional(11.0), theme::ACCENT);
                        ui.label(RichText::new(&who).strong().size(12.5).color(theme::TEXT_DIM));
                    });
                    ui.add_space(2.0);
                    markdown(ui, text);
                    let mentioned: Vec<&String> = view_refs
                        .iter()
                        .filter(|r| text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|t| t == r.as_str()))
                        .collect();
                    if !mentioned.is_empty() {
                        ui.add_space(2.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for r in mentioned {
                                if chip(ui, r.as_str(), theme::SELECT).on_hover_text("Select on board").clicked() {
                                    clicked_ref = Some(r.clone());
                                }
                            }
                        });
                    }
                    ui.add_space(10.0);
                }
                ChatItem::Tool { title, detail, output, status, .. } => {
                    // a pipeline step started from a button
                    let (sym, col) = status_sym(*status, time);
                    egui::Frame::new()
                        .fill(theme::PANEL_2)
                        .stroke(Stroke::new(1.0, theme::BORDER))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(sym).color(col).monospace());
                                ui.label(RichText::new(format!("{} {}", tool_icon(title), title)).strong().size(13.0));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new("you").size(11.0).color(theme::TEXT_FAINT));
                                });
                            });
                            let tail: Vec<&str> = output
                                .lines()
                                .filter(|l| ["BUILD", "DRC", "ROUTE", "SYNC", "FAB", "RENDER"].iter().any(|k| l.starts_with(k)) || l.contains("Not exporting") || l.contains("Error"))
                                .collect();
                            for l in tail.iter().rev().take(3).rev() {
                                ui.add(egui::Label::new(RichText::new(*l).monospace().size(11.0).color(theme::TEXT_DIM)).wrap());
                            }
                            if !output.is_empty() {
                                egui::CollapsingHeader::new(RichText::new("output").size(11.5).color(theme::TEXT_DIM))
                                    .id_salt(("joboutput", i, detail))
                                    .show(ui, |ui| {
                                        ui.add(egui::Label::new(RichText::new(clip(output, 6000)).monospace().size(11.0)).wrap());
                                    });
                            }
                        });
                    ui.add_space(8.0);
                }
                ChatItem::Note { text, color } => {
                    ui.add(egui::Label::new(RichText::new(text).size(11.5).color(*color)).wrap());
                    ui.add_space(10.0);
                }
            }
            i += 1;
        }
        if self.agent.is_none() {
            self.suggestions(ui);
        }
        if let Some(r) = clicked_ref {
            self.select_only(&r);
            self.pending_zoom = Some(r);
        }
    }

    /// Follow-up prompts after the latest reply, based on the selection and the checks.
    fn suggestions(&mut self, ui: &mut egui::Ui) {
        let mut s: Vec<(String, String)> = Vec::new();
        if !self.selection.is_empty() {
            let list = self.selection.iter().cloned().collect::<Vec<_>>().join(", ");
            s.push((format!("Explain {list}"), p_explain(&list)));
            s.push((format!("Review {list}"), p_review(&list)));
        }
        if let Some(d) = &self.drc {
            let n = d.violations.len() + d.unconnected_items.len();
            if n > 0 {
                s.push((format!("Fix {n} DRC issues"), P_FIX_DRC.into()));
            }
        }
        if self.netlist.as_ref().is_some_and(|n| n.erc.errors > 0) {
            s.push(("Fix ERC errors".into(), P_FIX_ERC.into()));
        }
        for (l, p) in [("Find issues", P_REVIEW_BOARD), ("Ready to order?", P_ORDER), ("Explain this board", P_EXPLAIN_BOARD)] {
            if s.len() < 4 {
                s.push((l.into(), p.into()));
            }
        }
        ui.add_space(2.0);
        let mut send = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
            for (label, prompt) in s {
                let b = egui::Button::new(RichText::new(label).size(12.5).color(theme::TEXT))
                    .fill(theme::PANEL_2)
                    .stroke(Stroke::new(1.0, theme::BORDER))
                    .corner_radius(CornerRadius::same(255));
                if ui.add(b).clicked() {
                    send = Some(prompt);
                }
            }
        });
        if let Some(p) = send {
            self.send(p);
        }
    }

    pub(super) fn chat_input(&mut self, ui: &mut egui::Ui, time: f64) {
        let running = self.agent.is_some();
        if running {
            let elapsed = self.run_started.map(|t| t.elapsed().as_secs()).unwrap_or(0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(spinner_char(time)).color(theme::ACCENT).monospace());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("{elapsed}s")).size(11.5).color(theme::TEXT_DIM));
                    ui.add(egui::Label::new(RichText::new(&self.activity).color(theme::ACCENT).size(12.5)).truncate());
                });
            });
            ui.add_space(4.0);
        }

        // selected parts go with the message; × removes one
        if !self.selection.is_empty() {
            let mut remove = None;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                ui.label(RichText::new("Context").size(11.5).color(theme::TEXT_DIM));
                for r in &self.selection {
                    if chip(ui, format!("{r}  ×"), theme::SELECT).on_hover_text("Remove from context").clicked() {
                        remove = Some(r.clone());
                    }
                }
            });
            if let Some(r) = remove {
                self.selection.remove(&r);
            }
            ui.add_space(4.0);
        }

        let id = egui::Id::unique("composer");
        let focused = ui.memory(|m| m.has_focus(id));
        let mut enter = false;
        let mut send_click = false;
        let mut stop_click = false;
        egui::Frame::new()
            .fill(theme::PANEL_2)
            .stroke(Stroke::new(1.0, if focused { with_alpha(theme::ACCENT, 140) } else { theme::BORDER }))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin { left: 10, right: 6, top: 8, bottom: 6 })
            .show(ui, |ui| {
                let hint = if self.selection.is_empty() { "Ask about this board…" } else { "Ask about or change the selected parts…" };
                let te = egui::TextEdit::multiline(&mut self.input)
                    .id(id)
                    .frame(egui::Frame::NONE)
                    .hint_text(hint)
                    .desired_rows(3)
                    .desired_width(f32::INFINITY);
                let resp = ui.add(te);
                enter = resp.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    self.backend_picker(ui, time);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if running {
                            let b = egui::Button::new(RichText::new("■ Stop").color(theme::ERROR).strong())
                                .fill(with_alpha(theme::ERROR, 24))
                                .stroke(Stroke::new(1.0, with_alpha(theme::ERROR, 110)))
                                .corner_radius(CornerRadius::same(6));
                            stop_click = ui.add(b).on_hover_text("Stop the AI now").clicked();
                        } else {
                            let can = !self.input.trim().is_empty();
                            let b = egui::Button::new(RichText::new("Send ↵").color(if can { theme::BG } else { theme::TEXT_DIM }).strong())
                                .fill(if can { theme::ACCENT } else { theme::CARD })
                                .corner_radius(CornerRadius::same(6));
                            send_click = ui.add_enabled(can, b).clicked();
                        }
                    });
                });
            });
        if stop_click {
            self.stop_agent();
        }
        let can = !running && !self.input.trim().is_empty();
        if (send_click || enter) && can {
            let t = std::mem::take(&mut self.input);
            self.send(t.trim_end_matches('\n').to_string());
        } else if enter && self.input.ends_with('\n') {
            self.input.pop();
        }
        ui.add_space(4.0);
        let mut compact = false;
        ui.horizontal(|ui| {
            // the meter needs ~120 px; drop the second hint when the panel is narrow
            let hint = if ui.available_width() > 300.0 { "Enter to send · Shift+Enter new line" } else { "Enter to send" };
            ui.label(RichText::new(hint).size(11.0).color(theme::TEXT_FAINT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let small = |t: &str| RichText::new(t).size(11.0);
                if self.cfg.active == "claude-code" {
                    let b = egui::Button::new(small("Compact")).frame(false);
                    ui.add_enabled(false, b).on_disabled_hover_text("Claude Code compacts long conversations by itself");
                    ui.label(small("context: auto").color(theme::TEXT_FAINT)).on_hover_text("Claude Code manages its own context");
                } else {
                    let used = self.context_tokens();
                    let limit = self.cfg.compact_tokens;
                    let can = !running && !self.oai_history.is_empty();
                    let b = egui::Button::new(small("Compact").color(if can { theme::ACCENT } else { theme::TEXT_FAINT })).frame(false);
                    compact = ui
                        .add_enabled(can, b)
                        .on_hover_text("Summarize the older part of this conversation to free up context")
                        .on_disabled_hover_text("Nothing to compact yet, or the AI is busy")
                        .clicked();
                    let frac = if limit > 0 { used as f32 / limit as f32 } else { 0.0 };
                    let c = if frac > 0.9 { theme::WARN } else { theme::TEXT_FAINT };
                    let txt = if limit > 0 { format!("{:.1}k / {}k", used as f32 / 1000.0, limit / 1000) } else { format!("{:.1}k", used as f32 / 1000.0) };
                    ui.label(small(&txt).color(c)).on_hover_text(if limit > 0 {
                        format!("About {used} tokens of chat history. Older messages are summarized past {limit} (Settings → AI).")
                    } else {
                        "Automatic compaction is off (Settings → AI).".to_string()
                    });
                }
            });
        });
        if compact {
            self.compact_now();
        }
    }

    // ================================================================== right panel

    pub(super) fn right_panel(&mut self, ui: &mut egui::Ui) {
        egui::Panel::right("right")
            .default_size(310.0)
            .size_range(280.0..=480.0)
            .resizable(true)
            .frame(egui::Frame::new().fill(theme::PANEL))
            .show(ui, |ui| {
                self.right_tabs(ui);
                let total = ui.available_height();
                let folds_open = self.fold_inspect || self.fold_project;
                let list_h = if folds_open { (total * 0.44).max(170.0) } else { (total - 72.0).max(170.0) };
                ui.allocate_ui(egui::vec2(ui.available_width(), list_h), |ui| {
                    ui.set_min_height(list_h);
                    egui::Frame::new().inner_margin(Margin::symmetric(10, 8)).show(ui, |ui| match self.right_tab {
                        RightTab::Objects => self.objects(ui),
                        RightTab::Nets => self.nets(ui),
                        RightTab::Checks => self.checks(ui),
                    });
                });
                egui::ScrollArea::vertical().id_salt("folds").auto_shrink([false, false]).show(ui, |ui| {
                    let mut open = self.fold_inspect;
                    let title = if self.selection.is_empty() { "Inspect".to_string() } else { format!("Inspect · {}", self.selection.len()) };
                    if fold_header(ui, &title, &mut open) {
                        self.fold_inspect = open;
                    }
                    if self.fold_inspect {
                        egui::Frame::new().inner_margin(Margin { left: 12, right: 12, top: 4, bottom: 10 }).show(ui, |ui| self.inspect(ui));
                    }
                    let mut open = self.fold_project;
                    if fold_header(ui, "Project", &mut open) {
                        self.fold_project = open;
                    }
                    if self.fold_project {
                        egui::Frame::new().inner_margin(Margin { left: 12, right: 12, top: 4, bottom: 12 }).show(ui, |ui| self.project(ui));
                    }
                });
            });
    }

    /// Objects | Nets | Checks with a green underline under the open one.
    fn right_tabs(&mut self, ui: &mut egui::Ui) {
        let n_issues = self.drc.as_ref().map(|d| d.violations.len() + d.unconnected_items.len()).unwrap_or(0)
            + self.netlist.as_ref().map(|n| n.erc.errors).unwrap_or(0);
        let n_parts = self.view.as_ref().map(|v| v.footprints.len()).unwrap_or(0);
        let n_nets = self.view.as_ref().map(|v| v.nets.len()).unwrap_or(0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
        let p = ui.painter().clone();
        p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::BORDER));
        let tabs = [
            (RightTab::Objects, "Objects", n_parts, theme::TEXT_DIM),
            (RightTab::Nets, "Nets", n_nets, theme::TEXT_DIM),
            (RightTab::Checks, "Checks", n_issues, if n_issues > 0 { theme::WARN } else { theme::TEXT_DIM }),
        ];
        let mut x = rect.left() + 12.0;
        for (t, label, count, count_col) in tabs {
            let on = self.right_tab == t;
            let font = egui::FontId::proportional(13.5);
            let g = p.layout_no_wrap(label.to_string(), font.clone(), if on { theme::TEXT } else { theme::TEXT_DIM });
            let cg = p.layout_no_wrap(count.to_string(), egui::FontId::proportional(11.0), if on { theme::TEXT } else { count_col });
            let w = g.size().x + 8.0 + cg.size().x + 10.0;
            let r = Rect::from_min_size(egui::pos2(x, rect.top()), egui::vec2(w + 8.0, rect.height()));
            let resp = ui.interact(r, egui::Id::unique(("rtab", label)), egui::Sense::click());
            p.galley(egui::pos2(x + 4.0, rect.center().y - g.size().y / 2.0), g.clone(), theme::TEXT);
            let badge = Rect::from_min_size(egui::pos2(x + 4.0 + g.size().x + 6.0, rect.center().y - 8.0), egui::vec2(cg.size().x + 10.0, 16.0));
            p.rect_filled(badge, CornerRadius::same(255), if on { theme::CARD } else { theme::PANEL_2 });
            p.galley(badge.center() - cg.size() / 2.0, cg, theme::TEXT);
            if on {
                p.rect_filled(Rect::from_min_max(egui::pos2(r.left() + 2.0, rect.bottom() - 2.0), egui::pos2(r.right() - 6.0, rect.bottom())), CornerRadius::same(1), theme::ACCENT);
            }
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                self.right_tab = t;
            }
            x += w + 14.0;
        }
    }

    pub(super) fn objects(&mut self, ui: &mut egui::Ui) {
        let Some(v) = &self.view else {
            empty_hint(ui, "No board yet. Press ▶ Build in the top bar.");
            return;
        };
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("⌕  Filter parts").desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let q = self.search.to_lowercase();
        let mut clicked: Option<(String, bool)> = None;
        let mut dbl: Option<String> = None;
        egui::ScrollArea::vertical().id_salt("objects").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for f in &v.footprints {
                let hay = format!("{} {} {}", f.reference, f.value, f.footprint).to_lowercase();
                if !q.is_empty() && !hay.contains(&q) {
                    continue;
                }
                let selected = self.selection.contains(&f.reference);
                let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::click());
                let p = ui.painter();
                if selected {
                    p.rect_filled(rect, CornerRadius::same(5), with_alpha(theme::SELECT, 26));
                } else if r.hovered() {
                    p.rect_filled(rect, CornerRadius::same(5), theme::PANEL_2);
                }
                let (tag, col) = part_kind(&f.reference);
                let badge = Rect::from_min_size(egui::pos2(rect.left() + 4.0, rect.center().y - 8.0), egui::vec2(22.0, 16.0));
                p.rect_filled(badge, CornerRadius::same(4), with_alpha(col, 40));
                p.text(badge.center(), egui::Align2::CENTER_CENTER, tag, egui::FontId::proportional(9.5), col);
                p.text(egui::pos2(badge.right() + 8.0, rect.center().y), egui::Align2::LEFT_CENTER, &f.reference, egui::FontId::proportional(13.0), if selected { theme::SELECT } else { theme::TEXT });
                p.text(egui::pos2(badge.right() + 52.0, rect.center().y), egui::Align2::LEFT_CENTER, providers::short(&f.value, 18), egui::FontId::proportional(12.5), theme::TEXT_DIM);
                let fp = f.footprint.split(':').next_back().unwrap_or("");
                p.text(egui::pos2(rect.right() - 6.0, rect.center().y), egui::Align2::RIGHT_CENTER, providers::short(fp, 16), egui::FontId::proportional(11.0), theme::TEXT_FAINT);
                if r.clicked() {
                    clicked = Some((f.reference.clone(), ui.input(|i| i.modifiers.shift || i.modifiers.ctrl)));
                }
                if r.double_clicked() {
                    dbl = Some(f.reference.clone());
                }
                if r.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }
        });
        if let Some((r, add)) = clicked {
            if add {
                if !self.selection.remove(&r) {
                    self.selection.insert(r);
                }
            } else {
                self.selection.clear();
                self.selection.insert(r);
            }
            self.fold_inspect = true;
        }
        if let Some(r) = dbl {
            self.select_only(&r);
            self.pending_zoom = Some(r);
        }
    }

    fn nets(&mut self, ui: &mut egui::Ui) {
        let Some(v) = &self.view else {
            empty_hint(ui, "No board yet. Press ▶ Build in the top bar.");
            return;
        };
        let mut pads: std::collections::HashMap<&str, usize> = Default::default();
        for f in &v.footprints {
            let mut seen = BTreeSet::new();
            for p in &f.pads {
                if !p.net.is_empty() && seen.insert((p.num.as_str(), p.net.as_str())) {
                    *pads.entry(p.net.as_str()).or_default() += 1;
                }
            }
        }
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("⌕  Filter nets").desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let q = self.search.to_lowercase();
        let mut clicked = None;
        egui::ScrollArea::vertical().id_salt("nets").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for n in &v.nets {
                if !q.is_empty() && !n.to_lowercase().contains(&q) {
                    continue;
                }
                let on = self.hl_net.as_deref() == Some(n.as_str());
                let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 26.0), egui::Sense::click());
                let p = ui.painter();
                if on {
                    p.rect_filled(rect, CornerRadius::same(5), with_alpha(theme::net_color(n), 30));
                } else if r.hovered() {
                    p.rect_filled(rect, CornerRadius::same(5), theme::PANEL_2);
                }
                p.circle_filled(egui::pos2(rect.left() + 12.0, rect.center().y), 4.0, theme::net_color(n));
                p.text(egui::pos2(rect.left() + 24.0, rect.center().y), egui::Align2::LEFT_CENTER, n, egui::FontId::proportional(13.0), if on { Color32::WHITE } else { theme::TEXT });
                let c = pads.get(n.as_str()).copied().unwrap_or(0);
                p.text(egui::pos2(rect.right() - 6.0, rect.center().y), egui::Align2::RIGHT_CENTER, format!("{c} pins"), egui::FontId::proportional(11.0), theme::TEXT_FAINT);
                if r.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if r.clicked() {
                    clicked = Some(n.clone());
                }
            }
        });
        if let Some(n) = clicked {
            self.hl_net = if self.hl_net.as_deref() == Some(n.as_str()) { None } else { Some(n) };
            if matches!(self.tab, Tab::Schematic | Tab::Code) {
                self.tab = Tab::Pcb;
            }
        }
    }

    pub(super) fn checks(&mut self, ui: &mut egui::Ui) {
        let busy = self.jobs.iter().any(|j| !j.silent);
        let who = self.backend_name();
        let mut send: Option<String> = None;
        let erc = self.netlist.as_ref().map(|n| n.erc);
        let drc = self.drc.clone();
        let (e, w, u) = drc.as_ref().map(|d| (d.count("error"), d.count("warning"), d.unconnected_items.len())).unwrap_or((0, 0, 0));
        egui::Grid::new("check_summary").num_columns(2).spacing([10.0, 3.0]).show(ui, |ui| {
            if let Some(erc) = erc {
                let c = if erc.errors > 0 { theme::ERROR } else if erc.warnings > 0 { theme::WARN } else { theme::ACCENT };
                ui.label(RichText::new("● ERC").color(c).strong());
                ui.label(RichText::new(format!("{} errors · {} warnings", erc.errors, erc.warnings)).color(theme::TEXT_DIM));
                ui.end_row();
            }
            let c = if drc.is_none() { theme::TEXT_DIM } else if e > 0 { theme::ERROR } else if w + u > 0 { theme::WARN } else { theme::ACCENT };
            ui.label(RichText::new("● DRC").color(c).strong());
            ui.label(RichText::new(if drc.is_some() { format!("{e} errors · {w} warnings · {u} unrouted") } else { "not run yet".into() }).color(theme::TEXT_DIM));
            ui.end_row();
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, egui::Button::new("✓ Run check")).clicked() {
                self.run_tool("Check", "check.py", &[]);
            }
            let has = e + w + u > 0 || erc.is_some_and(|x| x.errors > 0);
            let fix = egui::Button::new(RichText::new(format!("Ask {who} to fix")).color(if has { theme::BG } else { theme::TEXT_DIM }).strong())
                .fill(if has { theme::ACCENT } else { theme::CARD });
            if ui.add_enabled(has && self.agent.is_none(), fix).clicked() {
                send = Some(if e + w + u > 0 { P_FIX_DRC.into() } else { P_FIX_ERC.into() });
            }
        });
        ui.add_space(6.0);
        let Some(drc) = drc else {
            if let Some(s) = send {
                self.send(s);
            }
            return;
        };
        let mut focus: Option<(Option<model::P>, Vec<String>, Option<String>)> = None;
        egui::ScrollArea::vertical().id_salt("checks").auto_shrink([false, false]).show(ui, |ui| {
            if e + w + u == 0 {
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("✓ All design rules pass").color(theme::ACCENT).strong());
                    ui.label(RichText::new("Nothing unrouted. Ready to export.").color(theme::TEXT_DIM).size(12.5));
                });
            }
            for (group, items) in [("VIOLATIONS", &drc.violations), ("UNROUTED", &drc.unconnected_items)] {
                if items.is_empty() {
                    continue;
                }
                ui.label(RichText::new(format!("{group} · {}", items.len())).size(10.5).strong().color(theme::TEXT_DIM));
                for vi in items.iter() {
                    let col = match vi.severity.as_str() {
                        "error" => theme::ERROR,
                        "warning" => theme::WARN,
                        _ => theme::INFO,
                    };
                    let r = egui::Frame::new()
                        .fill(theme::PANEL_2)
                        .stroke(Stroke::new(1.0, theme::BORDER))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(col).size(10.0));
                                ui.label(RichText::new(vi.kind.replace('_', " ")).strong().size(12.5));
                            });
                            ui.add(egui::Label::new(RichText::new(&vi.description).size(11.5).color(theme::TEXT_DIM)).wrap());
                            for it in vi.items.iter().take(2) {
                                ui.add(egui::Label::new(RichText::new(format!("· {}", it.description)).size(11.0).color(theme::TEXT_FAINT)).truncate());
                            }
                        })
                        .response
                        .interact(egui::Sense::click());
                    if r.hovered() {
                        ui.painter().rect_stroke(r.rect, CornerRadius::same(6), Stroke::new(1.0, with_alpha(col, 140)), egui::StrokeKind::Inside);
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if r.clicked() {
                        focus = Some((vi.first_pos(), vi.refs(), vi.net()));
                    }
                    ui.add_space(3.0);
                }
            }
        });
        if let Some((pos, refs, net)) = focus {
            self.focus_marker = pos;
            self.selection = refs.into_iter().collect();
            if net.is_some() {
                self.hl_net = net;
            }
            if let Some(p) = pos {
                self.cam.glide_to(p, self.cam.scale.max(30.0));
            }
            self.tab = Tab::Pcb;
        }
        if let Some(s) = send {
            self.send(s);
        }
    }

    /// The selected parts, or a hint. The action buttons are always there: with nothing selected they act on the board.
    pub(super) fn inspect(&mut self, ui: &mut egui::Ui) {
        let Some(v) = self.view.clone() else {
            empty_hint(ui, "No board loaded yet.");
            return;
        };
        let sel: Vec<_> = v.footprints.iter().filter(|f| self.selection.contains(&f.reference)).cloned().collect();
        let list = sel.iter().map(|f| f.reference.as_str()).collect::<Vec<_>>().join(", ");
        let busy = self.agent.is_some();
        let mut send: Option<String> = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(5.0, 5.0);
            let target = if sel.is_empty() { "board".to_string() } else { list.clone() };
            let ask = egui::Button::new(RichText::new("Explain").color(theme::BG).strong()).fill(theme::ACCENT);
            if ui.add_enabled(!busy, ask).on_hover_text(format!("Explain the {target}")).clicked() {
                send = Some(if sel.is_empty() { P_EXPLAIN_BOARD.into() } else { p_explain(&list) });
            }
            if ui.button("Change…").on_hover_text("Write what to change in the Copilot box").clicked() {
                self.input = if sel.is_empty() { "Change the board: ".into() } else { format!("Change {list}: ") };
            }
            if ui.add_enabled(!busy, egui::Button::new("Review")).on_hover_text(format!("Review the {target} without changing it")).clicked() {
                send = Some(if sel.is_empty() { P_REVIEW_BOARD.into() } else { p_review(&list) });
            }
            if ui.button("⌖ Zoom").on_hover_text(if sel.is_empty() { "Fit the board" } else { "Zoom to the selection" }).clicked() {
                if let Some(f) = sel.first() {
                    self.pending_zoom = Some(f.reference.clone());
                } else {
                    self.fit_glide = true;
                    self.viewer.preset(Preset::Iso);
                }
                if matches!(self.tab, Tab::Schematic | Tab::Code) {
                    self.tab = Tab::Pcb;
                }
            }
        });
        ui.add_space(6.0);
        if sel.is_empty() {
            ui.label(RichText::new("Nothing selected. Click a part on the board or in Objects. Shift-click adds to the selection.").size(12.5).color(theme::TEXT_DIM));
        }
        let mut net_click: Option<String> = None;
        for f in &sel {
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&f.reference).size(18.0).strong().color(theme::SELECT));
                    ui.label(RichText::new(&f.value).size(14.0));
                });
                ui.label(RichText::new(f.footprint.replace(':', " · ")).monospace().size(11.0).color(theme::TEXT_DIM));
                if !f.description.is_empty() {
                    ui.add(egui::Label::new(RichText::new(f.description.split(", http").next().unwrap_or("")).size(11.5).color(theme::TEXT_DIM)).wrap());
                }
                ui.add_space(4.0);
                egui::Grid::new(("props", &f.reference)).num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
                    let k = |ui: &mut egui::Ui, s: &str| {
                        ui.label(RichText::new(s).color(theme::TEXT_DIM).size(12.0));
                    };
                    k(ui, "Side");
                    ui.label(if f.side == "B" { "Bottom" } else { "Top" });
                    ui.end_row();
                    k(ui, "Position");
                    ui.label(format!("{:.2}, {:.2} mm · {}°", f.pos[0] - v.bbox[0], f.pos[1] - v.bbox[1], f.rot));
                    ui.end_row();
                    for (key, val) in &f.fields {
                        if key.starts_with("KiLib") || key.starts_with("Sim") {
                            continue;
                        }
                        k(ui, key);
                        if key == "LCSC" {
                            ui.hyperlink_to(val, format!("https://www.lcsc.com/product-detail/{val}.html"));
                        } else {
                            ui.add(egui::Label::new(val).truncate());
                        }
                        ui.end_row();
                    }
                    if f.dnp {
                        k(ui, "DNP");
                        ui.label(RichText::new("do not populate").color(theme::WARN));
                        ui.end_row();
                    }
                });
                ui.add_space(4.0);
                ui.label(RichText::new("PADS").size(10.5).strong().color(theme::TEXT_DIM));
                let mut seen = BTreeSet::new();
                // pads sharing a number (e.g. a SOT-223 tab) are one electrical pin: list once
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    for p in f.pads.iter().filter(|p| seen.insert((p.num.clone(), p.net.clone()))) {
                        let net = if p.net.is_empty() { "nc".to_string() } else { p.net.clone() };
                        let c = if p.net.is_empty() { theme::TEXT_FAINT } else { theme::net_color(&p.net) };
                        if chip(ui, format!("{} {net}", p.num), c).on_hover_text("Highlight net").clicked() && !p.net.is_empty() {
                            net_click = Some(p.net.clone());
                        }
                    }
                });
            });
            ui.add_space(6.0);
        }
        if let Some(s) = send {
            self.send(s);
        }
        if let Some(n) = net_click {
            self.hl_net = Some(n);
        }
    }

    /// Name, description (the circuit's docstring), picture and numbers of the board.
    fn project(&mut self, ui: &mut egui::Ui) {
        ui.label(RichText::new(&self.board).size(15.0).strong());
        if let Some(v) = &self.view {
            ui.label(RichText::new(format!("{:.1} × {:.1} mm · 2 layers", v.bbox[2] - v.bbox[0], v.bbox[3] - v.bbox[1])).size(12.0).color(theme::TEXT_DIM));
        }
        if !self.project_desc.is_empty() {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(&self.project_desc).size(12.5).color(theme::TEXT)).wrap());
        }
        let iso = self.files.render_dir.join("iso.png");
        if iso.exists() {
            if let Some(src) = self.file_image(&iso) {
                ui.add_space(6.0);
                let w = ui.available_width();
                ui.add(egui::Image::new(src).fit_to_exact_size(egui::vec2(w, w * 0.56)).maintain_aspect_ratio(true).corner_radius(CornerRadius::same(6)));
            }
        }
        ui.add_space(6.0);
        if let Some(v) = &self.view {
            let lcsc = v.footprints.iter().filter(|f| f.fields.get("LCSC").is_some_and(|c| !c.is_empty())).count();
            egui::Grid::new("project_stats").num_columns(2).spacing([16.0, 3.0]).show(ui, |ui| {
                let row = |ui: &mut egui::Ui, k: &str, val: String, c: Color32| {
                    ui.label(RichText::new(k).size(12.0).color(theme::TEXT_DIM));
                    ui.label(RichText::new(val).size(12.5).color(c));
                    ui.end_row();
                };
                row(ui, "Parts", v.footprints.len().to_string(), theme::TEXT);
                row(ui, "Nets", v.nets.len().to_string(), theme::TEXT);
                row(ui, "Tracks · vias", format!("{} · {}", v.tracks.len(), v.vias.len()), theme::TEXT);
                let c = if lcsc == v.footprints.len() { theme::ACCENT } else { theme::WARN };
                row(ui, "LCSC numbers", format!("{lcsc} of {}", v.footprints.len()), c);
            });
        }
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("View code").clicked() {
                self.tab = Tab::Code;
            }
            if ui.button("Open folder").clicked() {
                let _ = std::process::Command::new("explorer").arg(self.root.join("boards").join(&self.board)).spawn();
            }
        });
    }

    // ================================================================== centre

    pub(super) fn center(&mut self, ui: &mut egui::Ui, time: f64, rs: Option<&eframe::egui_wgpu::RenderState>) {
        if matches!(self.tab, Tab::Pcb | Tab::Render) {
            self.pcb_3d = self.tab == Tab::Render;
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(theme::BG)).show(ui, |ui| {
            let rect = ui.max_rect();
            match self.tab {
                Tab::Pcb => self.pcb_view(ui, time),
                Tab::Render if self.live3d => self.view3d(ui, time, rs),
                Tab::Render => self.render_tab(ui),
                Tab::Schematic => self.schematic_view(ui),
                Tab::Code => self.code_view(ui),
            }
            if matches!(self.tab, Tab::Pcb | Tab::Render) {
                self.view_bar(ui.ctx(), rect);
                self.checks_pill(ui.ctx(), rect);
            }
            if self.agent.is_some() {
                self.working_badge(ui.ctx(), rect, time);
            }
        });
    }

    /// Top-centre badge while the AI works, with its own Stop button.
    fn working_badge(&mut self, ctx: &egui::Context, rect: Rect, time: f64) {
        let who = self.backend_name();
        let mut stop = false;
        egui::Area::new(egui::Id::unique("ai_badge"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(rect.center().x, rect.top() + 12.0))
            .show(ctx, |ui| {
                overlay_frame().stroke(Stroke::new(1.0, with_alpha(theme::ACCENT, 120))).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(spinner_char(time)).color(theme::ACCENT).monospace());
                        ui.label(RichText::new(format!("{who} is working")).color(theme::ACCENT).strong());
                        ui.add(egui::Label::new(RichText::new(providers::short(&self.activity, 46)).size(12.0).color(theme::TEXT_DIM)).truncate());
                        stop = ui.add(egui::Button::new(RichText::new("■ Stop").color(theme::ERROR).size(12.5)).fill(with_alpha(theme::ERROR, 20))).clicked();
                    });
                });
            });
        if stop {
            self.stop_agent();
        }
    }

    /// Bottom-left: 2D | 3D and Fit.
    fn view_bar(&mut self, ctx: &egui::Context, rect: Rect) {
        egui::Area::new(egui::Id::unique("view_bar"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(egui::pos2(rect.left() + 12.0, rect.bottom() - 12.0))
            .show(ctx, |ui| {
                overlay_frame().inner_margin(Margin::same(4)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        for (label, t, tip) in [("2D", Tab::Pcb, "Board layout"), ("3D", Tab::Render, "Live 3D model")] {
                            let on = self.tab == t;
                            let b = egui::Button::new(RichText::new(label).strong().color(if on { theme::ACCENT } else { theme::TEXT_DIM }))
                                .fill(if on { theme::CARD } else { Color32::TRANSPARENT })
                                .stroke(Stroke::NONE)
                                .min_size(egui::vec2(36.0, 26.0));
                            if ui.add(b).on_hover_text(tip).clicked() {
                                self.tab = t;
                                if t == Tab::Render {
                                    self.live3d = true;
                                }
                            }
                        }
                        ui.add_space(4.0);
                        let fit = egui::Button::new("⛶ Fit").fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(egui::vec2(0.0, 26.0));
                        if ui.add(fit).on_hover_text("Fit the board (F)").clicked() {
                            if self.tab == Tab::Pcb {
                                self.fit_glide = true;
                            } else {
                                self.viewer.preset(Preset::Iso);
                            }
                        }
                    });
                });
            });
    }

    /// Bottom-right: error / warning / unrouted counts, opens the Checks tab.
    fn checks_pill(&mut self, ctx: &egui::Context, rect: Rect) {
        let busy = self.jobs.iter().any(|j| !j.silent);
        egui::Area::new(egui::Id::unique("checks_pill"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::RIGHT_BOTTOM)
            .fixed_pos(egui::pos2(rect.right() - 12.0, rect.bottom() - 12.0))
            .show(ctx, |ui| {
                overlay_frame().inner_margin(Margin::same(4)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let text = if let Some(d) = &self.drc {
                            let (e, w, u) = (d.count("error"), d.count("warning"), d.unconnected_items.len());
                            let mut job = LayoutJob::default();
                            let f = |c: Color32| egui::TextFormat { font_id: egui::FontId::proportional(13.0), color: c, ..Default::default() };
                            job.append(&format!("✖ {e}"), 0.0, f(if e > 0 { theme::ERROR } else { theme::TEXT_DIM }));
                            job.append(&format!("   ⚠ {w}"), 0.0, f(if w > 0 { theme::WARN } else { theme::TEXT_DIM }));
                            job.append(&format!("   ○ {u} unrouted"), 0.0, f(if u > 0 { theme::WARN } else { theme::TEXT_DIM }));
                            egui::WidgetText::from(job)
                        } else {
                            egui::WidgetText::from(RichText::new("No checks yet").color(theme::TEXT_DIM))
                        };
                        let b = egui::Button::new(text).fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(egui::vec2(0.0, 26.0));
                        if ui.add(b).on_hover_text("Open the Checks list").clicked() {
                            self.right_tab = RightTab::Checks;
                        }
                        let run = egui::Button::new(RichText::new("Checks").strong()).fill(theme::CARD).stroke(Stroke::NONE).min_size(egui::vec2(0.0, 26.0));
                        if ui.add_enabled(!busy, run).on_hover_text("Run the design-rule check").clicked() {
                            self.run_tool("Check", "check.py", &[]);
                            self.right_tab = RightTab::Checks;
                        }
                    });
                });
            });
    }

    pub(super) fn pcb_view(&mut self, ui: &mut egui::Ui, time: f64) {
        let rect = ui.available_rect_before_wrap();
        if self.view.is_none() {
            let busy = self.jobs.iter().any(|j| !j.silent);
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Center)), |ui| {
                ui.add_space(rect.height() * 0.38);
                ui.label(RichText::new("No board yet").size(17.0).strong());
                ui.label(RichText::new("Build turns the circuit into a board you can place and route.").color(theme::TEXT_DIM));
                ui.add_space(8.0);
                if ui.add_enabled(!busy, egui::Button::new(RichText::new("▶ Build").color(theme::BG).strong()).fill(theme::ACCENT)).clicked() {
                    self.run_tool("Build", "build.py", &["--place"]);
                }
            });
            return;
        }
        if self.need_fit {
            if let Some(v) = &self.view {
                self.cam.fit_now(rect, v.bbox, 70.0);
            }
            self.need_fit = false;
        }
        if let Some(r) = self.pending_zoom.take() {
            self.zoom_to_ref(&r, rect);
        }
        let fit_key = ui.input(|i| i.key_pressed(egui::Key::F)) && !ui.ctx().egui_wants_keyboard_input();
        if std::mem::take(&mut self.fit_glide) || fit_key {
            if let Some(v) = &self.view {
                self.cam.fit(rect, v.bbox, 70.0);
            }
        }
        let empty = BTreeSet::new();
        let ai_focus = if self.agent.is_some() { &self.ai_focus } else { &empty };
        let out = {
            let v = self.view.as_ref().unwrap();
            canvas::show(
                ui,
                CanvasState {
                    view: v,
                    cache: &self.cache,
                    drc: self.drc.as_ref(),
                    cam: &mut self.cam,
                    layers: self.layers,
                    selection: &self.selection,
                    ai_focus,
                    hl_net: self.hl_net.as_deref(),
                    focus_marker: self.focus_marker,
                    time,
                },
            )
        };
        if let Some((r, add)) = out.clicked_ref {
            if add {
                if !self.selection.remove(&r) {
                    self.selection.insert(r);
                }
            } else {
                self.selection.clear();
                self.selection.insert(r);
            }
            self.fold_inspect = true;
            self.focus_marker = None;
        } else if let Some(n) = out.clicked_net {
            self.hl_net = if self.hl_net.as_deref() == Some(n.as_str()) { None } else { Some(n) };
        } else if out.clicked_empty {
            self.selection.clear();
            self.hl_net = None;
            self.focus_marker = None;
        }
        if let Some(r) = out.double_clicked_ref {
            self.zoom_to_ref(&r, rect);
        }
        if let Some(resp) = &out.response {
            if resp.secondary_clicked() {
                self.menu_ref = out.hovered.clone();
                self.menu_net = if out.hovered.is_none() { out.hovered_net.clone() } else { None };
            }
            resp.context_menu(|ui| self.part_menu(ui));
        }

        // layers (top-left)
        egui::Area::new(egui::Id::unique("layers2d"))
            .order(egui::Order::Middle)
            .fixed_pos(rect.left_top() + egui::vec2(12.0, 12.0))
            .show(ui.ctx(), |ui| {
                overlay_frame().show(ui, |ui| {
                    ui.set_width(128.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(RichText::new("LAYERS").size(10.5).strong().color(theme::TEXT_DIM));
                    ui.add_space(3.0);
                    layer_row(ui, &mut self.layers.top, "Top copper", theme::CU_TOP);
                    layer_row(ui, &mut self.layers.bottom, "Bottom copper", theme::CU_BOT);
                    layer_row(ui, &mut self.layers.zones, "Zones", Color32::from_rgb(150, 100, 100));
                    layer_row(ui, &mut self.layers.silk, "Silkscreen", theme::SILK);
                    layer_row(ui, &mut self.layers.ratsnest, "Ratsnest", Color32::WHITE);
                    layer_row(ui, &mut self.layers.drc, "DRC markers", theme::WARN);
                });
            });

        // net highlight or a hint (bottom-centre; above the corner pills when the canvas is narrow)
        let hl = self.hl_net.clone();
        let narrow = rect.width() < 920.0;
        if narrow && hl.is_none() {
            return;
        }
        egui::Area::new(egui::Id::unique("net_pill"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(rect.center().x, rect.bottom() - if narrow { 58.0 } else { 12.0 }))
            .show(ui.ctx(), |ui| {
                overlay_frame().inner_margin(Margin::symmetric(10, 5)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(n) = &hl {
                            ui.label(RichText::new("●").color(theme::net_color(n)));
                            ui.label(RichText::new(format!("net {n}")).strong());
                            if ui.add(egui::Button::new(RichText::new("Explain").size(12.5))).clicked() {
                                self.send(format!("Explain the net {n}: what it carries, which parts it connects, and how it is routed. Is the routing adequate for its current?"));
                            }
                            if ui.add(egui::Button::new(RichText::new("✕").size(12.5)).frame(false)).on_hover_text("Clear highlight (Esc)").clicked() {
                                self.hl_net = None;
                            }
                        } else {
                            ui.label(RichText::new("Click a part to inspect · Shift-click to add · Right-click for actions").size(12.0).color(theme::TEXT_DIM));
                        }
                    });
                });
            });
    }

    pub(super) fn view3d(&mut self, ui: &mut egui::Ui, time: f64, rs: Option<&eframe::egui_wgpu::RenderState>) {
        let rect = ui.available_rect_before_wrap();
        let glb = self.glb_path();
        self.viewer.watch(&glb, ui.ctx());
        let empty = BTreeSet::new();
        let ai_focus = if self.agent.is_some() { &self.ai_focus } else { &empty };
        if let Some(r) = self.pending_zoom.take() {
            self.viewer.focus_part(&r);
        }
        let out = self.viewer.ui(ui, rs, &self.selection, ai_focus, time);
        if let Some((r, add)) = out.clicked {
            if add {
                if !self.selection.remove(&r) {
                    self.selection.insert(r);
                }
            } else {
                self.selection.clear();
                self.selection.insert(r);
            }
            self.fold_inspect = true;
        } else if out.clicked_empty {
            self.selection.clear();
        }
        if let Some(resp) = &out.response {
            if resp.secondary_clicked() {
                self.menu_ref = out.hovered.clone();
                self.menu_net = None;
            }
            resp.context_menu(|ui| self.part_menu(ui));
        }
        if let (Some(h), Some(pos)) = (&out.hovered, ui.ctx().pointer_hover_pos()) {
            if let Some(f) = self.view.as_ref().and_then(|v| v.footprints.iter().find(|f| f.reference == *h)) {
                let text = format!("{}  {}\n{}", f.reference, f.value, f.footprint.split(':').next_back().unwrap_or(""));
                hover_card(ui.ctx(), pos, &text);
            }
        }

        // display options (top-left)
        let exporting = self.jobs.iter().any(|j| j.title == "Exporting 3D");
        egui::Area::new(egui::Id::unique("layers3d"))
            .order(egui::Order::Middle)
            .fixed_pos(rect.left_top() + egui::vec2(12.0, 12.0))
            .show(ui.ctx(), |ui| {
                overlay_frame().show(ui, |ui| {
                    ui.set_width(150.0);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("3D VIEW").size(10.5).strong().color(theme::TEXT_DIM));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if exporting || self.viewer.is_loading() {
                                ui.add(egui::Spinner::new().size(11.0).color(theme::ACCENT));
                            } else {
                                ui.label(RichText::new(format!("{} parts", self.viewer.part_count())).size(10.5).color(theme::ACCENT));
                            }
                        });
                    });
                    ui.add_space(3.0);
                    layer_row(ui, &mut self.viewer.show_parts, "Parts", theme::PAD);
                    layer_row(ui, &mut self.viewer.xray, "X-ray board", theme::SELECT);
                    layer_row(ui, &mut self.viewer.auto_rotate, "Spin", theme::ACCENT);
                    ui.add_space(4.0);
                    ui.label(RichText::new("Explode").size(12.0).color(theme::TEXT_DIM));
                    ui.spacing_mut().slider_width = 138.0;
                    ui.add(egui::Slider::new(&mut self.viewer.explode, 0.0..=1.0).show_value(false));
                    ui.add_space(4.0);
                    if ui.add(egui::Button::new(RichText::new("Photo renders").size(12.5)).min_size(egui::vec2(150.0, 0.0))).on_hover_text("Ray-traced pictures from KiCad").clicked() {
                        self.live3d = false;
                    }
                });
            });

        // camera presets (top-right)
        egui::Area::new(egui::Id::unique("presets3d"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(egui::pos2(rect.right() - 12.0, rect.top() + 12.0))
            .show(ui.ctx(), |ui| {
                overlay_frame().inner_margin(Margin::same(4)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (p, label, tip) in [
                        (Preset::Iso, "Iso", "Isometric"),
                        (Preset::Top, "Top", "From above"),
                        (Preset::Bottom, "Bottom", "From below"),
                        (Preset::Front, "Front", "Front edge"),
                        (Preset::Side, "Side", "Side edge"),
                    ] {
                        let b = egui::Button::new(RichText::new(label).size(12.5)).fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(egui::vec2(60.0, 24.0));
                        if ui.add(b).on_hover_text(tip).clicked() {
                            self.viewer.preset(p);
                        }
                    }
                });
            });

        // controls hint (bottom-centre; above the corner pills when the canvas is narrow)
        let narrow = rect.width() < 920.0;
        if narrow && !exporting {
            return;
        }
        egui::Area::new(egui::Id::unique("hint3d"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(rect.center().x, rect.bottom() - if narrow { 58.0 } else { 12.0 }))
            .show(ui.ctx(), |ui| {
                overlay_frame().inner_margin(Margin::symmetric(10, 5)).show(ui, |ui| {
                    let t = if exporting { "Updating the 3D model from the board…" } else { "Drag to orbit · right-drag to pan · scroll to zoom · double-click a part" };
                    ui.label(RichText::new(t).size(12.0).color(if exporting { theme::ACCENT } else { theme::TEXT_DIM }));
                });
            });
    }

    // ================================================================== code tab

    /// Re-read circuits/<board>.py when it changes (Code tab, project description).
    pub(super) fn load_code(&mut self) {
        let stamp = model::mtime(&self.files.circuit);
        if stamp == self.code_stamp {
            return;
        }
        self.code_stamp = stamp;
        let text = std::fs::read_to_string(&self.files.circuit).unwrap_or_default();
        let mut in_str = false;
        self.code = text
            .lines()
            .map(|l| {
                let starts = in_str;
                in_str ^= l.matches("\"\"\"").count() % 2 == 1;
                (l.to_string(), starts)
            })
            .collect();
        // the module docstring, first paragraph
        let t = text.trim_start();
        self.project_desc = t
            .strip_prefix("\"\"\"")
            .and_then(|rest| rest.split("\"\"\"").next())
            .map(|d| d.trim().split("\n\n").next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
    }

    fn code_view(&mut self, ui: &mut egui::Ui) {
        let busy = self.jobs.iter().any(|j| !j.silent);
        let rel = format!("circuits/{}.py", self.board);
        let mut send = None;
        egui::Frame::new().fill(theme::PANEL).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(&rel).monospace().color(theme::TEXT));
                ui.label(RichText::new(format!("{} lines · SKiDL", self.code.len())).size(12.0).color(theme::TEXT_DIM));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled(!busy, egui::Button::new("▶ Build")).on_hover_text("Run the circuit, ERC, and sync the board").clicked() {
                        self.run_tool("Build", "build.py", &[]);
                    }
                    if ui.button("Open in editor").clicked() {
                        let _ = std::process::Command::new("cmd").args(["/C", "start", ""]).arg(&self.files.circuit).spawn();
                    }
                    if ui.add_enabled(self.agent.is_none(), egui::Button::new("Ask AI to review")).clicked() {
                        send = Some(format!("Review {rel}: are the parts, values, footprints and pin connections right? Check pinouts against the datasheets. Don't change anything yet."));
                    }
                });
            });
        });
        let r = ui.min_rect();
        ui.painter().hline(r.x_range(), r.bottom(), Stroke::new(1.0, theme::BORDER));
        if let Some(s) = send {
            self.send(s);
        }
        if self.code.is_empty() {
            empty_hint(ui, &format!("{rel} not found."));
            return;
        }
        let font = egui::FontId::monospace(12.5);
        let row_h = ui.fonts_mut(|f| f.row_height(&font));
        let digits = self.code.len().to_string().len();
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::both().id_salt("code").auto_shrink([false, false]).show_rows(ui, row_h, self.code.len(), |ui, range| {
            egui::Frame::new().inner_margin(Margin { left: 8, right: 8, top: 0, bottom: 0 }).show(ui, |ui| {
                for i in range {
                    let (line, in_str) = &self.code[i];
                    let mut job = LayoutJob::default();
                    job.append(&format!("{:>digits$}   ", i + 1), 0.0, egui::TextFormat { font_id: font.clone(), color: theme::TEXT_FAINT, ..Default::default() });
                    py_line(&mut job, line, *in_str, &font);
                    ui.add(egui::Label::new(job).extend());
                }
            });
        });
    }
}

// ====================================================================== helpers

/// Opaque floating panel used for every canvas overlay.
fn overlay_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::PANEL_2)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .shadow(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(80) })
}

/// Top-bar button. `primary` is the green one, `active` marks a step that is running.
fn tb_button(ui: &mut egui::Ui, text: &str, enabled: bool, primary: bool, active: bool, tip: &str) -> bool {
    let (fill, fg, stroke) = if primary {
        (theme::ACCENT, theme::BG, Stroke::NONE)
    } else if active {
        (with_alpha(theme::ACCENT, 28), theme::ACCENT, Stroke::new(1.0, with_alpha(theme::ACCENT, 110)))
    } else {
        (theme::PANEL_2, theme::TEXT, Stroke::new(1.0, theme::BORDER))
    };
    let mut t = RichText::new(text).size(13.0).color(fg);
    if primary {
        t = t.strong();
    }
    let b = egui::Button::new(t).fill(fill).stroke(stroke).corner_radius(CornerRadius::same(6)).min_size(egui::vec2(0.0, 28.0));
    ui.add_enabled(enabled || active, b).on_hover_text(tip).clicked() && enabled
}

/// A toggle row: swatch, name. Click to switch.
fn layer_row(ui: &mut egui::Ui, on: &mut bool, label: &str, color: Color32) {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
    let p = ui.painter();
    if r.hovered() {
        p.rect_filled(rect, CornerRadius::same(4), theme::HOVER);
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let sw = Rect::from_center_size(egui::pos2(rect.left() + 10.0, rect.center().y), egui::vec2(10.0, 10.0));
    if *on {
        p.rect_filled(sw, CornerRadius::same(2), color);
    } else {
        p.rect_stroke(sw, CornerRadius::same(2), Stroke::new(1.0, theme::TEXT_FAINT), egui::StrokeKind::Inside);
    }
    p.text(egui::pos2(rect.left() + 22.0, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(12.5), if *on { theme::TEXT } else { theme::TEXT_FAINT });
    p.text(egui::pos2(rect.right() - 4.0, rect.center().y), egui::Align2::RIGHT_CENTER, if *on { "on" } else { "off" }, egui::FontId::proportional(10.5), theme::TEXT_FAINT);
    if r.clicked() {
        *on = !*on;
    }
}

/// Collapsible section header in the right panel. Returns true when clicked.
fn fold_header(ui: &mut egui::Ui, title: &str, open: &mut bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, if r.hovered() { theme::PANEL_2 } else { theme::PANEL });
    p.hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, theme::BORDER));
    p.text(egui::pos2(rect.left() + 12.0, rect.center().y), egui::Align2::LEFT_CENTER, if *open { "▾" } else { "▸" }, egui::FontId::proportional(12.0), theme::TEXT_DIM);
    p.text(egui::pos2(rect.left() + 28.0, rect.center().y), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(13.5), theme::TEXT);
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if r.clicked() {
        *open = !*open;
        return true;
    }
    false
}

fn empty_hint(ui: &mut egui::Ui, text: &str) {
    ui.add_space(10.0);
    ui.add(egui::Label::new(RichText::new(text).color(theme::TEXT_DIM)).wrap());
}

fn status_sym(s: Status, time: f64) -> (&'static str, Color32) {
    match s {
        Status::Running => (spinner_char(time), theme::ACCENT),
        Status::Ok => ("✓", theme::ACCENT),
        Status::Failed => ("✗", theme::ERROR),
    }
}

/// Short tag and colour for a reference designator (U1 -> "U", purple).
fn part_kind(r: &str) -> (String, Color32) {
    let p: String = r.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
    let c = match p.as_str() {
        "U" | "IC" => Color32::from_rgb(167, 139, 250),
        "C" => Color32::from_rgb(96, 165, 250),
        "R" => Color32::from_rgb(245, 158, 92),
        "L" | "FB" => Color32::from_rgb(45, 212, 191),
        "D" | "LED" => Color32::from_rgb(244, 114, 182),
        "J" | "P" | "CN" | "USB" => theme::ACCENT,
        "Q" | "T" => Color32::from_rgb(250, 204, 21),
        "Y" | "X" => Color32::from_rgb(232, 121, 249),
        _ => theme::TEXT_DIM,
    };
    (if p.is_empty() { "?".into() } else { providers::short(&p, 3) }, c)
}

/// AI tool steps in a row, as one block: open while running, collapsed to a summary afterwards.
fn tool_group(ui: &mut egui::Ui, items: &[ChatItem], key: usize, time: f64) {
    let tools: Vec<(&String, &String, &String, &String, Status)> = items
        .iter()
        .filter_map(|c| match c {
            ChatItem::Tool { title, detail, input, output, status, .. } => Some((title, detail, input, output, *status)),
            _ => None,
        })
        .collect();
    let running = tools.iter().any(|t| t.4 == Status::Running);
    let failed = tools.iter().filter(|t| t.4 == Status::Failed).count();
    let id = egui::Id::unique(("toolgroup", key));
    let mut open = ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(running);
    let (sym, col) = if running {
        (spinner_char(time), theme::ACCENT)
    } else if failed > 0 {
        ("!", theme::WARN)
    } else {
        ("✓", theme::ACCENT)
    };
    let title = if running {
        tools.iter().rev().find(|t| t.4 == Status::Running).map(|t| t.0.to_string()).unwrap_or_default()
    } else {
        format!("Used {} tool{}", tools.len(), if tools.len() == 1 { "" } else { "s" })
    };
    let mut kinds: Vec<&str> = Vec::new();
    for t in &tools {
        let k = t.0.split_whitespace().next().unwrap_or("");
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    egui::Frame::new()
        .fill(theme::PANEL_2)
        .stroke(Stroke::new(1.0, if running { with_alpha(theme::ACCENT, 90) } else { theme::BORDER }))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let head = ui
                .horizontal(|ui| {
                    ui.label(RichText::new(sym).color(col).monospace());
                    ui.label(RichText::new(clip_line(&title, 34)).strong().size(13.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(if open { "▾" } else { "▸" }).color(theme::TEXT_DIM));
                        ui.add(egui::Label::new(RichText::new(kinds.join(" · ")).size(11.5).color(theme::TEXT_DIM)).truncate());
                    });
                })
                .response;
            let head = ui.interact(head.rect, id.with("head"), egui::Sense::click());
            if head.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if head.clicked() {
                open = !open;
                ui.data_mut(|d| d.insert_temp(id, open));
            }
            if !open {
                return;
            }
            ui.add_space(2.0);
            for (k, (title, detail, input, output, status)) in tools.iter().enumerate() {
                let (s, c) = status_sym(*status, time);
                let mut job = LayoutJob::default();
                let mono = |size: f32, color: Color32| egui::TextFormat { font_id: egui::FontId::monospace(size), color, ..Default::default() };
                job.append(s, 0.0, mono(12.0, c));
                job.append(&format!("  {}  ", title), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(12.5), color: theme::TEXT, ..Default::default() });
                job.append(&clip_line(detail, 48), 0.0, mono(11.0, theme::TEXT_DIM));
                let has_body = (!input.is_empty() && input.as_str() != "null" && input.as_str() != "{}") || !output.is_empty();
                if has_body {
                    egui::CollapsingHeader::new(job).id_salt(("tool", key, k)).wrap_mode(egui::TextWrapMode::Truncate).show(ui, |ui| {
                        if !input.is_empty() && input.as_str() != "null" {
                            ui.add(egui::Label::new(RichText::new(clip(input, 3000)).monospace().size(11.0)).wrap());
                        }
                        if !output.is_empty() {
                            ui.separator();
                            ui.add(egui::Label::new(RichText::new(clip(output, 6000)).monospace().size(11.0)).wrap());
                        }
                    });
                } else {
                    ui.add(egui::Label::new(job).truncate());
                }
            }
        });
}

/// First line of `s`, cut to `n` characters.
fn clip_line(s: &str, n: usize) -> String {
    let l = s.lines().next().unwrap_or("");
    if l.chars().count() > n {
        format!("{}…", l.chars().take(n).collect::<String>())
    } else {
        l.to_string()
    }
}

/// Simple Python colouring for the Code tab.
fn py_line(job: &mut LayoutJob, line: &str, starts_in_str: bool, font: &egui::FontId) {
    const KW: [&str; 30] = [
        "def", "class", "import", "from", "return", "if", "elif", "else", "for", "in", "with", "as", "None", "True", "False",
        "and", "or", "not", "lambda", "try", "except", "while", "pass", "is", "global", "yield", "raise", "assert", "del", "continue",
    ];
    let fmt = |c: Color32| egui::TextFormat { font_id: font.clone(), color: c, ..Default::default() };
    let (kw, st, cm, num, call) = (
        Color32::from_rgb(198, 146, 233),
        Color32::from_rgb(152, 200, 130),
        Color32::from_rgb(110, 118, 128),
        Color32::from_rgb(222, 165, 110),
        Color32::from_rgb(110, 178, 240),
    );
    let mut rest = line;
    if starts_in_str {
        match rest.find("\"\"\"") {
            Some(i) => {
                job.append(&rest[..i + 3], 0.0, fmt(st));
                rest = &rest[i + 3..];
            }
            None => {
                job.append(rest, 0.0, fmt(st));
                return;
            }
        }
    }
    while !rest.is_empty() {
        let c = rest.chars().next().unwrap();
        if c == '#' {
            job.append(rest, 0.0, fmt(cm));
            return;
        }
        if c == '"' || c == '\'' {
            let triple: String = std::iter::repeat_n(c, 3).collect();
            let (open, close) = if rest.starts_with(&triple) { (3, triple.clone()) } else { (1, c.to_string()) };
            let end = rest[open..].find(&close).map(|i| open + i + close.len()).unwrap_or(rest.len());
            job.append(&rest[..end], 0.0, fmt(st));
            rest = &rest[end..];
            continue;
        }
        if c.is_ascii_alphabetic() || c == '_' {
            let end = rest.find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).unwrap_or(rest.len());
            let word = &rest[..end];
            let color = if KW.contains(&word) {
                kw
            } else if rest[end..].starts_with('(') {
                call
            } else {
                theme::TEXT
            };
            job.append(word, 0.0, fmt(color));
            rest = &rest[end..];
            continue;
        }
        if c.is_ascii_digit() {
            let end = rest.find(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '.' || ch == '_')).unwrap_or(rest.len());
            job.append(&rest[..end], 0.0, fmt(num));
            rest = &rest[end..];
            continue;
        }
        let end = rest.find(|ch: char| ch.is_ascii_alphanumeric() || ch == '_' || ch == '#' || ch == '"' || ch == '\'').unwrap_or(rest.len()).max(c.len_utf8());
        job.append(&rest[..end], 0.0, fmt(theme::TEXT));
        rest = &rest[end..];
    }
}
