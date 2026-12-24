//! What the animations do and when (`ui/motion.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn animations_know_what_moves_and_when_there_are_none() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/motion.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the animations are not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
