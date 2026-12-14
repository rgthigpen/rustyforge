//! Making tokens, and keyword actions that do.

use std::sync::Arc;

use forge_cards::types::TypeChange;
use forge_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::at_end::{self, AtEnd};
use crate::continuous::Granted;
use crate::decide::Question;
use crate::events::{Arrival, Joins};
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader, counter_kind};
use crate::rules::{AbilityChange, Amount, CardRules, CounterKind, Defined, Duration, KwSet, Op, Zone};
use crate::state::{Attack, CardId, Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;

/// Java: `TokenEffect`.
#[derive(Debug)]
struct Make {
    tokens: Vec<Arc<CardRules>>,
    amount: Amount,
    owner: Defined,
    tapped: bool,
    power: Option<Amount>,
    toughness: Option<Amount>,
    counters: Option<(CounterKind, Amount)>,
    gain: Option<Arc<AbilityChange>>,
    duration: Duration,
    /// Whom the tokens attack when they enter attacking.
    attacking: Option<Attacked>,
    /// The attacker it enters blocking.
    blocking: Option<Defined>,
    attached_to: Option<Defined>,
    remember: bool,
    remember_source: bool,
    imprint: bool,
    at_end: Option<AtEnd>,
    /// Of the type, or the color, that the source has chosen. Without a choice there is no token.
    chosen: [bool; 2],
    /// It has the triggered abilities of these cards as well.
    triggers_of: Option<Defined>,
    /// What each of them remembers.
    remembers: Option<Defined>,
    /// They are what the script says, even if the words of the source have changed.
    locked: bool,
}

#[derive(Debug)]
pub(super) enum Attacked {
    Anyone,
    These(Defined),
}

impl Attacked {
    pub(super) fn lower(l: Lower<'_>, r: &Reader<'_>, targets: bool) -> Lowered<Option<Self>> {
        Ok(match r.get("TokenAttacking") {
            None => None,
            Some("True") => Some(Self::Anyone),
            Some(d) => Some(Self::These(l.defined_with(d, targets)?)),
        })
    }

    /// What can be attacked, if not anything.
    pub(super) fn among(&self, g: &Game, ctx: &Ctx, steps: &[Step]) -> Option<Vec<Target>> {
        match self {
            Self::Anyone => None,
            Self::These(d) => Some(g.defined(d, ctx, steps)),
        }
    }
}

/// Java: `InvestigateEffect`.
#[derive(Debug)]
struct Investigate {
    clue: Arc<CardRules>,
    who: Defined,
    amount: Amount,
    optional: bool,
    remember: bool,
}

/// Java: `IncubateEffect`.
#[derive(Debug)]
struct Incubate {
    incubator: Arc<CardRules>,
    who: Defined,
    amount: Amount,
    times: Amount,
}

/// Java: `EmpowerEffect`.
#[derive(Debug)]
struct Empower {
    walker: Arc<CardRules>,
    subtype: String,
    who: Defined,
    amount: Amount,
}

/// Java: `AmassEffect`.
#[derive(Debug)]
struct Amass {
    army: Arc<CardRules>,
    subtype: String,
    change: Arc<TypeChange>,
    who: Defined,
    amount: Amount,
    remember: bool,
}

/// Makes one of these tokens for whoever controls the ability.
pub(crate) fn one(token: CardRules) -> Op {
    Op::Act(Arc::new(Make {
        tokens: vec![Arc::new(token)],
        amount: Amount::Fixed(1),
        owner: Defined::You,
        tapped: false,
        power: None,
        toughness: None,
        counters: None,
        gain: None,
        duration: Duration::Permanent,
        attacking: None,
        blocking: None,
        attached_to: None,
        remember: false,
        remember_source: false,
        imprint: false,
        at_end: None,
        chosen: [false; 2],
        triggers_of: None,
        remembers: None,
        locked: false,
    }))
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let op: Arc<dyn Act> = match api {
        ApiType::Token => {
            let names = r.need("TokenScript")?.split(',');
            let tokens = names.map(|n| l.token(n)).collect::<Lowered<Vec<_>>>()?;
            let owner = match r.get("TokenOwner") {
                Some(d) => {
                    aim.mark();
                    l.defined_with(d, aim.targets)?
                }
                None => aim.who_of("TokenOwner", "You")?,
            };
            // Java looks at that only for what is activated
            r.get("Planeswalker");
            let attached_to = r.get("AttachedTo").map(|d| l.defined_with(d, aim.targets)).transpose()?;
            if attached_to.is_some() && tokens.iter().any(|t| t.enchant.is_none() && !t.types.has_subtype("Equipment"))
            {
                return Err("param Token AttachedTo".to_owned());
            }
            Arc::new(Make {
                tokens,
                amount: l.amount(r.get("TokenAmount").unwrap_or("1"))?,
                owner,
                tapped: r.flag("TokenTapped")?,
                power: r.get("TokenPower").map(|n| l.amount(n)).transpose()?,
                toughness: r.get("TokenToughness").map(|n| l.amount(n)).transpose()?,
                counters: match r.get("WithCountersType") {
                    Some(kind) => Some((counter_kind(kind)?, l.amount(r.get("WithCountersAmount").unwrap_or("1"))?)),
                    None => None,
                },
                gain: match r.get("PumpKeywords") {
                    None => None,
                    Some(text) => {
                        let Granted { gain, hidden: KwSet::EMPTY, switches: 0 } = l.granted(text)? else {
                            return Err(r.bad("PumpKeywords", text));
                        };
                        Some(Arc::new(AbilityChange { gain, ..AbilityChange::default() }))
                    }
                },
                duration: match r.get("PumpDuration") {
                    None => Duration::Permanent,
                    Some("UntilYourNextTurn") => Duration::YourNextTurn,
                    Some(_) => Duration::EndOfTurn,
                },
                attacking: Attacked::lower(l, r, aim.targets)?,
                blocking: r.get("TokenBlocking").map(|d| l.defined_with(d, aim.targets)).transpose()?,
                attached_to,
                remember: r.flag("RememberTokens")? || r.flag("RememberOriginalTokens")?,
                remember_source: r.flag("RememberSource")?,
                imprint: r.flag("ImprintTokens")?,
                at_end: at_end::lower(l, r)?,
                chosen: {
                    let mut found = [false; 2];
                    for (i, (key, value)) in
                        [("TokenTypes", "ChosenType"), ("TokenColors", "ChosenColor")].into_iter().enumerate()
                    {
                        match r.get(key) {
                            None => {}
                            Some(v) if v == value => found[i] = true,
                            Some(v) => return Err(r.bad(key, v)),
                        }
                    }
                    found
                },
                triggers_of: r.get("AddTriggersFrom").map(|d| l.defined_with(d, aim.targets)).transpose()?,
                locked: r.get("LockTokenScript").is_some(),
                remembers: r.get("TokenRemembered").map(|d| l.defined_with(d, aim.targets)).transpose()?,
            })
        }
        ApiType::Investigate => Arc::new(Investigate {
            clue: l.token("c_a_clue_draw")?,
            who: aim.who("You")?,
            amount: l.amount(r.get("Num").unwrap_or("1"))?,
            optional: r.flag("Optional")?,
            remember: r.flag("RememberInvestigatingPlayers")?,
        }),
        ApiType::Incubate => Arc::new(Incubate {
            incubator: l.token("incubator_c_0_0_a_phyrexian")?,
            who: aim.targets_first("You")?,
            amount: l.amount(r.get("Amount").unwrap_or("1"))?,
            times: l.amount(r.get("Times").unwrap_or("1"))?,
        }),
        ApiType::Empower => {
            let subtype = r.need("Type")?.to_owned();
            Arc::new(Empower {
                walker: l.token(&format!("u_empower_{}", subtype.to_lowercase()))?,
                subtype,
                who: aim.who("You")?,
                amount: l.amount(r.get("Num").unwrap_or("1"))?,
            })
        }
        ApiType::Amass => {
            let subtype = r.need("Type")?.to_owned();
            let script = format!("b_0_0_{}_army", subtype.to_lowercase());
            let army = match l.token(&script) {
                Err(e) if e == format!("token {script}") => l.token("b_0_0_army")?,
                found => found?,
            };
            let mut army = CardRules::clone(&army);
            army.name = format!("{subtype} Army Token");
            let mut types = forge_cards::types::TypeLine::clone(&army.types);
            types.subtypes = vec![subtype.clone(), "Army".to_owned()];
            army.types = Arc::new(types);
            let mut change = TypeChange::new(l.types);
            change.add.add(&subtype);
            Arc::new(Amass {
                army: Arc::new(army),
                change: Arc::new(change),
                subtype,
                who: aim.who("You")?,
                amount: l.amount(r.get("Num").unwrap_or("1"))?,
                remember: r.flag("RememberAmass")?,
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Joins {
    pub(crate) fn chosen(ctx: &Ctx, whom: Option<Vec<Target>>) -> Self {
        Self::Choose { by: ctx.you, source: ctx.source.obj.id, whom }
    }
}

impl Game {
    /// Puts new tokens onto the battlefield.
    pub(crate) fn enter_tokens(
        &mut self,
        io: Io<'_, '_>,
        token: &Arc<CardRules>,
        owner: PlayerId,
        n: i32,
    ) -> Result<(), Stop> {
        let made = self.make_tokens(io, owner, vec![(Arc::clone(token), owner, n)])?;
        let mut how = Arrival::default();
        self.choose_entry(io, &made, &mut how)?;
        self.move_cards_with(io, &made, Zone::Battlefield, &how)?;
        Ok(())
    }

    /// Whom a permanent attacks that an effect has attack, if it can. Java: `addToCombat`.
    pub(crate) fn attack_on_arrival(
        &self,
        io: Io<'_, '_>,
        ctx: &Ctx,
        rules: &CardRules,
        controller: PlayerId,
        whom: Option<Vec<Target>>,
    ) -> Result<Option<Target>, Stop> {
        if self.combat.is_none() || !rules.is(CoreType::Creature) || controller != self.active {
            return Ok(None);
        }
        let whom = whom.unwrap_or_else(|| self.defenders(self.active));
        Ok(self.choose_objects(io, ctx.you, ctx.source.obj.id, &whom, (1, 1))?.first().copied())
    }

    /// What has just entered joins the attack without having been declared. Only now, with its counters and
    /// with all that changes it there, is it certain whether it is a creature. Java: `ChangeZoneEffect` asks
    /// in `addToCombat` after `GameAction.changeZone`, and `PermanentEffect` does the same for sneak, but
    /// nobody asks that about ninjutsu.
    pub(crate) fn enter_attacking(&mut self, io: Io<'_, '_>, attacks: &[(CardId, Joins)]) -> Result<(), Stop> {
        if attacks.is_empty() || self.combat.is_none() {
            return Ok(());
        }
        self.refresh();
        for (id, joins) in attacks {
            let card = self.card(*id);
            if card.zone != Zone::Battlefield {
                continue;
            }
            let creature = card.rules.is(CoreType::Creature);
            let defender = match joins {
                Joins::Choose { by, source, whom } if creature && card.controller == self.active => {
                    let whom = whom.clone().unwrap_or_else(|| self.defenders(self.active));
                    self.choose_objects(io, *by, *source, &whom, (1, 1))?.first().copied()
                }
                Joins::Instead(defender) if creature => Some(*defender),
                Joins::Ninja(defender) => Some(*defender),
                _ => None,
            };
            if let Some(defender) = defender {
                self.add_attacker(*id, defender);
            }
        }
        Ok(())
    }

    /// Java: `Combat.addAttacker`.
    pub(crate) fn add_attacker(&mut self, id: CardId, defender: Target) {
        let attacker = self.obj(id);
        let Some(combat) = &mut self.combat else { return };
        let band = combat.attacks.iter().map(|a| a.band + 1).max().unwrap_or(0);
        combat.attacks.push(Attack { attacker, defender, band, blocked: false, blockers: Vec::new() });
    }
}

impl Act for Make {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut all = Vec::new();
        let n = g.amount(&self.amount, ctx, steps);
        if n < 1 {
            return Ok(());
        }
        let [typed, colored] = self.chosen;
        let chosen = g.chosen(ctx).clone();
        if typed && chosen.types.is_none() || colored && chosen.colors.is_none() {
            return Ok(());
        }
        let triggers: Vec<_> = self
            .triggers_of
            .iter()
            .flat_map(|d| g.defined_cards(d, ctx, steps))
            .flat_map(|o| g.card(o.id).rules.triggers.clone())
            .collect();
        let remembers: Vec<_> = self.remembers.iter().flat_map(|d| g.defined(d, ctx, steps)).collect();
        let host = self.attached_to.as_ref().map(|d| g.defined(d, ctx, steps).first().copied());
        // Java: `TokenEffectBase.makeTokenTable` replaces for everyone before it makes any
        let mut rows = Vec::new();
        for p in g.in_turn_order(g.defined_players(&self.owner, ctx, steps), None) {
            // how each kind of token arrives
            let mut kinds: Vec<(Arc<CardRules>, Arrival, Option<PlayerId>)> = Vec::new();
            for token in &self.tokens {
                let mut token = Arc::clone(token);
                if let Some(words) = g.words_of(ctx.source.obj.id).filter(|_| !self.locked) {
                    let mut new = g
                        .library
                        .reworded(&token, words)
                        .map_or_else(|_| CardRules::clone(&token), |t| CardRules::clone(&t));
                    words.token(Arc::make_mut(&mut token));
                    (new.name, new.colors, new.types) = (token.name.clone(), token.colors, Arc::clone(&token.types));
                    token = Arc::new(new);
                }
                if self.power.is_some() || self.toughness.is_some() {
                    let sized = Arc::make_mut(&mut token);
                    let size = |a: &Option<Amount>, old| a.as_ref().map_or(old, |a| g.amount(a, ctx, steps));
                    (sized.power, sized.toughness) =
                        (size(&self.power, sized.power), size(&self.toughness, sized.toughness));
                }
                if let (true, Some(t)) = (typed, &chosen.types) {
                    let changed = Arc::make_mut(&mut token);
                    Arc::make_mut(&mut changed.types).add(t);
                    changed.name.clone_from(t);
                }
                if let (true, Some(colors)) = (colored, chosen.colors) {
                    Arc::make_mut(&mut token).colors = colors;
                }
                if !triggers.is_empty() {
                    Arc::make_mut(&mut token).triggers.extend(triggers.iter().cloned());
                }
                let mut how = Arrival { tapped: self.tapped, ..Arrival::default() };
                let mut enchanted = None;
                match host {
                    None => {}
                    Some(Some(Target::Player(on))) => {
                        let of = Ctx { you: p, ..ctx.clone() };
                        if token.enchant.as_ref().is_none_or(|f| !g.player_matches(f, on, &of)) {
                            continue;
                        }
                        enchanted = Some(on);
                    }
                    Some(host) => {
                        let card = host.and_then(|t| if let Target::Card(o) = t { Some(o) } else { None });
                        let legal = card.filter(|h| g.on_battlefield(*h) && g.could_attach(&token, p, h.id));
                        if legal.is_none() && token.enchant.is_some() {
                            continue;
                        }
                        how.attach_to = legal.map(|h| h.id);
                    }
                }
                if let Some((kind, n_each)) = &self.counters {
                    let n_each = g.amount(n_each, ctx, steps);
                    how.counters.push((kind.clone(), n_each));
                }
                // so that two kinds are never the same object
                kinds.push((Arc::new(CardRules::clone(&token)), how, enchanted));
            }
            rows.push((p, kinds));
        }
        let mut lists: Vec<_> = rows
            .into_iter()
            .map(|(p, kinds)| {
                let list: Vec<_> = kinds.iter().map(|(token, ..)| (Arc::clone(token), p, n)).collect();
                (p, kinds, list)
            })
            .collect();
        for p in lists.iter().map(|(p, ..)| *p).collect::<Vec<_>>() {
            let Some(i) = lists.iter().position(|(q, ..)| *q == p) else { continue };
            let wanted = std::mem::take(&mut lists[i].2);
            let list = g.tokens_instead(io, p, wanted)?;
            let old =
                |(token, ..): &(Arc<CardRules>, PlayerId, i32)| lists[i].1.iter().any(|k| Arc::ptr_eq(&k.0, token));
            let all_new = !list.iter().any(old);
            lists[i].2 = list;
            // the row of a player for whom everything was replaced is a new one, and so the last
            if all_new {
                let row = lists.remove(i);
                lists.push(row);
            }
        }
        for (_, kinds, list) in lists {
            let mut left = g.new_tokens(list);
            while let Some(first) = left.first() {
                // those of one kind arrive together, and so do those that something else added
                let rules = Arc::clone(&g.card(*first).whole);
                let same = left.iter().take_while(|id| Arc::ptr_eq(&g.card(**id).whole, &rules)).count();
                let made: Vec<_> = left.drain(..same).collect();
                let kind = kinds.iter().find(|(token, ..)| Arc::ptr_eq(token, &rules));
                // what something else added enters in the same way, except for what it is attached to
                let added = || {
                    let usual = kinds.first().map(|(_, how, _)| how.counters.clone()).unwrap_or_default();
                    (Arrival { tapped: self.tapped, counters: usual, ..Arrival::default() }, None)
                };
                let (mut how, enchanted) = kind.map_or_else(added, |(_, how, on)| (how.clone(), *on));
                if let Some(attacked) = &self.attacking {
                    for id in &made {
                        let these = attacked.among(g, ctx, steps);
                        how.attacks.push((*id, Joins::chosen(ctx, these)));
                    }
                }
                how.enchants = made.iter().copied().filter_map(|id| Some((id, enchanted?))).collect();
                g.choose_entry(io, &made, &mut how)?;
                g.move_cards_with(io, &made, Zone::Battlefield, &how)?;
                if let (Some(gain), Some(until)) = (&self.gain, g.until(self.duration, ctx)) {
                    let made = made.iter().map(|id| g.obj(*id)).collect();
                    g.alter(made, vec![What::Abilities(Arc::clone(gain))], until);
                }
                if let Some(d) = &self.blocking
                    && let Some(attacker) = g.defined_cards(d, ctx, steps).first().copied()
                {
                    made.iter().for_each(|id| g.enter_blocking(*id, attacker));
                }
                all.extend(made.iter().map(|id| g.obj(*id)));
                made.iter().for_each(|id| g.card_mut(*id).remembered.extend(remembers.iter().copied()));
                if self.remember_source {
                    let source = Target::Card(ctx.source.obj);
                    made.iter().for_each(|id| g.card_mut(*id).remembered.push(source));
                }
                if self.imprint {
                    let made: Vec<_> = made.iter().map(|id| g.obj(*id)).collect();
                    g.imprint(ctx, made);
                }
                if self.remember {
                    let made: Vec<_> = made.iter().map(|id| Target::Card(g.obj(*id))).collect();
                    g.remember(ctx, made);
                }
            }
        }
        g.at_end(&self.at_end, &all, ctx);
        Ok(())
    }
}

impl Act for Incubate {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.times, ctx, steps);
        for p in g.defined_players(&self.who, ctx, steps) {
            for _ in 0..n {
                let counters = vec![(CounterKind::P1P1, g.amount(&self.amount, ctx, steps))];
                let made = g.make_tokens(io, p, vec![(Arc::clone(&self.incubator), p, 1)])?;
                // something can make other tokens as well, which get no counters
                let rules = &self.incubator;
                let (own, more): (Vec<_>, Vec<_>) =
                    made.into_iter().partition(|id| Arc::ptr_eq(&g.card(*id).whole, rules));
                for (made, counters) in [(own, counters), (more, Vec::new())] {
                    let mut how = Arrival { counters, ..Arrival::default() };
                    g.choose_entry(io, &made, &mut how)?;
                    g.move_cards_with(io, &made, Zone::Battlefield, &how)?;
                }
                g.moves_event();
            }
        }
        Ok(())
    }
}

impl Act for Empower {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(&p) = g.defined_players(&self.who, ctx, steps).first() else { return Ok(()) };
        let n = g.amount(&self.amount, ctx, steps);
        let own = |g: &Game| -> Vec<Target> {
            let tokens = g.battlefield.iter().copied().filter(|id| g.card(*id).controller == p && g.card(*id).token);
            let fit = tokens.filter(|id| g.snap(*id).types().has_subtype(&self.subtype));
            fit.map(|id| Target::Card(g.obj(id))).collect()
        };
        if own(g).is_empty() {
            g.enter_tokens(io, &self.walker, p, 1)?;
            g.moves_event();
        }
        let chosen = g.choose_objects(io, p, ctx.source.obj.id, &own(g), (1, 1))?;
        if let Some(Target::Card(o)) = chosen.first() {
            g.add_counters(io, p, o.id, &CounterKind::Loyalty, n)?;
        }
        Ok(())
    }
}

impl Act for Investigate {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for _ in 0..g.amount(&self.amount, ctx, steps) {
            for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
                if self.optional
                    && !g.ask_yes(io, p, Question::May("Investigate".to_owned()), Some(ctx.source.obj.id))?
                {
                    continue;
                }
                g.enter_tokens(io, &self.clue, p, 1)?;
                g.annals.investigated.push(p);
                let first = g.annals.investigated.iter().filter(|q| **q == p).count() == 1;
                let first = first.then_some(crate::watched::Flag::FirstTime);
                g.player_event(forge_cards::TriggerType::Investigated, p, 0, first);
                if self.remember {
                    g.remember(ctx, [Target::Player(p)]);
                }
            }
            g.moves_event();
        }
        Ok(())
    }
}

impl Act for Amass {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(&p) = g.defined_players(&self.who, ctx, steps).first() else { return Ok(()) };
        let n = g.amount(&self.amount, ctx, steps);
        let armies = |g: &Game| -> Vec<CardId> {
            let own = g.battlefield.iter().copied().filter(|id| g.card(*id).controller == p);
            own.filter(|id| g.card(*id).rules.types.has_subtype("Army")).collect()
        };
        if armies(g).is_empty() {
            g.enter_tokens(io, &self.army, p, 1)?;
            g.moves_event();
        }
        let open: Vec<_> = armies(g).into_iter().map(|id| Target::Card(g.obj(id))).collect();
        let chosen = g.choose_objects(io, p, ctx.source.obj.id, &open, (1, 1))?;
        let Some(&Target::Card(army)) = chosen.first() else { return Ok(()) };
        if self.remember {
            g.remember(ctx, [Target::Card(army)]);
        }
        g.add_counters(io, p, army.id, &CounterKind::P1P1, n)?;
        if !g.card(army.id).rules.types.has_subtype(&self.subtype) {
            g.alter(vec![army], vec![What::Types(Arc::clone(&self.change))], Vec::new());
            g.refresh();
        }
        Ok(())
    }
}
