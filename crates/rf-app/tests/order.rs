//! The order a player puts triggers in, as the window (`ui/order.js`) answers it: tested with node, where there is one.

use std::process::Command;

#[test]
fn the_window_answers_in_the_order_the_stack_is_built() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/order.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the order window is not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
