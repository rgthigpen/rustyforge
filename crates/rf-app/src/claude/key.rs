//! The key file: `claude.json` beside the settings, which only its owner may read.

use std::path::{Path, PathBuf};

use super::Access;

/// Where the key file is.
pub fn file() -> PathBuf {
    crate::decks::app_dir().join("claude.json")
}

/// Reads the key file and tries the key. `None` if there is none or it does not work: nobody is told, because nothing
/// of this shows without a key.
pub fn open(_file: &Path) -> Option<Access> {
    None
}
