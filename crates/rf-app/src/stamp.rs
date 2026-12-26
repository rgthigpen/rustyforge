//! What two programs compare before they play each other: the version, the fingerprint of the source they were built
//! from (`build.rs`) and the fingerprint of the cards they read.
//!
//! It tells honest differences apart: a build of one's own, a card script that was changed. It is no proof: whoever
//! changes the program can change what it says about itself.

use std::cmp::Ordering;
use std::io;
use std::path::Path;

use rf_cards::db::{BLOCKDATA, LISTS, pack};

use crate::filehash::Hash;
use crate::online::proto::PROTOCOL;

/// The fingerprint of the source this program was built from.
pub const CODE: &str = env!("RF_STAMP");

/// The scripts of cards and tokens, which are the same in a pack and in a folder.
const SCRIPTS: [&str; 2] = ["cardsfolder", "tokenscripts"];
/// What else decides which cards there are, where they may be played and what is in a booster.
const FOLDERS: [&str; 4] = ["cube", "draft", "editions", "formats"];

/// The fingerprint of the cards in `res`: the same for the folder that ships with the app and for Forge's own.
pub fn cards(res: &Path) -> io::Result<String> {
    let mut hash = Hash::default();
    for name in SCRIPTS {
        let text = match std::fs::read(res.join(format!("{name}.pack"))) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => pack(res, name)?.into_bytes(),
            read => read?,
        };
        hash.add(name, &text);
    }
    for name in FOLDERS {
        hash.add_path(res, name)?;
    }
    for (folder, files) in [("blockdata", &BLOCKDATA[..]), ("lists", &LISTS[..])] {
        for file in files {
            hash.add_path(res, &format!("{folder}/{file}"))?;
        }
    }
    Ok(hash.text())
}

/// What host and joiner compare: `0.1.9+7`, the version of the program and of the messages, then the fingerprints of
/// the code and of the cards.
pub fn version(res: &Path) -> String {
    let cards = cards(res).unwrap_or_else(|_| "unread".into());
    format!("{}+{PROTOCOL} {CODE} {cards}", env!("CARGO_PKG_VERSION"))
}

/// Why these two do not play each other, in the few words that the screen shows.
pub fn difference(host: &str, you: &str) -> &'static str {
    let numbers = |v: &str| -> Vec<u64> {
        let v = v.split(' ').next().unwrap_or_default();
        v.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect()
    };
    let code = |v: &str| v.split(' ').nth(1).unwrap_or_default().to_owned();
    match numbers(host).cmp(&numbers(you)) {
        Ordering::Greater => "The host plays a newer version",
        Ordering::Less => "You play a newer version",
        Ordering::Equal if code(host) != code(you) => "The host has a different build",
        Ordering::Equal => "The host has different cards",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_thing_that_differs_is_named() {
        let you = "0.1.9+7 aa bb";
        assert_eq!(difference("0.1.10+7 cc dd", you), "The host plays a newer version");
        assert_eq!(difference("0.1.9+6 99 dd", you), "You play a newer version", "digits of a stamp are no version");
        assert_eq!(difference("0.1.9+7 99 dd", you), "The host has a different build");
        assert_eq!(difference("0.1.9+7 aa dd", you), "The host has different cards");
        assert_eq!(difference("0.1.9+7", you), "The host has a different build", "a host that says nothing of it");
    }

    #[test]
    fn the_cards_have_one_fingerprint_packed_or_not_and_another_when_one_changes() {
        let res = std::env::temp_dir().join(format!("rf-stamp-{}", std::process::id()));
        let write = |name: String, text: &str| {
            let path = res.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write("cardsfolder/b/bear.txt".into(), "Name:Bear\nPT:2/2\n");
        write("tokenscripts/wolf.txt".into(), "Name:Wolf\nPT:2/2\n");
        for f in FOLDERS {
            write(format!("{f}/one.txt"), "one\n");
        }
        BLOCKDATA.iter().for_each(|f| write(format!("blockdata/{f}"), "x\n"));
        LISTS.iter().for_each(|f| write(format!("lists/{f}"), "x\n"));
        let before = cards(&res).unwrap();
        assert_eq!(before.len(), 16);

        for name in SCRIPTS {
            let text = pack(&res, name).unwrap();
            std::fs::write(res.join(format!("{name}.pack")), text).unwrap();
            std::fs::remove_dir_all(res.join(name)).unwrap();
        }
        assert_eq!(cards(&res).unwrap(), before, "packed as the app ships it");
        write("editions/one.txt".into(), "one\r\n");
        assert_eq!(cards(&res).unwrap(), before, "line endings of Windows");

        let changed = std::fs::read_to_string(res.join("cardsfolder.pack")).unwrap().replace("2/2", "9/9");
        write("cardsfolder.pack".into(), &changed);
        assert_ne!(cards(&res).unwrap(), before, "a bear that is a 9/9");
        std::fs::remove_dir_all(&res).unwrap();
    }
}
