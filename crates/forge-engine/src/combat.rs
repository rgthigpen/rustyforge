//! Attacking, blocking and combat damage (CR 506 to 511).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::mana::Colors;

use crate::decide::{Agent, Choice, Question, Refusal, Then};
use crate::log::Kind;
use crate::quirks::Quirk;
use crate::replace::{self, Attempt};
use crate::rules::{CounterKind, Kw, Static, Zone};
use crate::state::{Asking, Attack, CardId, Combat, Game, Midway, Obj, PendingTrigger, PlayerId, Snap, Target};
use crate::statics::Rule;
use crate::turn::Stop;

/// Who deals damage to whom, and how much.
type Hit = (Arc<Snap>, Target, i32);

type Io<'a, 'b> = &'a mut [Box<dyn Agent + 'b>];

/// Java asks until it gets an attack that is allowed.
const DECLARATIONS: usize = 20;

/// How often somebody who wants to be asked again is, before the engine changes the declaration.
const MOST_REFUSALS: usize = 1000;

impl Game {
    /// Whether it can attack at all. Rules can still forbid it to attack certain players.
    /// `defenders` is whom its controller can attack, which is only worked out if it is needed.
    fn can_attack_any(&self, id: CardId, defenders: impl FnOnce() -> Vec<Target>) -> bool {
        let c = self.card(id);
        c.zone == Zone::Battlefield
            && c.rules.is(CoreType::Creature)
            && !c.rules.is(CoreType::Battle)
            && !c.tapped
            && (c.settled || self.has(id, Kw::Haste) || defenders().iter().any(|t| self.attacks_as_if_haste(id, *t)))
            && c.detained.is_empty()
    }

    /// Those of the defenders it may attack. One who goaded it has to wait as long as it can attack another
    /// player for nothing. Java: `CombatUtil.getGoadedAlternatives`.
    fn defenders_for(&self, id: CardId, all: &[Target]) -> Vec<Target> {
        let goaders = self.card(id).now.goaded_by;
        let awake = self.card(id).settled || self.has(id, Kw::Haste);
        let mut open = all.to_vec();
        open.retain(|t| !self.cant_attack(id, *t) && (awake || self.attacks_as_if_haste(id, *t)));
        let other = |t: &Target| matches!(t, Target::Player(p) if goaders & 1 << p.0 == 0);
        if goaders != 0 && open.iter().any(|t| other(t) && self.attack_cost(id, *t).is_none()) {
            open.retain(other);
        }
        open
    }

    /// Whether these rules allow the block, leaving aside how many blockers menace needs.
    pub fn can_block(&self, blocker: CardId, attacker: CardId) -> bool {
        self.can_block_as(&self.snap(blocker), &self.snap(attacker))
    }

    /// [`Game::can_block`] for the cards as they look now.
    pub(crate) fn can_block_as(&self, b: &Snap, a: &Snap) -> bool {
        let (has, can) = (|k| a.now.kws.has(k), |k| b.now.kws.has(k));
        let artifact = b.types().is(CoreType::Artifact);
        self.blocks_at_all(b)
            && (!has(Kw::Flying)
                || can(Kw::Flying)
                || can(Kw::Reach)
                || self.is_odd_towards(Quirk::ReachesFlyers, Some(b), Some(a), None))
            && (has(Kw::Shadow) == can(Kw::Shadow) || has(Kw::Shadow) && self.blocks_shadow(a, b))
            && (!has(Kw::Horsemanship) || can(Kw::Horsemanship))
            && (!has(Kw::Fear) || artifact || b.rules.colors.intersects(Colors::BLACK))
            && (!has(Kw::Intimidate) || artifact || b.rules.colors.intersects(a.rules.colors))
            && !(a.marks.ring_bearer && b.now.power > a.now.power)
            && (!has(Kw::Skulk) || b.now.power <= a.now.power)
            && !self.cant_block_by(a, b)
    }

    pub(crate) fn creatures_of(&self, p: PlayerId) -> usize {
        let creature = |id: &&CardId| self.card(**id).controller == p && self.card(**id).rules.is(CoreType::Creature);
        self.battlefield.iter().filter(creature).count()
    }

    pub(crate) fn declare_attackers(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let p = self.active;
        if self.defenders(p).is_empty() {
            return Ok(());
        }
        let (_, options) = self.attack_options(p);
        let choices: Vec<_> = options.iter().map(|(id, d)| Choice::Attack(*id, *d)).collect();
        let max = choices.len();
        let mut attacks: Vec<(CardId, Target)> = Vec::new();
        let mut exerting = Vec::new();
        let (mut unpaid, mut refused) = (0, 0);
        // Java: `PhaseHandler.declareAttackersTurnBasedAction`, where the one who declares is also told what is wrong
        let declares = self.player(p).attacks_by.unwrap_or(p);
        // if not everything is paid for and the rest cannot attack without it, all is declared again
        while unpaid < DECLARATIONS {
            let picked = match self.midway.take() {
                // a copy that is played on from this question: its answer, and only if all of it is offered
                Some(Midway::Attack(plan)) => {
                    self.asking = None;
                    let found: Vec<_> = plan.iter().filter_map(|c| choices.iter().position(|o| o == c)).collect();
                    if found.len() == plan.len() { found } else { Vec::new() }
                }
                other => {
                    self.midway = other;
                    self.asking = (unpaid == 0 && refused == 0).then_some(Asking::Attack);
                    let asked = self.ask(io, declares, Question::Attack, None, choices.clone(), 0, max);
                    self.asking = None;
                    asked?
                }
            };
            attacks.clear();
            for i in picked {
                if attacks.iter().all(|(id, _)| *id != options[i].0) {
                    attacks.push(options[i]);
                }
            }
            let (allowed, why) = self.allowed_attack(p, &attacks);
            if let Some(why) = why.filter(|_| refused < MOST_REFUSALS)
                && io[self.who_decides(declares)].refused(self, &why) == Then::AskAgain
            {
                refused += 1;
                continue;
            }
            attacks = allowed;
            // chosen before anything is paid for the attack
            exerting.clear();
            for (id, _) in &attacks {
                let statics = self.card(*id).rules.statics.clone();
                for s in &statics {
                    let Static::ExertToAttack { then, conditions } = &**s else { continue };
                    if self.all_hold(conditions, &self.ctx(*id))
                        && self.ask_yes(io, declares, Question::Exert, Some(*id))?
                    {
                        crate::seen::worked(&**s);
                        exerting.push((*id, then.clone()));
                    }
                }
            }
            if self.pay_for_attacks(io, p, &mut attacks)? {
                break;
            }
            attacks.clear();
            unpaid += 1;
        }
        let mut then = Vec::new();
        for (id, effect) in exerting.into_iter().filter(|(id, _)| attacks.iter().any(|(a, _)| a == id)) {
            self.exert(id, p);
            then.extend(effect.map(|trigger| PendingTrigger {
                trigger,
                ctx: self.ctx(id),
                ability: None,
                ask_first: false,
            }));
        }
        self.pending.extend(then);
        let bands = self.form_bands(io, p, &attacks)?;
        // those in a band follow the first of them
        let mut order: Vec<_> = (0..attacks.len()).collect();
        order.sort_by_key(|i| bands[*i]);
        let attacks: Vec<_> = order.iter().map(|i| attacks[*i]).collect();
        let made = attacks.iter().zip(&order).map(|((id, defender), i)| Attack {
            attacker: self.obj(*id),
            defender: *defender,
            band: bands[*i],
            blocked: false,
            blockers: Vec::new(),
        });
        let attacked = attacks.iter().filter_map(|(_, t)| if let Target::Player(p) = t { Some(*p) } else { None });
        let declared = attacks.iter().map(|(id, _)| self.obj(*id)).collect();
        let (made, attacked) = (made.collect(), attacked.collect());
        let whom = self.defenders(p);
        let obliged = attacks.iter().filter(|(id, _)| self.attack_requirements(*id, &whom).iter().any(|n| *n > 0));
        let obliged = obliged.map(|(id, _)| self.obj(*id)).collect();
        self.combat = Some(Combat { attacks: made, attacked, declared, obliged, ..Combat::default() });
        let everybody = self.alive();
        for (id, _) in &attacks {
            self.card_mut(*id).fought_since[0].clone_from(&everybody);
        }
        let mut tapped: Vec<_> = attacks.iter().map(|(id, _)| *id).filter(|id| !self.has(*id, Kw::Vigilance)).collect();
        tapped.retain(|id| !self.is_odd(Quirk::AttacksUntapped, Some(&self.snap(*id)), None));
        let mut taps = Vec::new();
        for id in tapped {
            if self.tap_to_attack(io, id)? {
                taps.push(id);
            }
        }
        let tapped = taps;
        self.tapped_together(&tapped);
        self.attackers_event(&attacks);
        // all of them have attacked before any is looked at, as in Java, where `checkDeclaredAttacker` comes after the
        // whole declaration. Each is looked at once: a crowd of thousands would take minutes otherwise
        let firsts: Vec<bool> = attacks
            .iter()
            .map(|(id, _)| {
                let card = self.card_mut(*id);
                card.attacks_this_turn += 1;
                card.attacks_this_turn == 1
            })
            .collect();
        let snaps: Vec<_> = self.at_rest(|g| attacks.iter().map(|(id, _)| g.snap(*id)).collect());
        for (i, (id, defender)) in attacks.iter().enumerate() {
            self.note(Kind::Attack, |s| s.card(*id).size(*id).verb("attacks").t(" ").target(*defender));
            self.attack_event(&snaps, i, *defender, firsts[i]);
            self.attacked_this_turn.push((Arc::clone(&snaps[i]), *defender));
            let o = self.obj(*id);
            match self.annals.attacks.iter_mut().find(|(a, _)| *a == o) {
                Some((_, n)) => *n += 1,
                None => self.annals.attacks.push((o, 1)),
            }
        }
        Ok(())
    }

    /// What can attack by itself, and whom.
    fn attack_options(&self, p: PlayerId) -> (Vec<CardId>, Vec<(CardId, Target)>) {
        self.at_rest(|g| g.attack_options_now(p))
    }

    fn attack_options_now(&self, p: PlayerId) -> (Vec<CardId>, Vec<(CardId, Target)>) {
        let defenders = self.defenders(p);
        // whom it can attack is worked out once, and not for each creature that has just come
        let able = |id: &CardId| self.card(*id).controller == p && self.can_attack_any(*id, || defenders.clone());
        let able: Vec<_> = self.battlefield.iter().copied().filter(able).collect();
        let of = |id: &CardId| self.defenders_for(*id, &defenders);
        let options = able.iter().flat_map(|id| of(id).into_iter().map(move |d| (*id, d))).collect();
        (able, options)
    }

    /// Every attack that is allowed by itself.
    pub fn may_attack(&self, p: PlayerId) -> Vec<(CardId, Target)> {
        self.attack_options(p).1
    }

    /// Whether this player is one who can block that attacker.
    ///
    /// Java: `Combat.getDefendingPlayerRelatedTo`, which asks for what an Equipment is attached to. One that attacks
    /// itself, such as Komainu Battle Armor, is attached to nothing, and then every player can block it.
    pub fn defends(&self, p: PlayerId, combat: &Combat, attack: &Attack) -> bool {
        let card = self.card(attack.attacker.id);
        let worn = |t: &str| card.rules.types.has_subtype(t);
        let defender = if ["Aura", "Equipment", "Fortification"].into_iter().any(worn) {
            let host = card.attached_to;
            combat.attacks.iter().find(|a| Some(a.attacker.id) == host).map(|a| a.defender)
        } else {
            Some(attack.defender)
        };
        defender.is_none_or(|d| self.defending_player(d) == Some(p))
    }

    /// An attack like this one that the rules allow, and what is wrong with this one if that is another.
    ///
    /// Java only says that it is wrong, and has an example of its own. What is needed is added to this one if that
    /// is enough, and else Java's is taken.
    pub fn allowed_attack(
        &self,
        p: PlayerId,
        attacks: &[(CardId, Target)],
    ) -> (Vec<(CardId, Target)>, Option<Refusal>) {
        self.at_rest(|g| g.allowed_attack_now(p, attacks))
    }

    fn allowed_attack_now(
        &self,
        p: PlayerId,
        attacks: &[(CardId, Target)],
    ) -> (Vec<(CardId, Target)>, Option<Refusal>) {
        let (able, options) = self.attack_options(p);
        let mut allowed = attacks.to_vec();
        if self.better_attack(p, &options, attacks).is_none() {
            return (allowed, None);
        }
        self.add_forced_attacks(p, &able, &self.defenders(p), &options, &mut allowed);
        self.keep_attackers_with_company(&mut allowed);
        if let Some(best) = self.better_attack(p, &options, &allowed) {
            allowed = best;
        }
        let missing = allowed.iter().find(|a| !attacks.contains(a)).map(|(id, whom)| Refusal::MustAttack(*id, *whom));
        let extra = || attacks.iter().find(|a| !allowed.contains(a)).map(|(id, _)| Refusal::MayNotAttack(*id));
        let why = missing.or_else(extra);
        (allowed, why)
    }

    /// Adds blocks that have to be made, and takes away those that may not be.
    pub(crate) fn repair_blocks(&self, p: PlayerId, combat: &mut Combat) {
        let blocks = |combat: &Combat| -> Vec<(CardId, CardId)> {
            let of = |a: &Attack| a.blockers.iter().map(|b| (b.id, a.attacker.id)).collect::<Vec<_>>();
            combat.attacks.iter().flat_map(of).filter(|(b, _)| self.card(*b).controller == p).collect()
        };
        let limit = self.block_limit(p);
        let blocking = |combat: &Combat| blocks(combat).into_iter().map(|(b, _)| b).collect::<BTreeSet<_>>();
        // nobody is asked about more than that, but somebody can want to know
        while blocking(combat).len() > limit
            && let Some((last, _)) = blocks(combat).pop()
        {
            combat.attacks.iter_mut().for_each(|a| a.blockers.retain(|b| b.id != last));
        }
        // once more for what has to block and lost its block because it was alone
        for _ in 0..2 {
            for id in self.battlefield.clone() {
                let others = blocking(combat).into_iter().filter(|b| *b != id).count();
                if self.card(id).controller == p && others < limit {
                    self.require_own_blocks(id, combat);
                    self.require_block(id, combat);
                    self.find_company(id, limit, combat);
                }
            }
            for a in &mut combat.attacks {
                // such as a lone block on a creature with menace, unless the others were not paid for
                let (min, max) = self.blocker_limits(a.attacker.id);
                let own = a.blockers.iter().any(|b| self.card(b.id).controller == p);
                if own && !a.blockers.is_empty() && !(min..=max).contains(&a.blockers.len()) {
                    a.blockers.clear();
                }
            }
            self.keep_blockers_with_company(p, combat);
        }
    }

    /// What is wrong with these blocks, as pairs of a blocker and an attacker, if this player declared them now.
    pub fn refuses_blocks(&self, p: PlayerId, blocks: &[(CardId, CardId)]) -> Option<Refusal> {
        self.refuse_blocks(p, &self.with_blocks(p, blocks)?)
    }

    /// Whether something has to be paid for this block.
    pub fn costs_to_block(&self, blocker: CardId, attacker: CardId) -> bool {
        self.block_cost(blocker, attacker).is_some()
    }

    /// What the engine makes of these blocks, which is the same if they are allowed.
    pub fn nearest_allowed_blocks(&self, p: PlayerId, blocks: &[(CardId, CardId)]) -> Vec<(CardId, CardId)> {
        self.blocks_after(p, blocks, true)
    }

    /// What is left of them once those without the company they need are gone, and before that changed to what the
    /// rules allow if that is wanted.
    pub fn blocks_after(&self, p: PlayerId, blocks: &[(CardId, CardId)], change: bool) -> Vec<(CardId, CardId)> {
        let Some(mut combat) = self.with_blocks(p, blocks) else { return Vec::new() };
        if change {
            self.allow_blocks(p, &mut combat);
        }
        self.keep_blockers_with_company(p, &mut combat);
        let of = |a: &Attack| a.blockers.iter().map(|b| (b.id, a.attacker.id)).collect::<Vec<_>>();
        combat.attacks.iter().flat_map(of).filter(|(b, _)| self.card(*b).controller == p).collect()
    }

    /// What these blocks become if this player cannot declare them, and whether Java would allow that.
    pub fn changes_blocks(&self, p: PlayerId, blocks: &[(CardId, CardId)]) -> Option<(Refusal, bool)> {
        let mut combat = self.with_blocks(p, blocks)?;
        let why = self.allow_blocks(p, &mut combat)?;
        self.keep_blockers_with_company(p, &mut combat);
        Some((why, self.refuse_blocks(p, &combat).is_none()))
    }

    fn with_blocks(&self, p: PlayerId, blocks: &[(CardId, CardId)]) -> Option<Combat> {
        let mut combat = self.combat.clone()?;
        for a in &mut combat.attacks {
            a.blockers.retain(|b| self.card(b.id).controller != p);
            let own = blocks.iter().filter(|(_, attacker)| *attacker == a.attacker.id);
            a.blockers.extend(own.map(|(blocker, _)| self.obj(*blocker)));
        }
        Some(combat)
    }

    /// Adds what has to attack, and takes away what is more than may attack.
    fn add_forced_attacks(
        &self,
        p: PlayerId,
        able: &[CardId],
        defenders: &[Target],
        options: &[(CardId, Target)],
        attacks: &mut Vec<(CardId, Target)>,
    ) {
        let mut forced = Vec::new();
        for id in able.iter().copied() {
            let whom: Vec<_> = options.iter().filter(|(o, _)| *o == id).map(|(_, d)| *d).collect();
            let wanted = self.attack_requirements(id, &whom);
            if wanted.iter().all(|n| *n == 0) {
                continue;
            }
            forced.push(id);
            // as many of them as possible have to be met, but nobody has to pay for that
            let chosen = attacks.iter().find(|(a, _)| *a == id).and_then(|(_, d)| whom.iter().position(|o| o == d));
            let met = chosen.map_or(0, |i| wanted[i]);
            let free = (0..whom.len()).filter(|i| wanted[*i] > met && self.attack_cost(id, whom[*i]).is_none());
            if let Some(best) = free.rev().max_by_key(|i| wanted[*i]) {
                attacks.retain(|(a, _)| *a != id);
                attacks.push((id, whom[best]));
            }
        }
        let first_free =
            |id: CardId| options.iter().copied().find(|(o, d)| *o == id && self.attack_cost(id, *d).is_none());
        for whom in self.player_must_attack(p, defenders) {
            if attacks.iter().all(|(_, d)| !whom.contains(d)) {
                let free = |(id, d): &&(CardId, Target)| {
                    whom.contains(d) && self.attack_cost(*id, *d).is_none() && attacks.iter().all(|(a, _)| a != id)
                };
                let found = options.iter().find(free).copied();
                forced.extend(found.map(|(id, _)| id));
                attacks.extend(found);
            }
        }
        loop {
            let now: Vec<_> = attacks.iter().map(|(id, _)| *id).collect();
            let more: BTreeSet<_> = self.attack_along(&now, able).into_iter().collect();
            let more: Vec<_> = more.into_iter().filter_map(first_free).collect();
            if more.is_empty() {
                break;
            }
            attacks.extend(more);
        }
        self.keep_to_attack_limits(attacks, &forced);
    }

    /// Whether these can be a band, or share damage like one, if at least `banding` of them need that
    /// keyword. Java: `AttackingBand.isValidBand`.
    fn is_band(&self, all: &[CardId], banding: usize) -> bool {
        let with_other = |id: &CardId| {
            let ctx = || self.ctx(*id);
            self.card(*id).rules.statics.iter().any(|s| match &**s {
                Static::BandsWith(f) => all.iter().all(|o| self.matches(f, &self.snap(*o), &ctx())),
                _ => false,
            })
        };
        !all.is_empty()
            && (all.iter().filter(|id| self.has(**id, Kw::Banding)).count() >= banding || all.iter().any(with_other))
    }

    /// Java: `GlobalAttackRestrictions`. Those that have to attack come before the others.
    fn keep_to_attack_limits(&self, attacks: &mut Vec<(CardId, Target)>, forced: &[CardId]) {
        let all = self.attack_limit(None).unwrap_or(usize::MAX);
        let whom = attacks.iter().map(|(_, t)| *t).collect::<HashSet<_>>();
        let limits: Vec<_> = whom.iter().map(|t| (*t, self.attack_limit(Some(*t)).unwrap_or(usize::MAX))).collect();
        if all == usize::MAX && limits.iter().all(|(_, n)| *n == usize::MAX) {
            return;
        }
        let mut kept: Vec<(CardId, Target)> = Vec::new();
        let (first, then): (Vec<_>, Vec<_>) = attacks.iter().copied().partition(|(id, _)| forced.contains(id));
        for attack in first.into_iter().chain(then) {
            let limit = limits.iter().find(|(p, _)| *p == attack.1).map_or(usize::MAX, |(_, n)| *n);
            if kept.len() < all && kept.iter().filter(|(_, p)| *p == attack.1).count() < limit {
                kept.push(attack);
            }
        }
        attacks.retain(|a| kept.contains(a));
    }

    /// Opponents, their planeswalkers, and the battles that they protect, whoever has those.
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
        let opponents = self.opponents(p);
        out.extend(self.battlefield.iter().copied().map(|id| Target::Card(self.obj(id))).filter(|t| {
            let Target::Card(o) = t else { return false };
            let protector = self.card(o.id).marks.protector;
            self.card(o.id).rules.is(CoreType::Battle) && protector.is_some_and(|q| opponents.contains(&q))
        }));
        out
    }

    /// CR 509.1c: a requirement to block this attacker, unless that is not possible.
    fn must_block(&self, blocker: CardId, attacker: Obj) -> bool {
        let required = self.card(blocker).marks.must_block.iter().any(|(a, _)| *a == attacker);
        required && self.can_be_made_to_block(blocker, attacker.id)
    }

    /// Nothing has to block if that costs something or needs a creature that is not there.
    fn can_be_made_to_block(&self, blocker: CardId, attacker: CardId) -> bool {
        let p = self.card(blocker).controller;
        let another = |id: &CardId| *id != blocker && self.card(*id).controller == p && self.can_block(*id, attacker);
        self.block_cost(blocker, attacker).is_none()
            && (!self.has(attacker, Kw::Menace) || self.battlefield.iter().any(another))
    }

    /// CR 702.22: the number of the band each attacker is in, which is that of its first member.
    fn form_bands(&self, io: Io<'_, '_>, p: PlayerId, attacks: &[(CardId, Target)]) -> Result<Vec<usize>, Stop> {
        let mut bands: Vec<_> = (0..attacks.len()).collect();
        // without banding no band can form, and it is not worked out for each pair of a crowd of attackers
        let bands_with = |id: CardId| self.card(id).rules.statics.iter().any(|s| matches!(&**s, Static::BandsWith(_)));
        let any = attacks.iter().any(|(id, _)| self.has(*id, Kw::Banding) || bands_with(*id));
        let members = |bands: &[usize], band: usize| (0..bands.len()).filter(|i| bands[*i] == band).collect::<Vec<_>>();
        for i in 0..attacks.len() {
            if members(&bands, bands[i]).len() > 1 {
                continue;
            }
            // only one of them can be without banding
            let fits = |j: &usize| {
                if !any || *j == i || bands[*j] != *j || attacks[*j].1 != attacks[i].1 {
                    return false;
                }
                let mut all = members(&bands, *j);
                all.push(i);
                let all: Vec<_> = all.iter().map(|m| attacks[*m].0).collect();
                self.is_band(&all, all.len().saturating_sub(1))
            };
            let open: Vec<_> = (0..attacks.len()).filter(fits).collect();
            let choices = open.iter().map(|j| Choice::Card(attacks[*j].0)).collect();
            let picked = self.ask(io, p, Question::Band(attacks[i].0), None, choices, 0, 1)?;
            if let Some(band) = picked.first().map(|k| open[*k]) {
                bands[i] = band;
            }
        }
        // a band is named after its first member, which can have joined later
        Ok(bands.iter().map(|b| members(&bands, *b)[0]).collect())
    }

    pub(crate) fn declare_blockers(&mut self, io: Io<'_, '_>) -> Result<(), Stop> {
        let Some(mut combat) = self.combat.clone() else { return Ok(()) };
        // a copy that is played on from the first question of one player: what happened before is in `combat`
        let mut resumed = match (self.midway.take(), self.asking.take()) {
            (Some(Midway::Blocks(plan)), Some(Asking::Blocks { player, combat, .. })) => Some((player, *combat, plan)),
            (other, _) => {
                self.midway = other;
                None
            }
        };
        let mut skipping = resumed.is_some();
        if let Some((_, c, _)) = &resumed {
            combat.clone_from(c);
        }
        for p in self.opponents(self.active) {
            if skipping && resumed.as_ref().is_some_and(|(q, ..)| *q != p) {
                continue;
            }
            let resuming = std::mem::take(&mut skipping);
            if resuming {
                self.midway = resumed.take().map(|(_, _, plan)| Midway::Blocks(plan));
            }
            let before = combat.clone();
            // Java: `PhaseHandler.declareBlockersFor`
            let declares = self.player(p).blocks_by.unwrap_or(p);
            // Java: `CombatUtil.canBlock(Player, Combat)`, then the replacement effects of Camouflage
            let declaring = replace::What::DeclareBlockers { declarer: declares };
            if !resuming && self.could_be_replaced(&declaring) && self.can_block_any(p, &combat) {
                self.combat = Some(combat.clone());
                let mut event = Attempt::about_player(p, declaring);
                if self.replace(io, &mut event)?.is_some() {
                    combat = self.combat.clone().unwrap_or(combat);
                    continue;
                }
            }
            for refused in 0..=MOST_REFUSALS {
                self.asking =
                    (refused == 0).then(|| Asking::Blocks { player: p, combat: Box::new(combat.clone()), asked: 0 });
                let asked = self.ask_for_blocks(io, p, declares, &mut combat);
                self.asking = None;
                asked?;
                let declared = combat.clone();
                let mut then = Then::Change;
                while let Some(why) = self.allow_blocks(p, &mut combat).filter(|_| refused < MOST_REFUSALS) {
                    then = io[self.who_decides(declares)].refused(self, &why);
                    if then == Then::Keep {
                        combat.clone_from(&declared);
                        break;
                    }
                    let (Then::LeaveUnblocked, Refusal::MustBlock { attacker, .. }) = (then, why) else { break };
                    // everything else still has to be right
                    let mut excused = std::mem::take(&mut combat.excused);
                    if excused.contains(&attacker) {
                        break;
                    }
                    excused.push(attacker);
                    combat = Combat { excused, ..declared.clone() };
                }
                if then != Then::AskAgain {
                    break;
                }
                combat.clone_from(&before);
                self.combat = Some(combat.clone());
            }
        }
        let of = |(i, a): (usize, &Attack)| a.blockers.iter().map(|b| (i, *b)).collect::<Vec<_>>();
        let mut blocks: Vec<_> = combat.attacks.iter().enumerate().flat_map(of).collect();
        for p in self.opponents(self.active) {
            let own = |id: &CardId| self.card(*id).controller == p;
            let own: Vec<_> = blocks.iter().map(|(_, b)| b.id).filter(own).collect();
            let declares = self.player(p).blocks_by.unwrap_or(p);
            if let Some(order) = io[self.who_decides(declares)].blockers_declared(self, &own) {
                let place = |id: CardId| order.iter().position(|o| *o == id);
                blocks.sort_by_key(|(_, b)| place(b.id));
            }
        }
        for (i, b) in blocks {
            if let Some(cost) = self.block_cost(b.id, combat.attacks[i].attacker.id) {
                // what else blocks counts as blocking already
                self.combat = Some(combat.clone());
                if !self.pay_in_combat(io, b.id, &cost)? {
                    combat.attacks[i].blockers.retain(|o| *o != b);
                }
            }
        }
        for p in self.opponents(self.active) {
            self.keep_blockers_with_company(p, &mut combat);
        }
        for a in &mut combat.attacks {
            a.blocked = !a.blockers.is_empty();
        }
        combat.blocks_declared = true;
        combat.blocking = combat.attacks.iter().flat_map(|a| a.blockers.iter().copied()).collect();
        self.combat = Some(combat.clone());
        // what has left is no attacker any more
        for a in combat.attacks.iter().filter(|a| !a.blocked && self.on_battlefield(a.attacker)).collect::<Vec<_>>() {
            self.unblocked_event(a.attacker.id, a.defender);
        }
        // Java looks at each band
        let mut bands: Vec<usize> = Vec::new();
        let mut whom = Vec::new();
        for a in combat.attacks.iter().filter(|a| !a.blocked && self.on_battlefield(a.attacker)) {
            if !bands.contains(&a.band) {
                bands.push(a.band);
                whom.push(a.defender);
            }
        }
        if !whom.is_empty() {
            self.none_blocked_event(self.active, &whom);
        }
        let mut blocked: Vec<(Obj, Vec<CardId>)> = Vec::new();
        for a in combat.attacks.iter().filter(|a| a.blocked) {
            for b in &a.blockers {
                self.blocked_this_turn.push(*b);
                self.blocks_this_turn.push([self.snap(b.id), self.snap(a.attacker.id)]);
                self.note(Kind::Block, |s| s.card(b.id).size(b.id).verb("blocks").t(" ").card(a.attacker.id));
                match blocked.iter_mut().find(|(o, _)| o == b) {
                    Some((_, attackers)) => attackers.push(a.attacker.id),
                    None => blocked.push((*b, vec![a.attacker.id])),
                }
            }
        }
        let open: Vec<CardId> = combat.attacks.iter().filter(|a| !a.blocked).map(|a| a.attacker.id).collect();
        let open: Vec<CardId> = open.into_iter().filter(|id| self.card(*id).zone == Zone::Battlefield).collect();
        for id in open {
            self.note(Kind::Block, |s| s.card(id).verb("is").t(" not blocked"));
        }
        if !blocked.is_empty() {
            let blockers: Vec<_> = blocked.iter().map(|(b, _)| b.id).collect();
            let attackers: Vec<_> =
                combat.attacks.iter().filter(|a| !a.blockers.is_empty()).map(|a| a.attacker.id).collect();
            self.blockers_event(&blockers, &attackers);
        }
        let everybody = self.alive();
        let blocked_now: Vec<_> = combat.attacks.iter().filter(|a| a.blocked).map(|a| a.attacker.id).collect();
        for (id, how) in
            blocked.iter().map(|(b, _)| (b.id, 1)).chain(blocked_now.into_iter().map(|id| (id, 2))).collect::<Vec<_>>()
        {
            self.card_mut(id).fought_since[how].clone_from(&everybody);
        }
        // a creature that blocks several blocks only once
        for (b, attackers) in blocked {
            self.block_event(b.id, &attackers);
        }
        for a in combat.attacks.iter().filter(|a| a.blocked) {
            let blockers: Vec<_> = a.blockers.iter().map(|b| b.id).collect();
            self.became_blocked_event(a.attacker.id, a.defender, &blockers);
            for b in blockers {
                self.blocked_by_event(a.attacker.id, b);
            }
        }
        let all: Vec<_> = combat.attacks.iter().filter(|a| a.blocked).map(|a| a.attacker.id).collect();
        self.all_blocked_event(&all);
        Ok(())
    }

    /// What to block with each of this player's creatures, one after the other, as `declares` wants it.
    pub(crate) fn ask_for_blocks(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        declares: PlayerId,
        combat: &mut Combat,
    ) -> Result<(), Stop> {
        let limit = self.block_limit(p);
        // a copy that is played on from here answers with the plan (a creature that is not in it does not block)
        let preset = match self.midway.take() {
            Some(Midway::Blocks(plan)) => Some(plan),
            other => {
                self.midway = other;
                None
            }
        };
        // how an attacker looks only changes when something blocks it, and a crowd of them is not looked at again for
        // each blocker
        let mut looks: Vec<Option<Arc<Snap>>> = vec![None; combat.attacks.len()];
        let kind_of = self.attacker_kinds(combat);
        for id in self.battlefield.clone() {
            let all = combat.attacks.iter().flat_map(|a| &a.blockers).map(|o| o.id);
            let others = all.filter(|b| *b != id && self.card(*b).controller == p).collect::<BTreeSet<_>>();
            if self.card(id).controller != p || others.len() >= limit {
                continue;
            }
            let open: Vec<_> = self.at_rest(|g| {
                let blocker = g.snap(id);
                let mut open = Vec::new();
                let mut verdicts: Vec<Option<bool>> = vec![None; combat.attacks.len()];
                for (i, a) in combat.attacks.iter().enumerate() {
                    if g.defends(p, combat, a) && g.on_battlefield(a.attacker) {
                        let can = *verdicts[kind_of[i]].get_or_insert_with(|| {
                            let attacker = looks[i].get_or_insert_with(|| g.snap(a.attacker.id));
                            g.can_block_as(&blocker, attacker)
                        });
                        if can {
                            open.push(i);
                        }
                    }
                }
                open
            });
            if open.is_empty() {
                continue;
            }
            // what has to block is only known when all blocks are declared
            let choices: Vec<_> = open.iter().map(|i| Choice::Card(combat.attacks[*i].attacker.id)).collect();
            let most = self.most_blocks(id).min(open.len());
            let picked = match &preset {
                Some(plan) => {
                    let wanted = plan.iter().find(|(b, _)| *b == id).map(|(_, a)| a.as_slice()).unwrap_or_default();
                    let mut found: Vec<usize> =
                        wanted.iter().filter_map(|a| choices.iter().position(|c| *c == Choice::Card(*a))).collect();
                    found.truncate(most);
                    found
                }
                None => {
                    let picked = self.ask(io, declares, Question::Block(id), None, choices, 0, most);
                    if let Some(Asking::Blocks { asked, .. }) = &mut self.asking {
                        *asked += 1;
                    }
                    picked?
                }
            };
            for i in picked {
                let band = combat.attacks[open[i]].band;
                let o = self.obj(id);
                for (a, look) in combat.attacks.iter_mut().zip(&mut looks) {
                    if a.band == band && !a.blockers.contains(&o) {
                        a.blockers.push(o);
                        *look = None;
                    }
                }
            }
            // let the next decision see this block
            self.combat = Some(combat.clone());
        }
        Ok(())
    }

    /// For each attack, the first attack of its kind ([`crate::kinds`]): identical attackers that no rule on the table
    /// could tell apart when it comes to what may block them, so that a crowd of tokens is judged once. Every attack is
    /// its own kind when some rule could, and so is an attacker with protection or landwalk.
    fn attacker_kinds(&self, combat: &Combat) -> Vec<usize> {
        let n = combat.attacks.len();
        let telling = self.knows(|r| match r {
            Rule::CantBlockBy { .. } | Rule::BlocksShadow { .. } => true,
            Rule::Odd(odd) => odd.quirk == Quirk::ReachesFlyers,
            _ => false,
        });
        if telling || n < 2 {
            return (0..n).collect();
        }
        let ids: Vec<CardId> = combat.attacks.iter().map(|a| a.attacker.id).collect();
        let guarded = |id: CardId| self.card(id).rules.guards().next().is_some().then_some(id);
        let mut first: HashMap<CardId, usize> = HashMap::new();
        for (i, id) in ids.iter().enumerate() {
            first.entry(*id).or_insert(i);
        }
        let mut rep: HashMap<CardId, usize> = HashMap::new();
        for kind in crate::kinds::kinds(self, &ids, guarded) {
            let k = first[&kind[0]];
            rep.extend(kind.into_iter().map(|id| (id, k)));
        }
        ids.iter().map(|id| rep[id]).collect()
    }

    /// What each creature of `p` could block if it were asked now, and how many attackers at most: the attackers that
    /// `ask_for_blocks` would offer it, before any other creature blocks. Only for a window that lets a person declare
    /// all blocks at once, as Java's `InputBlock` does; nothing here changes the game.
    pub fn block_options(&self, p: PlayerId) -> Vec<(CardId, Vec<CardId>, usize)> {
        let Some(combat) = &self.combat else { return Vec::new() };
        self.at_rest(|g| {
            let mine = g.battlefield.iter().copied().filter(|id| g.card(*id).controller == p);
            mine.filter_map(|id| {
                let can = |a: &&Attack| {
                    g.defends(p, combat, a) && g.on_battlefield(a.attacker) && g.can_block(id, a.attacker.id)
                };
                let open: Vec<_> = combat.attacks.iter().filter(can).map(|a| a.attacker.id).collect();
                let most = g.most_blocks(id).min(open.len());
                (!open.is_empty()).then_some((id, open, most))
            })
            .collect()
        })
    }

    /// How many attackers it can block.
    pub(crate) fn most_blocks(&self, id: CardId) -> usize {
        let now = &self.card(id).now;
        if now.blocks_any { usize::MAX } else { 1 + usize::try_from(now.more_blocks).unwrap_or(0) }
    }

    /// What this creature has to block can need more than one blocker, such as something with menace. Then others
    /// that do not block yet have to help, as a block that is not possible alone has to be made if it is possible with
    /// them. Java: `CombatUtil.validateBlocks` with `freeBlockers`.
    fn find_company(&self, id: CardId, limit: usize, combat: &mut Combat) {
        let (p, o) = (self.card(id).controller, self.obj(id));
        for i in 0..combat.attacks.len() {
            let a = &combat.attacks[i];
            let has_to = self.must_block(id, a.attacker)
                || self.has_to_block(&self.snap(id))
                || self.has(a.attacker.id, Kw::Lure)
                || self.has(a.attacker.id, Kw::MustBeBlocked);
            let (min, _) = self.blocker_limits(a.attacker.id);
            let excused = combat.excused.contains(&a.attacker.id);
            if !a.blockers.contains(&o) || !has_to || excused || a.blockers.len() >= min {
                continue;
            }
            let all: BTreeSet<_> = combat.attacks.iter().flat_map(|a| &a.blockers).map(|b| b.id).collect();
            let own = all.iter().filter(|b| self.card(**b).controller == p).count();
            let mut free = self.free_blockers(p, a.attacker.id, combat, None);
            free.truncate(min - a.blockers.len());
            if a.blockers.len() + free.len() >= min && own + free.len() <= limit {
                combat.attacks[i].blockers.extend(free);
            }
        }
    }

    /// Whether this attacker can only be blocked by several creatures together.
    pub fn needs_several_blockers(&self, attacker: CardId) -> bool {
        self.blocker_limits(attacker).0 > 1
    }

    /// What does not block yet and could block this attacker for nothing, without one of them.
    fn free_blockers(&self, p: PlayerId, attacker: CardId, combat: &Combat, but: Option<CardId>) -> Vec<Obj> {
        let busy = |id: CardId| combat.attacks.iter().flat_map(|a| &a.blockers).any(|b| b.id == id);
        let free = |id: &CardId| {
            self.card(*id).controller == p
                && Some(*id) != but
                && !busy(*id)
                && self.can_block(*id, attacker)
                && self.block_cost(*id, attacker).is_none()
        };
        self.battlefield.iter().copied().filter(free).map(|id| self.obj(id)).collect()
    }

    /// Whether this player may block with one more creature.
    pub fn may_block_more(&self, p: PlayerId) -> bool {
        let all = self.combat.iter().flat_map(|c| &c.attacks).flat_map(|a| &a.blockers).map(|b| b.id);
        all.filter(|b| self.card(*b).controller == p).collect::<BTreeSet<_>>().len() < self.block_limit(p)
    }

    /// Makes a creature block what an effect says that it has to, or anything at all if it has to block each combat.
    fn require_own_blocks(&self, id: CardId, combat: &mut Combat) {
        let (p, o) = (self.card(id).controller, self.obj(id));
        let whole = combat.clone();
        let open = |a: &Attack| {
            self.defends(p, &whole, a) && self.on_battlefield(a.attacker) && self.can_block(id, a.attacker.id)
        };
        let excused = combat.excused.clone();
        let open = |a: &Attack| open(a) && !excused.contains(&a.attacker.id);
        let must: Vec<_> = (0..combat.attacks.len())
            .filter(|i| open(&combat.attacks[*i]) && self.must_block(id, combat.attacks[*i].attacker))
            .collect();
        let has_one = combat.attacks.iter().any(|a| a.blockers.contains(&o));
        let first = if must.iter().any(|i| combat.attacks[*i].blockers.contains(&o)) {
            None
        } else if let Some(i) = must.first() {
            if has_one && combat.attacks.iter().filter(|a| a.blockers.contains(&o)).count() >= self.most_blocks(id) {
                combat.attacks.iter_mut().for_each(|a| a.blockers.retain(|b| *b != o));
            }
            Some(*i)
        } else if !has_one && self.has_to_block(&self.snap(id)) {
            // another one will do if there is nobody to help with the first
            let enough = |a: &Attack| {
                let (min, _) = self.blocker_limits(a.attacker.id);
                a.blockers.len() + 1 + self.free_blockers(p, a.attacker.id, combat, Some(id)).len() >= min
            };
            let able = |a: &Attack| open(a) && self.can_be_made_to_block(id, a.attacker.id) && enough(a);
            combat.attacks.iter().position(able)
        } else {
            None
        };
        if let Some(band) = first.map(|i| combat.attacks[i].band) {
            let all = combat.attacks.iter_mut().filter(|a| a.band == band && !a.blockers.contains(&o));
            all.for_each(|a| a.blockers.push(o));
        }
    }

    /// Makes a creature block if it does not block anything that it has to.
    ///
    /// Java: `CombatUtil.mustBlockAnAttacker`.
    fn require_block(&self, blocker: CardId, combat: &mut Combat) {
        let player = self.card(blocker).controller;
        let o = self.obj(blocker);
        let wants = |a: &Attack| {
            self.has(a.attacker.id, Kw::Lure) || self.has(a.attacker.id, Kw::MustBeBlocked) && a.blockers.is_empty()
        };
        let possible = |a: &Attack| {
            let enough = !self.has(a.attacker.id, Kw::Menace) || {
                let others = self.battlefield.iter().filter(|id| self.card(**id).controller == player);
                others.filter(|id| self.can_block(**id, a.attacker.id)).count() > 1
            };
            self.defends(player, combat, a)
                && self.on_battlefield(a.attacker)
                && self.can_block(blocker, a.attacker.id)
                && enough
                && !combat.excused.contains(&a.attacker.id)
        };
        // one that cannot block alone does not have to if nothing can block with it
        let helps = |id: &CardId| {
            *id != blocker
                && self.card(*id).controller == player
                && combat.attacks.iter().any(|a| self.can_block(*id, a.attacker.id))
        };
        if self.has(blocker, Kw::NotBlockingAlone) && !self.battlefield.iter().any(helps) {
            return;
        }
        let wanted: Vec<_> = combat
            .attacks
            .iter()
            .enumerate()
            .filter(|(_, a)| wants(a) && possible(a))
            .map(|(i, a)| (i, a.blockers.contains(&o)))
            .collect();
        let Some((first, _)) = wanted.first().copied() else { return };
        if wanted.iter().any(|(_, blocks)| *blocks) {
            return;
        }
        // what it blocks now can be something else that has to be blocked
        let needed = |a: &Attack| {
            a.blockers.contains(&o) && a.blockers.len() == 1 && {
                let alone = Attack { blockers: Vec::new(), ..a.clone() };
                wants(&alone)
            }
        };
        if combat.attacks.iter().any(needed) {
            return;
        }
        let now = combat.attacks.iter().filter(|a| a.blockers.contains(&o)).count();
        if now >= self.most_blocks(blocker) {
            combat.attacks.iter_mut().for_each(|a| a.blockers.retain(|b| *b != o));
        }
        let band = combat.attacks[first].band;
        combat.attacks.iter_mut().filter(|a| a.band == band).for_each(|a| a.blockers.push(o));
    }

    /// CR 506.4: what is no longer a creature stops attacking and blocking.
    pub(crate) fn leave_combat(&mut self) {
        let Some(mut combat) = self.combat.take() else { return };
        let stays = |o: &Obj| !self.on_battlefield(*o) || self.card(o.id).rules.is(CoreType::Creature);
        combat.attacks.retain(|a| stays(&a.attacker));
        combat.attacks.iter_mut().for_each(|a| a.blockers.retain(stays));
        self.combat = Some(combat);
    }

    /// Creatures in combat that are still there.
    fn fighters(&self) -> impl Iterator<Item = Obj> {
        let attacks = self.combat.iter().flat_map(|c| &c.attacks);
        let all = attacks.flat_map(|a| std::iter::once(a.attacker).chain(a.blockers.iter().copied()));
        all.filter(|o| self.on_battlefield(*o))
    }

    /// Whether this creature deals its damage in this step.
    fn deals_now(&self, combat: &Combat, o: Obj, first_strike: bool) -> bool {
        let (first, double) = (self.has(o.id, Kw::FirstStrike), self.has(o.id, Kw::DoubleStrike));
        let now = if first_strike { first || double } else { double || !combat.dealt_first_strike.contains(&o) };
        self.on_battlefield(o) && now
    }

    /// All combat damage of this step, and whether any creature assigned some.
    /// Only that of the attackers with `attackers_only`.
    fn combat_hits(
        &self,
        io: Io<'_, '_>,
        combat: &Combat,
        first_strike: bool,
        attackers_only: bool,
    ) -> Result<(Vec<Hit>, bool), Stop> {
        let deals = |g: &Self, o: Obj| g.deals_now(combat, o, first_strike);
        // a blocked attacker without blockers left assigns its damage to nothing, but it does assign
        let (mut hits, mut assigned) = (Vec::new(), false);
        let attacks: Vec<_> = combat.attacks.iter().filter(|a| deals(self, a.attacker)).collect();
        // tramplers last, because what others do to a shared blocker counts for what is lethal
        for trample in [false, true] {
            for a in attacks.iter().filter(|a| self.has(a.attacker.id, Kw::Trample) == trample) {
                let blockers: Vec<_> = a.blockers.iter().copied().filter(|b| self.on_battlefield(*b)).collect();
                assigned |= self.combat_power(&self.snap(a.attacker.id)) > 0;
                hits.extend(self.attacker_damage(io, a, &blockers, &hits)?);
            }
        }
        hits.sort_by_key(|(source, ..)| attacks.iter().position(|a| a.attacker == source.obj));
        if attackers_only {
            return Ok((hits, assigned));
        }
        self.blocker_hits(io, combat, first_strike, (hits, assigned))
    }

    fn blocker_hits(
        &self,
        io: Io<'_, '_>,
        combat: &Combat,
        first_strike: bool,
        (mut hits, mut assigned): (Vec<Hit>, bool),
    ) -> Result<(Vec<Hit>, bool), Stop> {
        let deals = |g: &Self, o: Obj| g.deals_now(combat, o, first_strike);
        let mut blockers: Vec<(Obj, Vec<Obj>)> = Vec::new();
        for a in combat.attacks.iter().filter(|a| self.on_battlefield(a.attacker)) {
            for b in a.blockers.iter().filter(|b| deals(self, **b)) {
                match blockers.iter_mut().find(|(o, _)| o == b) {
                    Some((_, attackers)) => attackers.push(a.attacker),
                    None => blockers.push((*b, vec![a.attacker])),
                }
            }
        }
        for (b, attackers) in blockers {
            assigned = true;
            hits.extend(self.divide_damage(io, &self.snap(b.id), &attackers, None, &[])?);
        }
        Ok((hits, assigned))
    }

    /// Deals combat damage. False if no creature had any to assign; the step is then skipped.
    pub(crate) fn combat_damage(&mut self, io: Io<'_, '_>, first_strike: bool) -> Result<bool, Stop> {
        let Some(combat) = self.combat.clone() else { return Ok(false) };
        // nothing changes before all of it is divided
        let (hits, assigned) = if self.could_be_replaced(&crate::replace::What::AssignDamage) {
            // except that each creature can be turned face up before it assigns its damage, the attackers first.
            // Java: `Combat.assignAttackersDamage` and `assignBlockersDamage`
            let deals = |g: &Self, o: Obj| g.deals_now(&combat, o, first_strike);
            for o in combat.attacks.iter().map(|a| a.attacker).filter(|o| deals(self, *o)).collect::<Vec<_>>() {
                self.about_to(io, o.id, crate::replace::What::AssignDamage)?;
            }
            let (hits, assigned) = self.at_rest(|g| g.combat_hits(io, &combat, first_strike, true))?;
            let mut blockers: Vec<Obj> = Vec::new();
            for b in combat.attacks.iter().filter(|a| self.on_battlefield(a.attacker)).flat_map(|a| &a.blockers) {
                if deals(self, *b) && !blockers.contains(b) {
                    blockers.push(*b);
                }
            }
            for o in blockers {
                self.about_to(io, o.id, crate::replace::What::AssignDamage)?;
            }
            self.at_rest(|g| g.blocker_hits(io, &combat, first_strike, (hits, assigned)))?
        } else {
            self.at_rest(|g| g.combat_hits(io, &combat, first_strike, false))?
        };
        let deals = |g: &Self, o: Obj| g.deals_now(&combat, o, first_strike);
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
    fn attacker_damage(&self, io: Io<'_, '_>, a: &Attack, blockers: &[Obj], so_far: &[Hit]) -> Result<Vec<Hit>, Stop> {
        let source = self.snap(a.attacker.id);
        let power = self.combat_power(&source);
        let trample = source.now.kws.has(Kw::Trample);
        let player = a.defender;
        if power <= 0 {
            return Ok(Vec::new());
        }
        let (always, may) = self.as_unblocked(&source);
        let walker = |t: &Target| matches!(t, Target::Card(o) if !self.card(o.id).rules.is(CoreType::Battle));
        let over = trample && source.now.kws.has(Kw::TramplesOver) && walker(&player);
        let beyond = self.defending_player(player).filter(|_| over).map_or(player, Target::Player);
        let question = || Question::May(format!("{} deals damage as though it weren't blocked", source.rules.name));
        if a.blocked && (always || may && self.ask_yes(io, source.controller, question(), Some(source.obj.id))?) {
            return Ok(vec![(source, beyond, power)]);
        }
        let theirs: Vec<_> = match self.defending_player(player) {
            Some(p) if source.rules.divides_damage || source.rules.hits_creatures => {
                let own = |id: &CardId| self.card(*id).controller == p && self.card(*id).rules.is(CoreType::Creature);
                self.battlefield.iter().copied().filter(own).map(|id| self.obj(id)).collect()
            }
            _ => Vec::new(),
        };
        // Java: `Combat.assignAttackersDamage`
        let divide = || Question::May(format!("divide the combat damage of {} as you choose", source.rules.name));
        if source.rules.divides_damage
            && !theirs.is_empty()
            && self.ask_yes(io, source.controller, divide(), Some(source.obj.id))?
        {
            let others = theirs.iter().filter(|o| !blockers.contains(o)).copied();
            let all: Vec<_> = blockers.iter().copied().chain(others).collect();
            let to = self.defending_player(player).map_or(player, Target::Player);
            return self.divide_freely(io, &source, &all, to);
        }
        let instead = || Question::May(format!("{} deals its damage to a creature instead", source.rules.name));
        if source.rules.hits_creatures
            && !a.blocked
            && !theirs.is_empty()
            && self.ask_yes(io, source.controller, instead(), Some(source.obj.id))?
        {
            let open: Vec<_> = theirs.into_iter().map(Target::Card).collect();
            let chosen = self.choose_objects(io, source.controller, source.obj.id, &open, (1, 1))?;
            return Ok(chosen.into_iter().map(|t| (Arc::clone(&source), t, power)).collect());
        }
        // what is more than lethal for the planeswalker goes on to its controller
        if let Target::Card(o) = player
            && over
            && self.on_battlefield(o)
        {
            let all = if a.blocked { [blockers, &[o]].concat() } else { vec![o] };
            return self.divide_damage(io, &source, &all, Some(beyond), so_far);
        }
        if !a.blocked || blockers.is_empty() {
            return Ok(if !a.blocked || trample { vec![(source, player, power)] } else { Vec::new() });
        }
        self.divide_damage(io, &source, blockers, trample.then_some(player), so_far)
    }

    /// Divides a creature's damage in any way, and gives what is left to `rest`.
    fn divide_freely(&self, io: Io<'_, '_>, source: &Arc<Snap>, among: &[Obj], rest: Target) -> Result<Vec<Hit>, Stop> {
        let mut left = self.combat_power(source);
        let mut out = Vec::new();
        for o in among {
            let choices = (0..=left).map(Choice::Number).collect();
            let question = Question::CombatDamage(source.obj.id, o.id);
            let picked = self.ask(io, source.controller, question, None, choices, 1, 1)?;
            let share = picked.first().map_or(0, |i| *i as i32);
            left -= share;
            if share > 0 {
                out.push((Arc::clone(source), Target::Card(*o), share));
            }
        }
        if left > 0 {
            out.push((Arc::clone(source), rest, left));
        }
        Ok(out)
    }

    /// Divides a creature's damage among others, and gives what is more than lethal to `rest`.
    /// Its controller does that, or the other side if one of them has banding.
    fn divide_damage(
        &self,
        io: Io<'_, '_>,
        source: &Arc<Snap>,
        blockers: &[Obj],
        rest: Option<Target>,
        so_far: &[Hit],
    ) -> Result<Vec<Hit>, Stop> {
        self.divide_damage_as(io, source, blockers, rest, so_far, (self.combat_power(source), None))
    }

    /// The same for this much damage, and with somebody else dividing it if there is a player.
    /// Java: `PlayerController.assignCombatDamage`
    pub(crate) fn divide_damage_as(
        &self,
        io: Io<'_, '_>,
        source: &Arc<Snap>,
        blockers: &[Obj],
        rest: Option<Target>,
        so_far: &[Hit],
        (power, chooser): (i32, Option<PlayerId>),
    ) -> Result<Vec<Hit>, Stop> {
        let mut left = power;
        let trample = rest.is_some();
        if left <= 0 {
            return Ok(Vec::new());
        }
        let ids: Vec<_> = blockers.iter().map(|b| b.id).collect();
        let band = blockers.first().filter(|_| self.is_band(&ids, 1));
        let attacked =
            self.combat.iter().flat_map(|c| &c.attacks).find(|a| a.attacker == source.obj).map(|a| a.defender);
        let player = match attacked {
            _ if let Some(chooser) = chooser => chooser,
            // not a planeswalker's controller. Java: `Combat.distributeAttackersDamage`
            Some(Target::Player(p)) if self.player(p).kws.has(Kw::AssignsDamageOfAttackers) => p,
            _ => self.card(band.map_or(source.obj.id, |b| b.id)).controller,
        };
        let mut out = Vec::new();
        let mut all_lethal = true;
        for (i, b) in blockers.iter().enumerate() {
            let card = self.card(b.id);
            let assigned = so_far.iter().filter(|(_, t, _)| *t == Target::Card(*b)).map(|(.., n)| n).sum::<i32>();
            let left_of_it = match card.rules.is(CoreType::Creature) {
                true => self.lethal(b.id) - card.damage,
                false => self.count_on(Target::Card(*b), &CounterKind::Loyalty),
            };
            let toughness = (left_of_it - assigned).max(0);
            let dead = so_far.iter().any(|(s, t, _)| *t == Target::Card(*b) && s.now.kws.has(Kw::Deathtouch));
            let most = match (dead, source.now.kws.has(Kw::Deathtouch)) {
                (true, _) => 0,
                (false, true) => 1,
                (false, false) => i32::MAX,
            };
            let lethal = toughness.min(most);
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
            let question = Question::CombatDamage(source.obj.id, b.id);
            let picked = self.ask(io, player, question, None, choices, 1, 1)?;
            let share = amounts[picked[0]];
            all_lethal &= share >= lethal;
            left -= share;
            out.push((Arc::clone(source), Target::Card(*b), share));
        }
        if let Some(rest) = rest.filter(|_| left > 0) {
            out.push((Arc::clone(source), rest, left));
        }
        Ok(out)
    }
}
