//! Drawing, discarding, milling and looking at the top of a library.

use std::sync::Arc;

use rf_cards::{ApiType, CoreType};

use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::events::Arrival;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader, zone};
use crate::quirks::Quirk;
use crate::replace::Doing;
use crate::rules::{Amount, CounterKind, Deed, Defined, Filter, Op, Zone};
use crate::state::{CardId, Ctx, Game, Moved, Obj, PlayerId, Root, Step, Target};
use crate::turn::Stop;

/// Java: `DrawEffect`.
#[derive(Debug)]
struct Draw {
    who: Defined,
    amount: Amount,
    up_to: bool,
    remember: bool,
    /// Also what a replacement effect lets somebody draw instead.
    replaced: bool,
    /// Everyone sees what was drawn.
    reveals: bool,
}

/// Java: `DiscardEffect`.
#[derive(Debug)]
struct Discard {
    who: Defined,
    mode: Mode,
    /// The whole hand is shown to everyone, not only looked at by who chooses.
    reveals: bool,
    amount: Option<Amount>,
    filter: Filter,
    optional: bool,
    any_number: bool,
    /// The player can discard one card like this instead.
    unless: Option<Filter>,
    /// Only so many cards are revealed, which the player picks.
    reveal: Option<Amount>,
    remember: bool,
    remember_players: bool,
}

#[derive(Debug)]
enum Mode {
    /// The player who discards chooses.
    Theirs,
    /// You choose, seeing the hand or not.
    Yours,
    /// The first of these players chooses.
    Others(Defined),
    Random,
    Hand,
    Matching,
    Defined(Defined),
}

/// Java: `MillEffect`.
#[derive(Debug)]
struct Mill {
    who: Defined,
    amount: Amount,
    to: Zone,
    optional: bool,
    remember: bool,
    imprint: bool,
    forget_others: bool,
}

/// Java: `ScryEffect` and `SurveilEffect`.
#[derive(Debug)]
struct LookAtTop {
    who: Defined,
    amount: Amount,
    optional: bool,
    surveil: bool,
    remember_moved: bool,
    remember_kept: bool,
}

/// Java: `ExploreEffect`.
#[derive(Debug)]
struct Explore {
    what: Defined,
    amount: Amount,
}

/// Java: `SeekEffect`.
#[derive(Debug)]
struct Seek {
    who: Defined,
    kinds: Vec<Filter>,
    amount: Amount,
    among: Option<Defined>,
    remember: bool,
    imprint: bool,
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let amount = |key: &str| l.amount(r.get(key).unwrap_or("1"));
    Ok(Some(match api {
        ApiType::Draw => {
            let who = aim.defined_first("You")?;
            let amount = amount("NumCards")?;
            // whoever draws is asked, whatever this says
            let optional = r.get("OptionalDecider").is_some();
            let up_to = r.flag("Upto")?;
            let (remember, replaced) = match r.get("RememberDrawn") {
                None => (false, false),
                Some("True") => (true, false),
                Some("AllReplaced") => (true, true),
                Some(v) => return Err(r.bad("RememberDrawn", v)),
            };
            let reveals = r.get("Reveal").is_some();
            if optional || up_to || remember || reveals {
                let draw = Draw { who, amount, up_to, remember, replaced, reveals };
                if optional || up_to { Op::Act(Arc::new(Optional(draw))) } else { Op::Act(Arc::new(draw)) }
            } else {
                Op::Draw { who, amount }
            }
        }
        ApiType::Discard => Op::Act(Arc::new(discard(l, r, aim)?)),
        ApiType::Mill => {
            r.get("ShowMilledCards");
            Op::Act(Arc::new(Mill {
                who: aim.targets_first("You")?,
                amount: amount("NumCards")?,
                to: r.get("Destination").map_or(Ok(Zone::Graveyard), zone)?,
                optional: r.flag("Optional")?,
                remember: r.flag("RememberMilled")?,
                imprint: r.flag("Imprint")?,
                forget_others: r.flag("ForgetOtherRemembered")?,
            }))
        }
        ApiType::Scry | ApiType::Surveil => {
            let surveil = api == ApiType::Surveil;
            Op::Act(Arc::new(LookAtTop {
                who: aim.targets_first("You")?,
                amount: amount(if surveil { "Amount" } else { "ScryNum" })?,
                optional: r.flag("Optional")?,
                surveil,
                remember_moved: surveil && r.flag("RememberMoved")?,
                remember_kept: surveil && r.flag("RememberKept")?,
            }))
        }
        ApiType::Explore => Op::Act(Arc::new(Explore { what: aim.targets_first("Self")?, amount: amount("Num")? })),
        ApiType::Seek => {
            let kinds = match (r.get("Types"), r.get("Type")) {
                (Some(list), _) => list.split(',').map(|f| l.filter(f)).collect::<Lowered<_>>()?,
                (None, kind) => vec![l.filter(kind.unwrap_or("Card"))?],
            };
            Op::Act(Arc::new(Seek {
                who: aim.targets_first("You")?,
                kinds,
                amount: amount("Num")?,
                among: r.get("DefinedCards").map(|d| l.defined(d)).transpose()?,
                remember: r.flag("RememberFound")?,
                imprint: r.flag("ImprintFound")?,
            }))
        }
        _ => return Ok(None),
    }))
}

fn discard(l: Lower<'_>, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Discard> {
    let mode = match r.need("Mode")? {
        "TgtChoose" => Mode::Theirs,
        "RevealYouChoose" | "LookYouChoose" | "YouChoose" => Mode::Yours,
        "RevealTgtChoose" => Mode::Others(Defined::Targets),
        "Random" => Mode::Random,
        "Hand" => Mode::Hand,
        "RevealDiscardAll" => Mode::Matching,
        "Defined" => Mode::Defined(l.defined(r.need("DefinedCards")?)?),
        m => return Err(r.bad("Mode", m)),
    };
    let reveals = matches!(r.peek("Mode"), Some("RevealYouChoose" | "RevealTgtChoose" | "RevealDiscardAll"));
    let who = if matches!(mode, Mode::Others(_)) { aim.defined_first("You")? } else { aim.targets_first("You")? };
    r.get("DiscardMessage");
    Ok(Discard {
        who,
        mode,
        reveals,
        amount: r.get("NumCards").map(|n| l.amount(n)).transpose()?,
        filter: l.filter(r.get("DiscardValid").unwrap_or("Card"))?,
        optional: r.flag("Optional")?,
        any_number: r.flag("AnyNumber")?,
        unless: r.get("UnlessType").map(|f| l.filter(f)).transpose()?,
        reveal: r.get("RevealNumber").map(|n| l.amount(n)).transpose()?,
        remember: r.flag("RememberDiscarded")?,
        remember_players: r.flag("RememberDiscardingPlayers")?,
    })
}

fn choices(ids: &[CardId]) -> Vec<Choice> {
    ids.iter().copied().map(Choice::Card).collect()
}

fn size(g: &Game, n: &Amount, ctx: &Ctx, steps: &[Step]) -> usize {
    usize::try_from(g.amount(n, ctx, steps)).unwrap_or(0)
}

/// A draw that each player can decline.
#[derive(Debug)]
struct Optional(Draw);

impl Act for Optional {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        self.0.draw(g, io, ctx, steps, true)
    }
}

impl Act for Draw {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        self.draw(g, io, ctx, steps, false)
    }
}

impl Draw {
    fn draw(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step], optional: bool) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let n = g.amount(&self.amount, ctx, steps);
        let each = g.defined_players_each_time(&self.who, ctx, steps);
        for p in g.defined_players(&self.who, ctx, steps) {
            let mut n = n * each.iter().filter(|q| **q == p).count() as i32;
            if optional && !self.up_to && g.can_draw(p, n) < n {
                continue;
            }
            if optional && !g.ask_yes(io, p, Question::May(format!("draw {n}")), source)? {
                continue;
            }
            if self.up_to {
                n = g.can_draw(p, n);
            }
            if n <= 0 {
                continue;
            }
            if self.up_to {
                let choices = (0..=n).map(Choice::Number).collect();
                n = g.ask(io, p, Question::DrawUpTo, source, choices, 1, 1)?.first().map_or(0, |i| *i as i32);
            }
            let before = if self.replaced { g.drawn_anyway.replace(Vec::new()) } else { None };
            let mut drawn = g.draw(io, p, n)?;
            if self.replaced {
                drawn = std::mem::replace(&mut g.drawn_anyway, before).unwrap_or_default();
            }
            if self.reveals {
                g.show_everyone(p, &drawn.iter().map(|o| o.id).collect::<Vec<_>>());
            }
            if self.remember {
                g.remember(ctx, drawn.into_iter().map(Target::Card));
            }
        }
        Ok(())
    }
}

impl Act for Discard {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let mut discards = Vec::new();
        for p in g.defined_players(&self.who, ctx, steps) {
            if let Some(cards) = self.choose(g, io, ctx, steps, p, source)? {
                let cards = g.in_graveyard_order(io, &cards);
                discards.push((p, cards));
            }
        }
        if self.remember_players {
            g.remember(ctx, discards.iter().map(|(p, _)| Target::Player(*p)).collect::<Vec<_>>());
        }
        // Forge keeps them in a map, so not in turn order
        discards.sort_by_key(|(p, _)| *p);
        // Java does not call it an effect if a special action does it, as with Circling Vultures
        let special = matches!(&ctx.root, Some(Root::Activated(a)) if a.immediate);
        for (p, cards) in discards {
            g.discards_at_random = matches!(self.mode, Mode::Random);
            let gone = g.discard_as(io, Some(p), &cards, (!special).then_some(ctx.you));
            g.discards_at_random = false;
            let gone = gone?;
            if self.remember {
                g.remember(ctx, gone.into_iter().map(Target::Card));
            }
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Discard {
    /// What this player discards, or `None` if it does not concern them at all.
    fn choose(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &Ctx,
        steps: &[Step],
        p: PlayerId,
        source: Option<CardId>,
    ) -> Result<Option<Vec<CardId>>, Stop> {
        let mut hand = g.player(p).hand.clone();
        // an empty hand can still be discarded, and a hand is shown anyway, which nobody has to decide
        if g.cant_discard(p, ctx.you) && !(matches!(self.mode, Mode::Hand) && hand.is_empty()) {
            if let Some(shown) = &self.reveal {
                let n = size(g, shown, ctx, steps).min(hand.len());
                let shown = g.ask_cards(io, p, Question::Reveal, source, choices(&hand), n, n)?;
                g.reveal_cards(&shown);
            }
            return Ok(None);
        }
        let n = self.amount.as_ref().map_or(1, |n| size(g, n, ctx, steps).min(hand.len()));
        let may = |text: &str| Question::May(text.to_owned());
        let matching = |g: &Game, ids: &[CardId]| {
            let fits = |id: &CardId| g.matches(&self.filter, &g.snap(*id), ctx);
            ids.iter().copied().filter(fits).collect::<Vec<_>>()
        };
        let chooser = match &self.mode {
            Mode::Defined(d) => {
                if self.optional && !g.ask_yes(io, p, may("discard that"), source)? {
                    return Ok(None);
                }
                let cards = g.defined_cards(d, ctx, steps).into_iter().map(|o| o.id);
                return Ok(Some(cards.filter(|id| g.card(*id).zone == Zone::Hand).collect()));
            }
            Mode::Hand => {
                if self.optional && !g.ask_yes(io, p, may("discard your hand"), source)? {
                    return Ok(None);
                }
                return Ok(Some(hand));
            }
            Mode::Random => {
                if self.optional && !g.ask_yes(io, p, may("discard at random"), source)? {
                    return Ok(None);
                }
                let cards = matching(g, &hand);
                return Ok(Some(g.at_random(io, p, &cards, n)));
            }
            Mode::Matching => return Ok((!hand.is_empty()).then(|| matching(g, &hand))),
            Mode::Theirs => p,
            Mode::Yours => ctx.you,
            Mode::Others(d) => match g.defined_players(d, ctx, steps).first() {
                Some(p) => *p,
                None => return Ok(None),
            },
        };
        if matches!(self.mode, Mode::Yours | Mode::Others(_)) {
            if self.reveals {
                g.reveal_cards(&hand);
            } else {
                g.look_at(chooser, &hand);
            }
        }
        if let (Mode::Theirs, Some(unless)) = (&self.mode, &self.unless) {
            let instead: Vec<_> = hand.iter().copied().filter(|id| g.matches(unless, &g.snap(*id), ctx)).collect();
            if n > 1 && !instead.is_empty() && g.ask_yes(io, p, Question::DiscardInstead, source)? {
                return g.ask_cards(io, p, Question::Discard, source, choices(&instead), 1, 1).map(Some);
            }
            return g.ask_cards(io, p, Question::Discard, source, choices(&hand), n, n).map(Some);
        }
        if hand.is_empty() {
            return Ok(None);
        }
        if let Some(shown) = &self.reveal {
            let n = size(g, shown, ctx, steps).min(hand.len());
            hand = g.ask_cards(io, p, Question::Reveal, source, choices(&hand), n, n)?;
            g.reveal_cards(&hand);
        }
        let open = matching(g, &hand);
        let max = if self.any_number { open.len() } else { n.min(open.len()) };
        let min = if self.any_number || self.optional { 0 } else { max };
        let cards = g.ask_cards(io, chooser, Question::Discard, source, choices(&open), min, max)?;
        Ok((!cards.is_empty()).then_some(cards))
    }
}

impl Act for Mill {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = size(g, &self.amount, ctx, steps);
        if n == 0 {
            return Ok(());
        }
        if self.forget_others {
            g.change_memory(ctx, |remembered, _| remembered.clear());
        }
        let mut players = g.defined_players(&self.who, ctx, steps);
        if self.optional {
            let mut willing = Vec::new();
            for p in players {
                // CR 701.13b: nobody can choose to mill more than there is
                let question = Question::May(format!("mill {n}"));
                if n <= g.player(p).library.len() && g.ask_yes(io, p, question, Some(ctx.source.obj.id))? {
                    willing.push(p);
                }
            }
            players = willing;
        }
        let mut milled = Vec::new();
        for p in players {
            let mut n = n;
            if self.to == Zone::Graveyard {
                let Some(now) = g.does(io, Target::Player(p), Doing::Mill, n as i32)? else { continue };
                n = usize::try_from(now).unwrap_or(0);
            }
            let mut top: Vec<_> = g.player(p).library.iter().take(n).copied().collect();
            if self.to == Zone::Graveyard {
                top = g.in_graveyard_order(io, &top);
            }
            let how = Arrival { how: Some(Moved::Milled), ..Arrival::default() };
            let now = g.move_cards_with(io, &top, self.to, &how)?;
            if self.to == Zone::Graveyard {
                let ids: Vec<_> = now.iter().map(|o| o.id).collect();
                g.said_mill(p, &ids);
            }
            let cards: Vec<_> = now.iter().map(|o| g.snap(o.id)).collect();
            g.mills_event(p, &cards);
            milled.extend(now);
        }
        let cards: Vec<_> = milled.iter().map(|o| g.snap(o.id)).collect();
        if let Some(first) = cards.first() {
            let (owner, n) = (first.owner, cards.len() as i32);
            g.deed_event(Deed::MillAll, owner, cards, n);
        }
        if self.remember {
            g.remember(ctx, milled.iter().copied().map(Target::Card).collect::<Vec<_>>());
        }
        if self.imprint {
            g.imprint(ctx, milled);
        }
        Ok(())
    }

    fn is_harmful(&self) -> bool {
        true
    }
}

impl Act for LookAtTop {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = Some(ctx.source.obj.id);
        let n = size(g, &self.amount, ctx, steps);
        let name = if self.surveil { "surveil" } else { "scry" };
        // CR 701.22b: nothing at all happens then
        if n == 0 {
            return Ok(());
        }
        let mut players = Vec::new();
        // Java: `SpellAbilityEffect.getPlayers`
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            if !self.optional || g.ask_yes(io, p, Question::May(name.to_owned()), source)? {
                players.push(p);
            }
        }
        let mut sizes = Vec::new();
        for p in players {
            let (more, sources) = if self.surveil { g.odd_sum(Quirk::SurveilsMore, p) } else { (0, 0) };
            let mut n = n;
            for _ in 0..sources {
                if g.ask_yes(io, p, Question::May("look at more cards".to_owned()), source)? {
                    n += usize::try_from(more / sources).unwrap_or(0);
                }
            }
            let now = if self.surveil { Some(n as i32) } else { g.does(io, Target::Player(p), Doing::Scry, n as i32)? };
            sizes.extend(now.filter(|n| *n > 0).map(|n| (p, usize::try_from(n).unwrap_or(0))));
        }
        for (p, n) in sizes {
            let top: Vec<_> = g.player(p).library.iter().take(n).copied().collect();
            g.look_at(p, &top);
            let question = if self.surveil { Question::Surveil } else { Question::ScryBottom };
            let away = g.ask_cards(io, p, question, source, choices(&top), 0, top.len())?;
            let mut kept: Vec<_> = top.iter().copied().filter(|id| !away.contains(id)).collect();
            if kept.len() > 1 {
                kept = g.ask_cards(io, p, Question::ScryTop, source, choices(&kept), kept.len(), kept.len())?;
            }
            // what stays goes back first card last
            let stay: Vec<_> = kept.iter().rev().copied().collect();
            if self.surveil {
                let how = Arrival { how: Some(Moved::Surveilled), ..Arrival::default() };
                let moved = g.move_cards_with(io, &away, Zone::Graveyard, &how)?;
                if self.remember_moved {
                    g.remember(ctx, moved.into_iter().map(Target::Card));
                }
                g.move_cards(io, &stay, Zone::Library)?;
                if self.remember_kept {
                    let kept: Vec<_> = stay.iter().map(|id| Target::Card(g.obj(*id))).collect();
                    g.remember(ctx, kept);
                }
                g.deed_event(Deed::Surveil, p, Vec::new(), 0);
                g.player_mut(p).surveilled += 1;
            } else {
                g.move_cards(io, &stay, Zone::Library)?;
                g.move_cards_with(io, &away, Zone::Library, &Arrival { position: -1, ..Arrival::default() })?;
                g.player_mut(p).scried += 1;
                g.scry_event(p, top.len() as i32, away.len() as i32);
            }
            g.note(Kind::Other, |s| {
                let mut said = s.player(p).verb(if self.surveil { "surveils" } else { "scries" }).text(format!(" {n}"));
                let mut sep = ": ";
                if !stay.is_empty() {
                    said = said.t(sep).text(format!("{} on top", stay.len()));
                    sep = ", ";
                }
                if !away.is_empty() {
                    said = said.t(sep);
                    said = if self.surveil {
                        said.cards(&away).t(" into the graveyard")
                    } else {
                        said.text(format!("{} on the bottom", away.len()))
                    };
                }
                said
            });
        }
        Ok(())
    }
}

impl Game {
    /// A player scries, outside of any effect. Java: `GameAction.scry`, as the mulligan uses it.
    pub(crate) fn scry_now(&mut self, io: Io<'_, '_>, p: PlayerId, n: i32) -> Result<(), Stop> {
        let Some(n) = self.does(io, Target::Player(p), Doing::Scry, n)?.filter(|n| *n > 0) else {
            return Ok(());
        };
        let top: Vec<_> = self.player(p).library.iter().take(usize::try_from(n).unwrap_or(0)).copied().collect();
        self.look_at(p, &top);
        let away = self.ask_cards(io, p, Question::ScryBottom, None, choices(&top), 0, top.len())?;
        let mut kept: Vec<_> = top.iter().copied().filter(|id| !away.contains(id)).collect();
        if kept.len() > 1 {
            kept = self.ask_cards(io, p, Question::ScryTop, None, choices(&kept), kept.len(), kept.len())?;
        }
        let stay: Vec<_> = kept.iter().rev().copied().collect();
        self.move_cards(io, &stay, Zone::Library)?;
        self.move_cards_with(io, &away, Zone::Library, &Arrival { position: -1, ..Arrival::default() })?;
        self.player_mut(p).scried += 1;
        self.scry_event(p, top.len() as i32, away.len() as i32);
        self.note(Kind::Other, |s| {
            let mut said = s.player(p).verb("scries").text(format!(" {}", top.len()));
            let mut sep = ": ";
            if !stay.is_empty() {
                said = said.t(sep).text(format!("{} on top", stay.len()));
                sep = ", ";
            }
            if !away.is_empty() {
                said = said.t(sep).text(format!("{} on the bottom", away.len()));
            }
            said
        });
        Ok(())
    }
}

impl Act for Explore {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = g.amount(&self.amount, ctx, steps);
        let mut explorers: Vec<(PlayerId, Obj)> = Vec::new();
        for t in g.defined(&self.what, ctx, steps) {
            // it explores even if it is gone
            if let Target::Card(o) = t
                && let Some(card) = g.known(o)
                && !explorers.iter().any(|(_, e)| *e == o)
            {
                explorers.push((card.controller, o));
            }
        }
        let order = g.alive();
        explorers.sort_by_key(|(p, _)| order.iter().position(|q| p == q));
        for (p, o) in explorers {
            for _ in 0..n {
                if g.does(io, Target::Card(o), Doing::Explore, 1)?.is_none() {
                    continue;
                }
                let top = g.player(p).library.first().copied();
                let land = top.is_some_and(|id| g.card(id).rules.is(CoreType::Land));
                if let Some(id) = top {
                    g.note(Kind::Other, |s| s.card(o.id).verb("explores").t(" and reveals ").real(id));
                    g.reveal_cards(&[id]);
                    if land {
                        g.move_cards(io, &[id], Zone::Hand)?;
                    } else {
                        let question = Question::May(format!("put {} into the graveyard", g.name(id)));
                        if g.ask_yes(io, p, question, Some(ctx.source.obj.id))? {
                            g.move_cards(io, &[id], Zone::Graveyard)?;
                        }
                    }
                }
                if !land && g.on_battlefield(o) {
                    g.add_counters(io, ctx.you, o.id, &CounterKind::P1P1, 1)?;
                    g.refresh();
                }
                if let Some(explorer) = g.known(o) {
                    let found = top.map(|id| g.snap(id));
                    g.explore_event(&explorer, found);
                }
            }
        }
        Ok(())
    }
}

impl Act for Seek {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let n = size(g, &self.amount, ctx, steps);
        for p in g.defined_players(&self.who, ctx, steps) {
            let mut sought = Vec::new();
            for kind in &self.kinds {
                let mut pool = match &self.among {
                    Some(d) => g.defined_cards(d, ctx, steps).into_iter().map(|o| o.id).collect(),
                    None => g.player(p).library.clone(),
                };
                pool.retain(|id| g.matches(kind, &g.snap(*id), ctx));
                let found = g.at_random(io, p, &pool, n);
                sought.extend(g.move_cards(io, &found, Zone::Hand)?);
            }
            let cards: Vec<_> = sought.iter().map(|o| g.snap(o.id)).collect();
            if !cards.is_empty() {
                g.deed_event(Deed::Seek, p, cards.clone(), 0);
            }
            if self.remember {
                g.remember(ctx, sought.iter().copied().map(Target::Card).collect::<Vec<_>>());
            }
            if self.imprint {
                g.imprint(ctx, sought);
            }
        }
        Ok(())
    }
}
