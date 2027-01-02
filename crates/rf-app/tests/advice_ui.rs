//! The logic of the deck builder's advice window (`ui/advice.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn advice_is_asked_once_and_changes_the_deck() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/advice.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the advice window is not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
