//! Mana that becomes other mana, as it is made or instead of being lost. Java: `ReplaceManaEffect`.

use std::sync::Arc;

use forge_cards::mana::Colors;
use forge_cards::{ApiType, ReplacementType};

use super::{Act, Io};
use crate::lower::{Lower, Lowered, Reader, mana_kinds};
use crate::replace::{Attempt, Layer, Outcome, Replacement, What};
use crate::rules::{ANY_COLOR, COLORLESS_MANA, Op};
use crate::state::{CardId, Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;

#[derive(Clone, Debug, PartialEq)]
pub enum ManaChange {
    /// This one mana instead of all of it.
    Instead(Becomes),
    /// Mana of these kinds becomes this.
    Kind(Becomes, u8),
    Times(usize),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Becomes {
    /// A number from 0 to 5.
    This(usize),
    /// One color that the player picks for all of it.
    Any,
    /// The color that was chosen for the card, if one was.
    Chosen,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>) -> Lowered<Option<Op>> {
    if api != ApiType::ReplaceMana {
        return Ok(None);
    }
    if !matches!(l.replacing, Some(ReplacementType::ProduceMana | ReplacementType::LoseMana)) {
        return Err("effect ReplaceMana".to_owned());
    }
    let into = |key: &str| -> Lowered<Option<Becomes>> {
        let Some(text) = r.get(key) else { return Ok(None) };
        Ok(Some(match text {
            "Any" => Becomes::Any,
            "Chosen" => Becomes::Chosen,
            _ => {
                let word = Colors::from_name(text).filter(|c| c.count() == 1).map(|c| c.0);
                Becomes::This(
                    word.or_else(|| mana_kinds(text)).ok_or_else(|| r.bad(key, text))?.trailing_zeros() as usize
                )
            }
        }))
    };
    let change = if let Some(into) = into("ReplaceMana")? {
        ManaChange::Instead(into)
    } else if let Some(into) = into("ReplaceType")? {
        ManaChange::Kind(into, ANY_COLOR | COLORLESS_MANA)
    } else if let Some(into) = into("ReplaceColor")? {
        let only = r.get("ReplaceOnly").map(|k| mana_kinds(k).ok_or_else(|| r.bad("ReplaceOnly", k))).transpose()?;
        ManaChange::Kind(into, only.unwrap_or(ANY_COLOR))
    } else {
        let n = r.need("ReplaceAmount")?;
        ManaChange::Times(n.parse().map_err(|_| r.bad("ReplaceAmount", n))?)
    };
    Ok(Some(Op::Act(Arc::new(change))))
}

impl ManaChange {
    /// What becomes of this mana. `color` is the one to pick or that was chosen.
    fn apply(&self, made: &[usize], color: Option<usize>) -> Vec<usize> {
        let kind = |into: &Becomes| if let Becomes::This(k) = into { Some(*k) } else { color };
        match self {
            Self::Instead(into) => kind(into).map_or_else(|| made.to_vec(), |k| vec![k]),
            Self::Kind(into, which) => {
                let Some(to) = kind(into) else { return made.to_vec() };
                made.iter().map(|k| if which & (1 << k) != 0 { to } else { *k }).collect()
            }
            Self::Times(n) => made.repeat(*n),
        }
    }

    fn becomes(&self) -> Option<Becomes> {
        match self {
            Self::Instead(into) | Self::Kind(into, _) => Some(*into),
            Self::Times(_) => None,
        }
    }
}

impl Act for ManaChange {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let planned = match ctx.attempt.as_deref() {
            Some(Attempt { what: What::Mana { planned, .. }, .. }) => *planned,
            _ => return Ok(()),
        };
        let color = match self.becomes() {
            Some(Becomes::Any) => match planned.filter(|k| ANY_COLOR & (1 << k) != 0) {
                Some(k) => Some(k),
                None => g.ask_kind(io, ctx.you, ANY_COLOR, ctx.source.obj.id)?,
            },
            Some(Becomes::Chosen) => g.chosen_kind(ctx),
            _ => None,
        };
        if let Some(event) = &mut ctx.attempt {
            if let What::Mana { made, .. } = &mut event.what {
                *made = self.apply(made, color);
            }
            event.outcome = Some(Outcome::Updated);
        }
        Ok(())
    }

    fn mana_change(&self) -> Option<&ManaChange> {
        Some(self)
    }
}

/// Every combination of kinds is tried up to this many. Past that only the first ones are.
const MOST_WAYS: usize = 200;

impl Game {
    fn chosen_kind(&self, ctx: &Ctx) -> Option<usize> {
        let colors = self.chosen_colors(ctx);
        (colors.count() > 0).then(|| colors.0.trailing_zeros() as usize)
    }

    fn making_mana(&self, card: CardId, made: Vec<usize>, (player, by): (PlayerId, PlayerId), tapped: bool) -> Attempt {
        Attempt {
            what: What::Mana { made, player, by, planned: None, tapped },
            affected: Target::Card(self.obj(card)),
            card: Some(self.snap(card)),
            outcome: None,
            counting: None,
        }
    }

    /// Mana that something makes for a player, after replacement effects. `tapped` is for a mana ability with {T}
    /// in its cost.
    pub(crate) fn replace_mana(
        &mut self,
        io: Io<'_, '_>,
        card: CardId,
        made: Vec<usize>,
        players: (PlayerId, PlayerId),
        (next, tapped): (Option<usize>, bool),
    ) -> Result<Vec<usize>, Stop> {
        let mut event = self.making_mana(card, made, players, tapped);
        if let What::Mana { planned, .. } = &mut event.what {
            *planned = next;
        }
        let outcome = self.replace(io, &mut event)?;
        let What::Mana { made, .. } = event.what else { return Ok(Vec::new()) };
        Ok(if outcome.is_none_or(|o| o == Outcome::Updated) { made } else { Vec::new() })
    }

    /// Whether any replacement effect is about making mana, by a mana ability with {T} in its cost or by
    /// something else.
    pub(crate) fn mana_is_replaced(&self, card: CardId, tapped: bool) -> bool {
        let p = self.card(card).controller;
        let what = self.making_mana(card, Vec::new(), (p, p), tapped).what;
        // most replacements are only about mana abilities with {T}
        let any = |c: &crate::state::Card| {
            c.rules
                .replacements
                .iter()
                .any(|r| matches!(r.on, crate::replace::Occasion::ManaMade { any_ability: true, .. }))
        };
        (tapped || self.cards.iter().any(any)) && self.could_be_replaced(&what)
    }

    /// What [`Game::replace_mana`] could make of this. Each entry is the kinds that one mana can be.
    pub(crate) fn replaced_mana(
        &self,
        card: CardId,
        output: &[u8],
        players: (PlayerId, PlayerId),
        tapped: bool,
    ) -> Vec<Vec<u8>> {
        let mut each: Vec<Vec<usize>> = vec![Vec::new()];
        for set in output {
            let kinds = (0..6).filter(|k| set & (1 << k) != 0);
            each = kinds.flat_map(|k| each.iter().map(move |made| [&made[..], &[k]].concat())).collect();
            each.truncate(MOST_WAYS);
        }
        let mut out: Vec<Vec<u8>> = Vec::new();
        for made in each {
            for made in self.after_changes(card, made, (players, tapped), &mut Vec::new()) {
                let made: Vec<u8> = made.into_iter().map(|k| 1 << k).collect();
                if !out.contains(&made) {
                    out.push(made);
                }
            }
        }
        out
    }

    fn after_changes(
        &self,
        card: CardId,
        made: Vec<usize>,
        (players, tapped): ((PlayerId, PlayerId), bool),
        used: &mut Vec<Arc<Replacement>>,
    ) -> Vec<Vec<usize>> {
        let event = self.making_mana(card, made.clone(), players, tapped);
        let found = self.replacers(&event, Layer::Other).into_iter();
        let next = found.filter(|(_, r)| !used.iter().any(|u| Arc::ptr_eq(u, r))).find_map(|(host, r)| {
            let Op::Act(act) = &r.effect.as_ref()?.op else { return None };
            Some((host, act.mana_change()?.clone(), r.clone()))
        });
        let Some((host, change, r)) = next else { return vec![made] };
        let colors: Vec<_> = match change.becomes() {
            Some(Becomes::Any) => (0..5).map(Some).collect(),
            Some(Becomes::Chosen) => vec![self.chosen_kind(&self.ctx_of(host))],
            _ => vec![None],
        };
        used.push(r);
        let next = |c| self.after_changes(card, change.apply(&made, c), (players, tapped), used);
        let out = colors.into_iter().flat_map(next);
        let out = out.collect();
        used.pop();
        out
    }

    /// What mana that would be lost becomes instead. Java: `ManaPool.clearPool`.
    pub(crate) fn lost_mana_becomes(&self, p: PlayerId) -> Option<usize> {
        let event = Attempt::about_player(p, What::LoseMana);
        self.replacers(&event, Layer::Other).iter().find_map(|(_, r)| {
            let Op::Act(act) = &r.effect.as_ref()?.op else { return None };
            match act.mana_change()? {
                ManaChange::Kind(Becomes::This(k), _) => Some(*k),
                _ => None,
            }
        })
    }
}
