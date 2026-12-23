//! Tokens that are copies of permanents, and permanents that become copies.

use std::sync::Arc;

use forge_cards::script::Layout;
use forge_cards::types::{Kinds, TypeLine, TypeLists};
use forge_cards::{ApiType, CoreType, Supertype};

use super::pump::On;
use super::{Act, Io};
use crate::at_end::{self, AtEnd};
use crate::continuous::{colors, lost_keywords};
use crate::decide::{Choice, Question, Wanted};
use crate::events::Arrival;
use crate::layers::{Memory, What};
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader, counter_kind, zone};
use crate::mechanics::Marks;
use crate::replace::Replacement;
use crate::rules::{
    AbilityChange, Affected, Amount, CardRules, ColorChange, CounterKind, Defined, Duration, Enters, Face, Filter,
    Gained, KwSet, Op, Static, Trigger, Zone,
};
use crate::state::{Ctx, Game, Obj, PlayerId, Root, Snap, Step, Target};
use crate::turn::Stop;

/// How a copy differs from what it copies. Java: `CardFactory.getCloneStates`.
#[derive(Debug)]
pub(super) struct Except {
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
    /// Only keywords that the card does not have in any form.
    if_new: bool,
    lose_kws: KwSet,
    lose_named: Vec<String>,
    /// It has no mana cost.
    no_cost: bool,
    /// Not the ability that makes the copy.
    without_this: bool,
    /// With how many loyalty counters a planeswalker enters.
    loyalty: Option<Arc<Replacement>>,
    lists: TypeLists,
}

impl Except {
    pub(super) fn lower(l: Lower<'_>, r: &Reader<'_>) -> Lowered<Self> {
        let mut types = TypeLine::default();
        for name in r.get("AddTypes").into_iter().flat_map(|v| v.split(" & ")) {
            if l.type_or_color(name).is_none() {
                return Err(r.bad("AddTypes", name));
            }
            types.add(name);
        }
        let keywords = r.get("AddKeywords").unwrap_or_default();
        let if_new = keywords.strip_prefix("IfNew ");
        let mut gain = l.granted(if_new.unwrap_or(keywords))?;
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
            (Some(c), _) => Some(ColorChange { colors: colors(c, ",")?, add: false, chosen: false }),
            (None, Some(c)) => Some(ColorChange { colors: colors(c, ",")?, add: true, chosen: false }),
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
            if_new: if_new.is_some(),
            lose_kws,
            lose_named,
            no_cost: r.flag("RemoveCost")?,
            without_this: r.flag("DoesntHaveThisAbility")?,
            loyalty: match r.get("SetLoyalty") {
                None => None,
                Some(n) => Some(Arc::new(l.enters_with_own(CounterKind::Loyalty, l.amount(n)?)?)),
            },
            lists: l.types.clone(),
        })
    }

    /// The amounts that its size can depend on.
    pub(super) fn sizes(&self) -> impl Iterator<Item = &Amount> {
        self.power.iter().chain(&self.toughness)
    }

    /// The same for every face.
    fn copy_all(&self, original: &CardRules, amount: impl Fn(&Amount) -> i32 + Copy) -> CardRules {
        let faces = original.faces.iter().map(|f| Arc::new(self.copy(f, amount))).collect();
        CardRules { faces, ..self.copy(original, amount) }
    }

    /// What the copy says, if `original` is what it copies.
    pub(super) fn copy(&self, original: &CardRules, amount: impl Fn(&Amount) -> i32) -> CardRules {
        let mut rules = original.clone();
        if self.no_cost {
            rules.mana_cost = None;
        }
        if let Some(loyalty) = self.loyalty.as_ref().filter(|_| rules.is(CoreType::Planeswalker)) {
            // the number is not printed but part of what it enters with
            rules.replacements.retain(|r| r.text != loyalty.text);
            rules.replacements.push(Arc::clone(loyalty));
        }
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
            Some(ColorChange { colors, add: true, .. }) => rules.colors = rules.colors.union(colors),
            Some(ColorChange { colors, add: false, .. }) => rules.colors = colors,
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
        // Java: `CardState.addType` does this even if there is nothing to add
        types.drop_unfit_subtypes(&self.lists);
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
        let mut gain = self.gain.clone();
        if self.if_new {
            fn kind(name: &str) -> &str {
                name.split(':').next().unwrap_or_default()
            }
            gain.named.retain(|n| !rules.named.iter().any(|own| kind(&own.name) == kind(&n.name)));
        }
        rules.gain(&gain);
        rules.complete();
        rules
    }
}

/// What a copy of this would be, and the face it shows. Java keeps the size and colours that
/// something had when it left as if they were printed on it.
///
/// Java: `CardFactory.getCloneStates`. Only tokens that are copies have both sides of what transforms.
pub(super) fn copied(g: &Game, s: &Snap, token: bool) -> (CardRules, Face) {
    let shown = s.base.face;
    let all = match s.original.layout {
        _ if shown.is_down() => false,
        Layout::Flip | Layout::Adventure | Layout::Omen | Layout::Vengeance | Layout::Prepare | Layout::Split => true,
        Layout::Transform | Layout::Modal => token,
        _ => false,
    };
    let mut rules = CardRules::clone(if all || shown == Face::Bestowed { &s.original } else { &s.base });
    if !all {
        rules =
            CardRules { face: Face::Original, faces: Vec::new(), layout: Layout::Single, mana_value: None, ..rules };
    }
    rules.triggers.iter_mut().for_each(|t| *t = Trigger::in_copies(t));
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

/// What is copied.
#[derive(Debug)]
enum Original {
    These(Defined),
    /// One of these, which somebody chooses. From a zone if they are not among certain cards.
    Chosen {
        among: Option<Defined>,
        zone: Zone,
        filter: Filter,
        by: Defined,
        optional: bool,
        /// Any number of them, with different names.
        several: bool,
    },
    /// A card that does not have to be in the game.
    Named(Arc<CardRules>),
    /// The card with the name that was chosen.
    ChosenName,
    /// Any creature card there is with this mana value, at random.
    AnyCreature(Amount),
    /// What each player chose for the source (`ChosenMap$` of `ChooseCard`), all of it or only the card at this place.
    /// Java: `Card.getChosenMap`.
    ChosenMap(Option<usize>),
}

/// Whom a new creature attacks if there is an attack going on.
#[derive(Debug)]
enum Attacks {
    Anybody,
    These(Defined),
    /// The player it was made for.
    Each,
}

/// Java: `CopyPermanentEffect`.
#[derive(Debug)]
struct CopyTokens {
    of: Original,
    /// One for each opponent that the source is not attacking, if wanted.
    for_others: bool,
    attacks: Option<Attacks>,
    /// What they do to themselves at the end of every turn.
    end: Option<Arc<Trigger>>,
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
    counters: Option<(CounterKind, Amount)>,
    attached_to: Option<Defined>,
    /// The attacker they enter blocking.
    blocking: Option<Defined>,
    /// What each token remembers.
    remembers: Option<Defined>,
    /// Somebody is named to get them, and not each player that chose something.
    has_controller: bool,
}

/// Java: `CloneEffect`.
#[derive(Debug)]
struct Become {
    of: Original,
    /// Only what is there becomes one.
    zone: Option<Zone>,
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
    /// Not the card that was chosen.
    others: bool,
    /// What it remembers and has imprinted comes back when this ends, although it is its own ability.
    keeps_memory: bool,
    /// The exceptions are only for what was embalmed.
    if_embalmed: bool,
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
        let for_others = match r.get("ForEach") {
            None => false,
            Some("OppNonDefendingPlayer") => true,
            Some(p) => return Err(r.bad("ForEach", p)),
        };
        if for_others && !(r.flag("OptionalForEach")? && r.flag("CleanupForEach")?) {
            return Err("param CopyPermanent ForEach that is not optional".to_owned());
        }
        Arc::new(CopyTokens {
            of: original(l, r, aim)?,
            for_others,
            attacks: match r.get("TokenAttacking") {
                None => None,
                Some("True") => Some(Attacks::Anybody),
                // there are no planeswalkers yet
                Some("RememberedPlayer & Valid Planeswalker.ControlledBy Remembered") if for_others => {
                    Some(Attacks::Each)
                }
                Some(d) if !d.contains('&') => Some(Attacks::These(l.defined_with(d, aim.targets)?)),
                Some(d) => return Err(r.bad("TokenAttacking", d)),
            },
            end: at_end::own_trigger(r)?.map(Arc::new),
            imprint: r.flag("ImprintTokens")?,
            counters: match r.get("WithCountersType") {
                Some(kind) => Some((counter_kind(kind)?, l.amount(r.get("WithCountersAmount").unwrap_or("1"))?)),
                None => None,
            },
            attached_to: r.get("AttachedTo").map(|d| l.defined_with(d, aim.targets)).transpose()?,
            blocking: r.get("TokenBlocking").map(|d| l.defined_with(d, aim.targets)).transpose()?,
            remembers: r.get("TokenRemembered").map(|d| l.defined(d)).transpose()?,
            who: l.defined_with(r.get("Controller").unwrap_or("You"), aim.targets)?,
            has_controller: r.get("Controller").is_some(),
            amount: l.amount(r.get("NumCopies").unwrap_or("1"))?,
            except,
            tapped: r.flag("TokenTapped")?,
            pump: Arc::new(pump),
            pump_until,
            optional: r.flag("Optional")?,
            remember: r.flag("RememberTokens")?,
            at_end: at_end::lower(l, r)?,
        })
    } else {
        // only the script of Forge's AI
        r.get("AiChoiceLogic");
        let of = original(l, r, aim)?;
        if matches!(of, Original::ChosenMap(_)) {
            return Err(r.bad("Defined", "ChosenMap"));
        }
        // the targets are then what becomes a copy
        let aimed = matches!(of, Original::Chosen { .. }) && r.get("ValidTgts").is_some();
        if aimed || r.get("CloneTarget") == Some("Targeted") {
            aim.mark();
        }
        Arc::new(Become {
            of,
            zone: r.get("CloneZone").map(zone).transpose()?,
            tapped: r.get("IntoPlayTapped").is_some(),
            what: match r.get("CloneTarget").map(|t| (t.strip_prefix("Valid "), t)) {
                None if aimed => On::These(Defined::Targets),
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
            others: r.flag("ExcludeChosen")?,
            keeps_memory: r.flag("ImprintRememberedNoCleanup")?,
            if_embalmed: r.flag("Embalm")?,
        })
    })))
}

fn original(l: Lower<'_>, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Original> {
    let populate = r.flag("Populate")?;
    if let Some(text) = r.get("ValidSupportedCopy") {
        // only what is there: one at random
        let value = text.strip_prefix("Creature.cmcEQ").ok_or_else(|| r.bad("ValidSupportedCopy", text))?;
        if !r.flag("RandomCopied")? || r.get("RandomNum").unwrap_or("1") != "1" {
            return Err("param CopyPermanent ValidSupportedCopy".to_owned());
        }
        return Ok(Original::AnyCreature(l.amount(value)?));
    }
    if r.flag("CopyFromChosenName")? {
        return Ok(Original::ChosenName);
    }
    if let Some(name) = r.get("DefinedName") {
        // who is targeted gets it
        aim.mark();
        return Ok(Original::Named(l.card(name)?));
    }
    let Some(filter) = r.get("Choices").or(populate.then_some("Creature.token+YouCtrl")) else {
        if r.get("Defined") == Some("ChosenMap") {
            let index = r.get("ChosenMapIndex").map(|n| n.parse().map_err(|_| r.bad("ChosenMapIndex", n)));
            return Ok(Original::ChosenMap(index.transpose()?));
        }
        return Ok(Original::These(aim.defined_or_targets("Self")?));
    };
    Ok(Original::Chosen {
        among: r.get("Defined").map(|d| l.defined_with(d, aim.targets)).transpose()?,
        zone: r.get("ChoiceZone").map_or(Ok(Zone::Battlefield), zone)?,
        filter: l.filter(filter)?,
        by: r.get("Chooser").map_or(Ok(Defined::You), |d| l.defined_with(d, aim.targets))?,
        optional: r.flag("ChoiceOptional")?,
        several: r.flag("WithDifferentNames")?,
    })
}

/// Something to copy: which it is, if it is in the game, what it says, and the face it shows.
type Found = (Option<Obj>, CardRules, Face);

impl Original {
    /// `token` if the copies are going to be tokens.
    fn find(&self, g: &Game, io: Io<'_, '_>, ctx: &Ctx, steps: &[Step], token: bool) -> Result<Vec<Found>, Stop> {
        let known = |d: &Defined| {
            if *d == Defined::Source {
                // as it was when it had the ability, even if it has died since
                return g.known(ctx.source.obj).into_iter().collect();
            }
            if matches!(d, Defined::TriggerCard | Defined::LastField(_)) {
                // a copy of the card as it was when this triggered, face down if it was
                return g.as_they_were(d, ctx, steps);
            }
            let found = g.defined(d, ctx, steps).into_iter().filter_map(|t| match t {
                Target::Card(o) => g.known(o),
                Target::Player(_) | Target::Ability(_) => None,
            });
            found.collect::<Vec<_>>()
        };
        let found = match self {
            // it depends on the player who gets them, see `chosen_by`
            Self::ChosenMap(_) => return Ok(Vec::new()),
            Self::Named(rules) => return Ok(vec![(None, CardRules::clone(rules), Face::Original)]),
            Self::ChosenName => {
                let card = g.chosen(ctx).names.last().and_then(|n| g.library.find(n).ok());
                return Ok(card.into_iter().map(|c| (None, CardRules::clone(&c), Face::Original)).collect());
            }
            Self::AnyCreature(value) => {
                let value = g.amount(value, ctx, steps);
                let cost = |f: &forge_cards::compile::Face| {
                    f.mana_cost.as_ref().map_or(0, forge_cards::mana::ManaCost::mana_value)
                };
                let mut names = g.library.fronts(|f| f.types.is(CoreType::Creature) && cost(f) == value);
                names.sort_unstable();
                let given = io[g.who_decides(ctx.you)].random_name(g, ctx.you, &names, 0);
                let mut left: Vec<_> = (0..names.len()).collect();
                let mut picked = given.and_then(|i| g.library.find(names[i]).ok());
                while given.is_none() && picked.is_none() && !left.is_empty() {
                    picked = g.library.find(names[left.swap_remove(g.rng.below(left.len()))]).ok();
                }
                return Ok(picked.into_iter().map(|c| (None, CardRules::clone(&c), Face::Original)).collect());
            }
            Self::These(d) => known(d),
            Self::Chosen { among, zone, filter, by, optional, several } => {
                let mut open = match among {
                    Some(d) => known(d),
                    // something that enters: what it can copy is decided by how that looked before
                    None if !token => {
                        g.clone_choices(*zone, filter, ctx).into_iter().filter_map(|o| g.known(o)).collect()
                    }
                    None => g.cards_in(*zone).into_iter().map(|id| g.snap(id)).collect(),
                };
                if token || among.is_some() {
                    open.retain(|s| g.matches(filter, s, ctx));
                }
                let Some(&p) = g.defined_players(by, ctx, steps).first() else { return Ok(Vec::new()) };
                if *several {
                    let mut chosen: Vec<Arc<Snap>> = Vec::new();
                    while !open.is_empty() {
                        let choices: Vec<_> = open.iter().map(|s| Target::Card(s.obj)).collect();
                        let picked = g.choose_objects(io, p, ctx.source.obj.id, &choices, (0, 1))?;
                        let Some(one) = open.iter().find(|s| picked.first() == Some(&Target::Card(s.obj))) else {
                            // Java asks whether that was meant
                            let question = Question::May("choose no more".to_owned());
                            if g.ask_yes(io, p, question, Some(ctx.source.obj.id))? {
                                break;
                            }
                            continue;
                        };
                        let one = Arc::clone(one);
                        open.retain(|s| s.rules.name != one.rules.name);
                        chosen.push(one);
                    }
                    return Ok(chosen
                        .into_iter()
                        .map(|s| {
                            let (rules, face) = copied(g, &s, token);
                            (Some(s.obj), rules, face)
                        })
                        .collect());
                }
                let choices = open.iter().map(|s| Choice::Card(s.obj.id)).collect();
                let question =
                    if token { Question::Find("what to copy".to_owned()) } else { Question::Choose(Wanted::Objects) };
                let min = usize::from(!optional && !open.is_empty());
                let picked = g.ask(io, p, question, Some(ctx.source.obj.id), choices, min, 1)?;
                picked.into_iter().map(|i| Arc::clone(&open[i])).collect()
            }
        };
        let one = |s: Arc<Snap>| {
            let (rules, face) = copied(g, &s, token);
            (Some(s.obj), rules, face)
        };
        Ok(found.into_iter().map(one).collect())
    }
}

/// A copy to make: what it is, the side that it shows, whom it is made for, and what it copies.
type ToMake = (Arc<CardRules>, Face, Option<PlayerId>, Option<Obj>);

/// Gives an ability to the side that a token shows. Java: `Card.addTrigger`, which is about the current state.
fn give(rules: &mut CardRules, face: Face, trigger: &Arc<Trigger>) {
    let side = rules.faces.iter_mut().find(|f| f.face == face && face != Face::Original);
    side.map_or(&mut rules.triggers, |f| &mut Arc::make_mut(f).triggers).push(Arc::clone(trigger));
}

impl Act for CopyTokens {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let question = Question::May("create a copy".to_owned());
        if self.optional && !g.ask_yes(io, ctx.you, question, Some(ctx.source.obj.id))? {
            return Ok(());
        }
        let n = g.amount(&self.amount, ctx, steps).max(0);
        let by_map = matches!(self.of, Original::ChosenMap(_)) && !self.has_controller;
        let mut who = if by_map {
            g.chosen(ctx).by_player.iter().map(|(p, _)| *p).collect()
        } else {
            g.defined_players(&self.who, ctx, steps)
        };
        if who.is_empty() {
            who.push(ctx.you);
        }
        let mut tokens = Vec::new();
        for p in who {
            if by_map && !g.alive().contains(&p) {
                continue;
            }
            let found = match &self.of {
                Original::ChosenMap(index) => {
                    // Java: `host.getChosenMap().get(controller)`
                    let chosen = g.chosen(ctx).by_player.iter().find(|(q, _)| *q == p).map(|(_, cards)| cards.clone());
                    let chosen = chosen.unwrap_or_default();
                    let chosen: Vec<_> = match index {
                        None => chosen,
                        Some(i) => chosen.get(*i).copied().into_iter().collect(),
                    };
                    chosen
                        .into_iter()
                        .filter_map(|o| g.known(o))
                        .map(|s| {
                            let (rules, face) = copied(g, &s, true);
                            (Some(s.obj), rules, face)
                        })
                        .collect()
                }
                of => of.find(g, io, ctx, steps, true)?,
            };
            let mut copies: Vec<ToMake> = Vec::new();
            for (of, rules, face) in found {
                if rules.is(CoreType::Instant) || rules.is(CoreType::Sorcery) {
                    continue;
                }
                let others = if self.for_others {
                    let attacked = g.defender_of(&ctx.source);
                    let mut wanted = Vec::new();
                    for o in g.opponents(ctx.you).into_iter().filter(|o| Some(*o) != attacked) {
                        let question = Question::May(format!("create a copy for {}", g.player(o).name));
                        if g.ask_yes(io, ctx.you, question, Some(ctx.source.obj.id))? {
                            wanted.push(Some(o));
                        }
                    }
                    wanted
                } else {
                    vec![None]
                };
                let mut rules = self.except.copy_all(&rules, |a| g.amount(a, ctx, steps));
                if let (true, Some(Root::Trigger(this))) = (self.except.without_this, &ctx.root) {
                    rules.triggers.retain(|t| !Arc::ptr_eq(t, this));
                }
                if let Some(end) = &self.end {
                    give(&mut rules, face, end);
                }
                // every one is an original of its own, so that the tokens made of it can be told apart
                copies.extend(others.into_iter().map(|other| (Arc::new(rules.clone()), face, other, of)));
            }
            let mut made =
                g.make_tokens(io, p, copies.iter().map(|(rules, ..)| (Arc::clone(rules), p, n)).collect())?;
            let mut how = Arrival { tapped: self.tapped, ..Arrival::default() };
            if let Some((kind, n)) = &self.counters {
                how.counters.push((kind.clone(), g.amount(n, ctx, steps)));
            }
            if let Some(host) = &self.attached_to {
                let host = g.defined_cards(host, ctx, steps).first().copied().filter(|h| g.on_battlefield(*h));
                // CR 303.4i: an Aura that cannot be attached to it is not created
                made.retain(|id| {
                    let rules = Arc::clone(&g.card(*id).rules);
                    let fits = host.filter(|h| g.could_attach(&rules, p, h.id));
                    how.hosts.extend(fits.map(|h| (*id, h.id)));
                    fits.is_some() || !rules.types.has_subtype("Aura")
                });
            }
            // whom each of them was made for
            let mut made_for = Vec::new();
            for id in &made {
                let original = copies.iter().find(|(rules, ..)| Arc::ptr_eq(rules, &g.card(*id).whole));
                let (added, (face, other)) = (
                    original.is_none(),
                    original.map_or((Face::default(), None), |(_, face, other, _)| (*face, *other)),
                );
                g.card_mut(*id).copy_of = original.map(|(.., of)| *of);
                g.show_face(*id, face);
                // what something else adds to them ends with them. Java: `TokenEffectBase.makeTokenTable`
                if let Some(end) = self.end.as_ref().filter(|_| added) {
                    let mut rules = CardRules::clone(&g.card(*id).whole);
                    give(&mut rules, face, end);
                    g.becomes(*id, Arc::new(rules));
                }
                // Java has each remember its player until it is there, which devour counts
                g.card_mut(*id).remembered.extend(other.map(Target::Player));
                made_for.push(other);
            }
            let moved = g.arrive(io, &made, Zone::Battlefield, how)?;
            moved
                .iter()
                .filter(|o| g.is_current(**o))
                .map(|o| o.id)
                .collect::<Vec<_>>()
                .into_iter()
                .for_each(|id| g.share_rules(id));
            if *self.pump != AbilityChange::default()
                && let Some(until) = g.until(self.pump_until, ctx)
            {
                g.alter(moved.clone(), vec![What::Abilities(Arc::clone(&self.pump))], until);
            }
            for (o, made_for) in moved.iter().zip(made_for) {
                // when it has devoured it has forgotten whom to attack
                let devours = g.card(o.id).rules.enters.iter().any(|e| matches!(e, Enters::Devour(..)));
                let made_for = made_for.filter(|_| !devours);
                let whom = match &self.attacks {
                    None => continue,
                    Some(Attacks::Anybody) => None,
                    // the player or a planeswalker of that player
                    Some(Attacks::Each) => {
                        let theirs = |t: &Target| match t {
                            Target::Player(p) => Some(*p) == made_for,
                            Target::Card(o) => Some(g.card(o.id).controller) == made_for,
                            Target::Ability(_) => false,
                        };
                        Some(g.defenders(g.active).into_iter().filter(theirs).collect())
                    }
                    Some(Attacks::These(d)) => Some(g.defined(d, ctx, steps)),
                };
                if !g.on_battlefield(*o) {
                    continue;
                }
                let (rules, controller) = (Arc::clone(&g.card(o.id).rules), g.card(o.id).controller);
                if let Some(defender) = g.attack_on_arrival(io, ctx, &rules, controller, whom)? {
                    g.add_attacker(o.id, defender);
                }
            }
            if let Some(d) = &self.blocking
                && let Some(attacker) = g.defined_cards(d, ctx, steps).first().copied()
            {
                moved.iter().for_each(|o| g.enter_blocking(o.id, attacker));
            }
            tokens.extend(&moved);
            if let Some(d) = &self.remembers {
                let what = g.defined(d, ctx, steps);
                for o in &moved {
                    g.card_mut(o.id).remembered.extend(what.iter().copied());
                }
            }
            if self.imprint {
                let new: Vec<_> = moved.iter().copied().map(Target::Card).collect();
                g.change_memory(ctx, |_, imprinted| imprinted.extend(&new));
            }
            if self.remember {
                g.remember(ctx, moved.into_iter().map(Target::Card));
            }
        }
        // Java sets this up even if there was nothing to copy
        g.at_end(&self.at_end, &tokens, ctx);
        Ok(())
    }
}

impl Act for Become {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(until) = g.until(self.duration, ctx) else { return Ok(()) };
        let Some((of, original, _)) = self.of.find(g, io, ctx, steps, false)?.into_iter().next() else {
            return Ok(());
        };
        let host = g.card(ctx.source.obj.id).controller;
        let question = Question::May(format!("copy {}", original.name));
        if self.optional && !g.ask_yes(io, host, question, Some(ctx.source.obj.id))? {
            return Ok(());
        }
        let mut rules = if self.if_embalmed && !g.card(ctx.source.obj.id).whole.embalmed {
            original.clone()
        } else {
            self.except.copy_all(&original, |a| g.amount(a, ctx, steps))
        };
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
        let mut cards: Vec<Obj> = match entering {
            Some(o) => vec![o],
            None if matches!(&self.what, On::These(d) if super::change_zone::lost_itself(g, ctx, d)) => Vec::new(),
            None => self.what.cards(&[Zone::Battlefield], g, ctx, steps),
        };
        cards.retain(|o| self.zone.is_none_or(|z| g.card(o.id).zone == z) && !(self.others && of == Some(*o)));
        for o in cards {
            g.note(Kind::Other, |s| s.card(o.id).verb("becomes").t(" a copy of ").named(o.id, &rules.name));
            let card = g.card_mut(o.id);
            let mut memory = Memory {
                remembered: std::mem::take(&mut card.remembered),
                imprinted: std::mem::take(&mut card.imprinted),
                host: None,
            };
            // Java forgets all of it for good if a card makes a copy of itself out of something
            if o == ctx.source.obj && !self.keeps_memory {
                memory = Memory::default();
            }
            memory.host = of.map(|of| g.trait_host(of));
            g.alter_at(time, vec![o], vec![What::Copy(Arc::clone(&rules), memory)], until.clone());
            if *self.pump != AbilityChange::default()
                && let Some(until) = g.until(self.pump_until, ctx)
            {
                g.alter_at(time, vec![o], vec![What::Abilities(Arc::clone(&self.pump))], until);
            }
            if self.remember {
                g.card_mut(o.id).remembered.extend(of.map(Target::Card));
            }
            g.refresh();
            if entering == Some(o) {
                // what it has now has not been applied, unless it is a copy of itself. Java: `CardState.copyFrom`
                if of.is_none_or(|of| of.id != o.id) {
                    g.applying.retain(|(id, _)| *id != o.id);
                }
                self.arrives(g, io, ctx, o, &rules)?;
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
    fn arrives(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, o: Obj, rules: &Arc<CardRules>) -> Result<(), Stop> {
        let Some(event) = ctx.attempt.as_deref_mut() else { return Ok(()) };
        let Some(card) = &mut event.card else { return Ok(()) };
        let rules = g.rules_as_it_arrives(o.id, card.controller, rules, None);
        let card = Arc::make_mut(card);
        card.now = crate::state::Chars::of(&rules);
        card.rules = Arc::clone(&rules);
        let you = card.controller;
        let crate::replace::What::Move { how, .. } = &mut event.what else { return Ok(()) };
        how.tapped |= self.tapped;
        how.prepared |= rules.enters.contains(&Enters::Prepared);
        // CR 107.3i: what it copies has no X and no kicker that was paid for the spell. Java:
        // `AbilityUtils.isUnlinkedFromCastSA`
        let entering = g.card_mut(o.id);
        (entering.x_paid, entering.extras) = (0, crate::rules::Extras::default());
        // Java has replacement effects for these, which it finds now
        let marks = how.marks.iter().position(|(id, _)| *id == o.id).map(|i| how.marks.remove(i).1);
        g.choose_entry_of(io, &[o.id], o.id, &rules, marks.unwrap_or_default(), you, how)?;
        let hosted = how.attach_to.is_some() || how.hosts.iter().any(|(c, _)| *c == o.id);
        if let Some(enchant) = &rules.enchant
            && !hosted
            && !rules.is(CoreType::Creature)
        {
            g.choose_host(io, o.id, you, enchant, how)?;
            if let Some((id, p)) = how.enchants.pop() {
                match how.marks.iter_mut().find(|(c, _)| *c == id) {
                    Some((_, marks)) => marks.enchants = Some(p),
                    None => how.marks.push((id, Marks { enchants: Some(p), ..Marks::default() })),
                }
            }
        }
        let own = std::mem::take(&mut how.own_counters);
        how.counters.extend(own.into_iter().map(|(_, kind, n)| (kind, n)));
        Ok(())
    }
}

impl Game {
    /// CR 614.12a: something that enters cannot copy what enters together with it, and what it can copy
    /// is decided by how that looked before.
    fn clone_choices(&self, zone: Zone, filter: &Filter, ctx: &Ctx) -> Vec<Obj> {
        let batch = self.open_batch.as_ref().filter(|_| ctx.attempt.is_some() && zone == Zone::Battlefield);
        let then = |o: Obj| match batch {
            Some(b) if !b.there.contains(&o) => None,
            Some(b) => b.field.iter().find(|s| s.obj == o).cloned().or_else(|| self.known(o)),
            None => self.known(o),
        };
        let all = self.cards_in(zone).into_iter().map(|id| self.obj(id));
        let fits = |o: &Obj| then(*o).is_some_and(|s| self.matches(filter, &s, ctx));
        all.filter(fits).collect()
    }
}
