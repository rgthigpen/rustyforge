//! What the main menu says about versions (`ui/update.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_menu_says_a_version_is_ready_only_when_one_is() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/update.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the update line is not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
