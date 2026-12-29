//! Paying costs, part by part in the order Forge pays them (Java: `CostPayment`).

use std::sync::Arc;

use rf_cards::mana::{Colors, ManaCost, ManaSymbol};
use rf_cards::{CoreType, TriggerType};

use crate::annals::Used;
use crate::chars::shares;
use crate::cost::{Bill, Of, Owed, waits_for_targets};
use crate::decide::{Agent, Choice, Paying, Question, Wanted};
use crate::effects::chance::Rolled;
use crate::events::Arrival;
use crate::log::Kind;
use crate::mana::{ManaUse, Plan, Spend};
use crate::quirks::Quirk;
use crate::replace::{Attempt, Doing, What as About};
use crate::rules::{
    Amount, Cost, CounterKind, Filter, Kw, Owners, Part, Pay, Phase, Prop, Shared, Static, Stored, Tag, Together, What,
    Zone,
};
use crate::state::{
    AbilityKind, AbilityRef, CardId, Cause, Ctx, Game, Mana, Moved, Paid, PaidFor, PlayerId, Root, Snap, StackItem,
    Target,
};
use crate::turn::Stop;
use crate::watched::{Key, Spell, Thing};

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

/// How much a card counts towards a total, such as its power.
type Worth<'a> = &'a dyn Fn(&Game, &CardId) -> i32;

/// What a cost was paid with.
#[derive(Clone, Debug, Default)]
pub(crate) struct Receipt {
    pub cards: Vec<(Paid, Arc<Snap>)>,
    pub mana: Vec<Mana>,
    /// How many counters were removed.
    pub counters: i32,
    /// What dice showed, under the name that the script has for it.
    pub rolled: Vec<(String, i32)>,
    pub life: i32,
}

/// The two ways permanents are used for costs. Something can be tapped and then sacrificed, but
/// neither of them twice.
#[derive(Clone, Copy, PartialEq)]
enum Use {
    Tapped,
    Gone,
}

fn use_of(pay: &Pay) -> Option<Use> {
    match pay {
        Pay::TapOthers { .. } | Pay::TapAlike { .. } | Pay::TapThis(_) => Some(Use::Tapped),
        Pay::Sacrifice(_)
        | Pay::SacrificeAll(_)
        | Pay::SacrificeThis(_)
        | Pay::Return(_)
        | Pay::Exile { .. }
        | Pay::ToLibrary { .. }
        | Pay::ExiledToGraveyard(_)
        | Pay::Discard(_) => Some(Use::Gone),
        _ => None,
    }
}

/// Whether a filter is about the colour that was chosen.
fn asks_color(f: &Filter) -> bool {
    f.0.iter().any(|a| a.props.iter().any(|(_, p)| matches!(p, Prop::ChosenColor(_))))
}

fn asks_type(f: &Filter) -> bool {
    f.0.iter().any(|a| a.props.iter().any(|(_, p)| *p == Prop::ChosenType))
}

impl Game {
    pub(crate) fn sick(&self, id: CardId) -> bool {
        let c = self.card(id);
        if !c.rules.is(CoreType::Creature) || c.settled || self.has(id, Kw::Haste) {
            return false;
        }
        let card = self.snap(id);
        !self.static_sources().any(|s| {
            self.card(s).rules.statics.iter().any(|st| match &**st {
                Static::ActivateAsIfHaste(f, conditions) => {
                    let ctx = self.ctx(s);
                    let awake = self.matches(f, &card, &ctx) && self.all_hold(conditions, &ctx);
                    if awake {
                        crate::seen::worked(&**st);
                    }
                    awake
                }
                _ => false,
            })
        })
    }

    // --- whether it can be paid ---

    pub(crate) fn can_pay(&self, cost: &Cost, bill: &Bill<'_>) -> bool {
        self.at_rest(|g| g.can_pay_now(cost, bill))
    }

    fn can_pay_now(&self, cost: &Cost, bill: &Bill<'_>) -> bool {
        let cost = self.raised(cost, bill);
        let steps = bill.steps.unwrap_or_default();
        if cost.mana_of.as_ref().is_some_and(|(of, _)| self.defined_cards(of, bill.ctx, steps).is_empty()) {
            return false;
        }
        // one of those that can be exiled has to be cheap enough
        if cost.mana_of_exiled {
            let exiled = cost.parts.iter().find(|p| matches!(p.pay, Pay::Exile { .. }));
            let cards = exiled.map_or_else(Vec::new, |p| self.payable_with(p, bill));
            let with = |mana: &ManaCost| Cost { mana: mana.clone(), mana_of_exiled: false, ..Cost::clone(&cost) };
            // Java: `ManaCost.NO_COST` is paid by nothing, so a card without a mana cost can be exiled for it
            return cards.iter().any(|id| {
                let mana = self.card(*id).rules.mana_cost.clone().unwrap_or_default();
                self.can_pay(&with(&mana), bill)
            });
        }
        cost.parts.iter().all(|p| self.can_pay_part(p, bill))
            && self.adds_up(&cost, bill)
            && self.plan_cost(&cost, bill).is_some()
    }

    /// Whether there is enough for every part that takes life, energy or counters from the source.
    fn adds_up(&self, cost: &Cost, bill: &Bill<'_>) -> bool {
        let same = |a: &Pay, b: &Pay| match (a, b) {
            (Pay::Life, Pay::Life) | (Pay::Energy, Pay::Energy) => true,
            (Pay::Counters(a, What::Source), Pay::Counters(b, What::Source)) => a == b,
            _ => false,
        };
        cost.parts.iter().all(|p| {
            let alike: Vec<_> = cost.parts.iter().filter(|q| same(&p.pay, &q.pay)).collect();
            alike.len() < 2 || {
                let of = |q: &&Part| self.amount(&q.amount, bill.ctx, bill.steps.unwrap_or_default()).max(0);
                let amount = Amount::Fixed(alike.iter().map(of).sum());
                let all = Part { pay: p.pay.clone(), amount, said: p.said.clone() };
                self.can_pay_part(&all, bill)
            }
        })
    }

    /// Whether X may be so large that only the mana for it is missing. Larger ones need not be tried.
    pub(crate) fn can_pay_mana(&self, cost: &Cost, bill: &Bill<'_>) -> bool {
        let cost = self.raised(cost, bill);
        self.plan_mana(&cost, &self.owed(&cost, bill.ctx.x, bill), bill, true).is_some()
    }

    /// Java: `CostPart.canPay`. Says nothing about other parts of the cost.
    pub(crate) fn can_pay_part(&self, part: &Part, bill: &Bill<'_>) -> bool {
        let id = bill.source();
        let card = self.card(id);
        let on_battlefield = card.zone == Zone::Battlefield;
        let n = self.amount(&part.amount, bill.ctx, bill.steps.unwrap_or_default());
        let count = usize::try_from(n).unwrap_or(0);
        let payer = self.player(bill.payer);
        match &part.pay {
            Pay::Tap => on_battlefield && !card.tapped && !self.sick(id),
            // Java: `CostRevealChosen.canPay` with `Card.getTurnInController`. The card can be gone by now, if it
            // was sacrificed for the same cost.
            Pay::RevealChosen { player } => {
                let then = &bill.ctx.source;
                let chosen = if *player { then.chosen.player.is_some() } else { then.chosen.types.is_some() };
                chosen && then.entered_under == bill.payer
            }
            Pay::Untap => on_battlefield && card.tapped && !self.sick(id),
            Pay::Life => n <= 0 || payer.life >= n && !self.cant_pay_life(bill),
            Pay::Energy => self.count_on(Target::Player(bill.payer), &crate::poison::energy()) >= n,
            Pay::Damage | Pay::Discard(What::Hand) | Pay::Reveal(_, What::Hand) => true,
            Pay::Mill => count <= payer.library.len(),
            Pay::StoredRoll { which, .. } => {
                let stored = &card.marks.rolls;
                match which {
                    Stored::All => true,
                    Stored::One(None) => !stored.is_empty(),
                    Stored::One(Some(n)) => stored.contains(n),
                    Stored::Changed(sides) => {
                        stored.iter().any(|n| self.can_change_die(bill.payer, *sides, Rolled::new(*n, card.controller)))
                    }
                }
            }
            Pay::Draw(who) => self.alive().into_iter().any(|p| self.player_matches(who, p, bill.ctx)),
            Pay::GainLife(who, players) => {
                let possible = self.alive().into_iter().filter(|p| self.player_matches(who, *p, bill.ctx));
                let (able, not): (Vec<_>, Vec<_>) = possible.partition(|p| !self.cant_gain_life(*p));
                able.len() >= *players || *players == usize::MAX && not.is_empty()
            }
            Pay::TapOthers { power: true, .. } => {
                let power =
                    self.payable_with(part, bill).iter().map(|id| self.tap_power(&self.snap(*id), bill)).sum::<i32>();
                power >= n
            }
            // Java does not look at the amount there
            Pay::TapAlike { .. } => !self.alike(self.payable_with(part, bill), Shared::CreatureType, 2).is_empty(),
            Pay::Reveal(_, What::LikeColored) => {
                !self.alike(self.payable_with(part, bill), Shared::Color, count).is_empty()
            }
            Pay::Exert(What::Source)
            | Pay::Flip
            | Pay::Roll { .. }
            | Pay::ChooseColor
            | Pay::Choose(_)
            | Pay::AddMana(_) => true,
            // the type is chosen while paying. Java: `CostBehold.canPay`
            Pay::Reveal(from, What::Cards(f)) if asks_type(f) => {
                let own = || from.iter().flat_map(|z| self.payers_cards(*z, bill.payer));
                let alike = |a: CardId| {
                    own().filter(|b| crate::chars::same_creature_type(&self.snap(a), &self.snap(*b))).count()
                };
                own().any(|a| alike(a) >= count)
            }
            Pay::PlayerCounters(_) | Pay::Exile { what: What::All, .. } => true,
            Pay::HalfLife => payer.life <= 0 || !self.cant_pay_life(bill),
            // Java: `CostSacrifice.canPay` wants every one of them to go
            Pay::SacrificeAll(_) => {
                self.payable_with(part, bill).into_iter().all(|id| !self.cant_sacrifice(id, Some(bill)))
            }
            Pay::Forage => payer.graveyard.len() >= 3 || !self.foods(bill).is_empty(),
            Pay::Evidence | Pay::ExileWorth(_) => {
                self.payable_with(part, bill).iter().map(|id| self.value_of(*id)).sum::<i32>() >= n
            }
            Pay::Counters(kind, what) => {
                let enough = |id: &CardId| self.counters_left(*id, kind) >= n;
                match what {
                    // what has triggered can be gone by now, and pays as it last was
                    What::Source if !self.is_current(bill.ctx.source.obj) => {
                        let last = self.known(bill.ctx.source.obj);
                        last.is_some_and(|s| counters_of(&s, kind) >= n)
                    }
                    What::Source => enough(&id),
                    // all of them, as nothing else says `OriginalHost`. A person cannot pay with none
                    What::This(id) => self.card(*id).zone == Zone::Battlefield && self.counters_left(*id, kind) > 0,
                    _ => self.payable_with(part, bill).iter().any(enough),
                }
            }
            Pay::AnyCounters(kind, _) => {
                self.payable_with(part, bill).iter().map(|id| self.counters_left(*id, kind)).sum::<i32>() >= n
            }
            Pay::PutCounters(..) | Pay::GainControl(_) => !self.payable_with(part, bill).is_empty(),
            Pay::Discard(What::Set(_, how)) | Pay::Exile { what: What::Set(_, how), .. } => {
                self.some_set(&self.payable_with(part, bill), &[], how, count, bill).is_some()
            }
            Pay::Exile { what: What::OneType(_), .. } => {
                let cards = self.payable_with(part, bill);
                CoreType::ALL.iter().any(|t| cards.iter().filter(|id| self.snap(**id).types().is(*t)).count() >= count)
            }
            Pay::Exile { whose: Owners::OnePlayer, .. } | Pay::ToLibrary { whose: Owners::OnePlayer, .. } => {
                let cards = self.payable_with(part, bill);
                self.alive().into_iter().any(|p| cards.iter().filter(|id| self.card(**id).owner == p).count() >= count)
            }
            Pay::Sacrifice(What::Source)
            | Pay::Unattach(_)
            | Pay::Discard(What::Source | What::LastDrawn)
            | Pay::Return(What::Source)
            | Pay::Reveal(_, What::Source)
            | Pay::Exile { what: What::Source | What::This(_), .. }
            | Pay::ToLibrary { what: What::Source, .. } => !self.payable_with(part, bill).is_empty(),
            // Java: `CostDiscard.canPay` and `CostSacrifice.canPay`
            Pay::Sacrifice(What::Named(_, false)) | Pay::Discard(What::Named(_, false)) => {
                let cards = self.payable_with(part, bill);
                crate::chars::different_names(&cards.iter().map(|id| &self.card(*id).rules).collect::<Vec<_>>())
                    >= count
            }
            Pay::Sacrifice(What::Named(_, true)) | Pay::Discard(What::Named(_, true)) => {
                !self.with_twins(self.payable_with(part, bill)).is_empty()
            }
            _ => self.payable_with(part, bill).len() >= count,
        }
    }

    fn foods(&self, bill: &Bill<'_>) -> Vec<CardId> {
        let own = self.battlefield.iter().copied().filter(|id| self.card(*id).controller == bill.payer);
        let food =
            |id: &CardId| self.card(*id).rules.types.has_subtype("Food") && !self.cant_sacrifice(*id, Some(bill));
        own.filter(food).collect()
    }

    fn value_of(&self, id: CardId) -> i32 {
        crate::chars::mana_value(&self.snap(id))
    }

    fn counters_left(&self, id: CardId, kind: &Option<CounterKind>) -> i32 {
        counters_of(&self.snap(id), kind)
    }

    /// The cards a part of a cost can be paid with.
    pub(crate) fn payable_with(&self, part: &Part, bill: &Bill<'_>) -> Vec<CardId> {
        let mut cards = self.fitting(part, bill);
        if matches!(part.pay, Pay::Sacrifice(_) | Pay::SacrificeThis(_)) {
            cards.retain(|id| !self.cant_sacrifice(*id, Some(bill)));
        }
        cards
    }

    fn fitting(&self, part: &Part, bill: &Bill<'_>) -> Vec<CardId> {
        let source = bill.source();
        let p = bill.payer;
        // whatever the filter says about "you" is about who pays
        let mut ctx = Ctx { you: p, ..bill.ctx.clone() };
        if let Some(steps) = bill.steps
            && ctx.targets.is_empty()
        {
            ctx.targets = steps.iter().flat_map(|s| &s.targets).copied().collect();
        }
        let field = || self.battlefield.iter().copied().filter(|id| self.card(*id).controller == p);
        let here = |zone| if self.card(source).zone == zone { vec![source] } else { Vec::new() };
        let fit = |cards: &mut dyn Iterator<Item = CardId>, f| -> Vec<CardId> {
            // what is being cast is as good as gone from where it was
            let other = |id: &CardId| !bill.is_spell() || *id != source;
            // Java: `CostSacrifice.getMaxAmountX`, `CostDiscard.canPay`. What fits is only known with a target
            let later = bill.steps.is_none() && waits_for_targets(f);
            cards.filter(|id| other(id) && (later || self.matches(f, &self.snap(*id), &ctx))).collect()
        };
        match &part.pay {
            Pay::TapOthers { what, source_too, .. } => {
                let crews = matches!(bill.of, Of::Ability(a) if a.tag == Tag::Crew);
                let able = |id: &CardId| {
                    !self.card(*id).tapped && (*source_too || *id != source) && !(crews && self.cant_crew(*id))
                };
                fit(&mut field().filter(able), what)
            }
            Pay::TapAlike { what, source_too } => {
                let able = |id: &CardId| !self.card(*id).tapped && (*source_too || *id != source);
                fit(&mut field().filter(able), what)
            }
            Pay::UntapOthers { what, source_too } => {
                let all = self.battlefield.iter().copied();
                fit(&mut all.filter(|id| self.card(*id).tapped && (*source_too || *id != source)), what)
            }
            Pay::Unattach(what) => {
                let on = |id: &CardId| self.card(*id).attached_to.is_some() && self.card(*id).zone == Zone::Battlefield;
                match what {
                    // Java: `CostUnattach.findCardToUnattach` takes what is attached to the source
                    What::Cards(f) => {
                        let own = self.battlefield.iter().copied();
                        fit(&mut own.filter(|id| self.card(*id).attached_to == Some(source)), f)
                    }
                    _ => Some(source).filter(on).into_iter().collect(),
                }
            }
            Pay::SacrificeThis(id) => field().filter(|c| c == id).collect(),
            Pay::UnattachThis(id) => {
                let there = |c: &CardId| c == id && self.card(*c).attached_to.is_some();
                self.battlefield.iter().copied().filter(there).collect()
            }
            Pay::TapThis(id) => field().filter(|c| c == id && !self.card(*c).tapped).collect(),
            Pay::Sacrifice(What::Source) | Pay::Return(What::Source) => field().filter(|id| *id == source).collect(),
            // Java: `CostGainControl.canPay` looks at every permanent
            Pay::GainControl(What::Cards(f)) => {
                fit(&mut self.battlefield.iter().copied().filter(|id| self.can_be_controlled(*id, p)), f)
            }
            Pay::Sacrifice(What::Cards(f) | What::Named(f, _))
            | Pay::SacrificeAll(f)
            | Pay::Return(What::Cards(f))
            | Pay::Exert(What::Cards(f)) => fit(&mut field(), f),
            Pay::Exert(_) => here(Zone::Battlefield),
            Pay::Discard(what) => {
                let hand = self.player(p).hand.iter().copied();
                match what {
                    What::Source | What::This(_) => here(Zone::Hand),
                    What::Hand => hand.collect(),
                    // only other parts of costs have these
                    What::LikeColored | What::InZones(..) => Vec::new(),
                    What::Random | What::All => hand.filter(|id| *id != source).collect(),
                    What::LastDrawn => hand.filter(|id| self.past_of(p).last_drawn == Some(*id)).collect(),
                    // Java: `CostDiscard.canPay` takes any card while no colour is chosen
                    What::Cards(f) if asks_color(f) && self.card(source).chosen.colors.is_none() => {
                        hand.filter(|id| *id != source).collect()
                    }
                    What::Cards(f) | What::OnTop(f) | What::Named(f, _) | What::OneType(f) | What::Set(f, _) => {
                        fit(&mut hand.filter(|id| *id != source), f)
                    }
                }
            }
            Pay::Reveal(from, what) => match what {
                What::Source => vec![source],
                What::Cards(f) => {
                    let cards = from.iter().flat_map(|z| self.payers_cards(*z, p));
                    fit(&mut cards.filter(|id| *id != source || !bill.is_spell()), f)
                }
                _ => from.iter().flat_map(|z| self.payers_cards(*z, p)).collect(),
            },
            Pay::Exile { from, whose, what } => {
                let all = from.iter().flat_map(|z| match whose {
                    Owners::Payer => self.payers_cards(*z, p),
                    _ => self.cards_in(*z),
                });
                match what {
                    What::This(this) => all.filter(|id| id == this).collect(),
                    What::Source => all.filter(|id| *id == source).collect(),
                    // only ever the top cards, whatever they are
                    What::Cards(_) if from[..] == [Zone::Library] => all.collect(),
                    // the source has been exiled by then
                    What::OneType(f) => fit(&mut all.filter(|id| *id != source), f),
                    // the last ones that were put there come first. Java: `exileFromTopGraveType`
                    What::OnTop(f) => {
                        let mut all = fit(&mut all.filter(|_| true), f);
                        all.reverse();
                        all
                    }
                    What::Cards(f) | What::Set(f, _) => {
                        fit(&mut all.filter(|id| from[..] != [Zone::Hand] || *id != source), f)
                    }
                    _ => all.collect(),
                }
            }
            Pay::ToLibrary { from, whose, what, .. } => {
                let mut all = match whose {
                    Owners::Payer => self.payers_cards(*from, p),
                    _ => self.cards_in(*from),
                }
                .into_iter();
                match what {
                    What::Source => all.filter(|id| *id == source).collect(),
                    What::Cards(f) => fit(&mut all, f),
                    _ => all.collect(),
                }
            }
            Pay::Counters(_, what) | Pay::AnyCounters(_, what) | Pay::PutCounters(_, what) => match what {
                What::Cards(f) if matches!(part.pay, Pay::PutCounters(..)) => {
                    fit(&mut self.battlefield.iter().copied(), f)
                }
                What::Cards(f) => fit(&mut field(), f),
                What::InZones(zones, f) => fit(
                    &mut zones.iter().flat_map(|z| match z {
                        Zone::Battlefield => field().collect::<Vec<_>>(),
                        _ => self.payers_cards(*z, p),
                    }),
                    f,
                ),
                _ => here(Zone::Battlefield),
            },
            Pay::ExiledToGraveyard(f) => fit(&mut self.cards_in(Zone::Exile).into_iter(), f),
            Pay::Evidence => self.player(p).graveyard.clone(),
            Pay::ExileWorth(f) => fit(&mut self.player(p).graveyard.iter().copied(), f),
            _ => Vec::new(),
        }
    }

    fn payers_cards(&self, zone: Zone, p: PlayerId) -> Vec<CardId> {
        match zone {
            Zone::Battlefield => self.battlefield.iter().copied().filter(|id| self.card(*id).controller == p).collect(),
            Zone::Library => self.player(p).library.clone(),
            Zone::Hand => self.player(p).hand.clone(),
            Zone::Graveyard => self.player(p).graveyard.clone(),
            Zone::Exile => self.player(p).exile.clone(),
            _ => Vec::new(),
        }
    }

    /// Mana for a whole cost, leaving enough for its other parts.
    fn plan_cost(&self, cost: &Cost, bill: &Bill<'_>) -> Option<Plan> {
        self.plan_owed(cost, &self.owed(cost, bill.ctx.x, bill), bill)
    }

    fn plan_owed(&self, cost: &Cost, owed: &Owed, bill: &Bill<'_>) -> Option<Plan> {
        if cost.parts.iter().all(|p| use_of(&p.pay).is_none()) {
            return self.plan_mana(cost, owed, bill, true);
        }
        // first without touching anything that could pay for the other parts
        self.plan_mana(cost, owed, bill, false)
            .filter(|plan| self.leaves_enough(cost, bill, plan))
            .or_else(|| self.plan_mana(cost, owed, bill, true).filter(|plan| self.leaves_enough(cost, bill, plan)))
    }

    fn plan_mana(&self, cost: &Cost, owed: &Owed, bill: &Bill<'_>, all: bool) -> Option<Plan> {
        self.at_rest(|g| g.plan_mana_now(cost, owed, bill, all))
    }

    fn plan_mana_now(&self, cost: &Cost, owed: &Owed, bill: &Bill<'_>, all: bool) -> Option<Plan> {
        let mut avoid = Vec::new();
        if cost.uses_up_source() || cost.has(&Pay::Tap) {
            avoid.push((bill.source(), true));
        }
        if !all {
            for part in &cost.parts {
                if let Some(used) = use_of(&part.pay) {
                    avoid.extend(self.payable_with(part, bill).into_iter().map(|id| (id, used == Use::Tapped)));
                }
            }
            // if it is in there twice, tapping counts
            avoid.sort_by_key(|(id, tap)| (*id, !tap));
            avoid.dedup_by_key(|(id, _)| *id);
        }
        self.plan(cost, owed, bill, &avoid)
    }

    /// Whether the other parts of the cost can be paid with different cards.
    fn leaves_enough(&self, cost: &Cost, bill: &Bill<'_>, plan: &Plan) -> bool {
        let used: Vec<_> = plan
            .uses
            .iter()
            .map(|(u, _)| {
                let cost = &self.card(u.card).rules.activated[u.ability].cost;
                (u.card, cost.has(&Pay::Tap), cost.uses_up_source())
            })
            .chain(plan.helpers.iter().map(|(id, _)| {
                let gone = self.card(*id).zone != Zone::Battlefield;
                (*id, !gone, gone)
            }))
            .collect();
        [Use::Tapped, Use::Gone].into_iter().all(|kind| {
            let parts = cost.parts.iter().filter(|p| use_of(&p.pay) == Some(kind));
            let mut wanted: Vec<(Vec<CardId>, usize)> = Vec::new();
            for part in parts {
                let mut cards = self.payable_with(part, bill);
                cards.retain(|id| {
                    !used.iter().any(|(u, tapped, gone)| u == id && (*gone || *tapped && kind == Use::Tapped))
                });
                let n = self.amount(&part.amount, bill.ctx, bill.steps.unwrap_or_default());
                let n = match &part.pay {
                    Pay::TapOthers { power: true, .. } => {
                        // any of them can be needed
                        let power = cards.iter().map(|id| self.tap_power(&self.snap(*id), bill)).sum::<i32>();
                        if power < n {
                            return false;
                        }
                        continue;
                    }
                    Pay::Discard(What::Hand) | Pay::SacrificeAll(_) | Pay::Exile { what: What::All, .. } => continue,
                    Pay::Sacrifice(What::Source)
                    | Pay::Discard(What::Source)
                    | Pay::Return(What::Source)
                    | Pay::Exile { what: What::Source | What::This(_), .. }
                    | Pay::ToLibrary { what: What::Source, .. } => 1,
                    _ => usize::try_from(n).unwrap_or(0),
                };
                wanted.push((cards, n));
            }
            wanted.sort_by_key(|(cards, _)| cards.len());
            distinct(&wanted, &mut Vec::new())
        })
    }

    // --- paying ---

    /// Pays a cost, or returns `None` if that turns out to be impossible. `spend` is the mana set
    /// aside for it, if that was decided already.
    pub(crate) fn pay(
        &mut self,
        io: Io<'_, '_>,
        cost: &Cost,
        bill: &Bill<'_>,
        spend: Option<&Spend>,
    ) -> Result<Option<Receipt>, Stop> {
        let cycles = matches!(bill.of, Of::Ability(a) if a.tag == Tag::Cycling);
        self.paying.push(PaidFor { card: bill.source(), spell: bill.is_spell(), teamwork: false, cycles });
        let receipt = self.pay_all(io, cost, bill, spend);
        self.paying.pop();
        receipt
    }

    fn pay_all(
        &mut self,
        io: Io<'_, '_>,
        cost: &Cost,
        bill: &Bill<'_>,
        spend: Option<&Spend>,
    ) -> Result<Option<Receipt>, Stop> {
        let cost = &self.raised(cost, bill).into_owned();
        if !cost.parts.iter().all(|p| self.can_pay_part(p, bill)) || !self.adds_up(cost, bill) {
            return Ok(None);
        }
        let mut receipt = Receipt::default();
        let split =
            if cost.mana_of_exiled { cost.parts.len() } else { cost.parts.partition_point(|p| p.pay.order() < 0) };
        let (first, rest) = cost.parts.split_at(split);
        for part in first {
            if !self.pay_part(io, part, bill, &mut receipt)? {
                return Ok(None);
            }
            self.part_is_paid(bill);
        }
        let mut cost = cost.clone();
        if cost.mana_of_exiled {
            let exiled = receipt.cards.iter().find(|(how, _)| *how == Paid::Exiled).map(|(_, card)| card);
            let Some(card) = exiled else { return Ok(None) };
            let mana = card.rules.mana_cost.clone().unwrap_or_default();
            // the parts are paid, so nothing has to be left for them
            (cost.mana, cost.parts) = (mana, Vec::new());
        }
        if !self.pay_mana(io, &cost, bill, spend, &mut receipt)? {
            return Ok(None);
        }
        for part in rest {
            self.between_parts(bill);
            if let Some(now) = self.paying.last_mut() {
                now.teamwork = now.spell && matches!(part.pay, Pay::TapOthers { power: true, .. });
            }
            if !self.pay_part(io, part, bill, &mut receipt)? {
                return Ok(None);
            }
            self.part_is_paid(bill);
        }
        Ok(Some(receipt))
    }

    /// What one part of a cost moves has moved together. Java: `CostPartWithList.handleChangeZoneTrigger`.
    fn part_is_paid(&mut self, bill: &Bill<'_>) {
        if bill.ctx.attempt.is_none() {
            self.moves_event();
        }
    }

    /// Costs are paid one after the other, so each sees what the one before left.
    fn between_parts(&mut self, bill: &Bill<'_>) {
        if bill.ctx.attempt.is_some() {
            // still part of the event that a replacement effect changes
        } else if matches!(bill.of, Of::Ability(a) if a.is_mana) {
            // Java: `CostPartWithList.executePayment`
            self.collect_triggers(false);
        } else {
            self.reset_triggers();
        }
    }

    fn pay_mana(
        &mut self,
        io: Io<'_, '_>,
        cost: &Cost,
        bill: &Bill<'_>,
        spend: Option<&Spend>,
        receipt: &mut Receipt,
    ) -> Result<bool, Stop> {
        if let Some(spend) = spend {
            let Some(mana) = self.spend(bill, spend) else { return Ok(false) };
            receipt.mana = mana;
            return Ok(true);
        }
        let p = bill.payer;
        let mut owed = self.owed(cost, bill.ctx.x, bill);
        if owed.is_nothing() && cost.mana.symbols.is_empty() && cost.mana.generic <= 0 {
            return Ok(true);
        }
        let Some(helped) = self.assist(io, bill, &mut owed)? else { return Ok(false) };
        if io[self.who_decides(p)].pays_by_hand(self, p) {
            self.help_by_hand(io, cost, bill, &mut owed)?;
        }
        // symbols paid with life by hand when "Auto" went on from there, and how many of them were Phyrexian
        let (mut by_life, mut by_life_marked) = (0, 0);
        let by_hand = if io[self.who_decides(p)].pays_by_hand(self, p) {
            match self.pay_by_hand(io, bill, &owed)? {
                ByHand::Paid(spend, life) => Some((Some(spend), life)),
                ByHand::Auto(rest) => {
                    // the life chosen by hand stays chosen: the engine pays what is left
                    if let Some((left, n, marked)) = rest {
                        owed = left;
                        by_life = n;
                        by_life_marked = marked;
                    }
                    None
                }
                ByHand::Cancel => return Ok(false),
            }
        } else {
            None
        };
        let (spend, life) = if let Some(paid) = by_hand {
            paid
        } else if let Some(mut given) = io[self.who_decides(p)].payment(self, p, bill.source()) {
            self.help(io, bill.source(), &given.helpers, &mut owed)?;
            if let (None, Some(left)) = (&given.spent, given.left) {
                self.settle_uses(&mut given.uses, &owed, left, bill);
            }
            for u in &given.uses {
                if !self.use_mana(io, p, u, None)? {
                    return Ok(false);
                }
            }
            match self.spent_as_given(bill, &owed, &given) {
                Some((mana, life)) => {
                    receipt.mana = mana;
                    (None, life)
                }
                None => match self.spend_from_pool(&owed, bill, self.player(p).life) {
                    Some((spend, life)) => (Some(spend), life),
                    None => return Ok(false),
                },
            }
        } else {
            let Some(plan) = self.plan_owed(cost, &owed, bill) else { return Ok(false) };
            let symbol = |kind: usize| ManaSymbol::parse(["W", "U", "B", "R", "G", "C"][kind]);
            let helpers: Vec<_> = plan.helpers.iter().map(|(id, kind)| (*id, kind.and_then(symbol))).collect();
            self.help(io, bill.source(), &helpers, &mut owed)?;
            for (u, own) in &plan.uses {
                if !self.use_mana(io, p, u, own.as_ref())? {
                    return Ok(false);
                }
            }
            (plan.spend, plan.life)
        };
        if let Some(spend) = spend {
            let Some(mana) = self.spend(bill, &spend) else { return Ok(false) };
            receipt.mana = mana;
        }
        receipt.mana.extend(helped);
        let life = life + by_life;
        if bill.is_spell() {
            // life for black mana is not the same. Java: `setSpendPhyrexianMana`
            let marked = owed.symbols.iter().filter(|s| s.is_phyrexian()).count() as i32 + by_life_marked;
            self.card_mut(bill.source()).compleated += 2 * life.min(marked);
        }
        for _ in 0..life {
            self.lose_life(io, p, 2)?;
        }
        Ok(true)
    }

    /// Asks a person who pays by hand which mana ability to use next, until the mana they made pays what is owed: then
    /// it is spent. "Auto" leaves the rest to the engine, "Cancel" gives up the spell or ability. Java: `InputPayMana`.
    fn pay_by_hand(&mut self, io: Io<'_, '_>, bill: &Bill<'_>, owed: &Owed) -> Result<ByHand, Stop> {
        let p = bill.payer;
        let source = bill.source();
        // what is still owed after the life paid by hand, and how many symbols that was (of them Phyrexian)
        let mut left = owed.clone();
        let (mut by_life, mut marked) = (0, 0);
        loop {
            // life is paid only when it is clicked, as in Java: the mana made has to pay the rest
            if let Some((spend, _)) = self.spend_from_pool(&left, bill, 0) {
                return Ok(ByHand::Paid(spend, by_life));
            }
            let mut choices: Vec<Choice> = self
                .actions(p, true)
                .into_iter()
                .filter(|c| matches!(c, Choice::MakeMana(id, _) if *id != source))
                .collect();
            choices.push(Choice::Text(AUTO.to_owned()));
            choices.push(Choice::Text(CANCEL.to_owned()));
            // two life for one more symbol, as clicking one's own life total does. Java: `onPlayerSelected`
            let symbol = left
                .symbols
                .iter()
                .position(|s| s.is_phyrexian())
                .or_else(|| left.symbols.iter().position(|s| left.takes_life(*s)));
            let life = symbol.is_some() && self.player(p).life >= 2 * (by_life + 1) && !self.cant_pay_life(bill);
            if life {
                choices.push(Choice::Text(LIFE.to_owned()));
            }
            let cost = owed_text(&left);
            let picked =
                self.ask_about(io, p, Question::PayMana(source), Some(source), choices.clone(), 1, 1, Some(cost))?;
            match picked.first().and_then(|i| choices.get(*i)) {
                Some(Choice::MakeMana(id, i)) => {
                    self.make_mana(io, p, *id, *i)?;
                }
                Some(Choice::Text(t)) if t == AUTO => {
                    return Ok(ByHand::Auto((by_life > 0).then_some((left, by_life, marked))));
                }
                Some(Choice::Text(t)) if t == LIFE && life => {
                    if let Some(at) = symbol {
                        marked += i32::from(left.symbols.remove(at).is_phyrexian());
                        by_life += 1;
                    }
                }
                _ => return Ok(ByHand::Cancel),
            }
        }
    }

    /// Asks a person who pays by hand what to exile for delve and what to tap for improvise and convoke, as Java asks
    /// before any mana is paid (`CostAdjustment.adjust`). What is chosen pays what it can of what is owed.
    fn help_by_hand(&mut self, io: Io<'_, '_>, cost: &Cost, bill: &Bill<'_>, owed: &mut Owed) -> Result<(), Stop> {
        let (p, source) = (bill.payer, bill.source());
        let might = self.helpers(cost, bill);
        let kinds = [
            (might.exile, Question::Delve as fn(CardId) -> Question, false),
            (might.improvise, Question::Improvise, false),
            (might.convoke, Question::Convoke, true),
        ];
        for (cards, question, by_color) in kinds {
            // a card that is gone or tapped by now cannot help
            let cards: Vec<_> = cards
                .into_iter()
                .filter(|id| {
                    let c = self.card(*id);
                    matches!(c.zone, Zone::Battlefield | Zone::Graveyard) && !c.tapped
                })
                .collect();
            // only convoke pays for colored mana
            let owes = if by_color { owed.mana_value() } else { owed.generic };
            let most = cards.len().min(usize::try_from(owes).unwrap_or(0));
            if most == 0 {
                continue;
            }
            let choices = cards.iter().copied().map(Choice::Card).collect();
            let chosen = self.ask_cards(io, p, question(source), Some(source), choices, 0, most)?;
            let mut helpers = Vec::new();
            for id in chosen {
                // a creature pays for a symbol of its color that is still owed, else for generic mana
                let symbol = if by_color { self.convoke_symbol(id, owed) } else { None };
                match symbol {
                    Some(s) => owed.less_symbol(s, 1),
                    None => owed.less_generic(1),
                }
                helpers.push((id, symbol));
            }
            // what they pay is off what is owed already
            self.help(io, source, &helpers, &mut Owed::default())?;
        }
        Ok(())
    }

    /// The symbol that a creature convokes, if it has a color that something owed takes.
    fn convoke_symbol(&self, id: CardId, owed: &Owed) -> Option<ManaSymbol> {
        let colors = self.card(id).rules.colors;
        [Colors::WHITE, Colors::BLUE, Colors::BLACK, Colors::RED, Colors::GREEN]
            .into_iter()
            .filter(|c| colors.intersects(*c))
            .find(|c| owed.symbols.iter().any(|s| s.colors().intersects(*c)))
            .and_then(|c| ManaSymbol::parse(["W", "U", "B", "R", "G"][c.0.trailing_zeros() as usize]))
    }

    /// Taps or exiles what helps to pay: for a symbol, or for generic mana.
    fn help(
        &mut self,
        io: Io<'_, '_>,
        source: CardId,
        helpers: &[(CardId, Option<ManaSymbol>)],
        owed: &mut Owed,
    ) -> Result<(), Stop> {
        let mut tapped = Vec::new();
        for (id, symbol) in helpers {
            match symbol {
                Some(s) => owed.less_symbol(*s, 1),
                None => owed.less_generic(1),
            }
            if self.card(*id).zone == Zone::Graveyard {
                self.exile_to_pay(io, *id, source)?;
                self.card_mut(source).delved.push(*id);
            } else if self.tap_by(io, *id, Some(self.card(*id).controller))? {
                tapped.push(*id);
            }
        }
        let convoking = |id: &CardId| self.card(*id).rules.is(CoreType::Creature);
        let helped: Vec<_> = tapped.iter().copied().filter(convoking).map(|id| self.obj(id)).collect();
        if self.card(source).rules.pays_with.convoke {
            self.card_mut(source).convoked.extend(helped);
        }
        self.tapped_together(&tapped);
        Ok(())
    }

    /// Spends the mana a recording says was spent, or leaves what it says was left.
    fn spent_as_given(
        &mut self,
        bill: &Bill<'_>,
        owed: &Owed,
        given: &crate::decide::Payment,
    ) -> Option<(Vec<Mana>, i32)> {
        let p = bill.payer;
        let mut pool = self.player(p).pool.clone();
        let mut mana = Vec::new();
        if let Some(spent) = &given.spent {
            let mut elsewhere = Vec::new();
            for (kind, card) in spent {
                match pool.iter().position(|m| m.kind == *kind && m.source.obj.id == *card) {
                    Some(at) => mana.push(pool.remove(at)),
                    None => elsewhere.push(*kind),
                }
            }
            // Forge can name one source too often, when a trigger made more of the same kind
            for kind in elsewhere {
                let at = pool.iter().position(|m| m.kind == kind)?;
                mana.push(pool.remove(at));
            }
        } else {
            let made = self.player(p).mana();
            let left = given.left?;
            for kind in 0..6 {
                for _ in 0..(made[kind] - left[kind]).max(0) {
                    let at = pool.iter().position(|m| m.kind == kind)?;
                    mana.push(pool.remove(at));
                }
            }
            if (0..6).any(|k| left[k] > made[k]) {
                return None;
            }
        }
        let life = self.pays_exactly(owed, &mana, self.player(p).life)?;
        self.player_mut(p).pool = pool;
        Some((mana, life))
    }

    /// Uses a mana ability. It does not go on the stack.
    pub(crate) fn use_mana(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        u: &ManaUse,
        spend: Option<&Spend>,
    ) -> Result<bool, Stop> {
        let rules = Arc::clone(&self.card(u.card).rules);
        let Some(ability) = rules.activated.get(u.ability) else { return Ok(false) };
        if !self.usable_now(p, u.card, u.ability, ability) {
            return Ok(false);
        }
        let root = Some(Root::Activated(Arc::clone(ability)));
        let mut ctx = Ctx { you: p, x: u.x, root, ..self.ctx(u.card) };
        let attached = |id: &CardId| self.card(*id).attached_to == Some(u.card);
        ctx.attached = self.battlefield.iter().copied().filter(attached).collect();
        let Some(steps) = self.choose_steps(io, p, &ability.effect, &ctx)? else { return Ok(false) };
        let bill = Bill { ctx: &ctx, payer: p, of: Of::Ability(ability), steps: Some(&[]) };
        let Some(receipt) = self.pay(io, &ability.cost, &bill, spend)? else { return Ok(false) };
        ctx.paid = receipt.cards;
        ctx.counters_paid = receipt.counters;
        ctx.life_paid = receipt.life;
        ctx.spent = Arc::new(receipt.mana);
        ctx.choose.clone_from(&u.made);
        ctx.tapped_for_mana = ability.cost.has(&Pay::Tap);
        self.count_use(u.card, AbilityRef::activated(&rules, u.ability));
        let source = self.snap(u.card);
        let targets = steps.iter().flat_map(|s| &s.targets).copied().collect();
        self.annals.used.push(Used { ability: Arc::clone(ability), source, by: p, targets });
        self.past_mut(p).tapped_land |= ctx.tapped_for_mana && ctx.source.types().is(CoreType::Land);
        // Java: `MagicStack.add`, which carries mana abilities out instead of putting them on the stack
        let item = StackItem {
            spell: None,
            lost_card: false,
            ctx: Ctx { kind: AbilityKind::Activated, ..ctx.clone() },
            steps: steps.clone(),
            trigger: None,
            loyalty: ability.loyalty,
            tag: ability.tag,
            exhaust: ability.exhaust,
            power_up: ability.power_up,
            bare: false,
            text: ability.text.clone(),
        };
        self.activated_this(&item);
        self.run_steps(io, &mut ctx, &steps, 0, &ability.text)?;
        let source = self.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        let cause = Cause { player: Some(p), amount: ctx.mana_made, ..Cause::default() }
            .with(Key::SpellAbility, [Thing::Spell(Arc::new(Spell::of(&item, Arc::clone(&source))))])
            .with(Key::Source, [Thing::Card(source)]);
        self.happen_watched(TriggerType::AbilityResolves, cause);
        Ok(true)
    }

    #[expect(clippy::too_many_lines, reason = "one arm for each kind of cost")]
    fn pay_part(&mut self, io: Io<'_, '_>, part: &Part, bill: &Bill<'_>, receipt: &mut Receipt) -> Result<bool, Stop> {
        // Java decides every part of a cost alone, before paying any of them. One that takes what another part has
        // taken already pays nothing more.
        if !matches!(part.pay, Pay::GainControl(_)) && !self.can_pay_part(part, bill) {
            return Ok(false);
        }
        let (id, p) = (bill.source(), bill.payer);
        let n = self.amount(&part.amount, bill.ctx, bill.steps.unwrap_or_default()).max(0);
        let count = usize::try_from(n).unwrap_or(0);
        let mut note = |g: &Self, what, cards: &[CardId]| {
            receipt.cards.extend(cards.iter().map(|id| (what, g.snap(*id))));
        };
        crate::seen::worked(part);
        match &part.pay {
            Pay::Tap => {
                if self.tap_by(io, id, Some(p))? {
                    self.tapped_together(&[id]);
                }
            }
            Pay::Untap => {
                self.untap(id, None);
            }
            Pay::Life => {
                if n > 0 && self.does(io, Target::Player(p), Doing::PayLife, n)?.is_some() {
                    self.paying_life = true;
                    let lost = self.lose_life(io, p, n);
                    self.paying_life = false;
                    lost?;
                    receipt.life = n;
                    let paid = Cause { player: Some(p), amount: n, ..Cause::default() };
                    self.happen_watched(TriggerType::PayLife, paid.with(Key::Player, [Thing::Player(p)]));
                }
            }
            Pay::HalfLife => {
                let half = (self.player(p).life + 1).div_euclid(2).max(0);
                self.lose_life(io, p, half)?;
            }
            Pay::Roll { sides, name } => {
                let rolls = self.roll_for(io, p, (n, *sides, 0), 0, false, false)?;
                receipt.rolled.push((name.clone(), rolls.iter().sum()));
            }
            Pay::StoredRoll { which, name } => {
                let Some(result) = self.pay_with_rolls(io, p, id, *which)? else { return Ok(false) };
                receipt.rolled.push((name.clone(), result));
            }
            Pay::Flip => {
                for _ in 0..n {
                    self.flips(io, p, id, false)?;
                }
            }
            Pay::AddMana(kind) => {
                let source = self.known(bill.ctx.source.obj).unwrap_or_else(|| Arc::clone(&bill.ctx.source));
                let mana = Mana { kind: *kind, snow: false, source, spec: None, by: p };
                self.player_mut(p).pool.extend(std::iter::repeat_n(mana, count));
            }
            Pay::PlayerCounters(kind) => self.add_player_counters(io, p, kind, n, p)?,
            Pay::Energy => {
                self.remove_player_counters(p, &crate::poison::energy(), n);
            }
            Pay::Damage => {
                let source = self.known(bill.ctx.source.obj).unwrap_or_else(|| Arc::clone(&bill.ctx.source));
                self.deal_damage(io, &[(source, Target::Player(p), n)], false)?;
            }
            Pay::Mill => {
                let top: Vec<_> = self.player(p).library.iter().take(count).copied().collect();
                let top = self.in_graveyard_order(io, &top);
                let how = Arrival { how: Some(Moved::Milled), ..Arrival::default() };
                let milled = self.move_cards_with(io, &top, Zone::Graveyard, &how)?;
                let cards: Vec<_> = milled.iter().map(|o| self.snap(o.id)).collect();
                receipt.cards.extend(cards.iter().map(|c| (Paid::Milled, Arc::clone(c))));
                self.milled_event(p, cards);
            }
            Pay::Draw(who) => {
                for q in self.alive().into_iter().filter(|q| self.player_matches(who, *q, bill.ctx)).collect::<Vec<_>>()
                {
                    self.draw(io, q, n)?;
                }
            }
            Pay::GainLife(who, players) => {
                let who = self.alive().into_iter().filter(|q| self.player_matches(who, *q, bill.ctx));
                for q in who.take(*players).collect::<Vec<_>>() {
                    self.gain_life(io, q, n)?;
                }
            }
            Pay::TapOthers { power, .. } => {
                let cards = self.payable_with(part, bill);
                let power_of = |g: &Self, id: &CardId| g.tap_power(&g.snap(*id), bill);
                let worth: Option<Worth<'_>> = if *power { Some(&power_of) } else { None };
                let cards = self.pick(io, bill, Question::Pay(Paying::Tap), cards, n, worth)?;
                note(self, Paid::Tapped, &cards);
                let mut tapped = Vec::new();
                for id in cards {
                    if self.tap_by(io, id, Some(p))? {
                        tapped.push(id);
                    }
                }
                self.tapped_together(&tapped);
            }
            Pay::TapAlike { .. } => {
                let cards = self.alike(self.payable_with(part, bill), Shared::CreatureType, 2);
                let cards = self.pick_alike(io, bill, Question::Pay(Paying::Tap), cards, n, Shared::CreatureType)?;
                note(self, Paid::Tapped, &cards);
                let mut tapped = Vec::new();
                for id in cards {
                    if self.tap_by(io, id, Some(p))? {
                        tapped.push(id);
                    }
                }
                self.tapped_together(&tapped);
            }
            Pay::UntapOthers { .. } => {
                let cards = self.payable_with(part, bill);
                let cards = self.pick(io, bill, Question::Pay(Paying::Untap), cards, n, None)?;
                note(self, Paid::Untapped, &cards);
                for id in &cards {
                    self.untap(*id, None);
                }
            }
            Pay::Unattach(_) | Pay::UnattachThis(_) => {
                let mut cards = self.payable_with(part, bill);
                if matches!(part.pay, Pay::Unattach(What::Cards(_))) {
                    cards = self.pick(io, bill, Question::Pay(Paying::Unattach), cards, 1, None)?;
                }
                for id in cards {
                    self.unattach(id);
                }
                self.refresh();
            }
            Pay::Sacrifice(what) => {
                let mut cards = self.payable_with(part, bill);
                if let What::Named(_, same) = what {
                    cards = self.pick_names(io, bill, Question::Sacrifice, cards, n, *same)?;
                } else if !matches!(what, What::Source | What::This(_)) {
                    cards = self.pick(io, bill, Question::Sacrifice, cards, n, None)?;
                }
                note(self, Paid::Sacrificed, &cards);
                self.sacrifice(io, &cards)?;
            }
            Pay::TapThis(_) => {
                let cards = self.payable_with(part, bill);
                note(self, Paid::Tapped, &cards);
                for id in &cards {
                    self.tap_by(io, *id, Some(p))?;
                }
            }
            Pay::SacrificeAll(_) | Pay::SacrificeThis(_) => {
                let cards = self.in_graveyard_order(io, &self.payable_with(part, bill));
                note(self, Paid::Sacrificed, &cards);
                self.sacrifice(io, &cards)?;
            }
            // only people learn something from it
            Pay::RevealChosen { .. } => {}
            Pay::ChooseColor => {
                let colors = self.ask_colors(io, p, id, count)?;
                self.card_mut(id).chosen.colors = (colors != Colors::NONE).then_some(colors);
            }
            Pay::Choose(effect) => {
                let ctx = Ctx { you: p, ..self.ctx(id) };
                self.run_now(io, effect, ctx)?;
            }
            Pay::Forage => {
                let (foods, grave) = (self.foods(bill), self.player(p).graveyard.clone());
                let names = ["exile three cards", "sacrifice a Food"];
                let open = names.iter().zip([grave.len() >= 3, !foods.is_empty()]).filter(|(_, can)| *can);
                let open: Vec<_> = open.map(|(name, _)| *name).collect();
                let choices = open.iter().map(|name| Choice::Text((*name).to_owned())).collect();
                let picked = self.ask(io, p, Question::Pay(Paying::Forage), Some(id), choices, 1, 1)?;
                if picked.first().is_some_and(|i| open[*i] == names[0]) {
                    for id in self.pick(io, bill, Question::Pay(Paying::Exile), grave, 3, None)? {
                        self.exile_to_pay(io, id, bill.source())?;
                    }
                } else {
                    let food = self.pick(io, bill, Question::Sacrifice, foods, 1, None)?;
                    self.sacrifice(io, &food)?;
                }
                self.player_event(TriggerType::Forage, p, 0, None);
            }
            Pay::Exert(what) => {
                let mut cards = self.payable_with(part, bill);
                if *what != What::Source {
                    cards = self.pick(io, bill, Question::Pay(Paying::Exert), cards, n, None)?;
                }
                cards.iter().for_each(|id| self.exert(*id, p));
            }
            Pay::Discard(what) => {
                let mut cards = self.payable_with(part, bill);
                match what {
                    What::Source | What::This(_) | What::LastDrawn => {}
                    What::LikeColored | What::InZones(..) => {}
                    What::All | What::Hand => cards = self.in_graveyard_order(io, &cards),
                    What::Random => {
                        cards = match io[self.who_decides(p)].random_cards(self, p, &cards, count) {
                            Some(given) => given,
                            None => {
                                self.rng.shuffle(&mut cards);
                                cards.truncate(count);
                                cards
                            }
                        }
                    }
                    What::Cards(_) | What::OnTop(_) | What::OneType(_) => {
                        cards = self.pick(io, bill, Question::Discard, cards, n, None)?;
                    }
                    What::Set(_, how) => cards = self.pick_set(io, bill, Question::Discard, cards, count, how)?,
                    What::Named(_, same) => {
                        cards = self.pick_names(io, bill, Question::Discard, cards, n, *same)?;
                    }
                }
                note(self, Paid::Discarded, &cards);
                self.discard(io, &cards)?;
            }
            Pay::Exile { from, whose, what } => {
                let mut cards = self.payable_with(part, bill);
                if from[..] == [Zone::Library] || matches!(what, What::OnTop(_)) {
                    cards.truncate(count);
                } else if let What::Set(_, how) = what {
                    cards = self.pick_set(io, bill, Question::Pay(Paying::Exile), cards, count, how)?;
                } else if let What::OneType(_) = what {
                    cards = self.pick_of_one_type(io, bill, cards, count)?;
                } else if !matches!(what, What::Source | What::This(_) | What::All) {
                    let question = Question::Pay(Paying::Exile);
                    cards = self.pick_of(io, bill, question, cards, n, *whose)?;
                }
                note(self, Paid::Exiled, &cards);
                for id in cards {
                    // a spell will not resolve after that, and a copy of one is nowhere
                    if from[..] == [Zone::Stack] {
                        self.stack.retain(|s| s.spell != Some(id));
                        if self.card(id).token {
                            self.end_spell_copy(id);
                            continue;
                        }
                    }
                    self.exile_to_pay(io, id, bill.source())?;
                }
            }
            Pay::Return(what) => {
                let mut cards = self.payable_with(part, bill);
                if *what != What::Source {
                    cards = self.pick(io, bill, Question::Pay(Paying::Return), cards, n, None)?;
                }
                note(self, Paid::Returned, &cards);
                // a creature put in place of one that was attacking attacks the same player
                if let Some(combat) = &mut self.combat {
                    let returned = combat.attacks.iter().filter(|a| cards.contains(&a.attacker.id));
                    let returned: Vec<_> = returned.map(|a| (bill.ctx.source.obj, a.defender)).collect();
                    combat.stand_ins.extend(returned);
                }
                for id in cards {
                    self.move_cards(io, &[id], Zone::Hand)?;
                }
            }
            // Java: a cumulative upkeep makes a part of one card for each counter, and each is looked at alone
            Pay::GainControl(_) => {
                for _ in 0..n.max(1) {
                    let cards = self.payable_with(part, bill);
                    if cards.is_empty() {
                        break;
                    }
                    let cards = self.pick(io, bill, Question::Pay(Paying::GainControl), cards, 1, None)?;
                    let time = self.tick();
                    for id in cards {
                        self.alter_at(time, vec![self.obj(id)], vec![crate::layers::What::Control(p)], Vec::new());
                    }
                    self.refresh();
                }
            }
            Pay::Reveal(_, what) => {
                let mut cards = self.payable_with(part, bill);
                if matches!(what, What::Cards(_)) {
                    cards = self.pick(io, bill, Question::Pay(Paying::Reveal), cards, n, None)?;
                }
                if *what == What::LikeColored {
                    cards = self.alike(cards, Shared::Color, 2);
                    let question = Question::Pay(Paying::Reveal);
                    cards = self.pick_alike(io, bill, question, cards, n, Shared::Color)?;
                }
                note(self, Paid::Revealed, &cards);
                self.reveal_cards(&cards);
                for id in &cards {
                    self.note(Kind::Other, |s| s.player(p).verb("reveals").t(" ").real(*id));
                }
            }
            Pay::Counters(kind, what) => {
                let (mut from, mut n) = (id, n);
                if let What::This(id) = what {
                    (from, n) = (*id, self.counters_left(*id, kind));
                } else if *what != What::Source {
                    let mut cards = self.payable_with(part, bill);
                    cards.retain(|id| self.counters_left(*id, kind) >= n);
                    match self.pick(io, bill, Question::Pay(Paying::Counters), cards, 1, None)?.first() {
                        Some(id) => from = *id,
                        None => return Ok(false),
                    }
                }
                receipt.counters = n;
                let source = bill.ctx.source.obj;
                if *what == What::Source && !self.is_current(source) {
                    if let Some(last) = self.card_mut(id).last.as_mut().filter(|s| s.obj == source) {
                        let counters = &mut Arc::make_mut(last).counters;
                        let same = |k: &CounterKind| kind.as_ref().is_none_or(|kind| kind == k);
                        counters.iter_mut().filter(|(k, _)| same(k)).for_each(|(_, have)| *have -= n);
                        counters.retain(|(_, n)| *n > 0);
                    }
                } else if !self.pay_counters(io, bill, from, kind, n)? {
                    return Ok(false);
                }
            }
            Pay::AnyCounters(kind, _) => {
                receipt.counters = n;
                for _ in 0..n {
                    let mut cards = self.payable_with(part, bill);
                    cards.retain(|id| self.counters_left(*id, kind) > 0);
                    let from = self.pick(io, bill, Question::Pay(Paying::Counters), cards, 1, None)?;
                    let Some(from) = from.first() else { return Ok(false) };
                    if !self.pay_counters(io, bill, *from, kind, 1)? {
                        return Ok(false);
                    }
                }
            }
            Pay::PutCounters(kind, what) => {
                let mut to = self.payable_with(part, bill);
                if *what != What::Source {
                    to = self.pick(io, bill, Question::Pay(Paying::PutCounters), to, 1, None)?;
                }
                note(self, Paid::Countered, &to);
                for id in to {
                    let puts = vec![(Target::Card(self.obj(id)), kind.clone(), n)];
                    self.put_counters_by(io, puts, (p, matches!(bill.of, Of::Effect)))?;
                }
            }
            Pay::ToLibrary { whose, what, bottom, .. } => {
                let mut cards = self.payable_with(part, bill);
                if *what != What::Source {
                    cards = self.pick_of(io, bill, Question::Pay(Paying::ToLibrary), cards, n, *whose)?;
                }
                for id in cards {
                    let how = Arrival { position: if *bottom { -1 } else { 0 }, ..Arrival::default() };
                    self.move_cards_with(io, &[id], Zone::Library, &how)?;
                }
            }
            Pay::ExiledToGraveyard(_) => {
                let cards = self.payable_with(part, bill);
                for id in self.pick(io, bill, Question::Pay(Paying::ToGraveyard), cards, n, None)? {
                    self.move_cards(io, &[id], Zone::Graveyard)?;
                }
            }
            Pay::Evidence | Pay::ExileWorth(_) => {
                let cards = self.payable_with(part, bill);
                let value = |g: &Self, id: &CardId| g.value_of(*id);
                let cards = self.pick(io, bill, Question::Pay(Paying::Exile), cards, n, Some(&value))?;
                note(self, if part.pay == Pay::Evidence { Paid::Collected } else { Paid::Exiled }, &cards);
                for id in cards {
                    self.exile_to_pay(io, id, bill.source())?;
                }
                self.player_event(TriggerType::CollectEvidence, p, 0, None);
            }
        }
        self.refresh();
        Ok(true)
    }

    fn exile_to_pay(&mut self, io: Io<'_, '_>, id: CardId, source: CardId) -> Result<(), Stop> {
        let exiled_with = Some(self.obj(source));
        self.move_cards_with(
            io,
            &[id],
            Zone::Exile,
            &Arrival { exiled_with, how: Some(Moved::Paid), ..Arrival::default() },
        )
        .map(drop)
    }

    /// Asks which cards to pay with: `n` of them, or any number that are worth `n` together.
    fn pick(
        &self,
        io: Io<'_, '_>,
        bill: &Bill<'_>,
        question: Question,
        cards: Vec<CardId>,
        n: i32,
        worth: Option<Worth<'_>>,
    ) -> Result<Vec<CardId>, Stop> {
        let choices = cards.iter().copied().map(Choice::Card).collect();
        let count = usize::try_from(n).unwrap_or(0).min(cards.len());
        let (min, max) = if worth.is_some() { (usize::from(n > 0), cards.len()) } else { (count, count) };
        let mut picked = self.ask_cards(io, bill.payer, question, Some(bill.source()), choices, min, max)?;
        if let Some(worth) = worth {
            // not enough yet: whatever comes next
            for id in cards {
                if picked.iter().map(|id| worth(self, id)).sum::<i32>() < n && !picked.contains(&id) {
                    picked.push(id);
                }
            }
        }
        Ok(picked)
    }

    /// Those of which there are so many with something in common, with themselves.
    fn alike(&self, cards: Vec<CardId>, what: Shared, n: usize) -> Vec<CardId> {
        let all: Vec<_> = cards.iter().map(|id| self.snap(*id)).collect();
        let enough = |id: &CardId| {
            let card = self.snap(*id);
            all.iter().filter(|c| shares(what, c, &card)).count() >= n
        };
        cards.iter().copied().filter(enough).collect()
    }

    /// One after another, each with something in common with the first one.
    fn pick_alike(
        &self,
        io: Io<'_, '_>,
        bill: &Bill<'_>,
        question: Question,
        mut open: Vec<CardId>,
        n: i32,
        what: Shared,
    ) -> Result<Vec<CardId>, Stop> {
        let mut picked: Vec<CardId> = Vec::new();
        for _ in 0..n {
            let Some(&id) = self.pick(io, bill, question.clone(), open.clone(), 1, None)?.first() else { break };
            picked.push(id);
            let first = self.snap(picked[0]);
            open.retain(|o| *o != id && shares(what, &self.snap(*o), &first));
        }
        Ok(picked)
    }

    /// Cards that are something together. Whoever chooses others gets the first ones that will do.
    fn pick_set(
        &self,
        io: Io<'_, '_>,
        bill: &Bill<'_>,
        question: Question,
        cards: Vec<CardId>,
        count: usize,
        how: &Together,
    ) -> Result<Vec<CardId>, Stop> {
        let choices = cards.iter().copied().map(Choice::Card).collect();
        let (min, max) = if how.counts() { (count, count) } else { (1, cards.len()) };
        let picked = self.ask_cards(io, bill.payer, question, Some(bill.source()), choices, min.min(max), max)?;
        let fine = self.is_set(&picked, how, bill);
        Ok(if fine { picked } else { self.some_set(&cards, &picked, how, count, bill).unwrap_or_default() })
    }

    fn is_set(&self, cards: &[CardId], how: &Together, bill: &Bill<'_>) -> bool {
        let card = |id: &CardId| self.card(*id);
        match how {
            Together::Types(n) => {
                let has = |t: &&CoreType| cards.iter().any(|id| card(id).rules.is(**t));
                CoreType::ALL.iter().filter(has).count() >= *n
            }
            Together::Symbols(colors, n) => {
                let of = |id: &CardId| {
                    let mana = card(id).rules.mana_cost.as_ref();
                    let symbols = mana.into_iter().flat_map(|m| &m.symbols);
                    symbols.filter(|s| s.colors().intersects(*colors)).count() as i32
                };
                cards.iter().map(of).sum::<i32>() >= *n
            }
            Together::ManaValue(n) => {
                let n = self.amount(n, bill.ctx, bill.steps.unwrap_or_default());
                cards.iter().map(|id| self.value_of(*id)).sum::<i32>() == n
            }
        }
    }

    /// Some of these cards that will do, beginning with those that somebody wanted.
    fn some_set(
        &self,
        cards: &[CardId],
        wanted: &[CardId],
        how: &Together,
        count: usize,
        bill: &Bill<'_>,
    ) -> Option<Vec<CardId>> {
        let mut all = wanted.to_vec();
        all.extend(cards.iter().filter(|id| !wanted.contains(id)));
        match how {
            Together::Symbols(..) => (!all.is_empty() && self.is_set(&all, how, bill)).then_some(all),
            Together::Types(_) => {
                if all.len() < count || !self.is_set(&all, how, bill) {
                    return None;
                }
                // each time the card with the most types that are still missing. Java does not look whether so few
                // cards can have so many types between them
                let types = |id: &CardId| {
                    let rules = &self.card(*id).rules;
                    CoreType::ALL.iter().filter(|t| rules.is(**t)).copied().collect::<Vec<_>>()
                };
                let (mut out, mut seen): (Vec<CardId>, Vec<CoreType>) = (Vec::new(), Vec::new());
                while out.len() < count {
                    let new = |id: &CardId| types(id).iter().filter(|t| !seen.contains(t)).count();
                    let left = all.iter().filter(|id| !out.contains(id));
                    let best = left.rev().max_by_key(|id| new(id)).copied()?;
                    seen.extend(types(&best));
                    out.push(best);
                }
                self.is_set(&out, how, bill).then_some(out)
            }
            Together::ManaValue(n) => {
                let n = self.amount(n, bill.ctx, bill.steps.unwrap_or_default());
                // the cards that make up each sum, with as few as possible looked at twice
                let mut sums: Vec<(i32, Vec<CardId>)> = vec![(0, Vec::new())];
                for id in all {
                    let value = self.value_of(id);
                    for (sum, with) in sums.clone() {
                        let more: Vec<_> = with.iter().copied().chain([id]).collect();
                        if sum + value == n {
                            return Some(more);
                        }
                        if sum + value < n && !sums.iter().any(|(s, _)| *s == sum + value) {
                            sums.push((sum + value, more));
                        }
                    }
                }
                None
            }
        }
    }

    /// Those of which there is another one with the same name.
    fn with_twins(&self, cards: Vec<CardId>) -> Vec<CardId> {
        let twin =
            |id: &CardId| cards.iter().any(|o| o != id && self.card(*o).rules.shares_name(&self.card(*id).rules));
        cards.iter().copied().filter(twin).collect()
    }

    /// This many different colors.
    pub(crate) fn ask_colors(&self, io: Io<'_, '_>, p: PlayerId, id: CardId, n: usize) -> Result<Colors, Stop> {
        let colors = ["white", "blue", "black", "red", "green"];
        let choices = colors.iter().map(|c| Choice::Text((*c).to_owned())).collect();
        let picked = self.ask(io, p, Question::Choose(Wanted::Colors), Some(id), choices, n, n)?;
        Ok(Colors(picked.iter().fold(0, |mask, i| mask | 1 << i)))
    }

    /// One after another, so that enough others with one of the types that they share are left.
    fn pick_of_one_type(
        &self,
        io: Io<'_, '_>,
        bill: &Bill<'_>,
        mut open: Vec<CardId>,
        n: usize,
    ) -> Result<Vec<CardId>, Stop> {
        let of = |t: CoreType, id: &CardId| self.snap(*id).types().is(t);
        let mut types = CoreType::ALL.to_vec();
        let mut picked: Vec<CardId> = Vec::new();
        while picked.len() < n {
            types.retain(|t| open.iter().filter(|id| of(*t, id)).count() + picked.len() >= n);
            open.retain(|id| types.iter().any(|t| of(*t, id)));
            let question = Question::Pay(Paying::Exile);
            let Some(&id) = self.pick(io, bill, question, open.clone(), 1, None)?.first() else { break };
            picked.push(id);
            open.retain(|o| *o != id);
            types.retain(|t| of(*t, &id));
        }
        Ok(picked)
    }

    /// One after another, each with the same name as the first one or with a name that none of them has.
    fn pick_names(
        &self,
        io: Io<'_, '_>,
        bill: &Bill<'_>,
        question: Question,
        cards: Vec<CardId>,
        n: i32,
        same: bool,
    ) -> Result<Vec<CardId>, Stop> {
        let mut open = if same { self.with_twins(cards) } else { cards };
        let mut picked: Vec<CardId> = Vec::new();
        for _ in 0..n {
            let Some(&id) = self.pick(io, bill, question.clone(), open.clone(), 1, None)?.first() else { break };
            picked.push(id);
            open.retain(|o| *o != id && self.card(*o).rules.shares_name(&self.card(id).rules) == same);
        }
        Ok(picked)
    }

    /// Like [`Game::pick`], for cards that may all have to belong to the same player.
    fn pick_of(
        &self,
        io: Io<'_, '_>,
        bill: &Bill<'_>,
        question: Question,
        mut cards: Vec<CardId>,
        n: i32,
        whose: Owners,
    ) -> Result<Vec<CardId>, Stop> {
        if whose == Owners::OnePlayer {
            let count = usize::try_from(n).unwrap_or(0);
            let enough = |p: &PlayerId| cards.iter().filter(|id| self.card(**id).owner == *p).count() >= count;
            let players: Vec<_> = self.alive().into_iter().filter(enough).collect();
            let choices = players.iter().copied().map(Choice::Player).collect();
            let source = Some(bill.source());
            let picked = self.ask(io, bill.payer, Question::Pay(Paying::Whose), source, choices, 1, 1)?;
            let owner = picked.first().map(|i| players[*i]);
            cards.retain(|id| Some(self.card(*id).owner) == owner);
        }
        self.pick(io, bill, question, cards, n, None)
    }

    fn pay_counters(
        &mut self,
        io: Io<'_, '_>,
        bill: &Bill<'_>,
        from: CardId,
        kind: &Option<CounterKind>,
        n: i32,
    ) -> Result<bool, Stop> {
        if let Some(kind) = kind {
            self.remove_counters(from, kind, n, Some(bill.payer));
            return Ok(true);
        }
        for _ in 0..n {
            let kinds: Vec<_> = self.card(from).counters.iter().map(|(k, _)| k.clone()).collect();
            let choices = kinds.iter().map(|k| Choice::Text(k.name().to_owned())).collect();
            let picked = self.ask(io, bill.payer, Question::CounterKind, Some(from), choices, 1, 1)?;
            let Some(kind) = picked.first().map(|i| &kinds[*i]) else { return Ok(false) };
            let kind = kind.clone();
            self.remove_counters(from, &kind, 1, Some(bill.payer));
        }
        Ok(true)
    }

    /// True if it was not tapped already.
    pub(crate) fn tap(&mut self, io: Io<'_, '_>, id: CardId) -> Result<bool, Stop> {
        self.tap_by(io, id, None)
    }

    /// `by` is who does it, if anyone does: nobody taps attackers. Java: `Card.tap`.
    pub(crate) fn tap_by(&mut self, io: Io<'_, '_>, id: CardId, by: Option<PlayerId>) -> Result<bool, Stop> {
        self.tap_as(io, id, by, false)
    }

    /// A creature is tapped because it attacks, which nobody does.
    pub(crate) fn tap_to_attack(&mut self, io: Io<'_, '_>, id: CardId) -> Result<bool, Stop> {
        self.tap_as(io, id, None, true)
    }

    fn tap_as(&mut self, io: Io<'_, '_>, id: CardId, by: Option<PlayerId>, attacks: bool) -> Result<bool, Stop> {
        if self.card(id).tapped {
            return Ok(false);
        }
        if self.about_to(io, id, About::Tap(attacks))?.is_some_and(|o| o != crate::replace::Outcome::Updated) {
            return Ok(false);
        }
        self.card_mut(id).tapped = true;
        self.tapped_event(id, by, attacks);
        Ok(true)
    }

    /// Whether a tapped permanent would untap, in the untap step of `step` if that is why.
    pub(crate) fn can_untap(&self, id: CardId, step: Option<PlayerId>) -> bool {
        let card = self.card(id);
        // others that untap something in their own step do not ask for that
        if !card.tapped || step == Some(card.controller) && self.has(id, Kw::StaysTapped) {
            return false;
        }
        let event = Attempt {
            what: About::Untap(step),
            affected: Target::Card(self.obj(id)),
            card: Some(self.snap(id)),
            outcome: None,
            counting: None,
        };
        !self.cant_happen(&event)
    }

    pub(crate) fn target_card(&self, t: Target) -> Option<CardId> {
        match t {
            Target::Card(o) if self.is_current(o) => Some(o.id),
            _ => None,
        }
    }

    /// The kinds of mana this player does not lose (Java: `StaticAbilityUnspentMana`).
    fn kinds_kept(&self, p: PlayerId) -> u8 {
        let mut out = 0;
        for id in self.static_sources() {
            for s in &self.card(id).rules.statics {
                if let Static::KeepMana { player, kinds, conditions } = &**s {
                    let ctx = self.ctx(id);
                    if player.as_ref().is_none_or(|f| self.player_matches(f, p, &ctx))
                        && self.all_hold(conditions, &ctx)
                    {
                        crate::seen::worked(&**s);
                        out |= kinds;
                    }
                }
            }
        }
        out
    }

    /// CR 702.132: another player may pay for some of the generic mana. Returns that mana, or `None` if they could not
    /// pay after all.
    fn assist(&mut self, io: Io<'_, '_>, bill: &Bill<'_>, owed: &mut Owed) -> Result<Option<Vec<Mana>>, Stop> {
        if !bill.is_spell() || !self.card(bill.source()).rules.pays_with.assist || owed.generic == 0 {
            return Ok(Some(Vec::new()));
        }
        let others = self.opponents(bill.payer);
        let choices = others.iter().copied().map(Choice::Player).collect();
        let source = Some(bill.source());
        let picked = self.ask(io, bill.payer, Question::Assist, source, choices, 0, 1)?;
        let Some(helper) = picked.first().map(|i| others[*i]) else { return Ok(Some(Vec::new())) };
        let theirs = Bill { payer: helper, of: Of::Effect, ..*bill };
        let only = |generic| Owed { generic, ..Owed::default() };
        let can = |n: &i32| self.plan(&Cost::default(), &only(*n), &theirs, &[]).is_some();
        let choices = std::iter::once(0).chain((1..=owed.generic).take_while(can)).map(Choice::Number).collect();
        let n = self.ask(io, helper, Question::Help, source, choices, 1, 1)?.first().map_or(0, |i| *i as i32);
        if n > 0 {
            let cost = Cost { mana: ManaCost { generic: n, symbols: Vec::new() }, ..Cost::default() };
            let Some(paid) = self.pay(io, &cost, &theirs, None)? else { return Ok(None) };
            owed.less_generic(n);
            return Ok(Some(paid.mana.into_iter().map(|m| Mana { by: helper, ..m }).collect()));
        }
        Ok(Some(Vec::new()))
    }

    /// Mana that nothing keeps is lost at the end of each step (Java: `ManaPool.clearPool`).
    pub(crate) fn empty_pools(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let phase = self.phase;
        let had: Vec<_> = self.players.iter().map(|p| p.pool.len()).collect();
        let becomes = |p| if self.player(p).pool.is_empty() { None } else { self.lost_mana_becomes(p) };
        let kept: Vec<_> = self.player_ids().map(|p| (self.kinds_kept(p), becomes(p))).collect();
        for (p, (kept, becomes)) in self.players.iter_mut().zip(kept) {
            p.pool.retain_mut(|m| {
                kept & (1 << m.kind) != 0
                    || m.spec.as_ref().is_some_and(|s| {
                        phase != Phase::Cleanup && (s.persistent || s.combat && phase != Phase::EndCombat)
                    })
                    || becomes.is_some_and(|kind| {
                        m.kind = kind;
                        true
                    })
            });
        }
        for (p, had) in self.player_ids().zip(had).collect::<Vec<_>>() {
            let lost = had - self.player(p).pool.len();
            if lost > 0 && self.is_odd(Quirk::ManaBurns, None, Some(p)) {
                self.lose_life(io, p, lost as i32)?;
            }
        }
        Ok(())
    }
}

fn counters_of(card: &Snap, kind: &Option<CounterKind>) -> i32 {
    kind.as_ref().map_or_else(|| card.counters.iter().map(|(_, n)| n).sum(), |k| card.counters(k))
}

/// Whether each list can give that many cards without any card being used twice.
fn distinct(wanted: &[(Vec<CardId>, usize)], used: &mut Vec<CardId>) -> bool {
    let Some(((cards, n), rest)) = wanted.split_first() else { return true };
    if rest.is_empty() {
        return cards.iter().filter(|id| !used.contains(id)).count() >= *n;
    }
    if *n == 0 {
        return distinct(rest, used);
    }
    let one_less = |i: usize| -> Vec<(Vec<CardId>, usize)> {
        std::iter::once((cards[i + 1..].to_vec(), n - 1)).chain(rest.iter().cloned()).collect()
    };
    (0..cards.len()).filter(|i| !used.contains(&cards[*i])).collect::<Vec<_>>().into_iter().any(|i| {
        used.push(cards[i]);
        let fits = distinct(&one_less(i), used);
        used.pop();
        fits
    })
}

/// How paying by hand ended.
enum ByHand {
    /// The mana that was made pays it, spent like this, with this much life for black mana.
    Paid(Spend, i32),
    /// The engine pays the rest: what is owed then, with the symbols paid with life by hand and the Phyrexian ones of them.
    Auto(Option<(Owed, i32, i32)>),
    Cancel,
}

use crate::decide::{PAY_AUTO as AUTO, PAY_CANCEL as CANCEL, PAY_LIFE as LIFE};

/// What is owed, in mana symbols, as the question says it.
fn owed_text(owed: &Owed) -> String {
    let mut out: String = owed.symbols.iter().map(ToString::to_string).collect();
    if owed.generic > 0 || out.is_empty() {
        out.insert_str(0, &format!("{{{}}}", owed.generic));
    }
    out
}
