//! What a spell or ability costs once everything that changes costs has had its say.
//! Java: `CostAdjustment` and `ManaCostBeingPaid`.

use std::borrow::Cow;
use std::sync::Arc;

use forge_cards::CoreType;
use forge_cards::mana::{ManaCost, ManaSymbol};

use crate::amounts::{self, Measured};
use crate::decide::Question;
use crate::effects::Io;
use crate::rules::{
    Activated, Amount, Change, Cost, Count, Defined, Extra, Face, Filter, Group, More, Op, Pay, Pip, PriceChange, Prop,
    SaBase, SaFilter, SaProp, Special, SpecialFor, SpendAs, Static, Tag, Times, Zone,
};
use crate::state::{CardId, Ctx, Game, PlayerId, Root, Snap, Step, Target};
use crate::statics::Rule;
use crate::turn::Stop;

/// What is being paid for.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Of<'a> {
    Spell,
    Ability(&'a Activated),
    /// Part of something that is resolving. Nothing changes such costs.
    Effect,
    /// Cumulative upkeep.
    Upkeep,
    /// Something that neither uses the stack nor casts anything, such as turning a card face up. Java:
    /// `AbilityStatic`, which is no activated ability.
    Special(Special),
}

/// A cost together with who pays it, and for what.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bill<'a> {
    pub ctx: &'a Ctx,
    pub payer: PlayerId,
    pub of: Of<'a>,
    /// Its effects with their targets, or `None` while only asking whether it could be paid.
    pub steps: Option<&'a [Step]>,
}

impl<'a> Bill<'a> {
    pub fn source(&self) -> CardId {
        self.ctx.source.obj.id
    }

    /// What the spell or ability targets, as far as that has been chosen.
    pub(crate) fn targets(&self) -> Vec<Target> {
        let steps = self.steps.map(|s| s.iter().flat_map(|s| &s.targets).copied().collect());
        steps.unwrap_or_else(|| self.ctx.targets.clone())
    }

    pub fn is_spell(&self) -> bool {
        matches!(self.of, Of::Spell)
    }

    /// The same, for the same thing with another context.
    pub fn with<'b>(&self, ctx: &'b Ctx) -> Bill<'b>
    where
        'a: 'b,
    {
        Bill { ctx, ..*self }
    }
}

/// Mana that still has to be paid. Symbols keep Forge's order.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Owed {
    /// Two life can be paid instead of each black mana.
    pub life_for_black: bool,
    pub generic: i32,
    pub symbols: Vec<ManaSymbol>,
    /// So much mana of different colors. Java: `ManaCostShard.COLORED_X`.
    pub unlike: i32,
    pub spend_as: SpendAs,
}

impl Owed {
    pub fn new(mana: &ManaCost, x: i32) -> Self {
        let xs = mana.symbols.iter().filter(|s| **s == ManaSymbol::X).count();
        let mut symbols: Vec<_> = mana.symbols.iter().copied().filter(|s| *s != ManaSymbol::X).collect();
        symbols.sort_by_key(|s| s.rank());
        let generic = mana.generic.max(0) + x * i32::try_from(xs).unwrap_or(0);
        Self { life_for_black: false, generic, symbols, unlike: 0, spend_as: SpendAs::default() }
    }

    /// Whether two life pay for it. Java: `payPhyrexian`, and `PayLifeInsteadOf:B` where mana is paid.
    pub fn takes_life(&self, s: ManaSymbol) -> bool {
        let black = s.mana_value() == 1 && s.kinds() & forge_cards::mana::Colors::BLACK.0 != 0;
        // "2 or black" stays as it is, although Java could take life for it too
        s.is_phyrexian() || self.life_for_black && black
    }

    pub fn mana_value(&self) -> i32 {
        self.generic + self.unlike + self.symbols.iter().map(|s| s.mana_value()).sum::<i32>()
    }

    pub fn is_nothing(&self) -> bool {
        self.generic == 0 && self.unlike == 0 && self.symbols.is_empty()
    }

    /// Takes off up to `n` symbols that fit.
    fn take(&mut self, n: &mut i32, fits: impl Fn(ManaSymbol) -> bool) {
        self.symbols.retain(|s| {
            let take = *n > 0 && fits(*s);
            *n -= i32::from(take);
            !take
        });
    }

    /// Java: `decreaseGenericMana`. Generic mana can also be what is left of `{2/W}`.
    pub fn less_generic(&mut self, n: i32) {
        let mut left = n.max(0);
        let taken = left.min(self.generic);
        self.generic -= taken;
        left -= taken;
        let mut pairs = left / 2;
        self.take(&mut pairs, |s| s.mana_value() == 2);
    }

    /// Java: `decreaseShard`. What is not there as such is taken from hybrid symbols.
    pub fn less_symbol(&mut self, symbol: ManaSymbol, n: i32) {
        let mut left = n.max(0);
        self.take(&mut left, |s| s == symbol);
        if symbol.colors().count() != 1 {
            return;
        }
        let of_kind = |s: ManaSymbol| s.colors().intersects(symbol.colors());
        self.take(&mut left, |s| of_kind(s) && s.colors().count() == 2);
        self.take(&mut left, |s| of_kind(s) && s.mana_value() == 2);
        self.take(&mut left, |s| of_kind(s) && s.kinds() & crate::rules::COLORLESS_MANA != 0);
        self.take(&mut left, |s| of_kind(s) && s.is_phyrexian());
    }

    /// Java: `subtractManaCost`.
    fn less(&mut self, mana: &ManaCost) {
        for s in &mana.symbols {
            if self.symbols.contains(s) {
                self.less_symbol(*s, 1);
            } else {
                self.less_generic(s.mana_value());
            }
        }
        self.less_generic(mana.generic);
    }
}

impl Game {
    /// Statics that change costs, in the order Forge collects them: permanents, the stack, effects in
    /// the command zone, and then the card itself if it is somewhere else.
    fn price_changes(&self, bill: &Bill<'_>) -> Vec<(CardId, std::sync::Arc<Static>)> {
        let source = bill.source();
        let on_stack = self.stack.iter().rev().filter_map(|s| s.spell);
        let mut cards: Vec<_> =
            self.battlefield.iter().copied().chain(on_stack).chain(self.cards_in(Zone::Command)).collect();
        if !cards.contains(&source) {
            cards.push(source);
        }
        let mut out = Vec::new();
        // before it is cast, this is about what it would have as a spell
        let ahead = if bill.is_spell() { self.rules_on_stack(source, &bill.ctx.source) } else { None };
        for id in cards {
            // a card can be face down where it is cast from
            let own = if bill.is_spell() { &bill.ctx.source.rules } else { &self.card(id).rules };
            let rules = if id == source { ahead.as_ref().unwrap_or(own) } else { &self.card(id).rules };
            for s in &rules.statics {
                if matches!(&**s, Static::Price(_)) {
                    out.push((id, std::sync::Arc::clone(s)));
                }
            }
        }
        out
    }

    /// Whether something makes this mana ability cost more than it says.
    pub fn mana_costs_more(&self, p: PlayerId, id: CardId, ability: usize) -> bool {
        let Some(a) = self.card(id).rules.activated.get(ability) else { return false };
        let ctx = Ctx { you: p, ..self.ctx(id) };
        let bill = Bill { ctx: &ctx, payer: p, of: Of::Ability(a), steps: None };
        matches!(self.raised(&a.cost, &bill), Cow::Owned(_))
    }

    /// The cost with everything that has to be paid in addition (Java: `adjust(Cost, ...)`).
    pub(crate) fn raised<'c>(&self, cost: &'c Cost, bill: &Bill<'_>) -> Cow<'c, Cost> {
        let mut out = Cow::Borrowed(cost);
        if matches!(bill.of, Of::Effect | Of::Upkeep) {
            return out;
        }
        if bill.is_spell() && self.cast_from(bill) == Zone::Command {
            let generic = self.commander_tax(bill.source());
            out.to_mut().mana.generic += generic;
        }
        for more in &cost.more {
            let extra = match more {
                More::Generic(n) => {
                    let generic = self.amount(n, bill.ctx, bill.steps.unwrap_or_default()).max(0);
                    Cost { mana: ManaCost { generic, symbols: Vec::new() }, ..Cost::default() }
                }
                More::Cost(c) => (**c).clone(),
                More::Modes(costs) => {
                    let mut all = Cost::default();
                    for text in chosen_modes(bill.steps.unwrap_or_default()) {
                        costs.iter().filter(|(t, _)| t == text).for_each(|(_, c)| all.add(c, true));
                    }
                    all
                }
            };
            out.to_mut().add(&extra, true);
        }
        for (id, s) in self.price_changes(bill) {
            let Static::Price(p) = &*s else { continue };
            let Change::More(more, times) = &p.change else { continue };
            if !self.price_applies(id, p, bill, false) {
                continue;
            }
            let n = self.times(id, times, cost, bill);
            if n > 0 {
                crate::seen::worked(p);
                let mut total = more.clone();
                for _ in 1..n {
                    total.add(more, true);
                }
                out.to_mut().add(&total, false);
            }
        }
        out
    }

    /// The mana to pay after reductions (Java: `adjust(ManaCostBeingPaid, ...)`).
    pub(crate) fn owed(&self, cost: &Cost, x: i32, bill: &Bill<'_>) -> Owed {
        let x = match &cost.x {
            Some(amount) => self.amount(amount, bill.ctx, bill.steps.unwrap_or_default()).max(0),
            None => x,
        };
        // Forge's AI pays at least one for such an X
        let x = if cost.x_min > 0 { x.max(1) } else { x };
        let unlike = self.card(bill.source()).rules.colors_of_x;
        let mut owed = match cost.x_kind {
            None if unlike => {
                let xs = cost.mana.symbols.iter().filter(|s| **s == ManaSymbol::X).count();
                Owed { unlike: x * i32::try_from(xs).unwrap_or(0), ..Owed::new(&cost.mana, 0) }
            }
            None => Owed::new(&cost.mana, x),
            Some(kind) => {
                let mut owed = Owed::new(&cost.mana, 0);
                let xs = cost.mana.symbols.iter().filter(|s| **s == ManaSymbol::X).count();
                owed.symbols.extend(std::iter::repeat_n(kind, xs * usize::try_from(x).unwrap_or(0)));
                owed
            }
        };
        if let Some(more) = &cost.times_x {
            owed.generic += more.generic * x;
            (0..x).for_each(|_| owed.symbols.extend(&more.symbols));
            owed.symbols.sort_by_key(|s| s.rank());
        }
        owed.spend_as = self.spend_as(cost, bill);
        owed.life_for_black = self.player(bill.payer).kws.has(crate::rules::Kw::PaysLifeForBlack);
        if let Some((of, less)) = &cost.mana_of {
            let card = self.defined_cards(of, bill.ctx, bill.steps.unwrap_or_default()).first().copied();
            let card = card.and_then(|o| self.known(o));
            let paid = card.as_ref().map_or(0, |c| c.x_paid);
            if let Some(mana) = card.and_then(|c| c.rules.mana_cost.clone()) {
                let more = Owed::new(&mana, if cost.with_x { paid } else { 0 });
                owed.generic += (more.generic - less).max(0);
                owed.symbols.extend(more.symbols);
            }
        }
        if matches!(bill.of, Of::Effect | Of::Upkeep) {
            return owed;
        }
        // Java: the part about power-up in `CostAdjustment.adjust`
        let source = self.card(bill.source());
        if matches!(bill.of, Of::Ability(a) if a.power_up)
            && source.entered_turn == self.turn
            && let Some(mana) = &source.rules.mana_cost
        {
            owed.less(mana);
        }
        let changes = self.price_changes(bill);
        let mut generic = 0;
        for (n, mana) in &cost.less {
            // before there are targets, hope for the best
            let n = match bill.steps {
                None if about_targets(n) => 20,
                Some(steps) if about_targets(n) => {
                    let targets = steps.iter().flat_map(|s| &s.targets).copied().collect();
                    self.amount(n, &Ctx { targets, ..bill.ctx.clone() }, steps).max(0)
                }
                steps => self.amount(n, bill.ctx, steps.unwrap_or_default()).max(0),
            };
            match mana {
                Some(mana) => (0..n).for_each(|_| owed.less(mana)),
                None => generic += n,
            }
        }
        for (id, s) in &changes {
            let Static::Price(p) = &**s else { continue };
            let Change::Less { by, mana, only_colored, least } = &p.change else { continue };
            if !self.price_applies(*id, p, bill, true) {
                continue;
            }
            let n = match by {
                // before there are targets, hope for the best
                Times::Relative(a) if bill.steps.is_none() && about_targets(a) => {
                    let rules = &self.card_of(bill).rules;
                    let aims = |e: &std::sync::Arc<crate::rules::Effect>| e.chain().any(|e| e.target.is_some());
                    let aims = match bill.of {
                        Of::Ability(a) => aims(&a.effect),
                        _ => rules.enchant.is_some() || rules.spell.as_ref().is_some_and(aims),
                    };
                    let modes = |e: &std::sync::Arc<crate::rules::Effect>| matches!(e.op, Op::Charm { .. });
                    if aims || rules.spell.as_ref().is_some_and(modes) { 20 } else { 0 }
                }
                _ => self.times(*id, by, cost, bill),
            };
            crate::seen::worked(p);
            match mana {
                Some(mana) => {
                    generic += mana.generic * n;
                    for s in &mana.symbols {
                        if *only_colored {
                            owed.less_symbol(*s, n);
                        } else {
                            let symbols = vec![*s; usize::try_from(n).unwrap_or(0)];
                            owed.less(&ManaCost { generic: 0, symbols });
                        }
                    }
                }
                None => generic += n.min((owed.mana_value() - least - generic).max(0)).max(0),
            }
        }
        owed.less_generic(generic);
        // Java: `SpellAbility.getPipsToReduce`. Only mana of that color, each time it was paid for
        for (pip, color) in [(Pip::W, "W"), (Pip::U, "U"), (Pip::B, "B"), (Pip::R, "R"), (Pip::G, "G")] {
            let times = if bill.is_spell() { bill.ctx.extras.get(Extra::Reduce(pip)) } else { 0 };
            ManaSymbol::parse(color).iter().for_each(|s| owed.less_symbol(*s, times));
        }
        for (id, s) in &changes {
            if let Static::Price(p) = &**s
                && let Change::AtLeast(n) = p.change
                && self.price_applies(*id, p, bill, false)
            {
                let more = (n - owed.mana_value()).max(0);
                owed.generic += more;
                if more > 0 {
                    crate::seen::worked(p);
                }
            }
        }
        if cost.chosen_only {
            // Java: `SpellAbility.allowsPayingWithShard`, which wants that color itself
            let kinds = self.chosen_colors(bill.ctx);
            let symbol =
                [(1, "W"), (2, "U"), (4, "B"), (8, "R"), (16, "G")].into_iter().find(|(bit, _)| *bit == kinds.0);
            if let Some(symbol) = symbol.and_then(|(_, name)| ManaSymbol::parse(name)) {
                owed.symbols.extend(vec![symbol; usize::try_from(owed.generic).unwrap_or(0)]);
                (owed.generic, owed.spend_as) = (0, SpendAs::default());
            }
        }
        owed
    }

    /// What mana the payer can spend as though it were other mana. Java: `ComputerUtilMana.payManaCost` and
    /// `StaticAbilityManaConvert`.
    fn spend_as(&self, cost: &Cost, bill: &Bill<'_>) -> SpendAs {
        let mut out = cost.spend_as.unwrap_or_default();
        if let Of::Ability(a) = bill.of {
            for b in self.card(bill.source()).rules.borrowed.iter().filter(|b| b.is(a)) {
                out = out.and(b.spend_as.unwrap_or_default());
            }
        }
        let mut apply = |rule: &Rule, ctx: &Ctx| {
            // what a player may agree to is only there once they have, which `cost.spend_as` says
            if let Some((how, optional)) = self.spend_rule(rule, bill, ctx)
                && !(optional && bill.steps.is_some())
            {
                out = out.and(how);
            }
        };
        self.each_law(|rule| matches!(rule, Rule::SpendAs { .. }), |rule, ctx| apply(rule, ctx));
        let source = self.card(bill.source());
        if bill.is_spell() && source.zone != Zone::Stack {
            // the card's own ability works once it is there
            for s in &source.rules.statics {
                if let Static::Law(law) = &**s
                    && law.zones.as_deref() == Some(&[Zone::Stack])
                {
                    apply(&law.rule, &self.ctx(bill.source()));
                }
            }
        }
        out
    }

    /// What a rule says that mana can be spent as, and whether it is up to the player, if it is about this payment.
    fn spend_rule(&self, rule: &Rule, bill: &Bill<'_>, ctx: &Ctx) -> Option<(SpendAs, bool)> {
        let Rule::SpendAs { player, card, abilities, how, optional } = rule else { return None };
        let matches = player.as_ref().is_none_or(|f| self.player_matches(f, bill.payer, ctx))
            && card.as_ref().is_none_or(|f| self.matches(f, &self.card_of(bill), ctx))
            && (abilities.is_empty()
                || !matches!(bill.of, Of::Effect) && abilities.iter().any(|f| self.sa_matches(f, bill, ctx)));
        matches.then_some((*how, *optional))
    }

    /// Asks about each rule that lets a player spend mana as other mana if they want to, for a spell that has just been
    /// cast, and what each of them remembers is that spell. Java: `StaticAbilityManaConvert.checkManaConvert`.
    pub(crate) fn agree_to_spend_as(
        &mut self,
        io: Io<'_, '_>,
        p: PlayerId,
        spell: CardId,
        ctx: &Ctx,
    ) -> Result<Option<SpendAs>, Stop> {
        let bill = Bill { ctx, payer: p, of: Of::Spell, steps: None };
        let mut hosts: Vec<(CardId, SpendAs)> = Vec::new();
        self.each_law(
            |rule| matches!(rule, Rule::SpendAs { optional: true, .. }),
            |rule, host| {
                if let Some((how, _)) = self.spend_rule(rule, &bill, host) {
                    hosts.push((host.source.obj.id, how));
                }
            },
        );
        let mut agreed: Option<SpendAs> = None;
        for (host, how) in hosts {
            self.card_mut(host).remembered.clear();
            if !self.ask_yes(io, p, Question::May("spend mana as any type".to_owned()), Some(spell))? {
                continue;
            }
            let obj = self.obj(spell);
            self.card_mut(host).remembered.push(Target::Card(obj));
            agreed = Some(agreed.unwrap_or_default().and(how));
        }
        Ok(agreed)
    }

    fn times(&self, id: CardId, times: &Times, cost: &Cost, bill: &Bill<'_>) -> i32 {
        let steps = bill.steps.unwrap_or_default();
        match times {
            // what its player has named for a spell
            Times::Fixed(a) if id == bill.source() => {
                self.amount(a, &Ctx { extras: bill.ctx.extras, ..self.ctx(id) }, &[])
            }
            Times::Fixed(a) => self.amount(a, &self.ctx(id), &[]),
            Times::AboutTarget(a) if bill.steps.is_none() => {
                let each = self.stack.iter().map(|item| {
                    let ctx = Ctx { you: bill.payer, targets: vec![item.as_target(self)], ..self.ctx(id) };
                    self.amount(a, &ctx, &[])
                });
                each.max().unwrap_or(0)
            }
            Times::Relative(a) | Times::AboutTarget(a) => {
                let targets = steps.iter().flat_map(|s| &s.targets).copied().collect();
                let ctx = Ctx { x: bill.ctx.x, extras: bill.ctx.extras, targets, you: bill.payer, ..self.ctx(id) };
                self.amount(a, &ctx, steps)
            }
            Times::Affected(a) => {
                let ctx = Ctx { you: self.card(id).controller, ..self.ctx(bill.source()) };
                self.amount(a, &ctx, &[])
            }
            Times::TypesShared(of) => {
                let others = self.defined_cards(of, &self.ctx(id), &[]);
                let others: Vec<_> = others.into_iter().filter_map(|o| self.known(o)).collect();
                let card = self.card_of(bill);
                let shared = |t: &&CoreType| others.iter().any(|c| c.types().is(**t));
                i32::try_from(card.types().core.iter().filter(shared).count()).unwrap_or(0)
            }
            Times::ChosenColors => {
                let chosen = self.chosen_colors(&self.ctx(id)).0;
                (self.card_of(bill).rules.colors.0 & chosen).count_ones() as i32
            }
            Times::Opponents => i32::try_from(self.opponents(bill.payer).len()).unwrap_or(0),
            Times::Targets => i32::try_from(steps.iter().map(|s| s.targets.len()).sum::<usize>()).unwrap_or(0) - 1,
            Times::Modes => i32::try_from(chosen_modes(steps).len()).unwrap_or(0) - 1,
            Times::Symbols(colors) => {
                let card = self.card_of(bill);
                let mana = match bill.of {
                    Of::Spell => card.rules.mana_cost.as_ref(),
                    _ => Some(&cost.mana),
                };
                let of = |s: &&ManaSymbol| s.colors().0 & colors != 0;
                mana.map_or(0, |m| i32::try_from(m.symbols.iter().filter(of).count()).unwrap_or(0))
            }
        }
    }

    /// Java: `checkRequirement`. `hopeful` says what to assume about targets not chosen yet.
    fn price_applies(&self, id: CardId, p: &PriceChange, bill: &Bill<'_>, hopeful: bool) -> bool {
        if !p.zones.is_empty() && !p.zones.contains(&self.card(id).zone) {
            return false;
        }
        match (p.base, bill.of) {
            (SaBase::Spell, Of::Spell) | (SaBase::Any, _) => {}
            (SaBase::Activated, Of::Ability(a)) if !is_planar_roll(a) => {}
            (SaBase::Special, Of::Special(Special::Foretell)) => {}
            _ => return false,
        }
        let mut ctx = self.ctx(id);
        let card = self.card_of(bill);
        if let Of::Ability(a) = bill.of
            && !p.conditions.is_empty()
        {
            let (ability, source) = (std::sync::Arc::new(a.clone()), std::sync::Arc::clone(&card));
            let targets = bill.targets();
            ctx.paying = Some(std::sync::Arc::new(crate::annals::Used { ability, source, by: bill.payer, targets }));
        }
        // nobody knows yet what it will target
        if !hopeful && bill.steps.is_none() && p.sa.iter().any(SaFilter::asks_targets) {
            return false;
        }
        let wish = hopeful && bill.steps.is_none();
        let holds = p.card.as_ref().is_none_or(|f| self.matches(f, &card, &ctx))
            && p.activator.as_ref().is_none_or(|f| self.player_matches(f, bill.payer, &ctx))
            && (p.sa.is_empty() || p.sa.iter().any(|f| wish && f.asks_targets() || self.sa_matches(f, bill, &ctx)))
            && p.from.as_ref().is_none_or(|zones| zones.contains(&self.cast_from(bill)))
            && self.all_hold(&p.conditions, &ctx);
        let not_first = || match p.base {
            SaBase::Special => self.player(bill.payer).foretold > 0,
            _ => self.cast_one_before(p, bill.payer, &ctx),
        };
        if !holds || p.first && not_first() {
            return false;
        }
        let Some((filter, wanted)) = &p.target else { return true };
        let Some(steps) = bill.steps else { return hopeful };
        let hit = steps.iter().flat_map(|s| &s.targets).any(|t| self.target_matches(filter, *t, &ctx));
        hit == *wanted
    }

    /// Whether the player already cast a spell this turn that the change is about.
    fn cast_one_before(&self, p: &PriceChange, player: PlayerId, ctx: &Ctx) -> bool {
        self.cast_this_turn.iter().filter(|s| s.controller == player).any(|s| {
            let aimed = self.aimed_this_turn.iter().find(|(o, _)| *o == s.obj);
            let targets = aimed.map(|(_, targets)| targets.clone()).unwrap_or_default();
            let as_cast = Ctx { targets, ..self.ctx_of(std::sync::Arc::clone(s)) };
            let bill = Bill { ctx: &as_cast, payer: player, of: Of::Spell, steps: None };
            p.card.as_ref().is_none_or(|f| self.matches(f, s, ctx))
                && (p.sa.is_empty() || p.sa.iter().any(|f| self.sa_matches(f, &bill, ctx)))
        })
    }

    /// The card that a bill is about. One that is being cast can show another face than where it is.
    pub(crate) fn card_of(&self, bill: &Bill<'_>) -> Arc<Snap> {
        // what has become something else since is as it was
        let gone = self.card(bill.source()).zone == Zone::Nowhere;
        if bill.is_spell() || gone || !self.is_current(bill.ctx.source.obj) {
            Arc::clone(&bill.ctx.source)
        } else {
            self.snap(bill.source())
        }
    }

    /// Where a spell is cast from, or where the card with an ability is.
    fn cast_from(&self, bill: &Bill<'_>) -> Zone {
        let card = self.card_of(bill);
        card.cast.filter(|_| bill.is_spell()).map_or(card.zone, |c| c.from)
    }

    /// Java: `SpellAbility.isValid`, for something about to be paid for.
    pub(crate) fn sa_matches(&self, f: &SaFilter, bill: &Bill<'_>, ctx: &Ctx) -> bool {
        let base = match f.base {
            SaBase::Any => true,
            SaBase::Spell => bill.is_spell(),
            SaBase::Activated => matches!(bill.of, Of::Ability(a) if !is_planar_roll(a)),
            // Forge looks at the spell even if it is resolving
            SaBase::NotSpell => {
                let resolving = matches!(bill.of, Of::Effect) && bill.ctx.source.zone == Zone::Stack;
                !bill.is_spell() && !resolving
            }
            SaBase::Upkeep => matches!(bill.of, Of::Upkeep),
            SaBase::Special => matches!(bill.of, Of::Special(_)),
        };
        let tag = |t: Tag| matches!(bill.of, Of::Ability(a) if a.tag == t);
        let holds = |p: &SaProp| match p {
            SaProp::Taps => matches!(bill.of, Of::Ability(a) if a.cost.has(&crate::rules::Pay::Tap)),
            SaProp::Boasts => matches!(bill.of, Of::Ability(a) if a.boast),
            SaProp::Other => !matches!((&ctx.root, bill.of), (Some(Root::Activated(this)), Of::Ability(a))
                if std::ptr::eq(Arc::as_ptr(this), a)),
            SaProp::Exhausts => matches!(bill.of, Of::Ability(a) if a.exhaust),
            SaProp::PowersUp => matches!(bill.of, Of::Ability(a) if a.power_up),
            SaProp::ManaAbility => matches!(bill.of, Of::Ability(a) if a.is_mana),
            SaProp::Loyalty => matches!(bill.of, Of::Ability(a) if a.loyalty),
            SaProp::Tag(t) => tag(*t),
            SaProp::Kicked => bill.ctx.extras.times_kicked() > 0,
            SaProp::Paid(extra) => bill.ctx.extras.get(*extra) > 0,
            SaProp::YouControl => bill.payer == ctx.you,
            SaProp::OpponentControls => bill.payer != ctx.you,
            SaProp::ManaValue(cmp, to) => {
                let card = self.card_of(bill);
                cmp.test(crate::chars::mana_value(&card), self.amount(to, ctx, &[]))
            }
            SaProp::CostHas(symbol) => {
                let card = self.card_of(bill);
                let mana = match bill.of {
                    Of::Ability(a) => Some(&a.cost.mana),
                    _ => card.rules.mana_cost.as_ref(),
                };
                mana.is_some_and(|m| m.symbols.contains(symbol))
            }
            SaProp::CastFrom(zone) => self.cast_from(bill) == *zone,
            SaProp::CantPayFor => self.cant_pay_for(bill),
            SaProp::CastFor(alt) => bill.is_spell() && self.card_of(bill).cast.is_some_and(|c| c.alt == Some(*alt)),
            SaProp::Special(what) => {
                let Of::Special(kind) = bill.of else { return false };
                let card = self.card(bill.source());
                match what {
                    SpecialFor::Unlock => matches!(kind, Special::UnlockLeft | Special::UnlockRight),
                    SpecialFor::Foretell => kind == Special::Foretell,
                    SpecialFor::Plot => kind == Special::Plot,
                    SpecialFor::TurnUp => matches!(kind, Special::TurnUp | Special::Unmanifest),
                    SpecialFor::MorphUp => {
                        let disguise = card.whole.ways.iter().any(|w| w.face == Some(Face::Cloaked));
                        kind == Special::TurnUp && !disguise
                    }
                    SpecialFor::ManifestUp => kind == Special::Unmanifest && card.face != Face::Cloaked,
                }
            }
            SaProp::Card(p) => self.prop_holds(p, &self.card_of(bill), ctx),
            SaProp::Targeting(d) => {
                let wanted = self.defined(d, ctx, &[]);
                bill.targets().iter().any(|t| wanted.iter().any(|w| crate::chars::same(*w, *t)))
            }
        };
        (base && f.props.iter().all(|(negated, p)| holds(p) != *negated)) != f.negated
    }

    /// Creatures, and so on, that could be tapped or cards that could be exiled instead of paying mana.
    pub(crate) fn helpers(&self, cost: &Cost, bill: &Bill<'_>) -> Helpers {
        let mut out = Helpers::default();
        if let Some(most) = &cost.waterbend {
            let most = usize::try_from(self.amount(most, bill.ctx, bill.steps.unwrap_or_default())).unwrap_or(0);
            let own = self.battlefield.iter().copied().filter(|id| {
                let c = self.card(*id);
                let fits = c.rules.is(CoreType::Artifact) || c.rules.is(CoreType::Creature);
                c.controller == bill.payer && !c.tapped && fits && (!cost.has(&Pay::Tap) || *id != bill.source())
            });
            let mut own: Vec<_> = own.collect();
            // creatures may have something better to do
            own.sort_by_key(|id| self.card(*id).rules.is(CoreType::Creature));
            own.truncate(most);
            out.water = own;
        }
        // Java: `CostAdjustment.adjust`, for `TapCreaturesForMana$`
        let helped = matches!(bill.of, Of::Ability(a) if a.with_creatures);
        if !bill.is_spell() && !helped {
            return out;
        }
        let pays = self.card_of(bill).rules.pays_with;
        let pays = if helped { crate::rules::PaysWith { convoke: true, ..Default::default() } } else { pays };
        let untapped = |t: CoreType| {
            let own = self.battlefield.iter().copied();
            own.filter(move |id| {
                let c = self.card(*id);
                c.controller == bill.payer && !c.tapped && c.rules.is(t)
            })
            .collect()
        };
        if pays.delve {
            out.exile = self.player(bill.payer).graveyard.iter().copied().filter(|id| *id != bill.source()).collect();
        }
        if pays.convoke {
            out.convoke = untapped(CoreType::Creature);
        }
        if pays.improvise {
            out.improvise = untapped(CoreType::Artifact);
        }
        out
    }
}

#[derive(Debug, Default)]
pub(crate) struct Helpers {
    pub exile: Vec<CardId>,
    pub convoke: Vec<CardId>,
    pub improvise: Vec<CardId>,
    pub water: Vec<CardId>,
}

/// The texts of the modes that were chosen.
fn chosen_modes(steps: &[Step]) -> Vec<&str> {
    let modes = steps.iter().find_map(|s| match &s.effect.op {
        Op::Charm { modes, .. } => Some(modes),
        _ => None,
    });
    let chosen = |m: &std::sync::Arc<crate::rules::Effect>| steps.iter().any(|s| std::sync::Arc::ptr_eq(m, &s.effect));
    modes.into_iter().flatten().filter(|(m, _)| chosen(m)).map(|(_, text)| text.as_str()).collect()
}

/// Whether an amount depends on what is targeted.
fn about_targets(a: &Amount) -> bool {
    match a {
        Amount::Fixed(_) => false,
        Amount::Count(c) => match &**c {
            Count::Of(group, _) => targets_in(group),
            Count::Measured(Measured::Cards(amounts::Group::Of(d), _) | Measured::Players(d, ..)) => is_target(d),
            Count::Measured(Measured::Tally(crate::tallies::Tally::Targets { .. })) => true,
            Count::Compare { a, .. } => about_targets(a),
            _ => false,
        },
        Amount::Math(a, _) => about_targets(a),
    }
}

/// Whether a filter asks for something that depends on what is targeted.
pub(crate) fn waits_for_targets(f: &Filter) -> bool {
    let asks = |p: &Prop| match p {
        Prop::Power(_, a) | Prop::Toughness(_, a) | Prop::ManaValue(_, a) => about_targets(a),
        _ => false,
    };
    f.0.iter().any(|a| a.props.iter().any(|(_, p)| asks(p)))
}

fn targets_in(group: &Group) -> bool {
    match group {
        Group::Defined(d) => is_target(d),
        Group::Where(of, _) => targets_in(of),
        _ => false,
    }
}

fn is_target(d: &Defined) -> bool {
    use Defined as D;
    match d {
        D::Targets | D::AllTargets | D::TargetedCards | D::TargetedPlayers | D::ParentTargets => true,
        D::ControllerOf(d) | D::OwnerOf(d) | D::Now(d) | D::OnlyCards(d) => is_target(d),
        _ => false,
    }
}

/// Props that say something about the source of the filter are fine for spells too.
pub(crate) fn is_plain(p: &Prop) -> bool {
    !matches!(p, Prop::IsYou | Prop::IsOpponent)
}

/// Rolling the planar die is a special action: an `AbilityStatic` in Java, and `SpellAbility.isActivatedAbility` is
/// false for it, so nothing that taxes activated abilities taxes this (Suppression Field, seed 97400, game 79).
fn is_planar_roll(a: &Activated) -> bool {
    a.immediate && matches!(&a.effect.op, Op::Act(act) if act.rolls_planar_die())
}
