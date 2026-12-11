//! Layout of the main window: top bar, Copilot on the left, the canvas with its overlays in the centre,
//! Objects / Nets / Checks with Inspect and Project on the right. Every action has a visible button.

use super::dialogs::{clip, hover_card};
use super::*;
use crate::fx;
use crate::theme::icon;
use egui::text::LayoutJob;

const TOP_H: f32 = 52.0;

// prompts used by buttons and suggestions
const P_EXPLAIN_BOARD: &str = "Explain what this board does, block by block.";
const P_REVIEW_BOARD: &str = "Review this board for electrical, layout and manufacturing issues. List them by severity. Don't change anything.";
const P_ORDER: &str = "Is this board ready to order from JLCPCB with assembly? Check DRC, part numbers and anything else missing.";
const P_PLACEMENT: &str = "Improve the component placement (update PLACEMENT, rebuild with --place, re-route, check) and explain what you changed.";
const P_FIX_DRC: &str = "Fix the DRC problems on this board (see build/<board>/drc.json via tools/check.py). Explain each fix briefly, then re-run the check.";
const P_FIX_POWER: &str = "Fix the power problems on this board: tools/check.py prints them after the DRC (tools/power.py solves the current in the copper; build/<board>/power.json has the details). Widen tracks with NETCLASSES, add or widen pours (POURS), add vias where current changes layer, or move parts so the current path is short and wide. Explain each fix briefly, then run tools/check.py again and compare the voltage drops.";
const P_SET_CURRENTS: &str = "The power analysis guesses the supply current of some parts. Look up what each part draws (datasheets: typical and maximum supply current, LED current, what a connector feeds), then add a CURRENTS dict to the circuit file: {\"<rail>\": {\"source\": \"<ref>\", \"loads\": {\"<ref or glob>\": amps}}}. Use realistic worst cases (a servo stalls at 1-2 A, a radio transmits in bursts). Run tools/check.py and summarize the voltage drops and anything that runs hot.";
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
                let w = 4.0 * 92.0 + 6.0;
                let lo = left_end + 16.0;
                let hi = (right_start - 16.0 - w).max(lo);
                let x = (full.center().x - w / 2.0).clamp(lo, hi);
                let r = Rect::from_min_size(egui::pos2(x, full.center().y - 16.0), egui::vec2(w, 32.0));
                self.view_switch(ui, r);
            });
        let r = resp.response.rect;
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("topline")));
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, theme::BORDER));
        let line = Rect::from_min_max(egui::pos2(r.left(), r.bottom() - 1.0), egui::pos2(r.left() + r.width() * 0.42, r.bottom()));
        p.add(theme::brand_shape_alpha(ui.ctx(), line, 0, 150));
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
        p.add(theme::glow_shape(r, 7, theme::ACCENT, if logo_resp.hovered() { 140 } else { 80 }));
        p.add(theme::brand_shape(ui.ctx(), r, 7));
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
            ui.add_space(4.0);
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
                    ui.label(theme::section_label("BOARDS"));
                    for b in &self.boards {
                        if ui.selectable_label(*b == self.board, b).clicked() {
                            chosen = Some(b.clone());
                        }
                    }
                    ui.separator();
                    if ui.button(format!("{}  New project…", icon::ADD)).clicked() {
                        new_project = true;
                    }
                    if ui.button(format!("{}  All projects", icon::FOLDER)).clicked() {
                        go = Some(home::Page::Projects);
                    }
                    if ui.button(format!("{}  Home", icon::HOME)).clicked() {
                        go = Some(home::Page::Home);
                    }
                    if ui.button(format!("{}  Rescan circuits/", icon::REFRESH)).clicked() {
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
            let working = self.agent.is_some() || self.jobs.iter().any(|j| !j.silent);
            let text: egui::WidgetText = if working { fx::shimmer(&s, 11.5, c, Color32::WHITE, time).into() } else { RichText::new(s).size(11.5).color(c).into() };
            let r = ui.add(egui::Label::new(text).sense(egui::Sense::click())).on_hover_text("Open the Checks list");
            if r.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() {
                self.right_tab = RightTab::Checks;
            }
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
        if self.build_status.as_ref().is_some_and(|b| !b.ok) {
            parts.push("Build failed".to_string());
            bad = true;
        }
        if let Some(n) = &self.netlist {
            bad |= n.erc.errors > 0;
            warn |= n.erc.warnings > 0;
            parts.push(if n.erc.errors > 0 {
                format!("ERC {} errors", n.erc.errors)
            } else if n.erc.warnings > 0 {
                format!("ERC {} warning{}", n.erc.warnings, if n.erc.warnings == 1 { "" } else { "s" })
            } else {
                "ERC ok".into()
            });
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
        // also while the AI runs a pipeline step itself: a second Freerouting on the same file would clash
        let busy = self.jobs.iter().any(|j| !j.silent) || self.agent_tool_running();
        let running_titles: Vec<String> = self.jobs.iter().filter(|j| !j.silent).map(|j| j.title.clone()).collect();
        let running = |t: &str| running_titles.iter().any(|x| x == t);
        let (fab_on, r_on, c_on, a_on, b_on) = (running("Export fab files"), running("Render"), running("Check"), running("Autoroute"), running("Build"));
        let spin = spinner_char(time);
        let ic = |glyph: &'static str, on: bool| if on { spin } else { glyph };
        // the window's narrowest size has no room for every label: the secondary steps become icons with tooltips
        let compact = ui.ctx().content_rect().width() < 1500.0;

        let export = if fab_on { format!("{spin} Export") } else { format!("{}  Export", icon::DOWNLOAD) };
        let r = theme::primary_button(ui, &export, !busy, 30.0);
        self.btn_rects.insert("Export fab files".into(), r.rect);
        if r.on_hover_text("Runs the strict design-rule check, then writes Gerbers, drill, BOM and placement for JLCPCB").clicked() {
            self.run_tool("Export fab files", "fab.py", &[]);
        }
        if tb_button(ui, &mut self.btn_rects, "KiCad", icon::OPEN, if compact { "" } else { "KiCad" }, theme::TEXT_DIM, true, false, "Open the board in KiCad") {
            let pro = self.files.pro.clone();
            self.open_in_kicad(&pro);
        }
        ui.add_space(4.0);
        if tb_button(ui, &mut self.btn_rects, "Render", ic(icon::CAMERA, r_on), if compact { "" } else { "Render" }, theme::VIOLET, !busy, r_on, "Render: ray-traced pictures (build/<board>/render)") {
            self.run_tool("Render", "render.py", &[]);
        }
        if tb_button(ui, &mut self.btn_rects, "Check", ic(icon::CHECKLIST, c_on), "Check", theme::WARN, !busy, c_on, "Design-rule check") {
            self.run_tool("Check", "check.py", &[]);
        }
        if tb_button(ui, &mut self.btn_rects, "Autoroute", ic(icon::ROUTE, a_on), "Route", theme::SELECT, !busy, a_on, "Autoroute with Freerouting and a GND pour") {
            self.run_tool("Autoroute", "autoroute.py", &["--pour", "GND"]);
        }
        if tb_button(ui, &mut self.btn_rects, "Build", ic(icon::PLAY, b_on), "Build", theme::ACCENT, !busy, b_on, "Run the circuit, ERC, and sync the board") {
            self.run_tool("Build", "build.py", &[]);
        }
        ui.add_space(4.0);
        let pal = egui::Button::new(RichText::new(format!("{}  Search   Ctrl K", icon::SEARCH)).size(theme::size::SMALL).color(theme::TEXT_DIM))
            .fill(theme::BG)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(CornerRadius::same(theme::R_SM))
            .min_size(egui::vec2(0.0, 28.0));
        if ui.add(pal).on_hover_text("Commands, parts, nets, AI backends").clicked() {
            self.palette_open = true;
            self.palette_query.clear();
        }
    }

    /// Schematic | Code | PCB, centred in the top bar.
    fn view_switch(&mut self, ui: &mut egui::Ui, outer: Rect) {
        let tabs = [(format!("{}  Schematic", icon::SCHEMATIC), 0usize), (format!("{}  Code", icon::CODE), 1), (format!("{}  PCB", icon::CHIP), 2), (format!("{}  Lab", icon::PARTS), 3)];
        let idx = match self.tab {
            Tab::Schematic => 0,
            Tab::Code => 1,
            Tab::Pcb | Tab::Render => 2,
            Tab::Lab => 3,
        };
        let w = (outer.width() - 6.0) / 4.0;
        let p = ui.painter().clone();
        p.rect_filled(outer, CornerRadius::same(theme::R_MD), theme::BG);
        p.rect_stroke(outer, CornerRadius::same(theme::R_MD), Stroke::new(1.0, theme::BORDER), egui::StrokeKind::Inside);
        let x = ui.ctx().animate_value_with_time(egui::Id::unique("tab_slider"), idx as f32, 0.18);
        let hl = Rect::from_min_size(egui::pos2(outer.left() + 3.0 + x * w, outer.top() + 3.0), egui::vec2(w, outer.height() - 6.0));
        p.add(theme::glow_shape(hl, theme::R_SM, theme::ACCENT, 40));
        p.rect_filled(hl, CornerRadius::same(theme::R_SM), with_alpha(theme::ACCENT, 30));
        p.rect_stroke(hl, CornerRadius::same(theme::R_SM), Stroke::new(1.0, with_alpha(theme::ACCENT, 90)), egui::StrokeKind::Inside);
        for (label, i) in tabs {
            let r = Rect::from_min_size(egui::pos2(outer.left() + 3.0 + i as f32 * w, outer.top() + 3.0), egui::vec2(w, outer.height() - 6.0));
            let resp = ui.interact(r, egui::Id::unique(("viewtab", i)), egui::Sense::click());
            let label = label.as_str();
            let col = if i == idx { theme::ACCENT } else if resp.hovered() { theme::TEXT } else { theme::TEXT_DIM };
            p.text(r.center(), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(theme::size::BODY), col);
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                self.tab = match i {
                    0 => Tab::Schematic,
                    1 => Tab::Code,
                    3 => Tab::Lab,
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
                    let _ = full;
                    ui.horizontal_centered(|ui| {
                        let spark = if self.agent.is_some() && fx::on() {
                            let k = (time as f32 * 1.6).rem_euclid(3.0);
                            let (a, b) = [(theme::ACCENT, theme::SELECT), (theme::SELECT, theme::VIOLET), (theme::VIOLET, theme::ACCENT)][k as usize % 3];
                            theme::lerp(a, b, k.fract())
                        } else {
                            theme::ACCENT
                        };
                        let sr = ui.label(RichText::new(icon::SPARKLE).size(15.0).color(spark)).rect;
                        self.btn_rects.insert("copilot".into(), sr);
                        ui.label(RichText::new("Copilot").size(14.0).strong().color(theme::TEXT));
                        ui.add_space(4.0);
                        let idle_ai = self.agent.is_none();
                        if theme::icon_button(ui, icon::ADD, theme::ACCENT, idle_ai, if idle_ai { "New conversation (this one stays in History)" } else { "Wait for the AI to finish" }).clicked() {
                            self.new_chat();
                        }
                        if theme::icon_button(ui, icon::HISTORY, theme::TEXT_DIM, idle_ai, if idle_ai { "Chat history: earlier conversations about this board" } else { "Wait for the AI to finish" }).clicked() {
                            self.show_history = true;
                        }
                        let snap = self.last_snapshot();
                        let idle = self.agent.is_none() && !self.jobs.iter().any(|j| !j.silent);
                        let redo = snap.as_ref().is_some_and(|s| s.label.starts_with("Redo: "));
                        let can = idle && snap.is_some();
                        let hover = match &snap {
                            Some(s) if redo => format!("Redo “{}” (Ctrl+Z)", s.label.trim_start_matches("Redo: ")),
                            Some(s) => format!("Undo “{}” (Ctrl+Z): restores the circuit and board files and rebuilds", s.label),
                            None if !idle => "Wait for the AI or the running job to finish".into(),
                            None => "Nothing to undo: no change to this board yet (AI runs, Route, rotate, flip and moves can be undone)".into(),
                        };
                        let hover = if snap.is_some() && !idle { "Wait for the AI or the running job to finish".to_string() } else { hover };
                        if theme::icon_button(ui, if redo { icon::REDO } else { icon::UNDO }, theme::TEXT_DIM, can, &hover).clicked() {
                            self.undo_ai();
                        }
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let (dot, what) = self.backend_ok();
                            let r = theme::icon_button(ui, icon::LINK, theme::TEXT_DIM, true, &format!("AI connections ({what})"));
                            // the status dot sits on the icon's corner
                            ui.painter().circle_filled(r.rect.right_top() + egui::vec2(-7.0, 7.0), 3.5, dot);
                            ui.painter().circle_stroke(r.rect.right_top() + egui::vec2(-7.0, 7.0), 4.5, Stroke::new(1.5, theme::PANEL));
                            if r.clicked() {
                                self.show_connections = true;
                                self.conn_sel = self.cfg.active.clone();
                            }
                        });
                    });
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
            .corner_radius(CornerRadius::same(theme::R_MD))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(m).color(theme::WARN).size(theme::size::SMALL)).wrap());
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
        let time = ui.input(|i| i.time);
        let top = ui.max_rect();
        fx::circuit_backdrop(ui.painter(), Rect::from_min_size(top.min - egui::vec2(12.0, 10.0), egui::vec2(top.width() + 24.0, 150.0)), time, 7, 0.6);
        ui.add_space(24.0);
        ui.label(fx::shimmer("What should we work on?", theme::size::TITLE, theme::TEXT, theme::ACCENT, time));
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
            (icon::BULB, theme::SELECT, "Explain this board", "What each block does", Some(P_EXPLAIN_BOARD)),
            (icon::CHECKLIST, theme::WARN, "Find issues", "Electrical, layout and manufacturing review", Some(P_REVIEW_BOARD)),
            (icon::GRID, theme::VIOLET, "Improve placement", "Moves parts and re-routes: you send it", Some(P_PLACEMENT)),
            (icon::DOWNLOAD, theme::ACCENT, "Ready to order?", "DRC, part numbers, JLCPCB assembly", Some(P_ORDER)),
            (icon::SPARKLE, theme::PINK, "Start a new board", "Describe it; the Copilot designs it", None),
        ];
        let mut send = None;
        let mut new_board = false;
        for (glyph, tint, title, sub, prompt) in prompts {
            let bg = ui.painter().add(egui::Shape::Noop);
            let r = egui::Frame::new()
                .fill(theme::PANEL_2)
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(CornerRadius::same(theme::R_MD))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        theme::icon_tile(ui, glyph, tint, 34.0);
                        ui.add_space(4.0);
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
            let h = fx::ease(ui.ctx(), egui::Id::unique(("wcard", title)), r.hovered(), 0.18);
            if h > 0.01 {
                ui.painter().set(bg, theme::glow_shape(r.rect, theme::R_MD, tint, (80.0 * h) as u8));
                ui.painter().rect_stroke(r.rect, CornerRadius::same(theme::R_MD), Stroke::new(1.0, with_alpha(tint, (200.0 * h) as u8)), egui::StrokeKind::Inside);
                ui.painter().text(egui::pos2(r.rect.right() - 16.0 + 3.0 * h, r.rect.center().y), egui::Align2::CENTER_CENTER, "→", egui::FontId::proportional(theme::size::BODY), with_alpha(tint, (255.0 * h) as u8));
            }
            if r.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() {
                match prompt {
                    // changes the whole board: put it in the composer to read and send, not straight away
                    Some(p) if p == P_PLACEMENT => {
                        self.input = p.to_string();
                        ui.memory_mut(|m| m.request_focus(egui::Id::unique("composer")));
                    }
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
        let mut jump_line: Option<usize> = None;
        let view_refs: Vec<String> = self.view.as_ref().map(|v| v.footprints.iter().map(|f| f.reference.clone()).collect()).unwrap_or_default();
        let n = self.chat.len();
        // Edit and Retry go under your last message; Copy under every answer
        let last_user = self.chat.iter().rposition(|c| matches!(c, ChatItem::User { .. }));
        let idle = self.agent.is_none();
        let (mut retry, mut edit, mut copy): (Option<String>, Option<String>, Option<String>) = (None, None, None);
        let mut view_diff: Option<usize> = None;
        // when each item first appeared: a reopened chat staggers in
        self.chat_seen.truncate(n);
        let first_new = self.chat_seen.len();
        while self.chat_seen.len() < n {
            let k = (self.chat_seen.len() - first_new) as f64;
            self.chat_seen.push(time + (k * 0.05).min(0.6));
        }
        let base_opacity = ui.opacity();
        let mut i = 0;
        while i < n {
            let age = ((time - self.chat_seen[i]) / 0.35).clamp(0.0, 1.0) as f32;
            let e = if fx::on() { 1.0 - (1.0 - age).powi(3) } else { 1.0 };
            ui.set_opacity(base_opacity * e);
            if e < 1.0 {
                ui.add_space(10.0 * (1.0 - e));
                ui.ctx().request_repaint();
            }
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
                            .stroke(Stroke::new(1.0, theme::BORDER))
                            .corner_radius(CornerRadius { nw: 10, ne: 10, sw: 10, se: 3 })
                            .inner_margin(Margin::symmetric(11, 7))
                            .show(ui, |ui| {
                                ui.set_max_width(ui.available_width() * 0.86);
                                // wrapped lines start at the left edge of the bubble, not ragged on the left
                                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                    ui.add(egui::Label::new(RichText::new(text).color(theme::TEXT)).wrap());
                                });
                            });
                        if last_user == Some(i) {
                            ui.horizontal(|ui| {
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 10.0;
                                    if ui.add_enabled(idle, msg_action(icon::REFRESH)).on_hover_text("Send this message again").on_disabled_hover_text("Wait for the AI to finish").clicked() {
                                        retry = Some(text.clone());
                                    }
                                    if ui.add_enabled(idle, msg_action(icon::EDIT)).on_hover_text("Put it back in the message box to change and send").on_disabled_hover_text("Wait for the AI to finish").clicked() {
                                        edit = Some(text.clone());
                                    }
                                });
                            });
                        }
                    });
                    ui.add_space(10.0);
                }
                ChatItem::Assistant { text, .. } => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        let (r, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                        ui.painter().rect_filled(r, CornerRadius::same(4), theme::ACCENT_DIM);
                        ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "◈", egui::FontId::proportional(11.0), theme::ACCENT);
                        ui.label(RichText::new(&who).strong().size(theme::size::SMALL).color(theme::TEXT_DIM));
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
                    if ui.add(msg_action(icon::COPY)).on_hover_text("Copy this answer as text").clicked() {
                        copy = Some(text.clone());
                    }
                    ui.add_space(8.0);
                }
                ChatItem::Tool { title, detail, output, status, .. } => {
                    // a pipeline step started from a button
                    let (sym, col) = status_sym(*status, time);
                    egui::Frame::new()
                        .fill(theme::PANEL_2)
                        .stroke(Stroke::new(1.0, theme::BORDER))
                        .corner_radius(CornerRadius::same(theme::R_MD))
                        .inner_margin(Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(sym).color(col).monospace());
                                ui.label(RichText::new(format!("{} {}", tool_icon(title), title)).strong().size(13.0));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new("you").size(theme::size::CAPTION).color(theme::TEXT_FAINT));
                                });
                            });
                            let failed = matches!(status, Status::Failed);
                            let tail: Vec<&str> = if failed {
                                // the reason: error lines, else the last lines of output
                                let errs: Vec<&str> = output
                                    .lines()
                                    .filter(|l| {
                                        let t = l.trim_start();
                                        t.starts_with("Error") || t.starts_with("Board sync failed") || t.starts_with("Fix these") || t.starts_with("- ")
                                            || t.starts_with("Not exporting") || t.contains("Error:") || t.starts_with("No ") || t.starts_with("[ERROR]")
                                    })
                                    .collect();
                                if errs.is_empty() { output.lines().filter(|l| !l.trim().is_empty()).collect() } else { errs }
                            } else {
                                output
                                    .lines()
                                    .filter(|l| ["BUILD", "DRC", "ROUTE", "SYNC", "FAB", "RENDER", "SCHEMATIC", "NOT ASSEMBLED", "WARNING"].iter().any(|k| l.starts_with(k)))
                                    .collect()
                            };
                            let col = if failed { theme::ERROR } else { theme::TEXT_DIM };
                            for l in tail.iter().rev().take(if failed { 6 } else { 3 }).rev() {
                                ui.add(egui::Label::new(RichText::new(*l).monospace().size(theme::size::CAPTION).color(col)).wrap());
                            }
                            if failed && title.as_str() == "Build" {
                                if let Some(line) = self.build_status.as_ref().filter(|b| !b.ok).and_then(|b| b.line) {
                                    if ui.button(format!("Go to line {line}")).on_hover_text("Show the line in the Code tab").clicked() {
                                        jump_line = Some(line);
                                    }
                                }
                            }
                            if !output.is_empty() {
                                egui::CollapsingHeader::new(RichText::new("output").size(11.5).color(theme::TEXT_DIM))
                                    .id_salt(("joboutput", i, detail))
                                    .show(ui, |ui| {
                                        ui.add(egui::Label::new(RichText::new(clip(output, 6000)).monospace().size(theme::size::CAPTION)).wrap());
                                    });
                            }
                        });
                    ui.add_space(8.0);
                }
                ChatItem::Note { text, color } => {
                    ui.add(egui::Label::new(RichText::new(text).size(11.5).color(*color)).wrap());
                    if self.change_diffs.contains_key(&i) && ui.add(msg_action(&format!("{}  View changes", icon::DOC))).on_hover_text("The circuit file before and after this AI run").clicked() {
                        view_diff = Some(i);
                    }
                    ui.add_space(10.0);
                }
            }
            i += 1;
        }
        ui.set_opacity(base_opacity);
        if self.agent.is_none() {
            self.suggestions(ui);
        }
        if let Some(r) = clicked_ref {
            self.select_only(&r);
            self.pending_zoom = Some(r);
        }
        if let Some(k) = view_diff {
            self.show_diff = Some(k);
        }
        if let Some(t) = copy {
            ui.ctx().copy_text(t);
            self.toast("Copied the answer".to_string(), theme::TEXT);
        }
        if let Some(t) = edit {
            self.input = t;
            ui.memory_mut(|m| m.request_focus(egui::Id::unique("composer")));
        }
        if let Some(t) = retry {
            self.send(t);
        }
        if let Some(l) = jump_line {
            self.code_jump = Some(l);
            self.tab = Tab::Code;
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
                let mut job = LayoutJob::default();
                job.append(icon::SPARKLE, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(theme::size::SMALL), color: theme::ACCENT, ..Default::default() });
                job.append(&format!("  {label}"), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(theme::size::SMALL), color: theme::TEXT, ..Default::default() });
                let b = egui::Button::new(job)
                    .fill(theme::PANEL_2)
                    .stroke(Stroke::new(1.0, with_alpha(theme::ACCENT, 60)))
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
                fx::typing_dots(ui, theme::ACCENT, time);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(format!("{elapsed}s")).size(11.5).color(theme::TEXT_DIM));
                    ui.add(egui::Label::new(fx::shimmer(&self.activity, theme::size::SMALL, theme::ACCENT, Color32::WHITE, time)).truncate());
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
                    if chip(ui, format!("{r}  ×"), theme::SELECT).on_hover_text("Deselect: the part is no longer sent with the message").clicked() {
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
            .corner_radius(CornerRadius::same(theme::R_MD))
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
                    self.thinking_picker(ui);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if running {
                            let b = egui::Button::new(RichText::new(format!("{}  Stop", icon::STOP)).color(theme::ERROR).strong())
                                .fill(with_alpha(theme::ERROR, 24))
                                .stroke(Stroke::new(1.0, with_alpha(theme::ERROR, 110)))
                                .corner_radius(CornerRadius::same(theme::R_SM));
                            stop_click = ui.add(b).on_hover_text("Stop the AI now").clicked();
                        } else {
                            let can = !self.input.trim().is_empty();
                            send_click = theme::primary_button(ui, &format!("Send  {}", icon::SEND), can, 26.0).on_disabled_hover_text("Write a message first").clicked();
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
            let need = if self.speed.is_some() { 400.0 } else { 300.0 }; // the tok/s label takes ~70 px more
            let hint = if ui.available_width() > need { "Enter to send · Shift+Enter new line" } else { "Enter to send" };
            ui.label(RichText::new(hint).size(theme::size::CAPTION).color(theme::TEXT_FAINT));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let small = |t: &str| RichText::new(t).size(theme::size::CAPTION);
                if self.cfg.active == "claude-code" {
                    let b = egui::Button::new(small("Compact")).frame(false);
                    ui.add_enabled(false, b).on_disabled_hover_text("Claude Code compacts long conversations by itself");
                    ui.label(small("context: auto").color(theme::TEXT_FAINT)).on_hover_text("Claude Code manages its own context");
                    if let Some((tps, _)) = self.speed {
                        ui.label(small(&format!("{tps:.0} tok/s")).color(theme::TEXT_FAINT)).on_hover_text("Claude's output speed on the last request (output tokens / API time)");
                    }
                } else {
                    if let Some((tps, exact)) = self.speed {
                        ui.label(small(&format!("{}{tps:.0} tok/s", if exact { "" } else { "~" })).color(theme::TEXT_FAINT)).on_hover_text(if exact {
                            "Generation speed of the last reply (tokens reported by the server)"
                        } else {
                            "Generation speed, estimated from the streamed text (about 3.3 characters per token)"
                        });
                    }
                    let (used, exact) = self.context_tokens();
                    let limit = self.context_limit();
                    let window = self.model_window;
                    let can = !running && !self.oai_history.is_empty();
                    let b = egui::Button::new(small("Summarize").color(if can { theme::ACCENT } else { theme::TEXT_FAINT })).frame(false);
                    compact = ui
                        .add_enabled(can, b)
                        .on_hover_text("Summarize the older part of this conversation to free up context")
                        .on_disabled_hover_text("Nothing to summarize yet, or the AI is busy")
                        .clicked();
                    let frac = if limit > 0 { used as f32 / limit as f32 } else { 0.0 };
                    let c = if frac > 0.9 { theme::WARN } else { theme::TEXT_FAINT };
                    let txt = if limit > 0 { format!("{:.1}k / {}k", used as f32 / 1000.0, limit / 1000) } else { format!("{:.1}k", used as f32 / 1000.0) };
                    let how = if exact { "measured by the model server on the last request" } else { "estimated: system prompt, tools and chat history" };
                    let win = window.map(|w| format!(" The model's window is {w} tokens.")).unwrap_or_default();
                    ui.label(small(&txt).color(c)).on_hover_text(if limit > 0 {
                        format!("{used} tokens in context ({how}). Older messages are summarized past {limit} (Settings → AI).{win}")
                    } else {
                        format!("{used} tokens in context ({how}). Automatic compaction is off (Settings → AI).{win}")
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
            .default_size(340.0)
            .size_range(300.0..=520.0)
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
                    if fold_header(ui, icon::INFO, &title, &mut open) {
                        self.fold_inspect = open;
                    }
                    if self.fold_inspect {
                        egui::Frame::new().inner_margin(Margin { left: 12, right: 12, top: 4, bottom: 10 }).show(ui, |ui| self.inspect(ui));
                    }
                    let mut open = self.fold_project;
                    if fold_header(ui, icon::FOLDER, "Project", &mut open) {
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
        // the same numbers the Checks list shows: DRC violations + unrouted + ERC errors and warnings
        let n_issues = self.drc.as_ref().map(|d| d.violations.len() + d.unconnected_items.len()).unwrap_or(0)
            + self.netlist.as_ref().map(|n| n.erc.errors + n.erc.warnings).unwrap_or(0);
        let n_parts = self.view.as_ref().map(|v| v.footprints.iter().filter(|f| !f.is_hole()).count()).unwrap_or(0);
        let n_nets = self.view.as_ref().map(|v| v.nets.len()).unwrap_or(0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 40.0), egui::Sense::hover());
        let p = ui.painter().clone();
        p.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::BORDER));
        let tabs = [
            (RightTab::Objects, icon::PARTS, "Parts", n_parts, theme::TEXT_DIM, theme::SELECT),
            (RightTab::Nets, icon::NETS, "Nets", n_nets, theme::TEXT_DIM, theme::VIOLET),
            (RightTab::Checks, icon::CHECKLIST, "Checks", n_issues, if n_issues > 0 { theme::WARN } else { theme::TEXT_DIM }, theme::WARN),
        ];
        let seg = (rect.width() - 8.0) / 3.0;
        for (k, (t, glyph, label, count, count_col, tint)) in tabs.into_iter().enumerate() {
            let on = self.right_tab == t;
            let r = Rect::from_min_size(egui::pos2(rect.left() + 4.0 + k as f32 * seg, rect.top()), egui::vec2(seg, rect.height()));
            let resp = ui.interact(r, egui::Id::unique(("rtab", label)), egui::Sense::click());
            let ig = p.layout_no_wrap(glyph.to_string(), egui::FontId::proportional(15.0), if on { tint } else { theme::TEXT_FAINT });
            let g = p.layout_no_wrap(label.to_string(), egui::FontId::proportional(theme::size::BODY), if on { theme::TEXT } else { theme::TEXT_DIM });
            let cg = p.layout_no_wrap(count.to_string(), egui::FontId::proportional(11.0), if on { theme::TEXT } else { count_col });
            let full = ig.size().x + 6.0 + g.size().x + 6.0 + cg.size().x + 10.0;
            let with_label = full <= seg - 6.0;
            let w = if with_label { full } else { ig.size().x + 6.0 + cg.size().x + 10.0 };
            let mut x = r.center().x - w / 2.0;
            if resp.hovered() && !on {
                p.rect_filled(r.shrink2(egui::vec2(2.0, 6.0)), CornerRadius::same(theme::R_SM), theme::PANEL_2);
            }
            p.galley(egui::pos2(x, rect.center().y - ig.size().y / 2.0), ig.clone(), theme::TEXT);
            x += ig.size().x + 6.0;
            if with_label {
                p.galley(egui::pos2(x, rect.center().y - g.size().y / 2.0), g.clone(), theme::TEXT);
                x += g.size().x + 6.0;
            }
            let badge = Rect::from_min_size(egui::pos2(x, rect.center().y - 8.0), egui::vec2(cg.size().x + 10.0, 16.0));
            p.rect_filled(badge, CornerRadius::same(255), if on { with_alpha(tint, 40) } else { theme::PANEL_2 });
            p.galley(badge.center() - cg.size() / 2.0, cg, theme::TEXT);
            if on {
                let line = Rect::from_min_max(egui::pos2(r.left() + 10.0, rect.bottom() - 2.0), egui::pos2(r.right() - 10.0, rect.bottom()));
                p.add(theme::glow_shape(line, 1, tint, 120));
                p.rect_filled(line, CornerRadius::same(1), tint);
            }
            let resp = if with_label { resp } else { resp.on_hover_text(label) };
            if resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if resp.clicked() {
                self.right_tab = t;
            }
        }
    }

    pub(super) fn objects(&mut self, ui: &mut egui::Ui) {
        let Some(v) = &self.view else {
            empty_hint(ui, "No board yet. Press ▶ Build in the top bar.");
            return;
        };
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text(format!("{}  Filter parts", icon::FILTER)).desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let q = self.search.to_lowercase();
        let mut clicked: Option<(String, bool)> = None;
        let mut dbl: Option<String> = None;
        let mut list: Vec<&model::Footprint> = v.footprints.iter().filter(|f| !f.is_hole()).collect();
        list.sort_by(|a, b| model::natural_cmp(&a.reference, &b.reference));
        egui::ScrollArea::vertical().id_salt("objects").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for f in list {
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
                p.text(egui::pos2(badge.right() + 52.0, rect.center().y), egui::Align2::LEFT_CENTER, providers::short(&f.value, 18), egui::FontId::proportional(theme::size::SMALL), theme::TEXT_DIM);
                p.text(egui::pos2(rect.right() - 6.0, rect.center().y), egui::Align2::RIGHT_CENTER, package_name(&f.footprint), egui::FontId::proportional(11.0), theme::TEXT_FAINT);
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
        ui.add(egui::TextEdit::singleline(&mut self.nets_search).hint_text("⌕  Filter nets").desired_width(f32::INFINITY));
        ui.add_space(4.0);
        let q = self.nets_search.to_lowercase();
        let mut clicked = None;
        let mut nets: Vec<&String> = v.nets.iter().collect();
        nets.sort_by(|a, b| model::natural_cmp(a, b));
        egui::ScrollArea::vertical().id_salt("nets").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for n in nets {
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
            self.fold_inspect = true; // the net card lists its pins; "Show on PCB" is there
        }
    }

    pub(super) fn checks(&mut self, ui: &mut egui::Ui) {
        let busy = self.jobs.iter().any(|j| !j.silent);
        let who = self.backend_name();
        let mut send: Option<String> = None;
        let erc = self.netlist.as_ref().map(|n| n.erc.clone());
        let build_err = self.build_status.as_ref().filter(|b| !b.ok).cloned();
        let drc = self.drc.clone();
        let (e, w, u) = drc.as_ref().map(|d| (d.count("error"), d.count("warning"), d.unconnected_items.len())).unwrap_or((0, 0, 0));
        egui::Grid::new("check_summary").num_columns(2).spacing([10.0, 3.0]).show(ui, |ui| {
            if build_err.is_some() {
                ui.label(RichText::new("● Build").color(theme::ERROR).strong());
                ui.label(RichText::new("failed: the results below are from the last good build").color(theme::TEXT_DIM));
                ui.end_row();
            }
            if let Some(erc) = &erc {
                let c = if erc.errors > 0 { theme::ERROR } else if erc.warnings > 0 { theme::WARN } else { theme::ACCENT };
                ui.label(RichText::new("● ERC").color(c).strong());
                ui.label(RichText::new(format!("{} · {}", home::plural(erc.errors, "error"), home::plural(erc.warnings, "warning"))).color(theme::TEXT_DIM));
                ui.end_row();
            }
            let c = if drc.is_none() { theme::TEXT_DIM } else if e > 0 { theme::ERROR } else if w + u > 0 { theme::WARN } else { theme::ACCENT };
            ui.label(RichText::new("● DRC").color(c).strong());
            ui.label(RichText::new(if drc.is_some() { format!("{} · {} · {u} unrouted", home::plural(e, "error"), home::plural(w, "warning")) } else { "not run yet: press Run DRC".into() }).color(theme::TEXT_DIM));
            ui.end_row();
            if let Some(p) = &self.power {
                let (pe, pw) = (p.count("error"), p.count("warning"));
                let c = if pe > 0 { theme::ERROR } else if pw > 0 { theme::WARN } else { theme::ACCENT };
                ui.label(RichText::new("● Power").color(c).strong());
                let peak = p.supply().map(|r| r.current).fold(0.0f32, f32::max);
                ui.label(RichText::new(format!("{} · {} · {peak:.2} A peak", home::plural(pe, "error"), home::plural(pw, "warning"))).color(theme::TEXT_DIM));
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(!busy, egui::Button::new("✓ Run DRC")).on_hover_text("Design-rule check: clearances, unrouted connections, board edge").clicked() {
                self.run_tool("Check", "check.py", &[]);
            }
            let has = e + w + u > 0 || erc.as_ref().is_some_and(|x| x.errors + x.warnings + x.unconnected.len() > 0);
            let fix = egui::Button::new(RichText::new(format!("Ask {} to fix", providers::short(&who, 18))).color(if has { theme::BG } else { theme::TEXT_DIM }).strong())
                .fill(if has { theme::ACCENT } else { theme::CARD });
            let why = if self.agent.is_some() { "The AI is busy" } else { "Nothing to fix: run DRC first, or everything passes" };
            if ui.add_enabled(has && self.agent.is_none(), fix).on_disabled_hover_text(why).clicked() {
                send = Some(if e + w + u > 0 { P_FIX_DRC.into() } else { P_FIX_ERC.into() });
            }
        });
        ui.add_space(6.0);
        let mut focus: Option<(Option<model::P>, Vec<String>, Option<String>)> = None;
        let mut jump_line: Option<usize> = None;
        let empty_drc = model::Drc::default();
        let drc_ref = drc.as_ref().unwrap_or(&empty_drc);
        egui::ScrollArea::vertical().id_salt("checks").auto_shrink([false, false]).show(ui, |ui| {
            if let Some(b) = &build_err {
                egui::Frame::new().fill(with_alpha(theme::ERROR, 22)).stroke(Stroke::new(1.0, with_alpha(theme::ERROR, 120))).corner_radius(CornerRadius::same(theme::R_SM)).inner_margin(Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("Build failed").color(theme::ERROR).strong());
                    ui.add(egui::Label::new(RichText::new(&b.message).size(11.5).monospace()).wrap());
                    if let Some(l) = b.line {
                        if ui.button(format!("Go to line {l}")).clicked() {
                            jump_line = Some(l);
                        }
                    }
                });
                ui.add_space(6.0);
            }
            let erc_open = erc.as_ref().is_some_and(|x| x.errors + x.unconnected.len() > 0);
            if drc.is_some() && e + w + u == 0 && build_err.is_none() {
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("✓ All design rules pass").color(theme::ACCENT).strong());
                    let more = if erc_open { "Nothing unrouted. Fix the ERC items below before exporting." } else { "Nothing unrouted. Ready to export." };
                    ui.label(RichText::new(more).color(theme::TEXT_DIM).size(theme::size::SMALL));
                });
            }
            self.power_section(ui, &mut focus, &mut send);
            self.parts_section(ui, &mut focus);
            if let Some(erc) = &erc {
                let msgs: Vec<&model::ErcMsg> = erc.messages.iter().collect();
                if !msgs.is_empty() {
                    ui.label(RichText::new(format!("ERC · {}", msgs.len())).size(theme::size::CAPTION).strong().color(theme::TEXT_DIM));
                    let refs: Vec<String> = self.view.as_ref().map(|v| v.footprints.iter().map(|f| f.reference.clone()).collect()).unwrap_or_default();
                    for m in msgs {
                        let col = if m.level == "error" { theme::ERROR } else { theme::WARN };
                        // the parts it names ("…/U3."): click the card to select and zoom to them
                        let named: Vec<String> = m.message.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|t| refs.iter().any(|r| r == t)).map(String::from).collect();
                        let r = egui::Frame::new().fill(theme::PANEL_2).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(theme::R_SM)).inner_margin(Margin::symmetric(8, 5)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_top(|ui| {
                                ui.add_sized([12.0, 16.0], egui::Label::new(RichText::new("●").color(col).size(10.0)));
                                ui.vertical(|ui| {
                                    ui.add(egui::Label::new(RichText::new(&m.message).size(11.5)).wrap());
                                    if !named.is_empty() {
                                        ui.label(RichText::new(format!("Click to show {}", named.join(", "))).size(theme::size::CAPTION).color(theme::TEXT_FAINT));
                                    }
                                });
                            });
                        }).response;
                        if !named.is_empty() {
                            let r = r.interact(egui::Sense::click());
                            if r.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if r.clicked() {
                                focus = Some((None, named.clone(), None));
                            }
                        }
                        ui.add_space(3.0);
                    }
                } else if erc.warnings + erc.errors > 0 {
                    ui.label(RichText::new(format!("ERC · {} (rebuild to list them)", erc.warnings + erc.errors)).size(theme::size::CAPTION).strong().color(theme::TEXT_DIM));
                }
            }
            for (group, items) in [("DRC VIOLATIONS", &drc_ref.violations), ("UNROUTED", &drc_ref.unconnected_items)] {
                if items.is_empty() {
                    continue;
                }
                ui.label(RichText::new(format!("{group} · {}", items.len())).size(theme::size::CAPTION).strong().color(theme::TEXT_DIM));
                for vi in items.iter() {
                    let col = match vi.severity.as_str() {
                        "error" => theme::ERROR,
                        "warning" => theme::WARN,
                        _ => theme::INFO,
                    };
                    let r = egui::Frame::new()
                        .fill(theme::PANEL_2)
                        .stroke(Stroke::new(1.0, theme::BORDER))
                        .corner_radius(CornerRadius::same(theme::R_SM))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(col).size(10.0));
                                ui.label(RichText::new(vi.kind.replace('_', " ")).strong().size(theme::size::SMALL));
                            });
                            ui.add(egui::Label::new(RichText::new(&vi.description).size(11.5).color(theme::TEXT_DIM)).wrap());
                            for it in vi.items.iter().take(2) {
                                ui.add(egui::Label::new(RichText::new(format!("· {}", it.description)).size(theme::size::CAPTION).color(theme::TEXT_FAINT)).truncate());
                            }
                        })
                        .response
                        .interact(egui::Sense::click());
                    if r.hovered() {
                        ui.painter().rect_stroke(r.rect, CornerRadius::same(theme::R_SM), Stroke::new(1.0, with_alpha(col, 140)), egui::StrokeKind::Inside);
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if r.clicked() {
                        focus = Some((vi.first_pos(), vi.refs(), vi.net()));
                    }
                    ui.add_space(3.0);
                }
            }
        });
        if let Some(l) = jump_line {
            self.code_jump = Some(l);
            self.tab = Tab::Code;
        }
        if let Some((pos, refs, net)) = focus {
            self.focus_marker = pos;
            if self.power.as_ref().is_some_and(|p| p.findings.iter().any(|f| f.pos.is_some() && f.pos == pos)) {
                self.layers.current = true; // a power finding: show the current around it
            }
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

    /// Checks tab: what tools/power.py found. Rails with their current and worst voltage drop, regulators, hot spots.
    fn power_section(&mut self, ui: &mut egui::Ui, focus: &mut Option<(Option<model::P>, Vec<String>, Option<String>)>, send: &mut Option<String>) {
        let Some(p) = self.power.clone() else {
            return;
        };
        let who = self.backend_name();
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}  POWER · {}", icon::BOLT, home::plural(p.supply().count(), "rail"))).size(theme::size::CAPTION).strong().color(theme::TEXT_DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let on = self.layers.current;
                let b = egui::Button::new(RichText::new(if on { "Hide current" } else { "Show current" }).size(theme::size::SMALL).color(if on { theme::ACCENT } else { theme::TEXT }))
                    .fill(if on { with_alpha(theme::ACCENT, 28) } else { theme::CARD });
                if ui.add(b).on_hover_text("The current view (I): current density in the copper, particles that move the way the current flows").clicked() {
                    self.layers.current = !on;
                    self.tab = Tab::Pcb;
                }
            });
        });
        theme::card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 2.0;
            let worst = p.rails.iter().map(|r| r.max_drop_mv).fold(1.0f32, f32::max);
            for r in &p.rails {
                let row = ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(10.0, 16.0), egui::Sense::hover());
                    ui.painter().circle_filled(dot.center(), 3.5, theme::net_color(&r.net));
                    let cell = |ui: &mut egui::Ui, w: f32, text: &str, font: egui::FontId, color: Color32, align: egui::Align2| {
                        let (c, _) = ui.allocate_exact_size(egui::vec2(w, 16.0), egui::Sense::hover());
                        let at = if align == egui::Align2::RIGHT_CENTER { c.right_center() } else { c.left_center() };
                        ui.painter().with_clip_rect(c).text(at, align, text, font, color);
                    };
                    cell(ui, 62.0, &r.net, egui::FontId::proportional(theme::size::SMALL), theme::TEXT, egui::Align2::LEFT_CENTER);
                    if let Some(note) = &r.note {
                        ui.label(RichText::new(note).size(theme::size::CAPTION).color(theme::TEXT_FAINT));
                        return;
                    }
                    cell(ui, 54.0, &format!("{:.2} A", r.current), egui::FontId::monospace(theme::size::SMALL), theme::TEXT, egui::Align2::RIGHT_CENTER);
                    ui.add_space(4.0);
                    let pct = r.loads.iter().find(|l| Some(&l.reference) == r.worst_load.as_ref()).and_then(|l| l.pct);
                    let col = if pct.unwrap_or(0.0) > 5.0 { theme::ERROR } else if pct.unwrap_or(0.0) > 2.5 { theme::WARN } else { theme::ACCENT };
                    let (bar, _) = ui.allocate_exact_size(egui::vec2((ui.available_width() - 70.0).max(20.0), 16.0), egui::Sense::hover());
                    let track = Rect::from_center_size(bar.center(), egui::vec2(bar.width(), 5.0));
                    ui.painter().rect_filled(track, 3.0, theme::PANEL_2);
                    let f = (r.max_drop_mv / worst).clamp(0.02, 1.0);
                    ui.painter().rect_filled(Rect::from_min_size(track.min, egui::vec2(track.width() * f, track.height())), 3.0, col);
                    let sign = if r.ground { "+" } else { "\u{2212}" };
                    ui.label(RichText::new(format!("{sign}{:.1} mV", r.max_drop_mv)).size(theme::size::SMALL).monospace().color(if r.ground { theme::TEXT_DIM } else { col }));
                });
                let hint = match (&r.worst_load, r.ground) {
                    (Some(w), false) => format!("{}: {} from {}. {} sees the largest drop. Copper loss {:.1} mW. Click to show the net.", r.net, home::plural(r.loads.len(), "load"), r.sources.join(", "), w, r.loss_w * 1000.0),
                    (Some(w), true) => format!("{}: return current to {}. The ground under {} sits highest. Copper loss {:.1} mW.", r.net, r.sources.join(", "), w, r.loss_w * 1000.0),
                    _ => r.net.clone(),
                };
                let resp = row.response.interact(egui::Sense::click()).on_hover_text(hint);
                if resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if resp.clicked() {
                    let at = r.loads.iter().find(|l| Some(&l.reference) == r.worst_load.as_ref()).and_then(|l| l.at);
                    *focus = Some((at, r.worst_load.iter().cloned().collect(), Some(r.net.clone())));
                    self.layers.current = true;
                }
            }
            for part in &p.parts {
                let col = if part.tj > 125.0 { theme::ERROR } else if part.tj > 100.0 { theme::WARN } else { theme::TEXT_DIM };
                ui.label(RichText::new(format!("{}  {} burns {:.2} W, about {:.0} °C inside ({})", icon::CHIP, part.reference, part.p_w, part.tj, if part.linear { "linear" } else { "switching" })).size(theme::size::CAPTION).color(col));
            }
        });
        ui.add_space(4.0);
        for f in &p.findings {
            let col = if f.severity == "error" { theme::ERROR } else { theme::WARN };
            let r = egui::Frame::new().fill(theme::PANEL_2).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(theme::R_SM)).inner_margin(Margin::symmetric(8, 5)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(icon::BOLT).color(col).size(12.0));
                    ui.add(egui::Label::new(RichText::new(&f.what).size(11.5)).wrap());
                });
            }).response.interact(egui::Sense::click());
            if r.hovered() {
                ui.painter().rect_stroke(r.rect, CornerRadius::same(theme::R_SM), Stroke::new(1.0, with_alpha(col, 140)), egui::StrokeKind::Inside);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() {
                *focus = Some((f.pos, f.refs.clone(), Some(f.net.clone())));
                self.layers.current = true;
            }
            ui.add_space(3.0);
        }
        ui.horizontal_wrapped(|ui| {
            let idle = self.agent.is_none();
            if !p.findings.is_empty() {
                let b = egui::Button::new(RichText::new(format!("{}  Ask {} to fix", icon::SPARKLE, providers::short(&who, 14))).strong().color(theme::BG)).fill(theme::ACCENT);
                if ui.add_enabled(idle, b).on_disabled_hover_text("The AI is busy").clicked() {
                    *send = Some(P_FIX_POWER.into());
                }
            }
            if !p.assumed.is_empty() {
                if ui.add_enabled(idle, egui::Button::new(format!("{}  Look up real currents", icon::GLOBE))).on_hover_text(format!("{} are estimates for {}. The AI reads the datasheets and writes CURRENTS into the circuit file.", "The currents", p.assumed.join(", "))).clicked() {
                    *send = Some(P_SET_CURRENTS.into());
                }
            }
        });
        if !p.assumed.is_empty() {
            ui.label(RichText::new(format!("Currents estimated for {}: set CURRENTS in the circuit for real numbers.", home::plural(p.assumed.len(), "part"))).size(theme::size::CAPTION).color(theme::TEXT_FAINT));
        }
        ui.add_space(8.0);
    }

    /// Checks tab: the Parts Lab's board rules (tools/partlab.py board): problems first, a button to the Lab.
    fn parts_section(&mut self, ui: &mut egui::Ui, focus: &mut Option<(Option<model::P>, Vec<String>, Option<String>)>) {
        let Some(b) = self.lab.board.clone().filter(|b| !b.checks.is_empty()) else {
            return;
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("{}  PARTS · {} known", icon::PARTS, b.matched.len())).size(theme::size::CAPTION).strong().color(theme::TEXT_DIM));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui.add(egui::Button::new(RichText::new("Open Parts Lab").size(theme::size::SMALL))).on_hover_text("Every check with its simulated values (Ctrl+5)").clicked() {
                    self.lab.selected = "_board".into();
                    self.lab.sim.mode = super::labsim::LabMode::Parts;
                    self.tab = Tab::Lab;
                }
            });
        });
        let bad: Vec<&lab::BoardCheck> = b.checks.iter().filter(|c| c.status == "fail" || c.status == "warn").collect();
        if bad.is_empty() {
            ui.label(RichText::new(format!("{}  {} checks pass: supply, decoupling, pull-ups, LED current, crystal, USB-C", icon::CHECK, b.checks.len())).size(theme::size::SMALL).color(theme::ACCENT));
        }
        for c in bad {
            let col = lab::st_color(&c.status);
            let r = egui::Frame::new().fill(theme::PANEL_2).stroke(Stroke::new(1.0, theme::BORDER)).corner_radius(CornerRadius::same(theme::R_SM)).inner_margin(Margin::symmetric(8, 5)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.label(RichText::new(icon::PARTS).color(col).size(12.0));
                    ui.add(egui::Label::new(RichText::new(c.what.replace(" kohm", " kΩ").replace(" ohm", " Ω")).size(11.5)).wrap());
                });
            }).response.interact(egui::Sense::click());
            if r.hovered() {
                ui.painter().rect_stroke(r.rect, CornerRadius::same(theme::R_SM), Stroke::new(1.0, with_alpha(col, 140)), egui::StrokeKind::Inside);
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if r.clicked() {
                let at = self.view.as_ref().and_then(|v| v.footprints.iter().find(|f| c.refs.first() == Some(&f.reference)).map(|f| f.pos));
                *focus = Some((at, c.refs.clone(), None));
            }
            ui.add_space(3.0);
        }
        ui.add_space(8.0);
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
            if theme::primary_button(ui, &format!("{}  Explain", icon::SPARKLE), !busy, 24.0).on_hover_text(format!("Explain the {target}")).clicked() {
                send = Some(if sel.is_empty() { P_EXPLAIN_BOARD.into() } else { p_explain(&list) });
            }
            if ui.button(format!("{}  Change…", icon::EDIT)).on_hover_text("Write what to change in the Copilot box").clicked() {
                let head = if sel.is_empty() { "Change the board: ".to_string() } else { format!("Change {list}: ") };
                if !self.input.starts_with(&head) {
                    self.input = format!("{head}{}", self.input.trim_start());
                }
                ui.memory_mut(|m| m.request_focus(egui::Id::unique("composer")));
            }
            if ui.add_enabled(!busy, egui::Button::new(format!("{}  Review", icon::CHECKLIST))).on_hover_text(format!("Review the {target} without changing it")).clicked() {
                send = Some(if sel.is_empty() { P_REVIEW_BOARD.into() } else { p_review(&list) });
            }
            if ui.button(if sel.is_empty() { icon::FIT } else { icon::ZOOM_IN }).on_hover_text(if sel.is_empty() { "Fit the board in the view (F)" } else { "Zoom to the selection" }).clicked() {
                if let Some(f) = sel.first() {
                    self.pending_zoom = Some(f.reference.clone());
                } else {
                    self.fit_glide = true;
                }
                if matches!(self.tab, Tab::Schematic | Tab::Code) {
                    self.tab = Tab::Pcb;
                }
            }
        });
        ui.add_space(6.0);
        if sel.is_empty() {
            if let Some(net) = self.hl_net.clone() {
                // a highlighted net is the selection: show what it connects
                // pins grouped by part: "U1 19 57", one chip per part (click selects it)
                let mut parts: Vec<(String, Vec<String>)> = Vec::new();
                for f in &v.footprints {
                    let mut seen = BTreeSet::new();
                    let nums: Vec<String> = f.pads.iter().filter(|p| p.net == net && seen.insert(p.num.clone())).map(|p| p.num.clone()).collect();
                    if !nums.is_empty() {
                        parts.push((f.reference.clone(), nums));
                    }
                }
                parts.sort_by(|a, b| model::natural_cmp(&a.0, &b.0));
                let n_pins: usize = parts.iter().map(|p| p.1.len()).sum();
                let tracks = v.tracks.iter().filter(|t| t.net == net).count();
                let mut clear = false;
                let mut pick: Option<String> = None;
                let mut show_pcb = false;
                theme::card().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(&net).size(theme::size::TITLE).strong().color(theme::net_color(&net)));
                        ui.label(RichText::new(format!("net · {} on {} · {}", home::plural(n_pins, "pin"), home::plural(parts.len(), "part"), home::plural(tracks, "track"))).size(12.0).color(theme::TEXT_DIM));
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                        for (r, nums) in &parts {
                            let label = format!("{r} · {}", nums.join(" "));
                            if chip(ui, label, theme::TEXT_DIM).on_hover_text(format!("Select {r}")).clicked() {
                                pick = Some(r.clone());
                            }
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        if ui.add_enabled(self.tab != Tab::Pcb, egui::Button::new("Show on PCB")).clicked() {
                            show_pcb = true;
                        }
                        if ui.button("Clear highlight").clicked() {
                            clear = true;
                        }
                    });
                });
                if clear {
                    self.hl_net = None;
                }
                if show_pcb {
                    self.tab = Tab::Pcb;
                }
                if let Some(r) = pick {
                    self.select_only(&r);
                }
            } else {
                ui.label(RichText::new("Nothing selected. Click a part on the board or in Objects. Shift-click adds to the selection.").size(theme::size::SMALL).color(theme::TEXT_DIM));
            }
        }
        let mut net_click: Option<String> = None;
        for f in &sel {
            theme::card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&f.reference).size(theme::size::TITLE).strong().color(theme::SELECT));
                    ui.label(RichText::new(&f.value).size(14.0));
                });
                let (lib, name) = f.footprint.split_once(':').unwrap_or(("", f.footprint.as_str()));
                ui.add(egui::Label::new(RichText::new(name).size(11.5).color(theme::TEXT_DIM)).wrap()).on_hover_text(format!("Footprint library: {lib}"));
                let (desc, url) = split_url(&f.description);
                if !desc.is_empty() {
                    ui.add(egui::Label::new(RichText::new(desc).size(11.5).color(theme::TEXT_DIM)).wrap());
                }
                if let Some(u) = url.or_else(|| f.fields.get("Datasheet").filter(|d| d.starts_with("http")).cloned()) {
                    ui.hyperlink_to(RichText::new("Datasheet ↗").size(12.0), u);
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
                        if key.starts_with("KiLib") || key.starts_with("Sim") || key == "Datasheet" {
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
                ui.label(theme::section_label("PADS"));
                let mut seen = BTreeSet::new();
                // pads sharing a number (e.g. a SOT-223 tab) are one electrical pin: list once
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
                    for p in f.pads.iter().filter(|p| seen.insert((p.num.clone(), p.net.clone()))) {
                        if p.net.is_empty() {
                            ui.label(RichText::new(format!("{} nc", p.num)).size(11.5).color(theme::TEXT_FAINT)).on_hover_text("Not connected");
                            continue;
                        }
                        if chip(ui, format!("{} {}", p.num, p.net), theme::pin_color(&p.net)).on_hover_text("Highlight net").clicked() {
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
        ui.label(RichText::new(&self.board).size(theme::size::SUBHEAD).strong());
        if let Some(v) = &self.view {
            let bottom = v.tracks.iter().any(|t| t.layer.starts_with('B')) || v.zones.iter().any(|z| z.layer.starts_with('B'));
            ui.label(RichText::new(format!("{:.1} × {:.1} mm · {}", v.bbox[2] - v.bbox[0], v.bbox[3] - v.bbox[1], if bottom { "2 copper layers" } else { "top copper only" })).size(12.0).color(theme::TEXT_DIM));
        }
        if !self.project_desc.is_empty() {
            ui.add_space(4.0);
            ui.add(egui::Label::new(RichText::new(&self.project_desc).size(theme::size::SMALL).color(theme::TEXT)).wrap());
        }
        let iso = self.files.render_dir.join("iso.png");
        if iso.exists() {
            if let Some(src) = self.file_image(&iso) {
                ui.add_space(6.0);
                let w = ui.available_width();
                ui.add(egui::Image::new(src).fit_to_exact_size(egui::vec2(w, w * 0.56)).maintain_aspect_ratio(true).corner_radius(CornerRadius::same(theme::R_SM)));
            }
        }
        ui.add_space(6.0);
        if let Some(v) = &self.view {
            let parts: Vec<&model::Footprint> = v.footprints.iter().filter(|f| !f.is_hole()).collect();
            let holes = v.footprints.len() - parts.len();
            let lcsc = parts.iter().filter(|f| f.fields.get("LCSC").is_some_and(|c| !c.is_empty())).count();
            egui::Grid::new("project_stats").num_columns(2).spacing([16.0, 3.0]).show(ui, |ui| {
                let row = |ui: &mut egui::Ui, k: &str, val: String, c: Color32| {
                    ui.label(RichText::new(k).size(12.0).color(theme::TEXT_DIM));
                    ui.label(RichText::new(val).size(theme::size::SMALL).color(c));
                    ui.end_row();
                };
                row(ui, "Parts", parts.len().to_string(), theme::TEXT);
                if holes > 0 {
                    row(ui, "Mounting holes", holes.to_string(), theme::TEXT);
                }
                row(ui, "Nets", v.nets.len().to_string(), theme::TEXT);
                row(ui, "Tracks · vias", format!("{} · {}", v.tracks.len(), v.vias.len()), theme::TEXT);
                let c = if lcsc == parts.len() { theme::ACCENT } else { theme::WARN };
                row(ui, "LCSC numbers", format!("{lcsc} of {}", parts.len()), c);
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
                Tab::Lab => self.lab_view(ui, time),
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
                        stop = ui.add(egui::Button::new(RichText::new("■ Stop").color(theme::ERROR).size(theme::size::SMALL)).fill(with_alpha(theme::ERROR, 20))).clicked();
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
                        for (label, t, tip) in [(format!("{}  2D", icon::GRID), Tab::Pcb, "Board layout"), (format!("{}  3D", icon::CUBE), Tab::Render, "Live 3D model")] {
                            let on = self.tab == t;
                            let b = egui::Button::new(RichText::new(label).strong().color(if on { theme::ACCENT } else { theme::TEXT_DIM }))
                                .fill(if on { with_alpha(theme::ACCENT, 28) } else { Color32::TRANSPARENT })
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
                        if theme::icon_button(ui, icon::FIT, theme::TEXT_DIM, true, "Fit the board (F)").clicked() {
                            if self.tab == Tab::Pcb {
                                self.fit_glide = true;
                            } else {
                                self.viewer.preset(Preset::Iso);
                                self.preset3d = Some(Preset::Iso);
                            }
                        }
                        if self.tab == Tab::Pcb {
                            let on = self.layers.current;
                            let tip = if self.power.is_some() { "Current view (I): what the copper carries, voltage drop, hot spots" } else { "Current view (I): runs the check first" };
                            if theme::icon_button(ui, icon::BOLT, if on { canvas::heat_color(12.0, 1.0) } else { theme::TEXT_DIM }, true, tip).clicked() {
                                self.toggle_current();
                            }
                            if theme::icon_button(ui, icon::RULER, if self.measure_on { theme::SELECT } else { theme::TEXT_DIM }, true, "Measure (M): click two points").clicked() {
                                self.measure_on = !self.measure_on;
                                self.measure_pts.clear();
                            }
                        }
                        if theme::icon_button(ui, icon::KEYBOARD, if self.show_keys { theme::ACCENT } else { theme::TEXT_DIM }, true, "Keyboard shortcuts and mouse (F1)").clicked() {
                            self.show_keys = !self.show_keys;
                        }
                    });
                });
            });
        if ctx.input(|i| i.key_pressed(egui::Key::F1)) {
            self.show_keys = !self.show_keys;
        }
        if self.show_keys {
            egui::Area::new(egui::Id::unique("keys_sheet"))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(egui::pos2(rect.left() + 12.0, rect.bottom() - 54.0))
                .show(ctx, |ui| {
                    overlay_frame().inner_margin(Margin::same(12)).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(theme::section_label("SHORTCUTS"));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if theme::icon_button(ui, icon::CLOSE, theme::TEXT_DIM, true, "Close (F1)").clicked() {
                                    self.show_keys = false;
                                }
                            });
                        });
                        ui.set_width(300.0);
                        egui::Grid::new("keys_grid").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                            for (k, what) in [
                                ("Click", "Select a part or net"),
                                ("Shift-click", "Add to the selection"),
                                ("Double-click", "Zoom to the part"),
                                ("Right-click", "Actions: rotate, flip, lock, ask the AI"),
                                ("Drag · wheel", "Pan · zoom"),
                                ("F", "Fit the board"),
                                ("R", "Rotate the selection 90°"),
                                ("Arrows", "Nudge the selection 0.5 mm (Shift: 0.1 mm)"),
                                ("M", "Measure: click two points"),
                                ("I", "Current view: amps, voltage drop, hot spots"),
                                ("Shift F", "Flip the selection to the other side"),
                                ("Ctrl Z", "Undo the last change (again: redo)"),
                                ("Ctrl K", "Command palette: commands, parts, nets"),
                                ("Ctrl 1 … 5", "Schematic · Code · PCB · 3D · Lab"),
                                ("Ctrl Enter · Ctrl S", "Lab: run the firmware · save it"),
                                ("Esc", "Clear the selection"),
                                ("Enter", "Send to the Copilot (Shift+Enter: new line)"),
                            ] {
                                ui.label(RichText::new(k).size(12.0).monospace().color(theme::TEXT));
                                ui.label(RichText::new(what).size(12.0).color(theme::TEXT_DIM));
                                ui.end_row();
                            }
                        });
                    });
                });
        }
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
                            job.append(&format!("{}  {e}", icon::ERROR), 0.0, f(if e > 0 { theme::ERROR } else { theme::TEXT_DIM }));
                            job.append(&format!("     {}  {w}", icon::WARNING), 0.0, f(if w > 0 { theme::WARN } else { theme::TEXT_DIM }));
                            job.append(&format!("     {}  {u} unrouted", icon::ROUTE), 0.0, f(if u > 0 { theme::WARN } else { theme::TEXT_DIM }));
                            if let Some(p) = &self.power {
                                let n = p.findings.len();
                                let c = if p.count("error") > 0 { theme::ERROR } else if n > 0 { theme::WARN } else { theme::TEXT_DIM };
                                job.append(&format!("     {}  {n}", icon::BOLT), 0.0, f(c));
                            }
                            egui::WidgetText::from(job)
                        } else {
                            let erc = self.netlist.as_ref().map(|n| (n.erc.errors, n.erc.warnings)).unwrap_or((0, 0));
                            let t = match erc {
                                (0, 0) => "DRC not run".to_string(),
                                (0, w) => format!("ERC {} · DRC not run", home::plural(w, "warning")),
                                (e, _) => format!("ERC {} · DRC not run", home::plural(e, "error")),
                            };
                            egui::WidgetText::from(RichText::new(t).color(if erc.0 > 0 { theme::ERROR } else if erc.1 > 0 { theme::WARN } else { theme::TEXT_DIM }))
                        };
                        let b = egui::Button::new(text).fill(Color32::TRANSPARENT).stroke(Stroke::NONE).min_size(egui::vec2(0.0, 26.0));
                        if ui.add(b).on_hover_text("Open the Checks list").clicked() {
                            self.right_tab = RightTab::Checks;
                        }
                        let run = egui::Button::new(RichText::new(format!("{}  Run DRC", icon::CHECKLIST)).strong()).fill(theme::CARD).stroke(Stroke::NONE).min_size(egui::vec2(0.0, 26.0));
                        if ui.add_enabled(!busy, run).on_hover_text("Run the design-rule check (also fills the ratsnest)").clicked() {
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
                if theme::primary_button(ui, &format!("{}  Build", icon::PLAY), !busy, 32.0).clicked() {
                    self.run_tool("Build", "build.py", &["--place"]);
                }
            });
            return;
        }
        // fit into the canvas minus the floating layer list (left) and the bottom bars
        let fit_rect = Rect::from_min_max(rect.min + egui::vec2(if self.layers_open { 150.0 } else { 0.0 }, 0.0), rect.max - egui::vec2(0.0, 44.0));
        if self.need_fit {
            if let Some(v) = &self.view {
                self.cam.fit_now(fit_rect, v.bbox, 36.0);
            }
            self.need_fit = false;
        }
        if let Some(r) = self.pending_zoom.take() {
            self.zoom_to_ref(&r, rect);
        }
        let typing = ui.ctx().egui_wants_keyboard_input();
        let fit_key = ui.input(|i| i.key_pressed(egui::Key::F) && !i.modifiers.shift) && !typing;
        // R rotates the selected parts by 90°, Shift+F flips them (saved to PLACEMENT by tools/edit.py)
        let (rot_key, flip_key) = ui.input(|i| (i.key_pressed(egui::Key::R) && !i.modifiers.ctrl, i.key_pressed(egui::Key::F) && i.modifiers.shift));
        if !typing && (rot_key || flip_key) && !self.selection.is_empty() && !self.jobs.iter().any(|j| !j.silent) {
            let refs: Vec<String> = self.selection.iter().cloned().collect();
            let ops: Vec<serde_json::Value> = refs
                .iter()
                .map(|r| if rot_key { serde_json::json!({"op": "place", "ref": r, "turn": 90}) } else { serde_json::json!({"op": "flip", "ref": r}) })
                .collect();
            let title = format!("{} {}", if rot_key { "Rotate" } else { "Flip" }, refs.join(", "));
            self.run_edit(&title, &serde_json::Value::Array(ops).to_string());
        }
        let m_key = ui.input(|i| i.key_pressed(egui::Key::M) && !i.modifiers.ctrl && !i.modifiers.shift) && !typing;
        if m_key {
            self.measure_on = !self.measure_on;
            self.measure_pts.clear();
        }
        if ui.input(|i| i.key_pressed(egui::Key::I) && !i.modifiers.ctrl && !i.modifiers.shift) && !typing {
            self.toggle_current();
        }
        if self.measure_on && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.measure_on = false;
            self.measure_pts.clear();
        }
        // arrow keys nudge the selection 0.5 mm (Shift: 0.1 mm) through tools/edit.py; Ctrl+Z undoes
        let nudge = ui.input(|i| {
            let st = if i.modifiers.shift { 0.1 } else { 0.5 };
            let mut d = [0.0f32, 0.0];
            if i.key_pressed(egui::Key::ArrowLeft) { d[0] -= st; }
            if i.key_pressed(egui::Key::ArrowRight) { d[0] += st; }
            if i.key_pressed(egui::Key::ArrowUp) { d[1] -= st; }
            if i.key_pressed(egui::Key::ArrowDown) { d[1] += st; }
            d
        });
        if !typing && nudge != [0.0, 0.0] && !self.selection.is_empty() && self.agent.is_none() && !self.jobs.iter().any(|j| !j.silent) {
            let refs: Vec<String> = self.selection.iter().cloned().collect();
            let ops: Vec<serde_json::Value> = refs.iter().map(|r| serde_json::json!({"op": "place", "ref": r, "by": nudge})).collect();
            self.run_edit(&format!("Nudge {}", refs.join(", ")), &serde_json::Value::Array(ops).to_string());
        }
        if std::mem::take(&mut self.fit_glide) || fit_key {
            if let Some(v) = &self.view {
                self.cam.fit(fit_rect, v.bbox, 36.0);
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
                    power: self.power.as_ref(),
                    heat: [self.heat_tex[0].as_ref().map(|t| t.id()), self.heat_tex[1].as_ref().map(|t| t.id())],
                    cam: &mut self.cam,
                    layers: self.layers,
                    selection: &self.selection,
                    ai_focus,
                    hl_net: self.hl_net.as_deref(),
                    focus_marker: self.focus_marker,
                    time,
                    sel_age: (time - self.sel_since) as f32,
                    scan: if std::env::var("AIPCB_FX").is_ok() { Some(theme::SELECT) } else { self.jobs.iter().find(|j| !j.silent).and_then(|j| match j.title.as_str() {
                        "Build" => Some(theme::ACCENT),
                        "Autoroute" => Some(theme::SELECT),
                        "Check" => Some(theme::WARN),
                        "Export fab files" => Some(theme::ACCENT),
                        _ => None,
                    }) },
                },
            )
        };
        let measure_click = if self.measure_on { out.response.as_ref().filter(|r| r.clicked()).and_then(|r| r.interact_pointer_pos()) } else { None };
        if self.measure_on {
            if let Some(p) = measure_click {
                if self.measure_pts.len() >= 2 {
                    self.measure_pts.clear();
                }
                self.measure_pts.push(self.cam.to_board(rect, p));
            }
        } else if let Some((r, add)) = out.clicked_ref {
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

        // cursor position and zoom (for the readout), measuring
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| rect.contains(*p));
        if let Some(v) = &self.view {
            self.cursor_mm = hover.map(|p| {
                let b = self.cam.to_board(rect, p);
                [b[0] - v.bbox[0], b[1] - v.bbox[1]]
            });
            let (bw, bh) = ((v.bbox[2] - v.bbox[0]).max(1.0), (v.bbox[3] - v.bbox[1]).max(1.0));
            let fit_s = ((fit_rect.width() - 72.0) / bw).min((fit_rect.height() - 72.0) / bh).max(0.01);
            self.zoom_pct = self.cam.scale / fit_s * 100.0;
        }
        if self.measure_on {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            let painter = ui.painter_at(rect);
            let mut pts = self.measure_pts.clone();
            if pts.len() == 1 {
                if let Some(h) = hover {
                    pts.push(self.cam.to_board(rect, h));
                }
            }
            for p in &pts {
                painter.circle_filled(self.cam.to_screen(rect, *p), 3.5, theme::SELECT);
            }
            if pts.len() == 2 {
                let (a, b) = (self.cam.to_screen(rect, pts[0]), self.cam.to_screen(rect, pts[1]));
                painter.line_segment([a, b], Stroke::new(1.5, theme::SELECT));
                let (dx, dy) = (pts[1][0] - pts[0][0], pts[1][1] - pts[0][1]);
                let t = format!("{:.2} mm   dx {:.2}  dy {:.2}", (dx * dx + dy * dy).sqrt(), dx.abs(), dy.abs());
                let g = painter.layout_no_wrap(t, egui::FontId::proportional(13.0), theme::TEXT);
                let r = Rect::from_center_size(a + (b - a) / 2.0 + egui::vec2(0.0, -16.0), g.size() + egui::vec2(14.0, 8.0));
                painter.rect_filled(r, CornerRadius::same(theme::R_SM), with_alpha(theme::BG, 235));
                painter.rect_stroke(r, CornerRadius::same(theme::R_SM), Stroke::new(1.0, with_alpha(theme::SELECT, 120)), egui::StrokeKind::Inside);
                painter.galley(r.center() - g.size() / 2.0, g, theme::TEXT);
            }
        }
        // readout (top-right): cursor in board mm, zoom, measure state
        egui::Area::new(egui::Id::unique("readout"))
            .order(egui::Order::Middle)
            .pivot(egui::Align2::RIGHT_TOP)
            .fixed_pos(egui::pos2(rect.right() - 12.0, rect.top() + 12.0))
            .interactable(false)
            .show(ui.ctx(), |ui| {
                let pos = self.cursor_mm.map(|c| format!("X {:>6.2}  Y {:>6.2} mm   ", c[0], c[1])).unwrap_or_default();
                let mode = if self.measure_on { "   measuring: click two points · Esc ends" } else { "" };
                // never wrap: the area has no width on its first frame, which broke the text into one character per line
                overlay_frame().inner_margin(Margin::symmetric(8, 3)).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(format!("{pos}{:.0} %{mode}", self.zoom_pct)).monospace().size(theme::size::CAPTION).color(if self.measure_on { theme::SELECT } else { theme::TEXT_DIM })).extend());
                });
            });

        // layers (top-left)
        egui::Area::new(egui::Id::unique("layers2d"))
            .order(egui::Order::Middle)
            .fixed_pos(rect.left_top() + egui::vec2(12.0, 12.0))
            .show(ui.ctx(), |ui| {
                overlay_frame().show(ui, |ui| {
                    ui.set_width(if self.layers_open { 128.0 } else { 70.0 });
                    ui.spacing_mut().item_spacing.y = 1.0;
                    let head = ui
                        .add(egui::Label::new(RichText::new(format!("{}  LAYERS  {}", icon::LAYERS, if self.layers_open { "▾" } else { "▸" })).size(theme::size::CAPTION).strong().color(theme::TEXT_DIM)).sense(egui::Sense::click()))
                        .on_hover_text(if self.layers_open { "Fold the layer list away" } else { "Show the layer list" });
                    if head.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if head.clicked() {
                        self.layers_open = !self.layers_open;
                    }
                    if !self.layers_open {
                        return;
                    }
                    ui.add_space(3.0);
                    let _ = layer_row(ui, &mut self.layers.top, "Top copper", theme::CU_TOP);
                    let _ = layer_row(ui, &mut self.layers.bottom, "Bottom copper", theme::CU_BOT);
                    let _ = layer_row(ui, &mut self.layers.zones, "Zones", with_alpha(theme::CU_TOP, 120));
                    let _ = layer_row(ui, &mut self.layers.silk, "Silkscreen", theme::SILK);
                    layer_row(ui, &mut self.layers.ratsnest, "Ratsnest", theme::SELECT)
                        .on_hover_text("Unrouted connections, from the design-rule check (it runs by itself after each Build or edit)");
                    let _ = layer_row(ui, &mut self.layers.drc, "DRC markers", theme::WARN);
                    layer_row(ui, &mut self.layers.current, "Current", canvas::heat_color(12.0, 1.0))
                        .on_hover_text("Current density, voltage drop and hot spots from the last check (I)");
                });
            });

        // net highlight or a hint (bottom-centre; above the corner pills when the canvas is narrow)
        let hl = self.hl_net.clone();
        let narrow = rect.width() < 1080.0; // the full hint needs ~420 px between the view bar and the checks pill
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
                            if ui.add(egui::Button::new(RichText::new("Explain").size(theme::size::SMALL))).clicked() {
                                self.send(format!("Explain the net {n}: what it carries, which parts it connects, and how it is routed. Is the routing adequate for its current?"));
                            }
                            if ui.add(egui::Button::new(RichText::new("✕").size(theme::size::SMALL)).frame(false)).on_hover_text("Clear highlight (Esc)").clicked() {
                                self.hl_net = None;
                            }
                        } else {
                            let t = if narrow { "Shift-click adds · Right-click: actions · R rotates" } else { "Click a part to inspect · Shift-click to add · Right-click for actions · R rotates, Shift+F flips" };
                            ui.label(RichText::new(t).size(12.0).color(theme::TEXT_DIM));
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
                        ui.label(RichText::new("3D VIEW").size(theme::size::CAPTION).strong().color(theme::TEXT_DIM));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if exporting || self.viewer.is_loading() {
                                ui.add(egui::Spinner::new().size(theme::size::CAPTION).color(theme::ACCENT));
                            } else {
                                ui.label(RichText::new(format!("{} models", self.viewer.part_count())).size(theme::size::CAPTION).color(theme::ACCENT))
                                    .on_hover_text("Parts with a 3D model. Parts without one (and mounting holes) aren't drawn.");
                            }
                        });
                    });
                    ui.add_space(3.0);
                    let _ = layer_row(ui, &mut self.viewer.show_parts, "Parts", theme::PAD);
                    let _ = layer_row(ui, &mut self.viewer.xray, "X-ray board", theme::SELECT);
                    let _ = layer_row(ui, &mut self.viewer.auto_rotate, "Spin", theme::ACCENT);
                    ui.add_space(4.0);
                    ui.label(RichText::new("Explode").size(12.0).color(theme::TEXT_DIM));
                    ui.spacing_mut().slider_width = 138.0;
                    ui.add(egui::Slider::new(&mut self.viewer.explode, 0.0..=1.0).show_value(false));
                    ui.add_space(4.0);
                    if ui.add(egui::Button::new(RichText::new("Photo renders").size(theme::size::SMALL)).min_size(egui::vec2(150.0, 0.0))).on_hover_text("Ray-traced pictures from KiCad").clicked() {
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
                        let on = self.preset3d == Some(p);
                        let b = egui::Button::new(RichText::new(label).size(theme::size::SMALL).color(if on { theme::ACCENT } else { theme::TEXT }))
                            .fill(if on { theme::CARD } else { Color32::TRANSPARENT })
                            .stroke(Stroke::NONE)
                            .min_size(egui::vec2(60.0, 24.0));
                        if ui.add(b).on_hover_text(tip).clicked() {
                            self.viewer.preset(p);
                            self.preset3d = Some(p);
                        }
                    }
                });
            });

        // controls hint (bottom-centre; above the corner pills when the canvas is narrow)
        let narrow = rect.width() < 1080.0; // the full hint needs ~420 px between the view bar and the checks pill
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
        let mut open_editor: Option<Option<usize>> = None;
        egui::Frame::new().fill(theme::PANEL).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(&rel).monospace().color(theme::TEXT));
                ui.label(RichText::new(format!("{} lines · SKiDL", self.code.len())).size(12.0).color(theme::TEXT_DIM));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled(!busy, egui::Button::new("▶ Build")).on_hover_text("Run the circuit, ERC, and sync the board").clicked() {
                        self.run_tool("Build", "build.py", &[]);
                    }
                    let err_line = self.build_status.as_ref().filter(|b| !b.ok).and_then(|b| b.line);
                    if ui.button("Open in editor").on_hover_text("VS Code, Notepad++ or Notepad (Settings → Editor sets another)").clicked() {
                        open_editor = Some(err_line);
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
        if let Some(l) = open_editor {
            self.open_in_editor(l);
        }
        let err = self.build_status.as_ref().filter(|b| !b.ok).cloned();
        if let Some(b) = &err {
            egui::Frame::new().fill(with_alpha(theme::ERROR, 26)).inner_margin(Margin::symmetric(12, 5)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("✗ Build failed").color(theme::ERROR).strong());
                    ui.add(egui::Label::new(RichText::new(&b.message).size(12.0).monospace()).truncate());
                    if let Some(l) = b.line {
                        if ui.small_button(format!("Line {l}")).clicked() {
                            self.code_jump = Some(l);
                        }
                    }
                });
            });
        }
        if self.code.is_empty() {
            empty_hint(ui, &format!("{rel} not found."));
            return;
        }
        let font = egui::FontId::monospace(12.5);
        let row_h = ui.fonts_mut(|f| f.row_height(&font));
        let digits = self.code.len().to_string().len();
        ui.spacing_mut().item_spacing.y = 0.0;
        let bad_line = err.as_ref().and_then(|b| b.line);
        let mut area = egui::ScrollArea::both().id_salt("code").auto_shrink([false, false]);
        if let Some(l) = self.code_jump.take() {
            area = area.vertical_scroll_offset((l.saturating_sub(6)) as f32 * row_h);
        }
        area.show_rows(ui, row_h, self.code.len(), |ui, range| {
            egui::Frame::new().inner_margin(Margin { left: 8, right: 8, top: 0, bottom: 0 }).show(ui, |ui| {
                for i in range {
                    let (line, in_str) = &self.code[i];
                    if bad_line == Some(i + 1) {
                        let top = ui.cursor().top();
                        let r = Rect::from_min_size(egui::pos2(ui.max_rect().left() - 8.0, top), egui::vec2(ui.max_rect().width() + 16.0, row_h));
                        ui.painter().rect_filled(r, CornerRadius::ZERO, with_alpha(theme::ERROR, 40));
                    }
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
        .corner_radius(CornerRadius::same(theme::R_MD))
        .inner_margin(Margin::symmetric(10, 8))
        .shadow(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(80) })
}

/// Top-bar button. `primary` is the green one, `active` marks a step that is running.
#[allow(clippy::too_many_arguments)]
fn tb_button(ui: &mut egui::Ui, rects: &mut std::collections::HashMap<String, Rect>, key: &str, glyph: &str, text: &str, tint: Color32, enabled: bool, active: bool, tip: &str) -> bool {
    let id = egui::Id::unique(("tb", key));
    let hover = fx::ease(ui.ctx(), id, ui.ctx().memory(|m| m.data.get_temp::<bool>(id)).unwrap_or(false) && enabled, 0.15);
    let (fill, fg, stroke) = if active {
        // running: the tint breathes
        let b = 0.5 + 0.5 * (ui.input(|i| i.time) as f32 * 4.0).sin();
        (with_alpha(tint, (24.0 + 26.0 * b) as u8), tint, Stroke::new(1.0, with_alpha(tint, (90.0 + 100.0 * b) as u8)))
    } else {
        (theme::lerp(theme::PANEL_2, with_alpha(tint, 255), 0.10 * hover), theme::TEXT, Stroke::new(1.0, theme::lerp(theme::BORDER, tint, 0.65 * hover)))
    };
    let mut job = LayoutJob::default();
    let font = egui::FontId::proportional(13.0);
    job.append(glyph, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(14.0), color: if enabled || active { tint } else { theme::TEXT_FAINT }, ..Default::default() });
    if !text.is_empty() {
        job.append(&format!("  {text}"), 0.0, egui::TextFormat { font_id: font, color: if enabled || active { fg } else { theme::TEXT_FAINT }, ..Default::default() });
    }
    let b = egui::Button::new(job).fill(fill).stroke(stroke).corner_radius(CornerRadius::same(theme::R_SM)).min_size(egui::vec2(30.0, 30.0));
    let bg = ui.painter().add(egui::Shape::Noop);
    let r = ui.add_enabled(enabled || active, b);
    ui.ctx().memory_mut(|m| m.data.insert_temp(id, r.hovered()));
    if hover > 0.01 {
        ui.painter().set(bg, theme::glow_shape(r.rect, theme::R_SM, tint, (80.0 * hover) as u8));
    }
    rects.insert(key.to_string(), r.rect);
    r.on_hover_text(tip).clicked() && enabled
}

/// A toggle row: swatch, name. Click to switch.
fn layer_row(ui: &mut egui::Ui, on: &mut bool, label: &str, color: Color32) -> egui::Response {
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
    p.text(egui::pos2(rect.left() + 22.0, rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(theme::size::SMALL), if *on { theme::TEXT } else { theme::TEXT_FAINT });
    if r.clicked() {
        *on = !*on;
    }
    r.on_hover_text(if *on { "Shown: click to hide" } else { "Hidden: click to show" })
}

/// "C_0402_1005Metric" → "0402", "QFN-56-1EP_7x7mm_P0.4mm…" → "QFN-56": the package, for narrow columns.
fn package_name(footprint: &str) -> String {
    let name = footprint.split(':').next_back().unwrap_or("");
    let mut parts = name.split('_').filter(|p| !p.is_empty());
    let first = parts.next().unwrap_or("");
    let short = match first {
        "C" | "R" | "L" | "D" | "LED" | "Fuse" | "CP" => parts.next().unwrap_or(first).to_string(),
        _ => first.split('-').take(2).collect::<Vec<_>>().join("-"),
    };
    providers::short(&short, 14)
}

/// Split "text (https://…)" or "text, https://…" into the text and the URL.
fn split_url(s: &str) -> (String, Option<String>) {
    match s.find("http") {
        Some(i) => {
            let url: String = s[i..].chars().take_while(|c| !c.is_whitespace() && *c != ')').collect();
            let text = s[..i].trim_end_matches(|c: char| c == '(' || c == ',' || c.is_whitespace()).to_string();
            (text, Some(url))
        }
        None => (s.to_string(), None),
    }
}

/// Collapsible section header in the right panel. Returns true when clicked.
fn fold_header(ui: &mut egui::Ui, glyph: &str, title: &str, open: &mut bool) -> bool {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, if r.hovered() { theme::PANEL_2 } else { theme::PANEL });
    p.hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, theme::BORDER));
    p.text(egui::pos2(rect.left() + 12.0, rect.center().y), egui::Align2::LEFT_CENTER, if *open { "▾" } else { "▸" }, egui::FontId::proportional(12.0), theme::TEXT_DIM);
    p.text(egui::pos2(rect.left() + 28.0, rect.center().y), egui::Align2::LEFT_CENTER, glyph, egui::FontId::proportional(14.0), theme::TEXT_DIM);
    p.text(egui::pos2(rect.left() + 50.0, rect.center().y), egui::Align2::LEFT_CENTER, title, egui::FontId::proportional(theme::size::BODY), theme::TEXT);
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
        Status::Ok => ("\u{E73E}", theme::ACCENT),
        Status::Failed => ("\u{E711}", theme::ERROR),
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
        .corner_radius(CornerRadius::same(theme::R_MD))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let head = ui
                .horizontal(|ui| {
                    ui.label(RichText::new(sym).color(col).monospace());
                    ui.label(RichText::new(clip_line(&title, 34)).strong().size(13.0));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(if open { "▾" } else { "▸" }).color(theme::TEXT_DIM));
                        if !open {
                            ui.add(egui::Label::new(RichText::new(kinds.join(" · ")).size(11.5).color(theme::TEXT_DIM)).truncate());
                        }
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
                job.append(&format!("  {}  ", title), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(theme::size::SMALL), color: theme::TEXT, ..Default::default() });
                job.append(&clip_line(detail, 48), 0.0, mono(11.0, theme::TEXT_DIM));
                let has_body = (!input.is_empty() && input.as_str() != "null" && input.as_str() != "{}") || !output.is_empty();
                if has_body {
                    egui::CollapsingHeader::new(job).id_salt(("tool", key, k)).wrap_mode(egui::TextWrapMode::Truncate).show(ui, |ui| {
                        if !input.is_empty() && input.as_str() != "null" {
                            ui.add(egui::Label::new(RichText::new(clip(input, 3000)).monospace().size(theme::size::CAPTION)).wrap());
                        }
                        if !output.is_empty() {
                            ui.separator();
                            ui.add(egui::Label::new(RichText::new(clip(output, 6000)).monospace().size(theme::size::CAPTION)).wrap());
                        }
                    });
                } else {
                    ui.horizontal(|ui| {
                        ui.add_space(ui.spacing().icon_width + ui.spacing().icon_spacing); // where the triangle sits
                        ui.add(egui::Label::new(job).truncate());
                    });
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

/// A small text action under a chat message (Copy, Edit, Retry).
fn msg_action(label: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(label.to_string()).size(theme::size::SMALL).color(theme::TEXT_DIM)).frame(false).min_size(egui::vec2(22.0, 20.0))
}
