//! The Oracle text that a card looked at closely is shown with (`builder::text`).

#[path = "support/mod.rs"]
mod support;

use rf_app::builder::text;

#[test]
fn every_card_and_token_has_its_text() {
    let Some(world) = support::world() else { return eprintln!("no cards here") };
    let lib = &world.library;
    let cards = lib.cards.entries.iter().map(|e| (format!("c|{}|", e.card.name()), &e.card));
    let tokens = lib.tokens.iter().map(|(script, e)| (format!("t|{script}|"), &e.card));
    for (key, card) in cards.chain(tokens) {
        let Some((_, first)) = card.faces.first() else { continue };
        let shown = text(lib, &key).unwrap_or_default();
        for (_, face) in &card.faces {
            assert!(shown.contains(&face.oracle.replace("\\n", "\n")), "{key}: {shown}");
        }
        assert!(!shown.contains("\\n"), "{key}");
        // the printing that is asked for makes no difference, and the back comes first when the back is seen
        assert_eq!(text(lib, &format!("{key}|XYZ|[1]")).unwrap_or_default(), shown, "{key}");
        if let [_, (_, back)] = &card.faces[..]
            && !back.oracle.is_empty()
            && !first.oracle.is_empty()
        {
            let other = text(lib, &format!("{key}back")).expect("text");
            assert!(other.starts_with(&back.oracle.replace("\\n", "\n")), "{key}: {other}");
        }
    }
    // a dungeon is made as a token is, but is shown as a card
    for e in lib.tokens.values().filter(|e| e.path.to_string_lossy().contains("dungeon")) {
        assert!(text(lib, &format!("c|{}|", e.card.name())).is_some(), "{}", e.card.name());
    }
    assert_eq!(text(lib, "c|No Such Card|"), None);
    assert_eq!(text(lib, "nonsense"), None);
}
