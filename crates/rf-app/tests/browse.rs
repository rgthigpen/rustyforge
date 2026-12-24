//! The rows and pages of the results grid (`ui/browse.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_grid_asks_for_the_pages_that_show() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/browse.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the results grid is not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
