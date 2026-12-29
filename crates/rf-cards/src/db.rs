//! Loads every script in a folder.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::{fs, io, thread};

use crate::compile::{Card, compile};
use crate::corrections;
use crate::editions::{self, Edition, Printed};
use crate::script::{Diagnostic, RawCard, RawFace};
use crate::types::TypeLists;

/// A loaded script with everything that was wrong with it.
#[derive(Clone, Debug)]
pub struct Entry {
    /// Relative to the folder that was loaded.
    pub path: PathBuf,
    pub raw: RawCard,
    pub card: Card,
    pub problems: Vec<Diagnostic>,
    pub printed: Printed,
}

#[derive(Clone, Debug, Default)]
pub struct CardDb {
    /// Sorted by path.
    pub entries: Vec<Entry>,
    pub types: TypeLists,
    by_name: HashMap<String, usize>,
}

/// What Forge knows about the editions. Java: `CardEdition`.
fn editions(res: &Path) -> io::Result<Vec<Edition>> {
    let mut paths = Vec::new();
    collect(&res.join("editions"), &mut paths)?;
    paths.sort();
    parallel(&paths, |path| fs::read_to_string(path).map(|text| Edition::parse(&text))).into_iter().collect()
}

/// Where a script's text is.
enum Text<'a> {
    File(PathBuf),
    Packed(&'a str),
}

/// Starts the line with the path of each script in a pack; scripts never contain it.
const HEADER: char = '\u{1}';

/// The scripts of a pack (see [`pack`]): their paths, relative to the folder, and their text.
fn unpack(pack: &str) -> io::Result<Vec<(PathBuf, Text<'_>)>> {
    let bad = || io::Error::new(io::ErrorKind::InvalidData, "not a pack of scripts");
    let rest = pack.strip_prefix(HEADER).ok_or_else(bad)?;
    rest.split(HEADER)
        .map(|piece| {
            let (path, text) = piece.split_once('\n').ok_or_else(bad)?;
            Ok((PathBuf::from(path), Text::Packed(text)))
        })
        .collect()
}

/// Files of `blockdata` that are read: the blocks, the print sheets, and the special packs (`limited`).
pub const BLOCKDATA: [&str; 4] = ["blocks.txt", "printsheets.txt", "boosters-special.txt", "starters.txt"];

/// Files of `lists` that are read: the type lists (`rf-cards`) and those of the Commander brackets (`deckgen.rs`).
pub const LISTS: [&str; 6] = [
    "TypeLists.txt",
    "commander-bracket-combos.txt",
    "gamechangers.txt",
    "mass-land-denial.txt",
    "extra-turns.txt",
    "chained-extra-turns.txt",
];

/// The scripts of `folder` in one text, for the file `<folder>.pack` that [`CardDb::load`] reads in place of the folder:
/// for each script, in the order they load, a line of [`HEADER`] and its path (with `/`), then its text as it is.
pub fn pack(res: &Path, folder: &str) -> io::Result<String> {
    let root = res.join(folder);
    let mut paths = Vec::new();
    collect(&root, &mut paths)?;
    paths.sort();
    let mut out = String::new();
    for path in paths {
        let text = fs::read_to_string(&path)?;
        let rel = path.strip_prefix(&root).unwrap_or(&path);
        let rel = rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
        if text.contains(HEADER) || rel.contains(['\n', HEADER]) {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{rel} has a control character")));
        }
        out.push(HEADER);
        out.push_str(&rel);
        out.push('\n');
        out.push_str(&text);
    }
    Ok(out)
}

/// The files whose correction ([`corrections`]) no longer fits what Forge has.
pub fn outdated_corrections(res: &Path) -> io::Result<Vec<&'static str>> {
    let mut paths = Vec::new();
    for folder in ["cardsfolder", "tokenscripts"] {
        collect(&res.join(folder), &mut paths)?;
    }
    let text = |file: &str| {
        let path = paths.iter().find(|p| p.file_stem().is_some_and(|s| s == file))?;
        fs::read_to_string(path).ok()
    };
    Ok(corrections::outdated(text))
}

impl CardDb {
    /// Loads `folder` (`cardsfolder` or `tokenscripts`) using the type lists in `res`. If there is a `<folder>.pack`
    /// ([`pack`]), the scripts are read from it instead.
    pub fn load(res: &Path, folder: &str) -> io::Result<Self> {
        Self::read(res, folder, true)
    }

    /// The same with the mistakes that Forge's scripts have, which [`corrections`] puts right: to compare with Forge.
    pub fn load_as_written(res: &Path, folder: &str) -> io::Result<Self> {
        Self::read(res, folder, false)
    }

    fn read(res: &Path, folder: &str, correct: bool) -> io::Result<Self> {
        let editions = editions(res)?;
        let mut types = fs::read_to_string(res.join("lists/TypeLists.txt"))? + "\n";
        editions.iter().for_each(|e| types.push_str(&e.types));
        let types = TypeLists::parse(&types);
        let root = res.join(folder);
        let packed = match fs::read_to_string(res.join(format!("{folder}.pack"))) {
            Ok(text) => Some(text),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        let mut scripts = match &packed {
            Some(pack) => unpack(pack)?,
            None => {
                let mut paths = Vec::new();
                collect(&root, &mut paths)?;
                let rel = |p: &Path| p.strip_prefix(&root).unwrap_or(p).to_owned();
                paths.into_iter().map(|p| (rel(&p), Text::File(p))).collect()
            }
        };
        scripts.sort_by(|a, b| a.0.cmp(&b.0));

        let raws = parallel(&scripts, |(path, text)| {
            let text = match text {
                Text::File(path) => Cow::Owned(fs::read_to_string(path)?),
                Text::Packed(text) => Cow::Borrowed(*text),
            };
            let text = if correct { corrections::correct(path, text) } else { text };
            Ok::<_, io::Error>(RawCard::parse(&text))
        });
        let raws = raws.into_iter().collect::<io::Result<Vec<_>>>()?;

        let mut fronts: HashMap<&str, &RawFace> = HashMap::new();
        for face in raws.iter().filter_map(|(raw, _)| raw.raw_face(0)) {
            fronts.entry(&face.name).or_insert(face);
        }
        let compiled = parallel(&raws, |(raw, _)| compile(raw, &types, |name| fronts.get(name).map(|f| (*f).clone())));

        let mut entries = Vec::new();
        for (((path, _), (raw, mut problems)), (card, more)) in scripts.into_iter().zip(raws).zip(compiled) {
            problems.extend(more);
            entries.push(Entry { path, raw, card, problems, printed: Printed::default() });
        }
        let mut db = Self::of(entries, types);
        for (name, printed) in editions::printed(editions) {
            // editions can list a card by one of its faces
            if let Some(i) = db.by_name.get(&name) {
                let entry = &mut db.entries[*i];
                if entry.printed.first.is_none() || entry.card.name().to_lowercase() == name {
                    entry.printed = printed;
                }
            }
        }
        Ok(db)
    }

    /// These and no others.
    pub fn of(entries: Vec<Entry>, types: TypeLists) -> Self {
        let mut db = Self { entries, types, ..Self::default() };
        // a card's own name counts before a face that another card happens to share
        for (i, e) in db.entries.iter().enumerate() {
            db.by_name.entry(e.card.name().to_lowercase()).or_insert(i);
        }
        for (i, e) in db.entries.iter().enumerate() {
            for (_, face) in &e.card.faces {
                db.by_name.entry(face.name.to_lowercase()).or_insert(i);
            }
        }
        db
    }

    /// Finds a card by full name or by the name of any face, ignoring case.
    pub fn get(&self, name: &str) -> Option<&Entry> {
        self.by_name.get(&name.to_lowercase()).map(|i| &self.entries[*i])
    }
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            collect(&path, out)?;
        } else if path.extension().is_some_and(|e| e == "txt") {
            out.push(path);
        }
    }
    Ok(())
}

/// Maps over `items` on every core, keeping their order.
fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = thread::available_parallelism().map_or(1, Into::into);
    let size = items.len().div_ceil(threads).max(1);
    thread::scope(|scope| {
        let f = &f;
        let jobs: Vec<_> =
            items.chunks(size).map(|c| scope.spawn(move || c.iter().map(f).collect::<Vec<_>>())).collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap_or_else(|e| std::panic::resume_unwind(e))).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_loads_as_its_folder_does() {
        let res = std::env::temp_dir().join(format!("rf-cards-pack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&res);
        for dir in ["editions", "lists", "cards/a", "cards/b", "tokens"] {
            fs::create_dir_all(res.join(dir)).expect("folder");
        }
        fs::write(res.join("lists/TypeLists.txt"), "").expect("file");
        let bear = "Name:Bear\nManaCost:1 G\nTypes:Creature Bear\nPT:2/2\nOracle:A bear.\n";
        let files = [
            ("a/Bear.txt", bear),
            // no line break at the end, and Windows line breaks
            ("a/Elf.txt", "Name:Elf\r\nManaCost:G\r\nTypes:Creature Elf\r\nPT:1/1\r\nOracle:An elf."),
            (
                "b/Two Faces.txt",
                "Name:Front\nManaCost:R\nTypes:Creature Imp\nPT:1/1\nALTERNATE\nName:Back\nTypes:Creature Imp\nPT:2/2\n",
            ),
            ("Top.txt", "Name:Top\nTypes:Land\n"),
            ("b/notes.md", "not a script"),
        ];
        for (name, text) in files {
            fs::write(res.join("cards").join(name), text).expect("file");
        }
        fs::write(res.join("tokens/g_1_1_wolf.txt"), "Name:Wolf Token\nTypes:Creature Wolf\nPT:1/1\n").expect("file");
        // the loader reads cardsfolder, so make that the folder
        fs::rename(res.join("cards"), res.join("cardsfolder")).expect("rename");
        fs::rename(res.join("tokens"), res.join("tokenscripts")).expect("rename");

        let from_folders: Vec<CardDb> =
            ["cardsfolder", "tokenscripts"].iter().map(|f| CardDb::load(&res, f).expect("load")).collect();
        for folder in ["cardsfolder", "tokenscripts"] {
            fs::write(res.join(format!("{folder}.pack")), pack(&res, folder).expect("pack")).expect("file");
        }
        let packed = fs::read_to_string(res.join("cardsfolder.pack")).expect("pack");
        assert!(packed.starts_with("\u{1}Top.txt\n") || packed.starts_with("\u{1}a/Bear.txt\n"));
        fs::remove_dir_all(res.join("cardsfolder")).expect("remove");
        fs::remove_dir_all(res.join("tokenscripts")).expect("remove");
        for (folder, before) in ["cardsfolder", "tokenscripts"].iter().zip(&from_folders) {
            let after = CardDb::load(&res, folder).expect("load packed");
            assert_eq!(format!("{:?}", before.entries), format!("{:?}", after.entries), "{folder}");
            assert_eq!(format!("{:?}", before.types), format!("{:?}", after.types));
        }
        assert_eq!(from_folders[0].entries.len(), 4);
        assert_eq!(from_folders[1].entries[0].path, PathBuf::from("g_1_1_wolf.txt"));
        let _ = fs::remove_dir_all(&res);
    }
}
