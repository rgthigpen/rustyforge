//! Properties about combat, damage and other things that happened, and about what something else is.
//!
//! Java: `CardProperty`.

use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::mana::ManaSymbol;

use crate::lower::{Lower, Lowered};
use crate::rules::{Defined, Filter, Zone};
use crate::state::{Ctx, Game, Obj, PlayerId, Snap, Target};

#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    /// Attached to the source, or to one of these.
    AttachedToSource,
    AttachedTo(Defined),
    AttachedToAny(Filter),
    /// One of these is attached to it.
    AttachedBy(Defined),
    OneOf(Defined),
    Permanent,
    SharesColor(Defined),
    SharesCardType(Defined),
    SharesCreatureType(Defined),
    /// Its controller has not controlled it since the turn began.
    New,
    /// There is X in its mana cost.
    CostsX,
    Monstrous,
    BasicLandType,
    EnchantedByAny(Filter),
    BlockedThisTurn,
    SameController(Defined),
    /// The creature card that went to its owner's graveyard last.
    TopCreature,
    Goaded,
    /// It has a name chosen for the source.
    Named,
    /// Right now, not when it was last seen.
    Really(Zone),
    DealtDamage,
    DealtDamageToYou,
    AttackingAlone,
    /// These three are about players. A permanent card was put into their graveyard this turn.
    Descended,
    LostLife,
    Criminal,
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
            "targetedBy" => Fact::OneOf(Defined::AllTargets),
            "SharesColorWith" => Fact::SharesColor(Defined::Source),
            "sharesCardTypeWith" => Fact::SharesCardType(Defined::Source),
            "sharesCreatureTypeWith" => Fact::SharesCreatureType(Defined::Source),
            "firstTurnControlled" => Fact::New,
            "dealtDamageThisTurn" => Fact::DealtDamage,
            "dealtDamageToYouThisTurn" => Fact::DealtDamageToYou,
            "attackingAlone" => Fact::AttackingAlone,
            "NamedCard" => Fact::Named,
            "IsGoaded" => Fact::Goaded,
            "hasABasicLandType" => Fact::BasicLandType,
            "blockedThisTurn" => Fact::BlockedThisTurn,
            "TopGraveyardCreature" => Fact::TopCreature,
            "sharesControllerWith" => Fact::SameController(Defined::Source),
            "hasXCost" => Fact::CostsX,
            "IsMonstrous" => Fact::Monstrous,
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
                    // a filter or cards of which it is one; Java tries both
                    match of(d) {
                        // nothing can be attached to a player yet, so for "you" this is never true
                        Ok(d) => Fact::AttachedTo(d),
                        Err(_) if d.starts_with("Player") => return Ok(None),
                        Err(_) => Fact::AttachedToAny(self.filter(d)?),
                    }
                } else if let Some(d) = name.strip_prefix("AttachedBy ").or_else(|| name.strip_prefix("EquippedBy ")) {
                    Fact::AttachedBy(of(d)?)
                } else if let Some(d) = name.strip_prefix("SharesColorWith ") {
                    Fact::SharesColor(of(d)?)
                } else if let Some(d) = name.strip_prefix("sharesCardTypeWith ") {
                    Fact::SharesCardType(of(d)?)
                } else if let Some(d) = name.strip_prefix("sharesCreatureTypeWith ") {
                    Fact::SharesCreatureType(of(d)?)
                } else if let Some(d) = name.strip_prefix("DamagedBy") {
                    Fact::DamagedBy(if d.is_empty() { Defined::Source } else { of(d)? })
                } else if let Some(d) = name.strip_prefix("blocking").filter(|d| d.starts_with("Triggered")) {
                    Fact::Blocking(of(d)?)
                } else if let Some(f) = name.strip_prefix("EnchantedBy ").filter(|f| f.starts_with("Aura")) {
                    Fact::EnchantedByAny(self.filter(f)?)
                } else if let Some(d) = name.strip_prefix("sharesControllerWith ") {
                    Fact::SameController(of(d)?)
                } else if let Some(z) = name.strip_prefix("inRealZone") {
                    Fact::Really(crate::lower::zone(z)?)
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
            Fact::AttachedToAny(f) => {
                let host = card.attached_to.filter(|id| self.card(*id).zone == Zone::Battlefield);
                host.is_some_and(|id| self.matches(f, &self.snap(id), ctx))
            }
            Fact::AttachedBy(d) => {
                let on = |o: &Obj| self.known(*o).is_some_and(|s| s.attached_to == Some(card.obj.id));
                these(d).iter().any(on)
            }
            Fact::OneOf(d) => these(d).contains(&card.obj),
            Fact::Permanent => {
                let types = card.types();
                !types.is(CoreType::Instant) && !types.is(CoreType::Sorcery)
            }
            Fact::SharesColor(d) => {
                these(d).iter().any(|o| self.known(*o).is_some_and(|s| s.rules.colors.0 & card.rules.colors.0 != 0))
            }
            Fact::SharesCardType(d) => {
                let shared = |s: Arc<Snap>| CoreType::ALL.iter().any(|t| s.types().is(*t) && card.types().is(*t));
                these(d).iter().any(|o| self.known(*o).is_some_and(shared))
            }
            Fact::SharesCreatureType(d) => {
                let has = |s: &Snap| s.types().is(CoreType::Creature) || s.types().is(CoreType::Kindred);
                let shared = |s: Arc<Snap>| has(&s) && s.types().subtypes.iter().any(|t| card.types().has_subtype(t));
                has(card) && these(d).iter().any(|o| self.known(*o).is_some_and(shared))
            }
            Fact::New => card.new,
            Fact::Descended | Fact::LostLife | Fact::Criminal => false,
            Fact::Really(zone) => self.is_current(card.obj) && card.zone == *zone,
            Fact::DealtDamage => self.damage_this_turn.iter().any(|(by, ..)| *by == card.obj),
            Fact::DealtDamageToYou => {
                self.damage_this_turn.iter().any(|(by, to, _)| *by == card.obj && *to == Target::Player(ctx.you))
            }
            Fact::AttackingAlone => {
                let attacks = self.combat.iter().flat_map(|c| &c.attacks);
                card.attacking && attacks.filter(|a| self.is_current(a.attacker)).count() == 1
            }
            Fact::Named => self.chosen(ctx).names.contains(&card.rules.name),
            Fact::Goaded => self.is_current(card.obj) && !self.card(card.obj.id).goaded.is_empty(),
            Fact::BasicLandType => {
                let types = card.types();
                types.is(CoreType::Land)
                    && ["Plains", "Island", "Swamp", "Mountain", "Forest"].iter().any(|t| types.has_subtype(t))
            }
            Fact::EnchantedByAny(f) => {
                let on = |id: &&crate::state::CardId| self.card(**id).attached_to == Some(card.obj.id);
                self.battlefield.iter().filter(on).any(|id| self.matches(f, &self.snap(*id), ctx))
            }
            Fact::BlockedThisTurn => self.blocked_this_turn.contains(&card.obj),
            Fact::SameController(d) => {
                these(d).iter().any(|o| self.known(*o).is_some_and(|s| s.controller == card.controller))
            }
            Fact::TopCreature => {
                let grave = self.player(card.owner).graveyard.iter().rev();
                let mut creatures = grave.filter(|id| self.card(**id).rules.is(CoreType::Creature));
                creatures.next() == Some(&card.obj.id)
            }
            Fact::CostsX => card.rules.mana_cost.as_ref().is_some_and(|m| m.symbols.contains(&ManaSymbol::X)),
            Fact::Monstrous => card.monstrous,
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
