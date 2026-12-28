//! What the app keeps of a table that it joined, so that it can go back after it was closed or crashed: the code, the
//! secret token that the host gave, the name of the table, the kind of game and the turn. The file is there only while
//! the game lasts. The token is never shown, logged or printed.

use std::path::Path;

use serde::{Deserialize, Serialize};

#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    /// The table's code, or the whole address of a server's table.
    pub code: String,
    pub token: String,
    /// On a server's table that this person opened: the owner's secret. As secret as the token.
    pub owner: String,
    /// The name of the host's player.
    pub table: String,
    /// `duel`, `commander`, ...
    pub kind: String,
    pub turn: u32,
}

impl std::fmt::Debug for Saved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Saved").field("table", &self.table).field("kind", &self.kind).field("turn", &self.turn).finish()
    }
}

impl Saved {
    /// Whether a join that failed in these words (`client::dial`) means that the table is gone for good. A server that
    /// is stopped does not answer, in other words than these; one that runs has all its tables back before it answers.
    pub fn lost_by(words: &str) -> bool {
        words == "No table has that code" || words == "That table is gone"
    }

    /// What the page may know: never the code or the token.
    pub fn shown(&self) -> serde_json::Value {
        serde_json::json!({ "table": self.table, "kind": self.kind, "turn": self.turn })
    }
}

/// Writes the file in one piece, readable by this user only.
pub fn save(path: &Path, saved: &Saved) -> Result<(), String> {
    let text = serde_json::to_string(saved).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp");
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// The file, if it is there and whole.
pub fn load(path: &Path) -> Option<Saved> {
    let saved: Saved = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    (!saved.code.is_empty() && !(saved.token.is_empty() && saved.owner.is_empty())).then_some(saved)
}

/// The person left, was removed, or the match is over.
pub fn forget(path: &Path) {
    let _ = std::fs::remove_file(path);
}
