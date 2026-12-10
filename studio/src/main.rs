#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod app;
mod canvas;
mod fx;
mod chats;
mod jobs;
mod launch;
mod model;
mod oai_agent;
mod providers;
mod theme;
mod viewer3d;
mod web;

use std::path::PathBuf;

fn find_project_root() -> PathBuf {
    // 1) explicit argument, 2) AIPCB_ROOT, 3) walk up from the exe / cwd looking for tools/build.py
    if let Some(a) = std::env::args().nth(1) {
        return PathBuf::from(a);
    }
    if let Ok(r) = std::env::var("AIPCB_ROOT") {
        return PathBuf::from(r);
    }
    let starts = [std::env::current_exe().ok(), std::env::current_dir().ok()];
    for s in starts.into_iter().flatten() {
        let mut p = s.as_path();
        loop {
            if p.join("tools").join("build.py").exists() {
                return p.to_path_buf();
            }
            match p.parent() {
                Some(par) => p = par,
                None => break,
            }
        }
    }
    std::env::current_dir().unwrap_or_default()
}

/// Apply the tool paths that setup.ps1 saved in `aipcb.local.json` (keys are environment variable names).
/// A variable that is already set wins. `UV` is put on PATH so `uv run` works for Studio and the agents.
fn load_local_config(root: &std::path::Path) {
    let Ok(text) = std::fs::read_to_string(root.join("aipcb.local.json")) else { return };
    let Ok(serde_json::Value::Object(map)) = serde_json::from_str(text.trim_start_matches('\u{feff}')) else {
        return;
    };
    for (key, value) in map {
        let Some(value) = value.as_str().filter(|v| !v.is_empty() && !key.starts_with('_')) else { continue };
        if key == "UV" {
            let dir = PathBuf::from(value).parent().map(PathBuf::from).unwrap_or_default();
            let mut paths = vec![dir];
            if let Some(old) = std::env::var_os("PATH") {
                paths.extend(std::env::split_paths(&old));
            }
            if let Ok(joined) = std::env::join_paths(paths) {
                // SAFETY: runs at startup, before any other thread exists.
                unsafe { std::env::set_var("PATH", joined) };
            }
        } else if std::env::var_os(&key).is_none() {
            // SAFETY: as above.
            unsafe { std::env::set_var(&key, value) };
        }
    }
}

fn main() -> eframe::Result<()> {
    let root = find_project_root();
    load_local_config(&root);
    // AIPCB_SIZE=WxH sets the start size (for testing layouts).
    let size = std::env::var("AIPCB_SIZE")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some([w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?])
        })
        .unwrap_or([1600.0, 960.0]);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("aipcb Studio")
        .with_inner_size(size)
        .with_min_inner_size([1280.0, 760.0]);
    // AIPCB_HIDDEN=1: open far off-screen, without a taskbar button and without taking focus, so automated test
    // runs (screenshots, AI tasks) don't disturb the user. The window still renders, so AIPCB_SCREENSHOT works.
    if std::env::var_os("AIPCB_HIDDEN").is_some() {
        viewport = viewport.with_position([-32000.0, -32000.0]).with_taskbar(false).with_active(false);
    }
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "aipcb Studio",
        options,
        Box::new(move |cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            theme::setup(&cc.egui_ctx);
            Ok(Box::new(app::Studio::new(root, cc.egui_ctx.clone())))
        }),
    )
}
