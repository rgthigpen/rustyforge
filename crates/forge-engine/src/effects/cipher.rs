//! Cards encoded on creatures. Java: `EncodeEffect`.

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::rules::Zone;
use crate::state::{Ctx, Game, Step};
use crate::turn::Stop;

/// The spell may exile itself encoded on a creature that its controller has.
#[derive(Debug)]
pub(crate) struct Encode;

impl Act for Encode {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let (source, you) = (ctx.source.obj, ctx.you);
        let creatures = |g: &Game| -> Vec<_> {
            let own = g.battlefield.iter().copied().filter(|id| g.card(*id).controller == g.card(source.id).controller);
            own.filter(|id| g.card(*id).rules.is(forge_cards::CoreType::Creature)).collect()
        };
        let able = creatures(g);
        // Java: `host.isToken()` is not true of the copy of a spell
        let token = g.card(source.id).token && !g.card(source.id).cast.is_some_and(|c| c.copied);
        if !g.is_current(source) || token || able.is_empty() {
            return Ok(());
        }
        let question = Question::May("exile it encoded on a creature".to_owned());
        if !g.ask_yes(io, you, question, Some(source.id))? {
            return Ok(());
        }
        g.move_cards(io, &[source.id], Zone::Exile)?;
        let choices = able.into_iter().map(Choice::Card).collect();
        let question = Question::Find("a creature to encode it on".to_owned());
        let Some(&on) = g.ask_cards(io, you, question, Some(source.id), choices, 1, 1)?.first() else { return Ok(()) };
        if g.card(source.id).zone == Zone::Exile {
            g.card_mut(source.id).encoded_on = Some(g.obj(on));
        }
        Ok(())
    }
}
