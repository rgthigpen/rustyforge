//! What only digital cards do: drafting from a spellbook, and intensity.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::events::Arrival;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Amount, CardRules, Defined, Effect, Face, Filter, Op, Zone};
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

/// Java: `HeistEffect`.
#[derive(Debug)]
struct Heist {
    who: Defined,
    amount: Amount,
    /// Lets the cards be played that were taken.
    play: Arc<Effect>,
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
            // nothing looks at that here
            r.get("TriggerZones");
            // Thoughtsteal Sprites spells Vendilion Clique with two l, and Java crashes on it. Decided on 2026-12-17: the card
            // that is meant is offered.
            let names = r.need("Spellbook")?.split(',').map(|n| n.replace(';', ",").replace("Vendillion", "Vendilion"));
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
        ApiType::Heist => Arc::new(Heist {
            who: aim.who("Opponent")?,
            amount: l.amount(r.get("Num").unwrap_or("1"))?,
            play: l.recalling().effect_of_lines(
                "SVar:KwEffect:DB$ Effect | Name$ CARDNAME's Heist Effect | StaticAbilities$ KwPlay | Duration$ Permanent \
                 | RememberObjects$ DelayTriggerRememberedLKI | ForgetOnMoved$ Exile\n\
                 SVar:KwPlay:Mode$ Continuous | MayPlay$ True | MayPlayIgnoreType$ True | EffectZone$ Command \
                 | Affected$ Card.IsRemembered | AffectedZone$ Exile | Description$ You may play the heisted card for as \
                 long as it remains exiled, and mana of any type can be spent to cast it.",
            )?,
        }),
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Act for Heist {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(&from) = g.defined_players(&self.who, ctx, steps).first() else { return Ok(()) };
        let mut taken = Vec::new();
        for _ in 0..g.amount(&self.amount, ctx, steps) {
            let mut pool = g.player(from).library.clone();
            pool.retain(|id| !g.card(*id).rules.is(CoreType::Land));
            if pool.is_empty() {
                continue;
            }
            let offered = io[usize::from(ctx.you.0)].offered_cards(g, ctx.you, &pool, OFFERED).unwrap_or_else(|| {
                g.rng.shuffle(&mut pool);
                pool.truncate(OFFERED);
                pool
            });
            let choices = offered.into_iter().map(Choice::Card).collect();
            let question = Question::Find("a card to heist".to_owned());
            let picked = g.ask_cards(io, ctx.you, question, Some(ctx.source.obj.id), choices, 1, 1)?;
            let how =
                Arrival { exiled_with: g.exiling(ctx, Zone::Exile), exiled_by: Some(ctx.you), ..Arrival::default() };
            for o in g.move_cards_with(io, &picked, Zone::Exile, &how)? {
                if g.card(o.id).zone == Zone::Exile {
                    g.show_face(o.id, Face::FaceDown);
                    g.card_mut(o.id).seen_by.push(ctx.you);
                }
                taken.push(Target::Card(o));
            }
        }
        if !taken.is_empty() {
            g.run_nested(io, &self.play, &mut Ctx { recalled: taken, ..ctx.clone() }, &[])?;
        }
        Ok(())
    }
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
            // it goes to a hand: nobody else is told which
            g.note(Kind::Other, |s| {
                s.player(p).verb("drafts").t(" a card").own(vec![p]).player(p).verb("drafts").t(" ").real(id)
            });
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
