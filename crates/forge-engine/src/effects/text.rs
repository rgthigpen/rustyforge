//! Changing words in the text of cards.

use std::sync::Arc;

use forge_cards::ApiType;

use super::{Act, Io};
use crate::decide::{Choice, Question, Wanted};
use crate::lasting::Until;
use crate::layers::What;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Defined, Op};
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;
use crate::words::Reworded;

const COLORS: [&str; 5] = ["White", "Blue", "Black", "Red", "Green"];

/// Java: `ChangeTextEffect`.
#[derive(Debug)]
struct ChangeText {
    what: Defined,
    words: Vec<Change>,
    lasts: bool,
}

/// One word becomes another one, each chosen out of these.
#[derive(Debug)]
struct Change {
    color: bool,
    old: Vec<String>,
    new: Vec<String>,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::ChangeText {
        return Ok(None);
    }
    let mut words = Vec::new();
    for (key, color) in [("ChangeColorWord", true), ("ChangeTypeWord", false)] {
        let Some(text) = r.get(key) else { continue };
        let (old, new) = text.split_once(' ').ok_or_else(|| r.bad(key, text))?;
        let list = |word: &str| -> Lowered<Vec<String>> {
            match word {
                "Choose" if color => Ok(COLORS.map(str::to_owned).to_vec()),
                "ChooseBasicLandType" => l.types_to_choose("Basic Land").ok_or_else(|| r.bad(key, text)),
                "ChooseCreatureType" => l.types_to_choose("Creature").ok_or_else(|| r.bad(key, text)),
                // "Any" is every color, which only a card that is always on does
                "Any" => Err(r.bad(key, text)),
                word => Ok(vec![word.to_owned()]),
            }
        };
        let mut new = list(new)?;
        if let Some(never) = r.get("ForbiddenNewTypes").filter(|_| !color) {
            new.retain(|t| !never.split(',').any(|n| n == t));
        }
        words.push(Change { color, old: list(old)?, new });
    }
    let lasts = match r.get("Duration") {
        None => false,
        Some("Permanent") => true,
        Some(d) => return Err(r.bad("Duration", d)),
    };
    Ok(Some(Op::Act(Arc::new(ChangeText { what: aim.who("Self")?, words, lasts }))))
}

impl Act for ChangeText {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let mut what = Vec::new();
        for change in &self.words {
            let mut pick = |g: &mut Game, from: &[&String]| -> Result<Option<String>, Stop> {
                if let [only] = from {
                    return Ok(Some((*only).clone()));
                }
                let name = |w: &&String| if change.color { w.to_lowercase() } else { (*w).clone() };
                let choices = from.iter().map(|w| Choice::Text(name(w))).collect();
                let question = Question::Choose(if change.color { Wanted::Colors } else { Wanted::Type });
                let picked = g.ask(io, ctx.you, question, source, choices, 1, 1)?;
                Ok(picked.first().map(|i| from[*i].clone()))
            };
            let Some(old) = pick(g, &change.old.iter().collect::<Vec<_>>())? else { continue };
            let others: Vec<_> = change.new.iter().filter(|w| **w != old).collect();
            let Some(new) = pick(g, &others)? else { continue };
            g.note(Kind::Other, |s| s.text(format!("{old} becomes {new}")));
            what.push(What::Words(Arc::new(Reworded { color: change.color, old, new })));
        }
        let cards = g.defined_cards(&self.what, ctx, steps);
        let before: Vec<_> = cards.iter().map(|o| (o.id, Arc::clone(&g.card(o.id).rules))).collect();
        let until = if self.lasts { Vec::new() } else { vec![Until::EndOfTurn] };
        g.alter(cards, what, until);
        g.refresh();
        for (id, rules) in before {
            g.reword_stack(id, &rules);
        }
        Ok(())
    }
}
