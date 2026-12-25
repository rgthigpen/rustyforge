//! The logic of the deck builder's Upgrade view (`ui/upgrade.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_upgrade_view_lists_groups_and_swaps() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/upgrade.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the upgrade view is not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
