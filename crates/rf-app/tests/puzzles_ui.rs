//! What the page does with puzzles (`ui/puzzles.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_page_shows_puzzles() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/puzzles.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the puzzles page is not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
