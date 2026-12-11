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

/// Processes started by spawn that are still running: (pid, writes the board). Studio stops the others when it closes.
static RUNNING: std::sync::Mutex<Vec<(u32, bool)>> = std::sync::Mutex::new(Vec::new());

/// Scripts that save the .kicad_pcb: left to finish when Studio closes, so the board is never cut off mid-save.
fn writes_board(args: &[String]) -> bool {
    args.iter().any(|a| ["tools/build.py", "tools/autoroute.py", "tools/edit.py"].contains(&a.as_str()))
}

/// Stop every running job that doesn't write the board (checks, part tests, simulations, renders...), with the
/// processes it started. Returns how many board-writing jobs are still running.
pub fn stop_on_exit() -> usize {
    let list = RUNNING.lock().map(|l| l.clone()).unwrap_or_default();
    for (pid, _) in list.iter().filter(|(_, keep)| !keep) {
        kill_pid(*pid);
    }
    list.iter().filter(|(_, keep)| *keep).count()
}

pub fn kill_pid(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status();
    }
    #[cfg(not(windows))]
    let _ = Command::new("kill").arg(pid.to_string()).status();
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
    let pid = child.id();
    if let Ok(mut l) = RUNNING.lock() {
        l.push((pid, writes_board(args)));
    }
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
        if let Ok(mut l) = RUNNING.lock() {
            l.retain(|(p, _)| *p != pid);
        }
        let _ = tx.send(JobEvent::Exited(code));
        ctx.request_repaint();
    });
    Ok(rx)
}
