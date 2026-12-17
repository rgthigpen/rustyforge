//! What has happened so far: this turn, in the turn before and in the whole game, and the counts and
//! player filters that ask about it.

use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::expr::Expr;

use crate::cost::{Bill, Of};
use crate::lower::{Lower, Lowered, zone};
use crate::rules::{Activated, Amount, Cmp, CounterKind, Defined, Filter, SaFilter, Zone};
use crate::state::{CardId, Ctx, Game, MoveNote, Obj, PlayerId, Snap, Step, Target};

/// Damage that one source dealt to one thing.
#[derive(Clone, Debug)]
pub struct Dealt {
    pub by: Arc<Snap>,
    pub to: Target,
    pub snap: Option<Arc<Snap>>,
    pub n: i32,
    pub combat: bool,
}

#[derive(Clone, Debug)]
pub struct Used {
    pub ability: Arc<Activated>,
    pub source: Arc<Snap>,
    pub by: PlayerId,
    pub targets: Vec<Target>,
}

/// Java: `Player.triggerElementalBend`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bend {
    Air,
    Earth,
    Fire,
    Water,
}

#[derive(Clone, Debug, Default)]
pub struct PlayerPast {
    /// Damage taken in the turn before: all of it, and combat damage alone.
    pub hurt_last_turn: (i32, i32),
    pub life_lost_last_turn: i32,
    /// Life as the turn began.
    pub life: i32,
    /// Cards in hand as the turn began.
    pub hand: usize,
    /// Untapped lands as the player's own turn began.
    pub surge_lands: i32,
    pub tapped_land: bool,
    /// How the player has bent in this turn.
    pub bends: Vec<Bend>,
    /// Since the end of the player's own last turn, and during someone else's.
    pub combat_damage_since: bool,
    /// Whom the player attacked in their own last turn.
    pub attacked: Vec<PlayerId>,
    pub spells_ever: i32,
    pub extra_turns: i32,
    pub rolls: Vec<i32>,
    /// Dice thrown, which is more than results if some of them were ignored.
    pub dice: i32,
    pub flips: i32,
    pub searches: i32,
    pub dilemmas: i32,
    pub explored: i32,
    /// The card drawn last, however long ago.
    pub last_drawn: Option<CardId>,
    /// The last turn of the player that is over.
    pub last_turn: u32,
    /// Cards in the library as the game began.
    pub library: i32,
    pub lands: Vec<Arc<Snap>>,
    /// Spells cast since the player's last turn began, without those of this turn.
    pub since_last_turn: Vec<Arc<Snap>>,
}

#[derive(Clone, Debug, Default)]
pub struct Annals {
    pub damage: Vec<Dealt>,
    /// What has dealt damage to whom in this game.
    pub ever_hit: Vec<(Obj, PlayerId)>,
    /// The same for permanents.
    pub ever_hurt: Vec<(Obj, Obj)>,
    pub players: Vec<PlayerPast>,
    /// Counters removed this turn.
    pub removed: Vec<(CounterKind, Target, Option<Arc<Snap>>, i32)>,
    pub used: Vec<Used>,
    /// Who has investigated this turn, once for each time.
    pub investigated: Vec<PlayerId>,
    /// Whether this is an extra turn.
    pub extra_turn: bool,
    pub upkeeps: i32,
    pub ends: i32,
    /// The most different sources that the stack has held at the same time this turn.
    pub most_sources: i32,
    /// Cards that changed zones in the turn before.
    pub moves: Vec<MoveNote>,
    /// What has dealt damage, and whether that was combat damage.
    pub dealers: Vec<(Obj, bool)>,
    /// What was exerted, has fought and was drawn this turn.
    pub exerted: Vec<Obj>,
    pub fought: Vec<Obj>,
    pub drawn: Vec<Obj>,
    /// How often each creature has attacked in this game.
    pub attacks: Vec<(Obj, i32)>,
    pub regenerated: Vec<Obj>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    Sum,
    Most,
    /// How many sources dealt any.
    Sources,
}

/// Java: the parts of `AbilityUtils.xCount` that look back.
#[derive(Clone, Debug, PartialEq)]
pub enum Past {
    /// Damage dealt this turn, for each source.
    Damage {
        combat: Option<bool>,
        by: Filter,
        to: Filter,
        fold: Fold,
    },
    /// The most that one source dealt to one thing at once.
    GreatestHit,
    /// The most that an opponent was dealt.
    MostToOpponent,
    /// The most combat damage that a player was dealt.
    MostCombat,
    /// What such sources dealt to the source of this, or to some other card.
    Taken {
        of: Defined,
        by: Option<Filter>,
    },
    ExtraTurns,
    /// Whether this is an extra turn.
    ExtraTurn,
    Upkeeps,
    Ends,
    Searches(Defined),
    Removed {
        kind: CounterKind,
        from: Filter,
    },
    Used(SaFilter),
    /// Creatures you attacked with this turn.
    Attackers(Filter),
    EnteredLastTurn {
        to: Zone,
        from: Option<Zone>,
        card: Filter,
    },
    CastSinceLastTurn(Filter),
    SpellsEver,
    Dice,
    Rolled(Amount),
    Flips,
    Dilemmas,
    MostSources,
    Library,
}

/// The same for a player. Java: `AbilityUtils.playerXProperty`.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerPastStat {
    LifeLostLastTurn,
    LifeAtTurnStart,
    /// Damage dealt this turn to the player, or to the player's opponents.
    Damage,
    DamageToOpponents,
    NonCombatDamage,
    CombatDamageSinceTurn,
    Spells,
    Library,
    SurgeLands,
    StartingLife,
    /// Basic land types among the player's lands.
    Domain,
    /// Types of permanents that the player has sacrificed this turn.
    SacrificedTypes,
    Explored,
    Lands(Filter),
}

/// Java: the parts of `PlayerProperty` that look back.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerDid {
    /// Was dealt that much damage this turn by such sources, as the player sees them, or by this one.
    Hurt {
        combat: Option<bool>,
        by: HurtBy,
        cmp: Cmp,
        n: Amount,
    },
    HurtLastTurn {
        combat: Option<bool>,
    },
    /// Was dealt damage in this game by one of these.
    EverHurt(Defined),
    /// Something of this type that you control, this turn.
    AttackedYours(CoreType),
    AttackedYou {
        last_turn: bool,
    },
    Attacked,
    HadCards,
    TappedLand,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HurtBy {
    Anything,
    Such(Filter),
    /// How much this source dealt, or how often it did.
    Source {
        times: bool,
    },
}

/// `CombatDamage` and `NonCombatDamage` in a name, if it is about either.
fn about_combat(name: &str) -> Option<bool> {
    name.contains("CombatDamage").then(|| !name.contains("NonCombat"))
}

impl Lower<'_> {
    /// `None` if this count does not look back.
    pub(crate) fn past(self, e: &Expr) -> Lowered<Option<Past>> {
        let body = e.body.trim();
        let missing = || format!("count {}", e.head());
        let (word, rest) = body.split_once(' ').unwrap_or((body, ""));
        if let Some(of) = e.source.strip_suffix("LKICopy").or(Some(&e.source)).filter(|s| *s != "Count") {
            let by = match word {
                "TotalDamageThisTurn" => Some(self.filter(rest)?),
                "TotalDamageReceivedThisTurn" => None,
                _ => return Ok(None),
            };
            // what has triggered is counted as it was then, not as what it has become
            let of = match self.defined(of)? {
                Defined::Now(of) => *of,
                of => of,
            };
            return Ok(Some(Past::Taken { of, by }));
        }
        let (name, argument) = body.split_once('_').unwrap_or((body, ""));
        Ok(Some(match (word, name) {
            (
                "DamageThisTurn"
                | "CombatDamageThisTurn"
                | "NonCombatDamageThisTurn"
                | "NumDamageThisTurn"
                | "MaxDamageThisTurn",
                _,
            ) => {
                let (by, to) = rest.split_once(' ').ok_or_else(missing)?;
                let fold = match word {
                    _ if word.contains("Max") => Fold::Most,
                    _ if word.starts_with("Num") => Fold::Sources,
                    _ => Fold::Sum,
                };
                Past::Damage { combat: about_combat(word), by: self.filter(by)?, to: self.filter(to)?, fold }
            }
            ("SingleMaxDamageThisTurn", _) => Past::GreatestHit,
            ("MaxOppDamageThisTurn", _) => Past::MostToOpponent,
            ("MaxCombatDamageThisTurn", _) => Past::MostCombat,
            ("TotalDamageThisTurn", _) => Past::Taken { of: Defined::Source, by: Some(self.filter(rest)?) },
            ("YourExtraTurns", _) => Past::ExtraTurns,
            ("FinishedUpkeepsThisTurn", _) => Past::Upkeeps,
            ("FinishedEndOfTurnsThisTurn", _) => Past::Ends,
            ("CountersRemovedThisTurn", _) => {
                let (kind, from) = rest.split_once(' ').ok_or_else(missing)?;
                // Java: `Game.addCounterRemovedThisTurn` keeps a copy
                let from = self.of_copies().filter(from)?;
                Past::Removed { kind: crate::lower::any_counter_kind(kind)?, from }
            }
            ("CreaturesAttackedThisTurn", _) => Past::Attackers(self.filter(rest)?),
            ("YouCastThisGame", _) => Past::SpellsEver,
            ("YouRollThisTurn", _) => Past::Dice,
            ("YouFlipThisTurn", _) => Past::Flips,
            ("YouFaceDilemmaThisTurn", _) => Past::Dilemmas,
            ("MaxDistinctOnStack", _) => Past::MostSources,
            ("YourStartingLibrarySize", _) => Past::Library,
            (_, "ThisTurnActivated") => Past::Used(self.sa_filter(argument)?),
            (_, "CastSinceBeginningOfYourLastTurn") => Past::CastSinceLastTurn(self.filter(argument)?),
            (_, "LastTurnEntered") => {
                let (to, card) = argument.split_once('_').ok_or_else(missing)?;
                let (from, card) = match card.strip_prefix("from_").and_then(|rest| rest.split_once('_')) {
                    Some((from, card)) => (Some(zone(from)?), card),
                    None => (None, card),
                };
                Past::EnteredLastTurn { to: zone(to)?, from, card: self.filter(card)? }
            }
            _ => {
                if let Some(who) = body.strip_prefix("SearchedLibrary.") {
                    Past::Searches(self.defined(who)?)
                } else if let Some(n) = body.strip_prefix("YouRolledThisTurn") {
                    Past::Rolled(self.amount(n)?)
                } else {
                    return Ok(None);
                }
            }
        }))
    }

    /// `None` if it is not one of these. `single` if each player is asked, and they are not just added up.
    pub(crate) fn player_past(self, text: &str, single: bool) -> Lowered<Option<PlayerPastStat>> {
        Ok(Some(match text {
            "LifeLostLastTurn" => PlayerPastStat::LifeLostLastTurn,
            "LifeStartedThisTurnWith" => PlayerPastStat::LifeAtTurnStart,
            // Java only knows this one for all of the players together
            "DamageThisTurn" if !single => PlayerPastStat::Damage,
            "DamageToOppsThisTurn" => PlayerPastStat::DamageToOpponents,
            "NonCombatDamageDealtThisTurn" => PlayerPastStat::NonCombatDamage,
            "BeenDealtCombatDamageSinceLastTurn" => PlayerPastStat::CombatDamageSinceTurn,
            "SpellsCastThisTurn" => PlayerPastStat::Spells,
            "StartingLibrarySize" => PlayerPastStat::Library,
            "NumPowerSurgeLands" => PlayerPastStat::SurgeLands,
            "StartingLife" => PlayerPastStat::StartingLife,
            "DomainPlayer" => PlayerPastStat::Domain,
            "SacrificedPermanentTypesThisTurn" => PlayerPastStat::SacrificedTypes,
            "ExploredThisTurn" => PlayerPastStat::Explored,
            _ => match text.strip_prefix("LandsPlayed ") {
                // Java: `Player.playLand` keeps a copy from before the land moves
                Some(which) => PlayerPastStat::Lands(self.of_copies().filter(which)?),
                None => return Ok(None),
            },
        }))
    }

    /// `None` if it is another property of a player.
    pub(crate) fn player_did(self, name: &str) -> Lowered<Option<PlayerDid>> {
        if let Some(who) = name.strip_prefix("wasDealtDamageThisGameBy ") {
            return Ok(Some(PlayerDid::EverHurt(self.defined(who)?)));
        }
        if name.starts_with("wasDealt") && !name.contains("ThisCombat") {
            let combat = about_combat(name);
            if name.contains("LastTurn") {
                return Ok(Some(PlayerDid::HurtLastTurn { combat }));
            }
            let mut words = name.split(' ');
            let first = words.next().unwrap_or_default();
            let by = if first.contains("BySource") {
                HurtBy::Source { times: first.contains("SourceTimes") }
            } else if first.ends_with("ThisTurnBy") {
                HurtBy::Such(self.filter(words.next().ok_or_else(|| format!("filter player {first}"))?)?)
            } else {
                HurtBy::Anything
            };
            let (cmp, n) = self.compare(words.next().unwrap_or("GE1"))?;
            return Ok(Some(PlayerDid::Hurt { combat, by, cmp, n }));
        }
        Ok(Some(match name {
            "attackedYouTheirLastTurn" => PlayerDid::AttackedYou { last_turn: true },
            "attackedYouTheirCurrentTurn" => PlayerDid::AttackedYou { last_turn: false },
            _ if name.starts_with("attackedYouCtrlTheirCurrentTurn_") => {
                let kind = name.rsplit('_').next().unwrap_or_default();
                PlayerDid::AttackedYours(CoreType::from_script(kind).ok_or_else(|| format!("filter player {name}"))?)
            }
            "attackedWithCreaturesThisTurn" => PlayerDid::Attacked,
            "CardsInHandAtBeginningOfTurn" => PlayerDid::HadCards,
            "TappedLandForManaThisTurn" => PlayerDid::TappedLand,
            _ => return Ok(None),
        }))
    }
}

/// The damage that each source dealt, in the order they first did.
fn by_source<'a>(hits: impl Iterator<Item = &'a Dealt>) -> Vec<i32> {
    let mut sums: Vec<(Obj, i32)> = Vec::new();
    for hit in hits {
        match sums.iter_mut().find(|(o, _)| *o == hit.by.obj) {
            Some((_, n)) => *n += hit.n,
            None => sums.push((hit.by.obj, hit.n)),
        }
    }
    sums.into_iter().map(|(_, n)| n).collect()
}

impl Game {
    pub(crate) fn past_of(&self, p: PlayerId) -> &PlayerPast {
        &self.annals.players[usize::from(p.0)]
    }

    pub(crate) fn past_mut(&mut self, p: PlayerId) -> &mut PlayerPast {
        &mut self.annals.players[usize::from(p.0)]
    }

    /// Java: `Player.onCleanupPhase` for the turn that is over, and what `PhaseHandler` notes as a turn
    /// begins.
    pub(crate) fn close_annals(&mut self, next: PlayerId) {
        let ended = self.last_active;
        let turn = self.turn.saturating_sub(1);
        let hits = std::mem::take(&mut self.annals.damage);
        let cast = self.cast_this_turn.clone();
        for p in self.alive() {
            let taken = |combat: bool| -> i32 {
                let own = hits.iter().filter(|h| h.to == Target::Player(p) && (h.combat || !combat));
                own.map(|h| h.n).sum()
            };
            let hurt = (taken(false), taken(true));
            let (hand, lost) = (self.player(p).hand.len(), self.player(p).life_lost);
            let library = self.player(p).library.len() + hand;
            let life = self.player(p).life;
            let mut attacked: Vec<PlayerId> = Vec::new();
            for (by, to) in &self.attacked_this_turn {
                if let Target::Player(to) = to
                    && by.controller == p
                    && !attacked.contains(to)
                {
                    attacked.push(*to);
                }
            }
            let past = self.past_mut(p);
            if ended.is_none() {
                past.library = library as i32;
            }
            (past.hurt_last_turn, past.hand, past.life_lost_last_turn) = (hurt, hand, lost);
            past.life = life;
            past.tapped_land = false;
            past.bends.clear();
            past.rolls.clear();
            past.lands.clear();
            (past.dice, past.flips, past.searches, past.dilemmas, past.explored) = (0, 0, 0, 0, 0);
            if ended == Some(p) {
                past.combat_damage_since = false;
                past.attacked = attacked;
                past.last_turn = turn;
                past.since_last_turn.clear();
            }
            past.since_last_turn.extend(cast.iter().cloned());
        }
        self.annals.removed.clear();
        self.annals.exerted.clear();
        self.annals.fought.clear();
        self.annals.regenerated.clear();
        self.annals.drawn.clear();
        self.monarch_before = self.monarch;
        self.annals.used.clear();
        self.annals.investigated.clear();
        (self.annals.upkeeps, self.annals.ends, self.annals.most_sources) = (0, 0, 0);
        self.annals.moves.clone_from(&self.moves);
        let lands = self.battlefield.iter().map(|id| self.card(*id));
        let lands = lands.filter(|c| c.controller == next && !c.tapped && c.rules.is(CoreType::Land));
        let lands = lands.count() as i32;
        let extra = i32::from(self.annals.extra_turn);
        let past = self.past_mut(next);
        past.surge_lands = lands;
        past.extra_turns += extra;
    }

    /// Java: `CardDamageHistory.registerDamage`.
    pub(crate) fn note_damage(&mut self, hit: Dealt) {
        if let Target::Player(p) = hit.to {
            if !self.annals.ever_hit.contains(&(hit.by.obj, p)) {
                self.annals.ever_hit.push((hit.by.obj, p));
            }
            let elsewhere = self.active != p && self.player(p).turns > 0;
            self.past_mut(p).combat_damage_since |= hit.combat && elsewhere;
        }
        if let Target::Card(o) = hit.to
            && !self.annals.ever_hurt.contains(&(hit.by.obj, o))
        {
            self.annals.ever_hurt.push((hit.by.obj, o));
        }
        let dealer = (hit.by.obj, hit.combat);
        if !self.annals.dealers.contains(&dealer) {
            self.annals.dealers.push(dealer);
        }
        self.annals.damage.push(hit);
    }

    /// Java: `MagicStack.push`, where every spell counts, and abilities once for each card they are from.
    pub(crate) fn note_stack(&mut self) {
        // what resolves is still there
        let all = self.stack.iter().chain(self.resolving_item.as_deref());
        let (spells, abilities): (Vec<_>, Vec<_>) = all.partition(|item| item.spell.is_some());
        let mut sources: Vec<CardId> = abilities.iter().map(|item| item.ctx.source.obj.id).collect();
        sources.sort_unstable();
        sources.dedup();
        self.annals.most_sources = self.annals.most_sources.max((spells.len() + sources.len()) as i32);
    }

    fn damage_to(&self, p: PlayerId, combat: Option<bool>) -> i32 {
        let hits = self.annals.damage.iter().filter(|h| h.to == Target::Player(p));
        hits.filter(|h| combat.is_none_or(|c| c == h.combat)).map(|h| h.n).sum()
    }

    pub(crate) fn past_value(&self, past: &Past, ctx: &Ctx, steps: &[Step]) -> i32 {
        let you = self.past_of(ctx.you);
        match past {
            Past::Damage { combat, by, to, fold } => {
                let hits = self.annals.damage.iter().filter(|h| {
                    let hit = match (h.to, &h.snap) {
                        (Target::Player(p), _) => self.player_matches(to, p, ctx),
                        (_, Some(snap)) => self.matches(to, snap, ctx),
                        _ => false,
                    };
                    hit && combat.is_none_or(|c| c == h.combat) && self.matches(by, &h.by, ctx)
                });
                let sums = by_source(hits);
                match fold {
                    Fold::Sum => sums.iter().sum(),
                    Fold::Most => sums.into_iter().max().unwrap_or(0),
                    Fold::Sources => sums.len() as i32,
                }
            }
            Past::GreatestHit => self.annals.damage.iter().map(|h| h.n).max().unwrap_or(0),
            Past::MostToOpponent => {
                self.opponents(ctx.you).into_iter().map(|p| self.damage_to(p, None)).max().unwrap_or(0)
            }
            Past::MostCombat => self.alive().into_iter().map(|p| self.damage_to(p, Some(true))).max().unwrap_or(0),
            Past::Taken { of, by } => {
                let cards = self.as_they_were(of, ctx, steps);
                let hits = self.annals.damage.iter().filter(|h| {
                    cards.iter().any(|c| h.to == Target::Card(c.obj))
                        && by.as_ref().is_none_or(|f| self.matches(f, &h.by, ctx))
                });
                hits.map(|h| h.n).sum()
            }
            Past::ExtraTurns => you.extra_turns,
            Past::ExtraTurn => i32::from(self.annals.extra_turn),
            Past::Upkeeps => self.annals.upkeeps - i32::from(self.phase == crate::rules::Phase::Upkeep),
            Past::Ends => self.annals.ends - i32::from(self.phase == crate::rules::Phase::End),
            Past::Searches(who) => {
                self.defined_players(who, ctx, steps).into_iter().map(|p| self.past_of(p).searches).sum()
            }
            Past::Removed { kind, from } => {
                let removed = self.annals.removed.iter().filter(|(k, on, snap, _)| {
                    k == kind
                        && match (on, snap) {
                            (Target::Player(p), _) => self.player_matches(from, *p, ctx),
                            (_, Some(snap)) => self.matches(from, snap, ctx),
                            _ => false,
                        }
                });
                removed.map(|(.., n)| n).sum()
            }
            Past::Used(f) => {
                let such = self.annals.used.iter().chain(ctx.paying.as_deref()).filter(|u| {
                    let of = Ctx { you: u.by, targets: u.targets.clone(), ..self.ctx_of(Arc::clone(&u.source)) };
                    let bill = Bill { ctx: &of, payer: u.by, of: Of::Ability(&u.ability), steps: None };
                    self.sa_matches(f, &bill, ctx)
                });
                such.count() as i32
            }
            Past::Attackers(f) => {
                let own = self.attacked_this_turn.iter().filter(|(s, _)| s.controller == ctx.you);
                own.filter(|(s, _)| self.matches(f, s, ctx)).count() as i32
            }
            Past::EnteredLastTurn { to, from, card } => {
                let moves = self.annals.moves.iter().filter(|m| m.to == *to && from.is_none_or(|z| z == m.from));
                let cards = moves.map(|m| if m.to == Zone::Battlefield { &m.after } else { &m.before });
                cards.filter(|s| self.matches(card, s, ctx)).count() as i32
            }
            Past::CastSinceLastTurn(f) => {
                you.since_last_turn.iter().chain(&self.cast_this_turn).filter(|s| self.matches(f, s, ctx)).count()
                    as i32
            }
            Past::SpellsEver => you.spells_ever,
            Past::Dice => you.dice,
            Past::Rolled(n) => {
                let n = self.amount(n, ctx, steps);
                you.rolls.iter().filter(|r| **r == n).count() as i32
            }
            Past::Flips => you.flips,
            Past::Dilemmas => you.dilemmas,
            Past::MostSources => self.annals.most_sources,
            Past::Library => you.library,
        }
    }

    pub(crate) fn player_past_value(&self, p: PlayerId, stat: &PlayerPastStat, ctx: &Ctx) -> i32 {
        let past = self.past_of(p);
        match stat {
            PlayerPastStat::LifeLostLastTurn => past.life_lost_last_turn,
            PlayerPastStat::LifeAtTurnStart => past.life,
            PlayerPastStat::Damage => self.damage_to(p, None),
            PlayerPastStat::DamageToOpponents => self.opponents(p).into_iter().map(|q| self.damage_to(q, None)).sum(),
            PlayerPastStat::NonCombatDamage => self.damage_to(p, Some(false)),
            PlayerPastStat::CombatDamageSinceTurn => i32::from(past.combat_damage_since),
            PlayerPastStat::Spells => self.casts.iter().filter(|q| **q == p).count() as i32,
            PlayerPastStat::Library => past.library,
            PlayerPastStat::SurgeLands => past.surge_lands,
            PlayerPastStat::StartingLife => self.player(p).starting_life,
            PlayerPastStat::Domain => {
                let own = || self.battlefield.iter().map(|id| self.card(*id)).filter(|c| c.controller == p);
                let lands = || own().filter(|c| c.rules.is(CoreType::Land));
                let basic = ["Plains", "Island", "Swamp", "Mountain", "Forest"];
                basic.iter().filter(|t| lands().any(|c| c.rules.types.has_subtype(t))).count() as i32
            }
            PlayerPastStat::SacrificedTypes => {
                use CoreType as T;
                let kinds = [T::Artifact, T::Battle, T::Creature, T::Enchantment, T::Land, T::Planeswalker];
                let gone = &self.player(p).sacrificed_this_turn;
                kinds.iter().filter(|t| gone.iter().any(|s| s.types().is(**t))).count() as i32
            }
            PlayerPastStat::Explored => past.explored,
            PlayerPastStat::Lands(f) => {
                // asked as the player sees it
                let ctx = Ctx { you: p, ..ctx.clone() };
                past.lands.iter().filter(|s| self.matches(f, s, &ctx)).count() as i32
            }
        }
    }

    /// The most damage that a single source of this player has dealt this turn.
    pub(crate) fn most_of_one_source(&self, you: PlayerId) -> i32 {
        let hits = self.annals.damage.iter().filter(|h| h.by.controller == you);
        by_source(hits).into_iter().max().unwrap_or(0)
    }

    pub(crate) fn player_did(&self, p: PlayerId, did: &PlayerDid, ctx: &Ctx) -> bool {
        let past = self.past_of(p);
        match did {
            PlayerDid::Hurt { combat, by, cmp, n } => {
                let hits = self.annals.damage.iter();
                let hits = hits.filter(|h| h.to == Target::Player(p) && combat.is_none_or(|c| c == h.combat));
                let value = match by {
                    HurtBy::Anything => by_source(hits).len().min(1) as i32,
                    // Java asks whether the sources are the player's, and not whether they are yours
                    HurtBy::Such(f) => {
                        let theirs = Ctx { you: p, ..ctx.clone() };
                        by_source(hits.filter(|h| self.matches(f, &h.by, &theirs))).len() as i32
                    }
                    HurtBy::Source { times } => {
                        let own = hits.filter(|h| h.by.obj == ctx.source.obj);
                        own.map(|h| if *times { 1 } else { h.n }).sum()
                    }
                };
                cmp.test(value, self.amount(n, ctx, &[]))
            }
            PlayerDid::HurtLastTurn { combat } => {
                let (all, combat_only) = past.hurt_last_turn;
                0 < match combat {
                    None => all,
                    Some(true) => combat_only,
                    Some(false) => all - combat_only,
                }
            }
            PlayerDid::EverHurt(by) => {
                let cards = self.as_they_were(by, ctx, &[]);
                cards.iter().any(|c| self.annals.ever_hit.contains(&(c.obj, p)))
            }
            PlayerDid::AttackedYou { last_turn: true } => past.attacked.contains(&ctx.you),
            PlayerDid::AttackedYou { last_turn: false } => {
                let you = Target::Player(ctx.you);
                self.attacked_this_turn.iter().any(|(by, to)| by.controller == p && *to == you)
            }
            PlayerDid::AttackedYours(kind) => self.attacked_this_turn.iter().any(|(by, to)| {
                let yours = |o: Obj| {
                    self.on_battlefield(o) && self.card(o.id).controller == ctx.you && self.card(o.id).rules.is(*kind)
                };
                by.controller == p && matches!(to, Target::Card(o) if yours(*o))
            }),
            PlayerDid::Attacked => self.attacked_this_turn.iter().any(|(by, _)| by.controller == p),
            PlayerDid::HadCards => past.hand > 0,
            PlayerDid::TappedLand => past.tapped_land,
        }
    }
}
