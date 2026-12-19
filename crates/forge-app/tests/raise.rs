//! Where the raised card lies (`ui/raise.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_raised_card_is_bigger_and_all_of_it_shows() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/raise.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the raised card is not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
