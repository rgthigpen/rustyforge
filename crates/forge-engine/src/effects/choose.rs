//! Choosing things that the same card refers to later.

use std::sync::Arc;

use forge_cards::ApiType;
use forge_cards::mana::Colors;

use super::{Act, Io};
use crate::chars::creature_types;
use crate::decide::{Choice, Question, Wanted};
use crate::lower::{Aim, Lower, Lowered, Reader, zone};
use crate::rules::{Amount, Defined, Effect, Filter, Op, Zone};
use crate::state::{CardId, Ctx, Game, Obj, PlayerId, Step, Target};
use crate::turn::Stop;

/// Java: `ChooseCardEffect`.
#[derive(Debug)]
struct ChooseCard {
    who: Defined,
    from: Vec<Zone>,
    filter: Option<Filter>,
    defined: Option<Defined>,
    /// Only what the chooser controls, or someone else does.
    controlled_by: Option<Option<Defined>>,
    /// Only what the player next to the chooser controls, to the left if this is true.
    across: Option<bool>,
    /// Who chooses first, if not the active player.
    first: Option<Defined>,
    apart: Option<Apart>,
    /// `None` is a random number of them.
    amount: Option<Amount>,
    at_random: bool,
    min: Option<Amount>,
    each: Vec<String>,
    /// As many of their own as of others.
    own_and_others: bool,
    mandatory: bool,
    forget_others: bool,
    remember: bool,
    imprint: bool,
    forget: bool,
}

/// Cards that are chosen one after the other, where each says which others can follow.
#[derive(Debug)]
enum Apart {
    /// No two with the same power, or mana value.
    Power,
    ManaValue,
    /// One for each power that there is.
    EachPower,
    /// Creatures of the chooser with no more power than this together.
    Total(Amount),
}

/// Java: `ChoosePlayerEffect`.
#[derive(Debug)]
struct ChoosePlayer {
    who: Defined,
    choices: Defined,
    at_random: bool,
    optional: bool,
    forget_others: bool,
    remember: bool,
    then: Option<Arc<Effect>>,
    otherwise: Option<Arc<Effect>>,
}

/// Java: `ChooseSourceEffect`. Something that could deal damage.
#[derive(Debug)]
struct ChooseSource {
    who: Defined,
    filter: Option<Filter>,
    remember: bool,
}

/// Java: `ChooseTypeEffect`.
#[derive(Debug)]
struct ChooseType {
    who: Defined,
    types: Vec<String>,
    /// Only types that these have, or that most of these cards of a player have.
    among: Option<Among>,
    /// It is noted, and has to be a new one.
    note: bool,
}

#[derive(Debug)]
enum Among {
    These(Defined),
    MostOf(Defined, Zone),
}

/// Java: `ChooseColorEffect`.
#[derive(Debug)]
struct ChooseColor {
    who: Defined,
    colors: Vec<&'static str>,
    min: usize,
    max: usize,
    at_random: bool,
}

/// Java: `ChooseNumberEffect`.
#[derive(Debug)]
struct ChooseNumber {
    who: Defined,
    min: Amount,
    max: Amount,
    at_random: bool,
    secretly: Option<Secretly>,
}

/// What happens once everyone has chosen a number: for each player, with the player remembered.
#[derive(Debug)]
struct Secretly {
    each: Option<Arc<Effect>>,
    lowest: Option<Arc<Effect>>,
    others: Option<Arc<Effect>>,
    highest: Option<Arc<Effect>>,
}

/// Java: `ChooseEvenOddEffect`.
#[derive(Debug)]
struct Parity {
    who: Defined,
}

/// Java: `ChooseCardNameEffect`.
#[derive(Debug)]
struct Name {
    who: Defined,
    valid: Option<Filter>,
    /// One of these instead.
    list: Option<Vec<String>>,
    /// None that was chosen before.
    new: bool,
}

/// Java: `CleanUpEffect`.
#[derive(Debug)]
struct Cleanup {
    memory: bool,
    these: Option<Defined>,
    cards: bool,
    imprinted: bool,
    player: bool,
    types: bool,
    colors: bool,
    names: bool,
}

const COLORS: [&str; 5] = ["white", "blue", "black", "red", "green"];

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let nested = |key: &str| r.get(key).map(|name| l.nested(name)).transpose();
    let op: Arc<dyn Act> = match api {
        ApiType::ChooseCard => {
            let who = match r.get("Defined") {
                Some(d) => {
                    aim.mark();
                    l.defined_with(d, aim.targets)?
                }
                None => aim.who("You")?,
            };
            let from = r.get("ChoiceZone").unwrap_or("Battlefield").split(',').map(zone).collect::<Lowered<_>>()?;
            let each = match r.get("ChooseEach") {
                // in the order of the hash set that Java keeps them in
                Some("Party") => ["Warrior", "Rogue", "Wizard", "Cleric"].map(str::to_owned).to_vec(),
                Some(list) => list.split(" & ").map(str::to_owned).collect(),
                None if r.flag("EachBasicType")? => {
                    // the order Java's hash set has them in
                    ["Mountain", "Swamp", "Forest", "Plains", "Island"].map(str::to_owned).to_vec()
                }
                None => Vec::new(),
            };
            let basics = r.get("EachBasicType").is_some();
            // only decides when others get to see it
            for key in ["Secretly", "Reveal", "RevealTitle"] {
                r.get(key);
            }
            Arc::new(ChooseCard {
                who,
                from,
                filter: r.get("Choices").map(|f| l.filter(f)).transpose()?,
                defined: r.get("DefinedCards").map(|d| l.defined_with(d, aim.targets)).transpose()?,
                controlled_by: match r.get("ControlledByPlayer") {
                    None => None,
                    Some("Chooser") => Some(None),
                    Some("Left" | "Right") => None,
                    Some(d) => Some(Some(l.defined_with(d, aim.targets)?)),
                },
                across: r.get("ControlledByPlayer").filter(|d| matches!(*d, "Left" | "Right")).map(|d| d == "Left"),
                first: r.get("StartingWith").map(|d| l.defined(d)).transpose()?,
                apart: if let Some(n) = r.get("WithTotalPower") {
                    Some(Apart::Total(l.amount(n)?))
                } else if r.get("WithDifferentPowers").is_some() {
                    Some(Apart::Power)
                } else if r.get("WithDifferentManaValues").is_some() || r.get("WithDifferentCMC").is_some() {
                    Some(Apart::ManaValue)
                } else {
                    r.get("EachDifferentPower").map(|_| Apart::EachPower)
                },
                amount: match r.get("Amount").unwrap_or("1") {
                    "Random" => None,
                    n => Some(l.amount(n)?),
                },
                at_random: r.get("AtRandom").is_some(),
                min: r.get("MinAmount").map(|n| l.amount(n)).transpose()?,
                each,
                own_and_others: r.get("ControlAndNot").is_some(),
                mandatory: {
                    // Java only looks for `Mandatory$` here
                    r.get("Optional");
                    r.get("Mandatory").is_some() || basics
                },
                forget_others: r.get("ForgetOtherRemembered").is_some(),
                remember: r.get("RememberChosen").is_some(),
                imprint: r.get("ImprintChosen").is_some(),
                forget: r.get("ForgetChosen").is_some(),
            })
        }
        ApiType::ChooseEvenOdd => {
            r.get("Notify");
            Arc::new(Parity { who: aim.who("You")? })
        }
        ApiType::NameCard => {
            r.get("ValidDescription");
            r.get("SelectPrompt");
            let list = r.get("ChooseFromList").map(|t| t.split(',').map(|n| n.replace(';', ",")).collect());
            Arc::new(Name {
                who: aim.who("You")?,
                valid: r.get("ValidCards").map(|f| l.filter(f)).transpose()?,
                new: list.is_some() && r.get("ExcludeChosen").is_some(),
                list,
            })
        }
        ApiType::Cleanup => {
            let on = |key: &str| r.get(key).is_some();
            Arc::new(Cleanup {
                memory: on("ClearRemembered"),
                these: r.get("ForgetDefined").map(|d| l.defined(d)).transpose()?,
                cards: on("ClearChosenCard"),
                imprinted: on("ClearImprinted"),
                player: on("ClearChosenPlayer"),
                types: on("ClearChosenType"),
                colors: on("ClearChosenColor"),
                names: on("ClearNamedCard"),
            })
        }
        ApiType::ChoosePlayer => Arc::new(ChoosePlayer {
            who: {
                // only whether the others are told
                r.get("DontNotify");
                aim.targets_first("You")?
            },
            choices: l.defined_with(r.get("Choices").unwrap_or("Player"), aim.targets)?,
            at_random: r.get("Random").is_some(),
            optional: r.get("Optional").is_some(),
            forget_others: r.get("ForgetOtherRemembered").is_some(),
            remember: r.get("RememberChosen").is_some(),
            then: nested("ChooseSubAbility")?,
            otherwise: nested("CantChooseSubAbility")?,
        }),
        ApiType::ChooseSource => Arc::new(ChooseSource {
            who: aim.who("You")?,
            filter: r.get("Choices").map(|f| l.filter(f)).transpose()?,
            remember: r.flag("RememberChosen")?,
        }),
        ApiType::ChooseType => {
            let mut types: Vec<String> = match (r.get("ValidTypes"), r.need("Type")?) {
                (Some(list), _) => list.split(',').map(str::to_owned).collect(),
                (None, kind) => l.types_to_choose(kind).ok_or_else(|| r.bad("Type", kind))?,
            };
            if let Some(list) = r.get("InvalidTypes") {
                types.retain(|t| !list.split(',').any(|i| i == t));
            }
            let among = match (r.get("TypesFromDefined"), r.get("MostPrevalentInDefinedZone")) {
                (None, None) => None,
                (Some(d), _) => Some(Among::These(l.defined_with(d, aim.targets)?)),
                (None, Some(text)) => {
                    let (who, from) = text.split_once('_').unwrap_or((text, "Battlefield"));
                    let who = if who == "RememberedPlayer" { "Remembered" } else { who };
                    Some(Among::MostOf(l.defined(who)?, crate::lower::zone(from)?))
                }
            };
            if among.is_some() && r.peek("Type") != Some("Creature") {
                return Err("param ChooseType TypesFromDefined".to_owned());
            }
            Arc::new(ChooseType { who: aim.who("You")?, types, among, note: r.flag("Note")? })
        }
        ApiType::ChooseColor => {
            let listed: Option<Vec<&str>> = r.get("Choices").map(|c| c.split(',').collect());
            let excluded: Vec<&str> = r.get("Exclude").map(|c| c.split(',').collect()).unwrap_or_default();
            let open = |c: &&str| listed.as_ref().is_none_or(|l| l.contains(c)) && !excluded.contains(c);
            let colors: Vec<_> = COLORS.into_iter().filter(open).collect();
            let two = r.get("TwoColors").is_some();
            let max = if two {
                2
            } else if r.get("OrColors").is_some() {
                colors.len()
            } else {
                1
            };
            let min = if r.get("UpTo").is_some() {
                0
            } else if two {
                2
            } else {
                1
            };
            Arc::new(ChooseColor { who: aim.who("You")?, colors, min, max, at_random: r.get("Random").is_some() })
        }
        ApiType::ChooseNumber => {
            r.get("ListTitle");
            // Forge asks in another way then, and its AI looks at the mana it has
            r.get("ChooseAnyNumber");
            let secretly = r.flag("Secretly")?.then(|| -> Lowered<Secretly> {
                Ok(Secretly {
                    each: nested("ChooseNumberSubAbility")?,
                    lowest: nested("Lowest")?,
                    others: nested("NotLowest")?,
                    highest: nested("Highest")?,
                })
            });
            Arc::new(ChooseNumber {
                secretly: secretly.transpose()?,
                who: aim.who("You")?,
                min: l.amount(r.get("Min").unwrap_or("0"))?,
                max: l.amount(r.get("Max").unwrap_or("99"))?,
                at_random: r.get("Random").is_some(),
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Game {
    /// Asks for cards and players to do something with.
    pub(crate) fn choose_objects(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        source: CardId,
        from: &[Target],
        (min, max): (usize, usize),
    ) -> Result<Vec<Target>, Stop> {
        let choices = from.iter().map(|t| match t {
            Target::Card(o) => Choice::Card(o.id),
            Target::Player(p) => Choice::Player(*p),
            Target::Ability(a) => self.ability_choice(*a),
        });
        let max = max.min(from.len());
        let question = Question::Choose(Wanted::Objects);
        let picked = self.ask(io, p, question, Some(source), choices.collect(), min.min(max), max)?;
        Ok(picked.into_iter().map(|i| from[i]).collect())
    }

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
        // Java still has what is resolving on the stack
        add(ctx.source.obj.id);
        cards(&ctx.targets).into_iter().for_each(&mut add);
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

    pub(crate) fn choose_number(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        source: CardId,
        numbers: Vec<i32>,
    ) -> Result<i32, Stop> {
        let choices = numbers.iter().copied().map(Choice::Number).collect();
        let picked = self.ask(io, p, Question::Choose(Wanted::Number), Some(source), choices, 1, 1)?;
        Ok(picked.first().map_or(0, |i| numbers[*i]))
    }
}

fn cards(ts: &[Target]) -> Vec<Obj> {
    ts.iter().filter_map(|t| if let Target::Card(o) = t { Some(*o) } else { None }).collect()
}

impl Act for ChooseSource {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            let sources = g.damage_sources(self.filter.as_ref(), ctx);
            let choices = sources.into_iter().map(Choice::Card).collect();
            let picked = g.ask_cards(io, p, Question::Source, Some(ctx.source.obj.id), choices, 1, 1)?;
            let Some(card) = picked.first().map(|id| g.obj(*id)) else { continue };
            if self.remember {
                g.remember(ctx, [Target::Card(card)]);
            }
            g.chosen_mut(ctx).cards = vec![card];
        }
        Ok(())
    }
}

impl Act for ChooseCard {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj.id;
        let first = self.first.as_ref().and_then(|d| g.defined_players(d, ctx, steps).first().copied());
        let choosers = g.in_turn_order(g.defined_players(&self.who, ctx, steps), first);
        let all: Vec<Target> = match &self.defined {
            Some(d) => g.defined(d, ctx, steps).into_iter().filter(|t| matches!(t, Target::Card(_))).collect(),
            None => {
                let found = self.from.iter().flat_map(|z| g.cards_in(*z));
                let fits = |id: &CardId| self.filter.as_ref().is_none_or(|f| g.matches(f, &g.snap(*id), ctx));
                found.filter(fits).map(|id| Target::Card(g.obj(id))).collect()
            }
        };
        let most = match &self.amount {
            Some(n) => g.amount(n, ctx, steps),
            None => g.roll("ChooseCardEffect", all.len() + 1) as i32,
        };
        let least = self.min.as_ref().map_or(most, |n| g.amount(n, ctx, steps));
        let mut chosen: Vec<Target> = Vec::new();
        for p in if most > 0 { choosers } else { Vec::new() } {
            let mut open = all.clone();
            if let Some(by) = &self.controlled_by {
                let by = by.as_ref().map_or_else(|| vec![p], |d| g.defined_players(d, ctx, steps));
                open.retain(|t| matches!(t, Target::Card(o) if by.contains(&g.card(o.id).controller)));
            }
            if let Some(left) = self.across {
                let next = g.next_to(p, left);
                open.retain(|t| matches!(t, Target::Card(o) if g.card(o.id).controller == next));
            }
            if let Some(apart) = &self.apart {
                chosen.extend(self.one_by_one(g, io, p, ctx, (apart, open), (least, most))?);
                continue;
            }
            if !self.each.is_empty() {
                for name in &self.each {
                    let mut of = open.clone();
                    of.retain(|t| matches!(t, Target::Card(o) if g.snap(o.id).types().has(name)));
                    if !of.is_empty() {
                        let min = usize::from(self.mandatory);
                        chosen.extend(g.choose_objects(io, p, source, &of, (min, 1))?);
                    }
                }
                continue;
            }
            let (min, max) = (least.max(0) as usize, most as usize);
            if self.own_and_others {
                let (own, others): (Vec<Target>, Vec<Target>) =
                    open.into_iter().partition(|t| matches!(t, Target::Card(o) if g.card(o.id).controller == p));
                for open in [own, others] {
                    let min = if self.mandatory { min.min(open.len()) } else { 0 };
                    chosen.extend(g.choose_objects(io, p, source, &open, (min, max))?);
                }
                continue;
            }
            if self.at_random && !open.is_empty() {
                chosen.extend(g.random_some("ChooseCardEffect", &open, max));
                continue;
            }
            let min = if self.mandatory { min.min(open.len()) } else { 0 };
            chosen.extend(g.choose_objects(io, p, source, &open, (min, max))?);
        }
        g.chosen_mut(ctx).cards = cards(&chosen);
        if most <= 0 {
            return Ok(());
        }
        if self.forget_others {
            g.forget_all(ctx);
        }
        if self.remember {
            g.remember(ctx, chosen.iter().copied());
        }
        if self.imprint {
            let cards = chosen.iter().filter_map(|t| if let Target::Card(o) = t { Some(*o) } else { None });
            g.imprint(ctx, cards.collect::<Vec<_>>());
        }
        if self.forget {
            chosen.iter().for_each(|t| g.forget(ctx, *t));
        }
        Ok(())
    }
}

impl ChooseCard {
    fn one_by_one(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        p: PlayerId,
        ctx: &Ctx,
        (apart, mut open): (&Apart, Vec<Target>),
        (least, most): (i32, i32),
    ) -> Result<Vec<Target>, Stop> {
        let source = ctx.source.obj.id;
        let mut chosen: Vec<Target> = Vec::new();
        let power = |g: &Game, t: &Target| g.target_card(*t).map_or(0, |id| g.card(id).now.power);
        let value = |g: &Game, t: &Target| g.target_card(*t).map_or(0, |id| crate::chars::mana_value(&g.snap(id)));
        match apart {
            Apart::EachPower => {
                let mut powers: Vec<_> = open.iter().map(|t| power(g, t)).collect();
                powers.sort_unstable();
                powers.dedup();
                for n in powers {
                    let such: Vec<_> = open.iter().copied().filter(|t| power(g, t) == n).collect();
                    chosen.extend(g.choose_objects(io, p, source, &such, (1, 1))?);
                }
            }
            Apart::Power | Apart::ManaValue => {
                let of = |g: &Game, t: &Target| if matches!(apart, Apart::Power) { power(g, t) } else { value(g, t) };
                while !open.is_empty() && (chosen.len() as i32) < most {
                    let min = usize::from((chosen.len() as i32) < least);
                    let Some(one) = g.choose_objects(io, p, source, &open, (min, 1))?.first().copied() else { break };
                    chosen.push(one);
                    let n = of(g, &one);
                    open.retain(|t| of(g, t) != n);
                }
            }
            Apart::Total(n) => {
                let total = g.amount(n, ctx, &[]);
                let own = |g: &Game| -> Vec<Target> {
                    let own = g.battlefield.iter().filter(|id| {
                        g.card(**id).controller == p && g.card(**id).rules.is(forge_cards::CoreType::Creature)
                    });
                    own.map(|id| Target::Card(g.obj(*id))).collect()
                };
                loop {
                    // what has negative power can still make up for something
                    let left: Vec<_> = own(g).into_iter().filter(|t| !chosen.contains(t)).collect();
                    let negative: i32 = left.iter().map(|t| power(g, t)).filter(|n| *n < 0).sum();
                    let so_far: i32 = chosen.iter().map(|t| power(g, t)).sum();
                    let open: Vec<_> = left.into_iter().filter(|t| power(g, t) <= total - so_far - negative).collect();
                    if open.is_empty() {
                        break;
                    }
                    let min = usize::from(so_far > total);
                    match g.choose_objects(io, p, source, &open, (min, 1))?.first() {
                        Some(one) => chosen.push(*one),
                        // Java asks whether that was meant
                        None if g.ask_yes(io, p, Question::May("choose no more".to_owned()), Some(source))? => break,
                        None => {}
                    }
                }
            }
        }
        Ok(chosen)
    }
}

impl Act for Parity {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            let choices = vec![Choice::Text("odd".to_owned()), Choice::Text("even".to_owned())];
            let question = Question::Choose(Wanted::Either);
            let odd = g.ask(io, p, question, Some(ctx.source.obj.id), choices, 1, 1)? == [0];
            g.chosen_mut(ctx).odd = Some(odd);
        }
        Ok(())
    }
}

impl Act for Name {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // Only names of cards in this game make a difference, so any other is the same as none of them.
        // A player who should not know what the others brought has to be shown more than these.
        let mut names = Vec::new();
        for (i, c) in g.cards.iter().enumerate().filter(|(_, c)| !c.token) {
            let mut snap = crate::state::Snap::clone(&g.snap(CardId(i as u32)));
            snap.rules = Arc::clone(&c.printed);
            if self.valid.as_ref().is_none_or(|f| g.matches(f, &snap, ctx)) {
                names.push(c.printed.name.clone());
            }
        }
        names.sort_unstable();
        names.dedup();
        names.push(String::new());
        if let Some(list) = &self.list {
            names.clone_from(list);
            names.retain(|n| !self.new || !g.chosen(ctx).names.contains(n));
        }
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            let choices = names.iter().map(|n| match n.as_str() {
                "" => Choice::Text("another card".to_owned()),
                n => Choice::Text(n.to_owned()),
            });
            let question = Question::Choose(Wanted::Name);
            let picked = g.ask(io, p, question, Some(ctx.source.obj.id), choices.collect(), 1, 1)?;
            if let Some(i) = picked.first() {
                g.say(|g| format!("{} names {}", g.player(p).name, names[*i]));
                g.chosen_mut(ctx).names.push(names[*i].clone());
            }
        }
        Ok(())
    }
}

impl Act for Cleanup {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if self.memory {
            g.forget_all(ctx);
        }
        if let Some(d) = &self.these {
            g.defined(d, ctx, steps).into_iter().for_each(|t| g.forget(ctx, t));
        }
        if self.imprinted {
            // Java: `CleanUpEffect` clears the card that did this and what has become of it
            g.card_mut(ctx.source.obj.id).imprinted.clear();
            g.change_memory(ctx, |_, imprinted| imprinted.clear());
        }
        let chosen = g.chosen_mut(ctx);
        if self.cards {
            chosen.cards.clear();
        }
        if self.player {
            chosen.player = None;
        }
        if self.types {
            chosen.types = None;
        }
        if self.colors {
            chosen.colors = None;
        }
        if self.names {
            chosen.names.clear();
        }
        Ok(())
    }
}

impl Act for ChoosePlayer {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut choices = g.defined_players(&self.choices, ctx, steps);
        // Java: `Game.getPlayersInTurnOrder` does not begin with whose turn it is
        choices.sort_unstable_by_key(|p| g.place_of(*p));
        let choices: Vec<_> = choices.into_iter().map(Target::Player).collect();
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            let min = usize::from(!self.optional);
            let chosen = if self.at_random {
                g.random_one("ChoosePlayerEffect", &choices).into_iter().collect()
            } else {
                g.choose_objects(io, p, ctx.source.obj.id, &choices, (min, 1))?
            };
            let Some(Target::Player(chosen)) = chosen.first().copied() else {
                if let Some(effect) = &self.otherwise {
                    g.run_nested(io, effect, ctx, steps)?;
                }
                continue;
            };
            g.chosen_mut(ctx).player = Some(chosen);
            if self.forget_others {
                g.forget_all(ctx);
            }
            if self.remember {
                g.remember(ctx, [Target::Player(chosen)]);
            }
            if let Some(effect) = &self.then {
                g.run_nested(io, effect, ctx, steps)?;
            }
        }
        Ok(())
    }
}

impl Act for ChooseType {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            let mut types = match &self.among {
                None => self.types.clone(),
                Some(Among::These(d)) => {
                    let mut types: Vec<String> = Vec::new();
                    for t in g.as_they_were(d, ctx, steps).iter().flat_map(|c| creature_types(c)) {
                        if !types.iter().any(|have| have == t) {
                            types.push(t.to_owned());
                        }
                    }
                    types
                }
                Some(Among::MostOf(d, zone)) => {
                    let whose = g.defined_players(d, ctx, steps).first().copied();
                    let cards = whose.map(|p| g.cards_of_player(p, *zone)).unwrap_or_default();
                    let mut counts: Vec<(String, usize)> = Vec::new();
                    for id in cards {
                        for t in creature_types(&g.snap(id)) {
                            match counts.iter_mut().find(|(have, _)| have == t) {
                                Some((_, n)) => *n += 1,
                                None => counts.push((t.to_owned(), 1)),
                            }
                        }
                    }
                    let most = counts.iter().map(|(_, n)| *n).max();
                    counts.into_iter().filter(|(_, n)| Some(*n) == most).map(|(t, _)| t).collect()
                }
            };
            if self.note {
                let noted = g.chosen(ctx).noted.clone();
                types.retain(|t| !noted.contains(t));
            }
            if types.is_empty() {
                continue;
            }
            let choices = types.iter().cloned().map(Choice::Text).collect();
            let question = Question::Choose(Wanted::Type);
            let picked = g.ask(io, p, question, Some(ctx.source.obj.id), choices, 1, 1)?;
            let picked = picked.first().map(|i| types[*i].clone());
            if self.note {
                g.chosen_mut(ctx).noted.extend(picked);
            } else {
                g.chosen_mut(ctx).types = picked;
            }
        }
        Ok(())
    }
}

impl Act for ChooseColor {
    fn colors(&self) -> Option<u8> {
        Some(COLORS.iter().enumerate().filter(|(_, c)| self.colors.contains(c)).fold(0, |set, (k, _)| set | 1 << k))
    }

    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            if self.at_random {
                let mut open: Vec<usize> = (0..self.colors.len()).collect();
                let mut mask = 0;
                for _ in 0..self.min {
                    let Some(i) = g.random_one("ChooseColorEffect", &open) else { break };
                    open.retain(|o| *o != i);
                    mask |= COLORS.iter().position(|c| *c == self.colors[i]).map_or(0, |k| 1 << k);
                }
                if mask == 0 {
                    return Ok(());
                }
                g.chosen_mut(ctx).colors = Some(Colors(mask));
                continue;
            }
            let choices = self.colors.iter().map(|c| Choice::Text((*c).to_owned())).collect();
            // for mana it can be settled already
            let kind = ctx.choose.first().copied();
            let settled = kind.and_then(|k| self.colors.iter().position(|c| COLORS.get(k) == Some(c)));
            let question = Question::Choose(Wanted::Colors);
            let picked = match settled {
                Some(i) => vec![i],
                None => g.ask(io, p, question, Some(ctx.source.obj.id), choices, self.min, self.max)?,
            };
            let chosen = picked.iter().filter_map(|i| COLORS.iter().position(|c| *c == self.colors[*i]));
            let mask = chosen.fold(0, |mask, i| mask | 1 << i);
            if mask == 0 {
                return Ok(());
            }
            g.chosen_mut(ctx).colors = Some(Colors(mask));
        }
        Ok(())
    }
}

impl Act for ChooseNumber {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let (min, max) = (g.amount(&self.min, ctx, steps), g.amount(&self.max, ctx, steps));
        let mut chosen = Vec::new();
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            let n = if self.at_random {
                g.roll("ChooseNumberEffect", usize::try_from(max - min + 1).unwrap_or(1).max(1)) as i32 + min
            } else {
                g.choose_number(io, p, ctx.source.obj.id, (min..=max).collect())?
            };
            if self.secretly.is_none() {
                g.chosen_mut(ctx).number = Some(n);
            }
            chosen.push((p, n));
        }
        let Some(then) = &self.secretly else { return Ok(()) };
        // Java keeps them in a map by player
        chosen.sort_unstable_by_key(|(p, _)| p.0);
        let lowest = chosen.iter().map(|(_, n)| *n).min().unwrap_or(0);
        let highest = chosen.iter().map(|(_, n)| *n).max().unwrap_or(0);
        for (round, effect) in [&then.each, &then.lowest, &then.others, &then.highest].into_iter().enumerate() {
            let Some(effect) = effect else { continue };
            let about = |n: i32| match round {
                0 => true,
                1 => n == lowest,
                2 => n != lowest,
                _ => n == highest,
            };
            for (p, n) in chosen.iter().filter(|(_, n)| about(*n)) {
                g.remember(ctx, [Target::Player(*p)]);
                g.chosen_mut(ctx).number = Some(*n);
                g.run_nested(io, effect, ctx, steps)?;
                g.forget_all(ctx);
            }
        }
        Ok(())
    }
}
