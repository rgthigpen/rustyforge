//! Properties about combat, damage and other things that happened, and about what something else is.
//!
//! Java: `CardProperty`.

use std::sync::Arc;

use rf_cards::CoreType;

use crate::chars::mana_value;
use crate::effects::stickers::{StickerKind, sticker_kind};
use crate::lower::{Lower, Lowered};
use crate::rules::{Amount, Cmp, CounterKind, Defined, Face, Filter, KwSet, Zone};
use crate::state::{Attack, CardId, Ctx, Game, Obj, PlayerId, Snap, Target};

#[derive(Clone, Debug, PartialEq)]
pub enum Fact {
    /// One of these is attached to it.
    AttachedBy(Defined),
    AttackingBattle,
    AttackedBattle,
    /// Its controller has not controlled it since the turn began.
    New,
    /// It cannot be tapped for its own abilities because of that.
    Sick,
    Monstrous,
    Renowned,
    EnchantedByAny(Filter),
    /// Both doors of this Room are open.
    FullyUnlocked,
    /// Such counters can be put on it.
    Accepts(CounterKind),
    ExiledByYou,
    /// It has a creature type that was noted for the source.
    Noted,
    /// Nothing keeps it from being turned face up.
    CanTurnUp,
    Never,
    BlockedThisTurn,
    SameController(Defined),
    /// The creature card that went to its owner's graveyard last.
    TopCreature,
    Goaded,
    /// It has a name chosen for the source.
    Named,
    /// `inRealZone` of a card that Java has itself, and not a copy of: where it is now, or else where it went first
    /// when it left. What targets, remembers or triggered something is such a card.
    Really(Zone),
    /// `inRealZone` of a copy that Java made earlier (`CardCopyService.getLKICopy`), which says where the card was then.
    WasReally(Zone),
    DealtDamage,
    DealtDamageToYou,
    AttackingAlone,
    /// Dealt more damage this turn than it took to destroy it.
    DealtExcess,
    /// It entered under the control of one of these.
    EnteredUnder(Defined),
    /// The spell it was is one of these.
    CastAs(crate::watched::SpellFilter),
    /// Its mana value is of the kind that was chosen for the source, or of the other one.
    ChosenParity(bool),
    /// These two are about players.
    LostLife,
    Criminal,
    DealtDamageThisTurn,
    /// Has a sticker, of this kind if that matters.
    Stickered(Option<StickerKind>),
    /// Damaged this turn by one of these.
    DamagedBy(Defined),
    /// The same by something like this.
    DamagedBySuch(Filter),
    AttackedThisTurn,
    /// In the last turn of its controller.
    AttackedLastTurn,
    /// It could be attached to the source.
    FitsSource,
    AttackingYou,
    /// Or a planeswalker that the player controls.
    AttackingYouOrPlaneswalker,
    /// Nothing that the source remembers has a greater mana value.
    GreatestRemembered,
    Blocked,
    Unblocked,
    /// Blocking one of these.
    Blocking(Defined),
    BlockedBySource,
    /// Also if the source is gone now.
    WasBlockedBySource,
    /// Has counters, is equipped, or is enchanted by its controller.
    Modified,
    EqualSize,
    /// Its toughness is greater than its power.
    Tough,
    /// It has no abilities at all.
    Vanilla,
    /// Its controller is being attacked.
    Defending,
    /// It was declared as an attacker in this combat.
    AttackedThisCombat,
    BlockedThisCombat,
    /// Something like this blocked it this turn, or was blocked by it.
    Blocks {
        by_it: bool,
        what: Filter,
    },
    /// It and the source are, or were, the same spell.
    SameSpell,
    /// Attacking one of these.
    Attacking(Defined),
    /// It was exiled with the source until it left exile.
    WasExiledWithSource,
    /// It has a keyword that starts like this.
    Keyword(String),
    /// About players: nobody has more life.
    MostLife,
    /// About players: how many such cards they have there.
    Holds {
        zone: Zone,
        what: Filter,
        cmp: Cmp,
        n: Amount,
    },
    MostCardsInHand,
    /// About players: how much more or less they have than another one.
    Compared {
        what: Owned,
        than: Defined,
        cmp: Cmp,
        by: i32,
    },
    /// About players: something like this dealt combat damage to them this turn, so often.
    HitBy {
        by: Filter,
        cmp: Cmp,
        n: Amount,
    },
    /// About players: the source attacked them this turn.
    AttackedBySource,
    CreatedToken,
    /// About players: what is counted of them compares so with this. Java: `Condition` in `PlayerProperty`.
    PlayerIs {
        what: crate::rules::PlayerTrait,
        cmp: Cmp,
        to: Amount,
    },
    /// It dealt combat damage this turn to something like this.
    Hit(Filter),
    /// It dealt combat damage to something in this combat.
    HitThisCombat,
    /// About players: one of these dealt them combat damage in this combat.
    HitThisCombatBy(Defined),
    /// About players: an opponent of all of these.
    OpponentOf(Defined),
    /// Has one of these creature types.
    HasAny(&'static [&'static str]),
    Extreme {
        greatest: bool,
        power: bool,
        among: Option<Defined>,
    },
}

/// What players can have more or less of.
#[derive(Clone, Debug, PartialEq)]
pub enum Owned {
    Life,
    Hand,
    /// Cards of this type in their part of a zone.
    Cards(Zone, Filter),
}

impl Lower<'_> {
    /// `withMoreLandsThanYou`, `hasFewerCreaturesInPlayThanYou`. Java: `PlayerProperty`.
    pub(crate) fn compared(self, name: &str) -> Lowered<Option<Fact>> {
        let (cmp, rest) = if let Some(rest) = name.strip_prefix("withMore").or_else(|| name.strip_prefix("hasMore")) {
            (Cmp::Ge, rest)
        } else if let Some(rest) = name.strip_prefix("withAtLeast") {
            (Cmp::Ge, rest)
        } else if let Some(rest) = name.strip_prefix("hasFewer") {
            (Cmp::Lt, rest)
        } else {
            return Ok(None);
        };
        let (what, than) = rest.split_once("Than").unwrap_or((rest, "You"));
        let (what, by) = match what.split_once("More") {
            Some((n, what)) => (what, n.parse().map_err(|_| format!("filter player {name}"))?),
            None => (what, i32::from(cmp == Cmp::Ge)),
        };
        let what = match what {
            "Life" => Owned::Life,
            "CardsInHand" => Owned::Hand,
            _ => {
                let (kind, zone) = match what.split_once("sIn") {
                    Some((kind, "Yard")) => (kind, Zone::Graveyard),
                    Some((kind, "Play")) => (kind, Zone::Battlefield),
                    None => (what.strip_suffix('s').unwrap_or(what), Zone::Battlefield),
                    Some(_) => return Err(format!("filter player {name}")),
                };
                Owned::Cards(zone, self.filter(kind)?)
            }
        };
        Ok(Some(Fact::Compared { what, than: self.defined(than)?, cmp, by }))
    }

    /// `None` if it is not one of these.
    pub(crate) fn fact(self, name: &str) -> Lowered<Option<Fact>> {
        const OUTLAWS: &[&str] = &["Assassin", "Mercenary", "Pirate", "Rogue", "Warlock"];
        const PARTY: &[&str] = &["Cleric", "Rogue", "Warrior", "Wizard"];
        let of = |text: &str| self.defined(text.trim());
        Ok(Some(match name {
            "firstTurnControlled" => Fact::New,
            "isAbilitySick" => Fact::Sick,
            "dealtDamageThisTurn" => Fact::DealtDamage,
            "dealtDamageToYouThisTurn" => Fact::DealtDamageToYou,
            "attackingAlone" => Fact::AttackingAlone,
            "wasDealtExcessDamageThisTurn" => Fact::DealtExcess,
            _ if name.starts_with("EnteredUnder ") => Fact::EnteredUnder(of(&name["EnteredUnder ".len()..])?),
            _ if name.starts_with("CastSa ") => Fact::CastAs(self.spell_filter(&name["CastSa ".len()..])?),
            "NamedCard" => Fact::Named,
            "NotedType" => Fact::Noted,
            "canBeTurnedFaceUp" => Fact::CanTurnUp,
            // nobody takes notes in a draft that did not happen
            _ if name.starts_with("NotedName") => Fact::Never,
            "FullyUnlocked" => Fact::FullyUnlocked,
            "ExiledByYou" => Fact::ExiledByYou,
            _ if name.starts_with("canReceiveCounters ") => {
                Fact::Accepts(crate::lower::counter_kind(name["canReceiveCounters ".len()..].trim())?)
            }
            // Java looks for such cards on the battlefield and whether one of them is attached
            _ if name.starts_with("AttachedByValid ") => {
                Fact::EnchantedByAny(self.filter(&name["AttachedByValid ".len()..])?)
            }
            "IsGoaded" => Fact::Goaded,
            "blockedThisTurn" => Fact::BlockedThisTurn,
            "TopGraveyardCreature" => Fact::TopCreature,
            "sharesControllerWith" => Fact::SameController(Defined::Source),
            "IsMonstrous" => Fact::Monstrous,
            "IsRenowned" => Fact::Renowned,
            "wasDealtDamageThisTurn" => Fact::DealtDamageThisTurn,
            "attackedThisTurn" => Fact::AttackedThisTurn,
            "attackedLastTurn" => Fact::AttackedLastTurn,
            "CanEnchantSource" => Fact::FitsSource,
            "attackingYou" => Fact::AttackingYou,
            // Java keeps what has left by its number and its time, and what it has become has another time
            // (`Game.getChangeZoneLKIInfo`). So the second does not find more than the first.
            "attackingYouOrYourPW" | "attackingYouOrYourPWLKI" => Fact::AttackingYouOrPlaneswalker,
            "greatestRememberedCMC" => Fact::GreatestRemembered,
            "attackingBattle" => Fact::AttackingBattle,
            "attackedBattleThisTurn" => Fact::AttackedBattle,
            "blocked" => Fact::Blocked,
            "unblocked" => Fact::Unblocked,
            "blockedBySource" => Fact::BlockedBySource,
            "blockedBySourceLKI" => Fact::WasBlockedBySource,
            "blockingSource" => Fact::Blocking(Defined::Source),
            "modified" => Fact::Modified,
            "stickered" => Fact::Stickered(None),
            "equalPT" => Fact::EqualSize,
            "NoAbilities" => Fact::Vanilla,
            "DefendingPlayerCtrl" => Fact::Defending,
            "attackedThisCombat" => Fact::AttackedThisCombat,
            "blockedThisCombat" => Fact::BlockedThisCombat,
            "CastSaSource" => Fact::SameSpell,
            "powerLTtoughness" => Fact::Tough,
            "ExiledWithSourceLKI" => Fact::WasExiledWithSource,
            "Outlaw" => Fact::HasAny(OUTLAWS),
            "Party" => Fact::HasAny(PARTY),
            _ => {
                let keyword = name.strip_prefix("with").or_else(|| name.strip_prefix("hasKeyword"));
                let keyword = keyword.filter(|k| rf_cards::Keyword::ALL.iter().any(|known| known.name() == *k));
                if let Some(k) = keyword {
                    Fact::Keyword(k.to_owned())
                } else if let Some(kind) = name.strip_prefix("stickeredWith ") {
                    Fact::Stickered(Some(sticker_kind(kind)?))
                } else if let Some(f) = name.strip_prefix("blockedValidThisTurn ") {
                    Fact::Blocks { by_it: true, what: self.filter(f)? }
                } else if let Some(f) = name.strip_prefix("blockedByValidThisTurn ") {
                    Fact::Blocks { by_it: false, what: self.filter(f)? }
                } else if name == "dealtCombatDamageThisCombat" {
                    Fact::HitThisCombat
                } else if let Some(f) = name.strip_prefix("dealtCombatDamageThisTurn ") {
                    Fact::Hit(self.filter(f)?)
                } else if let Some(d) = name.strip_prefix("attacking ") {
                    Fact::Attacking(of(d)?)
                } else if let Some(d) = name.strip_prefix("AttachedBy ").or_else(|| name.strip_prefix("EquippedBy ")) {
                    Fact::AttachedBy(of(d)?)
                } else if let Some(f) = name.strip_prefix("DamagedBy").filter(|d| !d.is_empty() && !d.starts_with(' '))
                {
                    Fact::DamagedBySuch(self.filter(&f.replace(';', ","))?)
                } else if let Some(d) = name.strip_prefix("DamagedBy") {
                    Fact::DamagedBy(if d.is_empty() { Defined::Source } else { of(d)? })
                } else if let Some(d) = name.strip_prefix("blocking").filter(|d| {
                    let others = ["Remembered", "Targeted", "Self", "Equipped", "Enchanted"];
                    ["Triggered", "Remembered", "Targeted", "Valid "].iter().any(|s| d.starts_with(s))
                        || others.contains(d)
                }) {
                    Fact::Blocking(of(d)?)
                } else if let Some(f) = name.strip_prefix("EnchantedBy ").filter(|f| f.starts_with("Aura")) {
                    Fact::EnchantedByAny(self.filter(f)?)
                } else if let Some(d) = name.strip_prefix("sharesControllerWith ") {
                    Fact::SameController(of(d)?)
                } else if let Some(z) = name.strip_prefix("inRealZone") {
                    let zone = crate::lower::zone(z.trim())?;
                    if self.of_copies { Fact::WasReally(zone) } else { Fact::Really(zone) }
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
    /// How much a player has of something.
    pub(crate) fn owned(&self, what: &Owned, p: PlayerId, ctx: &Ctx) -> i32 {
        match what {
            Owned::Life => self.player(p).life,
            Owned::Hand => self.player(p).hand.len() as i32,
            Owned::Cards(zone, f) => {
                let cards = self.cards_of_player(p, *zone).into_iter();
                cards.filter(|id| self.matches(f, &self.snap(*id), ctx)).count() as i32
            }
        }
    }

    pub(crate) fn fact_holds(&self, f: &Fact, card: &Snap, ctx: &Ctx) -> bool {
        let battle =
            |t: Target| matches!(t, Target::Card(o) if self.known(o).is_some_and(|s| s.types().is(CoreType::Battle)));
        let these = |d: &Defined| -> Vec<Obj> {
            // the source as it was when this was asked of it, not what became of it
            if *d == Defined::Source {
                return vec![ctx.source.obj];
            }
            let cards = self.defined(d, ctx, &[]).into_iter();
            cards.filter_map(|t| if let Target::Card(o) = t { Some(o) } else { None }).collect()
        };
        match f {
            Fact::AttachedBy(d) => {
                let on = |o: &Obj| self.known(*o).is_some_and(|s| s.attached_to == Some(card.obj.id));
                these(d).iter().any(on)
            }
            Fact::New => card.new,
            Fact::Sick => self.sick(card.obj.id),
            Fact::DealtExcess => self.excess_this_turn.iter().any(|(o, _)| *o == card.obj),
            Fact::EnteredUnder(d) => self.defined_players(d, ctx, &[]).contains(&card.entered_under),
            Fact::CastAs(f) => card.cast.is_some() && self.spell_matches(f, &self.spell_it_was(card), ctx),
            Fact::ChosenParity(same) => {
                let odd = mana_value(card) % 2 != 0;
                self.chosen(ctx).odd.is_some_and(|chosen| (chosen == odd) == *same)
            }
            Fact::LostLife
            | Fact::Criminal
            | Fact::MostLife
            | Fact::Holds { .. }
            | Fact::MostCardsInHand
            | Fact::OpponentOf(_)
            | Fact::Compared { .. }
            | Fact::HitBy { .. }
            | Fact::HitThisCombatBy(_)
            | Fact::PlayerIs { .. }
            | Fact::AttackedBySource => false,
            Fact::HitThisCombat => self.combat_damage_this_turn
                [self.combat_mark.min(self.combat_damage_this_turn.len())..]
                .iter()
                .any(|(s, ..)| s.obj == card.obj),
            Fact::CreatedToken => (card.token || self.card(card.obj.id).token_card) && card.cast.is_none(),
            Fact::Hit(f) => {
                let hits = self.combat_damage_this_turn.iter().filter(|(s, ..)| s.obj == card.obj);
                hits.into_iter().any(|(_, t, _)| self.target_matches(f, *t, ctx))
            }
            Fact::Tough => card.now.power < card.now.toughness,
            // Java: `Card.hasNoAbilities`
            Fact::Vanilla => {
                let r = &card.rules;
                card.now.kws == KwSet::EMPTY
                    && r.named.is_empty()
                    && r.statics.is_empty()
                    && r.replacements.is_empty()
                    && r.triggers.is_empty()
                    && r.activated.is_empty()
                    && r.enters.is_empty()
                    && r.ways.is_empty()
                    && r.spell.is_none()
            }
            Fact::Defending => {
                // Java: `Combat.isPlayerAttacked` wants an attacker that is still there
                let fights = |a: &Attack| {
                    self.on_battlefield(a.attacker) && self.defending_player(a.defender) == Some(card.controller)
                };
                self.combat.as_ref().is_some_and(|c| c.attacks.iter().any(fights))
            }
            Fact::AttackedThisCombat => self.combat.as_ref().is_some_and(|c| c.declared.contains(&card.obj)),
            Fact::BlockedThisCombat => self.combat.as_ref().is_some_and(|c| c.blocking.contains(&card.obj)),
            Fact::Blocks { by_it, what } => self.blocks_this_turn.iter().any(|[blocker, attacker]| {
                let (this, other) = if *by_it { (blocker, attacker) } else { (attacker, blocker) };
                let other = self.known(other.obj).unwrap_or_else(|| Arc::clone(other));
                this.obj == card.obj && self.matches(what, &other, ctx)
            }),
            // a spell that becomes a permanent has moved once since it was cast
            Fact::SameSpell => {
                let (a, b) = (card.obj, ctx.source.obj);
                a.id == b.id && card.cast.is_some() && ctx.source.cast.is_some() && a.stay.abs_diff(b.stay) <= 1
            }
            Fact::Attacking(d) => {
                let whom = self.defined(d, ctx, &[]);
                let attacks = self.combat.iter().flat_map(|c| &c.attacks);
                attacks.filter(|a| a.attacker == card.obj).any(|a| whom.contains(&a.defender))
            }
            Fact::WasExiledWithSource => {
                let last = self.card(card.obj.id).last.as_ref().filter(|s| s.zone == Zone::Exile);
                card.exiled_with.or_else(|| last.and_then(|s| s.exiled_with)) == Some(ctx.source.obj)
            }
            Fact::Keyword(k) => card.rules.named.iter().any(|n| n.name.starts_with(k.as_str())),
            Fact::Really(zone) => self.really_in(card.obj) == *zone,
            Fact::WasReally(zone) => card.zone == *zone,
            Fact::DealtDamage => self.damage_this_turn.iter().any(|(by, ..)| *by == card.obj),
            Fact::DealtDamageToYou => {
                self.damage_this_turn.iter().any(|(by, to, _)| *by == card.obj && *to == Target::Player(ctx.you))
            }
            Fact::AttackingAlone => {
                let attacks = self.combat.iter().flat_map(|c| &c.attacks);
                let left = attacks.filter(|a| self.is_current(a.attacker)).count();
                // Java asks how things were before whatever just left did
                let here = self.is_current(card.obj);
                let gone = || self.departed.iter().filter(|s| s.attacking && s.obj != card.obj).count();
                card.attacking && if here { left == 1 } else { left + gone() == 0 }
            }
            Fact::Named => self.chosen(ctx).names.iter().any(|n| card.rules.is_called(n)),
            Fact::Goaded => card.now.goaded_by != 0,
            Fact::EnchantedByAny(f) => {
                let on = if card.attachments.is_some() { card.attached.clone() } else { self.attached_to(card.obj.id) };
                on.into_iter().any(|id| self.matches(f, &self.look(id), ctx))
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
            Fact::Noted => self.chosen(ctx).noted_types.iter().any(|t| card.types().has_subtype(t)),
            Fact::CanTurnUp => self.can_turn_up(card.obj.id),
            Fact::Never => false,
            Fact::FullyUnlocked => card.types().has_subtype("Room") && card.rules.face == Face::Original,
            Fact::Accepts(kind) => self.can_have_counters(Target::Card(card.obj), kind),
            Fact::ExiledByYou => {
                self.is_current(card.obj) && self.card(card.obj.id).exiled_by == Some(ctx.source.controller)
            }
            Fact::Monstrous => card.monstrous,
            Fact::Renowned => card.renowned,
            Fact::DealtDamageThisTurn => !card.damaged_by.is_empty(),
            // Java: `Game.getCardState`. A token that has left is still what it was, anything else is not
            Fact::DamagedBy(d) => these(d).iter().any(|o| {
                let same = |by: &Obj| by == o || by.id == o.id && self.card(o.id).token;
                card.damaged_by.iter().any(same)
            }),
            Fact::DamagedBySuch(f) => {
                self.annals.damage.iter().any(|d| d.to == Target::Card(card.obj) && self.matches(f, &d.by, ctx))
            }
            Fact::AttackedLastTurn => {
                self.card(card.obj.id).attacked_last_turn_of.contains(&card.controller) && self.is_current(card.obj)
            }
            Fact::FitsSource => {
                let here = self.on_battlefield(ctx.source.obj);
                here && self.can_attach_for(ctx.you, card.obj.id, None, ctx.source.obj.id, false)
            }
            Fact::AttackedThisTurn => card.attacks_this_turn > 0,
            Fact::AttackingBattle => card.fight.defender.is_some_and(battle),
            Fact::AttackedBattle => self.attacked_this_turn.iter().any(|(s, whom)| s.obj == card.obj && battle(*whom)),
            Fact::AttackingYou => card.fight.defender == Some(Target::Player(ctx.you)),
            // Java: `Game.getChangeZoneLKIInfo` keeps what has left until the stack is empty
            Fact::AttackingYouOrPlaneswalker => {
                let attacks = self.combat.iter().flat_map(|c| &c.attacks);
                let mut own = attacks.filter(|a| a.attacker == card.obj && card.attacking);
                own.any(|a| match a.defender {
                    Target::Player(p) => p == ctx.you,
                    Target::Card(o) => {
                        self.known(o).is_some_and(|s| s.types().is(CoreType::Planeswalker) && s.controller == ctx.you)
                    }
                    Target::Ability(_) => false,
                })
            }
            Fact::GreatestRemembered => {
                let all = these(&Defined::Remembered);
                let value = |id: CardId| mana_value(&self.snap(id));
                let most = all.iter().map(|o| value(o.id)).max();
                all.iter().any(|o| o.id == card.obj.id) && Some(value(card.obj.id)) == most
            }
            Fact::Blocked => card.fight.blocked == Some(true),
            Fact::Unblocked => card.fight.blocked == Some(false),
            Fact::Blocking(d) => these(d).iter().any(|o| card.fight.blocks.contains(o)),
            // Java: `Combat.getBandOfAttacker` still finds an attacker that has left combat, even if it
            // has become another object since
            Fact::WasBlockedBySource => {
                let fights = self.combat.iter().flat_map(|c| &c.attacks).any(|a| a.attacker == card.obj);
                let by_it =
                    |[blocker, attacker]: &[Arc<Snap>; 2]| blocker.obj == ctx.source.obj && attacker.obj == card.obj;
                fights && self.blocks_this_turn.iter().any(by_it)
            }
            Fact::BlockedBySource => {
                let attacks = self.combat.iter().flat_map(|c| c.attacks.iter().chain(&c.removed));
                let source = ctx.source.obj;
                let still = |a: &crate::state::Attack| a.attacker.id == card.obj.id && a.blockers.contains(&source);
                card.fight.blocked_by.contains(&source) || self.on_battlefield(source) && { attacks }.any(still)
            }
            Fact::Modified => {
                let on = if card.attachments.is_some() { card.attached.clone() } else { self.attached_to(card.obj.id) };
                let modifies = |id: &crate::state::CardId| {
                    let (c, of) = (self.card(*id), |subtype| self.card(*id).rules.types.has_subtype(subtype));
                    of("Equipment") || of("Aura") && c.controller == card.controller
                };
                !card.counters.is_empty() || on.iter().any(modifies)
            }
            Fact::EqualSize => card.now.power == card.now.toughness,
            Fact::Stickered(kind) => card.stickers.iter().any(|s| kind.is_none_or(|k| k == s.sticker.kind)),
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
