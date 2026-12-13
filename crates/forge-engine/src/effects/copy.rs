//! Tokens that are copies of permanents, and permanents that become copies.

use std::sync::Arc;

use forge_cards::script::Layout;
use forge_cards::types::{Kinds, TypeLine, TypeLists};
use forge_cards::{ApiType, CoreType, Supertype};

use super::pump::On;
use super::tokens::Attacked;
use super::{Act, Io};
use crate::at_end::{self, AtEnd};
use crate::continuous::{colors, lost_keywords};
use crate::decide::Question;
use crate::events::Arrival;
use crate::layers::{Memory, What};
use crate::lower::{Aim, Lower, Lowered, Reader, counter_kind};
use crate::rules::{
    AbilityChange, Affected, Amount, CardRules, ColorChange, CounterKind, Defined, Duration, Face, Filter, Gained,
    KwSet, Op, Static, Zone,
};
use crate::state::{Ctx, Game, Obj, Root, Snap, Step, Target};
use crate::turn::Stop;

/// How a copy differs from what it copies. Java: `CardFactory.getCloneStates`.
#[derive(Debug)]
struct Except {
    name: Option<String>,
    colors: Option<ColorChange>,
    non_legendary: bool,
    lose_core: bool,
    lose_unfit_subtypes: bool,
    types: TypeLine,
    creature_types: Option<Vec<String>>,
    power: Option<Amount>,
    toughness: Option<Amount>,
    gain: Gained,
    lose_kws: KwSet,
    lose_named: Vec<String>,
    lists: TypeLists,
}

impl Except {
    fn lower(l: Lower<'_>, r: &Reader<'_>) -> Lowered<Self> {
        let mut types = TypeLine::default();
        for name in r.get("AddTypes").into_iter().flat_map(|v| v.split(" & ")) {
            if l.type_or_color(name).is_none() {
                return Err(r.bad("AddTypes", name));
            }
            types.add(name);
        }
        let mut gain = l.granted(r.get("AddKeywords").unwrap_or_default())?;
        if gain.hidden != KwSet::EMPTY || gain.switches > 0 {
            return Err("value Clone AddKeywords$ HIDDEN".to_owned());
        }
        let names = |key: &str| r.get(key).into_iter().flat_map(|v| v.split(','));
        for name in names("AddTriggers") {
            l.gain_trigger(name, &mut gain.gain)?;
        }
        for name in names("AddAbilities") {
            l.gain_ability(name, &mut gain.gain)?;
        }
        for name in names("AddStaticAbilities") {
            l.gain_static(name, &mut gain.gain)?;
        }
        // whatever uses them has been translated together with them
        if let Some(name) = names("AddSVars").find(|name| l.svar(name).is_none()) {
            return Err(format!("sub-ability {name}"));
        }
        let colors = match (r.get("SetColor"), r.get("AddColors")) {
            (Some(c), _) => Some(ColorChange { colors: colors(c, ",")?, add: false }),
            (None, Some(c)) => Some(ColorChange { colors: colors(c, ",")?, add: true }),
            (None, None) => None,
        };
        let (lose_kws, lose_named) = lost_keywords(r.get("RemoveKeywords"))?;
        Ok(Self {
            name: r.get("NewName").map(str::to_owned),
            colors,
            non_legendary: r.flag("NonLegendary")?,
            lose_core: r.flag("RemoveCardTypes")?,
            lose_unfit_subtypes: r.flag("RemoveSubTypes")?,
            types,
            creature_types: r.get("SetCreatureTypes").map(|v| v.split(' ').map(str::to_owned).collect()),
            power: r.get("SetPower").map(|n| l.amount(n)).transpose()?,
            toughness: r.get("SetToughness").map(|n| l.amount(n)).transpose()?,
            gain: gain.gain,
            lose_kws,
            lose_named,
            lists: l.types.clone(),
        })
    }

    /// The same for every face.
    fn copy_all(&self, original: &CardRules, amount: impl Fn(&Amount) -> i32 + Copy) -> CardRules {
        let faces = original.faces.iter().map(|f| Arc::new(self.copy(f, amount))).collect();
        CardRules { faces, ..self.copy(original, amount) }
    }

    /// What the copy says, if `original` is what it copies.
    fn copy(&self, original: &CardRules, amount: impl Fn(&Amount) -> i32) -> CardRules {
        let mut rules = original.clone();
        if let Some(name) = &self.name {
            let renamed = |text: &str| text.replace(&original.name, name);
            for a in &mut rules.activated {
                let text = renamed(&a.text);
                Arc::make_mut(a).text = text;
            }
            for t in &mut rules.triggers {
                let text = renamed(&t.text);
                Arc::make_mut(t).text = text;
            }
            rules.name.clone_from(name);
        }
        match self.colors {
            Some(ColorChange { colors, add: true }) => rules.colors = rules.colors.union(colors),
            Some(ColorChange { colors, add: false }) => rules.colors = colors,
            None => {}
        }
        let mut types = TypeLine::clone(&rules.types);
        if self.non_legendary {
            types.supertypes.retain(|t| *t != Supertype::Legendary);
        }
        if self.lose_core {
            types.core.clear();
            if self.lose_unfit_subtypes {
                types.drop_unfit_subtypes(&self.lists);
            }
        }
        for t in &self.types.core {
            types.add(t.name());
        }
        for t in &self.types.supertypes {
            types.add(t.name());
        }
        self.types.subtypes.iter().for_each(|t| types.add(t));
        types.core.sort();
        types.supertypes.sort();
        if let Some(list) = &self.creature_types
            && (types.is(CoreType::Creature) || types.is(CoreType::Kindred))
        {
            types.subtypes.retain(|t| !self.lists.kinds(t).has(Kinds::CREATURE));
            list.iter().for_each(|t| types.add(t));
        }
        if types != *rules.types {
            rules.types = Arc::new(types);
        }
        rules.kws = rules.kws.without(self.lose_kws);
        rules.lose_named(|name| self.lose_named.iter().any(|lost| name.starts_with(lost)));
        if rules.sized || rules.is(CoreType::Creature) {
            rules.power = self.power.as_ref().map_or(rules.power, &amount);
            rules.toughness = self.toughness.as_ref().map_or(rules.toughness, &amount);
        }
        // what it defined about itself no longer counts
        rules.statics.retain(|s| match &**s {
            Static::Continuous { affected: Affected::Source(None), modifiers: m, cda: true, .. } => {
                !(self.power.is_some() && m.set_power.is_some()
                    || self.toughness.is_some() && m.set_toughness.is_some()
                    || self.creature_types.is_some() && m.types.as_ref().is_some_and(|t| t.every_creature)
                    || matches!(self.colors, Some(ColorChange { add: false, .. })) && m.colors.is_some())
            }
            _ => true,
        });
        rules.gain(&self.gain);
        rules.complete();
        rules
    }
}

/// What a copy of this would be, and the face it shows. Java keeps the size and colours that
/// something had when it left as if they were printed on it.
///
/// Java: `CardFactory.getCloneStates`. Only tokens that are copies have both sides of what transforms.
fn copied(g: &Game, s: &Snap, token: bool) -> (CardRules, Face) {
    let shown = s.base.face;
    let all = match s.original.layout {
        _ if shown == Face::FaceDown => false,
        Layout::Flip | Layout::Adventure | Layout::Omen | Layout::Prepare | Layout::Split => true,
        Layout::Transform | Layout::Modal => token,
        _ => false,
    };
    let mut rules = CardRules::clone(if all || shown == Face::Bestowed { &s.original } else { &s.base });
    if !all {
        rules =
            CardRules { face: Face::Original, faces: Vec::new(), layout: Layout::Single, mana_value: None, ..rules };
    }
    if !g.is_current(s.obj) {
        let change = |rules: &mut CardRules| {
            (rules.power, rules.toughness) = s.now.own_size;
            rules.colors = s.rules.colors;
        };
        match rules.faces.iter_mut().find(|f| f.face == shown) {
            Some(face) => change(Arc::make_mut(face)),
            None => change(&mut rules),
        }
    }
    let back = all && shown == Face::Backside;
    (rules, if back { Face::Backside } else { Face::Original })
}

/// What is copied is chosen as the effect resolves.
#[derive(Debug)]
struct Choose {
    from: Filter,
    /// Only out of what the effect is about.
    defined: bool,
    chooser: Defined,
    /// As many as they like, with different names.
    different_names: bool,
}

/// Java: `CopyPermanentEffect`.
#[derive(Debug)]
struct CopyTokens {
    of: Defined,
    choose: Option<Choose>,
    /// A card that is not in the game.
    named: Option<Arc<CardRules>>,
    /// One for each of these players, who it attacks if anyone.
    for_each: Option<Defined>,
    ask_each: bool,
    attacking: Option<Attacked>,
    counters: Option<(CounterKind, Amount)>,
    imprint: bool,
    who: Defined,
    amount: Amount,
    except: Except,
    tapped: bool,
    pump: Arc<AbilityChange>,
    pump_until: Duration,
    optional: bool,
    remember: bool,
    at_end: Option<AtEnd>,
}

/// Java: `CloneEffect`.
#[derive(Debug)]
struct Become {
    of: Defined,
    /// One of these is chosen instead.
    choices: Option<(Zone, Filter)>,
    may_choose_none: bool,
    /// It enters tapped.
    tapped: bool,
    what: On,
    except: Except,
    pump: Arc<AbilityChange>,
    pump_until: Duration,
    /// It keeps the ability that does this.
    keeps_ability: bool,
    duration: Duration,
    optional: bool,
    remember: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if !matches!(api, ApiType::CopyPermanent | ApiType::Clone) {
        return Ok(None);
    }
    let pump =
        AbilityChange { gain: l.granted(r.get("PumpKeywords").unwrap_or_default())?.gain, ..AbilityChange::default() };
    let pump_until = match r.get("PumpDuration") {
        None => Duration::Permanent,
        Some("EOT") => Duration::EndOfTurn,
        Some(_) => l.duration_of(r, "PumpDuration")?,
    };
    let except = Except::lower(l, r)?;
    Ok(Some(Op::Act(if api == ApiType::CopyPermanent {
        let populate = r.get("Populate").is_some();
        let choices = match r.get("Choices") {
            Some(f) => Some(l.filter(f)?),
            None if populate => Some(l.filter("Creature.token+YouCtrl")?),
            None => None,
        };
        let choose = match choices {
            None => None,
            Some(from) => Some(Choose {
                from,
                defined: r.get("Defined").is_some(),
                chooser: l.defined_with(r.get("Chooser").unwrap_or("You"), aim.targets)?,
                different_names: r.get("WithDifferentNames").is_some(),
            }),
        };
        // as Java adds it
        r.get("CleanupForEach");
        Arc::new(CopyTokens {
            choose,
            named: match r.get("DefinedName") {
                None => None,
                Some("NamedCard") => return Err("value CopyPermanent DefinedName$ NamedCard".to_owned()),
                Some(name) => Some(l.card(name)?),
            },
            for_each: r.get("ForEach").map(|d| l.defined_with(d, aim.targets)).transpose()?,
            ask_each: r.get("OptionalForEach").is_some(),
            attacking: match r.get("TokenAttacking") {
                // they attack whom they are made for, and with two players there is never anybody like that
                Some("RememberedPlayer & Valid Planeswalker.ControlledBy Remembered")
                    if r.peek("ForEach") == Some("OppNonDefendingPlayer") =>
                {
                    None
                }
                Some(text) if r.peek("ForEach").is_some() => return Err(r.bad("TokenAttacking", text)),
                _ => Attacked::lower(l, r, aim.targets)?,
            },
            counters: match r.get("WithCountersType") {
                None => None,
                Some(kind) => Some((counter_kind(kind)?, l.amount(r.get("WithCountersAmount").unwrap_or("1"))?)),
            },
            imprint: r.get("ImprintTokens").is_some(),
            of: aim.defined_or_targets("Self")?,
            who: l.defined_with(r.get("Controller").unwrap_or("You"), aim.targets)?,
            amount: l.amount(r.get("NumCopies").unwrap_or("1"))?,
            except,
            tapped: r.flag("TokenTapped")?,
            pump: Arc::new(pump),
            pump_until,
            optional: r.flag("Optional")?,
            remember: r.flag("RememberTokens")?,
            at_end: at_end::lower(r)?,
        })
    } else {
        Arc::new(Become {
            of: aim.defined_or_targets("Self")?,
            choices: match r.get("Choices") {
                None => None,
                Some(f) => {
                    let from = r.get("ChoiceZone").map_or(Ok(Zone::Battlefield), crate::lower::zone)?;
                    Some((from, l.filter(f)?))
                }
            },
            may_choose_none: r.get("ChoiceOptional").is_some(),
            tapped: r.get("IntoPlayTapped").is_some(),
            what: match r.get("CloneTarget").map(|t| (t.strip_prefix("Valid "), t)) {
                None => On::These(Defined::Source),
                Some((Some(filter), _)) => On::All(None, l.filter(filter)?),
                Some((None, t)) => On::These(l.defined_with(t, aim.targets)?),
            },
            except,
            pump: Arc::new(pump),
            pump_until,
            keeps_ability: r.flag("GainThisAbility")?,
            duration: match r.get("Duration") {
                None => Duration::Permanent,
                Some(_) => l.duration(r)?,
            },
            optional: r.flag("Optional")?,
            remember: r.flag("RememberCloneOrigin")?,
        })
    })))
}

impl Act for CopyTokens {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let question = Question::May("create a copy".to_owned());
        if self.optional && !g.ask_yes(io, ctx.you, question, Some(ctx.source.obj.id))? {
            return Ok(());
        }
        let n = g.amount(&self.amount, ctx, steps).max(0);
        let mut who = g.defined_players(&self.who, ctx, steps);
        if who.is_empty() {
            who.push(ctx.you);
        }
        let mut tokens = Vec::new();
        for p in who {
            let mut of = match &self.choose {
                None => g.defined(&self.of, ctx, steps),
                Some(choose) => choose.run(g, io, ctx, steps, &self.of)?,
            };
            of.retain(|t| matches!(t, Target::Card(_)));
            let known = of.into_iter().filter_map(|t| if let Target::Card(o) = t { g.known(o) } else { None });
            let of: Vec<_> =
                known.filter(|s| !s.types().is(CoreType::Instant) && !s.types().is(CoreType::Sorcery)).collect();
            let copies = of.iter().map(|s| {
                let (rules, face) = copied(g, s, true);
                (Arc::new(self.except.copy_all(&rules, |a| g.amount(a, ctx, steps))), face)
            });
            let mut copies: Vec<_> = match &self.named {
                Some(rules) => vec![(Arc::new(CardRules::clone(rules)), Face::Original)],
                None => copies.collect(),
            };
            if let Some(d) = &self.for_each {
                let mut wanted = 0;
                for q in g.defined_players(d, ctx, steps) {
                    let question = Question::May(format!("create a copy for {}", g.player(q).name));
                    if !self.ask_each || g.ask_yes(io, ctx.you, question, Some(ctx.source.obj.id))? {
                        wanted += 1;
                    }
                }
                let one = std::mem::take(&mut copies);
                for _ in 0..wanted {
                    copies.extend(one.iter().map(|(rules, face)| (Arc::new(CardRules::clone(rules)), *face)));
                }
            }
            let made = g.make_tokens(io, p, copies.iter().map(|(rules, _)| (Arc::clone(rules), p, n)).collect())?;
            for id in &made {
                let face = copies.iter().find(|(rules, _)| Arc::ptr_eq(rules, &g.card(*id).whole)).map(|(_, f)| *f);
                face.map(|face| g.show_face(*id, face));
            }
            let mut how = Arrival { tapped: self.tapped, ..Arrival::default() };
            if let Some((kind, n)) = &self.counters {
                how.counters.push((kind.clone(), g.amount(n, ctx, steps)));
            }
            if let Some(attacked) = &self.attacking {
                how.attacks = attacked.attacks(g, io, ctx, steps, &made, p)?;
            }
            let moved = g.arrive(io, &made, Zone::Battlefield, how)?;
            if self.imprint {
                g.imprint(ctx, moved.clone());
            }
            if *self.pump != AbilityChange::default()
                && let Some(until) = g.until(self.pump_until, ctx)
            {
                g.alter(moved.clone(), vec![What::Abilities(Arc::clone(&self.pump))], until);
            }
            tokens.extend(&moved);
            if self.remember {
                g.remember(ctx, moved.into_iter().map(Target::Card));
            }
        }
        // Java sets this up even if there was nothing to copy
        g.at_end(&self.at_end, &tokens, ctx);
        Ok(())
    }
}

impl Choose {
    fn run(&self, g: &Game, io: Io<'_, '_>, ctx: &Ctx, steps: &[Step], of: &Defined) -> Result<Vec<Target>, Stop> {
        let p = g.defined_players(&self.chooser, ctx, steps).first().copied().unwrap_or(ctx.you);
        let mut open = if self.defined {
            g.defined(of, ctx, steps)
        } else {
            g.battlefield.iter().map(|id| Target::Card(g.obj(*id))).collect()
        };
        open.retain(|t| g.target_matches(&self.from, *t, ctx));
        let source = ctx.source.obj.id;
        if !self.different_names {
            let least = usize::from(!open.is_empty());
            return g.choose_objects(io, p, source, &open, (least, 1));
        }
        let mut out = Vec::new();
        while !open.is_empty() {
            let Some(Target::Card(o)) = g.choose_objects(io, p, source, &open, (0, 1))?.first().copied() else { break };
            out.push(Target::Card(o));
            let name = g.snap(o.id).rules.name.clone();
            open.retain(|t| matches!(t, Target::Card(c) if g.snap(c.id).rules.name != name));
        }
        Ok(out)
    }
}

impl Act for Become {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(until) = g.until(self.duration, ctx) else { return Ok(()) };
        let first = match &self.choices {
            Some((zone, filter)) => {
                let all = g.clone_choices(*zone, filter, ctx);
                let least = usize::from(!self.may_choose_none && !all.is_empty());
                let source = ctx.source.obj.id;
                g.choose_objects(io, ctx.you, source, &all, (least, 1))?.first().copied()
            }
            None => g.defined(&self.of, ctx, steps).into_iter().find(|t| matches!(t, Target::Card(_))),
        };
        let Some(Target::Card(o)) = first else { return Ok(()) };
        let Some(of) = g.known(o) else { return Ok(()) };
        let host = g.card(ctx.source.obj.id).controller;
        let question = Question::May(format!("copy {}", of.rules.name));
        if self.optional && !g.ask_yes(io, host, question, Some(ctx.source.obj.id))? {
            return Ok(());
        }
        let mut rules = self.except.copy_all(&copied(g, &of, false).0, |a| g.amount(a, ctx, steps));
        let keep = |rules: &mut CardRules| match &ctx.root {
            Some(Root::Activated(a)) if self.keeps_ability => rules.activated.push(Arc::clone(a)),
            Some(Root::Trigger(t)) if self.keeps_ability => rules.triggers.push(Arc::clone(t)),
            _ => {}
        };
        keep(&mut rules);
        rules.faces.iter_mut().for_each(|f| keep(Arc::make_mut(f)));
        let rules = Arc::new(rules);
        let time = g.tick();
        // while it is entering, it is not there yet
        let entering = ctx.attempt.as_deref().and_then(|a| match (&a.what, a.affected) {
            (crate::replace::What::Move { to: Zone::Battlefield, .. }, Target::Card(o)) => Some(o),
            _ => None,
        });
        let cards: Vec<Obj> = match entering {
            Some(o) => vec![o],
            None => self.what.cards(&[Zone::Battlefield], g, ctx, steps),
        };
        for o in cards {
            g.say(|g| format!("{} becomes a copy of {}", g.name(o.id), rules.name));
            let card = g.card_mut(o.id);
            let mut memory = Memory {
                remembered: std::mem::take(&mut card.remembered),
                imprinted: std::mem::take(&mut card.imprinted),
            };
            // Java forgets all of it for good if a card makes a copy of itself out of something
            if o == ctx.source.obj {
                memory = Memory::default();
            }
            g.alter_at(time, vec![o], vec![What::Copy(Arc::clone(&rules), memory)], until.clone());
            if *self.pump != AbilityChange::default()
                && let Some(until) = g.until(self.pump_until, ctx)
            {
                g.alter_at(time, vec![o], vec![What::Abilities(Arc::clone(&self.pump))], until);
            }
            if self.remember {
                g.card_mut(o.id).remembered.push(Target::Card(of.obj));
            }
            g.refresh();
            if entering == Some(o) {
                self.arrives(g, ctx, o, &rules);
                continue;
            }
            if self.tapped {
                g.card_mut(o.id).tapped = true;
            }
            let room = |rules: &CardRules| rules.types.has_subtype("Room");
            if room(&rules) && !room(&g.card(o.id).whole) && g.card(o.id).face == Face::Original {
                // none of its doors has been unlocked. Java: `Card.updateRooms`
                g.show_face(o.id, Face::EmptyRoom);
                g.refresh();
            }
            g.note_worlds(&[o.id]);
        }
        Ok(())
    }
}

impl Become {
    /// From here on it is judged as what it will be, so that what it copies can enter in its own way.
    fn arrives(&self, g: &mut Game, ctx: &mut Ctx, o: Obj, rules: &Arc<CardRules>) {
        let Some(event) = ctx.attempt.as_deref_mut() else { return };
        if let Some(card) = &mut event.card {
            let rules = g.rules_as_it_arrives(o.id, card.controller, rules);
            let card = Arc::make_mut(card);
            card.now = crate::state::Chars::of(&rules);
            card.rules = rules;
        }
        if let crate::replace::What::Move { how, .. } = &mut event.what {
            how.tapped |= self.tapped;
            how.keeps_memory |= self.remember;
        }
    }
}

impl Game {
    /// CR 614.12a: something that enters cannot copy what enters together with it, and what it can copy
    /// is decided by how that looked before.
    fn clone_choices(&self, zone: Zone, filter: &Filter, ctx: &Ctx) -> Vec<Target> {
        let batch = self.open_batch.as_ref().filter(|_| ctx.attempt.is_some() && zone == Zone::Battlefield);
        let then = |o: Obj| match batch {
            Some(b) if !b.there.contains(&o) => None,
            Some(b) => b.field.iter().find(|s| s.obj == o).cloned().or_else(|| self.known(o)),
            None => self.known(o),
        };
        let all = self.cards_in(zone).into_iter().map(|id| self.obj(id));
        let fits = |o: &Obj| then(*o).is_some_and(|s| self.matches(filter, &s, ctx));
        all.filter(fits).map(Target::Card).collect()
    }
}
