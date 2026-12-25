//! What a Commander draft's screens word and place (`ui/lead.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_commander_draft_screens_say_what_they_should() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/lead.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the Commander draft words are not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
