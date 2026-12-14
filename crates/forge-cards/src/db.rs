//! Loads every script in a folder.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::{fs, io, thread};

use crate::compile::{Card, compile};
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

impl CardDb {
    /// Loads `folder` (`cardsfolder` or `tokenscripts`) using the type lists in `res`.
    pub fn load(res: &Path, folder: &str) -> io::Result<Self> {
        let editions = editions(res)?;
        let mut types = fs::read_to_string(res.join("lists/TypeLists.txt"))? + "\n";
        editions.iter().for_each(|e| types.push_str(&e.types));
        let types = TypeLists::parse(&types);
        let root = res.join(folder);
        let mut paths = Vec::new();
        collect(&root, &mut paths)?;
        paths.sort();

        let raws = parallel(&paths, |path| {
            let text = fs::read_to_string(path)?;
            Ok::<_, io::Error>(RawCard::parse(&text))
        });
        let raws = raws.into_iter().collect::<io::Result<Vec<_>>>()?;

        let mut fronts: HashMap<&str, &RawFace> = HashMap::new();
        for face in raws.iter().filter_map(|(raw, _)| raw.raw_face(0)) {
            fronts.entry(&face.name).or_insert(face);
        }
        let compiled = parallel(&raws, |(raw, _)| compile(raw, &types, |name| fronts.get(name).map(|f| (*f).clone())));

        let mut entries = Vec::new();
        for ((path, (raw, mut problems)), (card, more)) in paths.iter().zip(raws).zip(compiled) {
            problems.extend(more);
            let path = path.strip_prefix(&root).unwrap_or(path).to_owned();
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
