//! What permanents become: prepared, saddled, suspected, ..., and cards in exile: plotted. Java:
//! `AlterAttributeEffect`.

use std::sync::Arc;

use rf_cards::ability::Ability;
use rf_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::crew::Attribute;
use crate::decide::Question;
use crate::layers::{AbilityChange, Casting, Gained, What};
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{Alt, CardRules, Defined, Face, Op, Zone};
use crate::state::{CardId, Ctx, Game, Obj, PlayerId, Step, Target};
use crate::turn::Stop;

#[derive(Debug)]
struct Alter {
    what: Defined,
    attribute: Attribute,
    on: bool,
    /// Asked first, with this text.
    optional: Option<String>,
    remember: bool,
}

pub(super) fn lower(_: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::AlterAttribute {
        return Ok(None);
    }
    if r.get("Attributes") == Some("Plotted") && r.get("Activate").is_none() {
        return Ok(Some(Op::Act(Arc::new(Plot(aim.who("Self")?)))));
    }
    if r.get("Attributes") == Some("Commander") {
        let on = r.get("Activate").is_none() || r.flag("Activate")?;
        // what a permanent was made of becomes one as well, and only its owner's
        r.get("IncludeAllComponentCards");
        return Ok(Some(Op::Act(Arc::new(Lead { what: aim.who("Self")?, on }))));
    }
    let attribute = match r.need("Attributes")? {
        "Prepared" => Attribute::Prepared,
        "Saddle" | "Saddled" => Attribute::Saddled,
        "Suspect" | "Suspected" => Attribute::Suspected,
        "Solve" | "Solved" => Attribute::Solved,
        "Harnessed" => Attribute::Harnessed,
        "Dives" | "Diving" => Attribute::Diving,
        other => return Err(r.bad("Attributes", other)),
    };
    let text = r.get("SpellDescription").unwrap_or("change it");
    let alter = Alter {
        what: aim.who("Self")?,
        attribute,
        on: r.get("Activate").is_none() || r.flag("Activate")?,
        optional: r.get("Optional").map(|_| text.to_owned()),
        remember: r.flag("RememberAltered")?,
    };
    // nothing Java prepares is remembered
    if alter.remember && attribute == Attribute::Prepared {
        return Err(r.bad("RememberAltered", "True"));
    }
    Ok(Some(Op::Act(Arc::new(alter))))
}

/// Whether this says that something enters prepared.
pub(crate) fn is_enters_prepared(a: &Ability) -> bool {
    let params = a.params.iter().filter(|(k, _)| !k.contains("Desc"));
    a.api == ApiType::AlterAttribute && params.eq([("DB", "AlterAttribute"), ("Attributes", "Prepared")])
}

#[derive(Debug)]
struct Plot(Defined);

impl Act for Plot {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.0, ctx, steps) {
            if g.is_current(o) {
                g.make_plotted(o.id);
            }
        }
        Ok(())
    }
}

impl Game {
    /// A plotted card can be cast later even if it does not have plot, or only had it where it was. Java:
    /// `GameActionUtil.getAlternativeCosts` only asks `Card.isPlotted`.
    pub(crate) fn allow_plotted(&mut self, id: CardId) {
        let rules = &self.card(id).rules;
        if !rules.is(CoreType::Land) && !rules.ways.iter().any(|way| way.alt == Alt::Plotted) {
            let casting = Casting { ways: vec![Arc::new(crate::ways::plotted())], ..Casting::default() };
            let change = AbilityChange { gain: Gained { casting, ..Gained::default() }, ..AbilityChange::default() };
            self.alter(vec![self.obj(id)], vec![What::Abilities(Arc::new(change))], Vec::new());
        }
    }

    /// Java: `Card.setForetold`, and `setForetoldCostByEffect` if it can be cast for its mana cost less two.
    pub(crate) fn foretell_it(&mut self, o: Obj, by_effect: bool) {
        self.card_mut(o.id).foretold = true;
        let cost = self.card(o.id).whole.mana_cost.clone();
        if let Some(mut mana) = cost.filter(|_| by_effect) {
            mana.generic -= mana.generic.clamp(0, 2);
            let casting = Casting { ways: vec![Arc::new(crate::ways::foretold(mana))], ..Casting::default() };
            let change = AbilityChange { gain: Gained { casting, ..Gained::default() }, ..AbilityChange::default() };
            self.alter(vec![o], vec![What::Abilities(Arc::new(change))], Vec::new());
        }
    }
}

/// Makes cards their owner's commanders, or ends that.
#[derive(Debug)]
struct Lead {
    what: Defined,
    on: bool,
}

impl Act for Lead {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.what, ctx, steps) {
            let parts = g.other_parts(o);
            for part in [o].into_iter().chain(parts).filter(|o| g.is_current(*o)).collect::<Vec<_>>() {
                g.set_commander(part.id, self.on);
            }
        }
        Ok(())
    }
}

impl Act for Alter {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let cards = g.defined_cards(&self.what, ctx, steps);
        if let Some(text) = &self.optional
            && !g.ask_yes(io, ctx.you, Question::May(text.clone()), Some(ctx.source.obj.id))?
        {
            return Ok(());
        }
        for o in cards {
            if g.on_battlefield(o) && g.set_attribute(o, self.attribute, self.on, ctx) && self.remember {
                g.remember(ctx, [Target::Card(o)]);
            }
        }
        Ok(())
    }
}

impl Game {
    /// A copy of its other spell waits in exile until it is cast or the permanent leaves.
    ///
    /// Java: `CardCloneStates.get` adds a face that is missing as another front, and `CardCopyService` asks for all
    /// faces that the card itself has. So what mutated or became a copy of something else can still be prepared,
    /// and what waits in exile then is a copy of its front. By the rules it has no other spell.
    pub(crate) fn prepare(&mut self, id: CardId, by: PlayerId) {
        let card = self.card(id);
        let has = |rules: &Arc<CardRules>| rules.face(Face::PreparedSpell).is_some();
        let (real, own) = (has(card.original()), has(&card.whole));
        if card.prepared.is_some() || !real && !own {
            return;
        }
        let copy = self.create(Arc::clone(self.card(id).original()), by, Zone::Exile, true);
        if real {
            self.show_face(copy, Face::PreparedSpell);
        }
        self.player_mut(by).exile.push(copy);
        let time = self.tick();
        let spell = self.card_mut(copy);
        (spell.prepared_by, spell.timestamp) = (Some(id), time);
        self.card_mut(id).prepared = Some(copy);
    }

    pub(crate) fn unprepare(&mut self, id: CardId) {
        let Some(copy) = self.card_mut(id).prepared.take() else { return };
        if self.card(copy).zone == Zone::Exile {
            let owner = self.card(copy).owner;
            self.player_mut(owner).exile.retain(|c| *c != copy);
            let copy = self.card_mut(copy);
            (copy.zone, copy.stay) = (Zone::Nowhere, copy.stay + 1);
        }
    }
}
