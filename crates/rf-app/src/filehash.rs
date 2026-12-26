//! A fingerprint of files: their paths and what is in them. `build.rs` makes the one of the program's own source with
//! this very file, and `stamp.rs` the one of the cards.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

#[derive(Default)]
pub struct Hash(Sha256);

impl Hash {
    /// Takes in a file under a name of its own. Carriage returns are left out: git may write them into a checkout on
    /// Windows, and the same source must give the same fingerprint everywhere.
    pub fn add(&mut self, name: &str, bytes: &[u8]) {
        let bytes: Vec<u8> = bytes.iter().copied().filter(|b| *b != b'\r').collect();
        for part in [name.as_bytes(), &bytes] {
            self.0.update((part.len() as u64).to_le_bytes());
            self.0.update(part);
        }
    }

    /// Takes in what is at `path` under `root`: a file, or a folder with everything in it. Names that start with a dot
    /// are left out.
    pub fn add_path(&mut self, root: &Path, path: &str) -> io::Result<()> {
        let mut files = Vec::new();
        collect(&root.join(path), path.to_owned(), &mut files)?;
        files.sort();
        for (name, file) in files {
            self.add(&name, &fs::read(file)?);
        }
        Ok(())
    }

    /// The first 64 bits, in hexadecimal: enough to tell two builds apart.
    pub fn text(self) -> String {
        self.0.finalize().iter().take(8).map(|b| format!("{b:02x}")).collect()
    }
}

/// The files at `at`, each with its name: the path with `/`, on every system.
fn collect(at: &Path, name: String, out: &mut Vec<(String, PathBuf)>) -> io::Result<()> {
    if !at.is_dir() {
        out.push((name, at.to_owned()));
        return Ok(());
    }
    for entry in fs::read_dir(at)? {
        let entry = entry?;
        let own = entry.file_name().to_string_lossy().into_owned();
        if !own.starts_with('.') {
            collect(&entry.path(), format!("{name}/{own}"), out)?;
        }
    }
    Ok(())
}
