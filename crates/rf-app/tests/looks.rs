//! Which look each kind of question gets (`ui/looks.js`), and the order sent for each ordering question: tested with node, where there is one.

use std::process::Command;

#[test]
fn each_kind_of_question_has_its_look() {
    let dir = env!("CARGO_MANIFEST_DIR");
    let Ok(out) = Command::new("node").arg("ui/looks.test.js").current_dir(dir).output() else {
        eprintln!("no node here: the looks are not tested");
        return;
    };
    assert!(out.status.success(), "{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
}
