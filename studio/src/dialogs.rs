//! Dialogs and helpers: AI connections, command palette, toasts, context menu, 3D export, images.

use super::*;

impl Studio {
    pub(super) fn glb_path(&self) -> PathBuf {
        self.root.join("build").join(&self.board).join("3d").join("board.glb")
    }

    pub(super) fn ensure_glb(&mut self) {
        if self.tab != Tab::Render || !self.live3d || !self.kicad_cli.exists() {
            return;
        }
        if self.jobs.iter().any(|j| j.title == "Exporting 3D") || self.agent_tool_running() {
            return;
        }
        let glb = self.glb_path();
        let stale = match (model::mtime(&self.files.pcb), model::mtime(&glb)) {
            (Some(pcb), Some(g)) => pcb > g,
            (Some(_), None) => true,
            _ => false,
        };
        if !stale || self.last_glb_try.is_some_and(|t| t.elapsed().as_secs() < 5) {
            return;
        }
        self.last_glb_try = Some(Instant::now());
        if let Some(d) = glb.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let args: Vec<String> = [
            "pcb", "export", "glb", "--subst-models", "--include-tracks", "--include-pads", "--include-zones",
            "--include-silkscreen", "--include-soldermask", "--force", "-o",
        ]
        .iter()
        .map(|s| s.to_string())
        .chain([glb.to_string_lossy().to_string(), self.files.pcb.to_string_lossy().to_string()])
        .collect();
        if let Ok(rx) = jobs::spawn(&self.root, &self.kicad_cli.clone(), &args, self.ctx.clone()) {
            self.jobs.push(Job { title: "Exporting 3D".into(), rx, chat_index: usize::MAX, silent: true });
        }
    }

    /// Right-click menu for a part (or net, or empty board).
    pub(super) fn part_menu(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(210.0);
        let who = self.backend_name();
        if let Some(r) = self.menu_ref.clone() {
            let value = self.view.as_ref().and_then(|v| v.footprints.iter().find(|f| f.reference == r)).map(|f| f.value.clone()).unwrap_or_default();
            ui.label(RichText::new(format!("{r}  {value}")).strong().color(theme::SELECT));
            ui.separator();
            if ui.button(format!("✨ Explain {r}")).clicked() {
                self.select_only(&r);
                self.send(format!("Explain {r}: its role in this circuit, why this part/value, and how it's placed and routed."));
                ui.close();
            }
            if ui.button("✎ Ask to change…").clicked() {
                self.select_only(&r);
                self.input = format!("Change {r}: ");
                ui.close();
            }
            if ui.button(format!("🔍 Have {who} review it")).clicked() {
                self.select_only(&r);
                self.send(format!("Review {r} for problems (footprint vs datasheet pinout, value, ratings, placement, routing). Don't change anything."));
                ui.close();
            }
            ui.separator();
            if ui.button("⌖ Zoom to part").clicked() {
                self.select_only(&r);
                self.pending_zoom = Some(r.clone());
                ui.close();
            }
            let other = if self.tab == Tab::Render { "▦ Show on PCB" } else { "◆ Show in 3D" };
            if ui.button(other).clicked() {
                self.select_only(&r);
                self.tab = if self.tab == Tab::Render { Tab::Pcb } else { Tab::Render };
                self.pending_zoom = Some(r.clone());
                ui.close();
            }
            if ui.button("⧉ Copy reference").clicked() {
                ui.ctx().copy_text(r.clone());
                self.toast(format!("Copied {r}"), theme::TEXT);
                ui.close();
            }
        } else if let Some(n) = self.menu_net.clone() {
            ui.label(RichText::new(format!("net {n}")).strong().color(theme::net_color(&n)));
            ui.separator();
            if ui.button("Highlight net").clicked() {
                self.hl_net = Some(n.clone());
                ui.close();
            }
            if ui.button(format!("✨ Explain {n}")).clicked() {
                self.send(format!("Explain the net {n}: what it carries, which parts it connects, and how it is routed. Is the routing adequate for its current?"));
                ui.close();
            }
        } else {
            ui.label(RichText::new(&self.board).strong());
            ui.separator();
            if ui.button("✨ Explain this board").clicked() {
                self.send("Explain what this board does, block by block.".into());
                ui.close();
            }
            if ui.button("⚙ Build").clicked() {
                self.run_tool("Build", "build.py", &[]);
                ui.close();
            }
            if ui.button("✔ Check").clicked() {
                self.run_tool("Check", "check.py", &[]);
                ui.close();
            }
        }
    }

    pub(super) fn schematic_view(&mut self, ui: &mut egui::Ui) {
        let path = &self.files.schematic;
        if !path.exists() {
            ui.centered_and_justified(|ui| ui.label(RichText::new("No schematic yet. Press ⚙ Build.").color(theme::TEXT_DIM)));
            return;
        }
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            ui.label(RichText::new("Schematic (SKiDL)").color(theme::TEXT_DIM));
            ui.add(egui::Slider::new(&mut self.schematic_zoom, 0.5..=6.0).text("zoom"));
        });
        let path = path.clone();
        let Some(src) = self.file_image(&path) else {
            ui.label(RichText::new("Couldn't read the schematic file.").color(theme::ERROR));
            return;
        };
        if let Err(e) = ui.ctx().try_load_image(&src.uri().unwrap_or_default(), egui::load::SizeHint::default()) {
            if !matches!(e, egui::load::LoadError::Loading(_)) {
                ui.label(RichText::new(format!("Couldn't load schematic: {e}")).color(theme::ERROR));
            }
        }
        egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().fill(Color32::from_rgb(250, 249, 245)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(16)).show(ui, |ui| {
                let w = (ui.available_width() - 8.0).max(300.0) * self.schematic_zoom;
                ui.add(egui::Image::new(src).fit_to_exact_size(egui::vec2(w, w * 0.9)).maintain_aspect_ratio(true));
            });
        });
    }

    pub(super) fn render_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let live = egui::Button::new(RichText::new("◆ Live 3D").color(theme::BG).strong()).fill(theme::ACCENT);
            if ui.add(live).clicked() {
                self.live3d = true;
            }
            ui.separator();
            for v in ["iso", "top", "bottom"] {
                let on = self.render_view == v;
                if ui.add(egui::Button::new(RichText::new(v).color(if on { theme::ACCENT } else { theme::TEXT_DIM })).fill(if on { theme::CARD } else { Color32::TRANSPARENT })).clicked() {
                    self.render_view = v;
                }
            }
            ui.separator();
            if ui.button("🖼 Re-render").clicked() {
                self.run_tool("Render", "render.py", &[]);
            }
            if ui.button("High quality").clicked() {
                self.run_tool("Render", "render.py", &["--hq"]);
            }
        });
        let path = self.files.render_dir.join(format!("{}.png", self.render_view));
        if !path.exists() {
            ui.centered_and_justified(|ui| ui.label(RichText::new("No renders yet. Press 🖼 Render.").color(theme::TEXT_DIM)));
            return;
        }
        let Some(src) = self.file_image(&path) else { return };
        ui.centered_and_justified(|ui| {
            ui.add(egui::Image::new(src).shrink_to_fit().corner_radius(CornerRadius::same(10)));
        });
    }

    /// Image from a local file, passed as bytes (egui's file:// loader mishandles Windows drive paths).
    /// The URI includes the modification time, so a regenerated file shows up automatically.
    pub(super) fn file_image(&mut self, path: &std::path::Path) -> Option<egui::ImageSource<'static>> {
        let stamp = model::mtime(path)?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
        let bytes = match self.img_cache.get(path) {
            Some((s, b)) if *s == stamp => b.clone(),
            _ => {
                let b: std::sync::Arc<[u8]> = std::fs::read(path).ok()?.into();
                self.img_cache.insert(path.to_path_buf(), (stamp, b.clone()));
                b
            }
        };
        let tag = path.to_string_lossy().replace(['\\', ':', '/'], "_");
        let ext = path.extension()?.to_string_lossy();
        let uri = format!("bytes://{tag}-{stamp}.{ext}");
        Some(egui::ImageSource::Bytes { uri: uri.into(), bytes: bytes.into() })
    }
}

pub(super) fn clip(s: &str, n: usize) -> String {
    if s.len() <= n {
        s.to_string()
    } else {
        let mut cut = n;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        format!("{}\n… ({} more bytes)", &s[..cut], s.len() - cut)
    }
}

// ------------------------------------------------------------------ connections, palette, toasts, status bar

enum Act {
    Run(&'static str, &'static str, Vec<&'static str>),
    Tab(Tab),
    Fit,
    View3d(Preset),
    Connections,
    NewChat,
    Compact,
    UndoAi,
    Select(String),
    Net(String),
    Backend(String),
    Ask(String),
    Kicad,
    Scan,
    Home(super::home::Page),
    NewProject,
    OpenProject(String),
    Folder,
}

pub(super) fn hover_card(ctx: &egui::Context, pos: egui::Pos2, text: &str) {
    egui::Area::new(egui::Id::unique("hover_card"))
        .order(egui::Order::Tooltip)
        .fixed_pos(pos + egui::vec2(16.0, 16.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(with_alpha(theme::PANEL_2, 245))
                .stroke(Stroke::new(1.0, with_alpha(theme::SELECT, 90)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 6))
                .shadow(egui::Shadow { offset: [0, 4], blur: 14, spread: 0, color: Color32::from_black_alpha(140) })
                .show(ui, |ui| {
                    let mut lines = text.lines();
                    if let Some(l) = lines.next() {
                        ui.label(RichText::new(l).strong().color(theme::SELECT));
                    }
                    for l in lines {
                        ui.label(RichText::new(l).size(12.0).color(theme::TEXT_DIM));
                    }
                });
        });
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(title).size(11.0).strong().color(theme::TEXT_DIM));
    ui.add_space(2.0);
}

/// One row in the connections list. Returns true when clicked.
fn conn_row(ui: &mut egui::Ui, selected: bool, active: bool, dot: Color32, name: &str, sub: &str) -> bool {
    let fill = if selected { with_alpha(theme::ACCENT, 26) } else { Color32::TRANSPARENT };
    let r = egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, if selected { with_alpha(theme::ACCENT, 90) } else { Color32::TRANSPARENT }))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("●").color(dot).size(11.0));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).strong());
                        if active {
                            ui.label(RichText::new("ACTIVE").size(10.0).strong().color(theme::ACCENT));
                        }
                    });
                    if !sub.is_empty() {
                        ui.add(egui::Label::new(RichText::new(sub).size(11.5).color(theme::TEXT_DIM)).truncate());
                    }
                });
            });
        })
        .response
        .interact(egui::Sense::click());
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        if !selected {
            ui.painter().rect_filled(r.rect, CornerRadius::same(8), with_alpha(Color32::WHITE, 6));
        }
    }
    r.clicked()
}

impl Studio {
    pub(super) fn backend_ok(&self) -> (Color32, &'static str) {
        if self.cfg.active == "claude-code" {
            if self.claude.is_none() || self.auth_problem { (theme::WARN, "Claude Code needs setup") } else { (theme::ACCENT, "ready") }
        } else {
            match self.cfg.active_endpoint() {
                Some(e) if e.model.is_empty() || e.needs_key() => (theme::WARN, "needs setup"),
                Some(e) if e.tools == Some(false) => (theme::INFO, "chat only"),
                Some(_) => (theme::ACCENT, "ready"),
                None => (theme::WARN, "not configured"),
            }
        }
    }

    pub(super) fn backend_picker(&mut self, ui: &mut egui::Ui, time: f64) {
        let (dot, _) = self.backend_ok();
        let pulse = if self.agent.is_some() { (180.0 + 75.0 * (time * 4.0).sin()) as u8 } else { 255 };
        let label = RichText::new(format!("    {}  ▾", providers::short(&self.backend_label(), 26))).size(12.5).color(theme::TEXT);
        let mut choose: Option<String> = None;
        let mut open_conn = false;
        let resp = ui.menu_button(label, |ui| {
            ui.set_min_width(260.0);
            ui.label(RichText::new("AI BACKEND").size(11.0).strong().color(theme::TEXT_DIM));
            if ui.selectable_label(self.cfg.active == "claude-code", "Claude Code (CLI)").clicked() {
                choose = Some("claude-code".into());
            }
            for e in &self.cfg.endpoints {
                let t = if e.model.is_empty() { e.name.clone() } else { format!("{} · {}", e.name, e.model) };
                if ui.selectable_label(self.cfg.active == e.id, t).clicked() {
                    choose = Some(e.id.clone());
                }
            }
            for f in &self.discovered {
                if !self.cfg.endpoints.iter().any(|e| e.id == f.id) {
                    let name = providers::preset(&f.id).map(|p| p.name).unwrap_or("?");
                    if ui.selectable_label(false, RichText::new(format!("{name} · found, {}", super::home::plural(f.models.len(), "model"))).color(theme::ACCENT)).clicked() {
                        choose = Some(f.id.clone());
                    }
                }
            }
            ui.separator();
            if ui.button("⚡ Connections…").clicked() {
                open_conn = true;
            }
        });
        let r = resp.response.rect;
        ui.painter().circle_filled(egui::pos2(r.left() + 14.0, r.center().y), 4.0, with_alpha(dot, pulse));
        if let Some(id) = choose {
            self.select_endpoint(&id);
        }
        if open_conn {
            self.show_connections = true;
            self.conn_sel = self.cfg.active.clone();
        }
    }

    pub(super) fn connections_window(&mut self, ctx: &egui::Context, time: f64) {
        if !self.show_connections {
            return;
        }
        let mut open = true;
        let screen = ctx.content_rect();
        ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("dim"))).rect_filled(screen, 0.0, Color32::from_black_alpha(120));
        egui::Window::new(RichText::new("⚡ AI connections").strong().size(16.0))
            .order(egui::Order::Foreground)
            .id(egui::Id::unique("connections"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size([860.0, 560.0])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(
                egui::Frame::new()
                    .fill(theme::PANEL)
                    .stroke(Stroke::new(1.0, with_alpha(theme::ACCENT, 70)))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(16))
                    .shadow(egui::Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(180) }),
            )
            .show(ctx, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(300.0);
                        ui.set_height(520.0);
                        egui::ScrollArea::vertical().id_salt("conn_list").show(ui, |ui| self.conn_list(ui, time));
                    });
                    ui.separator();
                    ui.vertical(|ui| {
                        ui.set_width(ui.available_width());
                        self.conn_detail(ui, time);
                    });
                });
            });
        if !open || (ctx.input(|i| i.key_pressed(egui::Key::Escape)) && !self.palette_open) {
            self.show_connections = false;
        }
    }

    pub(super) fn conn_list(&mut self, ui: &mut egui::Ui, time: f64) {
        let mut click: Option<String> = None;
        let sel = self.conn_sel.clone();
        let active = self.cfg.active.clone();
        section(ui, "CLAUDE");
        let sub = if self.claude.is_some() { "Claude Code CLI · full agent" } else { "CLI not installed" };
        if conn_row(ui, sel == "claude-code", active == "claude-code", if self.claude.is_some() { theme::ACCENT } else { theme::TEXT_DIM }, "Claude Code", sub) {
            click = Some("claude-code".into());
        }
        ui.horizontal(|ui| {
            section(ui, "DETECTED ON THIS COMPUTER");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if self.discover_rx.is_some() {
                    ui.label(RichText::new(spinner_char(time)).color(theme::ACCENT));
                } else if ui.small_button("⟳ Scan").clicked() {
                    self.discovered.clear();
                    self.discover_rx = Some(providers::discover(self.ctx.clone()));
                }
            });
        });
        if self.discovered.is_empty() {
            let t = if self.discover_rx.is_some() { "Scanning local ports…" } else { "No local AI server running." };
            ui.label(RichText::new(t).size(12.0).color(theme::TEXT_DIM));
        }
        for f in self.discovered.clone() {
            let name = providers::preset(&f.id).map(|p| p.name).unwrap_or("?");
            let sub = format!("{} · {} ms · {}", super::home::plural(f.models.len(), "model"), f.latency_ms, f.base_url.trim_start_matches("http://"));
            if conn_row(ui, sel == f.id, active == f.id, theme::ACCENT, name, &sub) {
                click = Some(f.id.clone());
            }
        }
        section(ui, "LOCAL SERVERS");
        for p in providers::PRESETS.iter().filter(|p| p.local && !self.discovered.iter().any(|d| d.id == p.id)) {
            if conn_row(ui, sel == p.id, active == p.id, theme::TEXT_DIM, p.name, &format!("not running · {}", p.blurb)) {
                click = Some(p.id.into());
            }
        }
        section(ui, "CLOUD");
        for p in providers::PRESETS.iter().filter(|p| !p.local) {
            let saved = self.cfg.endpoints.iter().find(|e| e.id == p.id);
            let has_key = saved.is_some_and(|e| !e.key().is_empty()) || self.env_keys.contains(&p.id);
            let sub = match saved {
                Some(e) if !e.model.is_empty() => format!("{} · key {}", e.model, if e.api_key.is_empty() { "from env" } else { "saved" }),
                _ if self.env_keys.contains(&p.id) => format!("key found in {}", p.key_env),
                _ => p.blurb.to_string(),
            };
            if conn_row(ui, sel == p.id, active == p.id, if has_key { theme::ACCENT } else { theme::TEXT_DIM }, p.name, &sub) {
                click = Some(p.id.into());
            }
        }
        section(ui, "CUSTOM");
        for e in self.cfg.endpoints.clone().iter().filter(|e| e.id.starts_with("custom")) {
            let sub = if e.base_url.is_empty() { "no URL yet".to_string() } else { e.base_url.clone() };
            if conn_row(ui, sel == e.id, active == e.id, if e.model.is_empty() { theme::TEXT_DIM } else { theme::ACCENT }, &e.name, &sub) {
                click = Some(e.id.clone());
            }
        }
        if ui.button("＋ Custom endpoint").clicked() {
            let n = (1..).find(|n| !self.cfg.endpoints.iter().any(|e| e.id == format!("custom{n}"))).unwrap_or(1);
            let id = format!("custom{n}");
            let ep = self.cfg.endpoint_mut(&id);
            ep.name = format!("Custom {n}");
            ep.base_url = "http://127.0.0.1:8080/v1".into();
            self.conn_sel = id;
        }
        if let Some(id) = click {
            // selecting an entry configures it right away (model list, default model, tool check)
            let local_down = providers::preset(&id).is_some_and(|p| p.local) && !self.discovered.iter().any(|d| d.id == id);
            if id.starts_with("custom") || local_down {
                self.conn_sel = id;
            } else {
                self.select_endpoint(&id);
            }
        }
    }

    pub(super) fn conn_detail(&mut self, ui: &mut egui::Ui, time: f64) {
        let id = self.conn_sel.clone();
        if id.is_empty() || id == "claude-code" {
            ui.label(RichText::new("Claude Code").size(20.0).strong());
            ui.add(egui::Label::new(RichText::new("Anthropic's agent, run as a CLI with your own login. It reads and edits the project and runs the pipeline itself.").color(theme::TEXT_DIM)).wrap());
            ui.add_space(10.0);
            match &self.claude {
                Some(p) => ui.label(RichText::new(format!("✓ Found at {}", p.display())).color(theme::ACCENT)),
                None => ui.add(egui::Label::new(RichText::new("Not installed. In PowerShell: irm https://claude.ai/install.ps1 | iex, then run `claude` once to sign in.").color(theme::WARN)).wrap()),
            };
            ui.add_space(12.0);
            let on = self.cfg.active == "claude-code";
            if ui.add_enabled(!on, egui::Button::new(RichText::new(if on { "✓ In use" } else { "Use Claude Code" }).color(theme::BG).strong()).fill(theme::ACCENT)).clicked() {
                self.select_endpoint("claude-code");
            }
            ui.add_space(20.0);
            ui.add(egui::Label::new(RichText::new("Or pick any OpenAI-compatible endpoint on the left. Local servers are found automatically; cloud providers need an API key.").size(12.5).color(theme::TEXT_DIM)).wrap());
            return;
        }
        let preset = providers::preset(&id);
        let mut ep = self
            .cfg
            .endpoints
            .iter()
            .find(|e| e.id == id)
            .cloned()
            .unwrap_or_else(|| preset.map(providers::Endpoint::from_preset).unwrap_or_default());
        let before = (ep.base_url.clone(), ep.api_key.clone(), ep.model.clone(), ep.name.clone());
        let busy = self.config_rx.as_ref().is_some_and(|(i, _)| *i == id);
        let active = self.cfg.active == id;

        ui.horizontal(|ui| {
            ui.label(RichText::new(&ep.name).size(20.0).strong());
            if active {
                theme::pill(with_alpha(theme::ACCENT, 40)).show(ui, |ui| ui.label(RichText::new("ACTIVE").size(11.0).strong().color(theme::ACCENT)));
            }
        });
        if let Some(p) = preset {
            ui.horizontal(|ui| {
                ui.label(RichText::new(p.blurb).color(theme::TEXT_DIM));
                ui.hyperlink_to(if p.local { "Get it ↗" } else { "Get a key ↗" }, p.key_url);
            });
        }
        ui.add_space(10.0);
        egui::Grid::new("conn_grid").num_columns(2).spacing([12.0, 10.0]).show(ui, |ui| {
            if id.starts_with("custom") {
                ui.label(RichText::new("Name").color(theme::TEXT_DIM));
                ui.add(egui::TextEdit::singleline(&mut ep.name).desired_width(380.0));
                ui.end_row();
            }
            ui.label(RichText::new("Base URL").color(theme::TEXT_DIM));
            ui.add(egui::TextEdit::singleline(&mut ep.base_url).desired_width(380.0).font(egui::TextStyle::Monospace));
            ui.end_row();
            if !ep.local {
                ui.label(RichText::new("API key").color(theme::TEXT_DIM));
                let hint = if !ep.key_env.is_empty() && std::env::var(&ep.key_env).is_ok() {
                    format!("using ${}", ep.key_env)
                } else if ep.key_env.is_empty() {
                    "optional".into()
                } else {
                    format!("paste a key, or set ${}", ep.key_env)
                };
                ui.add(egui::TextEdit::singleline(&mut ep.api_key).password(true).hint_text(hint).desired_width(380.0));
                ui.end_row();
            }
            ui.label(RichText::new("Model").color(theme::TEXT_DIM));
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("model_pick")
                    .selected_text(if ep.model.is_empty() { "—".to_string() } else { ep.model.clone() })
                    .width(300.0)
                    .height(360.0)
                    .show_ui(ui, |ui| {
                        let mut ms = ep.models.clone();
                        ms.sort_by_key(|m| std::cmp::Reverse(providers::rank_model(m)));
                        for m in ms {
                            ui.selectable_value(&mut ep.model, m.clone(), m);
                        }
                    });
                ui.label(RichText::new(format!("{} available", ep.models.len())).size(12.0).color(theme::TEXT_DIM));
            });
            ui.end_row();
            ui.label(RichText::new("Tools").color(theme::TEXT_DIM));
            let (t, c) = match ep.tools {
                Some(true) => ("🛠 Function calling works: the AI can edit the circuit and run the pipeline", theme::ACCENT),
                Some(false) => ("💬 Chat only: this model can't call tools, so it gets the board data with each message", theme::WARN),
                None => ("Not tested yet", theme::TEXT_DIM),
            };
            ui.add(egui::Label::new(RichText::new(t).size(12.5).color(c)).wrap());
            ui.end_row();
        });
        ui.add_space(12.0);
        if let Some((msg, col)) = self.config_status.get(&id) {
            egui::Frame::new()
                .fill(with_alpha(*col, 22))
                .stroke(Stroke::new(1.0, with_alpha(*col, 80)))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        if busy {
                            ui.label(RichText::new(spinner_char(time)).color(*col));
                        }
                        ui.add(egui::Label::new(RichText::new(msg).color(*col)).wrap());
                    });
                });
            ui.add_space(10.0);
        }
        let mut connect = false;
        let mut use_it = false;
        let mut remove = false;
        ui.horizontal(|ui| {
            let b = egui::Button::new(RichText::new(if ep.models.is_empty() { "⚡ Connect" } else { "⟳ Reconnect & test" }).color(theme::BG).strong()).fill(theme::ACCENT);
            if ui.add_enabled(!busy && !ep.base_url.trim().is_empty(), b).clicked() {
                connect = true;
            }
            if !active && !ep.model.is_empty() && ui.add_enabled(!busy, egui::Button::new("Use this")).clicked() {
                use_it = true;
            }
            if id.starts_with("custom") && ui.button(RichText::new("Remove").color(theme::ERROR)).clicked() {
                remove = true;
            }
        });
        ui.add_space(14.0);
        ui.label(RichText::new(format!("Settings and keys are saved in {}", providers::config_path().display())).size(11.5).color(theme::TEXT_DIM));
        if remove {
            self.cfg.endpoints.retain(|e| e.id != id);
            if self.cfg.active == id {
                self.cfg.active = "claude-code".into();
            }
            self.cfg.save();
            self.conn_sel = "claude-code".into();
            return;
        }

        let after = (ep.base_url.clone(), ep.api_key.clone(), ep.model.clone(), ep.name.clone());
        if after != before {
            let model_changed = after.2 != before.2;
            if model_changed {
                ep.tools = None;
            }
            *self.cfg.endpoint_mut(&id) = ep;
            self.cfg.save();
            if model_changed && !after.2.is_empty() {
                self.select_endpoint(&id); // re-test tool calling with the new model
            }
        }
        if connect {
            self.select_endpoint(&id);
        }
        if use_it {
            self.cfg.active = id.clone();
            self.cfg.save();
            self.oai_history.clear();
            let label = self.backend_label();
            self.toast(format!("Using {label}"), theme::ACCENT);
        }
    }

    pub(super) fn palette(&mut self, ctx: &egui::Context) {
        if !self.palette_open {
            return;
        }
        let mut cmds: Vec<(String, &'static str, Act)> = vec![
            ("Home".into(), "⌂", Act::Home(super::home::Page::Home)),
            ("New project…".into(), "＋", Act::NewProject),
            ("All projects".into(), "▦", Act::Home(super::home::Page::Projects)),
            ("Templates and ideas".into(), "◫", Act::Home(super::home::Page::Templates)),
            ("Settings".into(), "⚙", Act::Home(super::home::Page::Settings)),
            ("Show project folder".into(), "📁", Act::Folder),
            ("Build board".into(), "⚙", Act::Run("Build", "build.py", vec![])),
            ("Build and apply PLACEMENT".into(), "⚙", Act::Run("Build", "build.py", vec!["--place"])),
            ("Autoroute (GND pour)".into(), "〰", Act::Run("Autoroute", "autoroute.py", vec!["--pour", "GND"])),
            ("Rip up and re-route everything".into(), "〰", Act::Run("Autoroute", "autoroute.py", vec!["--clean", "--pour", "GND"])),
            ("Design-rule check".into(), "✔", Act::Run("Check", "check.py", vec![])),
            ("Ray-traced renders".into(), "🖼", Act::Run("Render", "render.py", vec![])),
            ("Export fab files (Gerbers, BOM, CPL)".into(), "📦", Act::Run("Export fab files", "fab.py", vec![])),
            ("Open in KiCad".into(), "↗", Act::Kicad),
            ("Go to Schematic".into(), "◫", Act::Tab(Tab::Schematic)),
            ("Go to Code".into(), "‹›", Act::Tab(Tab::Code)),
            ("Go to PCB".into(), "▦", Act::Tab(Tab::Pcb)),
            ("Go to 3D".into(), "◆", Act::Tab(Tab::Render)),
            ("Fit board in view".into(), "⛶", Act::Fit),
            ("3D: isometric".into(), "◆", Act::View3d(Preset::Iso)),
            ("3D: top".into(), "⬒", Act::View3d(Preset::Top)),
            ("3D: bottom".into(), "⬓", Act::View3d(Preset::Bottom)),
            ("AI connections…".into(), "⚡", Act::Connections),
            ("Scan for local AI servers".into(), "⟳", Act::Scan),
            ("New chat".into(), "＋", Act::NewChat),
            ("Open the projects page".into(), "▦", Act::Home(super::home::Page::Projects)),
            ("Open the project folder".into(), "📁", Act::Folder),
            ("AI: use Claude Code".into(), "✨", Act::Backend("claude-code".into())),
        ];
        if let Some(s) = self.last_snapshot() {
            let what = if s.label.starts_with("Redo: ") { "Redo" } else { "Undo" };
            cmds.push((format!("{what} the last AI change ({})", s.label.trim_start_matches("Redo: ")), "↶", Act::UndoAi));
        }
        if self.agent.is_none() && self.cfg.active != "claude-code" && !self.oai_history.is_empty() {
            cmds.push(("Compact the chat (summarize older messages)".into(), "⇊", Act::Compact));
        }
        for e in &self.cfg.endpoints {
            let m = if e.model.is_empty() { String::new() } else { format!(" · {}", e.model) };
            cmds.push((format!("AI: use {}{m}", e.name), "✨", Act::Backend(e.id.clone())));
        }
        for b in self.boards.iter().filter(|b| **b != self.board || self.home.is_some()) {
            cmds.push((format!("Open project {b}"), "▦", Act::OpenProject(b.clone())));
        }
        if let Some(v) = &self.view {
            for f in &v.footprints {
                cmds.push((format!("Select {}  {}", f.reference, f.value), "⌖", Act::Select(f.reference.clone())));
            }
            for n in &v.nets {
                cmds.push((format!("Highlight net {n}"), "〰", Act::Net(n.clone())));
            }
        }
        let q = self.palette_query.to_lowercase();
        let toks: Vec<&str> = q.split_whitespace().collect();
        let mut shown: Vec<(String, &'static str, Act)> =
            cmds.into_iter().filter(|(l, _, _)| toks.iter().all(|t| l.to_lowercase().contains(t))).take(12).collect();
        if !q.trim().is_empty() {
            let who = self.backend_name();
            shown.push((format!("Ask {who}: {}", self.palette_query.trim()), "✨", Act::Ask(self.palette_query.trim().to_string())));
        }
        let n = shown.len();
        let (up, down, enter, esc) = ctx.input(|i| {
            (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape))
        });
        if down && n > 0 {
            self.palette_idx = (self.palette_idx + 1) % n;
        }
        if up && n > 0 {
            self.palette_idx = (self.palette_idx + n - 1) % n;
        }
        self.palette_idx = self.palette_idx.min(n.saturating_sub(1));
        let mut run: Option<usize> = if enter && n > 0 { Some(self.palette_idx) } else { None };

        let screen = ctx.content_rect();
        ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("pal_dim"))).rect_filled(screen, 0.0, Color32::from_black_alpha(110));
        egui::Area::new(egui::Id::unique("palette"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(screen.center().x, screen.top() + 90.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::PANEL_2)
                    .stroke(Stroke::new(1.0, with_alpha(theme::ACCENT, 90)))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(10))
                    .shadow(egui::Shadow { offset: [0, 14], blur: 44, spread: 0, color: Color32::from_black_alpha(200) })
                    .show(ui, |ui| {
                        ui.set_width(620.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("⌕").size(18.0).color(theme::ACCENT));
                            let te = egui::TextEdit::singleline(&mut self.palette_query)
                                .hint_text("Type a command, a part (U1), a net, or a question for the AI…")
                                .desired_width(f32::INFINITY)
                                .font(egui::FontId::proportional(16.0))
                                .frame(egui::Frame::NONE);
                            let r = ui.add(te);
                            r.request_focus();
                            if r.changed() {
                                self.palette_idx = 0;
                            }
                        });
                        ui.separator();
                        for (i, (label, icon, _)) in shown.iter().enumerate() {
                            let on = i == self.palette_idx;
                            let resp = egui::Frame::new()
                                .fill(if on { with_alpha(theme::ACCENT, 30) } else { Color32::TRANSPARENT })
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(*icon).color(if on { theme::ACCENT } else { theme::TEXT_DIM }));
                                        ui.label(RichText::new(label).color(if on { theme::TEXT } else { theme::TEXT_DIM }));
                                        if on {
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                                ui.label(RichText::new("↵").color(theme::ACCENT));
                                            });
                                        }
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());
                            if resp.hovered() && ui.input(|i| i.pointer.delta().length() > 0.0) {
                                self.palette_idx = i;
                            }
                            if resp.clicked() {
                                run = Some(i);
                            }
                        }
                        if shown.is_empty() {
                            ui.label(RichText::new("Nothing matches.").color(theme::TEXT_DIM));
                        }
                    });
            });
        if esc {
            self.palette_open = false;
        }
        if let Some(i) = run {
            self.palette_open = false;
            let act = shown.into_iter().nth(i).map(|(_, _, a)| a);
            // editor commands leave the Home screen
            if matches!(act, Some(Act::Run(..) | Act::Tab(_) | Act::Fit | Act::View3d(_) | Act::Select(_) | Act::Net(_) | Act::Ask(_) | Act::NewChat)) {
                self.home = None;
            }
            match act {
                Some(Act::Run(t, s, a)) => self.run_tool(t, s, &a),
                Some(Act::Tab(t)) => self.tab = t,
                Some(Act::Fit) => {
                    self.tab = Tab::Pcb;
                    self.fit_glide = true;
                }
                Some(Act::View3d(p)) => {
                    self.tab = Tab::Render;
                    self.live3d = true;
                    self.viewer.preset(p);
                }
                Some(Act::Connections) => {
                    self.show_connections = true;
                    self.conn_sel = self.cfg.active.clone();
                }
                Some(Act::Scan) => {
                    self.discovered.clear();
                    self.discover_rx = Some(providers::discover(self.ctx.clone()));
                }
                Some(Act::Compact) => self.compact_now(),
                Some(Act::UndoAi) => self.undo_ai(),
                Some(Act::NewChat) => {
                    self.chat.clear();
                    self.session = None;
                    self.oai_history.clear();
                }
                Some(Act::Select(r)) => {
                    self.select_only(&r);
                    self.pending_zoom = Some(r);
                }
                Some(Act::Net(n)) => {
                    self.hl_net = Some(n);
                    self.tab = Tab::Pcb;
                }
                Some(Act::Backend(id)) => self.select_endpoint(&id),
                Some(Act::Ask(q)) => self.send(q),
                Some(Act::Kicad) => {
                    let _ = std::process::Command::new("cmd").args(["/C", "start", ""]).arg(&self.files.pro).spawn();
                }
                Some(Act::Home(p)) => self.go_home(p),
                Some(Act::NewProject) => self.new_project = Some(super::home::NewProject::new(super::home::Start::Blank)),
                Some(Act::OpenProject(name)) => self.open_project(&name),
                Some(Act::Folder) => {
                    let _ = std::process::Command::new("explorer").arg(&self.root).spawn();
                }
                None => {}
            }
        }
    }

    pub(super) fn draw_toasts(&mut self, ctx: &egui::Context) {
        const LIFE: f32 = 4.5;
        self.toasts.retain(|(_, _, t)| t.elapsed().as_secs_f32() < LIFE);
        let screen = ctx.content_rect();
        let mut y = screen.bottom() - 40.0;
        for (i, (text, col, born)) in self.toasts.iter().enumerate().rev() {
            let age = born.elapsed().as_secs_f32();
            let a = (age / 0.18).min((LIFE - age) / 0.5).clamp(0.0, 1.0);
            let slide = (1.0 - (age / 0.25).min(1.0)).powi(2) * 40.0;
            let resp = egui::Area::new(egui::Id::unique(("toast", i)))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::RIGHT_BOTTOM)
                .fixed_pos(egui::pos2(screen.right() - 16.0 + slide, y))
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(theme::PANEL_2)
                        .stroke(Stroke::new(1.0, with_alpha(*col, 110)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(14, 9))
                        .shadow(egui::Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(150) })
                        .multiply_with_opacity(a)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(*col).size(10.0));
                                ui.label(RichText::new(text).color(theme::TEXT));
                            });
                        });
                });
            y -= resp.response.rect.height() + 8.0;
        }
    }
}
