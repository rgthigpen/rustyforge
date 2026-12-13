//! Creatures that crew, saddle or station something, and what a permanent can be besides: suspected,
//! solved, harnessed. Java: `AlterAttributeEffect`, `MagicStack.add` and `StaticAbilityTapPowerValue`.

use std::sync::{Arc, LazyLock};

use forge_cards::CoreType;

use crate::cost::{Bill, Of};
use crate::events::Happened;
use crate::lasting::Until;
use crate::layers::What;
use crate::lower::alternative;
use crate::rules::{
    AbilityChange, Activated, Amount, Base, CounterKind, Filter, Gained, Kw, KwSet, Prop, Static, Tag, Use,
};
use crate::state::{CardId, Cause, Ctx, Game, Obj, Paid, PlayerId, Root, Snap, Target};
use crate::statics::{Law, Rule, TapPower};

/// What a suspected creature has: menace, and that it can't block.
static SUSPECTED: LazyLock<Arc<AbilityChange>> = LazyLock::new(|| {
    let mut itself = alternative(Base::Core(CoreType::Creature));
    itself.props.push((false, Prop::SelfCard));
    let law =
        Law { rule: Rule::CantBlock(Some(Filter(vec![itself]))), conditions: Vec::new(), zones: None, ignore: None };
    let statics = vec![Arc::new(Static::Law(law))];
    let gain = Gained { kws: KwSet::EMPTY.with(Kw::Menace), statics, ..Gained::default() };
    Arc::new(AbilityChange { gain, ..AbilityChange::default() })
});

/// Who crewed or saddled something this turn, and how often that happened.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Riders {
    pub times: i32,
    pub by: Vec<Obj>,
}

/// What a permanent can be made, and stop being.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Attribute {
    Prepared,
    Saddled,
    Suspected,
    Solved,
    Harnessed,
}

/// What only triggers about these ask for.
#[derive(Clone, Debug, PartialEq)]
pub struct Ridden {
    /// Saddled, and not crewed.
    pub saddled: bool,
    pub card: Option<Filter>,
    /// One of them was like this.
    pub by: Option<Filter>,
    pub first: bool,
    pub number: Option<Amount>,
}

impl Game {
    /// How much power a creature adds where creatures are tapped for their power together.
    pub(crate) fn tap_power(&self, card: &Snap, bill: &Bill<'_>) -> i32 {
        let Of::Ability(a) = bill.of else { return card.now.power.max(0) };
        self.tap_power_for(card, a, bill.ctx, bill.payer)
    }

    /// The same for an ability that was paid for already, with the power that the creature has by now.
    pub(crate) fn tap_power_paid(&self, card: &Snap, ctx: &Ctx) -> i32 {
        // Java: `TappedCards` are the cards themselves, not as they were when they were tapped
        let now = self.known(card.obj);
        let card = now.as_deref().unwrap_or(card);
        if !self.is_current(card.obj) {
            // nothing changes a card any more that is not there, not even what it says itself
            let counters = card.counters(&CounterKind::P1P1) - card.counters(&CounterKind::M1M1);
            return (card.base.power + counters).max(0);
        }
        let Some(Root::Activated(a)) = &ctx.root else { return card.now.power.max(0) };
        self.tap_power_for(card, a, ctx, ctx.you)
    }

    fn tap_power_for(&self, card: &Snap, a: &Activated, ctx: &Ctx, p: PlayerId) -> i32 {
        let bill = Bill { ctx, payer: p, of: Of::Ability(a), steps: None };
        let mut toughness = false;
        let mut more = 0;
        self.each_law(
            |rule| matches!(rule, Rule::TapPower { .. }),
            |rule, ctx| {
                let Rule::TapPower { card: f, abilities, value } = rule else { return };
                if f.as_ref().is_none_or(|f| self.matches(f, card, ctx))
                    && abilities.iter().any(|f| self.sa_matches(f, &bill, ctx))
                {
                    match value {
                        TapPower::Toughness => toughness = true,
                        TapPower::More(n) => more += self.amount(n, &self.ctx(card.obj.id), &[]),
                    }
                }
            },
        );
        if toughness { card.now.toughness.max(0) } else { (card.now.power + more).max(0) }
    }

    /// Creatures were tapped for an ability that is on the stack now.
    pub(crate) fn rode_event(&mut self, id: CardId, a: &Activated, by: &[Arc<Snap>]) {
        let (how, kinds): (_, &[&str]) = match a.tag {
            Tag::Crew => (Use::Crew, &["Vehicle"]),
            Tag::Saddle => (Use::Saddle, &["Mount"]),
            Tag::Station => (Use::Station, &["Spacecraft", "Planet"]),
            _ => return,
        };
        let card = self.snap(id);
        if !kinds.iter().any(|k| card.types().has_subtype(k)) {
            return;
        }
        for rider in by {
            let cause = Cause {
                card: Some(Arc::clone(&card)),
                target: Some(Target::Card(rider.obj)),
                target_snap: Some(Arc::clone(rider)),
                ..Cause::default()
            };
            self.happen(Happened::Used { how, by: Arc::clone(rider), card: Arc::clone(&card) }, cause);
        }
    }

    /// The ability that crews or saddles something has resolved.
    pub(crate) fn ridden(&mut self, id: CardId, saddled: bool, by: Vec<Arc<Snap>>) {
        let marks = &mut self.card_mut(id).marks;
        let riders = if saddled { &mut marks.saddled } else { &mut marks.crewed };
        riders.times += 1;
        riders.by.extend(by.iter().map(|s| s.obj));
        let card = self.snap(id);
        let cause = Cause { card: Some(Arc::clone(&card)), more_targets: by.clone(), ..Cause::default() };
        self.happen(Happened::Ridden { card, saddled, by }, cause);
    }

    pub(crate) fn ridden_matches(
        &self,
        r: &Ridden,
        card: &Arc<Snap>,
        saddled: bool,
        by: &[Arc<Snap>],
        ctx: &Ctx,
    ) -> bool {
        let marks = &self.card(card.obj.id).marks;
        let times = if saddled { marks.saddled.times } else { marks.crewed.times };
        r.saddled == saddled
            && r.card.as_ref().is_none_or(|f| self.matches(f, card, ctx))
            && r.by.as_ref().is_none_or(|f| by.iter().any(|c| self.matches(f, c, ctx)))
            && (!r.first || times == 1)
            && r.number.as_ref().is_none_or(|n| i32::try_from(by.len()) == Ok(self.amount(n, ctx, &[])))
    }

    /// Whether a card crewed or saddled the source this turn, or was crewed by it.
    pub(crate) fn rode(&self, prop: &Prop, card: &Snap, ctx: &Ctx) -> bool {
        let source = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        match prop {
            Prop::CrewedThisTurn => source.marks.crewed.by.contains(&card.obj),
            Prop::SaddledThisTurn => source.marks.saddled.by.contains(&card.obj),
            _ => card.marks.crewed.by.contains(&source.obj),
        }
    }

    /// Something becomes or stops being suspected, solved and so on. False if it can't.
    pub(crate) fn set_attribute(&mut self, o: Obj, what: Attribute, on: bool, ctx: &Ctx) -> bool {
        let id = o.id;
        match what {
            Attribute::Prepared if on => {
                if self.card(id).prepared.is_some() {
                    return false;
                }
                self.prepare(id, ctx.you);
                return self.card(id).prepared.is_some();
            }
            Attribute::Prepared => self.unprepare(id),
            Attribute::Saddled if on => {
                let by = ctx.paid.iter().filter(|(how, _)| *how == Paid::Tapped);
                let by = by.map(|(_, c)| Arc::clone(c)).collect();
                self.ridden(id, true, by);
            }
            Attribute::Saddled => self.card_mut(id).marks.saddled = Riders::default(),
            Attribute::Suspected => {
                if on && self.cant_be_suspected(id) {
                    return false;
                }
                if on != self.card(id).marks.suspected {
                    self.card_mut(id).marks.suspected = on;
                    if on {
                        let what = vec![What::Abilities(Arc::clone(&SUSPECTED))];
                        self.alter(vec![o], what, vec![Until::Absolved(o)]);
                    } else {
                        self.end(|u| *u == Until::Absolved(o));
                    }
                }
            }
            Attribute::Harnessed => self.card_mut(id).marks.harnessed = on,
            Attribute::Solved => self.card_mut(id).marks.solved = on,
        }
        if what == Attribute::Solved {
            let card = self.snap(id);
            let cause = Cause { card: Some(Arc::clone(&card)), player: Some(ctx.you), ..Cause::default() };
            self.happen(Happened::Solved { card, player: ctx.you }, cause);
        }
        true
    }
}
