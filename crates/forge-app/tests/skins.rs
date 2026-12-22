//! The skins (`ui/skins`): each gives the UI all that it asks of one, and the layout has no look of its own. Tested
//! with node, where there is one.

use std::process::Command;

#[test]
fn every_skin_gives_what_the_ui_asks_for() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/skins.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the skins are not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
