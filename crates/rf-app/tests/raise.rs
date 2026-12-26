//! Where the raised card (`ui/raise.js`) and the cards of a hand (`ui/table.js`) lie: tested with node, where there is one.

use std::process::Command;

fn node(file: &str) {
    let Ok(out) = Command::new("node").arg(file).current_dir(env!("CARGO_MANIFEST_DIR")).output() else {
        eprintln!("no node here: {file} is not run");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}

#[test]
fn the_raised_card_is_bigger_and_all_of_it_shows() {
    node("ui/raise.test.js");
}

#[test]
fn every_card_of_a_large_hand_shows_its_name() {
    node("ui/hand.test.js");
}
