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
            self.jobs.push(Job { title: "Exporting 3D".into(), rx, chat_index: usize::MAX, silent: true, snapshot: None });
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
            if ui.button(format!("\u{F4A5}  Explain {r}")).clicked() {
                self.select_only(&r);
                self.send(format!("Explain {r}: its role in this circuit, why this part/value, and how it's placed and routed."));
                ui.close();
            }
            if ui.button("\u{E70F}  Ask to change…").clicked() {
                self.select_only(&r);
                let head = format!("Change {r}: ");
                if !self.input.starts_with(&head) {
                    self.input = format!("{head}{}", self.input.trim_start());
                }
                ui.memory_mut(|m| m.request_focus(egui::Id::unique("composer")));
                ui.close();
            }
            if ui.button(format!("\u{E9D5}  Have {} review it", providers::short(&who, 18))).clicked() {
                self.select_only(&r);
                self.send(format!("Review {r} for problems (footprint vs datasheet pinout, value, ratings, placement, routing). Don't change anything."));
                ui.close();
            }
            ui.separator();
            // editing: the whole selection when the part is in it, else just this part (Ctrl+Z undoes)
            let refs: Vec<String> = if self.selection.contains(&r) { self.selection.iter().cloned().collect() } else { vec![r.clone()] };
            let list = refs.join(", ");
            let busy = self.agent.is_some() || self.jobs.iter().any(|j| !j.silent);
            let ops = |op: &dyn Fn(&str) -> serde_json::Value| serde_json::Value::Array(refs.iter().map(|x| op(x)).collect()).to_string();
            let mut edit: Option<(String, String)> = None;
            ui.add_enabled_ui(!busy, |ui| {
                if menu_item(ui, "\u{E7AD}  Rotate 90°", "R").clicked() {
                    edit = Some((format!("Rotate {list}"), ops(&|x| serde_json::json!({"op": "place", "ref": x, "turn": 90}))));
                }
                if menu_item(ui, "\u{E7AD}  Rotate −90°", "").clicked() {
                    edit = Some((format!("Rotate {list}"), ops(&|x| serde_json::json!({"op": "place", "ref": x, "turn": -90}))));
                }
                if menu_item(ui, "\u{E8AB}  Flip to the other side", "Shift+F").clicked() {
                    edit = Some((format!("Flip {list}"), ops(&|x| serde_json::json!({"op": "flip", "ref": x}))));
                }
                ui.horizontal(|ui| {
                    if ui.button("\u{E72E}  Lock").on_hover_text("Autorouting and the AI leave locked parts where they are").clicked() {
                        edit = Some((format!("Lock {list}"), ops(&|x| serde_json::json!({"op": "place", "ref": x, "lock": true}))));
                    }
                    if ui.button("\u{E785}  Unlock").clicked() {
                        edit = Some((format!("Unlock {list}"), ops(&|x| serde_json::json!({"op": "place", "ref": x, "lock": false}))));
                    }
                });
                if menu_item(ui, "\u{E8C6}  Remove its tracks", "").clicked() {
                    edit = Some((format!("Unroute {list}"), serde_json::json!([{"op": "unroute", "refs": refs}]).to_string()));
                }
            });
            if let Some((t, o)) = edit {
                self.run_edit(&t, &o);
                ui.close();
            }
            ui.separator();
            if ui.button("\u{E8A3}  Zoom to part").clicked() {
                self.select_only(&r);
                self.pending_zoom = Some(r.clone());
                ui.close();
            }
            let other = if self.tab == Tab::Render { "\u{E950}  Show on PCB" } else { "\u{F158}  Show in 3D" };
            if ui.button(other).clicked() {
                self.select_only(&r);
                self.tab = if self.tab == Tab::Render { Tab::Pcb } else { Tab::Render };
                self.pending_zoom = Some(r.clone());
                ui.close();
            }
            if ui.button("\u{E8C8}  Copy reference").clicked() {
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
            if ui.button(format!("\u{F4A5}  Explain {n}")).clicked() {
                self.send(format!("Explain the net {n}: what it carries, which parts it connects, and how it is routed. Is the routing adequate for its current?"));
                ui.close();
            }
        } else {
            ui.label(RichText::new(&self.board).strong());
            ui.separator();
            if ui.button("\u{F4A5}  Explain this board").clicked() {
                self.send("Explain what this board does, block by block.".into());
                ui.close();
            }
            if ui.button("\u{E768}  Build").clicked() {
                self.run_tool("Build", "build.py", &[]);
                ui.close();
            }
            let busy = self.agent.is_some() || self.jobs.iter().any(|j| !j.silent);
            if ui.add_enabled(!busy, egui::Button::new("\u{E8F0}  Route (GND pour)")).clicked() {
                self.run_tool("Autoroute", "autoroute.py", &["--pour", "GND"]);
                ui.close();
            }
            if ui.add_enabled(!busy, egui::Button::new("\u{E9D5}  Run DRC")).clicked() {
                self.run_tool("Check", "check.py", &[]);
                ui.close();
            }
            if menu_item(ui, "\u{E9A6}  Fit board", "F").clicked() {
                self.fit_glide = true;
                ui.close();
            }
        }
    }

    /// build/<board>/schematic/index.json: block and part rectangles in the overview's mm.
    fn schematic_index(&mut self) -> Option<std::sync::Arc<SchIndex>> {
        let path = self.files.schematic.with_file_name("index.json");
        let stamp = model::mtime(&path)?;
        if let Some((s, idx)) = &self.sch_index {
            if *s == stamp {
                return Some(idx.clone());
            }
        }
        let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
        let rect = |r: &serde_json::Value| -> Option<egui::Rect> {
            let a: Vec<f32> = r.as_array()?.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect();
            (a.len() == 4).then(|| egui::Rect::from_min_size(egui::pos2(a[0], a[1]), egui::vec2(a[2], a[3])))
        };
        let size = v["size"].as_array().map(|s| egui::vec2(s[0].as_f64().unwrap_or(1.0) as f32, s[1].as_f64().unwrap_or(1.0) as f32))?;
        let groups = v["groups"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| Some((g["title"].as_str()?.to_string(), rect(&g["rect"])?)))
            .collect();
        let mut parts: Vec<(String, egui::Rect)> =
            v["parts"].as_object().into_iter().flatten().filter_map(|(k, r)| Some((k.clone(), rect(r)?))).collect();
        parts.sort_by(|a, b| (a.1.area()).total_cmp(&b.1.area())); // smallest first: picks the innermost part
        let idx = std::sync::Arc::new(SchIndex { size, groups, parts });
        self.sch_index = Some((stamp, idx.clone()));
        Some(idx)
    }

    pub(super) fn schematic_view(&mut self, ui: &mut egui::Ui) {
        let path = self.files.schematic.clone();
        if !path.exists() {
            ui.centered_and_justified(|ui| ui.label(RichText::new("No schematic yet. Press ▶ Build.").color(theme::TEXT_DIM)));
            return;
        }
        let idx = self.schematic_index();
        let mut fit = false;
        let mut zoom_by = 1.0f32;
        let mut goto: Option<egui::Rect> = None;
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            if ui.button("\u{E9A6}  Fit").on_hover_text("Show the whole schematic (double-click the sheet does the same)").clicked() {
                fit = true;
            }
            if ui.button("−").on_hover_text("Zoom out (mouse wheel)").clicked() {
                zoom_by = 1.0 / 1.25;
            }
            if ui.button("+").on_hover_text("Zoom in (mouse wheel)").clicked() {
                zoom_by = 1.25;
            }
            let blocks: Vec<(String, egui::Rect)> = idx.as_ref().map(|i| i.groups.clone()).unwrap_or_default();
            ui.add_enabled_ui(!blocks.is_empty(), |ui| {
                egui::ComboBox::from_id_salt("sch_block").selected_text("Go to block").width(150.0).show_ui(ui, |ui| {
                    for (t, r) in &blocks {
                        if ui.selectable_label(false, t).clicked() {
                            goto = Some(*r);
                        }
                    }
                });
            });
            ui.label(RichText::new("Drag · wheel zooms · click selects").color(theme::TEXT_FAINT).small());
        });

        let (rect, resp) = ui.allocate_exact_size(ui.available_size(), egui::Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, CornerRadius::same(theme::R_MD), theme::BG);
        // sheet size in mm: from the index, else from the SVG's own size
        let Some(src) = self.file_image_with(&path, "dark", dark_schematic) else {
            p.text(rect.center(), egui::Align2::CENTER_CENTER, "Couldn't read the schematic file.", egui::FontId::proportional(14.0), theme::ERROR);
            return;
        };
        let sheet = idx.as_ref().map(|i| i.size).unwrap_or(egui::vec2(297.0, 210.0));
        let fit_scale = ((rect.width() - 24.0) / sheet.x).min((rect.height() - 24.0) / sheet.y).max(0.05);
        if self.sch_scale <= 0.0 || fit || resp.double_clicked() || self.sch_sheet != sheet {
            self.sch_scale = fit_scale;
            self.sch_pan = (rect.size() - sheet * fit_scale) / 2.0;
            self.sch_sheet = sheet;
        }
        if let Some(g) = goto {
            let s = ((rect.width() - 24.0) / g.width()).min((rect.height() - 24.0) / g.height()).clamp(fit_scale, 40.0);
            self.sch_scale = s;
            self.sch_pan = rect.size() / 2.0 - g.center().to_vec2() * s;
        }
        // zoom around the cursor (or the centre for the buttons)
        let wheel = if resp.hovered() { ui.input(|i| i.smooth_scroll_delta.y + i.zoom_delta().ln() * 300.0) } else { 0.0 };
        if wheel != 0.0 {
            zoom_by *= (wheel / 300.0).exp();
        }
        if zoom_by != 1.0 {
            let anchor = resp.hover_pos().map(|h| h - rect.min).unwrap_or(rect.size() / 2.0);
            let ns = (self.sch_scale * zoom_by).clamp(fit_scale * 0.5, 40.0);
            let k = ns / self.sch_scale;
            self.sch_pan = anchor - (anchor - self.sch_pan) * k;
            self.sch_scale = ns;
        }
        if resp.dragged() {
            self.sch_pan += resp.drag_delta();
        }
        let s = self.sch_scale;
        let origin = rect.min + self.sch_pan;
        let to_screen = |r: egui::Rect| egui::Rect::from_min_max(origin + r.min.to_vec2() * s, origin + r.max.to_vec2() * s);
        let img_rect = to_screen(egui::Rect::from_min_size(egui::Pos2::ZERO, sheet));
        // rasterize at a resolution near the displayed size (power-of-two steps so zooming doesn't redo it every frame)
        let ppp = ui.ctx().pixels_per_point();
        let want = (img_rect.width() * ppp).clamp(1024.0, 8192.0);
        let bucket = 2f32.powf(want.log2().ceil()).min(8192.0) as u32;
        let uri = src.uri().unwrap_or_default().to_string();
        if let egui::ImageSource::Bytes { uri: u, bytes } = &src {
            ui.ctx().include_bytes(u.clone(), bytes.clone());
        }
        match ui.ctx().try_load_texture(&uri, egui::TextureOptions::LINEAR, egui::load::SizeHint::Width(bucket)) {
            Ok(egui::load::TexturePoll::Ready { texture }) => {
                p.image(texture.id, img_rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
            }
            Ok(egui::load::TexturePoll::Pending { .. }) => {
                p.text(rect.center(), egui::Align2::CENTER_CENTER, "Drawing the schematic…", egui::FontId::proportional(14.0), theme::TEXT_DIM);
                ui.ctx().request_repaint();
            }
            Err(e) => {
                p.text(rect.center(), egui::Align2::CENTER_CENTER, format!("Couldn't load the schematic: {e}"), egui::FontId::proportional(14.0), theme::ERROR);
            }
        }
        let Some(idx) = idx else {
            p.text(rect.left_bottom() + egui::vec2(12.0, -12.0), egui::Align2::LEFT_BOTTOM, "Rebuild to make parts clickable.", egui::FontId::proportional(12.0), theme::TEXT_DIM);
            return;
        };
        // selected parts (from the board or the list) are outlined here too
        for (r, b) in &idx.parts {
            if self.selection.contains(r) {
                p.rect_stroke(to_screen(*b).expand(3.0), CornerRadius::same(2), egui::Stroke::new(2.0, theme::SELECT), egui::StrokeKind::Outside);
            }
        }
        let hover = resp.hover_pos().and_then(|h| idx.parts.iter().find(|(_, b)| to_screen(*b).expand(2.0).contains(h)).cloned());
        if let Some((r, b)) = &hover {
            p.rect_stroke(to_screen(*b).expand(3.0), CornerRadius::same(2), egui::Stroke::new(1.5, theme::ACCENT), egui::StrokeKind::Outside);
            if !resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                let value = self.view.as_ref().and_then(|v| v.footprints.iter().find(|f| &f.reference == r)).map(|f| f.value.clone()).unwrap_or_default();
                resp.clone().on_hover_text_at_pointer(format!("{r} {value}"));
            }
        }
        if resp.clicked() {
            let add = ui.input(|i| i.modifiers.shift || i.modifiers.ctrl);
            match hover {
                Some((r, _)) if add => {
                    if !self.selection.remove(&r) {
                        self.selection.insert(r);
                    }
                    self.fold_inspect = true;
                }
                Some((r, _)) => self.select_only(&r),
                None if !add => self.selection.clear(),
                None => {}
            }
        }
    }

    pub(super) fn render_tab(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add_space(12.0);
            let live = egui::Button::new(RichText::new("\u{F158}  Live 3D").color(theme::BG).strong()).fill(theme::ACCENT);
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
            if ui.button("\u{E722}  Re-render").clicked() {
                self.run_tool("Render", "render.py", &[]);
            }
            if ui.button("High quality").clicked() {
                self.run_tool("Render", "render.py", &["--hq"]);
            }
        });
        let path = self.files.render_dir.join(format!("{}.png", self.render_view));
        if !path.exists() {
            ui.centered_and_justified(|ui| ui.label(RichText::new("No renders yet. Press Render in the top bar.").color(theme::TEXT_DIM)));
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
        self.file_image_with(path, "", |b| b)
    }

    /// The same, with the file's bytes changed first (e.g. the schematic recoloured for the dark theme).
    pub(super) fn file_image_with(&mut self, path: &std::path::Path, variant: &str, f: fn(Vec<u8>) -> Vec<u8>) -> Option<egui::ImageSource<'static>> {
        let stamp = model::mtime(path)?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis();
        let key = if variant.is_empty() { path.to_path_buf() } else { path.with_extension(format!("{variant}.{}", path.extension()?.to_string_lossy())) };
        let bytes = match self.img_cache.get(&key) {
            Some((s, b)) if *s == stamp => b.clone(),
            _ => {
                let b: std::sync::Arc<[u8]> = f(std::fs::read(path).ok()?).into();
                self.img_cache.insert(key.clone(), (stamp, b.clone()));
                b
            }
        };
        let tag = path.to_string_lossy().replace(['\\', ':', '/'], "_");
        let ext = path.extension()?.to_string_lossy();
        let uri = format!("bytes://{tag}{variant}-{stamp}.{ext}");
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
    FabFolder,
    Editor,
    History,
    Current,
    /// Parts Lab with this part (or the board report) selected; "_sim" opens the Lab's Simulate mode
    Lab(String),
    /// tools/edit.py --json <ops>: (title, ops)
    Edit(String, String),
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
                .corner_radius(CornerRadius::same(theme::R_MD))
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
    ui.label(RichText::new(title).size(theme::size::CAPTION).strong().color(theme::TEXT_DIM));
    ui.add_space(2.0);
}

/// One row in the connections list. Returns true when clicked.
fn conn_row(ui: &mut egui::Ui, selected: bool, active: bool, dot: Color32, name: &str, sub: &str) -> bool {
    let fill = if selected { with_alpha(theme::ACCENT, 26) } else { Color32::TRANSPARENT };
    let r = egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, if selected { with_alpha(theme::ACCENT, 90) } else { Color32::TRANSPARENT }))
        .corner_radius(CornerRadius::same(theme::R_MD))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("●").color(dot).size(theme::size::CAPTION));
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
            ui.painter().rect_filled(r.rect, CornerRadius::same(theme::R_MD), with_alpha(Color32::WHITE, 6));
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
        // leave room for the thinking picker and Send on a narrow panel
        let chars = (((ui.available_width() - 225.0) / 7.5) as usize).clamp(8, 26);
        let label = RichText::new(format!("    {}  ▾", providers::short(&self.backend_label(), chars))).size(theme::size::SMALL).color(theme::TEXT);
        let mut choose: Option<String> = None;
        let mut open_conn = false;
        let resp = ui.menu_button(label, |ui| {
            ui.set_min_width(260.0);
            ui.label(RichText::new("AI BACKEND").size(theme::size::CAPTION).strong().color(theme::TEXT_DIM));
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
            if ui.button("\u{E71B}  Connections…").clicked() {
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

    /// Thinking level for the active AI, next to the backend picker.
    pub(super) fn thinking_picker(&mut self, ui: &mut egui::Ui) {
        let levels = self.thinking_levels();
        let cur = self.thinking();
        let name = |l: &str| if l.is_empty() { "auto".to_string() } else { l.to_string() };
        let mut pick: Option<String> = None;
        let tip = if self.cfg.active == "claude-code" {
            "How hard Claude thinks before answering (claude --effort). auto = Claude Code's default."
        } else {
            "Thinking for reasoning models (Qwen3, DeepSeek-R1, gpt-oss, o-series). off answers faster; high thinks longer. auto = the model's default."
        };
        let mut label = egui::text::LayoutJob::default();
        label.append("Thinking ", 0.0, egui::TextFormat { font_id: egui::FontId::proportional(12.0), color: theme::TEXT_DIM, ..Default::default() });
        label.append(&name(&cur), 0.0, egui::TextFormat { font_id: egui::FontId::proportional(12.0), color: if cur.is_empty() { theme::TEXT } else { theme::ACCENT }, ..Default::default() });
        ui.menu_button(label, |ui| {
            ui.set_min_width(170.0);
            ui.label(RichText::new("THINKING").size(theme::size::CAPTION).strong().color(theme::TEXT_DIM));
            for l in levels {
                if ui.selectable_label(cur == *l, name(l)).clicked() {
                    pick = Some(l.to_string());
                    ui.close();
                }
            }
        })
        .response
        .on_hover_text(tip);
        if let Some(l) = pick {
            let key = self.cfg.active.clone();
            if l.is_empty() {
                self.cfg.thinking.remove(&key);
            } else {
                self.cfg.thinking.insert(key, l);
            }
            self.cfg.save();
        }
    }

    pub(super) fn connections_window(&mut self, ctx: &egui::Context, time: f64) {
        if !self.show_connections {
            return;
        }
        let mut open = true;
        theme::scrim(ctx, "conn_dim");
        egui::Window::new(RichText::new("AI connections").strong().size(theme::size::SUBHEAD))
            .order(egui::Order::Foreground)
            .id(egui::Id::unique("connections"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size([860.0, 560.0])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .frame(theme::modal_frame())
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
        // the connection in use comes first, so it is never scrolled out of sight
        if active != "claude-code" {
            if let Some(e) = self.cfg.endpoints.iter().find(|e| e.id == active).cloned() {
                section(ui, "IN USE");
                let sub = format!("{}{}", if e.model.is_empty() { String::new() } else { format!("{} · ", e.model) }, e.base_url.trim_start_matches("http://").trim_start_matches("https://"));
                if conn_row(ui, sel == e.id, true, theme::ACCENT, &e.name, &sub) {
                    click = Some(e.id.clone());
                }
            }
        }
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
                } else if ui.small_button("\u{E72C}  Scan").clicked() {
                    self.discovered.clear();
                    self.discover_rx = Some(providers::discover(self.ctx.clone()));
                }
            });
        });
        if self.discovered.is_empty() {
            let custom_local = self.cfg.endpoints.iter().any(|e| e.id.starts_with("custom") && e.is_local() && !e.model.is_empty());
            let t = if self.discover_rx.is_some() {
                "Scanning local ports…"
            } else if custom_local {
                "No other local server found (your custom one is under CUSTOM)."
            } else {
                "No local AI server running."
            };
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
        if ui.button("\u{E710}  Custom endpoint").clicked() {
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
                Some(p) => ui.label(RichText::new(format!("\u{E73E}  Found at {}", p.display())).color(theme::ACCENT)),
                None => ui.add(egui::Label::new(RichText::new("Not installed. In PowerShell: irm https://claude.ai/install.ps1 | iex, then run `claude` once to sign in.").color(theme::WARN)).wrap()),
            };
            ui.add_space(12.0);
            let on = self.cfg.active == "claude-code";
            if ui.add_enabled(!on, egui::Button::new(RichText::new(if on { "\u{E73E}  In use" } else { "Use Claude Code" }).color(theme::BG).strong()).fill(theme::ACCENT)).clicked() {
                self.select_endpoint("claude-code");
            }
            ui.add_space(20.0);
            ui.add(egui::Label::new(RichText::new("Or pick any OpenAI-compatible endpoint on the left. Local servers are found automatically; cloud providers need an API key.").size(theme::size::SMALL).color(theme::TEXT_DIM)).wrap());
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
        // a local server the last scan didn't find: saved results (model list, tool test) are from an earlier run
        let down = ep.local && self.discover_rx.is_none() && !self.discovered.iter().any(|d| d.id == id);

        ui.horizontal(|ui| {
            ui.label(RichText::new(&ep.name).size(20.0).strong());
            if active {
                theme::pill(with_alpha(theme::ACCENT, 40)).show(ui, |ui| ui.label(RichText::new("ACTIVE").size(theme::size::CAPTION).strong().color(theme::ACCENT)));
            }
        });
        if let Some(p) = preset {
            ui.horizontal(|ui| {
                ui.label(RichText::new(p.blurb).color(theme::TEXT_DIM));
                ui.hyperlink_to(if p.local { "Get it ↗" } else { "Get a key ↗" }, p.key_url);
            });
        }
        if down {
            ui.add_space(6.0);
            egui::Frame::new().fill(with_alpha(theme::WARN, 22)).stroke(Stroke::new(1.0, with_alpha(theme::WARN, 90))).corner_radius(CornerRadius::same(theme::R_MD)).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                let port = ep.base_url.rsplit(':').next().unwrap_or("").trim_end_matches("/v1");
                ui.add(egui::Label::new(RichText::new(format!("Not running: nothing answers at {}. Start the server (port {port}), then press Reconnect & test.", ep.base_url)).color(theme::WARN)).wrap());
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
                Some(true) => ("\u{E90F}  Function calling works: the AI can edit the circuit and run the pipeline", theme::ACCENT),
                Some(false) => ("Chat only: this model can't call tools, so it gets the board data with each message", theme::WARN),
                None => ("Not tested yet", theme::TEXT_DIM),
            };
            let (t, c) = if down && ep.tools.is_some() { (format!("Last test: {t}"), theme::TEXT_DIM) } else { (t.to_string(), c) };
            ui.add(egui::Label::new(RichText::new(t).size(theme::size::SMALL).color(c)).wrap());
            ui.end_row();
        });
        ui.add_space(12.0);
        if let Some((msg, col)) = self.config_status.get(&id) {
            egui::Frame::new()
                .fill(with_alpha(*col, 22))
                .stroke(Stroke::new(1.0, with_alpha(*col, 80)))
                .corner_radius(CornerRadius::same(theme::R_MD))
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
            let b = egui::Button::new(RichText::new(if ep.models.is_empty() { "\u{E71B}  Connect" } else { "\u{E72C}  Reconnect & test" }).color(theme::BG).strong()).fill(theme::ACCENT);
            if ui.add_enabled(!busy && !ep.base_url.trim().is_empty(), b).clicked() {
                connect = true;
            }
            if ui.add_enabled(!busy && !active && !ep.model.is_empty(), egui::Button::new(if active { "\u{E73E}  In use" } else { "Use this" })).clicked() {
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
            self.forget_model_memory();
            let label = self.backend_label();
            self.toast(format!("Using {label}"), theme::ACCENT);
        }
    }

    pub(super) fn palette(&mut self, ctx: &egui::Context) {
        if !self.palette_open {
            return;
        }
        // (label, icon, action, extra search words)
        let mut cmds: Vec<(String, &'static str, Act, String)> = Vec::new();
        let mut add = |label: &str, icon: &'static str, act: Act, keys: &str| cmds.push((label.to_string(), icon, act, keys.to_string()));
        add("Home", "\u{E80F}", Act::Home(super::home::Page::Home), "start");
        add("New project…", "\u{E710}", Act::NewProject, "create board");
        add("All projects", "\u{E8B7}", Act::Home(super::home::Page::Projects), "open projects page list boards");
        add("Templates and ideas", "\u{E8F1}", Act::Home(super::home::Page::Templates), "examples");
        add("Settings", "\u{E713}", Act::Home(super::home::Page::Settings), "preferences options editor");
        add("Show project folder", "\u{E838}", Act::Folder, "open explorer files");
        add("Build board", "\u{E768}", Act::Run("Build", "build.py", vec![]), "erc sync netlist");
        add("Build and apply PLACEMENT", "\u{E768}", Act::Run("Build", "build.py", vec!["--place"]), "place positions");
        add("Autoroute (GND pour)", "\u{E8F0}", Act::Run("Autoroute", "autoroute.py", vec!["--pour", "GND"]), "route freerouting tracks");
        add("Rip up and re-route everything (Ctrl+Z undoes)", "\u{E8F0}", Act::Run("Autoroute", "autoroute.py", vec!["--clean", "--pour", "GND"]), "route clean");
        add("Run DRC (design-rule check)", "\u{E9D5}", Act::Run("Check", "check.py", vec![]), "drc erc errors");
        add("Photo render (ray-traced)", "\u{E722}", Act::Run("Render", "render.py", vec![]), "pictures images photo");
        add("Export fab files (Gerbers, BOM, CPL)", "\u{E896}", Act::Run("Export fab files", "fab.py", vec![]), "bom bill of materials cpl placement jlcpcb order manufacture gerber");
        add("Show the fab files (BOM, CPL, Gerbers)", "\u{E838}", Act::FabFolder, "bom bill of materials order jlcpcb");
        add("Open in KiCad", "\u{E8A7}", Act::Kicad, "kicad pcbnew");
        add("Open the circuit in an editor", "\u{E943}", Act::Editor, "code python vs code notepad");
        add("Go to Schematic", "\u{F22C}", Act::Tab(Tab::Schematic), "");
        add("Go to Code", "\u{E943}", Act::Tab(Tab::Code), "python circuit");
        add("Go to PCB", "\u{E950}", Act::Tab(Tab::Pcb), "board layout");
        add("Go to 3D", "\u{F158}", Act::Tab(Tab::Render), "render");
        add("Fit board in view", "\u{E9A6}", Act::Fit, "zoom");
        add(if self.layers.current { "Hide the current view (I)" } else { "Show the current view (I): amps, voltage drop, hot spots" }, "\u{E945}", Act::Current, "power current ir drop voltage heat thermal amps density");
        add("Power report (current, voltage drop, heating)", "\u{E945}", Act::Run("Power analysis", "power.py", vec![]), "power current ir drop voltage heat thermal ipc");
        add("Go to the Lab", "\u{F0E2}", Act::Tab(Tab::Lab), "parts lab test simulate spice ngspice bench datasheet");
        add("Simulate the board: run firmware or power it on (Lab)", "\u{E768}", Act::Lab("_sim".into()), "simulate run firmware micropython code blink led circuit spice 555 oled servo flash");
        add("Check the parts on this board (Parts Lab)", "\u{E9D5}", Act::Lab("_board".into()), "parts lab datasheet rules pull-up decoupling led crystal usb-c");
        for (id, name, cat) in self.lab_catalog_names() {
            add(&format!("Lab: test {name}"), "\u{F0E2}", Act::Lab(id), &format!("parts lab simulate {cat}"));
        }
        add("3D: isometric", "\u{F158}", Act::View3d(Preset::Iso), "");
        add("3D: top", "\u{F158}", Act::View3d(Preset::Top), "");
        add("3D: bottom", "\u{F158}", Act::View3d(Preset::Bottom), "");
        add("AI connections…", "\u{E71B}", Act::Connections, "model endpoint ollama llama openai key");
        add("Scan for local AI servers", "\u{E72C}", Act::Scan, "ollama lm studio llama.cpp");
        add("New chat", "\u{E710}", Act::NewChat, "clear conversation");
        add("Chat history", "\u{E81C}", Act::History, "conversations previous saved");
        add("AI: use Claude Code", "\u{F4A5}", Act::Backend("claude-code".into()), "model");
        if !self.selection.is_empty() {
            let refs: Vec<String> = self.selection.iter().cloned().collect();
            let list = refs.join(", ");
            let ops = |op: &dyn Fn(&str) -> serde_json::Value| serde_json::Value::Array(refs.iter().map(|r| op(r)).collect()).to_string();
            add(&format!("Rotate {list} 90°"), "\u{E7AD}", Act::Edit(format!("Rotate {list}"), ops(&|r| serde_json::json!({"op": "place", "ref": r, "turn": 90}))), "turn r");
            add(&format!("Rotate {list} −90°"), "\u{E7AD}", Act::Edit(format!("Rotate {list}"), ops(&|r| serde_json::json!({"op": "place", "ref": r, "turn": -90}))), "turn clockwise");
            add(&format!("Flip {list} to the other side"), "\u{E8AB}", Act::Edit(format!("Flip {list}"), ops(&|r| serde_json::json!({"op": "flip", "ref": r}))), "bottom top side mirror");
            add(&format!("Lock {list}"), "\u{E72E}", Act::Edit(format!("Lock {list}"), ops(&|r| serde_json::json!({"op": "place", "ref": r, "lock": true}))), "fix");
            add(&format!("Unlock {list}"), "\u{E785}", Act::Edit(format!("Unlock {list}"), ops(&|r| serde_json::json!({"op": "place", "ref": r, "lock": false}))), "");
            add(&format!("Remove the tracks of {list}"), "\u{E8C6}", Act::Edit(format!("Unroute {list}"), serde_json::json!([{"op": "unroute", "refs": refs}]).to_string()), "unroute rip up");
        }
        if let Some(s) = self.last_snapshot() {
            let what = if s.label.starts_with("Redo: ") { "Redo" } else { "Undo" };
            add(&format!("{what} “{}”", s.label.trim_start_matches("Redo: ")), "\u{E7A7}", Act::UndoAi, "undo redo revert");
        }
        if self.agent.is_none() && self.cfg.active != "claude-code" && !self.oai_history.is_empty() {
            add("Compact the chat (summarize older messages)", "\u{E8A5}", Act::Compact, "context tokens");
        }
        for e in &self.cfg.endpoints {
            let m = if e.model.is_empty() { String::new() } else { format!(" · {}", e.model) };
            add(&format!("AI: use {}{m}", e.name), "\u{F4A5}", Act::Backend(e.id.clone()), "model");
        }
        for b in self.boards.iter().filter(|b| **b != self.board || self.home.is_some()) {
            add(&format!("Open project {b}"), "\u{E8B7}", Act::OpenProject(b.clone()), b);
        }
        if let Some(v) = &self.view {
            let mut fps: Vec<&model::Footprint> = v.footprints.iter().filter(|f| !f.is_hole()).collect();
            fps.sort_by(|a, b| model::natural_cmp(&a.reference, &b.reference));
            for f in fps {
                add(&format!("Select {}  {}", f.reference, f.value), "\u{E950}", Act::Select(f.reference.clone()), &f.reference);
            }
            for n in &v.nets {
                add(&format!("Highlight net {n}"), "〰", Act::Net(n.clone()), n);
            }
        }
        // rank: an exact part or net name first, then words that start with the query, then substring matches
        let q = self.palette_query.to_lowercase();
        let toks: Vec<&str> = q.split_whitespace().collect();
        let score = |label: &str, keys: &str| -> Option<i32> {
            let hay = format!("{} {}", label.to_lowercase(), keys.to_lowercase());
            let words: Vec<&str> = hay.split(|c: char| !c.is_alphanumeric() && c != '+' && c != '.').filter(|w| !w.is_empty()).collect();
            let mut sc = 0;
            for t in &toks {
                if words.iter().any(|w| w == t) {
                    sc += 3;
                } else if words.iter().any(|w| w.starts_with(t)) {
                    sc += 2;
                } else if hay.contains(t) {
                    sc += 1;
                } else {
                    return None;
                }
            }
            if !q.trim().is_empty() && keys.to_lowercase() == q.trim() {
                sc += 10; // the name itself: "gnd" → Highlight net GND, "c1" → Select C1
            }
            if label.to_lowercase().starts_with(q.trim()) {
                sc += 2;
            }
            Some(sc)
        };
        let mut ranked: Vec<(i32, usize, (String, &'static str, Act, String))> =
            cmds.into_iter().enumerate().filter_map(|(i, c)| score(&c.0, &c.3).map(|s| (s, i, c))).collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let total = ranked.len();
        let mut shown: Vec<(String, &'static str, Act)> = ranked.into_iter().take(12).map(|(_, _, (l, i, a, _))| (l, i, a)).collect();
        if !q.trim().is_empty() {
            let who = self.backend_name();
            shown.push((format!("Ask {}: {}", providers::short(&who, 18), self.palette_query.trim()), "◈", Act::Ask(self.palette_query.trim().to_string())));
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
        ctx.layer_painter(egui::LayerId::new(egui::Order::Middle, egui::Id::unique("pal_dim"))).rect_filled(screen, 0.0, Color32::from_black_alpha(150));
        egui::Area::new(egui::Id::unique("palette"))
            .order(egui::Order::Foreground)
            .pivot(egui::Align2::CENTER_TOP)
            .fixed_pos(egui::pos2(screen.center().x, screen.top() + 90.0))
            .show(ctx, |ui| {
                theme::modal_frame()
                    .inner_margin(Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(620.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("⌕").size(theme::size::TITLE).color(theme::ACCENT));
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
                                .corner_radius(CornerRadius::same(theme::R_MD))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.add_sized([18.0, 18.0], egui::Label::new(RichText::new(*icon).color(if on { theme::ACCENT } else { theme::TEXT_DIM })));
                                        ui.label(highlight_match(label, self.palette_query.trim()));
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if on {
                                                ui.label(RichText::new("↵").color(theme::ACCENT));
                                            }
                                            if let Some(k) = shortcut_for(label) {
                                                keycap(ui, k);
                                            }
                                        });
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
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            let more = if total > 12 { format!("12 of {total} shown: type more to narrow · ") } else { String::new() };
                            ui.label(RichText::new(format!("{more}↑↓ move · ↵ run · Esc close")).size(theme::size::CAPTION).color(theme::TEXT_FAINT));
                        });
                    });
            });
        if esc {
            self.palette_open = false;
        }
        if let Some(i) = run {
            self.palette_open = false;
            let act = shown.into_iter().nth(i).map(|(_, _, a)| a);
            // editor commands leave the Home screen
            if matches!(act, Some(Act::Run(..) | Act::Tab(_) | Act::Fit | Act::View3d(_) | Act::Select(_) | Act::Net(_) | Act::Ask(_) | Act::NewChat | Act::Edit(..) | Act::History | Act::Current | Act::Lab(_))) {
                self.home = None;
            }
            match act {
                Some(Act::Run(t, s, a)) => self.run_tool(t, s, &a),
                Some(Act::Tab(t)) => self.tab = t,
                Some(Act::Current) => {
                    self.tab = Tab::Pcb;
                    self.toggle_current();
                }
                Some(Act::Lab(id)) if id == "_sim" => {
                    self.tab = Tab::Lab;
                    self.lab.sim.mode = super::labsim::LabMode::Simulate;
                }
                Some(Act::Lab(id)) => {
                    self.tab = Tab::Lab;
                    self.lab.sim.mode = super::labsim::LabMode::Parts;
                    self.lab.selected = id.clone();
                    if id == "_board" {
                        self.lab_check_board();
                    }
                }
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
                Some(Act::NewChat) => self.new_chat(),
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
                    let pro = self.files.pro.clone();
                    self.open_in_kicad(&pro);
                }
                Some(Act::Home(p)) => self.go_home(p),
                Some(Act::NewProject) => self.new_project = Some(super::home::NewProject::new(super::home::Start::Blank)),
                Some(Act::OpenProject(name)) => self.open_project(&name),
                Some(Act::Folder) => {
                    let _ = std::process::Command::new("explorer").arg(&self.root).spawn();
                }
                Some(Act::FabFolder) => {
                    let fab = self.root.join("build").join(&self.board).join("fab");
                    if fab.exists() {
                        let _ = std::process::Command::new("explorer").arg(fab).spawn();
                    } else {
                        self.toast("No fab files yet: press ⬇ Export first.".to_string(), theme::WARN);
                    }
                }
                Some(Act::Editor) => self.open_in_editor(None),
                Some(Act::History) => self.show_history = true,
                Some(Act::Edit(title, ops)) => self.run_edit(&title, &ops),
                None => {}
            }
        }
    }

    /// The circuit diff of one AI run: removed lines red, added green, long unchanged runs folded.
    pub(super) fn diff_window(&mut self, ctx: &egui::Context) {
        let Some(k) = self.show_diff else { return };
        let Some(ops) = self.change_diffs.get(&k).cloned() else {
            self.show_diff = None;
            return;
        };
        let mut open = true;
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
        theme::scrim(ctx, "diff_dim");
        let screen = ctx.content_rect();
        egui::Window::new(RichText::new(format!("Changes to circuits/{}.py", self.board)).size(theme::size::SUBHEAD).strong())
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .frame(theme::modal_frame())
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size([(screen.width() * 0.7).min(900.0), screen.height() * 0.72])
            .show(ctx, |ui| {
                ui.label(RichText::new("Before and after the AI's run. Undo (Ctrl+Z) puts the old version back.").size(theme::size::CAPTION).color(theme::TEXT_DIM));
                ui.add_space(6.0);
                egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let n = ops.len();
                    let near = |i: usize| (i.saturating_sub(3)..(i + 4).min(n)).any(|j| ops[j].0 != '=');
                    let (mut old_no, mut new_no) = (0usize, 0usize);
                    let mut folded = 0usize;
                    for (i, (k, line)) in ops.iter().enumerate() {
                        match k {
                            '-' => old_no += 1,
                            '+' => new_no += 1,
                            _ => {
                                old_no += 1;
                                new_no += 1;
                            }
                        }
                        if *k == '=' && !near(i) {
                            folded += 1;
                            continue;
                        }
                        if folded > 0 {
                            ui.label(RichText::new(format!("   ⋯ {folded} unchanged lines")).size(theme::size::CAPTION).color(theme::TEXT_FAINT));
                            folded = 0;
                        }
                        let (bg, fg, sign) = match k {
                            '-' => (with_alpha(theme::ERROR, 34), theme::TEXT, "−"),
                            '+' => (with_alpha(theme::ACCENT, 34), theme::TEXT, "+"),
                            _ => (Color32::TRANSPARENT, theme::TEXT_DIM, " "),
                        };
                        let no = if *k == '-' { old_no } else { new_no };
                        egui::Frame::new().fill(bg).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(format!("{no:>4} {sign} {line}")).monospace().size(12.0).color(fg));
                        });
                    }
                    if folded > 0 {
                        ui.label(RichText::new(format!("   ⋯ {folded} unchanged lines")).size(theme::size::CAPTION).color(theme::TEXT_FAINT));
                    }
                });
            });
        if !open {
            self.show_diff = None;
        }
    }

    /// Earlier conversations about this board: open one to continue it, or delete it.
    pub(super) fn history_window(&mut self, ctx: &egui::Context) {
        if !self.show_history {
            self.history_list.clear();
            return;
        }
        if self.history_list.is_empty() {
            self.history_list = crate::chats::list(&self.board);
        }
        let mut open = true;
        let mut pick: Option<usize> = None;
        let mut del: Option<usize> = None;
        let mut new = false;
        let busy = self.agent.is_some();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            open = false;
        }
        theme::scrim(ctx, "hist_dim");
        let confirm_id = egui::Id::unique("hist_confirm");
        let confirm: Option<String> = ctx.data(|d| d.get_temp(confirm_id));
        egui::Window::new(format!("Chat history · {}", self.board))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .frame(theme::modal_frame())
            .default_size([520.0, 440.0])
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{} conversations, newest first. They are saved after every answer.", self.history_list.len())).size(12.0).color(theme::TEXT_DIM));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(!busy, egui::Button::new("+ New chat")).clicked() {
                            new = true;
                        }
                    });
                });
                ui.separator();
                if self.history_list.is_empty() {
                    ui.label(RichText::new("No saved chats for this board yet.").color(theme::TEXT_DIM));
                }
                egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                    for (i, c) in self.history_list.iter().enumerate() {
                        let current = self.chat_id.as_deref() == Some(c.id.as_str());
                        egui::Frame::new()
                            .fill(if current { with_alpha(theme::ACCENT, 20) } else { theme::PANEL_2 })
                            .stroke(Stroke::new(1.0, if current { with_alpha(theme::ACCENT, 120) } else { theme::BORDER }))
                            .corner_radius(CornerRadius::same(theme::R_SM))
                            .inner_margin(Margin::symmetric(10, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.set_width(ui.available_width() - 130.0);
                                        ui.add(egui::Label::new(RichText::new(&c.title).strong()).truncate());
                                        let who = if c.backend == "claude-code" { "Claude Code".to_string() } else { self.cfg.endpoints.iter().find(|e| e.id == c.backend).map(|e| e.name.clone()).unwrap_or(c.backend.clone()) };
                                        let asks = c.items.iter().filter(|i| matches!(i, crate::chats::SavedItem::User { .. })).count();
                                        ui.label(RichText::new(format!("{} · {} · {who}", when(c.updated), super::home::plural(asks, "question"))).size(11.5).color(theme::TEXT_DIM));
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        // two clicks: "Delete", then "Delete?" (the file is gone for good)
                                        let asking = confirm.as_deref() == Some(c.id.as_str());
                                        let b = if asking {
                                            egui::Button::new(RichText::new("Delete?").color(theme::BG).strong()).fill(theme::ERROR)
                                        } else {
                                            egui::Button::new(RichText::new("Delete").color(theme::TEXT_DIM))
                                        };
                                        let r = ui.add_enabled(!busy && !current, b).on_hover_text(if asking { "Click again to delete this chat for good" } else { "Delete this chat" });
                                        if r.clicked() {
                                            if asking {
                                                del = Some(i);
                                            } else {
                                                ui.ctx().data_mut(|d| d.insert_temp(confirm_id, c.id.clone()));
                                            }
                                        }
                                        if ui.add_enabled(!busy && !current, egui::Button::new(if current { "Current" } else { "Open" })).clicked() {
                                            pick = Some(i);
                                        }
                                    });
                                });
                            });
                        ui.add_space(4.0);
                    }
                });
            });
        if let Some(i) = del {
            let c = self.history_list.remove(i);
            crate::chats::delete(&c.board, &c.id);
            if self.history_list.is_empty() {
                self.history_list = Vec::new();
            }
        }
        if let Some(i) = pick {
            let c = self.history_list[i].clone();
            self.save_chat();
            self.open_chat(c);
            open = false;
        }
        if new {
            self.save_chat();
            self.new_chat();
            open = false;
        }
        if !open {
            self.show_history = false;
            self.history_list.clear();
        }
    }

    pub(super) fn draw_toasts(&mut self, ctx: &egui::Context) {
        const LIFE: f32 = 4.5;
        self.toasts.retain(|(_, _, t)| t.elapsed().as_secs_f32() < LIFE);
        // top centre, under the toolbar: at the bottom right they covered the Project panel's buttons
        let screen = ctx.content_rect();
        let mut y = screen.top() + 86.0;
        for (i, (text, col, born)) in self.toasts.iter().enumerate().rev() {
            let age = born.elapsed().as_secs_f32();
            let a = (age / 0.18).min((LIFE - age) / 0.5).clamp(0.0, 1.0);
            let slide = (1.0 - (age / 0.25).min(1.0)).powi(2) * 24.0;
            let resp = egui::Area::new(egui::Id::unique(("toast", i)))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::CENTER_TOP)
                .fixed_pos(egui::pos2(screen.center().x, y - slide))
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(theme::PANEL_2)
                        .stroke(Stroke::new(1.0, with_alpha(*col, 110)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin { left: 10, right: 14, top: 8, bottom: 10 })
                        .shadow(egui::Shadow { offset: [0, 6], blur: 24, spread: 0, color: with_alpha(*col, 40) })
                        .multiply_with_opacity(a)
                        .show(ui, |ui| {
                            let (glyph, body) = if let Some(t) = text.strip_prefix("✓ ") {
                                ("\u{E73E}", t)
                            } else if let Some(t) = text.strip_prefix("✗ ") {
                                ("\u{E711}", t)
                            } else if *col == theme::ERROR {
                                ("\u{EA39}", text.as_str())
                            } else {
                                ("\u{F4A5}", text.as_str())
                            };
                            ui.horizontal(|ui| {
                                theme::icon_tile(ui, glyph, *col, 22.0);
                                ui.label(RichText::new(body).color(theme::TEXT));
                            });
                            // how long it stays: a thin bar drains along the bottom
                            let r = ui.min_rect();
                            let left = (1.0 - age / LIFE).clamp(0.0, 1.0);
                            let y = r.bottom() + 6.0;
                            ui.painter().line_segment([egui::pos2(r.left(), y), egui::pos2(r.left() + r.width() * left, y)], Stroke::new(2.0, with_alpha(*col, (160.0 * a) as u8)));
                        });
                });
            y += resp.response.rect.height() + 6.0;
        }
    }
}

/// Block and part rectangles of the grouped schematic, in its mm.
pub(crate) struct SchIndex {
    pub size: egui::Vec2,
    pub groups: Vec<(String, egui::Rect)>,
    pub parts: Vec<(String, egui::Rect)>,
}

/// "5 min ago", "yesterday", or a date, for a time in seconds since 1970.
fn when(secs: u64) -> String {
    let d = crate::chats::now_secs().saturating_sub(secs);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86_399 => format!("{} h ago", d / 3600),
        86_400..=172_799 => "yesterday".into(),
        _ => format!("{} days ago", d / 86_400),
    }
}

/// A menu entry with its keyboard shortcut on the right, like desktop menus.
fn menu_item(ui: &mut egui::Ui, label: &str, key: &str) -> egui::Response {
    let b = egui::Button::new(label).shortcut_text(RichText::new(key).color(theme::TEXT_FAINT));
    ui.add(b)
}

/// A small key label: "Ctrl K".
fn keycap(ui: &mut egui::Ui, key: &str) {
    egui::Frame::new()
        .fill(theme::CARD)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(RichText::new(key).size(theme::size::CAPTION).color(theme::TEXT_DIM));
        });
}

/// The keyboard shortcut of a palette command, shown next to it.
fn shortcut_for(label: &str) -> Option<&'static str> {
    Some(match label {
        l if l.starts_with("Fit board") => "F",
        l if l.starts_with("Rotate") && l.ends_with(" 90°") => "R",
        l if l.starts_with("Flip ") => "Shift F",
        l if l.starts_with("Undo ") || l.starts_with("Redo ") => "Ctrl Z",
        "Go to Schematic" => "Ctrl 1",
        "Go to Code" => "Ctrl 2",
        "Go to PCB" => "Ctrl 3",
        "Go to 3D" => "Ctrl 4",
        _ => return None,
    })
}

/// The label with the typed text picked out, so it's clear why a row matched.
fn highlight_match(label: &str, q: &str) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let normal = egui::TextFormat { font_id: egui::FontId::proportional(14.0), color: theme::TEXT, ..Default::default() };
    let hit = egui::TextFormat { color: theme::ACCENT, ..normal.clone() };
    let at = if q.is_empty() { None } else { label.to_lowercase().find(&q.to_lowercase()).filter(|&i| label.is_char_boundary(i) && label.is_char_boundary(i + q.len())) };
    match at {
        Some(i) => {
            job.append(&label[..i], 0.0, normal.clone());
            job.append(&label[i..i + q.len()], 0.0, hit);
            job.append(&label[i + q.len()..], 0.0, normal);
        }
        None => job.append(label, 0.0, normal),
    }
    job
}

/// The schematic SVG in the app's dark colours (the file on disk keeps KiCad's light ones for printing):
/// sheet and block backgrounds dark, symbol outlines and text light, wires teal, pin text blue.
fn dark_schematic(bytes: Vec<u8>) -> Vec<u8> {
    let Ok(mut s) = String::from_utf8(bytes) else { return Vec::new() };
    for (from, to) in [
        ("font-weight:bold;fill:#FFFFFF", "font-weight:bold;fill:#F2F2F2"), // block titles stay light
        ("fill:#FFFFFF", "fill:#1B1B1D"),
        ("stroke:#FFFFFF", "stroke:#1B1B1D"),
        ("fill:#FFFFC2", "fill:#26262A"),
        ("#840000", "#D9C7A7"),
        ("#0000C8", "#8AB4F8"),
        ("#008484", "#4FD1C5"),
        ("#008400", "#4FD1C5"),
        ("fill:#F7F5EE", "fill:#202023"),
        ("stroke:#3A6EA5", "stroke:#34343A"),
        ("fill:#3A6EA5", "fill:#1E4836"),
        ("#000000", "#C8C8CC"),
    ] {
        s = s.replace(from, to);
    }
    s.into_bytes()
}
