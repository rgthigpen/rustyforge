//! Named mechanics that stand for ordinary triggers, read from the lines Java makes of them in
//! `CardFactoryUtil`, and what they note on cards.

use std::sync::Arc;

use forge_cards::ability::SVar;
use forge_cards::compile::{Face, compile};
use forge_cards::keyword::KeywordLine;
use forge_cards::script::RawCard;
use forge_cards::{Keyword, TriggerType};

use crate::effects::named;
use crate::lower::{Lower, Lowered, simple};
use crate::rules::{Amount, CardRules, Count, CounterKind, Enters, Op, Trigger};
use crate::state::Obj;

/// What named mechanics note on a card. Gone once it changes zones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    /// Chosen instead of a counter by riot.
    pub haste: bool,
    pub tributed: bool,
    pub ring_bearer: bool,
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
            Keyword::Riot => {
                rules.enters.push(Enters::Riot);
                return Ok(true);
            }
            Keyword::Devour => {
                let valid = fields.next().filter(|t| !t.is_empty()).unwrap_or("Creature");
                rules.enters.push(Enters::Devour(self.filter(&format!("{valid}.Other"))?, number()?));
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
            Keyword::Extort => self.overridden(
                "Mode$ SpellCast | ValidActivatingPlayer$ You | TriggerZones$ Battlefield",
                simple(Op::Act(named::extort())),
            )?,
            Keyword::ForMirrodin => self.overridden(ENTERS, simple(Op::Act(named::equipped(self, "r_2_2_rebel")?)))?,
            Keyword::Graft => {
                rules.enters.push(Enters::Counters(CounterKind::P1P1, Amount::Fixed(number()?), Vec::new()));
                self.overridden(
                    "Mode$ ChangesZone | ValidCard$ Creature.Other | Origin$ Any | Destination$ Battlefield \
                     | TriggerZones$ Battlefield | OptionalDecider$ You | IsPresent$ Card.Self+counters_GE1_P1P1",
                    simple(Op::Act(named::graft())),
                )?
            }
            Keyword::Melee => {
                self.overridden("Mode$ Attacks | ValidCard$ Card.Self", simple(Op::Act(named::melee())))?
            }
            Keyword::Ravenous => {
                rules.enters.push(Enters::Counters(CounterKind::P1P1, x_paid(), Vec::new()));
                let draw = Op::Draw { who: crate::rules::Defined::You, amount: Amount::Fixed(1) };
                self.overridden(&format!("{ENTERS} | CheckSVar$ Count$xPaid | SVarCompare$ GE5"), simple(draw))?
            }
            _ => return Ok(false),
        };
        rules.triggers.push(Arc::new(trigger));
        Ok(true)
    }

    /// A trigger made from one line, with an effect of its own. Java: `setOverridingAbility`.
    pub(crate) fn overridden(self, line: &str, effect: Arc<crate::rules::Effect>) -> Lowered<Trigger> {
        let (raw, _) = RawCard::parse(&format!("Name:Keyword\nT:{line} | Execute$ Own\nSVar:Own:DB$ Cleanup"));
        let (card, _) = compile(&raw, self.types, |_| None);
        let face: &Face = card.face(0).ok_or("trigger line")?;
        let read = Lower { face, trigger: None::<TriggerType>, ..self };
        let trigger = read.trigger(face.triggers.first().ok_or("trigger line")?)?;
        Ok(Trigger { effect, ..trigger })
    }
}
