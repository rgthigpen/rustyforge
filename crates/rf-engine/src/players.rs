//! Filters for players that few cards use. Java: `PlayerProperty`.

use crate::annals::PlayerDid;
use crate::lower::{Lower, Lowered, counter_kind, zone};
use crate::rules::{Amount, Cmp, CounterKind, Defined, Filter, Prop, Zone};
use crate::state::{Ctx, Game, PlayerId, Target};

#[derive(Clone, Debug, PartialEq)]
pub enum PlayerIs {
    Anyone,
    CardsIn {
        zone: Zone,
        card: Filter,
        cmp: Cmp,
        n: Amount,
    },
    Counters {
        kind: CounterKind,
        cmp: Cmp,
        n: Amount,
    },
    Did(PlayerDid),
    Speed(i32),
    /// Attacked by the source, or by anything, in this combat.
    AttackedBySource,
    Defending,
    MostLife,
    LeastLife,
    /// The first one with the most cards in hand, if anyone has any.
    MostInHand,
    /// Nobody controls more of these, or everybody else controls fewer.
    MostPermanents {
        of: Option<Filter>,
        alone: bool,
    },
    /// Targeted by the spell or ability that asks.
    Targeted,
    /// Remembered, or the controller of a card that is.
    RememberedSomehow,
    /// The player an amount is worked out for.
    Asked,
    /// Two players are never allies.
    Ally,
    /// Not one of these.
    OpponentOf(Defined),
    /// Has cast a spell this turn.
    Cast,
    LostLife(Cmp, Amount),
    /// One of these attacked the player this turn, under your control.
    WasAttackedBy(Filter),
    /// The most damage that one of your sources dealt this turn. Java does not look at the player.
    DamageOfOneSource(Cmp, Amount),
}

/// The name under which [`PlayerIs::Asked`] finds the player. Java puts a number into the script.
pub(crate) const ASKED: &str = "RelativePlayerUID";

impl Lower<'_> {
    /// `None` if it is not one of these.
    pub(crate) fn player_is(self, name: &str) -> Lowered<Option<Prop>> {
        let is = |p| Ok(Some(Prop::Player(Box::new(p))));
        if let Some(did) = self.player_did(name)? {
            return is(PlayerIs::Did(did));
        }
        if let Some(rest) = name.strip_prefix("HasCardsIn") {
            let parts: Vec<_> = rest.splitn(3, '_').collect();
            let [from, card, compare] = parts[..] else { return Ok(None) };
            let (cmp, n) = self.compare(compare)?;
            return is(PlayerIs::CardsIn { zone: zone(from)?, card: self.filter(card)?, cmp, n });
        }
        if let Some(rest) = name.strip_prefix("counters_") {
            let (compare, kind) = rest.split_once('_').ok_or_else(|| format!("filter player {name}"))?;
            let (cmp, n) = self.compare(compare)?;
            return is(PlayerIs::Counters { kind: counter_kind(&kind.to_uppercase())?, cmp, n });
        }
        if let Some(of) = name.strip_prefix("withMostType") {
            let (of, alone) = of.strip_suffix("Only").map_or((of, false), |of| (of, true));
            return is(PlayerIs::MostPermanents { of: Some(self.filter(of)?), alone });
        }
        if name.starts_with("Triggered") {
            return Ok(Some(Prop::Is(Box::new(self.defined(name)?))));
        }
        if let Some(who) = name.strip_prefix("OpponentOf ") {
            return is(PlayerIs::OpponentOf(self.defined(who)?));
        }
        if let Some(compare) = name.strip_prefix("LostLifeThisTurn ") {
            let (cmp, n) = self.compare(compare)?;
            return is(PlayerIs::LostLife(cmp, n));
        }
        if let Some(compare) = name.strip_prefix("damageDoneSingleSource ") {
            let (cmp, n) = self.compare(compare)?;
            return is(PlayerIs::DamageOfOneSource(cmp, n));
        }
        if let Some(of) = name.strip_prefix("wasAttackedThisTurnBy ") {
            return is(PlayerIs::WasAttackedBy(self.filter(of)?));
        }
        if let Some(kind) = name.strip_prefix("Condition Counters.") {
            let (cmp, n) = self.compare("GE1")?;
            let kind = if kind == "RAD" { crate::poison::rad() } else { counter_kind(kind)? };
            return is(PlayerIs::Counters { kind, cmp, n });
        }
        match name {
            // Java has no such property and takes that for something that is true, so anybody can use the ability
            // of Personal Incarnation
            "Owner" => is(PlayerIs::Anyone),
            "OriginalHostRemembered" => Ok(Some(Prop::Is(Box::new(Defined::OriginalHostRemembered)))),
            "castSpellThisTurn" => is(PlayerIs::Cast),
            "MaxSpeed" => is(PlayerIs::Speed(crate::designations::MAX)),
            "NoSpeed" => is(PlayerIs::Speed(0)),
            "attackedBySourceThisCombat" => is(PlayerIs::AttackedBySource),
            "Defending" => is(PlayerIs::Defending),
            "withMostLife" => is(PlayerIs::MostLife),
            "withLowestLife" => is(PlayerIs::LeastLife),
            "withMostCardsInHand" => is(PlayerIs::MostInHand),
            "withMostPermanentInPlay" => is(PlayerIs::MostPermanents { of: None, alone: true }),
            "targetedBy" => is(PlayerIs::Targeted),
            "IsRememberedOrController" => is(PlayerIs::RememberedSomehow),
            "PlayerUID_RelativePlayerUID" => is(PlayerIs::Asked),
            "Allies" => is(PlayerIs::Ally),
            "YourTeam" => Ok(Some(Prop::IsYou)),
            _ => Ok(None),
        }
    }
}

impl Game {
    pub(crate) fn player_is(&self, p: PlayerId, what: &PlayerIs, ctx: &Ctx) -> bool {
        match what {
            PlayerIs::CardsIn { zone, card, cmp, n } => {
                let mut cards = self.find(*zone, card, ctx);
                cards.retain(|id| self.holder(*id) == p);
                cmp.test(cards.len() as i32, self.amount(n, ctx, &[]))
            }
            PlayerIs::Counters { kind, cmp, n } => {
                cmp.test(self.count_on(Target::Player(p), kind), self.amount(n, ctx, &[]))
            }
            PlayerIs::Anyone => true,
            PlayerIs::Did(did) => self.player_did(p, did, ctx),
            PlayerIs::Speed(n) => self.player(p).standing.speed == *n,
            PlayerIs::AttackedBySource => {
                let attacks = self.combat.iter().flat_map(|c| &c.attacks);
                let mut own = attacks.filter(|a| a.attacker == ctx.source.obj);
                own.any(|a| self.defending_player(a.defender) == Some(p))
            }
            PlayerIs::Defending => {
                // the player themselves, and not a planeswalker of theirs
                let attacks = self.combat.iter().flat_map(|c| &c.attacks);
                let mut here = attacks.filter(|a| self.on_battlefield(a.attacker));
                here.any(|a| a.defender == Target::Player(p))
            }
            PlayerIs::MostLife => self.alive().iter().all(|q| self.player(*q).life <= self.player(p).life),
            PlayerIs::LeastLife => self.alive().iter().all(|q| self.player(*q).life >= self.player(p).life),
            PlayerIs::MostInHand => {
                let mut first = None;
                let mut most = 0;
                for q in self.alive() {
                    if self.player(q).hand.len() > most {
                        (first, most) = (Some(q), self.player(q).hand.len());
                    }
                }
                first == Some(p)
            }
            PlayerIs::MostPermanents { of, alone } => {
                let count = |q: PlayerId| {
                    let own = self.battlefield.iter().filter(|id| self.card(**id).controller == q);
                    own.filter(|id| of.as_ref().is_none_or(|f| self.matches(f, &self.look(**id), ctx))).count()
                };
                let own = count(p);
                self.alive()
                    .into_iter()
                    .filter(|q| *q != p)
                    .all(|q| if *alone { count(q) < own } else { count(q) <= own })
            }
            PlayerIs::Targeted => ctx.targets.contains(&Target::Player(p)),
            PlayerIs::RememberedSomehow => self.defined(&Defined::Remembered, ctx, &[]).into_iter().any(|t| match t {
                Target::Player(q) => q == p,
                Target::Ability(_) => false,
                Target::Card(o) => self.known(o).is_some_and(|s| s.controller == p),
            }),
            PlayerIs::Asked => ctx.vars.iter().any(|(name, n)| name == ASKED && *n == i32::from(p.0)),
            PlayerIs::Ally => false,
            PlayerIs::Cast => self.cast_this_turn.iter().any(|s| s.controller == p),
            PlayerIs::LostLife(cmp, n) => cmp.test(self.player(p).life_lost, self.amount(n, ctx, &[])),
            PlayerIs::WasAttackedBy(f) => {
                let mut own = self.attacked_this_turn.iter().filter(|(s, _)| s.controller == ctx.you);
                own.any(|(s, whom)| *whom == Target::Player(p) && self.matches(f, s, ctx))
            }
            PlayerIs::DamageOfOneSource(cmp, n) => cmp.test(self.most_of_one_source(ctx.you), self.amount(n, ctx, &[])),
            PlayerIs::OpponentOf(d) => !self.defined_players(d, ctx, &[]).contains(&p),
        }
    }

    /// In whose zone a card is, which is its controller on the battlefield and the stack.
    fn holder(&self, id: crate::state::CardId) -> PlayerId {
        let card = self.card(id);
        if matches!(card.zone, Zone::Battlefield | Zone::Stack) { card.controller } else { card.owner }
    }
}
