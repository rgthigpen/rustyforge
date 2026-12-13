//! Properties about combat, damage and other things that happened, and about what something else is.
//!
//! Java: `CardProperty`.

use forge_cards::CoreType;

use crate::lower::{Lower, Lowered};
use crate::rules::{Defined, Zone};
use crate::state::{Ctx, Game, Obj, PlayerId, Snap, Target};

#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    /// Attached to the source, or to one of these.
    AttachedToSource,
    AttachedTo(Defined),
    DealtDamageThisTurn,
    /// Damaged this turn by one of these.
    DamagedBy(Defined),
    AttackedThisTurn,
    AttackingYou,
    Blocked,
    Unblocked,
    /// Blocking one of these.
    Blocking(Defined),
    BlockedBySource,
    /// Has counters, is equipped, or is enchanted by its controller.
    Modified,
    EnteredFrom(Zone),
    EqualSize,
    /// The same name as one of these.
    SameNameAs(Defined),
    SameNameAsIn(Zone),
    /// Has one of these creature types.
    HasAny(&'static [&'static str]),
    Extreme {
        greatest: bool,
        power: bool,
        among: Option<Defined>,
    },
}

impl Lower<'_> {
    /// `None` if it is not one of these.
    pub(crate) fn fact(self, name: &str) -> Lowered<Option<Fact>> {
        const OUTLAWS: &[&str] = &["Assassin", "Mercenary", "Pirate", "Rogue", "Warlock"];
        const PARTY: &[&str] = &["Cleric", "Rogue", "Warrior", "Wizard"];
        let of = |text: &str| self.defined(text.trim());
        Ok(Some(match name {
            "Attached" => Fact::AttachedToSource,
            "wasDealtDamageThisTurn" => Fact::DealtDamageThisTurn,
            "attackedThisTurn" => Fact::AttackedThisTurn,
            "attackingYou" => Fact::AttackingYou,
            "blocked" => Fact::Blocked,
            "unblocked" => Fact::Unblocked,
            "blockedBySource" => Fact::BlockedBySource,
            "blockingSource" => Fact::Blocking(Defined::Source),
            "modified" => Fact::Modified,
            "equalPT" => Fact::EqualSize,
            "Outlaw" => Fact::HasAny(OUTLAWS),
            "Party" => Fact::HasAny(PARTY),
            "sharesNameWith" => Fact::SameNameAs(Defined::Source),
            "sharesNameWith Battlefield" => Fact::SameNameAsIn(Zone::Battlefield),
            "sharesNameWith Graveyard" => Fact::SameNameAsIn(Zone::Graveyard),
            "sharesNameWith YourGraveyard" => return Ok(None),
            _ => {
                if let Some(d) = name.strip_prefix("AttachedTo ") {
                    Fact::AttachedTo(of(d)?)
                } else if let Some(d) = name.strip_prefix("DamagedBy") {
                    Fact::DamagedBy(if d.is_empty() { Defined::Source } else { of(d)? })
                } else if let Some(d) = name.strip_prefix("blocking").filter(|d| d.starts_with("Triggered")) {
                    Fact::Blocking(of(d)?)
                } else if let Some(d) = name.strip_prefix("sharesNameWith ") {
                    Fact::SameNameAs(of(d)?)
                } else if let Some(z) = name.strip_prefix("ThisTurnEnteredFrom_") {
                    Fact::EnteredFrom(crate::lower::zone(z)?)
                } else {
                    return extreme(name, of);
                }
            }
        }))
    }
}

/// `greatestPower`, `leastToughnessControlledByOpponent`, ...
fn extreme(name: &str, of: impl Fn(&str) -> Lowered<Defined>) -> Lowered<Option<Fact>> {
    for (word, greatest, power) in
        [("greatestPower", true, true), ("leastPower", false, true), ("leastToughness", false, false)]
    {
        if let Some(rest) = name.strip_prefix(word) {
            let among = match rest.strip_prefix("ControlledBy") {
                Some(d) => Some(of(d)?),
                None if rest.is_empty() => None,
                None => return Ok(None),
            };
            return Ok(Some(Fact::Extreme { greatest, power, among }));
        }
    }
    Ok(None)
}

impl Game {
    pub(crate) fn fact_holds(&self, f: &Fact, card: &Snap, ctx: &Ctx) -> bool {
        let these = |d: &Defined| -> Vec<Obj> {
            // the source as it was when this was asked of it, not what became of it
            if *d == Defined::Source {
                return vec![ctx.source.obj];
            }
            let cards = self.defined(d, ctx, &[]).into_iter();
            cards.filter_map(|t| if let Target::Card(o) = t { Some(o) } else { None }).collect()
        };
        match f {
            Fact::AttachedToSource => card.attached_to == Some(ctx.source.obj.id),
            Fact::AttachedTo(d) => {
                let hosts = these(d);
                card.attached_to.is_some_and(|h| hosts.iter().any(|o| o.id == h))
            }
            Fact::DealtDamageThisTurn => !card.damaged_by.is_empty(),
            Fact::DamagedBy(d) => these(d).iter().any(|o| card.damaged_by.contains(o)),
            Fact::AttackedThisTurn => card.attacks_this_turn > 0,
            Fact::AttackingYou => card.fight.defender == Some(Target::Player(ctx.you)),
            Fact::Blocked => card.fight.blocked == Some(true),
            Fact::Unblocked => card.fight.blocked == Some(false),
            Fact::Blocking(d) => these(d).iter().any(|o| card.fight.blocks.contains(o)),
            Fact::BlockedBySource => card.fight.blocked_by.contains(&ctx.source.obj),
            Fact::Modified => {
                card.equipped || !card.counters.is_empty() || card.enchanted_by.contains(&card.controller)
            }
            Fact::EnteredFrom(zone) => {
                let moves = self.moved_this_turn.iter().filter(|(from, to, _)| from == zone && *to == card.zone);
                let mut moves = moves.map(|(.., s)| s.obj);
                moves.any(|o| o == card.obj || card.zone != Zone::Battlefield && o.id == card.obj.id)
            }
            Fact::EqualSize => card.now.power == card.now.toughness,
            Fact::SameNameAs(d) => {
                let same = |o: &Obj| self.known(*o).is_some_and(|s| s.rules.name == card.rules.name);
                these(d).iter().any(same)
            }
            Fact::SameNameAsIn(zone) => self.cards_in(*zone).iter().any(|id| self.name(*id) == card.rules.name),
            Fact::HasAny(names) => {
                let types = card.types();
                (types.is(CoreType::Creature) || types.is(CoreType::Kindred))
                    && names.iter().any(|n| types.has_subtype(n))
            }
            Fact::Extreme { greatest, power, among } => {
                let players: Option<Vec<PlayerId>> = among.as_ref().map(|d| self.defined_players(d, ctx, &[]));
                let counts = |p: PlayerId| players.as_ref().is_none_or(|l| l.contains(&p));
                let value = |p: i32, t: i32| if *power { p } else { t };
                let mine = value(card.now.power, card.now.toughness);
                let all = self.battlefield.iter().map(|id| self.card(*id));
                let mut others = all.filter(|c| c.rules.is(CoreType::Creature) && counts(c.controller));
                counts(card.controller)
                    && others.all(|c| {
                        let theirs = value(c.now.power, c.now.toughness);
                        if *greatest { theirs <= mine } else { theirs >= mine }
                    })
            }
        }
    }
}
