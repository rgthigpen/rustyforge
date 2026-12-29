//! Making creatures bigger or smaller and giving them keywords for a while.

use std::sync::Arc;

use rf_cards::ApiType;
use rf_cards::mana::Colors;

use super::protect::COLORS;
use super::{Act, Io};
use crate::at_end::{self, AtEnd};
use crate::continuous::fits_player;
use crate::decide::{Choice, Question};
use crate::layers::What;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{
    AbilityChange, Amount, Blocks, Defined, Duration, Filter, Gained, Kw, KwSet, MathOp, Op, SharedKeywords, Zone,
};
use crate::state::{Ctx, Game, Obj, Step, Target};
use crate::turn::Stop;

/// Keywords about a player are translated for each seat.
const MOST_PLAYERS: usize = 8;

#[derive(Debug)]
struct Pump {
    on: On,
    power: Size,
    toughness: Size,
    gain: Arc<AbilityChange>,
    /// One of these instead, which the controller chooses.
    choice: Vec<(String, Arc<AbilityChange>)>,
    /// This many of these instead, at random.
    random: Option<(Amount, Vec<Arc<AbilityChange>>)>,
    /// Landwalk for the land types of these cards, with what that is for each type.
    walks: Option<(Defined, Vec<(String, Gained)>)>,
    /// The one for the type that was chosen by now, which stays that one.
    by_type: Vec<(String, Arc<AbilityChange>)>,
    /// One for each of these players, out of those for every seat.
    by_player: Option<(Defined, Vec<Arc<AbilityChange>>)>,
    /// The one for the colour that was chosen before instead, and without one nothing at all happens.
    by_color: Vec<Arc<AbilityChange>>,
    /// These too, if certain cards have them now.
    shared: Option<SharedKeywords>,
    /// Also whatever else can be a target and shares a colour with one.
    radiance: bool,
    hidden: KwSet,
    switches: usize,
    blocks: Option<Blocks>,
    duration: Duration,
    /// Where they have to be.
    zones: Vec<Zone>,
    remember: bool,
    /// This result of a die is stored on them.
    stores: Option<Amount>,
    at_end: Option<AtEnd>,
    /// The controller can also leave it.
    optional: bool,
}

/// What an effect changes: certain cards, or all that match in certain zones.
#[derive(Debug)]
pub(super) enum On {
    These(Defined),
    All(Option<Defined>, Filter),
}

impl On {
    pub(super) fn cards(&self, zones: &[Zone], g: &Game, ctx: &Ctx, steps: &[Step]) -> Vec<Obj> {
        match self {
            Self::These(what) => {
                let mut cards = g.defined_cards(what, ctx, steps);
                if *what == Defined::Targets {
                    // Java: `getCardsfromTargets` has the cards of abilities too
                    let of = |t: Target| if let Target::Ability(a) = t { Some(a.source) } else { None };
                    cards.extend(g.defined(what, ctx, steps).into_iter().filter_map(of).filter(|o| g.is_current(*o)));
                }
                cards
            }
            Self::All(whose, filter) => {
                let found = zones.iter().flat_map(|z| g.find_of(*z, whose, filter, ctx, steps));
                found.map(|id| g.obj(id)).collect()
            }
        }
    }
}

#[derive(Debug)]
enum Size {
    By(Amount),
    /// What it has, this many times.
    Own(i32),
}

/// Java: `PumpEffect` and `PumpAllEffect`.
pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let on = match api {
        // Java: `SpellAbilityEffect.getCards`
        ApiType::Pump if r.peek("ThisDefinedAndTgts").is_some() => {
            aim.mark();
            r.get("Defined");
            let these = l.defined_with(r.need("ThisDefinedAndTgts")?, aim.targets)?;
            On::These(Defined::All(if aim.targets { vec![these, Defined::Targets] } else { vec![these] }))
        }
        ApiType::Pump => On::These(aim.who("Self")?),
        ApiType::PumpAll => On::All(aim.whose()?, l.filter_by_type(r.need("ValidCards")?)?),
        _ => return Ok(None),
    };
    let size = |key: &str| match r.get(key) {
        Some("Double") if api == ApiType::Pump => Ok(Size::Own(1)),
        Some("Triple") if api == ApiType::Pump => Ok(Size::Own(2)),
        n => l.change(n.unwrap_or("0")).map(Size::By),
    };
    let shared = l.shared_keywords(r, "KW")?;
    let mut random = None;
    if r.get("RandomKeyword").is_some() {
        if shared.is_some() || r.peek("NoRepetition").is_some() {
            return Err(format!("param {api} RandomKeyword with others"));
        }
        let each = r.need("KW")?.split(" & ").map(|name| {
            let one = l.granted(name)?;
            if one.hidden != KwSet::EMPTY || one.switches > 0 {
                return Err(format!("param {api} RandomKeyword {name}"));
            }
            Ok(Arc::new(AbilityChange { gain: one.gain, ..AbilityChange::default() }))
        });
        random = Some((l.amount(r.get("RandomKWNum").unwrap_or("1"))?, each.collect::<Lowered<_>>()?));
    }
    let walks = match r.get("DefinedLandwalk") {
        None => None,
        Some(d) => {
            let types = l.types_to_choose("Land").unwrap_or_default().into_iter();
            let each = types.map(|t| l.granted(&format!("Landwalk:{t}")).map(|g| (t, g.gain)));
            Some((l.defined_with(d, aim.targets)?, each.collect::<Lowered<_>>()?))
        }
    };
    let text = r.get("KW").filter(|_| shared.is_none() && random.is_none()).unwrap_or_default();
    let change = |text: &str| -> Lowered<Arc<AbilityChange>> {
        let gain = l.granted(text)?.gain;
        Ok(Arc::new(AbilityChange { gain, ..AbilityChange::default() }))
    };
    // Java: `PumpEffect` writes what was chosen into the keyword as it resolves
    let (mut by_type, mut by_player, mut by_color, mut plain) = (Vec::new(), None, Vec::new(), text);
    match r.get("DefinedKW") {
        None => {}
        Some("ChosenColor") if api == ApiType::Pump => {
            let of = |color: &&str| change(&text.replace("ChosenColor", color).replace("chosenColor", color));
            by_color = COLORS.iter().map(of).collect::<Lowered<_>>()?;
            plain = "";
        }
        Some("ChosenType") if text.contains("ChosenType") => {
            let lands = l.types_to_choose("Land").unwrap_or_default();
            let one = |t: String| Ok((t.clone(), change(&text.replace("ChosenType", &t))?));
            by_type = lands.into_iter().map(one).collect::<Lowered<_>>()?;
            plain = "";
        }
        Some(d) if text.contains("PlayerUID_ChosenPlayerUID") => {
            let seat = |n: usize| change(&text.replace("ChosenPlayerUID", &n.to_string()));
            by_player = Some((l.defined_with(d, aim.targets)?, (0..MOST_PLAYERS).map(seat).collect::<Lowered<_>>()?));
            plain = "";
        }
        Some(d) => return Err(r.bad("DefinedKW", d)),
    }
    let granted = l.granted(plain)?;
    let mut choice = Vec::new();
    if r.get("KW").is_none() && api == ApiType::Pump {
        for name in r.get("KWChoice").into_iter().flat_map(|v| v.split(',')) {
            let gain = l.granted(name)?.gain;
            choice.push((name.to_owned(), Arc::new(AbilityChange { gain, ..AbilityChange::default() })));
        }
    }
    let zones = crate::lower::zones(r.get("PumpZone").unwrap_or("Battlefield"));
    let pump = Pump {
        on,
        power: size("NumAtt")?,
        toughness: size("NumDef")?,
        gain: Arc::new(AbilityChange { gain: granted.gain, ..AbilityChange::default() }),
        choice,
        random,
        walks,
        by_type,
        by_player,
        by_color,
        shared,
        radiance: r.flag("Radiance")?,
        hidden: granted.hidden,
        switches: granted.switches,
        blocks: if r.flag("CanBlockAny")? {
            Some(Blocks::Any)
        } else {
            r.get("CanBlockAmount").map(|n| l.amount(n)).transpose()?.map(Blocks::More)
        },
        duration: l.duration(r)?,
        zones: zones?,
        remember: r.flag("RememberPumped")?,
        stores: r.get("StoreDieResult").map(|n| l.amount(n)).transpose()?,
        at_end: at_end::lower(l, r)?,
        optional: {
            r.get("OptionQuestion");
            r.flag("Optional")?
        },
    };
    // targets can be players, and so can what was damaged
    let players = |f: &str| ["Player", "Opponent", "You", "Any"].iter().any(|p| f.split(['.', ',']).any(|w| w == *p));
    let for_player = match &pump.on {
        On::These(Defined::Targets) => r.get("ValidTgts").is_some_and(players),
        On::These(d) => d.is_player(),
        On::All(..) => false,
    };
    let about_players = || {
        let mut all = pump.by_player.iter().flat_map(|(_, all)| all).chain([&pump.gain]);
        let chosen = pump.by_type.is_empty() && pump.by_color.is_empty() && pump.choice.is_empty();
        chosen && all.all(|g| fits_player(g))
    };
    if for_player && (!about_players() || pump.hidden != KwSet::EMPTY || pump.switches > 0) {
        return Err(format!("value {api} KW$ for a player"));
    }
    if pump.duration == Duration::Perpetual
        && (pump.hidden != KwSet::EMPTY || pump.switches > 0 || pump.blocks.is_some())
    {
        return Err(format!("value {api} Duration$ Perpetual without a keyword or number"));
    }
    Ok(Some(if for_player { Op::Act(Arc::new(pump)) } else { pump.simplest() }))
}

impl Pump {
    /// The plain form, which players that decide for themselves know more about.
    fn simplest(self) -> Op {
        let Gained { kws, .. } = self.gain.gain;
        let plain = AbilityChange::keywords(kws) == *self.gain
            && self.choice.is_empty()
            && self.by_type.is_empty()
            && self.by_player.is_none()
            && self.by_color.is_empty()
            && self.shared.is_none()
            && self.random.is_none()
            && self.walks.is_none()
            && !self.radiance
            && self.hidden == KwSet::EMPTY
            && self.switches == 0
            && self.blocks.is_none()
            && self.zones[..] == [Zone::Battlefield]
            && !self.remember
            && self.stores.is_none()
            && !self.optional
            && self.at_end.is_none()
            && self.duration != Duration::Perpetual;
        match self {
            Self { on: On::These(what), power: Size::By(power), toughness: Size::By(toughness), duration, .. }
                if plain =>
            {
                Op::Pump { what, power, toughness, kws, duration }
            }
            other => Op::Act(Arc::new(other)),
        }
    }
}

impl Game {
    /// What else shares a colour with the nearest targets and could be one. Java: `CardUtil.getRadiance`.
    fn radiance(&self, ctx: &Ctx, steps: &[Step]) -> Vec<Obj> {
        let aimed = steps.iter().rev().find_map(|s| Some((s, s.effect.target.as_ref()?)));
        let Some((step, spec)) = aimed else { return Vec::new() };
        let targets: Vec<_> = step.targets.iter().filter_map(|t| self.target_card(*t)).collect();
        let colors = targets.iter().fold(Colors::NONE, |all, id| all.union(self.card(*id).rules.colors));
        let you = self.card(ctx.source.obj.id).controller;
        let found = self.find(Zone::Battlefield, &spec.filter, &Ctx { you, ..ctx.clone() }).into_iter();
        let found = found.filter(|id| !targets.contains(id) && self.card(*id).rules.colors.intersects(colors));
        found.map(|id| self.obj(id)).collect()
    }
}

impl Act for Pump {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let Some(until) = g.until(self.duration, ctx) else { return Ok(()) };
        // Java: `getChosenColor` is the first of them
        let color = g.chosen(ctx).colors.map(|c| c.0.trailing_zeros() as usize);
        let by_color = color.and_then(|i| self.by_color.get(i));
        if !self.by_color.is_empty() && by_color.is_none() {
            return Ok(());
        }
        let time = g.tick();
        let affected = self.on.cards(&self.zones, g, ctx, steps);
        let question = || {
            Question::May(format!("change {}", affected.iter().map(|o| g.name(o.id)).collect::<Vec<_>>().join(", ")))
        };
        if self.optional && !g.ask_yes(io, ctx.you, question(), Some(ctx.source.obj.id))? {
            return Ok(());
        }
        let settled = if let Some((who, all)) = &self.by_player {
            let mut change = AbilityChange::clone(&self.gain);
            let them = g.defined_players(who, ctx, steps);
            // Java gives up on everything then, the size included
            if them.is_empty() {
                return Ok(());
            }
            them.iter().filter_map(|p| all.get(usize::from(p.0))).for_each(|c| change.gain.add(c.gain.clone()));
            Some(Arc::new(change))
        } else if self.by_type.is_empty() {
            None
        } else {
            let Some(chosen) = g.chosen(ctx).types.clone() else { return Ok(()) };
            self.by_type.iter().find(|(t, _)| *t == chosen).map(|(_, c)| Arc::clone(c))
        };
        let own_gain = settled.as_ref().unwrap_or(&self.gain);
        if let On::These(what) = &self.on {
            let players = g.defined_players(what, ctx, steps);
            g.alter_players(players, own_gain, until.clone());
        }
        let mut affected = affected;
        if self.radiance {
            affected.extend(g.radiance(ctx, steps));
        }
        let affected: Vec<_> = affected.into_iter().filter(|o| self.zones.contains(&g.card(o.id).zone)).collect();
        let with_shared = self.shared.as_ref().map(|shared| {
            let mut change = AbilityChange::clone(own_gain);
            change.gain.add(g.shared_keywords(shared, ctx));
            Arc::new(change)
        });
        let mut more = None;
        if let Some((d, types)) = &self.walks {
            let lands: Vec<_> = g.as_they_were(d, ctx, steps);
            let change = more.get_or_insert_with(|| AbilityChange::clone(with_shared.as_ref().unwrap_or(own_gain)));
            for (_, gain) in types.iter().filter(|(t, _)| lands.iter().any(|s| s.types().has_subtype(t))) {
                change.gain.add(gain.clone());
            }
        }
        if let Some((n, all)) = &self.random {
            let change = more.get_or_insert_with(|| AbilityChange::clone(own_gain));
            let mut left: Vec<_> = all.iter().collect();
            for _ in 0..g.amount(n, ctx, steps).min(all.len() as i32) {
                // Java: `Aggregates.random` of what is left
                let at = if left.len() > 1 { g.roll("PumpEffect", left.len()) } else { 0 };
                change.gain.add(left.remove(at).gain.clone());
            }
        }
        let more = more.map(Arc::new);
        let mut gain = more.as_ref().or(with_shared.as_ref()).or(by_color).unwrap_or(own_gain);
        if !self.choice.is_empty() && !affected.is_empty() {
            let choices = self.choice.iter().map(|(name, _)| Choice::Text(name.clone())).collect();
            let picked = g.ask(io, ctx.you, Question::Keyword, Some(ctx.source.obj.id), choices, 1, 1)?;
            gain = picked.first().map_or(gain, |i| &self.choice[*i].1);
        }
        let size = |s: &Size, own: i32| match s {
            Size::By(n) => g.amount(n, ctx, steps),
            Size::Own(times) => own * times,
        };
        let sizes: Vec<_> = affected
            .iter()
            .map(|o| g.card(o.id).now)
            .map(|now| (size(&self.power, now.power), size(&self.toughness, now.toughness)))
            .collect();
        let mut shared = Vec::new();
        if **gain != AbilityChange::default() {
            shared.push(What::Abilities(Arc::clone(gain)));
        }
        if self.hidden != KwSet::EMPTY {
            shared.push(What::Hidden(self.hidden));
        }
        shared.extend((0..self.switches).map(|_| What::Switch));
        match &self.blocks {
            Some(Blocks::Any) => shared.push(What::BlocksAny),
            Some(Blocks::More(n)) => shared.push(What::Blocks(g.amount(n, ctx, steps))),
            None => {}
        }
        for (o, (p, t)) in affected.iter().zip(sizes) {
            let mut what = shared.clone();
            if (p, t) != (0, 0) {
                what.push(What::Size(p, t));
            }
            g.alter_at(time, vec![*o], what, until.clone());
        }
        // Java waits for the end even with cards that are somewhere else and get nothing
        let meant = match &self.on {
            On::These(d) => g.defined_cards(d, ctx, steps),
            On::All(..) => affected.clone(),
        };
        if !meant.is_empty() {
            g.at_end(&self.at_end, &meant, ctx);
        }
        if let Some(n) = &self.stores {
            let result = g.amount(n, ctx, steps);
            affected.iter().for_each(|o| g.store_rolls(*o, &[result]));
        }
        if self.remember {
            g.remember(ctx, affected.into_iter().map(Target::Card));
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        let negative = |s: &Size| match s {
            Size::By(Amount::Fixed(n)) => *n < 0,
            Size::By(Amount::Math(_, ops)) => ops.contains(&MathOp::Negate),
            _ => false,
        };
        let flags = self.hidden.union(self.gain.gain.kws);
        matches!(self.on, On::These(_)) && (negative(&self.power) || negative(&self.toughness))
            || [Kw::CantBlock, Kw::CantAttack].iter().any(|k| flags.has(*k))
    }
}
