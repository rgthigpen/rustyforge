//! Sideboarding between the games of a match, as the window (`ui/side.js`) lays it out: tested with node, where there is one.

use std::process::Command;

#[test]
fn the_sideboard_is_laid_out_and_counted() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/side.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the sideboard is not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
