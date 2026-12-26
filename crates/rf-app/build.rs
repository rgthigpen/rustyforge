//! Makes the fingerprint of the source that is being built (`RF_STAMP`, read by `src/stamp.rs`), so that two people who
//! play each other can tell whether their programs were built from the same code.

#[path = "src/filehash.rs"]
mod filehash;

use std::path::Path;

/// Everything of the workspace that goes into the app. Tests, tools and texts are not in it.
const SOURCE: [&str; 17] = [
    "Cargo.lock",
    "Cargo.toml",
    "crates/rf-ai/Cargo.toml",
    "crates/rf-ai/src",
    "crates/rf-app/Cargo.toml",
    "crates/rf-app/FORGE_COMMIT",
    "crates/rf-app/build.rs",
    "crates/rf-app/src",
    "crates/rf-app/tauri.conf.json",
    "crates/rf-app/tauri.ship.json",
    "crates/rf-app/ui",
    "crates/rf-cards/Cargo.toml",
    "crates/rf-cards/src",
    "crates/rf-engine/Cargo.toml",
    "crates/rf-engine/src",
    "crates/rf-net/Cargo.toml",
    "crates/rf-net/src",
];

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut hash = filehash::Hash::default();
    for path in SOURCE {
        println!("cargo::rerun-if-changed={}", root.join(path).display());
        hash.add_path(&root, path).unwrap_or_else(|e| panic!("{path}: {e}"));
    }
    println!("cargo::rustc-env=RF_STAMP={}", hash.text());
    #[cfg(feature = "window")]
    tauri_build::build();
}
