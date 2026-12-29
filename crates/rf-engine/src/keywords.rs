//! Keywords that stand for ordinary triggered and activated abilities.
//!
//! They are written as the lines Java makes of them in `CardFactoryUtil.addTriggerAbility`,
//! `addSpellAbility` and `addReplacementEffect`, and then read like the lines of a script. So a
//! keyword becomes playable as soon as everything in its lines is.

use std::sync::Arc;

use rf_cards::Keyword;
use rf_cards::ability::{AbilityKind, SVar};
use rf_cards::compile::compile;
use rf_cards::keyword::KeywordLine;
use rf_cards::script::RawCard;

use crate::lower::{Lower, Lowered};
use crate::rules::{Activated, CardRules, Effect, Tag};

const ENTERS: &str = "Mode$ ChangesZone | Destination$ Battlefield | ValidCard$ Card.Self";
const DIES: &str = "Mode$ ChangesZone | Origin$ Battlefield | Destination$ Graveyard";
const HITS_PLAYER: &str = "Mode$ DamageDone | ValidSource$ Card.Self | ValidTarget$ Player | CombatDamage$ True";
const ATTACKS: &str = "Mode$ Attacks | ValidCard$ Card.Self";
const UPKEEP: &str = "Mode$ Phase | Phase$ Upkeep | ValidPlayer$ You | TriggerZones$ Battlefield";

/// The script lines that a keyword stands for, if it is one of these.
/// When the card itself is cast.
const CAST: &str = "Mode$ SpellCast | ValidCard$ Card.Self | TriggerZones$ Stack";

fn lines(keyword: Keyword, details: &str) -> Option<String> {
    use Keyword as K;
    let field = |i: usize| details.split(':').nth(i).unwrap_or_default();
    let n = field(0);
    let trigger = |event: &str, effect: &str| format!("T:{event} | Execute$ KwEffect\nSVar:KwEffect:{effect}");
    // an Equipment that makes the creature it is attached to
    let equipped = |token: &str| {
        let token = format!("DB$ Token | TokenScript$ {token} | TokenOwner$ You | RememberTokens$ True");
        let attach = "DB$ Attach | Defined$ Remembered | SubAbility$ KwCleanup";
        let cleanup = "DB$ Cleanup | ClearRemembered$ True";
        let first = trigger(ENTERS, &format!("{token} | SubAbility$ KwAttach"));
        format!("{first}\nSVar:KwAttach:{attach}\nSVar:KwCleanup:{cleanup}")
    };
    let returns = |counter: &str| {
        let event = format!("{DIES} | ValidCard$ Card.Self+counters_EQ0_{counter} | TriggerZones$ Battlefield");
        let back = "DB$ ChangeZone | Defined$ TriggeredNewCardLKICopy | Origin$ Graveyard | Destination$ Battlefield";
        trigger(&event, &format!("{back} | WithCountersType$ {counter}"))
    };
    let with_counters = |kind: &str, rest: String| format!("K:etbCounter:{kind}:{n}\n{rest}");
    Some(match keyword {
        K::Absorb => format!(
            "R:Event$ DamageDone | ActiveZones$ Battlefield | ValidTarget$ Card.Self | PreventionEffect$ True \
             | ReplaceWith$ KwAbsorb | Description$ Absorb {n}\nSVar:KwAbsorb:DB$ ReplaceDamage | Amount$ {n}"
        ),
        K::Afflict => trigger(
            "Mode$ AttackerBlocked | ValidCard$ Card.Self | TriggerZones$ Battlefield | ValidBlocker$ Creature",
            &format!("DB$ LoseLife | Defined$ TriggeredDefendingPlayer | LifeAmount$ {n}"),
        ),
        K::Afterlife => trigger(
            &format!("{DIES} | ValidCard$ Card.Self"),
            &format!("DB$ Token | TokenAmount$ {n} | TokenScript$ wb_1_1_spirit_flying"),
        ),
        K::Annihilator => trigger(
            ATTACKS,
            &format!("DB$ Sacrifice | Defined$ TriggeredDefendingPlayer | SacValid$ Permanent | Amount$ {n}"),
        ),
        K::Decayed => format!(
            "S:Mode$ CantBlock | ValidCard$ Creature.Self\n\
             T:{ATTACKS} | Execute$ KwEffect \
             | TriggerDescription$ When a creature with decayed attacks, sacrifice it at end of combat.\n\
             SVar:KwEffect:DB$ DelayedTrigger | Mode$ Phase | Phase$ EndCombat | Execute$ KwSacrifice \
             | TriggerDescription$ At end of combat, sacrifice CARDNAME.\n\
             SVar:KwSacrifice:DB$ Sacrifice"
        ),
        K::LivingMetal => {
            "S:Mode$ Continuous | Affected$ Card.Self | AddType$ Creature | Condition$ PlayerTurn".to_owned()
        }
        K::Increment => trigger(
            "Mode$ SpellCast | ValidActivatingPlayer$ You | TriggerZones$ Battlefield | Increment$ True",
            "DB$ PutCounter | CounterType$ P1P1 | CounterNum$ 1",
        ),
        K::BattleCry => trigger(ATTACKS, "DB$ PumpAll | ValidCards$ Creature.attacking+Other | NumAtt$ 1"),
        K::Bushido => format!(
            "T:Mode$ Blocks | ValidCard$ Card.Self | Execute$ KwEffect\n\
             T:Mode$ AttackerBlocked | ValidCard$ Card.Self | Execute$ KwEffect\n\
             SVar:KwEffect:DB$ Pump | Defined$ Self | NumAtt$ {n} | NumDef$ {n}"
        ),
        K::Specialize => {
            let (flavor, rule, extra) = (field(1), field(2), details.splitn(4, ':').nth(3).unwrap_or_default());
            let flavor = if flavor.is_empty() { String::new() } else { format!("{flavor} - ") };
            let rule = if rule.is_empty() { String::new() } else { format!(". {rule}") };
            let extra = if extra.is_empty() { String::new() } else { format!(" | {extra}") };
            format!(
                "A:AB$ SetState | Cost$ {n} ChooseColor<1> Discard<1/Card.ChosenColor;\
                 Card.AssociatedWithChosenColor/card of the chosen color or its associated basic land type> \
                 | Mode$ Specialize | SorcerySpeed$ True | SpellDescription$ {flavor}Specialize {n}{rule}{extra}"
            )
        }
        K::Crew => {
            let more = field(1);
            let more = if more.is_empty() { String::new() } else { format!(" | {more}") };
            format!(
                "A:AB$ Animate | Cost$ tapXType<Any/Creature.Other+withTotalPowerGE{n}> | Defined$ Self \
                 | Types$ Artifact,Creature | SpellDescription$ Crew{more}"
            )
        }
        K::AuraSwap => format!(
            "A:AB$ ExchangeZone | Cost$ {n} | Zone2$ Hand | Type$ Aura \
             | SpellDescription$ ({n}: Exchange this Aura with an Aura card in your hand.)"
        ),
        K::Dethrone => trigger(
            &format!("{ATTACKS} | Attacked$ Player.withMostLife | TriggerZones$ Battlefield"),
            "DB$ PutCounter | Defined$ Self | CounterType$ P1P1 | CounterNum$ 1",
        ),
        K::Evolve => trigger(
            "Mode$ ChangesZone | Destination$ Battlefield | ValidCard$ Creature.YouCtrl+Other \
             | TriggerZones$ Battlefield | Condition$ Evolve",
            "DB$ PutCounter | Defined$ Self | CounterType$ P1P1 | CounterNum$ 1 | Evolve$ True",
        ),
        K::Exalted => trigger(
            "Mode$ Attacks | ValidCard$ Creature.YouCtrl | Alone$ True | TriggerZones$ Battlefield",
            "DB$ Pump | Defined$ TriggeredAttackerLKICopy | NumAtt$ +1 | NumDef$ +1",
        ),
        K::Fabricate => trigger(
            ENTERS,
            &format!(
                "DB$ Token | TokenAmount$ {n} | TokenScript$ c_1_1_a_servo | UnlessCost$ AddCounter<{n}/P1P1> \
                 | UnlessPayer$ You"
            ),
        ),
        K::Fading => {
            let lose = "DB$ RemoveCounter | Defined$ Self | CounterType$ FADE | CounterNum$ 1 | RememberRemoved$ True";
            let sacrifice =
                "DB$ Sacrifice | SacValid$ Self | ConditionCheckSVar$ KwRemoved | ConditionSVarCompare$ EQ0";
            let first = trigger(UPKEEP, &format!("{lose} | SubAbility$ KwSacrifice"));
            with_counters(
                "FADE",
                format!(
                    "{first}\nSVar:KwSacrifice:{sacrifice} | SubAbility$ KwCleanup\n\
                     SVar:KwRemoved:Count$RememberedSize\nSVar:KwCleanup:DB$ Cleanup | ClearRemembered$ True"
                ),
            )
        }
        K::Firebending => trigger(
            ATTACKS,
            &format!("DB$ Mana | Defined$ You | CombatMana$ True | Produced$ R | Amount$ {n} | KwFirebending$ True"),
        ),
        K::Flanking => trigger(
            "Mode$ AttackerBlockedByCreature | ValidCard$ Card.Self | ValidBlocker$ Creature.withoutFlanking \
             | TriggerZones$ Battlefield",
            "DB$ Pump | Defined$ TriggeredBlockerLKICopy | NumAtt$ -1 | NumDef$ -1",
        ),
        K::Prismatic => "S:Mode$ ManaConvert | EffectZone$ Stack | ValidPlayer$ You | ValidCard$ Card.Self \
                         | ValidSA$ Spell | ManaConversion$ AnyType->AnyColor"
            .to_owned(),
        K::Storm => trigger(
            CAST,
            "DB$ CopySpellAbility | Defined$ TriggeredSpellAbility | Amount$ KwCount | MayChooseTarget$ True\n\
             SVar:KwCount:TriggerCount$CurrentStormCount/Minus.1",
        ),
        K::Gravestorm => trigger(
            CAST,
            "DB$ CopySpellAbility | Defined$ TriggeredSpellAbility | Amount$ KwCount | MayChooseTarget$ True\n\
             SVar:KwCount:Count$ThisTurnEntered_Graveyard_from_Battlefield_Permanent",
        ),
        K::Demonstrate => trigger(
            CAST,
            "DB$ CopySpellAbility | Defined$ TriggeredSpellAbility | MayChooseTarget$ True | Optional$ True \
             | RememberCopies$ True | SubAbility$ KwChoose\n\
             SVar:KwChoose:DB$ ChoosePlayer | Defined$ You | Choices$ Player.Opponent | ConditionDefined$ Remembered \
             | ConditionPresent$ Card | SubAbility$ KwTheirs\n\
             SVar:KwTheirs:DB$ CopySpellAbility | Controller$ ChosenPlayer | Defined$ TriggeredSpellAbility \
             | MayChooseTarget$ True | ConditionDefined$ Remembered | ConditionPresent$ Card | SubAbility$ KwCleanup\n\
             SVar:KwCleanup:DB$ Cleanup | ClearRemembered$ True | ClearChosenPlayer$ True",
        ),
        K::Cipher => {
            "S:Mode$ Continuous | EffectZone$ Exile | Affected$ Card.EncodedWithSource | AddTrigger$ KwTrigger\n\
                      SVar:KwTrigger:Mode$ DamageDone | ValidSource$ Card.Self | ValidTarget$ Player | Execute$ KwPlay \
                      | CombatDamage$ True | OptionalDecider$ You | TriggerDescription$ Cipher\n\
                      SVar:KwPlay:DB$ Play | Defined$ OriginalHost | WithoutManaCost$ True | CopyCard$ True"
                .to_owned()
        }
        K::Hideaway => format!(
            "T:{ENTERS} | Execute$ KwEffect\n\
             SVar:KwEffect:DB$ Dig | Defined$ You | DigNum$ {n} | DestinationZone$ Exile | ExileFaceDown$ True \
             | RememberChanged$ True | RestRandomOrder$ True | SubAbility$ KwLook\n\
             SVar:KwLook:DB$ Effect | StaticAbilities$ KwStatic | ForgetOnMoved$ Exile | RememberObjects$ Remembered \
             | Duration$ Permanent | SubAbility$ KwCleanup\n\
             SVar:KwStatic:Mode$ Continuous | Affected$ Card.IsRemembered | MayLookAt$ EffectSourceController \
             | EffectZone$ Command | AffectedZone$ Exile\n\
             SVar:KwCleanup:DB$ Cleanup | ClearRemembered$ True"
        ),
        K::Impending => format!(
            "K:etbCounter:TIME:{n}:PresentDefined$ Self | IsPresent$ Card.impended\n\
             T:Mode$ Phase | Phase$ End of Turn | ValidPlayer$ You | TriggerZones$ Battlefield \
             | IsPresent$ Card.Self+impended+counters_GE1_TIME | Execute$ KwEffect\n\
             S:Mode$ Continuous | Affected$ Card.Self+impended+counters_GE1_TIME | RemoveType$ Creature\n\
             SVar:KwEffect:DB$ RemoveCounter | Defined$ Self | CounterType$ TIME | CounterNum$ 1"
        ),
        K::Ingest => trigger(
            HITS_PLAYER,
            "DB$ Dig | DigNum$ 1 | ChangeNum$ All | DestinationZone$ Exile | Defined$ TriggeredTarget",
        ),
        K::JobSelect => equipped("c_1_1_hero"),
        K::LivingWeapon => equipped("b_0_0_phyrexian_germ"),
        K::Mentor => format!(
            "{}\nSVar:X:Count$CardPower",
            trigger(
                ATTACKS,
                "DB$ PutCounter | CounterType$ P1P1 | CounterNum$ 1 | ValidTgts$ Creature.attacking+powerLTX \
                 | Mentor$ True",
            )
        ),
        K::Mobilize => trigger(
            ATTACKS,
            &format!(
                "DB$ Token | TokenAmount$ {n} | TokenScript$ r_1_1_warrior | TokenTapped$ True \
                 | TokenAttacking$ True | AtEOT$ Sacrifice"
            ),
        ),
        K::Modular => {
            let event = format!("{DIES} | ValidCard$ Card.Self | OptionalDecider$ TriggeredCardController");
            let put = "DB$ PutCounter | ValidTgts$ Artifact.Creature | CounterType$ P1P1 | CounterNum$ KwCounters";
            let count = "SVar:KwCounters:TriggeredCard$CardCounters.P1P1";
            let rest = format!("{}\n{count}", trigger(&event, put));
            if n == "Sunburst" {
                format!("K:etbCounter:P1P1:KwConverge\nSVar:KwConverge:Count$Converge\n{rest}")
            } else {
                with_counters("P1P1", rest)
            }
        }
        K::Myriad => trigger(
            ATTACKS,
            "DB$ CopyPermanent | Defined$ Self | TokenTapped$ True | OptionalForEach$ True \
             | TokenAttacking$ RememberedPlayer & Valid Planeswalker.ControlledBy Remembered \
             | ForEach$ OppNonDefendingPlayer | AtEOT$ ExileCombat | CleanupForEach$ True",
        ),
        K::Reflect => format!(
            "R:Event$ Moved | ValidCard$ Card.Self | Destination$ Battlefield | ReplacementResult$ Updated \
             | ReplaceWith$ KwEach | Description$ Reflect\n\
             SVar:KwEach:DB$ RepeatEach | RepeatPlayers$ Opponent | RepeatSubAbility$ KwPay\n\
             SVar:KwPay:DB$ ImmediateTrigger | RememberObjects$ Player.IsRemembered | Execute$ KwCopy \
             | TriggerDescription$ Copy CARDNAME | UnlessPayer$ Player.IsRemembered | UnlessSwitched$ True \
             | UnlessCost$ {n}\n\
             SVar:KwCopy:DB$ CopyPermanent | Defined$ Self | Controller$ DelayTriggerRemembered \
             | RemoveKeywords$ Reflect"
        ),
        K::DoubleTeam => {
            "T:Mode$ Attacks | ValidCard$ Card.Self+!token | TriggerZones$ Battlefield | Execute$ KwMake\n\
             SVar:KwMake:DB$ MakeCard | DefinedName$ Self | Zone$ Hand | RememberMade$ True | Conjure$ True \
             | SubAbility$ KwRemember\n\
             SVar:KwRemember:DB$ Bookkeeping | RememberObjects$ Self | SubAbility$ KwLose\n\
             SVar:KwLose:DB$ Animate | Duration$ Perpetual | Defined$ Remembered | RemoveKeywords$ Double team \
             | SubAbility$ KwCleanup\n\
             SVar:KwCleanup:DB$ Cleanup | ClearRemembered$ True"
                .to_owned()
        }
        // a comma would begin another filter
        K::PartnerWith => trigger(
            ENTERS,
            &format!(
                "DB$ ChangeZone | ValidTgts$ Player | Origin$ Library | Destination$ Hand \
                 | ChangeType$ Card.named{} | Hidden$ True | Chooser$ Targeted | Optional$ True",
                n.replace(',', ";")
            ),
        ),
        K::Persist => returns("M1M1"),
        K::Poisonous => trigger(HITS_PLAYER, &format!("DB$ Poison | Defined$ TriggeredTarget | Num$ {n}")),
        K::Provoke => format!(
            "{}\nSVar:KwUntap:DB$ Untap | Defined$ Targeted",
            trigger(
                &format!("{ATTACKS} | OptionalDecider$ You"),
                "DB$ MustBlock | Duration$ UntilEndOfCombat | ValidTgts$ Creature.ControlledBy TriggeredDefendingPlayer \
                 | SubAbility$ KwUntap",
            )
        ),
        K::Rampage => format!(
            "{}\nSVar:KwRampage:SVar$KwBlockers/Times.{n}\n\
             SVar:KwBlockers:Count$Valid Creature.blockingTriggeredAttacker/Minus.1",
            trigger(
                "Mode$ AttackerBlocked | ValidCard$ Card.Self | TriggerZones$ Battlefield | ValidBlocker$ Creature",
                "DB$ Pump | Defined$ TriggeredAttackerLKICopy | NumAtt$ KwRampage | NumDef$ KwRampage",
            )
        ),
        K::Renown => trigger(
            &format!("{HITS_PLAYER} | IsPresent$ Card.Self+!IsRenowned"),
            &format!("DB$ PutCounter | Defined$ Self | CounterType$ P1P1 | CounterNum$ {n} | Renown$ True"),
        ),
        K::Schooling => trigger(
            "Mode$ SpellCast | ValidActivatingPlayer$ You | TriggerZones$ Battlefield",
            "AB$ Token | Cost$ SubCounter<1/P1P1> | TokenScript$ u_1_1_fish",
        ),
        K::Soulshift => trigger(
            &format!("{DIES} | OptionalDecider$ You | ValidCard$ Card.Self"),
            &format!("DB$ ChangeZone | Origin$ Graveyard | Destination$ Hand | ValidTgts$ Spirit.YouOwn+cmcLE{n}"),
        ),
        K::Training => format!(
            "{}\nSVar:X:Count$CardPower",
            trigger(
                &format!("{ATTACKS} | IsPresent$ Creature.attacking+Other+powerGTX | NoResolvingCheck$ True"),
                "DB$ PutCounter | CounterType$ P1P1 | CounterNum$ 1 | Defined$ Self | Training$ True",
            )
        ),
        K::UmbraArmor => "R:Event$ Destroy | ActiveZones$ Battlefield | ValidCard$ Card.EnchantedBy | Secondary$ True \
             | ReplaceWith$ KwHeal | Description$ Umbra armor\n\
             SVar:KwHeal:DB$ HealDamage | Defined$ ReplacedCard | SubAbility$ KwDestroy\n\
             SVar:KwDestroy:DB$ Destroy | Defined$ Self"
            .to_owned(),
        K::Undying => returns("P1P1"),
        K::Vanishing => {
            let lose = trigger(
                &format!("{UPKEEP} | IsPresent$ Card.Self+counters_GE1_TIME"),
                "DB$ RemoveCounter | Defined$ Self | CounterType$ TIME | CounterNum$ 1",
            );
            let rest = format!(
                "{lose}\nT:Mode$ CounterRemoved | TriggerZones$ Battlefield | ValidCard$ Card.Self \
                 | NewCounterAmount$ 0 | CounterType$ TIME | Execute$ KwSacrifice\n\
                 SVar:KwSacrifice:DB$ Sacrifice | SacValid$ Self"
            );
            if n.is_empty() { rest } else { with_counters("TIME", rest) }
        }
        _ => return None,
    })
}

impl Lower<'_> {
    /// Reads a keyword by its lines. False if it is not one of these.
    pub(crate) fn scripted_keyword(self, k: &KeywordLine, rules: &mut CardRules) -> Lowered<bool> {
        let Some(keyword) = k.keyword else { return Ok(false) };
        let Some(lines) = lines(keyword, &k.details) else { return Ok(false) };
        // `CardFactoryUtil.addTriggerAbility` looks for "Battle cry" word for word, and then there is no trigger for
        // "Battle Cry", which Syr Joshua and Syr Saxon gives. Rule 702.91a: it has the ability (see `Trigger::java_fix`)
        let spelled_wrong = keyword == Keyword::BattleCry && !k.raw.starts_with("Battle cry");
        let blamed = |missing: String| format!("keyword {keyword} with {missing}");
        let (raw, _) = RawCard::parse(&format!("Name:{keyword}\n{lines}"));
        let (card, _) = compile(&raw, self.types, |_| None);
        let Some(mut face) = card.face(0).cloned() else { return Err(blamed("no lines".to_owned())) };
        // amounts such as X are defined on the card
        for (name, value) in self.face.svars.iter() {
            if face.svars.get(name).is_none() {
                face.svars.insert(name, value.clone());
            }
        }
        face.name.clone_from(&self.face.name);
        let l = self.with_face(&face);
        for k in &face.keywords {
            l.keyword(k, rules).map_err(blamed)?;
        }
        let before = rules.activated.len();
        for a in &face.abilities {
            l.ability(a, rules).map_err(blamed)?;
        }
        if keyword == Keyword::Crew {
            for a in &mut rules.activated[before..] {
                *a = Arc::new(Activated { tag: Tag::Crew, ..Activated::clone(a) });
            }
        }
        for t in &face.triggers {
            let mut trigger = l.trigger(t).map_err(blamed)?;
            if trigger.text.is_empty() {
                trigger.text = format!("{keyword} {}", k.details).trim_end().to_owned();
            }
            if spelled_wrong {
                trigger.java_fix = Some("\"Battle Cry\" with a capital C has no trigger");
            }
            rules.triggers.push(Arc::new(trigger));
        }
        for s in &face.statics {
            rules.statics.extend(l.static_ability(s).map_err(blamed)?.into_iter().map(Arc::new));
        }
        for r in &face.replacements {
            rules.replacements.push(Arc::new(l.replacement(r).map_err(blamed)?));
        }
        Ok(true)
    }

    /// The effect in `KwEffect` of some script lines.
    pub(crate) fn effect_of_lines(self, lines: &str) -> Lowered<Arc<Effect>> {
        let (raw, _) = RawCard::parse(&format!("Name:Effect\n{lines}"));
        let (card, _) = compile(&raw, self.types, |_| None);
        let Some(mut face) = card.face(0).cloned() else { return Err("keyword without an effect".to_owned()) };
        for (name, value) in self.face.svars.iter() {
            if face.svars.get(name).is_none() {
                face.svars.insert(name, value.clone());
            }
        }
        face.name.clone_from(&self.face.name);
        match face.svars.get("KwEffect") {
            Some(SVar::Ability(a)) => self.with_face(&face).effect(a),
            _ => Err("keyword without an effect".to_owned()),
        }
    }

    /// What a spell with epic does after everything else.
    pub(crate) fn epic(self) -> Lowered<Arc<Effect>> {
        self.effect_of_lines(
            "SVar:KwEffect:DB$ Effect | Triggers$ KwTrigger | StaticAbilities$ KwCant | Duration$ Permanent\n\
             SVar:KwCant:Mode$ CantBeCast | Caster$ You | EffectZone$ Command\n\
             SVar:KwTrigger:Mode$ Phase | Phase$ Upkeep | ValidPlayer$ You | Execute$ KwCopy \
             | TriggerDescription$ At the beginning of each of your upkeeps, copy CARDNAME except for its epic ability.\n\
             SVar:KwCopy:DB$ CopySpellAbility | Defined$ EffectSource | Epic$ True | MayChooseTarget$ True",
        )
    }

    /// What an instant or sorcery with paradigm does after everything else.
    pub(crate) fn paradigm(self) -> Lowered<Arc<Effect>> {
        self.effect_of_lines(&format!(
            "SVar:KwEffect:DB$ ChangeZone | Defined$ Self | Origin$ Stack | Destination$ Exile | SubAbility$ KwAgain\n\
             SVar:KwAgain:DB$ Effect | Triggers$ KwTrigger | Duration$ Permanent | Unique$ True | Name$ {}' Paradigm\n\
             SVar:KwTrigger:Mode$ Phase | Phase$ Main1 | ValidPlayer$ You | OptionalDecider$ You | Execute$ KwCopy \
             | TriggerDescription$ Paradigm\n\
             SVar:KwCopy:DB$ Play | Defined$ EffectSource | ValidSA$ Spell | ZoneRegardless$ True \
             | WithoutManaCost$ True | Optional$ True | CopyCard$ True",
            self.script().name
        ))
    }

    /// What the card does as a spell, for keywords that come before it in the script.
    pub(crate) fn own_spell(self) -> Option<Arc<Effect>> {
        let spell = self.face.abilities.iter().find(|a| a.kind == AbilityKind::Spell)?;
        self.effect(spell).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rf_cards::types::TypeLists;

    /// Mistakes in the lines would otherwise look like something that is still missing.
    #[test]
    fn lines_are_proper_scripts() {
        for k in Keyword::ALL {
            let Some(lines) = lines(*k, "2") else { continue };
            let (raw, problems) = RawCard::parse(&format!("Name:{k}\n{lines}"));
            assert!(problems.is_empty(), "{k}: {problems:?}");
            let (card, problems) = compile(&raw, &TypeLists::default(), |_| None);
            assert!(problems.is_empty(), "{k}: {problems:?}");
            let face = card.face(0).unwrap();
            let nothing = face.triggers.is_empty() && face.abilities.is_empty() && face.replacements.is_empty();
            assert!(!nothing || !face.statics.is_empty(), "{k}");
        }
    }
}
