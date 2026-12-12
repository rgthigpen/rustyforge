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
    pub(crate) fn can_attack(&self, id: CardId) -> bool {
        let c = self.card(id);
        c.zone == Zone::Battlefield
            && c.rules.is(CoreType::Creature)
            && !c.tapped
            && (c.settled || self.has(id, Kw::Haste))
            && !self.has(id, Kw::Defender)
            && !self.has(id, Kw::CantAttack)
    }

    /// Whether these rules allow the block, leaving aside how many blockers menace needs.
    pub fn can_block(&self, blocker: CardId, attacker: CardId) -> bool {
        let (b, a) = (self.snap(blocker), self.snap(attacker));
        let (has, can) = (|k| a.now.kws.has(k), |k| b.now.kws.has(k));
        let artifact = b.types().is(CoreType::Artifact);
        b.types().is(CoreType::Creature)
            && !b.tapped
            && !can(Kw::CantBlock)
            && !has(Kw::Unblockable)
            && (!has(Kw::Flying) || can(Kw::Flying) || can(Kw::Reach))
            && has(Kw::Shadow) == can(Kw::Shadow)
            && (!has(Kw::Horsemanship) || can(Kw::Horsemanship))
            && (!has(Kw::Fear) || artifact || b.rules.colors.intersects(Colors::BLACK))
            && (!has(Kw::Intimidate) || artifact || b.rules.colors.intersects(a.rules.colors))
            && (!has(Kw::Skulk) || b.now.power <= a.now.power)
            && !self.block_forbidden(&a, &b)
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
        let Some(&first) = defenders.first() else { return Ok(()) };
        let options: Vec<_> = able.iter().flat_map(|id| defenders.iter().map(move |d| (*id, *d))).collect();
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
            if self.has(id, Kw::MustAttack) && attacks.iter().all(|(a, _)| *a != id) {
                attacks.push((id, first));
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
                let choices = open.iter().map(|i| Choice::Card(combat.attacks[*i].attacker.id)).collect();
                let picked = self.ask(io, p, Question::Block(id), None, choices, 0, 1)?;
                if let Some(i) = picked.first() {
                    combat.attacks[open[*i]].blockers.push(self.obj(id));
                    // let the next decision see this block
                    self.combat = Some(combat.clone());
                }
            }
        }
        for a in &mut combat.attacks {
            // CR 702.111: a lone block on a creature with menace is not allowed
            if a.blockers.len() == 1 && self.has(a.attacker.id, Kw::Menace) {
                a.blockers.clear();
            }
            a.blocked = !a.blockers.is_empty();
            if a.blockers.len() > 1 {
                let choices: Vec<_> = a.blockers.iter().map(|b| Choice::Card(b.id)).collect();
                let (n, question) = (choices.len(), Question::OrderBlockers(a.attacker.id));
                let order = self.ask(io, self.active, question, None, choices, n, n)?;
                a.blockers = order.into_iter().map(|i| a.blockers[i]).collect();
            }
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

    pub(crate) fn has_first_strikers(&self) -> bool {
        self.fighters().any(|o| self.has(o.id, Kw::FirstStrike) || self.has(o.id, Kw::DoubleStrike))
    }

    /// Creatures in combat that are still there.
    fn fighters(&self) -> impl Iterator<Item = Obj> {
        let attacks = self.combat.iter().flat_map(|c| &c.attacks);
        let all = attacks.flat_map(|a| std::iter::once(a.attacker).chain(a.blockers.iter().copied()));
        all.filter(|o| self.on_battlefield(*o))
    }

    pub(crate) fn combat_damage(&mut self, first_strike: bool) {
        let Some(combat) = self.combat.clone() else { return };
        let deals = |g: &Self, o: Obj| {
            if !g.on_battlefield(o) {
                return false;
            }
            let (first, double) = (g.has(o.id, Kw::FirstStrike), g.has(o.id, Kw::DoubleStrike));
            if first_strike { first || double } else { double || !combat.dealt_first_strike.contains(&o) }
        };
        let mut hits = Vec::new();
        for a in &combat.attacks {
            let blockers: Vec<_> = a.blockers.iter().copied().filter(|b| self.on_battlefield(*b)).collect();
            if deals(self, a.attacker) {
                hits.extend(self.attacker_damage(a, &blockers));
            }
            for b in blockers.iter().filter(|b| deals(self, **b)) {
                let snap = self.snap(b.id);
                let power = snap.now.power;
                if self.on_battlefield(a.attacker) {
                    hits.push((snap, Target::Card(a.attacker), power));
                }
            }
        }
        if first_strike {
            let dealt: Vec<_> = self.fighters().filter(|o| deals(self, *o)).collect();
            self.combat.iter_mut().for_each(|c| c.dealt_first_strike.clone_from(&dealt));
        }
        self.deal_damage(&hits, true);
        self.refresh();
    }

    /// Gives each blocker lethal damage in order; the rest tramples over or goes to the last.
    fn attacker_damage(&self, a: &Attack, blockers: &[Obj]) -> Vec<(Arc<Snap>, Target, i32)> {
        let source = self.snap(a.attacker.id);
        let mut left = source.now.power.max(0);
        let trample = source.now.kws.has(Kw::Trample);
        let player = Target::Player(a.defender);
        if !a.blocked || blockers.is_empty() {
            return if !a.blocked || trample { vec![(source, player, left)] } else { Vec::new() };
        }
        let mut out = Vec::new();
        for (i, b) in blockers.iter().enumerate() {
            let card = self.card(b.id);
            let toughness = (card.now.toughness - card.damage).max(0);
            let lethal = if source.now.kws.has(Kw::Deathtouch) { toughness.min(1) } else { toughness };
            let last = i + 1 == blockers.len();
            let share = if last && !trample { left } else { lethal.min(left) };
            left -= share;
            out.push((Arc::clone(&source), Target::Card(*b), share));
        }
        if trample {
            out.push((source, player, left));
        }
        out
    }
}
