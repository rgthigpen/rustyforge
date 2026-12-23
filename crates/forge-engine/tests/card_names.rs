//! The texts that reach the window say the card's name where a script has CARDNAME (Java:
//! `SpellAbility.toUnsuppressedString`). The window's side is tested in forge-app (`trial/tests.rs`).

use forge_engine::describe::own_words;

#[test]
fn own_words_replaces_the_placeholders() {
    let text = "CARDNAME deals 2 damage to you. NICKNAME is cursed. ORIGINALHOST too.";
    assert_eq!(
        own_words(text, "Ajani, the Great"),
        "Ajani, the Great deals 2 damage to you. Ajani is cursed. Ajani, the Great too."
    );
}
