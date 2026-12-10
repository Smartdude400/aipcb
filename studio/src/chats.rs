//! Saved Copilot conversations, per board: <config dir>/chats/<board>/<id>.json (next to config.json, so they never
//! end up in the repository). Saved after every AI answer; the History window lists, reopens and deletes them.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedItem {
    User { text: String, refs: Vec<String> },
    Assistant { text: String },
    Tool { title: String, detail: String, output: String, ok: bool, by_user: bool },
    Note { text: String, rgba: [u8; 4] },
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct SavedChat {
    pub id: String,
    pub board: String,
    /// The first thing the user asked.
    pub title: String,
    /// Seconds since 1970.
    pub updated: u64,
    /// "claude-code" or an endpoint id.
    pub backend: String,
    /// Claude Code session id (claude --resume).
    pub session: Option<String>,
    /// OpenAI-compatible message history.
    pub history: Vec<Value>,
    pub items: Vec<SavedItem>,
}

fn base() -> PathBuf {
    crate::providers::config_path().parent().map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("chats")
}

pub fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn new_id() -> String {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0).to_string()
}

pub fn save(chat: &SavedChat) -> Result<(), String> {
    save_in(&base(), chat)
}

pub fn list(board: &str) -> Vec<SavedChat> {
    list_in(&base(), board)
}

pub fn delete(board: &str, id: &str) {
    let _ = std::fs::remove_file(base().join(board).join(format!("{id}.json")));
}

/// Keep a board's chats when the project is renamed.
pub fn rename_board(from: &str, to: &str) {
    rename_in(&base(), from, to)
}

fn save_in(base: &std::path::Path, chat: &SavedChat) -> Result<(), String> {
    let d = base.join(&chat.board);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let tmp = d.join(format!("{}.json.tmp", chat.id));
    std::fs::write(&tmp, serde_json::to_vec_pretty(chat).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, d.join(format!("{}.json", chat.id))).map_err(|e| e.to_string())
}

/// This board's chats, newest first.
fn list_in(base: &std::path::Path, board: &str) -> Vec<SavedChat> {
    let mut v: Vec<SavedChat> = std::fs::read_dir(base.join(board))
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
                .filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.updated.cmp(&a.updated));
    v
}

fn rename_in(base: &std::path::Path, from: &str, to: &str) {
    let (a, b) = (base.join(from), base.join(to));
    if a.exists() && !b.exists() {
        let _ = std::fs::rename(a, b);
        for mut c in list_in(base, to) {
            c.board = to.to_string();
            let _ = save_in(base, &c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn save_list_delete() {
        let base = std::env::temp_dir().join(format!("aipcb_chats_{}", std::process::id()));
        let c = SavedChat { id: "1".into(), board: "b".into(), title: "hi".into(), updated: 5, items: vec![SavedItem::User { text: "hi".into(), refs: vec![] }], ..Default::default() };
        save_in(&base, &c).unwrap();
        let mut c2 = c.clone();
        c2.id = "2".into();
        c2.updated = 9;
        save_in(&base, &c2).unwrap();
        let l = list_in(&base, "b");
        assert_eq!(l.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["2", "1"]);
        rename_in(&base, "b", "c");
        assert_eq!(list_in(&base, "c").len(), 2);
        assert_eq!(list_in(&base, "c")[0].board, "c");
        let _ = std::fs::remove_file(base.join("c").join("2.json"));
        assert_eq!(list_in(&base, "c").len(), 1);
        let _ = std::fs::remove_dir_all(&base);
    }
}
