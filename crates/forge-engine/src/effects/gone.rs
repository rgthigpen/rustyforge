//! Sacrificing and destroying, where the plain effects do not know enough.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, Defined, Filter, Op, Zone};
use crate::state::{CardId, Ctx, Game, Obj, Step, Target};
use crate::turn::Stop;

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
    /// They are destroyed instead.
    destroy: bool,
    remember: bool,
}

/// Java: `SacrificeAllEffect`, `DestroyEffect`, `DestroyAllEffect`.
#[derive(Debug)]
struct All {
    what: What,
    destroy: bool,
    optional: bool,
    /// Only what these players control.
    of: Option<Defined>,
    remember: bool,
    /// Forget everything else first.
    forget: bool,
    imprint: bool,
}

#[derive(Debug)]
enum What {
    These(Defined),
    Matching(Option<Defined>, Filter),
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let any = |keys: &[&str]| keys.iter().any(|k| r.peek(k).is_some());
    let op: Arc<dyn Act> = match api {
        ApiType::Sacrifice if any(&["RememberSacrificed", "Optional", "StrictAmount", "Destroy"]) => {
            r.get("SacMessage");
            let filter = match r.get("SacValid") {
                None | Some("Self") => None,
                Some(f) => Some(l.filter(f)?),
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
                destroy: r.get("Destroy").is_some(),
                remember: r.get("RememberSacrificed").is_some(),
            })
        }
        ApiType::SacrificeAll => {
            aim.mark();
            let what = match (r.get("Defined"), r.get("ValidCards")) {
                (Some(d), None) => What::These(l.defined_with(d, aim.targets)?),
                (None, f) => What::Matching(None, l.filter(f.unwrap_or("Card"))?),
                (Some(_), Some(_)) => return Err("param SacrificeAll ValidCards with Defined".to_owned()),
            };
            let remember = r.get("RememberSacrificed").is_some();
            Arc::new(All {
                what,
                destroy: false,
                optional: false,
                of: r.get("Controller").map(|d| l.defined_with(d, aim.targets)).transpose()?,
                remember,
                forget: remember,
                imprint: r.get("ImprintSacrificed").is_some(),
            })
        }
        ApiType::Destroy | ApiType::DestroyAll if any(&["RememberDestroyed", "RememberLKI", "Optional"]) => {
            r.get("NoRegen");
            let (one, lki) = (r.get("RememberDestroyed").is_some(), r.get("RememberLKI").is_some());
            let (what, optional) = if api == ApiType::Destroy {
                (What::These(aim.who("Self")?), false)
            } else {
                r.get("ValidDescription");
                let filter = l.filter(r.need("ValidCards")?)?;
                (What::Matching(aim.whose()?, filter), r.get("Optional").is_some())
            };
            Arc::new(All { what, destroy: true, optional, of: None, remember: one || lki, forget: one, imprint: false })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Game {
    /// Sacrifices or destroys cards, and says which of them that worked on, as they were.
    fn get_rid_of(&mut self, ids: &[CardId], destroy: bool) -> Vec<Obj> {
        let before: Vec<_> = ids.iter().map(|id| self.obj(*id)).collect();
        if destroy {
            self.destroy(ids);
        } else {
            self.sacrifice(ids);
        }
        before.into_iter().filter(|o| !self.is_current(*o)).collect()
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
                let gone = g.get_rid_of(&[source.id], false);
                if self.remember {
                    g.remember(ctx, gone.into_iter().map(Target::Card));
                }
            }
            return Ok(());
        };
        let n = usize::try_from(g.amount(&self.amount, ctx, steps)).unwrap_or(0);
        // nobody can sacrifice what arrived because of an earlier player's sacrifice
        let before = g.find(Zone::Battlefield, filter, ctx);
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            let mut own = before.clone();
            own.retain(|id| g.card(*id).zone == Zone::Battlefield && g.card(*id).controller == p);
            let min = if self.optional && !self.strict { 0 } else { n };
            if self.strict && own.len() < min {
                continue;
            }
            if self.optional
                && !g.ask_yes(io, p, Question::May("Make a sacrifice".to_owned()), Some(source.id))?
            {
                continue;
            }
            let most = n.min(own.len());
            let choices = own.into_iter().map(Choice::Card).collect();
            let chosen = g.ask_cards(io, p, Question::Sacrifice, Some(source.id), choices, min.min(most), most)?;
            let chosen = g.in_graveyard_order(io, &chosen);
            let gone = g.get_rid_of(&chosen, self.destroy);
            if self.remember {
                g.remember(ctx, gone.into_iter().map(Target::Card));
            }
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
        let gone = g.get_rid_of(&cards, self.destroy);
        if self.imprint {
            g.chosen_mut(ctx).imprinted.extend(gone.iter().map(|o| o.id));
        }
        if self.remember {
            g.remember(ctx, gone.into_iter().map(Target::Card));
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}
