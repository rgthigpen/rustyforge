//! Stickers: each player has three sheets of them, and what is put on a card stays on it in public zones.

use std::sync::Arc;

use forge_cards::ability::SVar;
use forge_cards::params::Params;
use forge_cards::{ApiType, TriggerType};

use super::{Act, Io};
use crate::decide::{Choice, Question, Wanted};
use crate::layers::What;
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{AbilityChange, Amount, CardRules, CounterKind, Defined, Filter, Gained, Op, Zone};
use crate::state::{CardId, Cause, Ctx, Game, PlayerId, Step, Target};
use crate::turn::Stop;
use crate::watched::{Key, Thing};

/// Java: `StickerKind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StickerKind {
    Name,
    Art,
    Ability,
    Size,
}

/// One sticker of a sheet. Java: `Sticker`.
#[derive(Clone, Debug, PartialEq)]
pub struct Sticker {
    pub kind: StickerKind,
    pub tickets: i32,
    /// What it is called in Java: the sheet, the place on it, and what it says.
    pub text: String,
    pub word: String,
    pub size: (i32, i32),
    pub gain: Option<Arc<AbilityChange>>,
}

/// A sticker on a card.
#[derive(Clone, Debug)]
pub struct Stuck {
    pub sticker: Arc<Sticker>,
    /// The sheet it is from, and its place there.
    pub from: (CardId, usize),
    pub time: u64,
    /// How many words of the name are in front of its word, if there is no blank to fill.
    pub position: usize,
}

/// What is counted about the stickers of a card. Java: `AbilityUtils.countStickers`.
#[derive(Clone, Debug, PartialEq)]
pub enum Stickers {
    All,
    Of(StickerKind),
    /// The letter `char` in the words of name stickers.
    Letter(char),
    /// Name stickers with at least, or at most, so many letters.
    Letters(std::cmp::Ordering, usize),
    /// Name stickers that begin with the letter that was chosen.
    Chosen,
}

/// Java: `PutStickerEffect`.
#[derive(Debug)]
struct Put {
    to: To,
    optional: bool,
    kind: Option<StickerKind>,
    free: bool,
    most: Option<Amount>,
}

#[derive(Debug)]
enum To {
    These(Defined),
    Choose(Zone, Filter),
}

pub(crate) fn sticker_kind(name: &str) -> Lowered<StickerKind> {
    Ok(match name.trim().to_lowercase().as_str() {
        "name" => StickerKind::Name,
        "art" => StickerKind::Art,
        "ability" => StickerKind::Ability,
        "pt" => StickerKind::Size,
        _ => return Err(format!("sticker {name}")),
    })
}

/// `CardStickers` and what comes after it.
pub(crate) fn counted(rest: &str) -> Lowered<Stickers> {
    use std::cmp::Ordering;
    let (kind, arg) = rest.split_once('.').unwrap_or((rest, ""));
    let number = || arg.parse().map_err(|_| format!("count CardStickers {rest}"));
    Ok(match kind {
        "" => Stickers::All,
        "NameStartsWith" if arg == "ChosenType" => Stickers::Chosen,
        "NameLetter" if arg.len() == 1 => Stickers::Letter(arg.to_ascii_uppercase().chars().next().unwrap_or('?')),
        "NameMinLetters" => Stickers::Letters(Ordering::Greater, number()?),
        "NameMaxLetters" => Stickers::Letters(Ordering::Less, number()?),
        _ if arg.is_empty() => Stickers::Of(sticker_kind(kind)?),
        _ => return Err(format!("count CardStickers {rest}")),
    })
}

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    if api != ApiType::PutSticker {
        return Ok(None);
    }
    let to = match r.get("Choices") {
        None => To::These(aim.who("Self")?),
        Some(f) => {
            let zone = r.get("ChoiceZone").map_or(Ok(Zone::Battlefield), crate::lower::zone)?;
            To::Choose(zone, l.filter(f)?)
        }
    };
    Ok(Some(Op::Act(Arc::new(Put {
        to,
        optional: r.get("Optional").is_some(),
        kind: r.get("Kind").map(sticker_kind).transpose()?,
        free: r.get("NoTicketCost").is_some(),
        most: r.get("MaxTickets").map(|n| l.amount(n)).transpose()?,
    }))))
}

impl Lower<'_> {
    /// `K:StickerSheet:STK1,STK2`. Java: `StickerSheet.readStickers`.
    pub(crate) fn sticker_sheet(self, slots: &str) -> Lowered<Vec<Arc<Sticker>>> {
        slots.split(',').map(str::trim).map(|slot| self.sticker(slot).map(Arc::new)).collect()
    }

    fn sticker(self, slot: &str) -> Lowered<Sticker> {
        let Some(SVar::Text(text)) = self.face.svars.get(slot) else { return Err(format!("sticker {slot}")) };
        let (params, _) = Params::parse(text);
        let r = Reader::new("Sticker", &params);
        let number = |key: &str| match r.get(key) {
            None => Ok(0),
            Some(n) => n.trim().parse::<i32>().map_err(|_| r.bad(key, n)),
        };
        let kind = sticker_kind(r.need("Kind")?)?;
        let (word, size) = (r.get("Word").unwrap_or_default().to_owned(), (number("Power")?, number("Toughness")?));
        let says = match kind {
            StickerKind::Name => word.clone(),
            StickerKind::Art => format!("art sticker {}", slot.trim_start_matches(|c: char| !c.is_ascii_digit())),
            StickerKind::Ability => r.get("Text").unwrap_or("(ability)").to_owned(),
            StickerKind::Size => format!("{}/{}", size.0, size.1),
        };
        let mut gain = Gained::default();
        let names = |key: &str| r.get(key).into_iter().flat_map(|v| v.split(',')).map(str::trim).collect::<Vec<_>>();
        for keyword in names("Keywords") {
            let granted = self.granted(keyword)?;
            if granted.hidden != crate::rules::KwSet::EMPTY || granted.switches > 0 {
                return Err(format!("sticker keyword {keyword}"));
            }
            gain.add(granted.gain);
        }
        names("Ability").into_iter().try_for_each(|name| self.gain_ability(name, &mut gain))?;
        names("Triggers").into_iter().try_for_each(|name| self.gain_trigger(name, &mut gain))?;
        names("Statics").into_iter().try_for_each(|name| self.gain_static(name, &mut gain))?;
        // Java leaves out those whose ability it does not have
        let gain = (gain != Gained::default()).then(|| Arc::new(AbilityChange { gain, ..AbilityChange::default() }));
        let sticker = Sticker {
            kind,
            tickets: number("Tickets")?,
            text: format!("{} {slot}: {says}", self.face.name),
            word,
            size,
            gain,
        };
        r.finish()?;
        Ok(sticker)
    }
}

impl Sticker {
    fn works(&self) -> bool {
        self.kind != StickerKind::Ability || self.gain.is_some()
    }

    fn letters(&self) -> impl Iterator<Item = char> {
        self.word.chars().filter(char::is_ascii_alphabetic).map(|c| c.to_ascii_uppercase())
    }

    /// Cards that count vowels count Y.
    fn vowels(&self) -> i32 {
        "AEIOUY".chars().filter(|v| self.letters().any(|l| l == *v)).count() as i32
    }

    /// What it does to what it is on, besides its name.
    pub(crate) fn change(&self) -> Option<What> {
        match self.kind {
            StickerKind::Size => Some(What::SetSize(Some(self.size.0), Some(self.size.1))),
            StickerKind::Ability => self.gain.clone().map(What::Abilities),
            StickerKind::Name | StickerKind::Art => None,
        }
    }
}

impl Stickers {
    pub(crate) fn count(&self, on: &[Stuck], chosen: Option<&str>) -> i32 {
        let names = || on.iter().map(|s| &s.sticker).filter(|s| s.kind == StickerKind::Name);
        let count = match self {
            Self::All => on.len(),
            Self::Of(kind) => on.iter().filter(|s| s.sticker.kind == *kind).count(),
            Self::Letter(wanted) => names().flat_map(|s| s.letters()).filter(|l| l == wanted).count(),
            Self::Letters(side, n) => {
                let len = |s: &&Arc<Sticker>| s.letters().count().cmp(n);
                names().filter(|s| len(s) == *side || len(s).is_eq()).count()
            }
            Self::Chosen => {
                let wanted = chosen.and_then(|c| c.chars().next()).map(|c| c.to_ascii_uppercase());
                names().filter(|s| wanted.is_some() && s.letters().next() == wanted).count()
            }
        };
        count as i32
    }
}

fn ticket() -> CounterKind {
    CounterKind::Named("TICKET".into())
}

/// Where the first blank of a name is, at least two underscores.
fn blank(name: &str) -> Option<(usize, usize)> {
    let start = name.find("__")?;
    let rest = &name[start..];
    Some((start, start + rest.len() - rest.trim_start_matches('_').len()))
}

/// A name with the words of these stickers. `None` if it has no name stickers.
/// Java: `Card.recomputeStickerName`.
pub(crate) fn renamed(name: &str, on: &[Stuck]) -> Option<String> {
    let mut words: Vec<_> = on.iter().filter(|s| s.sticker.kind == StickerKind::Name).collect();
    if words.is_empty() {
        return None;
    }
    words.sort_by_key(|s| s.time);
    let mut name = name.to_owned();
    for s in words {
        if let Some((from, to)) = blank(&name) {
            name.replace_range(from..to, &s.sticker.word);
            continue;
        }
        let mut parts: Vec<_> = if name.trim().is_empty() { Vec::new() } else { name.split(' ').collect() };
        parts.insert(s.position.min(parts.len()), &s.sticker.word);
        name = parts.join(" ");
    }
    Some(name)
}

impl Act for Put {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let (you, source) = (ctx.you, ctx.source.obj.id);
        ctx.set("StickerUniqueVowels", 0);
        ctx.set("StickersPlaced", 0);
        let mut placed = 0;
        let targets = match &self.to {
            To::These(d) => g.defined_cards(d, ctx, steps),
            To::Choose(zone, f) => {
                // CR 123.3b
                let own: Vec<_> = g.find(*zone, f, ctx).into_iter().filter(|id| g.card(*id).owner == you).collect();
                let own: Vec<_> = own.into_iter().map(|id| Target::Card(g.obj(id))).collect();
                let least = usize::from(!self.optional);
                let chosen =
                    if own.is_empty() { Vec::new() } else { g.choose_objects(io, you, source, &own, (least, 1))? };
                chosen.into_iter().filter_map(|t| if let Target::Card(o) = t { Some(o) } else { None }).collect()
            }
        };
        for o in targets {
            // "itself" is what it has become, but Java wants the card that it was
            let gone = o.id == source && !g.is_current(ctx.source.obj);
            if gone || !g.is_current(o) || g.card(o.id).owner != you {
                continue;
            }
            let mut tickets = if self.free { i32::MAX } else { g.count_on(Target::Player(you), &ticket()) };
            if let Some(most) = &self.most {
                tickets = tickets.min(g.amount(most, ctx, steps));
            }
            let open = g.stickers_for(you, tickets, self.kind);
            if open.is_empty() {
                continue;
            }
            let choices = open.iter().map(|(_, s)| Choice::Text(s.text.clone())).collect();
            let least = usize::from(!self.optional);
            let picked = g.ask(io, you, Question::Choose(Wanted::Sticker), Some(o.id), choices, least, 1)?;
            let Some((from, sticker)) = picked.first().map(|i| open[*i].clone()) else { continue };
            if sticker.tickets > 0 && !self.free {
                g.remove_player_counters(you, &ticket(), sticker.tickets);
            }
            let mut position = 0;
            if sticker.kind == StickerKind::Name {
                let name = g.name(o.id).to_owned();
                let words = name.split(' ').filter(|w| !w.is_empty()).count() as i32;
                if blank(&name).is_none() && words > 0 {
                    position = g.choose_number(io, you, o.id, (0..=words).collect())?.try_into().unwrap_or(0);
                }
                ctx.set("StickerUniqueVowels", sticker.vowels());
            }
            g.note(Kind::Other, |s| {
                s.player(you).verb("puts").t(" a sticker on ").card(o.id).t(": ").text(sticker.text.clone())
            });
            let kind = sticker.kind;
            let time = g.tick();
            g.card_mut(o.id).stickers.push(Stuck { sticker, from, time, position });
            g.refresh();
            placed += 1;
            ctx.set("StickersPlaced", placed);
            let card = g.snap(o.id);
            let cause =
                Cause { card: Some(Arc::clone(&card)), player: Some(you), sticker: Some(kind), ..Cause::default() }
                    .with(Key::Card, [Thing::Card(card)])
                    .with(Key::Player, [Thing::Player(you)]);
            g.happen_watched(TriggerType::StickerPlaced, cause);
        }
        Ok(())
    }
}

/// A place on a sheet, and the sticker there.
type OnSheet = ((CardId, usize), Arc<Sticker>);

impl Game {
    /// This name with the words that are on the card since before this time.
    pub fn stickered_name(&self, name: &str, id: CardId, before: u64) -> String {
        let on: Vec<_> = self.card(id).stickers.iter().filter(|s| s.time < before).cloned().collect();
        renamed(name, &on).unwrap_or_else(|| name.to_owned())
    }

    /// The stickers of a player that are not on one of their cards. Java: `StickerSheet.collectAvailable`.
    fn stickers_for(&self, p: PlayerId, tickets: i32, kind: Option<StickerKind>) -> Vec<OnSheet> {
        // in public zones that are theirs. What somebody else controls or what has phased out is not looked at.
        let there = |id: &CardId| {
            let hidden = [Zone::Nowhere, Zone::PhasedOut, Zone::Library, Zone::Hand].contains(&self.card(*id).zone);
            !hidden && self.is_in_zone_of(*id, p)
        };
        let cards = (0..self.cards.len()).map(|i| CardId(i as u32)).filter(there);
        let used: Vec<_> = cards.flat_map(|id| &self.card(id).stickers).map(|s| s.from).collect();
        let sheets = self.player(p).sheets.iter().map(|id| (*id, &self.card(*id).whole));
        let all = sheets.flat_map(|(id, rules): (CardId, &Arc<CardRules>)| {
            rules.stickers.iter().enumerate().map(move |(i, s)| ((id, i), s))
        });
        let open = |(from, s): &((CardId, usize), &Arc<Sticker>)| {
            !used.contains(from) && s.works() && s.tickets <= tickets && kind.is_none_or(|k| k == s.kind)
        };
        all.filter(open).map(|(from, s)| (from, Arc::clone(s))).collect()
    }
}
