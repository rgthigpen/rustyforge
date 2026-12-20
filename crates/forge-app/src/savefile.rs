//! What the native save and open windows need to know: the name a deck file starts with, and the folder the
//! window opens in, which is the last one used.

use std::path::{Path, PathBuf};

use crate::deckio::Style;
use crate::setup::{self, Settings};

/// The extension of a deck written in a style.
pub fn extension(style: Style) -> &'static str {
    match style {
        Style::ForgeDck => "dck",
        Style::MtgoDek => "dek",
        Style::Arena | Style::Moxfield | Style::MtgoText => "txt",
        Style::Csv => "csv",
    }
}

/// The file name the save window starts with: the deck's name, cleaned for file systems, and the extension.
pub fn file_name(deck: &str, ext: &str) -> String {
    let base: String = deck.chars().filter(|c| c.is_alphanumeric() || " -_'()".contains(*c)).collect();
    let base = base.trim();
    format!("{}.{ext}", if base.is_empty() { "Deck" } else { base })
}

/// The folder a window opens in: the last one used if it is still there, else Documents, else the home folder.
pub fn start_folder(last: &str, home: &Path) -> PathBuf {
    let last = PathBuf::from(last);
    if !last.as_os_str().is_empty() && last.is_dir() {
        return last;
    }
    let docs = home.join("Documents");
    if docs.is_dir() { docs } else { home.to_owned() }
}

/// Remembers the folder of a file the player chose, in the settings file `at`.
pub fn remember(at: &Path, file: &Path) -> Result<(), String> {
    let Some(dir) = file.parent() else { return Ok(()) };
    let mut settings: Settings = setup::load(at);
    settings.folder = dir.display().to_string();
    setup::save(at, &settings)
}

/// The user's home folder: `HOME`, which Windows does not set, else its `USERPROFILE`.
pub fn home() -> PathBuf {
    std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_extensions_follow_the_style() {
        let ext: Vec<_> = [Style::ForgeDck, Style::MtgoDek, Style::MtgoText, Style::Arena, Style::Moxfield]
            .into_iter()
            .map(extension)
            .collect();
        assert_eq!(ext, ["dck", "dek", "txt", "txt", "txt"]);
        assert_eq!(file_name("Mono/Red: Burn?", "dck"), "MonoRed Burn.dck");
        assert_eq!(file_name("  ", "txt"), "Deck.txt");
    }

    #[test]
    fn the_folder_is_remembered_and_falls_back() {
        let root = std::env::temp_dir().join(format!("rf-savefile-{}", std::process::id()));
        let (home, picked) = (root.join("home"), root.join("picked"));
        std::fs::create_dir_all(home.join("Documents")).unwrap();
        std::fs::create_dir_all(&picked).unwrap();
        let cfg = root.join("settings.json");
        // the first time: Documents
        assert_eq!(start_folder("", &home), home.join("Documents"));
        remember(&cfg, &picked.join("Burn.dck")).unwrap();
        let s: Settings = setup::load(&cfg);
        assert_eq!(start_folder(&s.folder, &home), picked);
        // other settings survive
        assert_eq!(s.name, Settings::default().name);
        // a folder that is gone is forgotten
        std::fs::remove_dir_all(&picked).unwrap();
        assert_eq!(start_folder(&s.folder, &home), home.join("Documents"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
