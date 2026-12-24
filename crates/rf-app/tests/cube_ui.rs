//! The columns of the cube editor (`ui/cube.js`): tested with node, where there is one.

use std::process::Command;

#[test]
fn the_cube_is_laid_out_in_columns_and_only_what_shows_is_drawn() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/cube.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the cube columns are not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
