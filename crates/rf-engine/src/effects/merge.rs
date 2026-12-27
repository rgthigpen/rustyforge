//! Permanents made of several cards: mutate and meld. Java: `MutateEffect`, `MeldEffect` and
//! `CardFactory.getMutatedCloneStates`.

use std::sync::Arc;

use rf_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::events::{Arrival, Joins};
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{CardRules, Face, Op, Trigger, Zone};
use crate::state::{CardId, Ctx, Game, Obj, Step, Target};
use crate::turn::Stop;

/// The spell becomes one creature with its target.
#[derive(Debug)]
pub(crate) struct Mutate;

#[derive(Debug)]
struct Meld {
    primary: String,
    secondary: String,
    kind: CoreType,
    tapped: bool,
    attacking: bool,
}

pub(super) fn lower(_: Lower<'_>, api: ApiType, r: &Reader<'_>, _: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::Meld {
        return Ok(None);
    }
    // what they become is the other side of the first one
    r.get("Name");
    let kind = r.get("SecondaryType").unwrap_or("Creature");
    Ok(Some(Op::Act(Arc::new(Meld {
        primary: r.need("Primary")?.to_owned(),
        secondary: r.need("Secondary")?.to_owned(),
        kind: CoreType::from_script(kind).ok_or_else(|| r.bad("SecondaryType", kind))?,
        tapped: r.flag("Tapped")?,
        attacking: r.flag("Attacking")?,
    }))))
}

impl Act for Meld {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, _: &[Step]) -> Result<(), Stop> {
        let (you, source) = (ctx.you, ctx.source.obj);
        let fits = |id: &CardId| {
            let c = g.card(*id);
            c.controller == you && c.owner == you && c.rules.name == self.secondary && c.rules.is(self.kind)
        };
        let choices: Vec<_> = g.battlefield.iter().copied().filter(fits).map(Choice::Card).collect();
        let question = Question::Find("a card to meld".to_owned());
        let picked = g.ask_cards(io, you, question, Some(source.id), choices, 1, 1)?;
        let Some(&other) = picked.first().filter(|_| g.on_battlefield(source)) else { return Ok(()) };
        g.move_cards(io, &[source.id, other], Zone::Exile)?;
        let ready = |id: CardId, name: &str| {
            let c = g.card(id);
            c.zone == Zone::Exile && !c.token && c.rules.name == name
        };
        if !(ready(source.id, &self.primary) && ready(other, &self.secondary)) {
            return Ok(());
        }
        g.note(Kind::Other, |s| s.card(source.id).t(" and ").card(other).t(" meld"));
        let owner = g.card(other).owner;
        g.zone_list(owner, Zone::Exile).into_iter().for_each(|l| l.retain(|c| *c != other));
        let c = g.card_mut(other);
        (c.zone, c.stay) = (Zone::Nowhere, c.stay + 1);
        let attacks = self.attacking.then(|| (source.id, Joins::chosen(ctx, None))).into_iter().collect();
        let how = Arrival {
            face: Some(Face::Meld),
            tapped: self.tapped,
            controller: Some(you),
            attacks,
            ..Arrival::default()
        };
        g.arrive(io, &[source.id], Zone::Battlefield, how)?;
        g.card_mut(source.id).merged = vec![source.id, other];
        Ok(())
    }
}

impl Act for Mutate {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let host = ctx.source.obj.id;
        let target = steps.last().and_then(|s| s.targets.first());
        let Some(Target::Card(target)) = target.copied() else { return Ok(()) };
        let choices = vec![Choice::Card(host), Choice::Card(target.id)];
        let question = Question::Find("which one is on top".to_owned());
        let top = g.ask_cards(io, g.card(host).controller, question, Some(host), choices, 1, 1)?;
        let below = target.id;
        g.note(Kind::Other, |s| s.card(host).verb("mutates").t(" with ").card(below));
        if g.card(below).merged.is_empty() {
            let c = g.card_mut(below);
            (c.merged, c.own_token) = (vec![below], c.token);
        }
        let at = if top.first() == Some(&host) { 0 } else { g.card(below).merged.len() };
        g.card_mut(below).merged.insert(at, host);
        // CR 123.5c
        let stickers = std::mem::take(&mut g.card_mut(host).stickers);
        g.card_mut(below).stickers.extend(stickers);
        // no longer a spell, and nowhere that anything looks
        let c = g.card_mut(host);
        (c.zone, c.stay) = (Zone::Nowhere, c.stay + 1);
        let time = g.tick();
        let rules = g.merged_rules(below);
        // Java: `Card.isToken` asks the card on top, and the copy of a spell that mutates is one too
        let token = g.card(below).merged.first().is_some_and(|top| g.card(*top).token);
        let c = g.card_mut(below);
        c.mutated = Some((time, Arc::new(rules)));
        c.token = token;
        c.times_mutated += 1;
        // its abilities are new ones to Java, which counts what each of them was used (`ActivationTable`)
        c.uses.clear();
        c.uses_ever.clear();
        if at == 0 && c.face.is_down() {
            // what counts is whether the card on top is
            g.show_face(below, Face::Original);
        }
        g.refresh();
        g.mutated_event(below);
        Ok(())
    }
}

impl Game {
    /// What a mutated creature is: the card on top with the abilities of all the others.
    fn merged_rules(&self, id: CardId) -> CardRules {
        let own = |part: CardId| {
            let c = self.card(part);
            if part == id { c.before_mutating() } else { &c.printed }
        };
        let mut parts = self.card(id).merged.iter().map(|part| own(*part));
        let Some(top) = parts.next() else { return CardRules::clone(own(id)) };
        // it only is what it shows now; turning it over works that out again
        let mut rules = CardRules { faces: Vec::new(), ..CardRules::clone(top) };
        let on_top = top.triggers.clone();
        for part in parts {
            let has = rules.triggers.len();
            rules.gain_all(part);
            for t in &mut rules.triggers[has..] {
                let same = |o: &&Arc<Trigger>| !o.name.is_empty() && o.name == t.name;
                let same = on_top.iter().find(same).filter(|o| !Arc::ptr_eq(&o.effect, &t.effect));
                if let Some(same) = same.cloned() {
                    Arc::make_mut(t).mixed_up = Some(same);
                }
            }
        }
        rules.complete();
        rules
    }

    /// Puts a card under a permanent as mutate does, for a puzzle that begins that way. Java:
    /// `GameState.emulateMergeViaMutate`.
    pub(crate) fn put_under(&mut self, top: CardId, below: CardId) {
        if self.card(top).merged.is_empty() {
            let c = self.card_mut(top);
            (c.merged, c.own_token) = (vec![top], c.token);
        }
        self.card_mut(top).merged.push(below);
        let time = self.tick();
        let rules = Arc::new(self.merged_rules(top));
        let c = self.card_mut(top);
        c.mutated = Some((time, rules));
        c.times_mutated += 1;
        self.refresh();
    }

    /// Works out again what a mutated creature is, after one of its cards has been turned over.
    pub(crate) fn merge_again(&mut self, id: CardId) {
        if let Some((time, _)) = self.card(id).mutated {
            let rules = Arc::new(self.merged_rules(id));
            self.card_mut(id).mutated = Some((time, rules));
        }
    }

    /// All the cards a permanent is made of, in order, as it leaves the battlefield for this zone. Only
    /// the first one Java knows it by has been moved yet.
    pub(crate) fn come_apart(&mut self, id: CardId, to: Zone) -> Vec<CardId> {
        let c = self.card_mut(id);
        let parts = std::mem::take(&mut c.merged);
        if c.mutated.take().is_some() {
            c.token = c.own_token;
        }
        c.times_mutated = 0;
        if parts.is_empty() {
            return vec![id];
        }
        let turn = self.turn;
        for &part in parts.iter().filter(|part| **part != id) {
            self.show_face(part, Face::Original);
            let time = self.tick();
            let c = self.card_mut(part);
            (c.zone, c.stay, c.timestamp, c.entered_turn) = (to, c.stay + 1, time, turn);
            (c.controller, c.own_controller, c.cast, c.extras) = (c.owner, c.owner, None, Default::default());
            c.came_from = Some(Zone::Battlefield);
            c.counters.clear();
        }
        self.card_mut(id).parts.clone_from(&parts);
        parts
    }

    /// What else the permanent was made of that left as this card, wherever that is now.
    pub(crate) fn other_parts(&self, o: Obj) -> Vec<Obj> {
        let c = self.card(o.id);
        let lately = c.stay == o.stay || c.stay == o.stay + 1;
        c.parts.iter().filter(|part| lately && **part != o.id).map(|part| self.obj(*part)).collect()
    }

    /// Adds the other cards of merged permanents to what was chosen as one. Java:
    /// `TargetChoices.replaceTargetCard`.
    pub(crate) fn with_parts(&self, list: Vec<Target>) -> Vec<Target> {
        let parts = |t: Target| match t {
            Target::Card(o) => self.other_parts(o),
            Target::Player(_) | Target::Ability(_) => Vec::new(),
        };
        list.into_iter().flat_map(|t| std::iter::once(t).chain(parts(t).into_iter().map(Target::Card))).collect()
    }

    /// The other cards of permanents that came apart since they were chosen as targets.
    pub(crate) fn parts_of_targets(&self, targets: &[Target]) -> Vec<Target> {
        let left = |t: &&Target| matches!(t, Target::Card(o) if !self.is_current(*o));
        targets.iter().filter(left).flat_map(|t| self.with_parts(vec![*t]).split_off(1)).collect()
    }

    /// CR 729.3c: its owner chooses the order in which the cards of a merged permanent are put into a
    /// library.
    pub(crate) fn arrange_parts(
        &mut self,
        io: Io<'_, '_>,
        id: CardId,
        position: i32,
        shuffles: bool,
    ) -> Result<(), Stop> {
        let parts = self.card(id).parts.clone();
        if parts.len() < 2 || self.card(id).zone != Zone::Library {
            return Ok(());
        }
        let owner = self.card(id).owner;
        let words = (!shuffles).then(|| self.order_words(owner, &parts, Zone::Library, position)).flatten();
        let order = self.in_order_of(io, owner, parts, Some(id), words)?;
        for part in order {
            let Some(list) = self.zone_list(self.card(part).owner, Zone::Library) else { continue };
            if let Some(at) = list.iter().position(|c| *c == part) {
                list.remove(at);
                match usize::try_from(position) {
                    Ok(at) => list.insert(at.min(list.len()), part),
                    _ => list.push(part),
                }
            }
        }
        Ok(())
    }
}
