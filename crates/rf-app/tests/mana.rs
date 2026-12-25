//! The lines of the menu that asks which mana to make (`ui/mana.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_mana_menu_lists_a_line_for_each_kind() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/mana.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the mana menu is not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
