//! Cards that were in no deck, made during the game.

use std::sync::Arc;

use rf_cards::ApiType;
use rf_cards::ability::SVar;

use super::change_zone::Host;
use super::{Act, Io};
use crate::decide::{Choice, Question};
use crate::events::Arrival;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader, counter_kind, zone};
use crate::rules::{Amount, CardRules, CounterKind, Deed, Defined, Face, Filter, Op, Zone};
use crate::state::{Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;
use rf_cards::script::Layout;

/// Java: `MakeCardEffect`.
#[derive(Debug)]
struct MakeCard {
    who: Defined,
    what: What,
    amount: Amount,
    to: Zone,
    /// There is one for each of these, attached to it.
    hosts: Option<Host>,
    /// Where in a library. Without it, the library is shuffled.
    position: Option<Amount>,
    tapped: bool,
    token_card: bool,
    counters: Option<(CounterKind, Amount)>,
    remember: bool,
    imprint: bool,
    /// Which some abilities notice.
    conjures: bool,
    /// Everyone sees what was made.
    reveals: bool,
    /// Whoever makes it can also leave it.
    optional: bool,
    /// Turned face down where they arrive.
    face_down: bool,
}

#[derive(Debug)]
enum What {
    Cards(Vec<Arc<CardRules>>),
    /// The card that has this ability, by name.
    Itself(String),
    /// Cards with the names of these.
    Same(Defined),
    /// Cards with the names of those that the player has chosen.
    ChosenBy,
    /// Those of these whose names were chosen.
    Named(Vec<Arc<CardRules>>),
    /// Whatever cards have the names that were chosen.
    AnyNamed,
    /// So many out of a list.
    Pick {
        from: Vec<Arc<CardRules>>,
        amount: Amount,
        random: bool,
        filter: Option<Filter>,
    },
}

/// Whether something that this card does makes a card with the name that was chosen.
pub(super) fn makes_chosen_name(l: Lower<'_>) -> bool {
    let face = l.script();
    let svars = face.svars.iter().filter_map(|(_, v)| if let SVar::Ability(a) = v { Some(a) } else { None });
    let mut all = face.abilities.iter().chain(svars);
    all.any(|a| match a.api {
        ApiType::MakeCard => a.params.get("Name") == Some("ChosenName"),
        ApiType::Clone => a.params.get("CopyFromChosenName").is_some(),
        // a copy of any card is cast
        ApiType::Play => a.params.get("CopyFromChosenName").is_some(),
        _ => false,
    })
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::MakeCard {
        return Ok(None);
    }
    // only for an ability that triggers on it, and for what people see
    for key in ["SpellbookName", "OptionPrompt"] {
        r.get(key);
    }
    let list = |text: &str| text.split(',').map(|n| l.card(&n.replace(';', ","))).collect::<Lowered<Vec<_>>>();
    let what = if r.get("Name").is_some_and(|n| l.is_called(n)) {
        // it would never end to look that one up
        What::Itself(l.script().name.clone())
    } else if r.get("Name") == Some("ChosenName") {
        super::play::choices_of_names(l)?.map_or(What::AnyNamed, What::Named)
    } else if let Some(name) = r.get("Name") {
        What::Cards(vec![l.card(name)?])
    } else if let Some(names) = r.get("Names") {
        What::Cards(list(names)?)
    } else if r.get("DefinedName") == Some("ChosenMap") {
        What::ChosenBy
    } else if let Some(d) = r.get("DefinedName") {
        aim.mark();
        What::Same(l.defined_with(d, aim.targets)?)
    } else if let Some(names) = r.get("Spellbook").or_else(|| r.get("Choices")) {
        let amount = l.amount(r.get("SpellbookAmount").unwrap_or("1"))?;
        What::Pick {
            from: list(names)?,
            amount,
            random: r.flag("AtRandom")?,
            filter: r.get("Filter").map(|f| l.filter(f)).transpose()?,
        }
    } else {
        return Err("param MakeCard without a name".to_owned());
    };
    if aim.targets && r.get("Defined").is_some_and(|d| d.starts_with("Targeted")) {
        aim.mark();
    }
    Ok(Some(Op::Act(Arc::new(MakeCard {
        who: l.defined(r.get("Defined").unwrap_or("You"))?,
        what,
        amount: l.amount(r.get("Amount").unwrap_or("1"))?,
        to: match r.get("Zone").unwrap_or("Library") {
            _ if r.peek("AttachedTo").is_some() => Zone::Battlefield,
            // only there to be copied
            "None" => Zone::Nowhere,
            name => zone(name)?,
        },
        hosts: Host::lower(l, r)?,
        position: r.get("LibraryPosition").map(|p| l.amount(p)).transpose()?,
        tapped: r.flag("Tapped")?,
        token_card: r.get("TokenCard").is_some(),
        counters: match r.get("WithCounter") {
            None => None,
            Some(kind) => Some((counter_kind(kind)?, l.amount(r.get("WithCounterNum").unwrap_or("1"))?)),
        },
        remember: r.flag("RememberMade")?,
        imprint: r.flag("ImprintMade")?,
        conjures: r.flag("Conjure")?,
        reveals: r.get("Reveal").is_some(),
        // Java only asks if there is a question
        optional: r.get("Optional").is_some() && r.get("OptionPrompt").is_some(),
        face_down: r.get("FaceDown").is_some(),
    }))))
}

impl MakeCard {
    fn cards(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &Ctx,
        steps: &[Step],
        p: PlayerId,
    ) -> Result<Vec<Arc<CardRules>>, Stop> {
        Ok(match &self.what {
            What::Cards(cards) => cards.clone(),
            What::AnyNamed => {
                let mut cards = Vec::new();
                for name in g.chosen(ctx).names.clone() {
                    match g.library.find(&name) {
                        Ok(card) => cards.push(card),
                        Err(why) => g.note(Kind::Other, |s| s.text(format!("{name} cannot be made: {why}"))),
                    }
                }
                cards
            }
            What::Named(cards) => {
                let names = &g.chosen(ctx).names;
                names.iter().filter_map(|n| cards.iter().find(|c| c.name == *n)).cloned().collect()
            }
            // the ability can be that of a copy, and then there is a card that it is a copy of
            What::Itself(name) => {
                let card = g.cards.iter().find(|c| !c.token && c.whole.name == *name);
                card.map(|c| Arc::clone(&c.whole)).into_iter().collect()
            }
            What::ChosenBy => {
                let map = &g.chosen(ctx).by_player;
                let own = map.iter().filter(|(q, _)| *q == p).flat_map(|(_, cards)| cards);
                own.map(|o| g.card(o.id)).filter(|c| !c.token).map(|c| Arc::clone(&c.whole)).collect()
            }
            What::Same(d) => {
                let cards = g.defined(d, ctx, steps).into_iter().filter_map(|t| match t {
                    // a token has no card to make another one of
                    Target::Card(o) => Some(g.card(o.id)).filter(|c| !c.token),
                    Target::Player(_) | Target::Ability(_) => None,
                });
                cards.map(|c| Arc::clone(&c.whole)).collect()
            }
            What::Pick { from, amount, random, filter } => {
                let mut open = from.clone();
                if let Some(f) = filter {
                    let like = |rules: &Arc<CardRules>| {
                        let mut snap = crate::state::Snap::clone(&ctx.source);
                        snap.rules = Arc::clone(rules);
                        g.matches(f, &snap, ctx)
                    };
                    open.retain(like);
                }
                let mut picked = Vec::new();
                for _ in 0..g.amount(amount, ctx, steps) {
                    if open.is_empty() {
                        break;
                    }
                    let i = if *random {
                        let names: Vec<_> = open.iter().map(|c| c.name.as_str()).collect();
                        let given = io[g.who_decides(p)].random_name(g, p, &names, 0);
                        given.unwrap_or_else(|| g.rng.below(open.len()))
                    } else {
                        let choices = open.iter().map(|c| Choice::Text(c.name.clone())).collect();
                        let source = Some(ctx.source.obj.id);
                        g.ask(io, p, Question::CardName, source, choices, 1, 1)?.first().copied().unwrap_or(0)
                    };
                    picked.push(open.remove(i));
                }
                picked
            }
        })
    }
}

impl Act for MakeCard {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut players = g.defined_players(&self.who, ctx, steps);
        if self.who == Defined::Players {
            // not the active player first: Java does not sort them here
            players.sort_unstable();
        }
        for p in players {
            let question = || Question::May("make a card".to_owned());
            if self.optional && !g.ask_yes(io, p, question(), Some(ctx.source.obj.id))? {
                return Ok(());
            }
            let cards = self.cards(g, io, ctx, steps, p)?;
            let n = g.amount(&self.amount, ctx, steps);
            let made: Vec<_> = cards
                .iter()
                .flat_map(|c| (0..n).map(move |_| c))
                .map(|c| g.create(Arc::clone(c), p, Zone::Nowhere, false))
                .collect();
            let counters = self.counters.as_ref().map(|(kind, n)| (kind.clone(), g.amount(n, ctx, steps)));
            // Java: `CardUtil.turnToRightFace`, as the name can be that of another face
            if matches!(self.what, What::AnyNamed) {
                let names = g.chosen(ctx).names.clone();
                for id in &made {
                    let whole = &g.card(*id).whole;
                    let called = |name: &str| names.iter().any(|n| n == name);
                    let other = whole.faces.iter().find(|f| called(&f.name)).filter(|_| !called(&whole.name));
                    if let Some(face) = other.map(|f| f.face) {
                        // whichever half of a split card it is
                        let split = whole.layout == Layout::Split;
                        g.show_face(*id, if split { Face::RightSplit } else { face });
                    }
                }
            }
            for id in &made {
                g.card_mut(*id).token_card = self.token_card;
                // what is made into a hand or library, or face down, is not named
                let hidden = matches!(self.to, Zone::Hand | Zone::Library) || self.face_down;
                g.note(Kind::Zone, |s| {
                    let said = s.player(p).verb("makes").t(" ");
                    if hidden { said.t("a card") } else { said.card(*id) }
                });
            }
            let how = Arrival { tapped: self.tapped, counters: counters.into_iter().collect(), ..Arrival::default() };
            let made = match &self.position {
                _ if self.hosts.is_some() => {
                    let hosts = self.hosts.as_ref().map_or_else(Vec::new, |h| h.find(g, ctx, steps));
                    let mut all = Vec::new();
                    for id in made {
                        for (i, host) in hosts.iter().enumerate() {
                            let rules = Arc::clone(&g.card(id).printed);
                            let copy = if i == 0 { id } else { g.create(rules, p, Zone::Nowhere, false) };
                            let how = Arrival { attach_to: Some(*host), ..how.clone() };
                            all.extend(g.arrive(io, &[copy], self.to, how)?);
                        }
                    }
                    all
                }
                _ if self.to == Zone::Nowhere => made.iter().map(|id| g.obj(*id)).collect(),
                None => g.arrive(io, &made, self.to, how)?,
                // each of them can go to another place
                Some(n) => {
                    let mut all = Vec::new();
                    for id in made {
                        let how = Arrival { position: g.amount(n, ctx, steps), ..how.clone() };
                        all.extend(g.arrive(io, &[id], self.to, how)?);
                    }
                    all
                }
            };
            if self.face_down {
                for o in &made {
                    g.show_face(o.id, crate::rules::Face::FaceDown);
                }
            }
            if self.remember {
                g.remember(ctx, made.iter().copied().map(Target::Card).collect::<Vec<_>>());
            }
            if self.reveals {
                g.show_everyone(p, &made.iter().map(|o| o.id).collect::<Vec<_>>());
            }
            let cards: Vec<_> = made.iter().map(|o| g.snap(o.id)).collect();
            if self.imprint {
                g.imprint(ctx, made);
            }
            if self.conjures {
                let n = cards.len() as i32;
                g.deed_event(Deed::Conjure, p, cards, n);
            }
            if self.to == Zone::Library && self.position.is_none() {
                g.shuffle(io, p);
            }
        }
        Ok(())
    }
}
