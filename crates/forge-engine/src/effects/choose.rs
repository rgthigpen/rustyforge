//! Choosing a colour, a type or a player for a card to refer to later.

use std::sync::Arc;

use forge_cards::ApiType;
use forge_cards::mana::Colors;

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::replace::What;
use crate::rules::{Defined, Op};
use crate::state::{Chosen, Ctx, Game, Step, Target};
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
                (None, "Creature") => l.types.creatures().to_vec(),
                (None, "Basic Land") => ["Plains", "Island", "Swamp", "Mountain", "Forest"].map(str::to_owned).to_vec(),
                (None, kind) => return Err(r.bad("Type", kind)),
            };
            types.retain(|t| !not.contains(&t.as_str()));
            Kind::Type(types)
        }
        ApiType::ChoosePlayer => Kind::Player(l.defined(r.get("Choices").unwrap_or("Player"))?),
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(Arc::new(Choose { who: aim.who("You")?, what }))))
}

impl Act for Choose {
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
                    let Some(i) = pick(Question::Color, texts(names))? else { continue };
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
