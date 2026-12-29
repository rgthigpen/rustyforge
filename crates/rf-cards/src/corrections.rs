//! Scripts of Forge's that leave out or get wrong something that their card says. Forge plays such a card as its script
//! has it; here the script is put right as it is loaded. `rf check` names those that Forge has changed since, so that
//! they can go from this list.

use std::borrow::Cow;
use std::path::Path;

/// The file without its ending, what is wrong in it, and what it should be, wherever it is found there.
const CORRECTIONS: &[(&str, &str, &str)] = &[
    ("commander_mustard", "DB$ LoseLife | Defined$ TriggeredDefendingPlayer | LifeAmount$ 1", {
        "DB$ DealDamage | Defined$ TriggeredDefendingPlayer | NumDmg$ 1"
    }),
    ("dungeoneers_pack", "Cost$ 2 T Sac<1/CARDNAME> |", "Cost$ 2 T Sac<1/CARDNAME> | SorcerySpeed$ True |"),
    ("endemic_plague", "ValidCards$ Creature.sharesCreatureTypeWith Sacrificed |", {
        "ValidCards$ Creature.sharesCreatureTypeWith Sacrificed | NoRegen$ True |"
    }),
    ("gitrog_horror_of_zhava", "Cost$ B G Sac<", "Cost$ B G T Sac<"),
    // two abilities of the same name, of which the second one replaced the first
    (
        "karlach_raging_tiefling",
        "RememberFound$ True | SubAbility$ DBEffect",
        "RememberFound$ True | SubAbility$ DBFree",
    ),
    ("karlach_raging_tiefling", "SVar:DBEffect:DB$ Effect | StaticAbilities$ MayPlay", {
        "SVar:DBFree:DB$ Effect | StaticAbilities$ MayPlay"
    }),
    ("karlach_raging_tiefling", "+nonLand | MayPlayWithoutManaCost$ True", {
        "+nonLand | MayPlay$ True | MayPlayWithoutManaCost$ True"
    }),
    ("letter_of_acceptance", "Cost$ 2 Sac<", "Cost$ 2 T Sac<"),
    ("mindwhip_sliver", "Cost$ 2 Sac<1/CARDNAME> |", "Cost$ 2 Sac<1/CARDNAME> | SorcerySpeed$ True |"),
    ("myr_incubator", "Cost$ 6 Sac<", "Cost$ 6 T Sac<"),
    ("norns_choirmaster", "ValidCard$ Card.IsCommander+YouOwn", "ValidCard$ Card.IsCommander+YouCtrl"),
    // `TargetOnlyEffect` gives no abilities
    ("norritt", "AB$ TargetOnly |", "AB$ Animate |"),
    ("resourceful_collector", "Cost$ 2 T Sac<1/CARDNAME/this creature>", "Cost$ 2 Exile<1/CARDNAME/this artifact>"),
    ("tazri_stalwart_survivor", "Cost$ W U B R G T |", "Cost$ W U B R G |"),
    ("the_alright_henge", "| SpellDescription$ Add {G}{G}.", {
        "| SubAbility$ DBGainLife | SpellDescription$ Add {G}{G}. You gain 2 life.\nSVar:DBGainLife:DB$ GainLife | LifeAmount$ 2"
    }),
    ("viconia_nightsingers_disciple", "AddKeyword$ Haste | AddKeyword$ Prismatic", "AddKeyword$ Haste & Prismatic"),
    ("word_of_blasting", "SP$ Destroy | ValidTgts$ Wall |", "SP$ Destroy | ValidTgts$ Wall | NoRegen$ True |"),
    // a token
    ("b_2_2_a_alien_angel_firststrike_vigilance", "ManaCost:no cost", "ManaCost:no cost\nColors:black"),
];

/// The script of this file as it should be.
pub(crate) fn correct<'a>(file: &Path, text: Cow<'a, str>) -> Cow<'a, str> {
    let name = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
    let own = CORRECTIONS.iter().filter(|(file, ..)| *file == name);
    own.fold(text, |text, (_, wrong, right)| Cow::Owned(text.replace(wrong, right)))
}

/// The files that no longer have something that is corrected here. `text` gives the script of a file.
pub(crate) fn outdated(text: impl Fn(&str) -> Option<String>) -> Vec<&'static str> {
    let fits = |(file, wrong, _): &&(&str, &str, &str)| !text(file).is_some_and(|t| t.contains(wrong));
    CORRECTIONS.iter().filter(fits).map(|(file, ..)| *file).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_only_the_named_script_right() {
        let wrong = "A:AB$ Mana | Cost$ 2 Sac<1/CARDNAME>";
        let fixed = |file: &str| correct(Path::new(file), Cow::Borrowed(wrong)).into_owned();
        assert_eq!(fixed("cardsfolder/l/letter_of_acceptance.txt"), "A:AB$ Mana | Cost$ 2 T Sac<1/CARDNAME>");
        assert_eq!(fixed("cardsfolder/l/llanowar_elves.txt"), wrong);
    }

    #[test]
    fn names_what_is_right_already() {
        let still_wrong = |file: &str| {
            let own = CORRECTIONS.iter().filter(|(f, ..)| *f == file).map(|(_, wrong, _)| *wrong);
            (file != "gitrog_horror_of_zhava").then(|| own.collect::<Vec<_>>().join("\n"))
        };
        assert_eq!(outdated(still_wrong), ["gitrog_horror_of_zhava"]);
    }
}
