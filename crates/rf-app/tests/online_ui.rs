//! What the online screens decide (`ui/online.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_online_screens_decide_as_they_should() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/online.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the online screens are not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
