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
            && !self.is_under(id, Kw::CantAttack)
            && c.detained.is_empty()
    }

    /// Those of the defenders it may attack. One who goaded it has to wait until nobody else can be.
    fn defenders_for(&self, id: CardId, all: &[Target]) -> Vec<Target> {
        let goaders = &self.card(id).goaded;
        let other = |t: &&Target| matches!(t, Target::Player(p) if goaders.iter().all(|(by, _)| by != p));
        let others: Vec<_> = all.iter().filter(other).copied().collect();
        if goaders.is_empty() || others.is_empty() { all.to_vec() } else { others }
    }

    /// Whether these rules allow the block, leaving aside how many blockers menace needs.
    pub fn can_block(&self, blocker: CardId, attacker: CardId) -> bool {
        let (b, a) = (self.snap(blocker), self.snap(attacker));
        let (has, can) = (|k| a.now.kws.has(k), |k| b.now.kws.has(k));
        let artifact = b.types().is(CoreType::Artifact);
        b.types().is(CoreType::Creature)
            && !b.tapped
            && !self.is_under(blocker, Kw::CantBlock)
            && self.card(blocker).detained.is_empty()
            && !self.is_under(attacker, Kw::Unblockable)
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
        let defenders = self.defenders(p);
        if defenders.is_empty() {
            return Ok(());
        }
        let of = |id: &CardId| self.defenders_for(*id, &defenders);
        let options: Vec<_> = able.iter().flat_map(|id| of(id).into_iter().map(move |d| (*id, d))).collect();
        let choices: Vec<_> = options.iter().map(|(id, d)| Choice::Attack(*id, *d)).collect();
        let max = choices.len();
        let picked = self.ask(io, p, Question::Attack, None, choices, 0, max)?;

        let mut attacks: Vec<(CardId, Target)> = Vec::new();
        for i in picked {
            if attacks.iter().all(|(id, _)| *id != options[i].0) {
                attacks.push(options[i]);
            }
        }
        for id in able {
            let must = self.is_under(id, Kw::MustAttack) || !self.card(id).goaded.is_empty();
            if must && attacks.iter().all(|(a, _)| *a != id) {
                attacks.push((id, self.defenders_for(id, &defenders)[0]));
            }
        }
        let made = attacks.iter().map(|(id, defender)| Attack {
            attacker: self.obj(*id),
            defender: *defender,
            blocked: false,
            blockers: Vec::new(),
        });
        self.combat = Some(Combat { attacks: made.collect(), ..Combat::default() });
        for (id, _) in &attacks {
            if !self.has(*id, Kw::Vigilance) {
                self.tap(*id);
            }
        }
        self.attackers_event(&attacks);
        for (id, defender) in &attacks {
            self.say(|g| format!("{} attacks {}", g.name(*id), g.target_name(*defender)));
            let others: Vec<_> = attacks.iter().map(|(o, _)| *o).filter(|o| o != id).collect();
            let card = self.card_mut(*id);
            card.attacks_this_turn += 1;
            let first = card.attacks_this_turn == 1;
            self.attack_event(*id, *defender, &others, first);
            self.attacked_this_turn.push((self.snap(*id), *defender));
        }
        Ok(())
    }

    /// Opponents and their planeswalkers.
    pub(crate) fn defenders(&self, p: PlayerId) -> Vec<Target> {
        let mut out = Vec::new();
        for q in self.opponents(p) {
            out.push(Target::Player(q));
            let walkers = self.battlefield.iter().copied().filter(|id| {
                let c = self.card(*id);
                c.controller == q && c.rules.is(CoreType::Planeswalker)
            });
            out.extend(walkers.map(|id| Target::Card(self.obj(id))));
        }
        out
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
                        self.defending_player(a.defender) == Some(p)
                            && self.on_battlefield(a.attacker)
                            && self.can_block(id, a.attacker.id)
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
        }
        combat.blocks_declared = true;
        self.combat = Some(combat.clone());
        for a in combat.attacks.iter().filter(|a| !a.blocked) {
            self.unblocked_event(a.attacker.id, a.defender);
        }
        for a in combat.attacks.iter().filter(|a| a.blocked) {
            for b in &a.blockers {
                self.say(|g| format!("{} blocks {}", g.name(b.id), g.name(a.attacker.id)));
                self.blocked_this_turn.push(*b);
                self.block_event(b.id, a.attacker.id);
            }
            let blockers: Vec<_> = a.blockers.iter().map(|b| b.id).collect();
            self.blocked_event(a.attacker.id, a.defender, &blockers);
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
            assigned |= self.card(a.attacker.id).now.power > 0;
            hits.extend(self.attacker_damage(io, a, &blockers)?);
        }
        for a in combat.attacks.iter().filter(|a| self.on_battlefield(a.attacker)) {
            for b in a.blockers.iter().filter(|b| deals(self, **b)) {
                let snap = self.snap(b.id);
                let power = snap.now.power;
                assigned = true;
                hits.push((snap, Target::Card(a.attacker), power));
            }
        }
        if first_strike {
            let dealt: Vec<_> = self.fighters().filter(|o| deals(self, *o)).collect();
            self.combat.iter_mut().for_each(|c| c.dealt_first_strike.clone_from(&dealt));
        }
        self.deal_damage(&hits, true);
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
        let mut left = source.now.power;
        let trample = source.now.kws.has(Kw::Trample);
        let player = a.defender;
        if left <= 0 {
            return Ok(Vec::new());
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
