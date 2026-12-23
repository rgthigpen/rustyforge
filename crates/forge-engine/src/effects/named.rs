//! What the triggers of named mechanics do, and what is chosen while such a permanent enters.

use std::sync::Arc;

use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::cost::{Bill, Of};
use crate::decide::{Choice, Question};
use crate::events::Arrival;
use crate::lasting::Until;
use crate::layers::What;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader, simple};
use crate::mechanics::Marks;
use crate::poison::rad;
use crate::quirks::Quirk;
use crate::replace::Doing;
use crate::rules::{
    AbilityChange, CardRules, CounterKind, Deed, Defined, Enters, Event, Filter, Gained, Op, Phase, Trigger, Use, Zone,
};
use crate::state::{CardId, Ctx, Game, Moved, PendingTrigger, PlayerId, Snap, Step, Target};
use crate::turn::Stop;

/// Java: `SacrificeEffect` for the keyword exploit.
#[derive(Debug)]
struct Exploit {
    creature: Filter,
}

pub(crate) fn exploit(l: Lower<'_>) -> Lowered<Arc<dyn Act>> {
    Ok(Arc::new(Exploit { creature: l.filter("Creature")? }))
}

impl Act for Exploit {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let gone = g.may_sacrifice(io, ctx.you, &self.creature, 1, ctx)?;
        let host = g.known(ctx.source.obj).unwrap_or_else(|| Arc::clone(&ctx.source));
        for card in gone {
            if g.is_current(ctx.source.obj) {
                g.card_mut(ctx.source.obj.id).marks.exploited.push(card.obj.id);
            }
            g.used_event(Use::Exploit, &host, &card);
        }
        Ok(())
    }
}

/// Java: the `LoseLife` and `GainLife` that extort makes, with a cost paid on resolution.
#[derive(Debug)]
struct Extort;

pub(crate) fn extort() -> Arc<dyn Act> {
    Arc::new(Extort)
}

impl Act for Extort {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let mana = forge_cards::mana::ManaCost::parse("WB").map_err(|_| Stop::Broken("extort cost".to_owned()))?;
        let cost = crate::rules::Cost { mana, ..Default::default() };
        let you = ctx.you;
        let question = Question::PayTrigger("Extort: each opponent loses 1 life and you gain that much".to_owned());
        let own = ctx.clone();
        let bill = Bill { ctx: &own, payer: you, of: Of::Effect, steps: Some(&[]) };
        let answers = if g.can_pay(&cost, &bill) { vec![Choice::Yes, Choice::No] } else { vec![Choice::No] };
        let picked = g.ask(io, you, question, Some(ctx.source.obj.id), answers.clone(), 1, 1)?;
        if answers[picked[0]] == Choice::No || g.pay(io, &cost, &bill, None)?.is_none() {
            return Ok(());
        }
        let opponents = g.opponents(you);
        for p in &opponents {
            g.lose_life(io, *p, 1)?;
        }
        g.gain_life(io, you, opponents.len() as i32)?;
        Ok(())
    }
}

/// Java: the `Pump` of enlist.
#[derive(Debug)]
struct Enlisted;

pub(crate) fn enlisted() -> Arc<dyn Act> {
    Arc::new(Enlisted)
}

impl Act for Enlisted {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let helper = ctx.cause.as_ref().and_then(|c| c.card.clone());
        // Java: `PumpEffect` takes nothing less than zero from `AbilityUtils.calculateAmount`
        let power = helper.map_or(0, |c| g.known(c.obj).unwrap_or(c).now.power).max(0);
        g.alter(vec![ctx.source.obj], vec![What::Size(power, 0)], vec![Until::EndOfTurn]);
        Ok(())
    }
}

/// Makes a token and attaches the source to it.
#[derive(Debug)]
struct Equipped {
    token: Arc<CardRules>,
}

pub(crate) fn equipped(l: Lower<'_>, token: &str) -> Lowered<Arc<dyn Act>> {
    Ok(Arc::new(Equipped { token: (l.tokens)(token)? }))
}

impl Act for Equipped {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let id = g.create(Arc::clone(&self.token), ctx.you, Zone::Nowhere, true);
        g.move_cards_with(io, &[id], Zone::Battlefield, &Arrival::default())?;
        if g.on_battlefield(ctx.source.obj) && g.can_attach(ctx.source.obj.id, id, false) {
            g.set_host(ctx.source.obj.id, id);
        }
        Ok(())
    }
}

/// Java: `CountersMoveEffect` for the keyword graft.
#[derive(Debug)]
struct Graft;

pub(crate) fn graft() -> Arc<dyn Act> {
    Arc::new(Graft)
}

impl Act for Graft {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let Some(to) = ctx.cause.as_ref().and_then(|c| c.moved) else { return Ok(()) };
        let from = ctx.source.obj;
        let has = g.on_battlefield(from) && g.count_on(Target::Card(from), &CounterKind::P1P1) > 0;
        if has && g.on_battlefield(to) {
            g.remove_counters(from.id, &CounterKind::P1P1, 1, Some(ctx.you));
            g.add_counters(io, g.card(to.id).controller, to.id, &CounterKind::P1P1, 1)?;
        }
        Ok(())
    }
}

/// Java: the `Pump` that melee makes, for each opponent attacked.
#[derive(Debug)]
struct Melee;

pub(crate) fn melee() -> Arc<dyn Act> {
    Arc::new(Melee)
}

impl Act for Melee {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        // how many players were attacked is part of the event
        let n = ctx.cause.as_ref().map_or(0, |c| c.amount);
        g.alter(vec![ctx.source.obj], vec![What::Size(n, n)], vec![Until::EndOfTurn]);
        Ok(())
    }
}

/// Java: the `DelayedTrigger` of the Ring's third ability: whatever blocked is sacrificed later.
#[derive(Debug)]
struct Doom;

pub(crate) fn doom() -> Arc<dyn Act> {
    Arc::new(Doom)
}

impl Act for Doom {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let trigger = Trigger::new(
            Event::Phase {
                phases: vec![Phase::EndCombat],
                player: Filter(Vec::new()),
                second_main: false,
                first_ever: false,
            },
            simple(Op::Act(Arc::new(Doomed))),
            "At end of combat, the controller of the creature that blocked CARDNAME sacrifices that creature."
                .replace("CARDNAME", &ctx.source.rules.name),
        );
        g.at_end_of_combat.push(PendingTrigger {
            trigger: Arc::new(trigger),
            ctx: ctx.clone(),
            ability: None,
            ask_first: false,
        });
        Ok(())
    }
}

#[derive(Debug)]
struct Doomed;

impl Act for Doomed {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let blocker = ctx.cause.as_ref().and_then(|c| c.card.as_ref()).map(|c| c.obj);
        if let Some(o) = blocker.filter(|o| g.on_battlefield(*o)) {
            g.sacrifice(io, &[o.id])?;
        }
        Ok(())
    }
}

/// Java: `ChangeSpeedEffect`.
#[derive(Debug)]
struct ChangeSpeed {
    who: Defined,
    by: i32,
}

/// What having speed does.
pub(crate) fn faster() -> Arc<dyn Act> {
    Arc::new(ChangeSpeed { who: Defined::You, by: 1 })
}

impl Act for ChangeSpeed {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            g.change_speed(p, self.by);
        }
        Ok(())
    }
}

/// Java: `InternalRadiationEffect`.
#[derive(Debug)]
struct Irradiate;

pub(crate) fn irradiate() -> Arc<dyn Act> {
    Arc::new(Irradiate)
}

impl Act for Irradiate {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let p = ctx.you;
        let n = usize::try_from(g.count_on(Target::Player(p), &rad())).unwrap_or(0);
        let milled = g.mill(io, p, n)?;
        let spells = milled.iter().filter(|c| !c.rules.is(CoreType::Land)).count() as i32;
        if g.is_odd(Quirk::LivesOnRadiation, None, Some(p)) {
            g.gain_life(io, p, spells)?;
        } else {
            g.lose_life(io, p, spells)?;
        }
        g.remove_player_counters(p, &rad(), spells);
        Ok(())
    }
}

impl Game {
    /// Puts cards from the top of a library into the graveyard. Returns them as they are there.
    fn mill(&mut self, io: Io<'_, '_>, p: PlayerId, n: usize) -> Result<Vec<Arc<crate::state::Snap>>, Stop> {
        let top: Vec<_> = self.player(p).library.iter().take(n).copied().collect();
        let top = self.in_graveyard_order(io, &top);
        let how = Arrival { how: Some(Moved::Milled), ..Arrival::default() };
        let moved = self.move_cards_with(io, &top, Zone::Graveyard, &how)?;
        let ids: Vec<_> = moved.iter().map(|o| o.id).collect();
        self.said_mill(p, &ids);
        let milled: Vec<_> = moved.iter().map(|o| self.snap(o.id)).collect();
        self.milled_event(p, milled.clone());
        Ok(milled)
    }
}

/// Java: `ClassLevelUpEffect`. It does nothing if the Class already is at that level or beyond.
#[derive(Debug)]
struct LevelUp {
    to: i32,
    gain: Arc<AbilityChange>,
}

pub(crate) fn level_up(to: i32, gain: Gained) -> Arc<dyn Act> {
    Arc::new(LevelUp { to, gain: Arc::new(AbilityChange { gain, ..AbilityChange::default() }) })
}

impl Act for LevelUp {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let o = ctx.source.obj;
        if g.on_battlefield(o) && g.card(o.id).marks.levels_gained == self.to - 2 {
            g.card_mut(o.id).marks.levels_gained += 1;
            // the abilities of a level are those of the card from then on
            g.alter(vec![o], vec![What::Abilities(Arc::clone(&self.gain))], Vec::new());
            g.refresh();
            let card = g.snap(o.id);
            g.deed_event(Deed::GainLevel(self.to), card.controller, vec![Arc::clone(&card)], 0);
        }
        Ok(())
    }
}

/// Java: `BondEffect`.
#[derive(Debug)]
struct Bond {
    /// Whether the source itself entered, and not another creature to pair it with.
    entered: bool,
}

pub(crate) fn bond(entered: bool) -> Arc<dyn Act> {
    Arc::new(Bond { entered })
}

impl Act for Bond {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let Some(new) = ctx.cause.as_ref().and_then(|c| c.moved) else { return Ok(()) };
        let you = ctx.you;
        let free = |g: &Game, id: CardId| {
            let c = g.card(id);
            c.rules.is(CoreType::Creature) && c.controller == you && g.pair_of(id).is_none()
        };
        if !g.on_battlefield(new) || !free(g, new.id) {
            return Ok(());
        }
        let source = ctx.source.obj;
        let partners: Vec<_> = if self.entered {
            g.battlefield.iter().copied().filter(|id| *id != source.id && free(g, *id)).collect()
        } else {
            [source.id].into_iter().filter(|id| g.on_battlefield(source) && free(g, *id)).collect()
        };
        let choices = partners.into_iter().map(Choice::Card).collect();
        let question = Question::Find(format!("a creature to pair with {}", g.name(new.id)));
        if let Some(partner) = g.ask_cards(io, you, question, Some(source.id), choices, 0, 1)?.first() {
            let other = g.obj(*partner);
            g.card_mut(new.id).marks.paired = Some(other);
            g.card_mut(*partner).marks.paired = Some(new);
        }
        Ok(())
    }
}

/// Java: `BecomeMonarchEffect`, `RingTemptsYouEffect`, `LearnEffect`, `DayTimeEffect`.
#[derive(Debug)]
enum Become {
    Monarch(Defined),
    /// Night, day, or the other one.
    Time(Option<bool>),
    Tempted,
    Learned(Defined),
}

pub(super) fn lower(_: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api == ApiType::ChangeSpeed {
        let by = match r.get("Mode") {
            None | Some("Increase") => 1,
            Some("Decrease") => -1,
            Some(m) => return Err(r.bad("Mode", m)),
        };
        return Ok(Some(Op::Act(Arc::new(ChangeSpeed { who: aim.targets_first("You")?, by }))));
    }
    Ok(Some(Op::Act(Arc::new(match api {
        ApiType::BecomeMonarch => Become::Monarch(aim.targets_first("You")?),
        ApiType::RingTemptsYou => Become::Tempted,
        ApiType::DayTime => Become::Time(match r.need("Value")? {
            "Day" => Some(false),
            "Night" => Some(true),
            "Switch" => None,
            v => return Err(r.bad("Value", v)),
        }),
        ApiType::Learn => Become::Learned(aim.targets_first("You")?),
        _ => return Ok(None),
    }))))
}

impl Act for Become {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        match self {
            Self::Monarch(who) => {
                for p in g.defined_players(who, ctx, steps) {
                    g.become_monarch(p);
                }
            }
            Self::Time(night) => g.set_night(night.unwrap_or(g.night != Some(true))),
            Self::Learned(who) => {
                for p in g.defined_players(who, ctx, steps) {
                    if g.does(io, Target::Player(p), Doing::Learn, 1)?.is_none() {
                        continue;
                    }
                    let hand = g.player(p).hand.iter();
                    let lesson = |id: &&CardId| !g.is_controlled(p) && g.card(**id).rules.types.has_subtype("Lesson");
                    let all = g.player(p).sideboard.iter().filter(lesson).chain(hand);
                    let all = all.copied().map(Choice::Card).collect();
                    let card = g.ask_cards(io, p, Question::Discard, Some(ctx.source.obj.id), all, 0, 1)?;
                    if card.iter().any(|id| g.card(*id).zone == Zone::Sideboard) {
                        g.move_cards(io, &card, Zone::Hand)?;
                        continue;
                    }
                    if !g.discard_by(io, &card, Some(ctx.you))?.is_empty() {
                        g.draw(io, p, 1)?;
                    }
                }
            }
            Self::Tempted => {
                let you = ctx.you;
                g.raise_ring(you);
                let own: Vec<_> = g.battlefield.iter().copied().filter(|id| g.card(*id).controller == you).collect();
                let creatures: Vec<_> =
                    own.iter().copied().filter(|id| g.card(*id).rules.is(CoreType::Creature)).collect();
                let choices: Vec<_> = creatures.into_iter().map(Choice::Card).collect();
                let question = Question::Find("a Ring-bearer".to_owned());
                let n = choices.len().min(1);
                let bearer = g.ask_cards(io, you, question, Some(ctx.source.obj.id), choices, n, n)?;
                // the last one stops being it even while it is phased out
                let away = g.cards_in(Zone::PhasedOut).into_iter().filter(|id| g.card(*id).controller == you);
                for id in own.into_iter().chain(away.collect::<Vec<_>>()) {
                    g.card_mut(id).marks.ring_bearer = bearer.contains(&id);
                }
                g.refresh();
                let bearer: Vec<_> = bearer.into_iter().map(|id| g.snap(id)).collect();
                let name = bearer.first().map_or("nobody", |b| b.rules.name.as_str());
                g.note(Kind::Other, |s| s.t("The Ring tempts ").player(you).text(format!(" and chooses {name}")));
                g.deed_event(Deed::Tempt, you, bearer.clone(), 0);
            }
        }
        Ok(())
    }
}

impl Game {
    /// Asks whether to sacrifice, then what. Returns what was sacrificed, as it was.
    fn may_sacrifice(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        filter: &Filter,
        most: usize,
        ctx: &Ctx,
    ) -> Result<Vec<Arc<crate::state::Snap>>, Stop> {
        let source = Some(ctx.source.obj.id);
        let mut own = self.find(Zone::Battlefield, filter, ctx);
        own.retain(|id| self.card(*id).controller == p);
        let question = Question::May("Sacrifice".to_owned());
        // with nothing to sacrifice there is only one answer
        let answers = if own.is_empty() { vec![Choice::No] } else { vec![Choice::Yes, Choice::No] };
        let picked = self.ask(io, p, question, source, answers.clone(), 1, 1)?;
        if answers[picked[0]] == Choice::No {
            return Ok(Vec::new());
        }
        let most = most.min(own.len());
        let choices = own.into_iter().map(Choice::Card).collect();
        let chosen = self.ask_cards(io, p, Question::Sacrifice, source, choices, 0, most)?;
        let chosen = self.in_graveyard_order(io, &chosen);
        let before = chosen.iter().map(|id| self.snap(*id)).collect();
        self.sacrifice(io, &chosen)?;
        Ok(before)
    }

    /// Settles what is chosen while these cards enter, before they do. Java does this in their
    /// replacement effects, when they are still where they came from.
    pub(crate) fn choose_entry(&mut self, io: Io<'_, '_>, ids: &[CardId], how: &mut Arrival) -> Result<(), Stop> {
        let crowd = self.crowd_starts();
        let chosen = self.choose_entries(io, ids, how);
        self.crowd_ends(crowd);
        chosen
    }

    fn choose_entries(&mut self, io: Io<'_, '_>, ids: &[CardId], how: &mut Arrival) -> Result<(), Stop> {
        for &id in ids {
            let face = self.face_entering(id, how);
            if self.cant_enter(id, face, how) {
                continue;
            }
            let card = self.card(id);
            let rules = Arc::clone(card.whole.face(face).unwrap_or(&card.printed));
            // what was chosen while it was cast stays with it
            let gift = self.card(id).marks.gift.filter(|_| self.card(id).zone == Zone::Stack);
            let mut marks = Marks { gift, ..Marks::default() };
            marks.enchants = how.enchants.iter().find(|(c, _)| *c == id).map(|(_, p)| *p);
            let old = self.snap(id);
            let you = how.controller.unwrap_or(if old.zone == Zone::Stack { old.controller } else { old.owner });
            // what a spell was given while it was on the stack, such as devour from Jund, is still there as it enters
            let given: Vec<_> = if old.zone == Zone::Stack {
                let more = self.card(id).rules.enters.iter();
                more.filter(|e| !rules.enters.contains(e)).cloned().collect()
            } else {
                Vec::new()
            };
            let rules = if given.is_empty() {
                rules
            } else {
                Arc::new(CardRules { enters: [&rules.enters[..], &given[..]].concat(), ..CardRules::clone(&rules) })
            };
            // something that is there can take these abilities away before they do anything
            let rules = if rules.enters.is_empty() { rules } else { self.rules_as_it_arrives(id, you, &rules, None) };
            self.choose_entry_of(io, ids, id, &rules, marks, you, how)?;
        }
        Ok(())
    }

    /// The same for one card, with the abilities that it will have.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn choose_entry_of(
        &mut self,
        io: Io<'_, '_>,
        ids: &[CardId],
        id: CardId,
        rules: &CardRules,
        mut marks: Marks,
        you: PlayerId,
        how: &mut Arrival,
    ) -> Result<(), Stop> {
        let ctx = Ctx { you, ..self.ctx_of(self.snap(id)) };
        let mut counters = |kind, n: i32| how.own_counters.push((id, kind, n));
        for e in &rules.enters {
            match e {
                Enters::Prepared => {}
                Enters::Day => {
                    if self.night.is_none() {
                        self.set_night(false);
                    }
                }
                Enters::Protector(opponent) => {
                    marks.protector = self.choose_protector(io, you, id, *opponent)?;
                }
                Enters::Tribute(n) => {
                    // Java asks nobody if it could not have them where it is going
                    let there = Snap { zone: Zone::Battlefield, ..Snap::clone(&self.snap(id)) };
                    if self.cant_put_counter(&there, &CounterKind::P1P1) {
                        continue;
                    }
                    let choices = self.opponents(you).into_iter().map(Choice::Player).collect::<Vec<_>>();
                    let picked = self.ask(io, you, Question::Who, Some(id), choices.clone(), 1, 1)?;
                    let Some(Choice::Player(p)) = picked.first().map(|i| &choices[*i]) else { continue };
                    if self.ask_yes(
                        io,
                        *p,
                        Question::May("Tribute: let it enter with more +1/+1 counters".to_owned()),
                        Some(id),
                    )? {
                        counters(CounterKind::P1P1, *n);
                        marks.tributed = true;
                    }
                }
                Enters::Amplify(n) => {
                    let own = self.snap(id);
                    // what enters together with it can no longer be shown
                    let shares =
                        |c: &CardId| !ids.contains(c) && crate::chars::same_creature_type(&own, &self.snap(*c));
                    let hand: Vec<_> = self.player(you).hand.iter().copied().filter(shares).collect();
                    let most = hand.len();
                    let choices = hand.into_iter().map(Choice::Card).collect();
                    let shown = self.ask_cards(io, you, Question::Reveal, Some(id), choices, 0, most)?;
                    self.reveal_cards(&shown);
                    for c in &shown {
                        self.note(Kind::Other, |s| s.player(you).verb("reveals").t(" ").real(*c));
                    }
                    counters(CounterKind::P1P1, shown.len() as i32 * n);
                }
                Enters::Compleated => counters(CounterKind::Loyalty, -self.card(id).compleated),
                Enters::ReadAhead => {
                    let chapters = (1..=rules.chapters).collect();
                    let n = self.choose_number(io, you, id, chapters)?;
                    counters(CounterKind::Lore, n);
                }
                Enters::Devour(filter, n) => {
                    let gone = self.may_sacrifice(io, you, filter, usize::MAX, &ctx)?;
                    marks.devoured.extend(gone.iter().map(|s| s.obj));
                    // Java counts whom a token was made for as well
                    let known = self.card(id).remembered.len();
                    let size = (gone.len() + known) as i32;
                    counters(CounterKind::P1P1, size * n.unwrap_or(size));
                }
            }
        }
        if marks != Marks::default() {
            how.marks.push((id, marks));
        }
        Ok(())
    }
}

/// Java: `UnattachEffect`.
#[derive(Debug)]
pub(crate) struct Unattach(pub Defined);

impl Act for Unattach {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for o in g.defined_cards(&self.0, ctx, steps) {
            if g.on_battlefield(o) {
                g.unattach(o.id);
            }
        }
        Ok(())
    }
}
