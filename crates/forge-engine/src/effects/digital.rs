//! What only digital cards do: drafting from a spellbook, and intensity.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, CardRules, Defined, Filter, Op, Zone};
use crate::state::{CardId, Ctx, Game, Step, Target};
use crate::turn::Stop;

/// How many cards are offered at once.
const OFFERED: usize = 3;

/// Java: `DraftEffect`.
#[derive(Debug)]
struct Draft {
    who: Defined,
    spellbook: Vec<Arc<CardRules>>,
    amount: Amount,
    remember: bool,
}

/// Java: `IntensifyEffect`.
#[derive(Debug)]
struct Intensify {
    what: These,
    amount: Amount,
}

#[derive(Debug)]
enum These {
    Defined(Defined),
    /// All cards like this, wherever they are.
    All(Filter),
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let op: Arc<dyn Act> = match api {
        ApiType::Draft => {
            let names = r.need("Spellbook")?.split(',').map(|n| n.replace(';', ","));
            let spellbook = names.map(|n| l.balanced_card(&n)).collect::<Lowered<Vec<_>>>()?;
            if spellbook.len() < OFFERED {
                return Err("value Draft Spellbook$ of less than three cards".to_owned());
            }
            if aim.targets && r.get("Defined").is_some_and(|d| d.starts_with("Targeted")) {
                aim.mark();
            }
            Arc::new(Draft {
                who: l.defined_with(r.get("Defined").unwrap_or("You"), aim.targets)?,
                spellbook,
                amount: l.amount(r.get("DraftNum").unwrap_or("1"))?,
                remember: r.flag("RememberDrafted")?,
            })
        }
        ApiType::Intensify => {
            // only for what people see
            r.get("DefinedDesc");
            Arc::new(Intensify {
                what: match r.get("AllDefined") {
                    Some(f) => These::All(l.filter(f)?),
                    None => These::Defined(aim.who("Self")?),
                },
                amount: l.amount(r.get("Amount").unwrap_or("1"))?,
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Act for Draft {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(&p) = g.defined_players(&self.who, ctx, steps).first() else { return Ok(()) };
        let mut drafted = Vec::new();
        for _ in 0..g.amount(&self.amount, ctx, steps) {
            let names: Vec<_> = self.spellbook.iter().map(|c| c.name.as_str()).collect();
            let offered = io[usize::from(p.0)].offered(g, p, &names, OFFERED).unwrap_or_else(|| {
                let mut all: Vec<_> = (0..names.len()).collect();
                g.rng.shuffle(&mut all);
                all.truncate(OFFERED);
                all
            });
            let choices = offered.iter().map(|i| Choice::Text(names[*i].to_owned())).collect();
            let picked = g.ask(io, p, Question::Draft, Some(ctx.source.obj.id), choices, 1, 1)?;
            let rules = &self.spellbook[offered[picked.first().copied().unwrap_or(0)]];
            drafted.push(g.create(Arc::clone(rules), p, Zone::Nowhere, false));
        }
        for id in drafted {
            g.say(|g| format!("{} drafts {}", g.player(p).name, g.name(id)));
            let made = g.move_cards(io, &[id], Zone::Hand)?;
            if self.remember {
                g.remember(ctx, made.into_iter().map(Target::Card));
            }
        }
        Ok(())
    }
}

impl Act for Intensify {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps);
        let these: Vec<CardId> = match &self.what {
            // Java does not ask whether they are still the same objects
            These::Defined(d) => {
                let found = g.defined(d, ctx, steps).into_iter();
                found.filter_map(|t| if let Target::Card(o) = t { Some(o.id) } else { None }).collect()
            }
            These::All(f) => {
                let zones = [
                    Zone::Graveyard,
                    Zone::Hand,
                    Zone::Library,
                    Zone::Battlefield,
                    Zone::Exile,
                    Zone::Command,
                    Zone::Stack,
                ];
                zones.into_iter().flat_map(|z| g.find(z, f, ctx)).collect()
            }
        };
        for id in these {
            g.card_mut(id).intensity += n;
        }
        Ok(())
    }
}
