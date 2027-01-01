//! Words for people about cards, choices and questions: the same for every way of playing.

use rf_cards::CoreType;
use rf_cards::cost::{CostKind, CostPart};
use rf_cards::mana::ManaSymbol;

use crate::decide::{Choice, Decision, Paying, Question, Wanted};
use crate::rules::{Amount, Cost, Count, CounterKind, Extra, Owners, Part, Pay, Pip, Said, Stored, What, Zone};
use crate::state::{CardId, Game, Target};

/// A card in a hand: its name and mana cost.
pub fn in_hand(game: &Game, id: CardId) -> String {
    let rules = &game.card(id).rules;
    match &rules.mana_cost {
        Some(cost) => format!("{} {cost}", rules.name),
        None => rules.name.clone(),
    }
}

/// A permanent: its name, power and toughness, and what is notable about it now.
pub fn permanent(game: &Game, id: CardId) -> String {
    let c = game.card(id);
    let mut text = c.rules.name.clone();
    if c.rules.is(CoreType::Creature) {
        text += &format!(" {}/{}", c.now.power, c.now.toughness);
    }
    let mut notes: Vec<String> = c.now.kws.iter().map(|k| k.name().to_lowercase()).collect();
    for (kind, n) in &c.counters {
        notes.push(format!("{n} {kind:?} counters"));
    }
    if c.tapped {
        notes.push("tapped".to_owned());
    }
    if c.rules.is(CoreType::Creature) && !c.settled {
        notes.push("new".to_owned());
    }
    if c.damage > 0 {
        notes.push(format!("{} damage", c.damage));
    }
    if let Some(to) = c.attached_to {
        notes.push(format!("on {}", game.name(to)));
    }
    if !notes.is_empty() {
        text += &format!(" ({})", notes.join(", "));
    }
    text
}

/// One of the choices of a decision.
pub fn choice(game: &Game, c: &Choice) -> String {
    match c {
        Choice::Pass => "Pass".to_owned(),
        Choice::PlayLand(id) => format!("Play {}", game.name(*id)),
        Choice::Cast(id) => format!("Cast {}", in_hand(game, *id)),
        Choice::PlayLandAs(id, way) => format!("Play {}", game.way_text(*id, *way)),
        Choice::CastAs(id, way) => format!("Cast {}", game.way_text(*id, *way)),
        Choice::Special(id, kind) => format!("{kind:?} {}", game.card(*id).whole.name),
        Choice::Activate(id, i) | Choice::MakeMana(id, i) => {
            // an ability that the card as it is now does not have (it was the ability of another face): just "activate"
            let text = game.card(*id).rules.activated.get(*i).map_or("", |a| a.text.as_str());
            format!("{}: {}", game.name(*id), if text.is_empty() { "activate" } else { text })
        }
        Choice::Card(id) => match game.card(*id).zone {
            Zone::Battlefield => format!("{}, {}", permanent(game, *id), game.player(game.card(*id).controller).name),
            _ => in_hand(game, *id),
        },
        Choice::Player(p) => game.player(*p).name.clone(),
        Choice::Attack(id, _) => format!("Attack with {}", permanent(game, *id)),
        Choice::Number(n) => n.to_string(),
        Choice::Text(text) | Choice::Mode(text) => text.clone(),
        Choice::Trigger { source, text, .. } => format!("{}: {text}", game.name(*source)),
        Choice::Replacement { source, text } => format!("{}: {text}", game.name(*source)),
        Choice::Ability { source, below, text } => format!("{}: {text} (number {})", game.name(*source), below + 1),
        Choice::Yes => "Yes".to_owned(),
        Choice::No => "No".to_owned(),
    }
}

/// One of the choices of a decision as a person is shown it, where that is not the value of the choice itself: costs,
/// counters and places in words, and a capital first. `i` is where it is among the choices.
pub fn shown(game: &Game, d: &Decision, i: usize, c: &Choice) -> String {
    let Choice::Text(text) = c else { return choice(game, c) };
    match d.question {
        // the words of the costs come with the question, a line for each
        Question::OneCost | Question::AbilityCost => {
            let line = d.about.as_deref().and_then(|a| a.lines().nth(i)).filter(|l| !l.is_empty());
            line.map_or_else(|| text.clone(), str::to_owned)
        }
        Question::CounterKind | Question::Choose(Wanted::Counter) => counter_words(text),
        Question::Choose(Wanted::Type) if text == "TopOfLibrary" => "Top of library".to_owned(),
        Question::Choose(Wanted::Type) if text == "BottomOfLibrary" => "Bottom of library".to_owned(),
        // mana is asked about in its own way
        Question::PayMana(_) | Question::ManaColor => text.clone(),
        _ => capital(text),
    }
}

/// With a capital first.
pub fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |c| c.to_lowercase().chain(chars).collect())
}

/// A kind of counter as people write it: "+1/+1", "−1/−1", "Charge".
fn counter_words(name: &str) -> String {
    let said = CounterKind::named(name).said();
    // a minus sign, not a hyphen, in a change of power and toughness
    if said.contains('/') { said.replace('-', "\u{2212}") } else { capital(&said) }
}

/// What a cost is, in words: "Pay {2}, discard a card". Nothing if some of it cannot be worded. `amount` works out
/// an amount that is not simply a number, if it can be known yet. CARDNAME stands for the card (see [`own_words`]).
pub fn cost_words(cost: &Cost, amount: &dyn Fn(&Amount) -> Option<i32>) -> Option<String> {
    if cost.own_mana || cost.mana_of.is_some() || cost.mana_of_exiled || cost.times_x.is_some() {
        return None;
    }
    let number = |a: &Amount| match a {
        Amount::Fixed(n) => Some(*n),
        other => amount(other),
    };
    let mut mana = cost.mana.clone();
    // an X that is known by now is that much: what the card works out, or else what was paid as X
    let x = cost.x.clone().unwrap_or_else(|| Amount::Count(Box::new(Count::XPaid)));
    if let Some(n) = number(&x) {
        let times = mana.symbols.iter().filter(|s| **s == ManaSymbol::X).count();
        mana.symbols.retain(|s| *s != ManaSymbol::X);
        for _ in 0..times {
            match cost.x_kind {
                Some(kind) => mana.symbols.extend((0..n).map(|_| kind)),
                None => mana.generic += n,
            }
        }
    }
    let mut out = Vec::new();
    if let Some(water) = &cost.waterbend {
        let n = number(water);
        mana.generic -= n.unwrap_or(0).min(mana.generic);
        out.push(format!("waterbend {{{}}}", n.map_or_else(|| "X".to_owned(), |n| n.to_string())));
    }
    let free = mana.symbols.is_empty() && mana.generic <= 0;
    if !free {
        out.insert(0, format!("pay {mana}"));
    } else if cost.parts.is_empty() && out.is_empty() {
        out.push("pay {0}".to_owned());
    }
    for part in &cost.parts {
        out.push(part_words(part, number(&part.amount))?);
    }
    Some(capital(&out.join(", ")))
}

fn part_words(part: &Part, n: Option<i32>) -> Option<String> {
    let count = n.map_or_else(|| "X".to_owned(), |n| n.to_string());
    let said = part.said.0.as_deref();
    let verb = said.and_then(|s| s.0);
    let noun = said.map(|s| s.1.as_str()).filter(|s| !s.is_empty());
    let so_many = |word: &str| if n == Some(1) { format!("a {word}") } else { format!("{count} {word}s") };
    // "a creature", "2 lands"
    let some = || noun.map(|noun| counted(noun, n));
    // "a Dinosaur card", for what is not a permanent
    let some_cards = || noun.map(|noun| counted(&as_card(noun), n));
    // the card itself, or so many of a kind
    let these = |what: &What| match what {
        What::Source | What::This(_) => Some("CARDNAME".to_owned()),
        _ => some(),
    };
    let one = |what: &What| match what {
        What::Source | What::This(_) => Some("CARDNAME".to_owned()),
        _ => noun.map(|noun| counted(noun, Some(1))),
    };
    Some(match &part.pay {
        Pay::Tap => "{T}".to_owned(),
        Pay::Untap => "{Q}".to_owned(),
        Pay::Life => format!("pay {count} life"),
        Pay::HalfLife => "pay half your life, rounded up".to_owned(),
        Pay::Energy => format!("pay {count} energy"),
        Pay::Damage => format!("take {count} damage"),
        Pay::Mill => format!("mill {}", so_many("card")),
        Pay::StoredRoll { which: Stored::All, .. } => "uninstall all results".to_owned(),
        Pay::StoredRoll { which: Stored::One(Some(n)), .. } => format!("uninstall a {n}"),
        Pay::StoredRoll { which: Stored::One(None), .. } => "uninstall a result".to_owned(),
        Pay::StoredRoll { which: Stored::Changed(_), .. } => "reroll or change CARDNAME".to_owned(),
        Pay::Draw(_) if noun == Some("you") => format!("draw {}", so_many("card")),
        Pay::Sacrifice(what) => format!("sacrifice {}", these(what)?),
        Pay::SacrificeThis(_) => "sacrifice CARDNAME".to_owned(),
        Pay::Discard(What::Hand) => "discard your hand".to_owned(),
        Pay::Discard(What::Random) => format!("discard {} at random", so_many("card")),
        Pay::Discard(What::LastDrawn) => "discard the card you drew last".to_owned(),
        Pay::Discard(What::Source) => "discard CARDNAME".to_owned(),
        Pay::Discard(_) => format!("discard {}", some_cards()?),
        Pay::Return(what) => format!("return {} to your hand", these(what)?),
        Pay::Reveal(_, What::Hand) => "reveal your hand".to_owned(),
        Pay::Reveal(_, What::Source) => "reveal CARDNAME".to_owned(),
        Pay::Reveal(from, _) if from[..] == [Zone::Hand] => format!("reveal {}", some_cards()?),
        Pay::Reveal(from, _) if from[..] == [Zone::Hand, Zone::Battlefield] => {
            format!("{} {}", verb.unwrap_or("behold"), some()?)
        }
        Pay::Exile { from, whose, what } => {
            let place = match (from.as_slice(), whose) {
                ([Zone::Battlefield], _) => "",
                ([Zone::Hand], Owners::Payer) => " from your hand",
                ([Zone::Graveyard], Owners::Payer) => " from your graveyard",
                ([Zone::Graveyard], Owners::Anyone) => " from any graveyard",
                ([Zone::Graveyard], _) => " from one graveyard",
                ([Zone::Library], _) if n == Some(1) => return Some("exile the top card of your library".to_owned()),
                ([Zone::Library], _) => return Some(format!("exile the top {count} cards of your library")),
                _ => return None,
            };
            match what {
                What::Source => format!("exile CARDNAME{place}"),
                What::All => format!("exile all cards{place}"),
                _ if place.is_empty() => format!("exile {}", some()?),
                _ => format!("exile {}{place}", some_cards()?),
            }
        }
        Pay::TapOthers { power: false, .. } => format!("tap {}", yours(&counted(&untapped(noun?), n))),
        Pay::TapOthers { power: true, .. } => {
            format!("tap {} with total power {count} or greater", yours(&plural(&untapped(noun?))))
        }
        Pay::Counters(kind, what) => {
            let kind =
                kind.as_ref().map_or_else(String::new, |k| format!("{} ", lower_first(&counter_words(k.name()))));
            format!("remove {} from {}", counted(&format!("{kind}counter"), n), one(what)?)
        }
        Pay::PutCounters(kind, what) => match verb {
            Some(verb) => format!("{verb} {count}"),
            None => {
                let counter = format!("{} counter", lower_first(&counter_words(kind.name())));
                format!("put {} on {}", counted(&counter, n), one(what)?)
            }
        },
        Pay::ToLibrary { from, what, bottom, .. } => {
            let what = match (what, from) {
                (What::Source, _) => "CARDNAME".to_owned(),
                (_, Zone::Battlefield) => some()?,
                _ => some_cards()?,
            };
            let place = match from {
                Zone::Hand => " from your hand",
                Zone::Graveyard => " from your graveyard",
                _ => "",
            };
            format!("put {what}{place} on the {} of your library", if *bottom { "bottom" } else { "top" })
        }
        Pay::Evidence => format!("collect evidence {count}"),
        Pay::Forage => "forage".to_owned(),
        Pay::Flip => format!("flip {}", so_many("coin")),
        Pay::ChooseColor => "choose a color".to_owned(),
        Pay::Choose(_) => "choose a creature type".to_owned(),
        _ => return None,
    })
}

/// "a creature", "another creature", "2 creatures with flying".
fn counted(noun: &str, n: Option<i32>) -> String {
    let own_article = ["a ", "an ", "another ", "one "].iter().any(|a| noun.starts_with(a));
    match n {
        Some(1) if own_article => noun.to_owned(),
        Some(1) => match noun.strip_prefix("other ") {
            Some(rest) => format!("another {rest}"),
            // "a +1/+1 counter" and "a −1/−1 counter" need no other article
            None => crate::log::with_article(noun),
        },
        _ => {
            let n = n.map_or_else(|| "X".to_owned(), |n| n.to_string());
            let noun = noun.strip_prefix("another ").map_or_else(|| noun.to_owned(), |r| format!("other {r}"));
            let all: Vec<String> = noun.split(" or ").map(plural).collect();
            format!("{n} {}", all.join(" or "))
        }
    }
}

/// The word that says what there are many of comes before what else is said: "creatures with flying".
fn plural(noun: &str) -> String {
    let ends = [" with ", " you ", " that ", " from ", " attached "].iter().filter_map(|w| noun.find(w)).min();
    let (head, rest) = noun.split_at(ends.unwrap_or(noun.len()));
    let rest = rest.replacen(" that shares ", " that share ", 1);
    if head.ends_with('s') { format!("{head}{rest}") } else { format!("{head}s{rest}") }
}

fn untapped(noun: &str) -> String {
    match noun.strip_prefix("another ") {
        Some(rest) => format!("other untapped {rest}"),
        None => format!("untapped {noun}"),
    }
}

/// "2 untapped creatures you control that share a color with it".
fn yours(what: &str) -> String {
    if what.contains("you control") {
        return what.to_owned();
    }
    let (head, rest) = what.split_at(what.find(" that ").unwrap_or(what.len()));
    format!("{head} you control{rest}")
}

/// A card in a hand or graveyard is "a creature card".
fn as_card(noun: &str) -> String {
    if noun.split([' ', ',']).any(|w| w == "card" || w == "cards") {
        return noun.to_owned();
    }
    let ends = [" with ", " that "].iter().filter_map(|w| noun.find(w)).min();
    let (head, rest) = noun.split_at(ends.unwrap_or(noun.len()));
    format!("{head} card{rest}")
}

/// What a part of a script cost is paid with, in words, and the verb where the script has its own.
pub(crate) fn said(part: &CostPart) -> Said {
    let at = match part.kind {
        CostKind::SubCounter
        | CostKind::RemoveAnyCounter
        | CostKind::AddCounter
        | CostKind::PutCardToLibFromHand
        | CostKind::PutCardToLibFromGrave
        | CostKind::PutCardToLibFromSameGrave
        | CostKind::PutCardToLibFromBattlefield => 2,
        _ => 1,
    };
    let verb = (part.kind == CostKind::Blight).then_some("blight");
    let noun = match part.kind {
        CostKind::Draw => part.arg(1).filter(|who| *who == "You").map(|_| "you".to_owned()),
        _ => part.arg(at).and_then(|kind| {
            let told = part.arg(at + 1).filter(|d| !d.is_empty() && *d != "other" && !d.contains("NICKNAME"));
            // the power they need together is said with the verb
            let kind = kind.split_once("+withTotalPowerGE").map_or(kind, |(of, _)| of);
            told.map_or_else(|| noun_of(kind), |d| Some(d.to_owned()))
        }),
    };
    match (verb, noun) {
        (None, None) => Said::default(),
        (verb, noun) => Said(Some(std::sync::Arc::new((verb, noun.unwrap_or_default())))),
    }
}

/// A script's kind of card in words, such as "artifact, enchantment or token". Nothing for one that says more than
/// these words can.
fn noun_of(kind: &str) -> Option<String> {
    let one = |alternative: &str| -> Option<String> {
        let (base, props) = alternative.split_once(['.', '+']).unwrap_or((alternative, ""));
        let core = ["Card", "Creature", "Artifact", "Enchantment", "Land", "Permanent", "Planeswalker", "Instant"];
        let core = core.contains(&base) || ["Sorcery", "Battle"].contains(&base);
        // a subtype keeps its capital
        let mut noun = if core { base.to_lowercase() } else { base.to_owned() };
        for prop in props.split(['.', '+']).filter(|p| !p.is_empty()) {
            noun = match prop {
                "Other" => format!("other {noun}"),
                "token" => "token".to_owned(),
                "!token" => format!("nontoken {noun}"),
                "YouCtrl" | "YouOwn" => noun,
                "White" | "Blue" | "Black" | "Red" | "Green" | "Legendary" => format!("{} {noun}", lower_first(prop)),
                "nonLand" => format!("nonland {noun}"),
                "powerGEKwCasualty" => format!("{noun} with power X or greater"),
                "SharesColorWith" => format!("{noun} that shares a color with it"),
                _ => {
                    let n = prop.strip_prefix("powerGE")?.parse::<i32>().ok()?;
                    format!("{noun} with power {n} or greater")
                }
            };
        }
        Some(noun)
    };
    let all: Vec<String> = kind.split([';', ',']).map(one).collect::<Option<_>>()?;
    let (last, rest) = all.split_last()?;
    Some(if rest.is_empty() { last.clone() } else { format!("{} or {last}", rest.join(", ")) })
}

/// What an extra cost is called.
fn extra_name(extra: Extra) -> String {
    match extra {
        Extra::SecondKicker => "Second kicker".to_owned(),
        Extra::CasualtyX => "Casualty X".to_owned(),
        other => format!("{other:?}"),
    }
}

/// The words of the button that pays an extra cost: its name, with the mana where that is all it is. One that is only
/// in the card's text is named by what it costs.
pub fn extra_button(extra: Extra, cost: Option<&str>) -> String {
    match (extra, cost) {
        (Extra::Generic | Extra::Reduce(_), Some(cost)) => short_cost(cost),
        (Extra::Generic | Extra::Reduce(_), None) => "Pay".to_owned(),
        (_, Some(cost)) => match only_mana(cost) {
            Some(mana) => format!("{} {mana}", extra_name(extra)),
            None => extra_name(extra),
        },
        (_, None) => extra_name(extra),
    }
}

/// The words of a button that pays a cost: the cost itself if it fits on one.
pub fn short_cost(cost: &str) -> String {
    let mut inside = false;
    // a mana symbol takes the room of one letter
    let seen = cost.chars().filter(|c| {
        let symbol = inside;
        inside = *c == '{' || inside && *c != '}';
        !symbol
    });
    if seen.count() > 24 { "Pay".to_owned() } else { cost.to_owned() }
}

/// The mana of a cost that is nothing but mana.
fn only_mana(cost: &str) -> Option<&str> {
    cost.strip_prefix("Pay ").filter(|m| m.starts_with('{') && m.ends_with('}') && !m.contains(' '))
}

/// An extra cost as a question names it: "Kicker {2}{R}", "Bargain: sacrifice a token".
fn extra_said(extra: Extra, cost: Option<&str>) -> String {
    let name = extra_name(extra);
    match cost {
        Some(cost) => match only_mana(cost) {
            Some(mana) => format!("{name} {mana}"),
            None => format!("{name}: {}", lower_first(cost)),
        },
        None => name,
    }
}

fn extra_question(extra: Extra, cost: Option<&str>) -> String {
    match (extra, cost) {
        (Extra::Generic, Some(cost)) => format!("Also {}?", lower_first(cost)),
        (Extra::Generic, None) => "Also pay the extra cost?".to_owned(),
        (Extra::Reduce(pip), cost) => {
            let pip = match pip {
                Pip::W => 'W',
                Pip::U => 'U',
                Pip::B => 'B',
                Pip::R => 'R',
                Pip::G => 'G',
            };
            let cost = cost.map_or_else(|| "pay the extra cost".to_owned(), lower_first);
            format!("Also {cost}, so that it costs {{{pip}}} less?")
        }
        (extra, cost) => format!("Also pay for {}?", extra_said(extra, cost)),
    }
}

/// An optional ability as a question. What the engine words itself is a few words that are made a sentence here; a
/// card's own text is kept as it is.
fn may_question(text: &str) -> String {
    match text {
        // yes is to stop
        "choose no more" => return "Stop choosing?".to_owned(),
        "Sacrifice"
        | "Attach it"
        | "Counter it"
        | "Repeat this"
        | "Investigate"
        | "Put counters"
        | "Remove counters"
        | "Change its counters" => return format!("{text}?"),
        "draw 1" => return "Draw a card?".to_owned(),
        "mill 1" => return "Mill a card?".to_owned(),
        _ => {}
    }
    for (start, verb) in [("draw ", "Draw"), ("mill ", "Mill")] {
        if let Some(n) = text.strip_prefix(start).and_then(|n| n.parse::<i32>().ok()) {
            return format!("{verb} {n} cards?");
        }
    }
    if let Some(who) = text.strip_suffix(" deals damage as though it weren't blocked") {
        format!("Have {who} deal damage as though it weren't blocked?")
    } else if let Some(who) = text.strip_suffix(" deals its damage to a creature instead") {
        format!("Have {who} deal its damage to a creature instead?")
    } else if text.chars().next().is_some_and(char::is_lowercase) {
        match text.strip_prefix("change ").filter(|t| !t.starts_with("the targets")) {
            Some(what) => format!("Apply this to {what}?"),
            None => format!("{}?", capital(text)),
        }
    } else if text.starts_with("Put ") && !text.ends_with(['.', '!', '?']) || text.starts_with("Tribute: ") {
        format!("{text}?")
    } else {
        format!("Use this? {text}")
    }
}

/// `Decision.about` of riot's question, which is asked as paying to stop something: yes is the +1/+1 counter, no is haste.
/// Nothing is paid, so the window words it as a choice of the two.
pub const RIOT: &str = "riot";

/// Paying so that something does not happen, or so that it does.
fn unless_question(text: &str, paid: bool, switched: bool, cost: Option<&str>) -> String {
    let cost = cost.filter(|c| *c != RIOT);
    // what paying does to the effect
    let does = if switched { "do" } else { "prevent" };
    match (cost, paid) {
        (None, false) => format!("Pay to {does} this? {text}"),
        (None, true) => format!("Pay as well, although somebody has? {text}"),
        (Some(cost), false) if text.chars().next().is_some_and(char::is_lowercase) => format!("{cost} to {text}?"),
        (Some(cost), false) => format!("{cost} to {does} this? {text}"),
        (Some(cost), true) => format!("{cost} as well, although somebody has? {text}"),
    }
}

/// A text from a card's script with the card's name where the script has CARDNAME or NICKNAME (and ORIGINALHOST).
/// Java: `SpellAbility.toUnsuppressedString`, `Trigger.toString`.
pub fn own_words(text: &str, name: &str) -> String {
    crate::log::in_own_words(text, name).replace("ORIGINALHOST", name)
}

/// What something in the command zone that is no card does, a line for each of its abilities: an effect, an emblem, or
/// the Ring. Java: the descriptions that `EffectEffect` leaves on the card it makes.
pub fn effect_text(game: &Game, id: CardId) -> Vec<String> {
    let c = game.card(id);
    let rules = &c.printed;
    let maker = c.effect_of.as_ref().map_or(rules.name.as_str(), |s| s.rules.name.as_str());
    let maker = if maker.is_empty() { "this card" } else { maker };
    let triggers = rules.triggers.iter().map(|t| &t.text);
    let replacements = rules.replacements.iter().map(|r| &r.text);
    let activated = rules.activated.iter().map(|a| &a.text);
    let mut out: Vec<String> = Vec::new();
    let mut add = |text: &str| {
        let mut text = own_words(&text.replace("EFFECTSOURCE", maker), maker).trim().to_owned();
        // what the shield has left
        if let Some(n) = c.shield.filter(|_| text.contains("the next damage")) {
            text = text.replace("the next damage", &format!("the next {n} damage"));
        }
        // the number that was settled as it was made
        let has_x = text.split(|c: char| !c.is_alphanumeric()).any(|w| w == "X");
        if let Some(n) = c.chosen.number.filter(|_| has_x) {
            text += &format!(" (X is {n}.)");
        }
        if !text.is_empty() && !out.contains(&text) {
            out.push(text);
        }
    };
    rules.says.iter().chain(triggers).chain(replacements).chain(activated).for_each(|t| add(t));
    // one that says nothing for itself does what the spell or ability says that made it
    if let Some(by) = c.made_by.as_ref().filter(|_| out.is_empty()) {
        let text = own_words(&by.text.replace("EFFECTSOURCE", maker), maker);
        out.extend(Some(text.trim().to_owned()).filter(|t| !t.is_empty()));
    }
    let speed = game.player(c.owner).standing.speed;
    if c.effect_of.is_none() && speed > 0 && matches!(rules.name.as_str(), "Start Your Engines!" | "Max Speed!") {
        out.insert(0, format!("Your speed is {speed}."));
    }
    out
}

/// What is at work on this permanent alone and is not on it to be seen, such as an effect that makes it attack or what
/// happens to it at the end of the turn. Two tokens that are the same otherwise differ by this.
pub fn at_work(game: &Game, id: CardId) -> Vec<String> {
    let c = game.card(id);
    let me = Target::Card(game.obj(id));
    let mut out: Vec<String> = Vec::new();
    let mut add = |text: String| {
        if !text.is_empty() && !out.contains(&text) {
            out.push(text);
        }
    };
    let words = [
        (c.marks.ring_bearer, "Ring-bearer"),
        (c.now.goaded_by != 0, "Goaded"),
        (c.marks.suspected, "Suspected"),
        (!c.detained.is_empty(), "Detained"),
        (!c.exerted_by.is_empty(), "Won't untap in its controller's next untap step"),
        (c.monstrous, "Monstrous"),
        (c.renowned, "Renowned"),
    ];
    words.iter().filter(|(is, _)| *is).for_each(|(_, word)| add((*word).to_owned()));
    if let Some(p) = c.must_attack {
        add(format!("Attacks {} this turn if able", game.player(p).name));
    }
    for effect in game.players.iter().flat_map(|p| &p.command) {
        if game.card(*effect).effect_of.is_some() && game.card(*effect).remembered.contains(&me) {
            effect_text(game, *effect).into_iter().for_each(&mut add);
        }
    }
    for d in game.delayed.iter().filter(|d| d.from.recalled.contains(&me)) {
        add(own_words(&d.trigger.text, &d.from.source.rules.name).trim().to_owned());
    }
    out
}

/// What a decision asks, and the card that asks it.
pub fn question(game: &Game, d: &Decision) -> String {
    let from = d.source.map_or_else(String::new, |id| format!(" ({})", game.name(id)));
    let text = match &d.question {
        Question::Priority => match game.stack.last() {
            Some(top) => {
                // a trigger of a card in a hand or library (a miracle) does not name it
                let hidden = top.trigger.is_some()
                    && !top.ctx.source.rules.name.is_empty()
                    && matches!(top.ctx.source.zone, Zone::Hand | Zone::Library);
                let text = if hidden {
                    top.text.replace(top.ctx.source.rules.name.as_str(), "this card")
                } else {
                    top.text.clone()
                };
                format!("{:?}. On top of the stack: {text}. Respond?", game.phase)
            }
            None => format!("{:?}. What do you do?", game.phase),
        },
        Question::Mulligan => "Take a mulligan?".to_owned(),
        Question::Bottom => "Put on the bottom of your library:".to_owned(),
        Question::Mode => "Choose:".to_owned(),
        Question::X => "Choose X:".to_owned(),
        Question::Extra(extra) => extra_question(*extra, d.about.as_deref()),
        Question::MoreMana { .. } => "How much more mana to pay, for a +1/+1 counter each?".to_owned(),
        Question::Convoke(_) => "Tap creatures to convoke:".to_owned(),
        Question::Improvise(_) => "Tap artifacts to improvise:".to_owned(),
        Question::Delve(_) => "Exile cards to delve:".to_owned(),
        Question::PayMana(id) => format!("Pay for {}", permanent(game, *id)),
        Question::Times(Extra::Announced(_)) => d.about.clone().unwrap_or_else(|| "How many?".to_owned()),
        Question::Times(Extra::CasualtyX) => "What is X for casualty?".to_owned(),
        Question::Times(extra) => format!("How often to pay for {}?", extra_said(*extra, d.about.as_deref())),
        Question::Exert => "Exert it as it attacks?".to_owned(),
        Question::Assist => "Ask for help with paying?".to_owned(),
        Question::Help => "How much mana to pay for this spell?".to_owned(),
        Question::OneCost => "Pay which of these as well?".to_owned(),
        Question::Door(_) => "Lock or unlock which door?".to_owned(),
        Question::Protection => "Protection from what?".to_owned(),
        Question::Splice => "Splice onto this spell:".to_owned(),
        Question::PayAttack(_) => "Pay to attack or block with this?".to_owned(),
        Question::Enlist(_) => "Tap to add its power to this attacker:".to_owned(),
        Question::OldTarget => "Which target changes:".to_owned(),
        Question::NewTarget { old, .. } => format!("New target instead of {old}:"),
        Question::KeepTargets { .. } => "Keep its targets, which are not legal any more?".to_owned(),
        Question::Gift => "Promise a gift?".to_owned(),
        Question::Target { what, .. } => format!("Target {what}:"),
        Question::RollAgain => "Roll these dice again:".to_owned(),
        Question::ChangeRoll => d.about.clone().unwrap_or_else(|| "Change a result by one:".to_owned()),
        Question::Shield { name, .. } => format!("How much of the shield for {name}?"),
        Question::Share { name, .. } => format!("How much to {name}?"),
        Question::Attack => "Attack with:".to_owned(),
        Question::Band(id) => format!("Which attacker does {} form a band with?", game.name(*id)),
        Question::Block(id) => format!("{} blocks:", permanent(game, *id)),
        Question::CombatDamage(a, b) => {
            format!("How much damage does {} deal to {}?", game.name(*a), game.name(*b))
        }
        Question::OrderCopies => "Order of the copies with these targets (the last one resolves first):".to_owned(),
        Question::OrderTriggers => "Order of your triggers (the last one resolves first):".to_owned(),
        Question::May(text) => may_question(text),
        Question::PayUnless { text, paid, switched } => unless_question(text, *paid, *switched, d.about.as_deref()),
        Question::Draft => "Draft a card:".to_owned(),
        Question::OpeningHand => "Use from your opening hand, in this order:".to_owned(),
        Question::PayTrigger(text) => format!("Pay for this? {text}"),
        Question::Keyword => "Which keyword?".to_owned(),
        Question::Discard => "Discard:".to_owned(),
        Question::Sacrifice => "Sacrifice:".to_owned(),
        Question::Pay(how) => match how {
            Paying::Tap => "Tap to pay:",
            Paying::Untap => "Untap to pay:",
            Paying::Unattach => "Unattach to pay:",
            Paying::Exile => "Exile to pay:",
            Paying::Return => "Return to pay:",
            Paying::GainControl => "Gain control to pay:",
            Paying::Reveal => "Reveal to pay:",
            Paying::Counters => "Remove a counter from:",
            Paying::PutCounters => "Put counters on:",
            Paying::ToLibrary => "Put into the library to pay:",
            Paying::ToGraveyard => "Put into the graveyard to pay:",
            Paying::Whose => "Whose cards?",
            Paying::Forage => "How to forage?",
            Paying::Exert => "Exert:",
        }
        .to_owned(),
        Question::CounterKind => "Remove which counter?".to_owned(),
        Question::AbilityCost => "What do you pay for it?".to_owned(),
        Question::Miracle => "Reveal it to cast it for its miracle cost?".to_owned(),
        Question::PlayAs => "Play it how?".to_owned(),

        Question::Find(text) => format!("Choose {text}:"),
        Question::Reveal => "Reveal:".to_owned(),
        Question::CardName => "Make which card?".to_owned(),
        Question::DrawUpTo => "Draw how many cards?".to_owned(),
        Question::DiscardInstead => "Discard a single card of the right kind instead?".to_owned(),
        Question::Who => "Choose a player:".to_owned(),
        Question::Surveil => "Surveil. Put into your graveyard (the rest stay on top):".to_owned(),
        Question::ScryBottom => "Scry. Put on the bottom (the rest stay on top):".to_owned(),
        Question::ScryTop => "Order on top of your library, the first on top:".to_owned(),
        Question::AttachTo => "Attach to:".to_owned(),
        // where the cards go to comes with the question, if it is more than the order of doing things
        Question::Arrange => match d.about.as_deref().and_then(|a| a.lines().next()) {
            Some(title) => format!("{title}:"),
            None => "Put these in which order?".to_owned(),
        },
        Question::ManaColor => "Which mana?".to_owned(),
        Question::Choose(_) => "Choose".to_owned(),
        Question::Source => "Choose a source:".to_owned(),
        Question::UntapSome => "Untap:".to_owned(),
        Question::Untap => "Untap this?".to_owned(),
        Question::DamageSource => "Prevent damage from which source first?".to_owned(),
        Question::Replacement => "Which of these applies first?".to_owned(),
        Question::KeepLegend => "Keep which one?".to_owned(),
    };
    // what a script says about CARDNAME is about the card that asks
    let text = d.source.map_or(text.clone(), |id| own_words(&text, game.name(id)));
    text + &from
}
