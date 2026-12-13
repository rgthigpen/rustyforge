//! Choosing a colour, a type or a player for a card to refer to later.

use std::sync::Arc;

use forge_cards::ApiType;
use forge_cards::mana::Colors;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::replace::What;
use crate::rules::{Defined, Filter, Op, Zone};
use crate::state::{CardId, Chosen, Ctx, Game, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
struct Choose {
    who: Defined,
    what: Kind,
}

#[derive(Debug)]
enum Kind {
    /// Java: `ChooseColorEffect`.
    Color(Vec<&'static str>),
    /// Java: `ChooseTypeEffect`.
    Type(Vec<String>),
    /// Java: `ChoosePlayerEffect`.
    Player(Defined),
    /// Java: `ChooseSourceEffect`. Something that could deal damage.
    Source { filter: Option<Filter>, remember: bool },
}

const COLORS: [&str; 5] = ["white", "blue", "black", "red", "green"];

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let what = match api {
        ApiType::ChooseColor => {
            let listed = |key: &str| r.get(key).map(|list| list.split(',').map(str::to_lowercase).collect::<Vec<_>>());
            let (only, not) = (listed("Choices"), listed("Exclude").unwrap_or_default());
            let offered =
                |c: &&str| only.as_ref().is_none_or(|l| l.iter().any(|o| o == c)) && !not.iter().any(|n| n == c);
            Kind::Color(COLORS.into_iter().filter(offered).collect())
        }
        ApiType::ChooseType => {
            let not: Vec<_> = r.get("InvalidTypes").into_iter().flat_map(|l| l.split(',')).collect();
            let mut types: Vec<String> = match (r.get("ValidTypes"), r.need("Type")?) {
                (Some(list), _) => list.split(',').map(str::to_owned).collect(),
                (None, "Creature") => l.types.creatures().iter().cloned().collect(),
                (None, "Basic Land") => ["Plains", "Island", "Swamp", "Mountain", "Forest"].map(str::to_owned).to_vec(),
                (None, kind) => return Err(r.bad("Type", kind)),
            };
            types.retain(|t| !not.contains(&t.as_str()));
            Kind::Type(types)
        }
        ApiType::ChoosePlayer => Kind::Player(l.defined(r.get("Choices").unwrap_or("Player"))?),
        ApiType::ChooseSource => Kind::Source {
            filter: r.get("Choices").map(|f| l.filter(f)).transpose()?,
            remember: r.flag("RememberChosen")?,
        },
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(Arc::new(Choose { who: aim.who("You")?, what }))))
}

impl Act for Choose {
    fn colors(&self) -> Option<u8> {
        let Kind::Color(colors) = &self.what else { return None };
        Some(COLORS.iter().enumerate().filter(|(_, c)| colors.contains(c)).fold(0, |set, (k, _)| set | 1 << k))
    }

    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        for p in g.defined_players(&self.who, ctx, steps) {
            let texts = |list: Vec<String>| list.into_iter().map(Choice::Text).collect::<Vec<_>>();
            let mut pick = |question, choices: Vec<Choice>| -> Result<Option<usize>, Stop> {
                Ok(g.ask(io, p, question, source, choices, 1, 1)?.first().copied())
            };
            let choose: Box<dyn Fn(&mut Chosen)> = match &self.what {
                Kind::Color(colors) => {
                    let names = colors.iter().map(|c| (*c).to_owned()).collect();
                    // for mana it can be settled already
                    let kind = ctx.choose.first().copied();
                    let settled = kind.and_then(|k| colors.iter().position(|c| COLORS.get(k) == Some(c)));
                    let picked = if settled.is_some() { settled } else { pick(Question::Color, texts(names))? };
                    let Some(i) = picked else { continue };
                    let name = colors[i][..1].to_uppercase() + &colors[i][1..];
                    let color = Colors::from_name(&name).unwrap_or_default();
                    Box::new(move |c| c.colors = color)
                }
                Kind::Type(types) => {
                    let Some(i) = pick(Question::Type, texts(types.clone()))? else { continue };
                    let name = types[i].clone();
                    Box::new(move |c| c.kind = Some(name.clone()))
                }
                Kind::Player(from) => {
                    let players = g.defined_players(from, ctx, steps);
                    let choices = players.iter().copied().map(Choice::Player).collect();
                    let Some(i) = pick(Question::Player, choices)? else { continue };
                    let player = players[i];
                    Box::new(move |c| c.player = Some(player))
                }
                Kind::Source { filter, remember } => {
                    let choices = g.damage_sources(filter.as_ref(), ctx);
                    let cards = choices.iter().copied().map(Choice::Card).collect();
                    let Some(i) = pick(Question::Source, cards)? else { continue };
                    let card = g.obj(choices[i]);
                    if *remember {
                        g.remember(ctx, [Target::Card(card)]);
                    }
                    Box::new(move |c| c.cards = vec![card])
                }
            };
            // something that enters is told while it is not there yet
            let entering = ctx.attempt.as_deref_mut().filter(|e| e.affected == Target::Card(ctx.source.obj));
            if let Some(What::Move { how, .. }) = entering.map(|e| &mut e.what) {
                choose(&mut how.chosen);
            } else if g.is_current(ctx.source.obj) {
                choose(&mut g.card_mut(ctx.source.obj.id).chosen);
            }
            choose(&mut Arc::make_mut(&mut ctx.source).chosen);
        }
        Ok(())
    }
}

impl Game {
    /// Permanents, spells, sources of abilities on the stack and what those are about, and emblems.
    fn damage_sources(&self, filter: Option<&Filter>, ctx: &Ctx) -> Vec<CardId> {
        let mut out = self.battlefield.clone();
        let mut add = |id: CardId| {
            if !out.contains(&id) {
                out.push(id);
            }
        };
        let cards = |list: &[Target]| {
            let cards = list.iter().filter_map(|t| if let Target::Card(o) = t { Some(o.id) } else { None });
            cards.collect::<Vec<_>>()
        };
        for item in self.stack.iter().rev() {
            add(item.ctx.source.obj.id);
            let about =
                item.ctx.cause.iter().flat_map(|c| c.card.iter().map(|s| s.obj.id).chain(cards(c.target.as_slice())));
            about.for_each(&mut add);
            item.steps.iter().flat_map(|s| cards(&s.targets)).for_each(&mut add);
        }
        self.cards_in(Zone::Command).into_iter().for_each(add);
        out.retain(|id| filter.is_none_or(|f| self.matches(f, &self.snap(*id), ctx)));
        out
    }
}

/// Java: `CleanUpEffect` with `ClearChosenCard`.
#[derive(Debug)]
struct ForgetChosen {
    remembered: bool,
    cards: bool,
    colors: bool,
}

pub(crate) fn forget_chosen(remembered: bool, cards: bool, colors: bool) -> Arc<dyn Act> {
    Arc::new(ForgetChosen { remembered, cards, colors })
}

impl Act for ForgetChosen {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let forget = |chosen: &mut Chosen| {
            if self.cards {
                chosen.cards.clear();
            }
            if self.colors {
                chosen.colors = Colors::NONE;
            }
        };
        if g.is_current(ctx.source.obj) {
            forget(&mut g.card_mut(ctx.source.obj.id).chosen);
        }
        forget(&mut Arc::make_mut(&mut ctx.source).chosen);
        if self.remembered {
            g.forget_all(ctx);
        }
        Ok(())
    }
}
