//! The rules of the planar deck picker (`ui/planes.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_picker_counts_planes_against_the_limits_of_the_rules() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/planes.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the planes picker is not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
