//! The numbers of the deck stats plate (`ui/stats.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_plate_adds_up_the_curve_the_colours_and_the_hand() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/stats.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the deck stats are not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
