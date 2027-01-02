//! How a public decklist is laid out, and what the window makes of Claude's seats (`ui/lists.js`): tested with node,
//! where there is one.

use std::process::Command;

#[test]
fn decklists_are_laid_out_as_they_should() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/lists.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the decklists are not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
