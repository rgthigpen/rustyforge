//! Named mechanics that stand for ordinary triggers, read from the lines Java makes of them in
//! `CardFactoryUtil`, and what they note on cards.

use std::sync::Arc;

use rf_cards::ability::SVar;
use rf_cards::compile::{Face, compile};
use rf_cards::cost::Cost as ScriptCost;
use rf_cards::keyword::KeywordLine;
use rf_cards::params::Params;
use rf_cards::script::RawCard;
use rf_cards::{CoreType, Keyword, TriggerType};

use crate::crew::Riders;
use crate::effects::named;
use crate::lower::{Lower, Lowered, Reader, activated, simple};
use crate::replace::Replacement;
use crate::rules::{
    Activated, Amount, CardRules, Cmp, Condition, Count, CounterKind, Enters, Gained, Op, Tag, Trigger,
};
use crate::state::{CardId, Game, Obj, PlayerId};

/// What named mechanics note on a card. Gone once it changes zones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub tributed: bool,
    pub ring_bearer: bool,
    /// Levels a Class has reached beyond the first.
    pub levels_gained: i32,
    /// The creature it is paired with, as long as both stay creatures of one player.
    pub paired: Option<Obj>,
    /// The opponent who was promised a gift.
    pub gift: Option<PlayerId>,
    /// Results of dice that are stored on it, the lowest first.
    pub rolls: Vec<i32>,
    pub crewed: Riders,
    pub saddled: Riders,
    pub suspected: bool,
    pub solved: bool,
    pub harnessed: bool,
    /// Can't be blocked until it deals combat damage while attacking.
    pub diving: bool,
    /// The room of this dungeon that its owner is in.
    pub room: Option<usize>,
    /// Who protects this battle.
    pub protector: Option<PlayerId>,
    /// The sprocket a Contraption is on, or -1 if it needs a new one.
    pub sprocket: i32,
    /// The sector it is in, and the one that was chosen for what it does. Both begin with 1.
    pub sector: u8,
    pub chosen_sector: u8,
    /// The turn in which it last changed the result of a die, and how often in that turn.
    pub changed_roll: (u32, i32),
    /// An Attraction that was visited this turn.
    pub visited: bool,
    /// It was turned face up this turn.
    pub turned_up: bool,
    /// It was untapped as the turn began.
    pub began_untapped: bool,
    /// The player it enchants.
    pub enchants: Option<PlayerId>,
    /// What was sacrificed for it as it entered.
    pub devoured: Vec<Obj>,
    /// What it has exploited.
    pub exploited: Vec<CardId>,
    /// Attackers it has to block if able, and whether only in this combat.
    pub must_block: Vec<(Obj, bool)>,
}

const ENTERS: &str = "Mode$ ChangesZone | Destination$ Battlefield | ValidCard$ Card.Self";

impl Lower<'_> {
    /// Reads a keyword of this file. False if it is not one of them.
    pub(crate) fn mechanic(self, k: &KeywordLine, rules: &mut CardRules) -> Lowered<bool> {
        let Some(keyword) = k.keyword else { return Ok(false) };
        let mut fields = k.details.split(':');
        let n = fields.next().unwrap_or_default();
        let number = || n.parse::<i32>().map_err(|_| format!("value {keyword} {n}"));
        let x_paid = || Amount::Count(Box::new(Count::XPaid));
        let trigger = match keyword {
            Keyword::SpaceSculptor => {
                rules.sculptor = true;
                return Ok(true);
            }
            Keyword::Compleated => {
                rules.enters.push(Enters::Compleated);
                return Ok(true);
            }
            // `Lower::face` knows how many chapters there are
            Keyword::ReadAhead => return Ok(true),
            Keyword::Devour => {
                let valid = fields.next().filter(|t| !t.is_empty()).unwrap_or("Creature");
                // Java: the counters are `Count$RememberedSize/Times.X`, and the X of the card has to be that size
                let n = if n == "X" { None } else { Some(number()?) };
                rules.enters.push(Enters::Devour(self.filter(&format!("{valid}.Other"))?, n));
                return Ok(true);
            }
            Keyword::Tribute => {
                rules.enters.push(Enters::Tribute(number()?));
                let effect = "TrigNotTribute";
                let mut trigger = self.overridden(&ENTERS.replace("Self", "Self+notTributed"), self.sub(effect)?)?;
                if let Some(SVar::Ability(a)) = self.face.svars.get(effect) {
                    let text = a.params.get("SpellDescription").unwrap_or_default();
                    trigger.text = text.replace("CARDNAME", &self.face.name);
                }
                trigger
            }
            Keyword::Exploit => self.overridden(ENTERS, simple(Op::Act(named::exploit(self)?)))?,
            Keyword::Soulbond => {
                // Java checks these again when the ability resolves, as it does with any condition
                let paired = |line: &str, entered| self.overridden(line, simple(Op::Act(named::bond(entered))));
                rules
                    .triggers
                    .push(Arc::new(paired(&format!("{ENTERS} | IsPresent$ Creature.Other+YouCtrl+!Paired"), true)?));
                paired(
                    "Mode$ ChangesZone | Destination$ Battlefield | ValidCard$ Creature.Other+YouCtrl \
                     | TriggerZones$ Battlefield | IsPresent$ Creature.Self+!Paired",
                    false,
                )?
            }
            Keyword::Gift => {
                let effect = self.sub("GiftAbility")?;
                rules.gift = Some(Arc::clone(&effect));
                // an instant or sorcery gives it before anything else
                if !rules.is_permanent() {
                    return Ok(true);
                }
                self.overridden(&ENTERS.replace("Self", "Self+PromisedGift"), effect)?
            }
            Keyword::Champion => {
                let types: Vec<_> = k.details.split(',').map(|t| format!("{t}.YouCtrl+Other")).collect();
                let exile = format!(
                    "DB$ ChangeZone | Origin$ Battlefield | Destination$ Exile | RememberChanged$ True | Hidden$ True \
                     | Optional$ True | Champion$ True | ChangeType$ {} | SubAbility$ Sacrifice\n\
                     SVar:Sacrifice:DB$ Sacrifice | ConditionDefined$ Remembered | ConditionPresent$ Card \
                     | ConditionCompare$ EQ0",
                    types.join(",")
                );
                let back = "DB$ ChangeZone | Defined$ Remembered | Origin$ Exile | Destination$ Battlefield \
                            | SubAbility$ Forget\nSVar:Forget:DB$ Cleanup | ClearRemembered$ True";
                rules.triggers.push(Arc::new(self.scripted(ENTERS, &exile)?));
                self.scripted("Mode$ ChangesZone | Origin$ Battlefield | ValidCard$ Card.Self", back)?
            }
            Keyword::Backup => {
                let name = fields.next().unwrap_or_default();
                let Some(SVar::Ability(a)) = self.face.svars.get(name) else {
                    return Err(format!("sub-ability {name}"));
                };
                let same: Vec<_> = a.params.iter().map(|(k, v)| format!("{k}$ {v}")).collect();
                let effect = format!(
                    "DB$ PutCounter | ValidTgts$ Creature | CounterNum$ {} | CounterType$ P1P1 | SubAbility$ KwShare\n\
                     SVar:KwShare:{} | Defined$ Targeted | ConditionDefined$ Targeted | ConditionPresent$ Card.Other",
                    number()?,
                    same.join(" | ")
                );
                Trigger { tag: Tag::Backup, ..self.scripted(ENTERS, &effect)? }
            }
            Keyword::Extort => self.overridden(
                "Mode$ SpellCast | ValidActivatingPlayer$ You | TriggerZones$ Battlefield",
                simple(Op::Act(named::extort())),
            )?,
            Keyword::ForMirrodin => self.overridden(ENTERS, simple(Op::Act(named::equipped(self, "r_2_2_rebel")?)))?,
            Keyword::Graft => {
                rules.replacements.push(self.enters_with_counters(Amount::Fixed(number()?), &k.raw)?);
                self.overridden(
                    "Mode$ ChangesZone | ValidCard$ Creature.Other | Origin$ Any | Destination$ Battlefield \
                     | TriggerZones$ Battlefield | OptionalDecider$ You | IsPresent$ Card.Self+counters_GE1_P1P1",
                    simple(Op::Act(named::graft())),
                )?
            }
            Keyword::Melee => {
                let line = "Mode$ Attacks | ValidCard$ Card.Self | TriggerDescription$ Melee (Whenever this creature \
                            attacks, it gets +1/+1 until end of turn for each opponent you attacked this combat.)";
                self.overridden(line, simple(Op::Act(named::melee())))?
            }
            Keyword::Ravenous => {
                rules.replacements.push(self.enters_with_counters(x_paid(), &k.raw)?);
                let draw = Op::Draw { who: crate::rules::Defined::You, amount: Amount::Fixed(1) };
                self.overridden(&format!("{ENTERS} | CheckSVar$ Count$xPaid | SVarCompare$ GE5"), simple(draw))?
            }
            Keyword::Haunt => {
                crate::effects::haunt::keyword(self, k, rules)?;
                return Ok(true);
            }
            Keyword::Recover => {
                // with "other" for a creature that does not see itself die, which says nothing about other cards
                let back = format!(
                    "DB$ ChangeZone | Defined$ Self | Origin$ Graveyard | Destination$ Hand | UnlessCost$ {n} \
                     | UnlessPayer$ You | UnlessSwitched$ True | UnlessResolveSubs$ WhenNotPaid | SubAbility$ KwExile\n\
                     SVar:KwExile:DB$ ChangeZone | Defined$ Self | Origin$ Graveyard | Destination$ Exile"
                );
                self.scripted(
                    "Mode$ ChangesZone | ValidCard$ Creature.Other+YouOwn | Origin$ Battlefield \
                     | Destination$ Graveyard | TriggerZones$ Graveyard",
                    &back,
                )?
            }
            _ => return Ok(false),
        };
        rules.triggers.push(Arc::new(trigger));
        Ok(true)
    }

    /// It enters with this many +1/+1 counters.
    fn enters_with_counters(self, n: Amount, text: &str) -> Lowered<Arc<Replacement>> {
        let put = simple(Op::Act(crate::effects::enters_with(vec![CounterKind::P1P1], n)));
        Ok(Arc::new(Replacement::entering(self.filter("Card.Self")?, put, Vec::new(), text.to_owned())))
    }

    /// A trigger made from one line, with an effect of its own. Java: `setOverridingAbility`.
    pub(crate) fn overridden(self, line: &str, effect: Arc<crate::rules::Effect>) -> Lowered<Trigger> {
        Ok(Trigger { effect, ..self.scripted(line, "DB$ Cleanup")? })
    }

    /// A trigger made from one line and the effect it has.
    pub(crate) fn scripted(self, line: &str, effect: &str) -> Lowered<Trigger> {
        let (raw, _) = RawCard::parse(&format!("Name:Keyword\nT:{line} | Execute$ Own\nSVar:Own:{effect}"));
        let (card, _) = compile(&raw, self.types, |_| None);
        let mut face: Face = card.face(0).cloned().ok_or("trigger line")?;
        // what the line refers to can be on the card
        for (name, value) in self.face.svars.iter() {
            if face.svars.get(name).is_none() {
                face.svars.insert(name, value.clone());
            }
        }
        face.name.clone_from(&self.face.name);
        let read = Lower { face: &face, trigger: None::<TriggerType>, ..self };
        read.trigger(face.triggers.first().ok_or("trigger line")?)
    }

    /// `Class:2:1 G:AddTrigger$ A | AddStaticAbility$ B & C`
    pub(crate) fn class_level(self, details: &str, rules: &mut CardRules) -> Lowered<()> {
        let mut fields = details.splitn(3, ':');
        let mut field = || fields.next().unwrap_or_default();
        let level: i32 = field().parse().map_err(|_| "keyword line Class level".to_owned())?;
        let cost = ScriptCost::parse(field()).map_err(|_| "keyword line Class cost".to_owned())?;
        let (params, _) = Params::parse(field());
        let r = Reader::new("Class", &params);
        let names = |key: &str| r.get(key).into_iter().flat_map(|l| l.split(" & ")).map(str::trim).collect::<Vec<_>>();
        let mut gain = Gained::default();
        for name in names("AddTrigger") {
            let Some(SVar::Trigger(t)) = self.face.svars.get(name) else { return Err(format!("trigger {name}")) };
            gain.triggers.push(Arc::new(self.trigger(t)?));
        }
        for name in names("AddStaticAbility") {
            let Some(SVar::Static(s)) = self.face.svars.get(name) else { return Err(format!("static {name}")) };
            gain.statics.extend(self.static_ability(s)?.into_iter().map(Arc::new));
        }
        for name in names("AddReplacementEffect") {
            let Some(SVar::Replacement(s)) = self.face.svars.get(name) else {
                return Err(format!("replacement {name}"));
            };
            gain.replacements.push(Arc::new(self.replacement(s)?));
        }
        r.finish()?;
        let effect = simple(Op::Act(named::level_up(level, gain)));
        let up = activated(self.cost(&cost)?, effect, format!("Level {level}"));
        let reached = Amount::Count(Box::new(Count::LevelsGained));
        let before = Condition { value: reached, cmp: Cmp::Eq, to: Amount::Fixed(level - 2) };
        rules.activated.push(Arc::new(Activated {
            sorcery_speed: true,
            tag: Tag::Class,
            conditions: vec![before],
            ..up
        }));
        Ok(())
    }
}

impl Game {
    /// The creature this one is paired with. Java: the check in `GameAction.checkStaticAbilities`.
    pub(crate) fn pair_of(&self, id: CardId) -> Option<CardId> {
        let (card, other) = (self.card(id), self.card(id).marks.paired?);
        let partner = self.card(other.id);
        let together = self.on_battlefield(other)
            && partner.marks.paired == Some(self.obj(id))
            && card.controller == partner.controller
            && card.rules.is(CoreType::Creature)
            && partner.rules.is(CoreType::Creature);
        together.then_some(other.id)
    }

    /// Once broken, a pair stays broken. Part of [`Game::refresh`].
    pub(crate) fn part_pairs(&mut self) {
        let parted = |id: &CardId| self.card(*id).marks.paired.is_some() && self.pair_of(*id).is_none();
        for id in self.battlefield.iter().copied().filter(parted).collect::<Vec<_>>() {
            self.card_mut(id).marks.paired = None;
        }
    }
}
