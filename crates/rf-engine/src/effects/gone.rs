//! Sacrificing and destroying, where the plain effects do not know enough.

use std::sync::Arc;

use rf_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, Filter, Op, Zone};
use crate::state::{CardId, Ctx, Game, Obj, PlayerId, Step, Target};
use crate::turn::Stop;

/// What becomes of them.
#[derive(Clone, Copy, Debug)]
enum Fate {
    Sacrificed,
    Destroyed { regenerate: bool },
}

/// Java: `SacrificeEffect`.
#[derive(Debug)]
struct Sacrifice {
    /// The source itself, if there is nothing here.
    filter: Option<Filter>,
    who: Defined,
    amount: Amount,
    optional: bool,
    /// All of the number or none.
    strict: bool,
    fate: Fate,
    remember: bool,
    /// Nobody chooses them.
    random: bool,
}

/// Java: `SacrificeEffect` with `SacEachValid$`: as many of each kind, and as many kinds as possible.
#[derive(Debug)]
struct Combination {
    kinds: Vec<Filter>,
    who: Defined,
    amount: Amount,
    remember: bool,
}

/// Java: `SacrificeAllEffect`, `DestroyEffect`, `DestroyAllEffect`.
#[derive(Debug)]
struct All {
    what: What,
    fate: Fate,
    optional: bool,
    /// Only what these players control.
    of: Option<Defined>,
    remember: bool,
    /// Forget everything else first.
    forget: bool,
    imprint: bool,
    /// What can't be regenerated, if that is not the same for all of them.
    finally: Option<Filter>,
    /// Remember everything that this is about, whatever happens to it.
    note: bool,
}

#[derive(Debug)]
enum What {
    These(Defined),
    Matching(Option<Defined>, Filter),
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let any = |keys: &[&str]| keys.iter().any(|k| r.peek(k).is_some());
    let op: Arc<dyn Act> = match api {
        ApiType::Sacrifice if r.get("SacEachValid").is_some() => {
            r.get("SacMessage");
            r.get("Mandatory");
            let kinds = r.need("SacValid")?.split(" & ").map(|f| l.filter_by_type(f)).collect::<Lowered<_>>()?;
            Arc::new(Combination {
                kinds,
                who: aim.who("You")?,
                amount: l.amount(r.get("Amount").unwrap_or("1"))?,
                remember: r.get("RememberSacrificed").is_some(),
            })
        }
        ApiType::Sacrifice if any(&["RememberSacrificed", "Optional", "StrictAmount", "Destroy", "Random"]) => {
            r.get("SacMessage");
            r.get("ChangeNum");
            let filter = match r.get("SacValid") {
                None | Some("Self") => None,
                Some(f) => Some(l.filter_by_type(f)?),
            };
            let own = aim.targets || r.peek("Defined").is_some_and(|d| d != "Self" && d != "You");
            if filter.is_none() && own {
                return Err("param Sacrifice Defined".to_owned());
            }
            let who = if filter.is_none() {
                r.get("Defined");
                Defined::You
            } else {
                aim.who("You")?
            };
            Arc::new(Sacrifice {
                filter,
                who,
                amount: l.amount(r.get("Amount").unwrap_or("1"))?,
                optional: r.get("Optional").is_some(),
                strict: r.get("StrictAmount").is_some(),
                random: r.get("Random").is_some(),
                fate: if r.get("Destroy").is_some() { Fate::Destroyed { regenerate: true } } else { Fate::Sacrificed },
                remember: r.get("RememberSacrificed").is_some(),
            })
        }
        ApiType::SacrificeAll => {
            aim.mark();
            let what = match (r.get("Defined"), r.get("ValidCards")) {
                (Some(d), None) => What::These(l.defined_with(d, aim.targets)?),
                (None, f) => What::Matching(None, l.filter_by_type(f.unwrap_or("Card"))?),
                (Some(_), Some(_)) => return Err("param SacrificeAll ValidCards with Defined".to_owned()),
            };
            let remember = r.get("RememberSacrificed").is_some();
            Arc::new(All {
                what,
                fate: Fate::Sacrificed,
                optional: false,
                of: r.get("Controller").map(|d| l.defined_with(d, aim.targets)).transpose()?,
                remember,
                forget: remember,
                imprint: r.get("ImprintSacrificed").is_some(),
                finally: None,
                note: false,
            })
        }
        ApiType::Destroy | ApiType::DestroyAll
            if any(&["RememberDestroyed", "RememberLKI", "Optional"])
                || api == ApiType::DestroyAll && any(&["NoRegenValid", "RememberAllObjects"]) =>
        {
            let fate = Fate::Destroyed { regenerate: r.get("NoRegen").is_none() };
            let (one, lki) = (r.get("RememberDestroyed").is_some(), r.get("RememberLKI").is_some());
            let (what, optional) = if api == ApiType::Destroy {
                (What::These(aim.who("Self")?), false)
            } else {
                r.get("ValidDescription");
                let filter = l.filter_by_type(r.need("ValidCards")?)?;
                (What::Matching(aim.whose()?, filter), r.get("Optional").is_some())
            };
            let all = api == ApiType::DestroyAll;
            Arc::new(All {
                what,
                fate,
                optional,
                of: None,
                remember: one || lki,
                forget: one,
                imprint: false,
                finally: r.get("NoRegenValid").filter(|_| all).map(|f| l.filter(f)).transpose()?,
                note: all && r.get("RememberAllObjects").is_some(),
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Game {
    /// What `p` can choose to sacrifice when each player sacrifices something, and those before chose `gone`. All of it
    /// is sacrificed at the same time once everybody has chosen (CR 101.4).
    ///
    /// Java: `SacrificeEffect` lets each player sacrifice before the next one chooses, so that what is sacrificed first
    /// does not see the rest go.
    pub(super) fn can_sacrifice_after(&self, p: PlayerId, filter: &Filter, ctx: &Ctx, gone: &[CardId]) -> Vec<CardId> {
        let mut own = self.find(Zone::Battlefield, filter, ctx);
        own.retain(|id| self.card(*id).controller == p && !self.cant_sacrifice(*id, None));
        self.chosen_before(gone, own.is_empty());
        own
    }

    /// Notes that Java would have got rid of what earlier players chose by now, if the next one has a choice as well.
    pub(super) fn chosen_before(&self, gone: &[CardId], nothing: bool) {
        if !gone.is_empty() && !nothing {
            self.java_mistake("what several players sacrifice goes one player after the other");
        }
    }

    /// Sacrifices or destroys cards, and says which of them that worked on, as they were.
    fn get_rid_of(&mut self, io: Io<'_, '_>, ids: &[CardId], how: Fate, by: PlayerId) -> Result<Vec<Obj>, Stop> {
        let before: Vec<_> = ids.iter().map(|id| self.obj(*id)).collect();
        match how {
            Fate::Sacrificed => self.sacrifice(io, ids)?,
            Fate::Destroyed { regenerate } => self.destroy(io, ids, regenerate, Some(by))?,
        }
        Ok(before.into_iter().filter(|o| !self.is_current(*o)).collect())
    }
}

impl Act for Sacrifice {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj;
        let Some(filter) = &self.filter else {
            let question = Question::May(format!("Sacrifice {}", ctx.source.rules.name));
            if g.on_battlefield(source)
                && g.card(source.id).controller == ctx.you
                && (!self.optional || g.ask_yes(io, ctx.you, question, Some(source.id))?)
            {
                let gone = g.get_rid_of(io, &[source.id], Fate::Sacrificed, ctx.you)?;
                if self.remember {
                    g.remember(ctx, gone.into_iter().map(Target::Card));
                }
            }
            return Ok(());
        };
        let n = usize::try_from(g.amount(&self.amount, ctx, steps)).unwrap_or(0);
        let mut all = Vec::new();
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            let own = g.can_sacrifice_after(p, filter, ctx, &all);
            let min = if self.optional && !self.strict { 0 } else { n };
            if self.strict && own.len() < min {
                continue;
            }
            let most = n.min(own.len());
            let chosen = if self.random {
                g.at_random(io, p, &own, most)
            } else {
                let question = Question::May("Make a sacrifice".to_owned());
                if self.optional && !g.ask_yes(io, p, question, Some(source.id))? {
                    continue;
                }
                let choices = own.into_iter().map(Choice::Card).collect();
                g.ask_cards(io, p, Question::Sacrifice, Some(source.id), choices, min.min(most), most)?
            };
            all.extend(chosen);
        }
        let all = g.in_graveyard_order(io, &all);
        let gone = g.get_rid_of(io, &all, self.fate, ctx.you)?;
        if self.remember {
            g.remember(ctx, gone.into_iter().map(Target::Card));
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

/// Java: `SacrificeEffect.removeCandidates`. Leaves out of `open` what the kinds after it need.
fn spare(open: &mut Vec<CardId>, kinds: &[Vec<CardId>], union: &[CardId], included: usize, amount: usize) {
    let Some((first, rest)) = kinds.split_first() else {
        if union.len() <= included * amount {
            open.retain(|id| !union.contains(id));
        }
        return;
    };
    spare(open, rest, union, included, amount);
    if first.is_empty() {
        return;
    }
    if union.is_empty() && first.len() <= amount {
        open.retain(|id| !first.contains(id));
        return;
    }
    let mut union = union.to_vec();
    union.extend(first.iter().filter(|id| !union.contains(id)).copied().collect::<Vec<_>>());
    spare(open, rest, &union, included + 1, amount);
}

impl Act for Combination {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj;
        let n = usize::try_from(g.amount(&self.amount, ctx, steps)).unwrap_or(0);
        let before: Vec<_> = self.kinds.iter().map(|f| g.find(Zone::Battlefield, f, ctx)).collect();
        let mut all = Vec::new();
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            let own = |g: &Game, id: &CardId| g.card(*id).controller == p && !g.cant_sacrifice(*id, None);
            let mut kinds = before.clone();
            kinds.iter_mut().for_each(|list| list.retain(|id| own(g, id)));
            g.chosen_before(&all, kinds.iter().all(Vec::is_empty));
            let mut chosen = Vec::new();
            for i in 0..kinds.len() {
                let mut open = kinds[i].clone();
                if open.len() > 1 {
                    spare(&mut open, &kinds[i + 1..], &[], 0, n);
                }
                if open.is_empty() {
                    continue;
                }
                let most = n.min(open.len());
                let choices = open.into_iter().map(Choice::Card).collect();
                let picked = g.ask_cards(io, p, Question::Sacrifice, Some(source.id), choices, most, most)?;
                kinds.iter_mut().skip(i + 1).for_each(|list| list.retain(|id| !picked.contains(id)));
                chosen.extend(picked);
            }
            all.extend(chosen);
        }
        let all = g.in_graveyard_order(io, &all);
        let gone = g.get_rid_of(io, &all, Fate::Sacrificed, ctx.you)?;
        if self.remember {
            g.remember(ctx, gone.into_iter().map(Target::Card));
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for All {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut cards = match &self.what {
            What::These(d) => {
                let these = g.defined_cards(d, ctx, steps).into_iter();
                these.filter(|o| g.on_battlefield(*o)).map(|o| o.id).collect()
            }
            What::Matching(whose, f) => g.find_of_any(Zone::Battlefield, whose, f, ctx, steps),
        };
        if self.forget {
            g.forget_all(ctx);
        }
        if self.note {
            let all: Vec<_> = cards.iter().map(|id| Target::Card(g.obj(*id))).collect();
            g.remember(ctx, all);
        }
        if let Some(of) = &self.of {
            let of = g.defined_players(of, ctx, steps);
            cards.retain(|id| of.contains(&g.card(*id).controller));
        }
        if self.optional
            && (cards.is_empty()
                || !g.ask_yes(io, ctx.you, Question::May("Destroy them".to_owned()), Some(ctx.source.obj.id))?)
        {
            return Ok(());
        }
        let cards = g.in_graveyard_order(io, &cards);
        let gone = match &self.finally {
            None => g.get_rid_of(io, &cards, self.fate, ctx.you)?,
            Some(f) => {
                let before: Vec<_> = cards.iter().map(|id| g.obj(*id)).collect();
                let own = ctx.clone();
                g.destroy_each(io, &cards, &|g, id| !g.matches(f, &g.snap(id), &own), Some(own.you))?;
                before.into_iter().filter(|o| !g.is_current(*o)).collect()
            }
        };
        if self.imprint {
            g.imprint(ctx, gone.clone());
        }
        if self.remember {
            g.remember(ctx, gone.into_iter().map(Target::Card));
        }
        Ok(())
    }

    fn destroys(&self, g: &Game, ctx: &Ctx, steps: &[Step]) -> Option<(Vec<CardId>, bool)> {
        let Fate::Destroyed { regenerate } = self.fate else { return None };
        let cards = match &self.what {
            What::These(d) => g.defined_cards(d, ctx, steps).into_iter().map(|o| o.id).collect(),
            What::Matching(whose, f) => g.find_of_any(Zone::Battlefield, whose, f, ctx, steps),
        };
        Some((cards, regenerate))
    }

    fn is_harmful(&self) -> bool {
        true
    }
}
