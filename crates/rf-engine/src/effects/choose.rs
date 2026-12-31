//! Choosing things that the same card refers to later.

use std::sync::Arc;

use rf_cards::ApiType;
use rf_cards::mana::Colors;
use rf_cards::script::Layout;

use super::{Act, Io};
use crate::chars::creature_types;
use crate::decide::{Choice, FOR_MANA, Question, Wanted};
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader, zone};
use crate::rules::{Amount, Defined, Effect, Face, Filter, Op, Zone};
use crate::state::{CardId, Ctx, Game, Obj, PlayerId, Root, Step, Target};
use crate::turn::Stop;

/// Java: `ChooseCardEffect`.
#[derive(Debug)]
struct ChooseCard {
    who: Defined,
    from: Vec<Zone>,
    /// Out of every card in the game instead.
    of_all: bool,
    filter: Option<Filter>,
    defined: Option<Defined>,
    /// Only what the chooser controls, or someone else does.
    controlled_by: Option<Option<Defined>>,
    /// Only what the player next to the chooser controls, to the left if this is true.
    across: Option<bool>,
    /// What each player chose is kept apart.
    by_player: bool,
    /// Who chooses first, if not the active player.
    first: Option<Defined>,
    apart: Option<Apart>,
    /// `None` is a random number of them.
    amount: Option<Amount>,
    at_random: bool,
    /// Also what is on the stack, whatever it is like.
    spells_too: bool,
    min: Option<Amount>,
    each: Vec<String>,
    /// As many of their own as of others.
    own_and_others: bool,
    mandatory: bool,
    forget_others: bool,
    remember: bool,
    imprint: bool,
    forget: bool,
    reveals: Option<Shown>,
}

/// When everyone sees which cards were chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    AtOnce,
    AfterAll,
}

/// Cards that are chosen one after the other, where each says which others can follow.
#[derive(Debug)]
enum Apart {
    /// No two with the same power, or mana value.
    Power,
    ManaValue,
    /// One for each power that there is.
    EachPower,
    /// Creatures of the chooser with no more power than this together.
    Total(Amount),
}

/// Java: `ChoosePlayerEffect`.
#[derive(Debug)]
struct ChoosePlayer {
    /// Only the one who chooses knows whom. Only for the log.
    secret: bool,
    who: Defined,
    choices: Defined,
    at_random: bool,
    optional: bool,
    forget_others: bool,
    remember: bool,
    then: Option<Arc<Effect>>,
    otherwise: Option<Arc<Effect>>,
}

/// Java: `ChooseSourceEffect`. Something that could deal damage.
#[derive(Debug)]
struct ChooseSource {
    who: Defined,
    filter: Option<Filter>,
    remember: bool,
}

/// Java: `ChooseTypeEffect`.
#[derive(Debug)]
struct ChooseType {
    /// Only the one who chooses knows what. Only for the log.
    secret: bool,
    who: Defined,
    types: Vec<String>,
    /// Those of certain cards instead.
    from: Option<TypesOf>,
    /// Only types that these have, or that most of these cards of a player have.
    among: Option<Among>,
    at_random: bool,
    /// Next to the one that was chosen first.
    second: bool,
    /// Nothing that was noted before, and what is chosen is noted. Maybe it counts as chosen as well.
    note: Option<bool>,
}

#[derive(Debug)]
enum Among {
    These(Defined),
    MostOf(Defined, Zone),
}

#[derive(Debug)]
enum TypesOf {
    /// Creature types of all cards that the targeted players own.
    Decks,
    /// Card types that all of these share.
    Shared(Defined),
}

/// Java: `ChooseColorEffect`.
#[derive(Debug)]
struct ChooseColor {
    who: Defined,
    colors: Vec<&'static str>,
    /// Only colours of these cards, or none of theirs.
    of: Option<Defined>,
    not_of: Option<Defined>,
    min: usize,
    max: usize,
    at_random: bool,
}

/// Java: `ChooseNumberEffect`.
#[derive(Debug)]
struct ChooseNumber {
    who: Defined,
    min: Amount,
    max: Amount,
    at_random: bool,
    /// Java: `AILogic`.
    logic: Option<String>,
    /// None of the numbers that the source remembers.
    new: bool,
    secretly: Option<Secretly>,
}

/// What happens once everyone has chosen a number: for each player, with the player remembered.
#[derive(Debug)]
struct Secretly {
    each: Option<Arc<Effect>>,
    lowest: Option<Arc<Effect>>,
    others: Option<Arc<Effect>>,
    highest: Option<Arc<Effect>>,
    remember_highest: bool,
    /// If all numbers are the same, or if they are not.
    same: Option<Arc<Effect>>,
    different: Option<Arc<Effect>>,
    /// One of these players guesses the number, and is right or wrong.
    guess: Option<Guess>,
    remember: bool,
}

#[derive(Debug)]
struct Guess {
    who: Defined,
    right: Option<Arc<Effect>>,
    wrong: Option<Arc<Effect>>,
}

/// Java: `ChooseEvenOddEffect`.
#[derive(Debug)]
struct Parity {
    who: Defined,
}

/// Java: `ChooseCardNameEffect`.
#[derive(Debug)]
struct Name {
    who: Defined,
    valid: Option<Filter>,
    /// One of these instead.
    list: Option<Vec<String>>,
    /// None that was chosen before.
    new: bool,
    /// Nobody chooses.
    at_random: bool,
    /// Any card that fits, and not only those in this game.
    all: Option<Vec<FaceFilter>>,
    /// The names of these cards.
    among: Option<Defined>,
}

/// `Creature.Legendary+cmcEQX`, for cards that are not in the game. Java: `CardFacePredicates.ValidPredicate`.
#[derive(Debug)]
struct FaceFilter {
    /// Types that it has, or has not.
    types: Vec<(bool, String)>,
    mana_value: Option<Amount>,
    /// It has the same mana cost as this.
    cost_of: Option<Defined>,
}

fn faces(l: Lower<'_>, text: &str) -> Lowered<Vec<FaceFilter>> {
    let one = |text: &str| {
        let (base, props) = text.split_once('.').unwrap_or((text, ""));
        let mut out = FaceFilter { types: Vec::new(), mana_value: None, cost_of: None };
        if base != "Card" {
            out.types.push((false, base.to_owned()));
        }
        for p in props.split('+').filter(|p| !p.is_empty()) {
            if let Some(n) = p.strip_prefix("cmcEQ") {
                out.mana_value = Some(l.amount(n)?);
            } else if p == "ManaCost=Equipped" {
                out.cost_of = Some(Defined::AttachedTo);
            } else if p.contains("ManaCost") || base == "Permanent" {
                return Err(format!("name of a card {text}"));
            } else {
                let (not, name) = p.strip_prefix("non").map_or((false, p), |p| (true, p));
                out.types.push((not, name.to_owned()));
            }
        }
        Ok(out)
    };
    text.split(',').map(one).collect()
}

/// Whether something gets the name that is chosen, so that it matters which one that is.
fn becomes_name(l: Lower<'_>) -> bool {
    l.script().statics.iter().any(|s| s.params.get("SetName") == Some("ChosenName"))
}

/// Java: `CardType.hasStringType`.
fn has_type(types: &rf_cards::types::TypeLine, name: &str) -> bool {
    types.core.iter().any(|t| format!("{t:?}") == name)
        || types.supertypes.iter().any(|t| format!("{t:?}") == name)
        || types.has_subtype(name)
}

/// Java: `CleanUpEffect`.
#[derive(Debug)]
struct Cleanup {
    memory: bool,
    these: Option<Defined>,
    cards: bool,
    imprinted: bool,
    player: bool,
    types: bool,
    colors: bool,
    names: bool,
    /// Delayed triggers of the source.
    delayed: bool,
    flips: bool,
}

const COLORS: [&str; 5] = ["white", "blue", "black", "red", "green"];

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let nested = |key: &str| r.get(key).map(|name| l.nested(name)).transpose();
    let op: Arc<dyn Act> = match api {
        ApiType::ChooseCard => {
            // only what the window says
            r.get("ChoiceTitleAppend");
            // Java only looks at it to find the X of the spell, which is what X means here anyway
            r.get("ETB");
            let who = match r.get("Defined") {
                Some(d) => {
                    aim.mark();
                    l.defined_with(d, aim.targets)?
                }
                None => aim.who("You")?,
            };
            let from = r.get("ChoiceZone").unwrap_or("Battlefield").split(',').map(zone).collect::<Lowered<_>>()?;
            let each = match r.get("ChooseEach") {
                // in the order of the hash set that Java keeps them in
                Some("Party") => ["Warrior", "Rogue", "Wizard", "Cleric"].map(str::to_owned).to_vec(),
                Some(list) => list.split(" & ").map(str::to_owned).collect(),
                None if r.flag("EachBasicType")? => {
                    // the order Java's hash set has them in
                    ["Mountain", "Swamp", "Forest", "Plains", "Island"].map(str::to_owned).to_vec()
                }
                None => Vec::new(),
            };
            let basics = r.get("EachBasicType").is_some();
            r.get("RevealTitle");
            let secret = r.get("Secretly").is_some();
            Arc::new(ChooseCard {
                who,
                from,
                reveals: r.get("Reveal").map(|_| if secret { Shown::AfterAll } else { Shown::AtOnce }),
                of_all: r.get("AllCards").is_some(),
                filter: r.get("Choices").map(|f| l.filter(f)).transpose()?,
                defined: r.get("DefinedCards").map(|d| l.defined_with(d, aim.targets)).transpose()?,
                controlled_by: match r.get("ControlledByPlayer") {
                    None => None,
                    Some("Chooser") => Some(None),
                    Some("Left" | "Right") => None,
                    Some(d) => Some(Some(l.defined_with(d, aim.targets)?)),
                },
                across: r.get("ControlledByPlayer").filter(|d| matches!(*d, "Left" | "Right")).map(|d| d == "Left"),
                by_player: r.get("ChosenMap").is_some(),
                first: r.get("StartingWith").map(|d| l.defined(d)).transpose()?,
                apart: if let Some(n) = r.get("WithTotalPower") {
                    Some(Apart::Total(l.amount(n)?))
                } else if r.get("WithDifferentPowers").is_some() {
                    Some(Apart::Power)
                } else if r.get("WithDifferentManaValues").is_some() || r.get("WithDifferentCMC").is_some() {
                    Some(Apart::ManaValue)
                } else {
                    r.get("EachDifferentPower").map(|_| Apart::EachPower)
                },
                amount: match r.get("Amount").unwrap_or("1") {
                    "Random" => None,
                    n => Some(l.amount(n)?),
                },
                at_random: r.get("AtRandom").is_some(),
                spells_too: r.get("IncludeSpellsOnStack").is_some(),
                min: r.get("MinAmount").map(|n| l.amount(n)).transpose()?,
                each,
                own_and_others: r.get("ControlAndNot").is_some(),
                mandatory: {
                    // Java only looks for `Mandatory$` here
                    r.get("Optional");
                    r.get("Mandatory").is_some() || basics
                },
                forget_others: r.get("ForgetOtherRemembered").is_some(),
                remember: r.get("RememberChosen").is_some(),
                imprint: r.get("ImprintChosen").is_some(),
                forget: r.get("ForgetChosen").is_some(),
            })
        }
        ApiType::ChooseEvenOdd => {
            r.get("Notify");
            Arc::new(Parity { who: aim.who("You")? })
        }
        ApiType::NameCard => {
            r.get("ValidDescription");
            r.get("SelectPrompt");
            let list = r.get("ChooseFromList").map(|t| t.split(',').map(|n| n.trim().replace(';', ",")).collect());
            let any = list.is_none() && super::make_card::makes_chosen_name(l);
            Arc::new(Name {
                who: aim.who("You")?,
                // what is asked of any card there is cannot be a filter for cards in the game
                valid: r.get("ValidCards").filter(|_| !any).map(|f| l.filter(f)).transpose()?,
                new: (list.is_some() || r.peek("ValidCards").is_some() && r.peek("AtRandom").is_some())
                    && r.get("ExcludeChosen").is_some(),
                at_random: r.get("AtRandom").is_some(),
                // the card with that name is made, so it can be any card that there is
                all: match r.get("ValidCards") {
                    Some(text) if list.is_none() && (super::make_card::makes_chosen_name(l) || becomes_name(l)) => {
                        Some(faces(l, text)?)
                    }
                    None if list.is_none() && r.get("AtRandom").is_some() => {
                        return Err("param NameCard AtRandom of all cards".to_owned());
                    }
                    _ => None,
                },
                among: r.get("ChooseFromDefinedCards").map(|d| l.defined_with(d, aim.targets)).transpose()?,
                list,
            })
        }
        ApiType::Cleanup => {
            let on = |key: &str| r.get(key).is_some();
            Arc::new(Cleanup {
                memory: on("ClearRemembered"),
                these: r.get("ForgetDefined").map(|d| l.defined(d)).transpose()?,
                cards: on("ClearChosenCard"),
                imprinted: on("ClearImprinted"),
                player: on("ClearChosenPlayer"),
                types: on("ClearChosenType"),
                colors: on("ClearChosenColor"),
                names: on("ClearNamedCard"),
                delayed: on("ClearTriggered"),
                flips: on("ClearCoinFlips"),
            })
        }
        ApiType::ChoosePlayer => Arc::new(ChoosePlayer {
            secret: r.get("Secretly").is_some(),
            who: {
                // the rest is only whether others are told
                r.get("DontNotify");
                aim.targets_first("You")?
            },
            choices: l.defined_with(r.get("Choices").unwrap_or("Player"), aim.targets)?,
            at_random: r.get("Random").is_some(),
            optional: r.get("Optional").is_some(),
            forget_others: r.get("ForgetOtherRemembered").is_some(),
            remember: r.get("RememberChosen").is_some(),
            then: nested("ChooseSubAbility")?,
            otherwise: nested("CantChooseSubAbility")?,
        }),
        ApiType::ChooseSource => Arc::new(ChooseSource {
            who: aim.who("You")?,
            filter: r.get("Choices").map(|f| l.filter(f)).transpose()?,
            remember: r.flag("RememberChosen")?,
        }),
        ApiType::ChooseType => {
            // only for people and Forge's AI
            r.get("ETB");
            let secret = r.get("Secretly").is_some();
            let from = match r.need("Type")? {
                "CreatureInTargetedDeck" => Some(TypesOf::Decks),
                "Shared" => Some(TypesOf::Shared(l.defined(r.need("TypesFromDefined")?)?)),
                _ => None,
            };
            let mut types: Vec<String> = match (r.get("ValidTypes"), r.need("Type")?) {
                _ if from.is_some() => Vec::new(),
                (Some(list), _) => list.split(',').map(str::to_owned).collect(),
                (None, kind) => l.types_to_choose(kind).ok_or_else(|| r.bad("Type", kind))?,
            };
            let at_random = r.get("AtRandom").is_some();
            if at_random && r.get("ValidTypes").is_none() {
                // Java: `CardType.Constant` keeps them in sets, and the order matters for what is picked
                match r.need("Type")? {
                    "Land" => {
                        let basic = l.types_to_choose("Basic Land").unwrap_or_default().len();
                        crate::rng::hash_set_order(&mut types[..basic]);
                        crate::rng::hash_set_order(&mut types[basic..]);
                    }
                    "Card" => {}
                    _ => crate::rng::hash_set_order(&mut types),
                }
            }
            if let Some(list) = r.get("InvalidTypes") {
                types.retain(|t| !list.split(',').any(|i| i == t));
            }
            let among = match (r.get("TypesFromDefined"), r.get("MostPrevalentInDefinedZone")) {
                _ if from.is_some() => None,
                (None, None) => None,
                (Some(d), _) => Some(Among::These(l.defined_with(d, aim.targets)?)),
                (None, Some(text)) => {
                    let (who, from) = text.split_once('_').unwrap_or((text, "Battlefield"));
                    let who = if who == "RememberedPlayer" { "Remembered" } else { who };
                    Some(Among::MostOf(l.defined(who)?, crate::lower::zone(from)?))
                }
            };
            if among.is_some() && r.peek("Type") != Some("Creature") {
                return Err("param ChooseType TypesFromDefined".to_owned());
            }
            Arc::new(ChooseType {
                secret,
                who: aim.who("You")?,
                types,
                from,
                among,
                at_random,
                second: r.get("ChooseType2").is_some(),
                note: r.get("Note").map(|_| r.get("ChooseNoted").is_some()),
            })
        }
        ApiType::ChooseColor => {
            let listed: Option<Vec<&str>> = r.get("Choices").map(|c| c.split(',').collect());
            let excluded: Vec<&str> = r.get("Exclude").map(|c| c.split(',').collect()).unwrap_or_default();
            let open = |c: &&str| listed.as_ref().is_none_or(|l| l.contains(c)) && !excluded.contains(c);
            let colors: Vec<_> = COLORS.into_iter().filter(open).collect();
            let two = r.get("TwoColors").is_some();
            let max = if two {
                2
            } else if r.get("OrColors").is_some() {
                colors.len()
            } else {
                1
            };
            let min = if r.get("UpTo").is_some() {
                0
            } else if two {
                2
            } else {
                1
            };
            Arc::new(ChooseColor {
                who: aim.who("You")?,
                colors,
                of: r.get("ColorsFrom").map(|d| l.defined(d)).transpose()?,
                not_of: r.get("ExcludeColorsFrom").map(|d| l.defined(d)).transpose()?,
                min,
                max,
                at_random: r.get("Random").is_some(),
            })
        }
        ApiType::ChooseNumber => {
            r.get("ListTitle");
            // Forge asks in another way then, and its AI looks at the mana it has
            r.get("ChooseAnyNumber");
            r.get("Notify");
            // then it is only a secret for people
            let kept = r.get("KeepSecret").is_some();
            let secretly = (r.flag("Secretly")? && !kept).then(|| -> Lowered<Secretly> {
                Ok(Secretly {
                    each: nested("ChooseNumberSubAbility")?,
                    lowest: nested("Lowest")?,
                    others: nested("NotLowest")?,
                    highest: nested("Highest")?,
                    remember_highest: r.get("RememberHighest").is_some(),
                    same: nested("MatchedAbility")?,
                    different: nested("UnmatchedAbility")?,
                    guess: match r.get("Guesser") {
                        Some(d) => Some(Guess {
                            who: l.defined(d)?,
                            right: nested("GuessCorrect")?,
                            wrong: nested("GuessWrong")?,
                        }),
                        None => None,
                    },
                    remember: r.get("RememberChosen").is_some(),
                })
            });
            Arc::new(ChooseNumber {
                secretly: secretly.transpose()?,
                who: aim.who("You")?,
                min: l.amount(r.get("Min").unwrap_or("0"))?,
                max: l.amount(r.get("Max").unwrap_or("99"))?,
                at_random: r.get("Random").is_some(),
                logic: r.get("AILogic").map(str::to_owned),
                // Java: whatever it says, what is left out are the numbers that the source remembers
                new: r.get("RemoveChoices").is_some(),
            })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Game {
    /// Asks for cards and players to do something with.
    pub(crate) fn choose_objects(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        source: CardId,
        from: &[Target],
        count: (usize, usize),
    ) -> Result<Vec<Target>, Stop> {
        self.choose_objects_about(io, p, source, from, count, None)
    }

    /// The same, with words about what the choice is for.
    pub(crate) fn choose_objects_about(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        source: CardId,
        from: &[Target],
        (min, max): (usize, usize),
        about: Option<&str>,
    ) -> Result<Vec<Target>, Stop> {
        let choices = from.iter().map(|t| match t {
            Target::Card(o) => Choice::Card(o.id),
            Target::Player(p) => Choice::Player(*p),
            Target::Ability(a) => self.ability_choice(*a),
        });
        let max = max.min(from.len());
        let question = Question::Choose(Wanted::Objects);
        let (choices, min) = (choices.collect(), min.min(max));
        let picked = self.ask_about(io, p, question, Some(source), choices, min, max, about.map(str::to_owned))?;
        Ok(picked.into_iter().map(|i| from[i]).collect())
    }

    /// Permanents, spells, sources of abilities on the stack and what those are about, and emblems.
    fn damage_sources(&self, filter: Option<&Filter>, ctx: &Ctx) -> Vec<CardId> {
        let mut out = self.battlefield.clone();
        let mut add = |id: CardId| {
            if !out.contains(&id) {
                out.push(id);
            }
        };
        let cards = |list: &[Target]| {
            let cards = list.iter().filter_map(|t| if let Target::Card(o) = t { Some(o.id) } else { None });
            cards.collect::<Vec<_>>()
        };
        // Java still has what is resolving on the stack
        add(ctx.source.obj.id);
        cards(&ctx.targets).into_iter().for_each(&mut add);
        for item in self.stack.iter().rev() {
            add(item.ctx.source.obj.id);
            let about =
                item.ctx.cause.iter().flat_map(|c| c.card.iter().map(|s| s.obj.id).chain(cards(c.target.as_slice())));
            about.for_each(&mut add);
            item.steps.iter().flat_map(|s| cards(&s.targets)).for_each(&mut add);
        }
        self.cards_in(Zone::Command).into_iter().for_each(add);
        out.retain(|id| filter.is_none_or(|f| self.matches(f, &self.snap(*id), ctx)));
        out
    }

    pub(crate) fn choose_number(
        &self,
        io: Io<'_, '_>,
        p: PlayerId,
        source: CardId,
        numbers: Vec<i32>,
    ) -> Result<i32, Stop> {
        let choices = numbers.iter().copied().map(Choice::Number).collect();
        let picked = self.ask(io, p, Question::Choose(Wanted::Number), Some(source), choices, 1, 1)?;
        Ok(picked.first().map_or(0, |i| numbers[*i]))
    }
}

fn cards(ts: &[Target]) -> Vec<Obj> {
    ts.iter().filter_map(|t| if let Target::Card(o) = t { Some(*o) } else { None }).collect()
}

impl Act for ChooseSource {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            let sources = g.damage_sources(self.filter.as_ref(), ctx);
            let choices = sources.into_iter().map(Choice::Card).collect();
            let picked = g.ask_cards(io, p, Question::Source, Some(ctx.source.obj.id), choices, 1, 1)?;
            let Some(card) = picked.first().map(|id| g.obj(*id)) else { continue };
            if self.remember {
                g.remember(ctx, [Target::Card(card)]);
            }
            g.chosen_mut(ctx).cards = vec![card];
        }
        Ok(())
    }
}

impl Game {
    /// Java: `Game.getCardsInGame`, in its order.
    fn all_cards(&self) -> Vec<CardId> {
        let zones = [Zone::Graveyard, Zone::Hand, Zone::Library, Zone::Battlefield, Zone::Exile, Zone::Command];
        let mut all = Vec::new();
        for p in self.player_ids() {
            for zone in zones {
                let of = |id: &CardId| {
                    let card = self.card(*id);
                    (if zone == Zone::Battlefield { card.controller } else { card.owner }) == p
                };
                all.extend(self.cards_in(zone).into_iter().filter(of));
            }
        }
        all.extend(self.cards_in(Zone::Stack));
        all
    }
}

impl Act for ChooseCard {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let source = ctx.source.obj.id;
        let first = self.first.as_ref().and_then(|d| g.defined_players(d, ctx, steps).first().copied());
        let choosers = g.in_turn_order(g.defined_players(&self.who, ctx, steps), first);
        let mut all: Vec<Target> = match &self.defined {
            Some(d) => g.defined(d, ctx, steps).into_iter().filter(|t| matches!(t, Target::Card(_))).collect(),
            None => {
                let found =
                    if self.of_all { g.all_cards() } else { self.from.iter().flat_map(|z| g.cards_in(*z)).collect() };
                let fits = |id: &CardId| self.filter.as_ref().is_none_or(|f| g.matches(f, &g.snap(*id), ctx));
                found.into_iter().filter(fits).map(|id| Target::Card(g.obj(id))).collect()
            }
        };
        if self.spells_too {
            let spells = g.cards_in(Zone::Stack).into_iter().map(|id| Target::Card(g.obj(id)));
            let spells: Vec<_> = spells.filter(|t| !all.contains(t)).collect();
            all.splice(0..0, spells);
        }
        let most = match &self.amount {
            Some(n) => g.amount(n, ctx, steps),
            None => g.roll("ChooseCardEffect", all.len() + 1) as i32,
        };
        let least = self.min.as_ref().map_or(most, |n| g.amount(n, ctx, steps));
        let mut chosen: Vec<Target> = Vec::new();
        let mut by = Vec::new();
        let ids = |own: &[Target]| cards(own).iter().map(|o| o.id).collect::<Vec<_>>();
        for p in if most > 0 { choosers } else { Vec::new() } {
            let mut open = all.clone();
            if let Some(by) = &self.controlled_by {
                let by = by.as_ref().map_or_else(|| vec![p], |d| g.defined_players(d, ctx, steps));
                open.retain(|t| matches!(t, Target::Card(o) if by.contains(&g.card(o.id).controller)));
            }
            if let Some(left) = self.across {
                let next = g.next_to(p, left);
                open.retain(|t| matches!(t, Target::Card(o) if g.card(o.id).controller == next));
            }
            let (min, max) = (least.max(0) as usize, most as usize);
            let own: Vec<Target> = 'one: {
                if let Some(apart) = &self.apart {
                    break 'one self.one_by_one(g, io, p, ctx, (apart, open), (least, most))?;
                }
                if !self.each.is_empty() {
                    let mut own = Vec::new();
                    for name in &self.each {
                        let mut of = open.clone();
                        of.retain(|t| matches!(t, Target::Card(o) if g.snap(o.id).types().has(name)));
                        if !of.is_empty() {
                            let min = usize::from(self.mandatory);
                            own.extend(g.choose_objects(io, p, source, &of, (min, 1))?);
                        }
                    }
                    break 'one own;
                }
                if self.own_and_others {
                    let (mine, others): (Vec<Target>, Vec<Target>) =
                        open.into_iter().partition(|t| matches!(t, Target::Card(o) if g.card(o.id).controller == p));
                    let mut own = Vec::new();
                    for open in [mine, others] {
                        let min = if self.mandatory { min.min(open.len()) } else { 0 };
                        own.extend(g.choose_objects(io, p, source, &open, (min, max))?);
                    }
                    break 'one own;
                }
                if self.at_random && !open.is_empty() {
                    break 'one g.random_some("ChooseCardEffect", &open, max);
                }
                let min = if self.mandatory { min.min(open.len()) } else { 0 };
                g.choose_objects(io, p, source, &open, (min, max))?
            };
            // Java: `Card.addToChosenMap`, whatever way they were chosen
            if self.by_player {
                let map = &mut g.chosen_mut(ctx).by_player;
                map.retain(|(q, _)| *q != p);
                map.push((p, cards(&own)));
                // Java keeps them in a `HashMap` by the number of the player
                map.sort_by_key(|(q, _)| q.0);
            }
            if self.reveals == Some(Shown::AtOnce) {
                g.show_everyone(p, &ids(&own));
            }
            chosen.extend(own.iter().copied());
            by.push((p, own));
        }
        if self.reveals == Some(Shown::AfterAll) {
            by.iter().for_each(|(p, own)| g.show_everyone(*p, &ids(own)));
        }
        g.chosen_mut(ctx).cards = cards(&chosen);
        if most <= 0 {
            return Ok(());
        }
        if self.forget_others {
            g.forget_all(ctx);
        }
        if self.remember {
            g.remember(ctx, chosen.iter().copied());
        }
        if self.imprint {
            let cards = chosen.iter().filter_map(|t| if let Target::Card(o) = t { Some(*o) } else { None });
            g.imprint(ctx, cards.collect::<Vec<_>>());
        }
        if self.forget {
            chosen.iter().for_each(|t| g.forget(ctx, *t));
        }
        Ok(())
    }
}

impl ChooseCard {
    fn one_by_one(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        p: PlayerId,
        ctx: &Ctx,
        (apart, mut open): (&Apart, Vec<Target>),
        (least, most): (i32, i32),
    ) -> Result<Vec<Target>, Stop> {
        let source = ctx.source.obj.id;
        let mut chosen: Vec<Target> = Vec::new();
        let power = |g: &Game, t: &Target| g.target_card(*t).map_or(0, |id| g.card(id).now.power);
        let value = |g: &Game, t: &Target| g.target_card(*t).map_or(0, |id| crate::chars::mana_value(&g.snap(id)));
        match apart {
            Apart::EachPower => {
                let mut powers: Vec<_> = open.iter().map(|t| power(g, t)).collect();
                powers.sort_unstable();
                powers.dedup();
                for n in powers {
                    let such: Vec<_> = open.iter().copied().filter(|t| power(g, t) == n).collect();
                    chosen.extend(g.choose_objects(io, p, source, &such, (1, 1))?);
                }
            }
            Apart::Power | Apart::ManaValue => {
                let of = |g: &Game, t: &Target| if matches!(apart, Apart::Power) { power(g, t) } else { value(g, t) };
                while !open.is_empty() && (chosen.len() as i32) < most {
                    let min = usize::from((chosen.len() as i32) < least);
                    let Some(one) = g.choose_objects(io, p, source, &open, (min, 1))?.first().copied() else { break };
                    chosen.push(one);
                    let n = of(g, &one);
                    open.retain(|t| of(g, t) != n);
                }
            }
            Apart::Total(n) => {
                let total = g.amount(n, ctx, &[]);
                let own = |g: &Game| -> Vec<Target> {
                    let own = g.battlefield.iter().filter(|id| {
                        g.card(**id).controller == p && g.card(**id).rules.is(rf_cards::CoreType::Creature)
                    });
                    own.map(|id| Target::Card(g.obj(*id))).collect()
                };
                loop {
                    // what has negative power can still make up for something
                    let left: Vec<_> = own(g).into_iter().filter(|t| !chosen.contains(t)).collect();
                    let negative: i32 = left.iter().map(|t| power(g, t)).filter(|n| *n < 0).sum();
                    let so_far: i32 = chosen.iter().map(|t| power(g, t)).sum();
                    let open: Vec<_> = left.into_iter().filter(|t| power(g, t) <= total - so_far - negative).collect();
                    if open.is_empty() {
                        break;
                    }
                    let min = usize::from(so_far > total);
                    match g.choose_objects(io, p, source, &open, (min, 1))?.first() {
                        Some(one) => chosen.push(*one),
                        // Java asks whether that was meant
                        None if g.ask_yes(io, p, Question::May("choose no more".to_owned()), Some(source))? => break,
                        None => {}
                    }
                }
            }
        }
        Ok(chosen)
    }
}

impl Act for Parity {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            let choices = vec![Choice::Text("odd".to_owned()), Choice::Text("even".to_owned())];
            let question = Question::Choose(Wanted::Either);
            let odd = g.ask(io, p, question, Some(ctx.source.obj.id), choices, 1, 1)? == [0];
            g.chosen_mut(ctx).odd = Some(odd);
            g.said_choice(p, if odd { "odd" } else { "even" }, false);
        }
        Ok(())
    }
}

impl Act for Name {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        // Only names of cards in this game make a difference, so any other is the same as none of them.
        // A player who should not know what the others brought has to be shown more than these.
        let mut names = Vec::new();
        // nor are the cards of this game, if any card there is can be named
        let from_game = self.valid.is_some() || self.all.is_none();
        for (i, c) in g.cards.iter().enumerate().filter(|(_, c)| from_game && !c.token) {
            let mut snap = crate::state::Snap::clone(&g.snap(CardId(i as u32)));
            snap.rules = Arc::clone(&c.printed);
            if self.valid.as_ref().is_none_or(|f| g.matches(f, &snap, ctx)) {
                names.push(c.printed.name.clone());
            }
        }
        names.sort_unstable();
        names.dedup();
        names.push(String::new());
        if let Some(filters) = &self.all {
            let worth: Vec<_> =
                filters.iter().map(|f| f.mana_value.as_ref().map(|n| g.amount(n, ctx, steps))).collect();
            let sorted = |cost: &rf_cards::mana::ManaCost| {
                let mut symbols = cost.symbols.clone();
                symbols.sort_by_key(|s| s.rank());
                (cost.generic, symbols)
            };
            let costs: Vec<_> = filters
                .iter()
                .map(|f| {
                    let card = f.cost_of.as_ref().and_then(|d| g.defined_cards(d, ctx, steps).first().copied());
                    card.map(|o| g.card(o.id).rules.mana_cost.as_ref().map(sorted))
                })
                .collect();
            let fits = |face: &rf_cards::compile::Face| {
                filters.iter().zip(&worth).zip(&costs).any(|((f, worth), cost)| {
                    if f.cost_of.is_some() && *cost != Some(face.mana_cost.as_ref().map(sorted)) {
                        return false;
                    }
                    let value = face.mana_cost.as_ref().map_or(0, rf_cards::mana::ManaCost::mana_value);
                    f.types.iter().all(|(not, t)| has_type(&face.types, t) != *not) && worth.is_none_or(|n| n == value)
                })
            };
            let library = g.library.clone();
            // those of cards in this game are there as well, even if they are not from the library
            names.retain(|n| !n.is_empty());
            names.extend(library.names(fits).into_iter().map(str::to_owned));
            names.retain(|n| !self.new || !g.chosen(ctx).names.contains(n));
            names.sort_unstable();
            names.dedup();
        }
        if let Some(d) = &self.among {
            names.clear();
            for s in g.as_they_were(d, ctx, steps) {
                if self.valid.as_ref().is_none_or(|f| g.matches(f, &s, ctx)) {
                    let whole = &g.card(s.obj.id).whole;
                    if whole.layout == Layout::Split {
                        let halves =
                            whole.faces.iter().filter(|f| matches!(f.face, Face::LeftSplit | Face::RightSplit));
                        names.extend(halves.map(|f| f.name.clone()));
                    } else {
                        names.push(whole.name.clone());
                    }
                }
            }
            names.sort_unstable();
            names.dedup();
            if names.is_empty() {
                return Ok(());
            }
        }
        if let Some(list) = &self.list {
            names.clone_from(list);
            names.retain(|n| !self.new || !g.chosen(ctx).names.contains(n));
        }
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            if self.at_random {
                let mut all: Vec<_> = (0..names.len()).collect();
                let picked = if self.all.is_some() {
                    let texts: Vec<_> = names.iter().map(String::as_str).collect();
                    // Java makes all that the card has named so far, the old ones first
                    let before = g.chosen(ctx).names.len();
                    let given = io[g.who_decides(p)].random_name(g, p, &texts, before);
                    // one that the engine cannot play yet is not there
                    let known = |g: &Game, i: usize| g.library.find(&names[i]).is_ok();
                    let mut picked = given;
                    while picked.is_none() && !all.is_empty() {
                        let i = all.swap_remove(g.rng.below(all.len()));
                        picked = known(g, i).then_some(i);
                    }
                    picked
                } else {
                    g.random_one("ChooseCardNameEffect", &all)
                };
                if let Some(i) = picked {
                    g.note(Kind::Other, |s| s.player(p).verb("names").text(format!(" {}", names[i])));
                    g.chosen_mut(ctx).names.push(names[i].clone());
                } else {
                    g.note(Kind::Other, |s| s.card(ctx.source.obj.id).t(": there is no such card to name"));
                }
                continue;
            }
            let choices = names.iter().map(|n| match n.as_str() {
                "" => Choice::Text("another card".to_owned()),
                n => Choice::Text(n.to_owned()),
            });
            if self.at_random {
                let all: Vec<_> = (0..names.len()).collect();
                if let Some(i) = g.random_one("ChooseCardNameEffect", &all) {
                    g.note(Kind::Other, |s| s.player(p).verb("names").text(format!(" {}", names[i])));
                    g.chosen_mut(ctx).names.push(names[i].clone());
                }
                continue;
            }
            let question = Question::Choose(Wanted::Name);
            let picked = g.ask(io, p, question, Some(ctx.source.obj.id), choices.collect(), 1, 1)?;
            if let Some(i) = picked.first() {
                g.note(Kind::Other, |s| s.player(p).verb("names").text(format!(" {}", names[*i])));
                g.chosen_mut(ctx).names.push(names[*i].clone());
                g.player_mut(p).named.clone_from(&names[*i]);
            }
        }
        Ok(())
    }
}

impl Act for Cleanup {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        if self.memory {
            g.forget_all(ctx);
        }
        if let Some(d) = &self.these {
            g.defined(d, ctx, steps).into_iter().for_each(|t| g.forget(ctx, t));
        }
        if self.imprinted {
            // Java: `CleanUpEffect` clears the card that did this and what has become of it
            g.card_mut(ctx.source.obj.id).imprinted.clear();
            g.change_memory(ctx, |_, imprinted| imprinted.clear());
        }
        if self.delayed {
            let id = ctx.source.obj.id;
            g.delayed.retain(|d| d.from.source.obj.id != id);
        }
        let chosen = g.chosen_mut(ctx);
        if self.flips {
            chosen.flips.clear();
        }
        if self.cards {
            chosen.cards.clear();
        }
        if self.player {
            chosen.player = None;
        }
        if self.types {
            chosen.types = None;
        }
        if self.colors {
            chosen.colors = None;
        }
        if self.names {
            chosen.names.clear();
        }
        Ok(())
    }
}

impl Act for ChoosePlayer {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let mut choices = g.defined_players(&self.choices, ctx, steps);
        // Java: `Game.getPlayersInTurnOrder` does not begin with whose turn it is
        choices.sort_unstable_by_key(|p| g.place_of(*p));
        let choices: Vec<_> = choices.into_iter().map(Target::Player).collect();
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            let min = usize::from(!self.optional);
            let chosen = if self.at_random {
                g.random_one("ChoosePlayerEffect", &choices).into_iter().collect()
            } else {
                g.choose_objects(io, p, ctx.source.obj.id, &choices, (min, 1))?
            };
            let Some(Target::Player(chosen)) = chosen.first().copied() else {
                if let Some(effect) = &self.otherwise {
                    g.run_nested(io, effect, ctx, steps)?;
                }
                continue;
            };
            g.chosen_mut(ctx).player = Some(chosen);
            let name = g.player(chosen).name.clone();
            g.said_choice(p, &name, self.secret);
            if self.forget_others {
                g.forget_all(ctx);
            }
            if self.remember {
                g.remember(ctx, [Target::Player(chosen)]);
            }
            if let Some(effect) = &self.then {
                g.run_nested(io, effect, ctx, steps)?;
            }
        }
        Ok(())
    }
}

impl ChooseType {
    /// The same for types that only certain cards have, which can be other ones for each player.
    fn choose_among(
        &self,
        g: &mut Game,
        io: Io<'_, '_>,
        ctx: &mut Ctx,
        steps: &[Step],
        who: Vec<PlayerId>,
    ) -> Result<(), Stop> {
        for p in who {
            let mut types = match &self.among {
                None => self.types.clone(),
                Some(Among::These(d)) => {
                    let mut types: Vec<String> = Vec::new();
                    for t in g.as_they_were(d, ctx, steps).iter().flat_map(|c| creature_types(c)) {
                        if !types.iter().any(|have| have == t) {
                            types.push(t.to_owned());
                        }
                    }
                    types
                }
                Some(Among::MostOf(d, zone)) => {
                    let whose = g.defined_players(d, ctx, steps).first().copied();
                    let cards = whose.map(|p| g.cards_of_player(p, *zone)).unwrap_or_default();
                    let mut counts: Vec<(String, usize)> = Vec::new();
                    for id in cards {
                        for t in creature_types(&g.snap(id)) {
                            match counts.iter_mut().find(|(have, _)| have == t) {
                                Some((_, n)) => *n += 1,
                                None => counts.push((t.to_owned(), 1)),
                            }
                        }
                    }
                    let most = counts.iter().map(|(_, n)| *n).max();
                    counts.into_iter().filter(|(_, n)| Some(*n) == most).map(|(t, _)| t).collect()
                }
            };
            if self.note.is_some() {
                let noted = g.chosen(ctx).noted_types.clone();
                types.retain(|t| !noted.contains(t));
            }
            if types.is_empty() {
                continue;
            }
            let choices = types.iter().cloned().map(Choice::Text).collect();
            let question = Question::Choose(Wanted::Type);
            let picked = g.ask(io, p, question, Some(ctx.source.obj.id), choices, 1, 1)?;
            let picked = picked.first().map(|i| types[*i].clone());
            picked.iter().for_each(|t| g.said_choice(p, t, self.secret));
            if self.note.is_some() {
                g.chosen_mut(ctx).noted_types.extend(picked.clone());
            }
            if self.note != Some(false) {
                g.chosen_mut(ctx).types = picked;
            }
        }
        Ok(())
    }
}

impl Act for ChooseType {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let who = g.in_turn_order(g.defined_players(&self.who, ctx, steps), None);
        if self.among.is_some() {
            return self.choose_among(g, io, ctx, steps, who);
        }
        let mut types = self.types.clone();
        match &self.from {
            None => {}
            Some(TypesOf::Decks) => {
                // Java: `Player.getAllCards` and the order of its zones
                let zones = [Zone::Battlefield, Zone::Library, Zone::Graveyard, Zone::Hand, Zone::Exile, Zone::Command];
                for (p, zone) in who.iter().flat_map(|p| zones.map(|z| (*p, z))) {
                    for id in g.cards_in(zone).into_iter().filter(|id| g.card(*id).owner == p) {
                        let snap = g.snap(id);
                        let mut own: Vec<_> =
                            crate::chars::creature_types(&snap).into_iter().map(str::to_owned).collect();
                        if snap.types().every_creature.is_some() {
                            crate::rng::hash_set_order(&mut own);
                        }
                        own.retain(|t| !types.contains(t));
                        types.extend(own);
                    }
                }
            }
            Some(TypesOf::Shared(d)) => {
                let cards: Vec<_> = g.as_they_were(d, ctx, steps);
                if let [first, rest @ ..] = &cards[..]
                    && !rest.is_empty()
                {
                    let core = first.types().core.iter().filter(|t| rest.iter().all(|c| c.types().is(**t)));
                    types = core.map(|t| t.name().to_owned()).collect();
                }
            }
        }
        if self.note.is_some() {
            types.retain(|t| !g.chosen(ctx).noted_types.contains(t));
        }
        if types.is_empty() {
            return Ok(());
        }
        for p in who {
            let chosen = if self.at_random {
                g.random_one("ChooseTypeEffect", &(0..types.len()).collect::<Vec<_>>())
            } else {
                let choices = types.iter().cloned().map(Choice::Text).collect();
                let question = Question::Choose(Wanted::Type);
                g.ask(io, p, question, Some(ctx.source.obj.id), choices, 1, 1)?.first().copied()
            };
            let chosen = chosen.map(|i| types[i].clone());
            chosen.iter().for_each(|t| g.said_choice(p, t, self.secret));
            if self.note.is_some() {
                g.chosen_mut(ctx).noted_types.extend(chosen.clone());
            }
            if self.note == Some(false) {
                continue;
            }
            if self.second {
                g.chosen_mut(ctx).second_type = chosen;
            } else {
                g.chosen_mut(ctx).types = chosen;
            }
        }
        Ok(())
    }
}

/// "white and blue"
fn said_colors(mask: u8) -> String {
    let names: Vec<&str> = COLORS.iter().enumerate().filter(|(k, _)| mask >> k & 1 == 1).map(|(_, c)| *c).collect();
    names.join(" and ")
}

impl Act for ChooseColor {
    fn colors(&self) -> Option<u8> {
        Some(COLORS.iter().enumerate().filter(|(_, c)| self.colors.contains(c)).fold(0, |set, (k, _)| set | 1 << k))
    }

    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let of = |g: &Game, d: &Defined, ctx: &Ctx| {
            let cards = g.as_they_were(d, ctx, steps);
            cards.iter().fold(Colors::NONE, |all, c| all.union(c.rules.colors))
        };
        let has = |set: Colors, name: &str| COLORS.iter().position(|c| *c == name).is_some_and(|k| set.0 >> k & 1 == 1);
        let mut colors = self.colors.clone();
        if let Some(d) = &self.of {
            let set = of(g, d, ctx);
            colors = COLORS.into_iter().filter(|c| has(set, c)).collect();
        }
        if let Some(d) = &self.not_of {
            let set = of(g, d, ctx);
            colors.retain(|c| !has(set, c));
        }
        if colors.is_empty() {
            return Ok(());
        }
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            if self.at_random {
                let mut open: Vec<usize> = (0..colors.len()).collect();
                let mut mask = 0;
                for _ in 0..self.min {
                    let Some(i) = g.random_one("ChooseColorEffect", &open) else { break };
                    open.retain(|o| *o != i);
                    mask |= COLORS.iter().position(|c| *c == colors[i]).map_or(0, |k| 1 << k);
                }
                if mask == 0 {
                    return Ok(());
                }
                g.chosen_mut(ctx).colors = Some(Colors(mask));
                g.said_choice(p, &said_colors(mask), false);
                continue;
            }
            let choices = colors.iter().map(|c| Choice::Text((*c).to_owned())).collect();
            // for mana it can be settled already
            let kind = ctx.choose.first().copied();
            let settled = kind.and_then(|k| colors.iter().position(|c| COLORS.get(k) == Some(c)));
            let question = Question::Choose(Wanted::Colors);
            // a window shows the color of mana that is about to be made as it shows any choice of mana
            let for_mana = matches!(&ctx.root, Some(Root::Activated(a)) if a.is_mana);
            let about = for_mana.then(|| FOR_MANA.to_owned());
            let picked = match settled {
                Some(i) => vec![i],
                None => g.ask_about(io, p, question, Some(ctx.source.obj.id), choices, self.min, self.max, about)?,
            };
            let chosen = picked.iter().filter_map(|i| COLORS.iter().position(|c| *c == colors[*i]));
            let mask = chosen.fold(0, |mask, i| mask | 1 << i);
            if mask == 0 {
                return Ok(());
            }
            g.chosen_mut(ctx).colors = Some(Colors(mask));
            if settled.is_none() {
                g.said_choice(p, &said_colors(mask), false);
            }
        }
        Ok(())
    }
}

impl Act for ChooseNumber {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        let (min, max) = (g.amount(&self.min, ctx, steps), g.amount(&self.max, ctx, steps));
        let mut chosen = Vec::new();
        let mut open: Vec<i32> = (min..=max).collect();
        if self.new {
            let known = g.chosen(ctx).numbers.clone();
            open.retain(|n| !known.contains(n));
        }
        let mut guessed: Option<(PlayerId, i32)> = None;
        for p in g.in_turn_order(g.defined_players(&self.who, ctx, steps), None) {
            if open.is_empty() {
                continue;
            }
            let n = if self.at_random {
                g.roll("ChooseNumberEffect", usize::try_from(max - min + 1).unwrap_or(1).max(1)) as i32 + min
            } else {
                g.naming.borrow_mut().logic.clone_from(&self.logic);
                let named = g.choose_number(io, p, ctx.source.obj.id, open.clone());
                g.naming.borrow_mut().logic = None;
                named?
            };
            if self.secretly.is_none() {
                g.chosen_mut(ctx).number = Some(n);
            }
            g.said_choice(p, &n.to_string(), self.secretly.is_some());
            chosen.push((p, n));
            if let Some(Guess { who, .. }) = self.secretly.as_ref().and_then(|s| s.guess.as_ref()) {
                let who: Vec<_> = g.defined_players(who, ctx, steps).into_iter().map(Target::Player).collect();
                let by = g.choose_objects(io, p, ctx.source.obj.id, &who, (1, 1))?;
                if let Some(Target::Player(q)) = by.first() {
                    guessed = Some((*q, g.choose_number(io, *q, ctx.source.obj.id, open.clone())?));
                }
                g.piles_this_turn += 1;
            }
        }
        let Some(then) = &self.secretly else { return Ok(()) };
        // Java keeps them in a map by player
        chosen.sort_unstable_by_key(|(p, _)| p.0);
        let lowest = chosen.iter().map(|(_, n)| *n).min().unwrap_or(0);
        let highest = chosen.iter().map(|(_, n)| *n).max().unwrap_or(0);
        for (round, effect) in [&then.each, &then.lowest, &then.others, &then.highest].into_iter().enumerate() {
            let Some(effect) = effect else { continue };
            let about = |n: i32| match round {
                0 => true,
                1 => n == lowest,
                2 => n != lowest,
                _ => n == highest,
            };
            for (p, n) in chosen.iter().filter(|(_, n)| about(*n)) {
                g.remember(ctx, [Target::Player(*p)]);
                g.chosen_mut(ctx).number = Some(*n);
                g.run_nested(io, effect, ctx, steps)?;
                g.forget_all(ctx);
            }
        }
        if then.remember_highest {
            let best = chosen.iter().filter(|(_, n)| *n == highest).map(|(p, _)| Target::Player(*p));
            g.remember(ctx, best.collect::<Vec<_>>());
        }
        if let (Some((q, n)), Some(Guess { right, wrong, .. })) = (guessed, &then.guess) {
            if chosen.iter().any(|(_, c)| *c == n) {
                if let Some(effect) = right {
                    g.run_nested(io, effect, ctx, steps)?;
                }
            } else if let Some(effect) = wrong {
                // the number that was guessed, and not the one that was chosen
                g.chosen_mut(ctx).number = Some(n);
                g.remember(ctx, [Target::Player(q)]);
                g.run_nested(io, effect, ctx, steps)?;
                g.chosen_mut(ctx).number = None;
                g.forget(ctx, Target::Player(q));
            }
        }
        let effect = if lowest == highest { &then.same } else { &then.different };
        if let Some(effect) = effect.as_ref().filter(|_| !chosen.is_empty()) {
            g.run_nested(io, effect, ctx, steps)?;
        }
        if then.remember {
            g.chosen_mut(ctx).numbers.extend(chosen.iter().map(|(_, n)| *n));
        }
        Ok(())
    }
}
