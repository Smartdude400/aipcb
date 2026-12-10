//! Open KiCad and a text editor by program path, not by file association: `.kicad_pro` and `.py` often have no
//! default handler on Windows (or `.py` runs the file with Python, or KiCad 9 opens a KiCad 10 board).

use std::path::{Path, PathBuf};
use std::process::Command;

#[cfg(windows)]
fn no_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
}
#[cfg(not(windows))]
fn no_window(_: &mut Command) {}

/// A program on PATH (`where`), first match.
pub fn which(name: &str) -> Option<PathBuf> {
    let mut cmd = Command::new("where");
    cmd.arg(name);
    no_window(&mut cmd);
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8_lossy(&out.stdout).lines().map(str::trim).find(|l| !l.is_empty()).map(PathBuf::from)
}

/// Open a KiCad project in KiCad 10 (kicad.exe next to kicad-cli.exe).
pub fn open_kicad(kicad_cli: &Path, pro: &Path) -> Result<(), String> {
    if !pro.exists() {
        return Err("This board has no KiCad project yet. Press ▶ Build first.".into());
    }
    let exe = kicad_cli.with_file_name("kicad.exe");
    if !exe.exists() {
        return Err(format!("KiCad 10 not found at {}. Set KICAD_HOME or run setup.", exe.display()));
    }
    Command::new(exe).arg(pro).spawn().map(|_| ()).map_err(|e| format!("Could not start KiCad: {e}"))
}

/// Open a file in a text editor, at a line when the editor can: the configured command, else VS Code (`code`),
/// else Notepad++, else Notepad. `editor` may contain {file} and {line}.
pub fn open_editor(editor: &str, file: &Path, line: Option<usize>) -> Result<String, String> {
    let line = line.unwrap_or(1).max(1);
    let f = file.to_string_lossy().to_string();
    if !editor.trim().is_empty() {
        let parts: Vec<String> = editor
            .split_whitespace()
            .map(|p| p.replace("{file}", &f).replace("{line}", &line.to_string()))
            .collect();
        let mut cmd = Command::new(&parts[0]);
        cmd.args(&parts[1..]);
        if !editor.contains("{file}") {
            cmd.arg(&f);
        }
        return cmd.spawn().map(|_| parts[0].clone()).map_err(|e| format!("Could not start {}: {e}", parts[0]));
    }
    if let Some(code) = which("code") {
        // code is a .cmd script: run it through cmd without a window
        let mut cmd = Command::new("cmd");
        cmd.arg("/C").arg(&code).arg("--goto").arg(format!("{f}:{line}"));
        no_window(&mut cmd);
        if cmd.spawn().is_ok() {
            return Ok("VS Code".into());
        }
    }
    let npp = PathBuf::from(std::env::var("ProgramFiles").unwrap_or_else(|_| "C:\\Program Files".into())).join("Notepad++\\notepad++.exe");
    if npp.exists() && Command::new(&npp).arg(format!("-n{line}")).arg(&f).spawn().is_ok() {
        return Ok("Notepad++".into());
    }
    Command::new("notepad.exe").arg(&f).spawn().map(|_| "Notepad".into()).map_err(|e| format!("Could not start Notepad: {e}"))
}
