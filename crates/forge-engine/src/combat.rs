//! Attacking, blocking and combat damage (CR 506 to 511).

use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::mana::Colors;

use crate::decide::{Agent, Choice, Question};
use crate::rules::{Kw, Zone};
use crate::state::{Attack, CardId, Combat, Game, Obj, PlayerId, Snap, Target};
use crate::turn::Stop;

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

impl Game {
    /// Whether it can attack at all. Rules can still forbid it to attack certain players.
    pub(crate) fn can_attack(&self, id: CardId) -> bool {
        let c = self.card(id);
        c.zone == Zone::Battlefield
            && c.rules.is(CoreType::Creature)
            && !c.tapped
            && (c.settled || self.has(id, Kw::Haste))
    }

    /// Whether these rules allow the block, leaving aside how many blockers menace needs.
    pub fn can_block(&self, blocker: CardId, attacker: CardId) -> bool {
        let (b, a) = (self.snap(blocker), self.snap(attacker));
        let (has, can) = (|k| a.now.kws.has(k), |k| b.now.kws.has(k));
        let artifact = b.types().is(CoreType::Artifact);
        b.types().is(CoreType::Creature)
            && !b.tapped
            && !self.cant_block(&b)
            && (!has(Kw::Flying) || can(Kw::Flying) || can(Kw::Reach))
            && has(Kw::Shadow) == can(Kw::Shadow)
            && (!has(Kw::Horsemanship) || can(Kw::Horsemanship))
            && (!has(Kw::Fear) || artifact || b.rules.colors.intersects(Colors::BLACK))
            && (!has(Kw::Intimidate) || artifact || b.rules.colors.intersects(a.rules.colors))
            && (!has(Kw::Skulk) || b.now.power <= a.now.power)
            && !self.cant_block_by(&a, &b)
    }

    pub(crate) fn declare_attackers(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let p = self.active;
        let able: Vec<_> = self
            .battlefield
            .iter()
            .copied()
            .filter(|id| self.card(*id).controller == p && self.can_attack(*id))
            .collect();
        let defenders = self.opponents(p);
        if defenders.is_empty() {
            return Ok(());
        }
        let mut options: Vec<_> = able.iter().flat_map(|id| defenders.iter().map(move |d| (*id, *d))).collect();
        options.retain(|(id, d)| !self.cant_attack(*id, *d));
        let choices: Vec<_> = options.iter().map(|(id, d)| Choice::Attack(*id, *d)).collect();
        let max = choices.len();
        let picked = self.ask(io, p, Question::Attack, None, choices, 0, max)?;

        let mut attacks: Vec<(CardId, PlayerId)> = Vec::new();
        for i in picked {
            if attacks.iter().all(|(id, _)| *id != options[i].0) {
                attacks.push(options[i]);
            }
        }
        for id in able {
            if self.must_attack(id) && attacks.iter().all(|(a, _)| *a != id) {
                attacks.extend(options.iter().find(|(a, _)| *a == id));
            }
        }
        let alone = attacks.len() == 1;
        let made = attacks.iter().map(|(id, defender)| Attack {
            attacker: self.obj(*id),
            defender: *defender,
            blocked: false,
            blockers: Vec::new(),
        });
        self.combat = Some(Combat { attacks: made.collect(), dealt_first_strike: Vec::new() });
        for (id, _) in &attacks {
            if !self.has(*id, Kw::Vigilance) {
                self.tap(*id);
            }
        }
        for (id, defender) in attacks {
            self.say(|g| format!("{} attacks {}", g.name(id), g.player(defender).name));
            self.attack_event(id, defender, alone);
        }
        Ok(())
    }

    pub(crate) fn declare_blockers(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let Some(mut combat) = self.combat.clone() else { return Ok(()) };
        for p in self.opponents(self.active) {
            for id in self.battlefield.clone() {
                if self.card(id).controller != p {
                    continue;
                }
                let open: Vec<_> = (0..combat.attacks.len())
                    .filter(|i| {
                        let a = &combat.attacks[*i];
                        a.defender == p && self.on_battlefield(a.attacker) && self.can_block(id, a.attacker.id)
                    })
                    .collect();
                if open.is_empty() {
                    continue;
                }
                let alone = |i: &usize| self.blocker_limits(combat.attacks[*i].attacker.id).0 <= 1;
                let has = |i: &usize, k| alone(i) && self.has(combat.attacks[*i].attacker.id, k);
                // the last creature that can block what has to be blocked has to do it
                let last = |i: &usize| {
                    let attacker = combat.attacks[*i].attacker.id;
                    let others = self.battlefield.iter().skip_while(|b| **b != id).skip(1);
                    combat.attacks[*i].blockers.is_empty()
                        && !others.clone().any(|b| self.card(*b).controller == p && self.can_block(*b, attacker))
                };
                let mut forced: Vec<_> = open.iter().copied().filter(|i| has(i, Kw::Lure)).collect();
                if forced.is_empty() {
                    forced = open.iter().copied().filter(|i| has(i, Kw::MustBeBlocked) && last(i)).collect();
                }
                let must = !forced.is_empty() || self.must_block(&self.snap(id)) && open.iter().any(alone);
                let open = if forced.is_empty() { open } else { forced };
                let choices = open.iter().map(|i| Choice::Card(combat.attacks[*i].attacker.id)).collect();
                let min = usize::from(must);
                let picked = self.ask(io, p, Question::Block(id), None, choices, min, 1)?;
                if let Some(i) = picked.first() {
                    combat.attacks[open[*i]].blockers.push(self.obj(id));
                    // let the next decision see this block
                    self.combat = Some(combat.clone());
                }
            }
        }
        for a in &mut combat.attacks {
            // such as a lone block on a creature with menace
            let (min, max) = self.blocker_limits(a.attacker.id);
            if !a.blockers.is_empty() && !(min..=max).contains(&a.blockers.len()) {
                a.blockers.clear();
            }
            a.blocked = !a.blockers.is_empty();
        }
        self.combat = Some(combat.clone());
        for a in combat.attacks.iter().filter(|a| a.blocked) {
            for b in &a.blockers {
                self.say(|g| format!("{} blocks {}", g.name(b.id), g.name(a.attacker.id)));
                self.block_event(b.id, a.attacker.id);
            }
            self.blocked_event(a.attacker.id, a.defender);
        }
        Ok(())
    }

    /// Creatures in combat that are still there.
    fn fighters(&self) -> impl Iterator<Item = Obj> {
        let attacks = self.combat.iter().flat_map(|c| &c.attacks);
        let all = attacks.flat_map(|a| std::iter::once(a.attacker).chain(a.blockers.iter().copied()));
        all.filter(|o| self.on_battlefield(*o))
    }

    /// Deals combat damage. False if no creature had any to assign; the step is then skipped.
    pub(crate) fn combat_damage(&mut self, io: Io<'_, '_>, first_strike: bool) -> Result<bool, Stop> {
        let Some(combat) = self.combat.clone() else { return Ok(false) };
        let deals = |g: &Self, o: Obj| {
            let (first, double) = (g.has(o.id, Kw::FirstStrike), g.has(o.id, Kw::DoubleStrike));
            let now = if first_strike { first || double } else { double || !combat.dealt_first_strike.contains(&o) };
            g.on_battlefield(o) && now
        };
        // a blocked attacker without blockers left assigns its damage to nothing, but it does assign
        let (mut hits, mut assigned) = (Vec::new(), false);
        for a in combat.attacks.iter().filter(|a| deals(self, a.attacker)) {
            let blockers: Vec<_> = a.blockers.iter().copied().filter(|b| self.on_battlefield(*b)).collect();
            assigned |= self.combat_power(&self.snap(a.attacker.id)) > 0;
            hits.extend(self.attacker_damage(io, a, &blockers)?);
        }
        for a in combat.attacks.iter().filter(|a| self.on_battlefield(a.attacker)) {
            for b in a.blockers.iter().filter(|b| deals(self, **b)) {
                let snap = self.snap(b.id);
                let power = self.combat_power(&snap);
                assigned = true;
                hits.push((snap, Target::Card(a.attacker), power));
            }
        }
        if first_strike {
            let dealt: Vec<_> = self.fighters().filter(|o| deals(self, *o)).collect();
            self.combat.iter_mut().for_each(|c| c.dealt_first_strike.clone_from(&dealt));
        }
        self.deal_damage(io, &hits, true)?;
        self.refresh();
        Ok(assigned)
    }

    /// Divides an attacker's damage. Everything goes somewhere; a trampler has to give every
    /// blocker lethal damage before the defender gets any.
    fn attacker_damage(
        &self,
        io: Io<'_, '_>,
        a: &Attack,
        blockers: &[Obj],
    ) -> Result<Vec<(Arc<Snap>, Target, i32)>, Stop> {
        let source = self.snap(a.attacker.id);
        let mut left = self.combat_power(&source);
        let trample = source.now.kws.has(Kw::Trample);
        let player = Target::Player(a.defender);
        if left <= 0 {
            return Ok(Vec::new());
        }
        let (always, may) = self.as_unblocked(&source);
        let question = || Question::May(format!("{} deals damage as though it weren't blocked", source.rules.name));
        if a.blocked && (always || may && self.ask_yes(io, source.controller, question(), Some(source.obj.id))?) {
            return Ok(vec![(source, player, left)]);
        }
        if !a.blocked || blockers.is_empty() {
            return Ok(if !a.blocked || trample { vec![(source, player, left)] } else { Vec::new() });
        }
        let mut out = Vec::new();
        let mut all_lethal = true;
        for (i, b) in blockers.iter().enumerate() {
            let card = self.card(b.id);
            let toughness = (card.now.toughness - card.damage).max(0);
            let lethal = if source.now.kws.has(Kw::Deathtouch) { toughness.min(1) } else { toughness };
            let last = i + 1 == blockers.len();
            let least = match (last, trample && all_lethal) {
                (false, _) => 0,
                (true, true) => lethal.min(left),
                (true, false) => left,
            };
            // offered first: what kills without waste
            let usual = if last && !trample { left } else { lethal.min(left) }.max(least);
            let amounts: Vec<_> = std::iter::once(usual).chain((least..=left).filter(|n| *n != usual)).collect();
            let choices = amounts.iter().copied().map(Choice::Number).collect();
            let question = Question::CombatDamage(a.attacker.id, b.id);
            let picked = self.ask(io, source.controller, question, None, choices, 1, 1)?;
            let share = amounts[picked[0]];
            all_lethal &= share >= lethal;
            left -= share;
            out.push((Arc::clone(&source), Target::Card(*b), share));
        }
        if left > 0 {
            out.push((source, player, left));
        }
        Ok(out)
    }
}
