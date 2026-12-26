//! The copies of a card in a deck, each with its printing (`ui/copies.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn each_copy_has_its_printing() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/copies.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the copies are not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
