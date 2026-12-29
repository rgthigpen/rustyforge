//! Copying spells and countering them.

use std::sync::Arc;

use rf_cards::ApiType;

use super::copy::Except;
use super::{Act, Io};
use crate::chars::mana_value;
use crate::decide::{Choice, Question, Wanted};
use crate::events::Arrival;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::quirks::Quirk;
use crate::replace::{self, Attempt};
use crate::rules::{Amount, CardRules, Defined, Face, Filter, Op, Zone};
use crate::state::{CardId, Cast, Ctx, Game, Obj, PlayerId, StackItem, Step, Target};
use crate::turn::Stop;
use crate::watched::{Spell, SpellFilter, Thing};

/// Java: `CopySpellAbilityEffect`.
#[derive(Debug)]
struct Copy {
    what: What,
    who: Defined,
    amount: Amount,
    new_targets: bool,
    optional: bool,
    remember: bool,
    /// Nothing can copy this itself.
    cant_be_copied: bool,
    others: Option<Others>,
    /// How the copies of the card differ from it.
    except: Option<Except>,
    /// The card itself goes back onto the stack as the copy. Java: `UseOriginalHost$`.
    original_host: bool,
}

/// Copies that target something else each.
#[derive(Debug)]
enum Others {
    /// Whatever matches and could be targeted but is not, or only one of those.
    Each { filter: Filter, only_one: bool },
    /// These, if they can be targeted. Instead of a player it can be a permanent of theirs.
    These(Defined),
}

#[derive(Clone, Debug)]
enum What {
    /// The spell this effect is part of.
    Itself,
    /// The spell with epic that made the effect in the command zone, without its last part.
    Epic,
    /// Wherever it is by now.
    Spells(Defined),
    /// Whatever is like this on the stack.
    Valid(SpellFilter),
    /// What the source remembers: spells as they were on the stack, and for each card the spell it has where it is
    /// now, without targets. Java: `AbilityUtils.getDefinedSpellAbilities` with `Remembered`.
    Remembered,
}

/// Java: `CounterEffect`, for what the plain one does not know.
#[derive(Debug)]
struct Counter {
    what: What,
    to: Zone,
    bottom: bool,
    optional: bool,
    remember: bool,
    /// Whether it can be countered or not.
    remember_anyway: bool,
    remember_cost: bool,
    /// Destroys what a countered ability came from.
    destroy: bool,
    /// Remembers the spells and abilities themselves.
    remember_item: bool,
    /// The cards that were spliced onto it are remembered, even if it is not countered.
    remember_spliced: bool,
    /// Only what would destroy one of these.
    destroyer_of: Option<Filter>,
    /// One of these is chosen instead of `to`.
    places: Vec<(String, Zone, bool)>,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let op: Arc<dyn Act> = match api {
        ApiType::CopySpellAbility => {
            let what = match r.get("Defined") {
                Some("Parent") => What::Itself,
                Some("EffectSource") if r.flag("Epic")? => What::Epic,
                Some(d) if d.starts_with("ValidStack ") => What::Valid(l.spell_filter(&d["ValidStack ".len()..])?),
                Some("Remembered") => What::Remembered,
                Some(
                    d @ ("TriggeredSpellAbility" | "TriggeredSourceSA" | "Targeted" | "Spawner>TriggeredSpellAbility"),
                ) => {
                    aim.mark();
                    What::Spells(l.defined_with(d, aim.targets)?)
                }
                Some(d) => return Err(r.bad("Defined", d)),
                None if aim.targets => What::Spells(aim.who("Self")?),
                None => return Err("param CopySpellAbility without Defined".to_owned()),
            };
            let differs = ["NonLegendary", "SetPower", "SetToughness", "AddTypes", "SetColor", "SetLoyalty"];
            let original_host = r.flag("UseOriginalHost")?;
            if original_host && !matches!(what, What::Remembered) {
                return Err("param CopySpellAbility UseOriginalHost".to_owned());
            }
            Arc::new(Copy {
                original_host,
                what,
                except: differs.iter().any(|key| r.get(key).is_some()).then(|| Except::lower(l, r)).transpose()?,
                who: l.defined_with(r.get("Controller").unwrap_or("You"), aim.targets)?,
                amount: l.amount(r.get("Amount").unwrap_or("1"))?,
                new_targets: r.get("MayChooseTarget").is_some(),
                cant_be_copied: r.get("CantCopy").is_some(),
                others: match (r.get("CopyForEachCanTarget"), r.get("DefinedTarget")) {
                    (Some(f), _) => {
                        Some(Others::Each { filter: l.filter(f)?, only_one: r.get("ChooseOnlyOne").is_some() })
                    }
                    (None, Some(d)) => Some(Others::These(l.defined_with(d, aim.targets)?)),
                    (None, None) => None,
                },
                optional: r.get("Optional").is_some(),
                remember: r.get("RememberNewCard").is_some() || r.get("RememberCopies").is_some(),
            })
        }
        ApiType::ChangeX => {
            aim.mark();
            Arc::new(ChangeX {
                what: l.defined_with(r.need("Defined")?, aim.targets)?,
                value: l.amount(r.need("Value")?)?,
            })
        }
        ApiType::Counter => {
            let what = match r.get("Defined") {
                Some(d @ ("TriggeredSpellAbility" | "TriggeredSourceSA" | "Targeted" | "Remembered")) => {
                    aim.mark();
                    What::Spells(l.defined_with(d, aim.targets)?)
                }
                Some(d) if d.starts_with("ValidStack ") => {
                    aim.mark();
                    What::Valid(l.spell_filter(&d["ValidStack ".len()..])?)
                }
                Some(d) => return Err(r.bad("Defined", d)),
                None => {
                    if !aim.targets {
                        return Err("param Counter without Defined".to_owned());
                    }
                    What::Spells(aim.who("Self")?)
                }
            };
            let place = |name: &str| {
                Ok(match name {
                    "Graveyard" => (Zone::Graveyard, false),
                    "Exile" => (Zone::Exile, false),
                    "Hand" => (Zone::Hand, false),
                    "Battlefield" => (Zone::Battlefield, false),
                    "TopOfLibrary" => (Zone::Library, false),
                    "BottomOfLibrary" => (Zone::Library, true),
                    z => return Err(r.bad("Destination", z)),
                })
            };
            let (to, bottom) = place(r.get("Destination").unwrap_or("Graveyard"))?;
            let places = r.get("DestinationChoice").into_iter().flat_map(|t| t.split(','));
            let places = places.map(|name| place(name).map(|(zone, last)| (name.to_owned(), zone, last)));
            let places = places.collect::<Lowered<_>>()?;
            Arc::new(Counter {
                what,
                to,
                bottom,
                optional: r.get("Optional").is_some(),
                remember: r.get("RememberCountered").is_some(),
                remember_anyway: r.get("RememberForCounter").is_some(),
                remember_cost: r.get("RememberCounteredCMC").is_some(),
                destroy: r.get("DestroyPermanent").is_some(),
                remember_item: r.get("RememberCounteredSA").is_some(),
                remember_spliced: r.get("RememberSplicedOntoCounteredSpell").is_some(),
                destroyer_of: r.get("ConditionWouldDestroy").map(|f| l.filter(f)).transpose()?,
                places,
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

/// Java: `ChangeXEffect`.
#[derive(Debug)]
struct ChangeX {
    what: Defined,
    value: Amount,
}

impl Act for ChangeX {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.value, ctx, steps);
        let items = g.spells(&What::Spells(self.what.clone()), ctx, steps);
        // what triggered as a spell was cast can have seen it before it had a place on the stack
        let same = |i: &StackItem, at: &StackItem| {
            i.ctx.item == at.ctx.item || i.spell.is_some() && i.spell == at.spell && g.is_current(i.ctx.source.obj)
        };
        let places: Vec<_> = (0..g.stack.len()).filter(|at| items.iter().any(|i| same(i, &g.stack[*at]))).collect();
        for at in places {
            let item = &mut g.stack[at];
            item.ctx.x = n;
            Arc::make_mut(&mut item.ctx.source).x_paid = n;
            if let Some(id) = item.spell {
                g.card_mut(id).x_paid = n;
            }
        }
        Ok(())
    }
}

impl Game {
    /// Spells an effect refers to, as they were on the stack.
    fn spells(&self, what: &What, ctx: &Ctx, steps: &[Step]) -> Vec<StackItem> {
        let d = match what {
            What::Itself => return self.resolving_item.iter().map(|i| StackItem::clone(i)).collect(),
            What::Epic => {
                let made_by = self.card(ctx.source.obj.id).made_by.iter();
                let without = |i: &Arc<StackItem>| {
                    let mut item = StackItem::clone(i);
                    item.steps.pop();
                    item
                };
                return made_by.map(without).collect();
            }
            What::Remembered => {
                let mut out: Vec<StackItem> =
                    self.card(ctx.source.obj.id).kept_spells.iter().map(|i| StackItem::clone(i)).collect();
                let cards = self.defined(&Defined::Remembered, ctx, steps).into_iter().filter_map(|t| match t {
                    Target::Card(o) => Some(o.id),
                    Target::Player(_) | Target::Ability(_) => None,
                });
                out.extend(cards.filter_map(|id| self.fresh_spell(id)));
                return out;
            }
            What::Spells(d) => d,
            What::Valid(f) => {
                let fits = |i: &&StackItem| {
                    let source = i.spell.map_or_else(|| Arc::clone(&i.ctx.source), |id| self.snap(id));
                    self.spell_matches(f, &Spell::of(i, source), ctx)
                };
                return self.stack.iter().rev().filter(fits).cloned().collect();
            }
        };
        let event = match d {
            Defined::Now(d) => d,
            d => d,
        };
        if let Defined::Event(key) = event {
            let things = ctx.cause.iter().flat_map(|c| c.under(*key));
            // as it is on the stack now, if it is there: what triggered had no targets yet
            let now = |item: StackItem| {
                let same = |i: &&StackItem| item.spell.is_none() && item.ctx.item != 0 && i.ctx.item == item.ctx.item;
                self.stack.iter().find(same).cloned().unwrap_or(item)
            };
            return things.filter_map(spell_item).map(now).collect();
        }
        self.stack_positions(d, ctx, steps).into_iter().map(|at| self.stack[at].clone()).collect()
    }

    pub(super) fn is_spell_like(&self, f: &SpellFilter, item: &StackItem, ctx: &Ctx) -> bool {
        let source = item.spell.map_or_else(|| Arc::clone(&item.ctx.source), |id| self.snap(id));
        self.spell_matches(f, &Spell::of(item, source), ctx)
    }

    /// Where on the stack everything like this is, from the top.
    pub(super) fn places_like(&self, f: &SpellFilter, ctx: &Ctx) -> Vec<usize> {
        let like = self.spells(&What::Valid(f.clone()), ctx, &[]);
        let place = |i: &StackItem| self.stack.iter().position(|s| s.ctx.item == i.ctx.item);
        like.iter().filter_map(place).collect()
    }

    pub(crate) fn count_spells(&self, d: &Defined, f: &SpellFilter, ctx: &Ctx, steps: &[Step]) -> usize {
        let fits = |i: &StackItem| {
            let source = i.spell.map_or_else(|| Arc::clone(&i.ctx.source), |id| self.snap(id));
            self.spell_matches(f, &Spell::of(i, source), ctx)
        };
        self.spells(&What::Spells(d.clone()), ctx, steps).iter().filter(|i| fits(i)).count()
    }

    /// The spells and abilities that a filter refers to, as they are now or last were.
    pub(crate) fn items_of(&self, d: &Defined, ctx: &Ctx) -> Vec<StackItem> {
        self.spells(&What::Spells(d.clone()), ctx, &[])
    }

    /// Where on the stack the spells and abilities are that this refers to.
    pub(super) fn stack_positions(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<usize> {
        let at = |t: Target| {
            self.stack.iter().position(|i| match t {
                Target::Card(o) => self.is_current(o) && i.spell == Some(o.id),
                Target::Ability(a) => i.spell.is_none() && i.ctx.item == a.item,
                Target::Player(_) => false,
            })
        };
        let mut what = self.defined(d, ctx, steps);
        if matches!(d, Defined::Valid(Zone::Stack, _)) {
            // Java looks through the stack from the top
            what.reverse();
        }
        what.into_iter().filter_map(at).collect()
    }

    /// The same for what triggered an ability, which is found by its number if it is no spell.
    pub(super) fn places_of(&self, d: &Defined, ctx: &Ctx, steps: &[Step]) -> Vec<usize> {
        let event = if let Defined::Now(d) = d { d } else { d };
        if !matches!(event, Defined::Event(_)) {
            return self.stack_positions(d, ctx, steps);
        }
        let place = |item: StackItem| {
            self.stack.iter().position(|i| match item.spell {
                Some(_) => i.spell == item.spell,
                None => i.spell.is_none() && i.ctx.item != 0 && i.ctx.item == item.ctx.item,
            })
        };
        self.spells(&What::Spells(d.clone()), ctx, steps).into_iter().filter_map(place).collect()
    }

    /// The spell of a card as it is now, as if it had never been cast: no targets, no X. Java copies the spell abilities
    /// of the card (`game.getCardState(card).getSpellAbilities()`); recordings show only one, also of cards with
    /// flashback (seed 98200).
    fn fresh_spell(&self, id: CardId) -> Option<StackItem> {
        let card = self.card(id);
        let effect = card.rules.spell.clone()?;
        let mut steps = Vec::new();
        let mut next = Some(&effect);
        while let Some(e) = next {
            let (targets, controllers, shares) = (Vec::new(), Vec::new(), Vec::new());
            steps.push(Step { effect: Arc::clone(e), targets, controllers, shares, chooser: None });
            next = e.next.as_ref();
        }
        Some(StackItem {
            spell: Some(id),
            lost_card: false,
            ctx: Ctx { you: card.controller, x: 0, ..self.ctx(id) },
            steps,
            trigger: None,
            loyalty: false,
            tag: crate::rules::Tag::Plain,
            exhaust: false,
            power_up: false,
            bare: false,
            text: card.rules.name.clone(),
        })
    }

    /// Puts the card of a spell back onto the stack as a copy of that spell, as it was there. Java:
    /// `CardFactory.copySpellAbilityAndPossiblyHost` with `UseOriginalHost$`, after which
    /// `orderAndPlaySimultaneousSa` moves the card to the stack.
    fn restack(&mut self, io: Io<'_, '_>, item: &StackItem, you: PlayerId) -> Result<(), Stop> {
        let Some(id) = item.spell else { return Ok(()) };
        if self.card(id).zone != Zone::Stack {
            self.move_cards(io, &[id], Zone::Stack)?;
        }
        if self.card(id).zone != Zone::Stack {
            return Ok(());
        }
        let card = self.card_mut(id);
        (card.x_paid, card.extras, card.controller) = (item.ctx.x, item.ctx.extras, you);
        card.cast = item.ctx.source.cast.map(|c| Cast { copied: true, ..c });
        let ctx = Ctx { source: self.snap(id), you, ..item.ctx.clone() };
        self.stack_copy(io, item, Some(id), ctx, false)
    }

    /// Puts a copy of a spell on the stack. Java: `CardFactory.copySpellAbilityAndPossiblyHost`.
    pub(crate) fn copy_spell(
        &mut self,
        io: Io<'_, '_>,
        item: &StackItem,
        you: PlayerId,
        new_targets: bool,
        change: &dyn Fn(Arc<CardRules>) -> Arc<CardRules>,
    ) -> Result<Option<CardId>, Stop> {
        let Some(original) = item.spell else {
            let ctx = Ctx { you, ..item.ctx.clone() };
            return self.stack_copy(io, item, None, ctx, new_targets).map(|()| None);
        };
        let (mut printed, extras) = (change(Arc::clone(&self.card(original).printed)), item.ctx.extras);
        if printed.face.is_down() {
            // Java: `CardFactory.getCloneStates` clones the facedown state into original
            Arc::make_mut(&mut printed).face = Face::Original;
        }
        let copy = self.create(printed, you, Zone::Stack, true);
        let time = self.tick();
        let card = self.card_mut(copy);
        (card.x_paid, card.extras, card.timestamp) = (item.ctx.x, extras, time);
        // it is not cast, but still knows for which cost the original was
        card.cast = item.ctx.source.cast.map(|c| Cast { copied: true, ..c });
        let ctx = Ctx { source: self.snap(copy), you, ..item.ctx.clone() };
        io[self.who_decides(you)].copied(self, copy);
        self.stack_copy(io, item, Some(copy), ctx, new_targets)?;
        Ok(Some(copy))
    }

    fn stack_copy(
        &mut self,
        io: Io<'_, '_>,
        item: &StackItem,
        spell: Option<CardId>,
        ctx: Ctx,
        new_targets: bool,
    ) -> Result<(), Stop> {
        let you = ctx.you;
        // not the number of the original, which it can target
        let ctx = Ctx { item: 0, ..ctx };
        let mut steps = item.steps.clone();
        if new_targets && steps.iter().any(|s| s.effect.target.is_some()) {
            for i in 0..steps.len() {
                let Some(spec) = steps[i].effect.target.clone() else { continue };
                let effect = Arc::clone(&steps[i].effect);
                let old = steps[i].targets.clone();
                let lacks = old.is_empty() && self.amount(&spec.min, &ctx, &steps[..i]) > 0;
                if lacks || old.iter().any(|t| !self.is_legal(*t, &spec, &ctx, &steps[..i], &[])) {
                    let part = steps[..i].iter().filter(|s| s.effect.target.is_some()).count();
                    if self.ask_yes(io, you, Question::KeepTargets { old, part }, Some(ctx.source.obj.id))? {
                        continue;
                    }
                }
                // with nothing else to aim at, it keeps its targets
                if let Some((targets, shares)) =
                    self.choose_targets(io, you, &effect, &spec, &ctx, (&steps[..i], &[]))?
                {
                    steps[i].controllers = self.controllers(&targets);
                    (steps[i].targets, steps[i].shares) = (targets, shares);
                }
            }
        }
        let copied = ctx.source.obj.id;
        let name = ctx.source.rules.name.clone();
        self.note(Kind::Other, |s| s.player(you).verb("copies").t(" ").named(copied, &name));
        let item = StackItem { spell, ctx, steps, ..item.clone() };
        if self.ends_in_a_draw(&item) {
            return Ok(());
        }
        self.stack.push(item);
        self.number_top();
        self.note_stack();
        io[self.who_decides(you)].stacked(self, you);
        self.copied_event(true);
        self.targets_event();
        Ok(())
    }

    /// A copy of a spell stops existing instead of going anywhere.
    pub(crate) fn end_spell_copy(&mut self, id: CardId) {
        self.stack.retain(|s| s.spell != Some(id));
        // whoever had it can still matter to what countered it
        let last = self.snap(id);
        let card = self.card_mut(id);
        card.last = Some(last);
        card.zone = Zone::Nowhere;
        card.stay += 1;
    }
}

/// Java: `ReplacementType.CopySpell` in `CopySpellAbilityEffect`.
fn more_copies(g: &mut Game, io: Io<'_, '_>, p: PlayerId, item: &StackItem, n: usize) -> Result<usize, Stop> {
    let source = item.spell.map_or_else(|| Arc::clone(&item.ctx.source), |id| g.snap(id));
    let copies = replace::What::CopySpell(n as i32, Arc::new(Spell::of(item, source)));
    let mut event = Attempt::about_player(p, copies);
    g.replace(io, &mut event)?;
    Ok(usize::try_from(event.amount()).unwrap_or(0).saturating_sub(n))
}

fn spell_item(t: &Thing) -> Option<StackItem> {
    match t {
        Thing::Spell(s) => Some(StackItem::clone(&s.item)),
        _ => None,
    }
}

/// The player decides which of several copies goes on the stack first.
/// Java: `PlayerController.orderAndPlaySimultaneousSa`.
fn order_copies(
    g: &Game,
    io: Io<'_, '_>,
    p: PlayerId,
    ctx: &Ctx,
    aims: Vec<Option<(usize, Target)>>,
) -> Result<Vec<Option<(usize, Target)>>, Stop> {
    let n = aims.len();
    if n < 2 {
        return Ok(aims);
    }
    let choices = aims.iter().flatten().map(|(_, t)| match t {
        Target::Card(o) => Choice::Card(o.id),
        Target::Player(p) => Choice::Player(*p),
        Target::Ability(a) => g.ability_choice(*a),
    });
    let picked = g.ask(io, p, Question::OrderCopies, Some(ctx.source.obj.id), choices.collect(), n, n)?;
    Ok(picked.into_iter().map(|i| aims[i]).collect())
}

impl Act for Copy {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps);
        let mut spells = g.spells(&self.what, ctx, steps);
        spells.retain(|item| !g.is_odd(Quirk::CantBeCopied, Some(&item.ctx.source), None));
        spells.retain(|i| !i.steps.iter().any(|s| matches!(&s.effect.op, Op::Act(a) if a.cant_be_copied())));
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            for item in &spells {
                if self.optional
                    && !g.ask_yes(io, p, Question::May(format!("Copy {}", item.text)), Some(ctx.source.obj.id))?
                {
                    continue;
                }
                let aims = match &self.others {
                    None => vec![None; usize::try_from(n).unwrap_or(0)],
                    Some(others) => {
                        let aims = self.other_targets(g, io, p, item, others, ctx, steps)?;
                        order_copies(g, io, p, ctx, aims)?
                    }
                };
                // something can add to them, and then the new ones can always have other targets
                let more = if aims.is_empty() { 0 } else { more_copies(g, io, p, item, aims.len())? };
                let copies = aims.into_iter().map(|aim| (aim, self.new_targets && aim.is_none()));
                for (aim, new_targets) in copies.chain((0..more).map(|_| (None, true))).collect::<Vec<_>>() {
                    let mut item = item.clone();
                    if let Some((part, t)) = aim {
                        let from = if matches!(self.others, Some(Others::These(_))) { part } else { 0 };
                        aim_at(g, &mut item, from, part, t);
                    }
                    let sizes: Vec<_> =
                        self.except.iter().flat_map(Except::sizes).map(|a| (a, g.amount(a, ctx, steps))).collect();
                    let amount = |a: &Amount| sizes.iter().find(|(b, _)| *b == a).map_or(0, |(_, n)| *n);
                    let change = |rules: Arc<CardRules>| match &self.except {
                        Some(except) => Arc::new(except.copy(&rules, amount)),
                        None => rules,
                    };
                    if self.original_host {
                        g.restack(io, &item, p)?;
                        continue;
                    }
                    let copy = g.copy_spell(io, &item, p, new_targets, &change)?;
                    if self.remember {
                        let copy = copy.map(|id| Target::Card(g.obj(id)));
                        g.remember(ctx, copy);
                    }
                }
            }
        }
        Ok(())
    }

    fn cant_be_copied(&self) -> bool {
        self.cant_be_copied
    }
}

impl Act for Counter {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for item in g.spells(&self.what, ctx, steps) {
            let host = item.spell.unwrap_or(item.ctx.source.obj.id);
            if self.optional
                && !g.ask_yes(io, ctx.you, Question::May("Counter it".to_owned()), Some(ctx.source.obj.id))?
            {
                return Ok(());
            }
            if self.remember_cost {
                let cost = mana_value(&g.snap(host));
                g.chosen_mut(ctx).numbers.push(cost);
            }
            if self.remember_anyway {
                let card = Target::Card(g.obj(host));
                g.remember(ctx, [card]);
            }
            if let Some(f) = &self.destroyer_of
                && !would_destroy(g, io, &item, f, ctx)?
            {
                continue;
            }
            if self.remember_spliced {
                let cards: Vec<_> = item.ctx.spliced.iter().map(|id| Target::Card(g.obj(*id))).collect();
                g.remember(ctx, cards);
            }
            let itself = item.as_target(g);
            let countered = match item.spell {
                Some(id) => {
                    let there = g.stack.iter().any(|s| s.spell == Some(id));
                    there && self.counter(g, io, g.obj(id), ctx)?
                }
                None => {
                    let same = |s: &StackItem| s.ctx.item != 0 && s.ctx.item == item.ctx.item;
                    let (what, card) = (crate::replace::What::Counter, Some(Arc::clone(&item.ctx.source)));
                    if g.cant_happen(&Attempt { what, affected: itself, card, outcome: None, counting: None }) {
                        continue;
                    }
                    let gone = g.stack.iter().position(same).map(|at| g.stack.remove(at));
                    if let Some(gone) = &gone {
                        g.said_counter(gone);
                        let source = g.known(gone.ctx.source.obj).unwrap_or_else(|| Arc::clone(&gone.ctx.source));
                        g.countered_event(gone, source);
                    }
                    gone.is_some()
                }
            };
            if !countered {
                continue;
            }
            if self.destroy && item.spell.is_none() && g.on_battlefield(item.ctx.source.obj) {
                g.destroy(io, &[host], true, Some(ctx.you))?;
            }
            if self.remember {
                let card = Target::Card(g.obj(host));
                g.remember(ctx, [card]);
            }
            if self.remember_item {
                g.remember(ctx, [itself]);
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Copy {
    /// The part of the spell that has targets, and what each copy targets there instead.
    #[expect(clippy::too_many_arguments, reason = "everything the effect itself is given")]
    fn other_targets(
        &self,
        g: &Game,
        io: Io<'_, '_>,
        p: PlayerId,
        item: &StackItem,
        others: &Others,
        ctx: &Ctx,
        steps: &[Step],
    ) -> Result<Vec<Option<(usize, Target)>>, Stop> {
        let part = item.steps.iter().position(|s| s.effect.target.is_some() && !s.targets.is_empty());
        let Some(part) = part else { return Ok(Vec::new()) };
        let step = &item.steps[part];
        let Some(spec) = &step.effect.target else { return Ok(Vec::new()) };
        let source = ctx.source.obj.id;
        let mut out = Vec::new();
        match others {
            Others::Each { filter, only_one } => {
                let mut all = g.legal_targets(spec, &item.ctx, &item.steps[..part]);
                all.retain(|t| g.target_matches(filter, *t, ctx) && !step.targets.contains(t));
                if *only_one && !all.is_empty() {
                    all = g.choose_objects(io, p, source, &all, (1, 1))?;
                }
                out.extend(all);
            }
            Others::These(d) => {
                let mut wanted = Vec::new();
                for t in g.defined(d, ctx, steps) {
                    let Target::Player(of) = t else {
                        wanted.push(t);
                        continue;
                    };
                    let own = g.battlefield.iter().copied().filter(|id| g.card(*id).controller == of);
                    let mut open = vec![t];
                    open.extend(own.map(|id| Target::Card(g.obj(id))));
                    wanted.extend(g.choose_objects(io, p, source, &open, (1, 1))?);
                }
                // each copy is checked as if it had no targets yet
                let you = Ctx { you: p, ..item.ctx.clone() };
                out.extend(wanted.into_iter().filter(|t| g.is_legal(*t, spec, &you, &item.steps[..part], &[])));
            }
        }
        Ok(out.into_iter().map(|t| Some((part, t))).collect())
    }
}

/// Java: `CopySpellAbilityEffect.resetFirstTargetOnCopy`. Every part that has targets gets the new one,
/// whether or not it could be chosen there, from the part `from` on. `aimed` is the one that says how
/// much a target gets.
fn aim_at(g: &Game, item: &mut StackItem, from: usize, aimed: usize, t: Target) {
    let share: Vec<_> = item.steps[aimed].shares.first().copied().into_iter().collect();
    for step in item.steps.iter_mut().skip(from).filter(|s| s.effect.target.is_some()) {
        step.controllers = g.controllers(&[t]);
        step.targets = vec![t];
        step.shares.clone_from(&share);
    }
}

/// Java: `CounterEffect.checkForConditionWouldDestroy`, which tries it out.
fn would_destroy(g: &Game, io: Io<'_, '_>, item: &StackItem, wanted: &Filter, ctx: &Ctx) -> Result<bool, Stop> {
    for (i, step) in item.steps.iter().enumerate() {
        let steps = &item.steps[..=i];
        let (cards, regenerate) = match &step.effect.op {
            Op::Destroy { what, regenerate } => {
                (g.defined_cards(what, &item.ctx, steps).into_iter().map(|o| o.id).collect(), *regenerate)
            }
            Op::DestroyAll { filter, regenerate, .. } => (g.find(Zone::Battlefield, filter, &item.ctx), *regenerate),
            Op::Act(act) => match act.destroys(g, &item.ctx, steps) {
                Some(found) => found,
                None => continue,
            },
            _ => continue,
        };
        let cards: Vec<CardId> = cards;
        for id in cards.into_iter().filter(|id| g.card(*id).zone == Zone::Battlefield) {
            if !g.matches(wanted, &g.snap(id), ctx) {
                continue;
            }
            // it is not destroyed if it cannot be targeted any more
            let legal = step.effect.target.as_ref().is_none_or(|spec| {
                let before = &item.steps[..i];
                g.is_legal(Target::Card(g.obj(id)), spec, &item.ctx, before, &[])
            });
            let mut trial = g.clone();
            let there = trial.obj(id);
            if legal {
                trial.destroy(io, &[id], regenerate, None)?;
                if !trial.on_battlefield(there) {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

impl Counter {
    fn counter(&self, g: &mut Game, io: Io<'_, '_>, spell: Obj, ctx: &Ctx) -> Result<bool, Stop> {
        let (mut to, mut bottom) = (self.to, self.bottom);
        if !self.places.is_empty() && g.can_be_countered(spell) {
            let choices = self.places.iter().map(|(name, ..)| Choice::Text(name.clone())).collect();
            let (question, words) = (Question::Choose(Wanted::Type), Some("Put it where?".to_owned()));
            let picked = g.ask_about(io, ctx.you, question, Some(spell.id), choices, 1, 1, words)?;
            (to, bottom) = picked.first().map_or((to, bottom), |i| (self.places[*i].1, self.places[*i].2));
        }
        let mut how = Arrival { position: if bottom { -1 } else { 0 }, ..Arrival::default() };
        if to == Zone::Battlefield && g.can_be_countered(spell) {
            // it is not cast any more
            g.card_mut(spell.id).cast = None;
            how.controller = Some(ctx.you);
        }
        g.counter_spell(io, spell, to, &how)
    }
}
