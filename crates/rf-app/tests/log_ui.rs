//! How the log is put in groups (`ui/log.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_log_is_put_in_groups() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/log.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the log is not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
