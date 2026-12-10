//! Runs the project's pipeline scripts (uv run tools/*.py) in the background, streaming their output.

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};

pub enum JobEvent {
    Line(String),
    Exited(i32),
}

pub struct Job {
    pub title: String,
    pub rx: Receiver<JobEvent>,
    pub chat_index: usize,
    /// Silent jobs (view refresh) are not shown in the chat.
    pub silent: bool,
    /// Board files saved before a job that changes the board (Undo restores them); dropped if nothing changed.
    pub snapshot: Option<std::path::PathBuf>,
}

pub fn spawn(root: &Path, program: &Path, args: &[String], ctx: egui::Context) -> std::io::Result<Receiver<JobEvent>> {
    let mut cmd = Command::new(program);
    cmd.current_dir(root)
        .args(args)
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn()?;
    let (tx, rx) = channel();
    let out = child.stdout.take().unwrap();
    let err = child.stderr.take().unwrap();
    {
        let tx = tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for l in BufReader::new(err).lines().map_while(Result::ok) {
                // SKiDL/uv chatter on stderr; keep it but drop the noisiest lines.
                if l.contains("SyntaxWarning") || l.contains("split_unquoted") || l.contains("fp-lib-table") {
                    continue;
                }
                let _ = tx.send(JobEvent::Line(l));
                ctx.request_repaint();
            }
        });
    }
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(JobEvent::Line(l));
            ctx.request_repaint();
        }
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        let _ = tx.send(JobEvent::Exited(code));
        ctx.request_repaint();
    });
    Ok(rx)
}
