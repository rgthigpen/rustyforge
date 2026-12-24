//! Effects that each do one simple thing and that few cards have.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question, Wanted};
use crate::lasting::Until;
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::quirks::Quirk;
use crate::rules::{Defined, Filter, Op, Zone};
use crate::state::{Ctx, Game, Root, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
enum Plain {
    /// It only carries a cost or a condition. Java: `NothingEffect` and `BlankLineEffect`.
    Nothing,
    /// The cards are gone for good. Java: `RemoveFromGameEffect` and `RemoveFromMatchEffect`.
    Vanish(Defined),
    /// The same for every card like this, wherever it is.
    VanishAll(Filter),
    /// The source does not have the ability that says this any more. Java: `LosePerpetualEffect`.
    LoseThis,
    /// Players use a mana ability of each permanent of a kind. Java: `ActivateAbilityEffect`.
    TapForMana { who: Defined, kind: String },
    /// Java: `GameDrawEffect`.
    Draw,
    /// Java: `DrainManaEffect`.
    LoseMana { who: Defined, to_you: bool, remember: bool },
    /// Java: `BecomesBlockedEffect`.
    Blocked(Defined),
    /// Java: `TapOrUntapAllEffect`.
    TapOrUntapAll { whose: Option<Defined>, filter: Filter },
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let plain = match api {
        ApiType::Nothing | ApiType::BlankLine => {
            aim.mark();
            Plain::Nothing
        }
        ApiType::RemoveFromGame => Plain::Vanish(aim.who("Self")?),
        ApiType::RemoveFromMatch => {
            r.get("LogMessage");
            // what somebody owns outside of the game is of no interest here
            r.get("RemoveFromInventory");
            r.get("IncludeSideboard");
            match r.get("RemoveType") {
                Some(f) => Plain::VanishAll(l.filter(f)?),
                None => Plain::Vanish(aim.who("Self")?),
            }
        }
        ApiType::ActivateAbility if r.get("ManaAbility").is_some() => {
            Plain::TapForMana { who: aim.who("Self")?, kind: r.get("Type").unwrap_or("Card").to_owned() }
        }
        ApiType::LosePerpetual => Plain::LoseThis,
        ApiType::GameDrawn => Plain::Draw,
        ApiType::DrainMana => Plain::LoseMana {
            who: aim.targets_first("You")?,
            to_you: r.flag("DrainMana")?,
            remember: r.flag("RememberDrainedMana")?,
        },
        ApiType::BecomesBlocked => Plain::Blocked(aim.who("Self")?),
        ApiType::TapOrUntapAll => {
            // what it asks about, in words
            r.get("ValidMessage");
            Plain::TapOrUntapAll { whose: aim.whose()?, filter: l.filter_by_type(r.need("ValidCards")?)? }
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(Arc::new(plain))))
}

impl Act for Plain {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        match self {
            Self::Nothing => {}
            Self::TapForMana { who, kind } => {
                for p in g.defined_players(who, ctx, steps) {
                    let own = |g: &Game, id: &crate::state::CardId| {
                        g.card(*id).controller == p && (kind == "Card" || g.snap(*id).types().has(kind))
                    };
                    let cards: Vec<_> = g.battlefield.iter().copied().filter(|id| own(g, id)).collect();
                    for id in cards {
                        let open = g.actions(p, true).into_iter();
                        let open: Vec<_> = open.filter(|c| matches!(c, Choice::MakeMana(i, _) if *i == id)).collect();
                        if open.is_empty() {
                            continue;
                        }
                        let question = Question::Choose(Wanted::Ability);
                        let picked = g.ask(io, p, question, Some(ctx.source.obj.id), open.clone(), 1, 1)?;
                        if let Some(Choice::MakeMana(id, i)) = picked.first().map(|i| open[*i].clone()) {
                            g.make_mana(io, p, id, i)?;
                        }
                    }
                }
            }
            Self::LoseThis => {
                let Some(Root::Trigger(this)) = &ctx.root else { return Ok(()) };
                let id = ctx.source.obj.id;
                let gives = |what: &What| {
                    let What::Abilities(change) = what else { return false };
                    change.gain.triggers.iter().any(|t| Arc::ptr_eq(&t.effect, &this.effect))
                };
                // Java ends the first one that it finds
                let found = g.lasting.iter().position(|l| {
                    l.affected.iter().any(|o| o.id == id) && l.what.iter().any(gives) && l.until.contains(&Until::Never)
                });
                if let Some(at) = found {
                    g.lasting[at].affected.retain(|o| o.id != id);
                    if g.lasting[at].affected.is_empty() {
                        g.lasting.remove(at);
                    }
                    g.refresh();
                }
            }
            Self::Vanish(d) => {
                let cards = g.defined(d, ctx, steps).into_iter();
                for o in cards.filter_map(|t| if let Target::Card(o) = t { Some(o) } else { None }) {
                    // AWOL: "exile it, then remove it from the game" is about the card that was just exiled. Java's
                    // `RemoveFromGameEffect` is given the target as it was on the battlefield, which is not the card
                    // that `GameAction.changeZone` made for exile, and so removes nothing
                    let just_exiled = g.card(o.id).zone == Zone::Exile && g.really_in(o) == Zone::Exile;
                    if g.is_current(o) {
                        g.vanish(o.id);
                    } else if just_exiled {
                        g.java_mistake("a card that is exiled and then removed from the game stays in exile");
                        g.vanish(o.id);
                    }
                }
            }
            Self::VanishAll(f) => {
                let all = (0..g.cards.len()).map(|i| crate::state::CardId(i as u32));
                let gone: Vec<_> =
                    all.filter(|id| g.card(*id).zone != Zone::Nowhere && g.matches(f, &g.snap(*id), ctx)).collect();
                gone.into_iter().for_each(|id| g.vanish(id));
            }
            Self::Draw => g.winner = Some(None),
            Self::LoseMana { who, to_you, remember } => {
                let mut drained = Vec::new();
                for p in g.defined_players(who, ctx, steps) {
                    let mana = std::mem::take(&mut g.player_mut(p).pool);
                    let lost = mana.len() as i32;
                    drained.extend(mana);
                    if lost > 0 && g.is_odd(Quirk::ManaBurns, None, Some(p)) {
                        g.lose_life(io, p, lost)?;
                    }
                }
                if *remember {
                    let n = drained.len() as i32;
                    g.chosen_mut(ctx).numbers.push(n);
                }
                if *to_you {
                    g.player_mut(ctx.you).pool.extend(drained);
                }
            }
            Self::Blocked(what) => {
                for o in g.defined_cards(what, ctx, steps) {
                    let attacks = g.combat.iter_mut().flat_map(|c| &mut c.attacks);
                    let Some(attack) = attacks.into_iter().find(|a| a.attacker == o) else { continue };
                    let (new, defender) = (!attack.blocked, attack.defender);
                    attack.blocked = true;
                    if new {
                        g.became_blocked_event(o.id, defender, &[]);
                    }
                }
            }
            Self::TapOrUntapAll { whose, filter } => {
                let cards = g.find_of(Zone::Battlefield, whose, filter, ctx, steps);
                let choices = vec![Choice::Text("tap".to_owned()), Choice::Text("untap".to_owned())];
                let source = Some(ctx.source.obj.id);
                if g.ask(io, ctx.you, Question::Choose(Wanted::Either), source, choices, 1, 1)? == [0] {
                    let mut tapped = Vec::new();
                    for id in cards {
                        if g.tap(io, id)? {
                            tapped.push(id);
                        }
                    }
                    g.tapped_together(&tapped);
                } else {
                    for id in cards {
                        g.untap(id, None);
                    }
                }
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        matches!(self, Self::LoseMana { .. })
    }
}
