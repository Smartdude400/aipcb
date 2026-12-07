#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent;
mod app;
mod canvas;
mod jobs;
mod model;
mod oai_agent;
mod providers;
mod theme;
mod viewer3d;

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

fn main() -> eframe::Result<()> {
    let root = find_project_root();
    // AIPCB_SIZE=WxH sets the start size (for testing layouts).
    let size = std::env::var("AIPCB_SIZE")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some([w.trim().parse::<f32>().ok()?, h.trim().parse::<f32>().ok()?])
        })
        .unwrap_or([1600.0, 960.0]);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("aipcb Studio")
            .with_inner_size(size)
            .with_min_inner_size([1280.0, 760.0]),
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
