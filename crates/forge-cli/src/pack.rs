//! The folder that ships with the app: Forge's `res` folder with only what RustyForge reads, and its card scripts in
//! two packs instead of 35,000 small files.

use std::fs;
use std::io;
use std::path::Path;
use std::process::ExitCode;

use forge_cards::db::pack;

/// Folders the app reads from `res`, copied as they are (the card scripts are packed): editions and formats
/// (`forge-app`'s printings, pictures and formats), Forge's decks (`decks.rs`).
const FOLDERS: [&str; 7] = [
    "editions",
    "formats",
    "geneticaidecks",
    "quest/precons",
    "quest/commanderprecons",
    // booster draft and sealed (`forge-app`'s `limited`): the cubes, the drafts that name them, and the rankings of the AI drafters
    "cube",
    "draft",
];

/// Files of `blockdata` that are read: the blocks, the print sheets, and the special packs (`limited`).
const BLOCKDATA: [&str; 4] = ["blocks.txt", "printsheets.txt", "boosters-special.txt", "starters.txt"];

/// Files of `lists` that are read: the type lists (`forge-cards`) and those of the Commander brackets (`deckgen.rs`).
const LISTS: [&str; 6] = [
    "TypeLists.txt",
    "commander-bracket-combos.txt",
    "gamechangers.txt",
    "mass-land-denial.txt",
    "extra-turns.txt",
    "chained-extra-turns.txt",
];

/// Writes the folder to ship into `out`, which must be empty or not there yet. The same `res` gives the same bytes.
pub fn run(res: &Path, out: &Path) -> io::Result<ExitCode> {
    if out.read_dir().is_ok_and(|mut d| d.next().is_some()) {
        eprintln!("{} is not empty", out.display());
        return Ok(ExitCode::from(2));
    }
    fs::create_dir_all(out)?;
    for folder in crate::FOLDERS {
        let text = pack(res, folder)?;
        fs::write(out.join(format!("{folder}.pack")), &text)?;
        println!("{folder}.pack: {} MB", text.len() >> 20);
    }
    for folder in FOLDERS {
        copy(&res.join(folder), &out.join(folder))?;
    }
    fs::create_dir_all(out.join("blockdata"))?;
    for file in BLOCKDATA {
        fs::copy(res.join("blockdata").join(file), out.join("blockdata").join(file))?;
    }
    fs::create_dir_all(out.join("lists"))?;
    for file in LISTS {
        fs::copy(res.join("lists").join(file), out.join("lists").join(file))?;
    }
    Ok(ExitCode::SUCCESS)
}

/// Copies a folder with everything in it, except files whose names start with a dot.
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &to.join(&name))?;
        } else {
            fs::copy(entry.path(), to.join(&name))?;
        }
    }
    Ok(())
}
