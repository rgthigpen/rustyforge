//! Replays games recorded by `tools/lockstep/Record.java` and compares every state.
//!
//! The recording has the whole state each time a player got priority and the choices made in
//! between. [`Follower`] answers the engine's questions with those choices, so any difference in
//! the next state is a difference in the rules.

mod details;
mod offers;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, io};

use rf_cards::CoreType;
use rf_cards::cost::{Cost, CostKind, CostPart};
use rf_cards::mana::ManaSymbol;
use rf_engine::decide::{CHANGE_DICE, Paying, Refusal, Then};
use rf_engine::mana::ManaUse;
use rf_engine::replace::Occasion;
use rf_engine::rules::{
    Activated, Alt, Amount, Change, Cmp, Count, CounterKind, Event, Extra, Face, Kinds, Kw, Op, Part, Pay, Permit,
    Phase, Prop, Static, Trigger, Way, What, Zone,
};
use rf_engine::state::{CardId, Obj, OnStack, PlayerId, StackItem, Target};
use rf_engine::{Agent, Choice, Decision, Game, Library, Outcome, Payment, Question, Wanted};

type JavaId = u32;

#[derive(Clone, Debug)]
struct Record {
    fields: Vec<String>,
    used: bool,
    /// For a choice: out of how many, and how many had to be and could be chosen.
    of: Option<(usize, usize, usize)>,
}

impl Record {
    fn kind(&self) -> &str {
        &self.fields[0]
    }

    fn get(&self, i: usize) -> &str {
        self.fields.get(i).map_or("", String::as_str)
    }

    fn id(&self, i: usize) -> JavaId {
        self.get(i).parse().unwrap_or(0)
    }
}

/// Starts the description of something Forge's AI does that its own rules do not allow a person.
/// The game cannot be followed from there, but nothing is wrong here.
const AI_ODDITY: &str = "Forge's AI broke the rules: ";
/// Starts the description of why a game cannot be followed any further, although nothing is wrong so far: Java can
/// make any card that there is.
const NOT_HERE: &str = "Java made a card that cannot be played here yet: ";
/// Starts the description of the first place where the engine followed the rules and Java's code does not
/// (`Game::java_bug`) in a game that then differs from Java's. Nothing is wrong: it is not compared any further.
const JAVA_MISTAKE: &str = "Forge's known mistake: ";
const RANDOM_ODDITY: &str = "a random player broke the rules: ";
/// The recorder made Java do something that neither its rules nor its AI would do. The game cannot be followed from
/// there, and the recording has to be made again with a better recorder.
const RECORDER_FAULT: &str = "the recording is at fault: ";
/// `CharmAi.chooseOptionsAi` stops once it has as many as it may, which it never notices for none.
const TOO_MANY_MODES: &str = "Forge's AI broke the rules: it chose more modes than it may";
/// See [`Follower::has_modes_twice`].
const MODES_TWICE: &str = "each mode that it chose is there twice";
/// See [`Follower::paid_with_none`].
const NO_CARDS: &str = "it paid a cost of some cards with none at all";
/// `PlayerControllerAi.chooseCardName` ends with that name, whatever was asked for.
const MORPHLING: &str = "it named Morphling because no card fits";
/// `ComputerUtilMana.payManaCost` does not call `Card.setXManaCostPaidByColor`, as `PlaySpellAbility` does for a person.
const NO_X_COLORS: &str = "it did not say which colors of mana it spent on X, and gained no life";
/// `CharmAi.chooseOptionsAi` goes through all of them once more at the end, and counts no pawprints then.
const TOO_MANY_PRINTS: &str = "it chose modes that are worth more pawprints than there are";
/// `PlayerControllerAi.chooseCardName` takes a key card of the opponent's deck without asking whether it fits.
const WRONG_NAME: &str = "it named a card that is not one of those it may name";
/// `ComputerUtilCombat.getDamageToKill` is content with 1 for what has `DestroyWhenDamaged`.
const UNDERASSIGNED: &str = "Forge's AI broke the rules: it did not assign lethal damage to what any damage destroys";

/// The cards with `Mode$ CountersRemain`.
const COUNTERS_REMAIN: [&str; 2] = ["Skullbriar, the Walking Grave", "Me, the Immortal"];

/// Somebody has priority here after that. With the result, as [`other_result`] has it.
const ALREADY_OVER: &str = "Java's game was already over";

/// The AI's own choice of targets never asks `StaticAbilityMustTarget`, and nothing looks at it afterwards.
const NO_FLAGBEARER: &str = "it did not target a Flagbearer that it had to target";

/// `PlayerControllerAi.chooseNewTargetsFor` always answers with nothing.
const KEPT_TARGET: &str = "it kept a target that it had to change";

const REFUSED: &str = "it chose nothing although it was told that it had to";

/// For each player. Java: `Record.MAX_TURNS`.
const LONGEST_GAME: usize = 20;

const OTHER_X: &str = "it chose a target for another X than it paid";
/// `PlayerControllerAi.chooseNewTargetsForCopy` asks `DamageDealAi.doTriggerNoCost`, which sets the X of the copy again.
const COPY_X: &str = "it chose another X for the copy of its own spell";

/// Mana is always paid by `ComputerUtilMana`, for a random player too.
const MANA_GONE: &str = "it tapped something for mana that it had already sacrificed";
/// `CountersMultiplyAi.setTargets` never forgets what it chose the last time that it thought about it.
const LEFT_SINCE: &str = "it doubles the counters on something that had left since it was chosen";
const NEGATIVE_DAMAGE: &str = "it assigned less than no damage to a blocker, and the player got the rest";
const TAPPED_FOR_NOTHING: &str = "it tapped something for a mana ability whose other costs it did not pay";
const PAID_TWICE: &str = "it paid two parts of a cost with the same cards";

/// `ExploreAi` takes the best creature without asking `SpellAbility.canTarget`.
const EXPLORES: &str = "it explores with a creature that it cannot target";

/// `PlayerControllerAi.playSaFromPlayEffect` goes on with what has to be cast even if no targets were found.
const NO_TARGETS: &str = "it chose no targets for a spell that it had to cast";
/// Where an ability is said to be that has left the stack.
const GONE: u64 = u64::MAX;
const UNNOTICED: &str = "it exiled cards with delve, and nothing noticed that they left a graveyard";

const NO_EXTRA: &str = "it cast a spell without paying what that always costs in addition";

/// `TargetOnlyAi.generic` and others choose from `TargetRestrictions.getAllCandidates`, which has the cards on the
/// stack and not the spells. A person always targets the spell: `TargetSelection.chooseCardFromStack`.
const SPELL_CARD: &str = "it targeted the card of a spell instead of the spell";

const DYING_BLOCKER: &str = "a dying blocker used an ability when that is not allowed";

/// Lines that make up one state.
const STATE: [&str; 15] = [
    "state",
    "player",
    "commander",
    "permanent",
    "waiting",
    "effect",
    "dungeon",
    "onstack",
    "fight",
    "is",
    "keeps",
    "on",
    "phased",
    "planes",
    "planardeck",
];

struct Follower {
    records: Vec<Record>,
    offers: offers::Offers,
    /// Start of the choices made after the last state that was compared.
    at: usize,
    /// End of them: the next state.
    until: usize,
    ids: HashMap<JavaId, CardId>,
    /// The counters that Java has put on each card since it moved, and up to where that is known. States
    /// only have those of permanents.
    counters_on: BTreeMap<JavaId, BTreeMap<String, i32>>,
    counted: usize,
    /// Older recordings do not say anything about them.
    has_counters: bool,
    /// Of the recorder: what is missing in a recording since version 2 was not there.
    version: u32,
    /// The types and colours that lines have said so far.
    types_of: BTreeMap<JavaId, String>,
    /// What was there when somebody had won.
    last_state: Vec<Record>,
    notes: details::Notes,
    states: usize,
    /// Who made the last choice that was looked up.
    acting: Option<PlayerId>,
    problem: Option<String>,
    /// The line that says whether an attack or block was paid for, while that is being done.
    paying: Option<usize>,
    /// What mana abilities about to be used were paid with.
    paid_with: Vec<(CardId, String)>,
    /// Whether the current action is a mana ability.
    acting_for_mana: bool,
    /// Whether it only comes before what the AI does next, with no state in between.
    floating: bool,
    /// Whether a triggered ability gets the X that Forge's AI chose again for it.
    take_x: bool,
    /// The X that Forge's AI wanted to pay when a triggered ability went on the stack.
    announced: Vec<(CardId, i32)>,
    /// Whether the recording has what was paid for, which older ones have not.
    has_payments: bool,
    /// The first ability for which it did.
    other_x: Option<String>,
    /// Something odd that Forge's AI did since the last state, in case the next one differs.
    /// What somebody did not really pay for, in which turn, and whether that was a random player.
    wrong_payment: Option<(&'static str, u32, bool)>,
    suspect: Option<String>,
    /// The first mistake of Java's that the engine avoided in this game, see [`Follower::notice`].
    bug: Option<&'static str>,
}

fn player(text: &str) -> Option<PlayerId> {
    text.strip_prefix('p')?.parse().ok().map(PlayerId)
}

/// The players in the state that begins here.
fn state_players(records: &[Record]) -> impl Iterator<Item = &Record> {
    records.iter().skip(1).take_while(|r| r.kind() == "player")
}

fn list(text: &str) -> impl Iterator<Item = JavaId> {
    text.split(',').filter_map(|id| id.parse().ok())
}

fn phase(text: &str) -> Option<Phase> {
    Some(match text {
        "UNTAP" => Phase::Untap,
        "UPKEEP" => Phase::Upkeep,
        "DRAW" => Phase::Draw,
        "MAIN1" => Phase::Main1,
        "COMBAT_BEGIN" => Phase::BeginCombat,
        "COMBAT_DECLARE_ATTACKERS" => Phase::DeclareAttackers,
        "COMBAT_DECLARE_BLOCKERS" => Phase::DeclareBlockers,
        "COMBAT_FIRST_STRIKE_DAMAGE" | "COMBAT_DAMAGE" => Phase::CombatDamage,
        "COMBAT_END" => Phase::EndCombat,
        "MAIN2" => Phase::Main2,
        "END_OF_TURN" => Phase::End,
        "CLEANUP" => Phase::Cleanup,
        _ => return None,
    })
}

impl Follower {
    /// Forge's AI may break Forge's rules. Players that choose at random may not: then something is
    /// wrong, if only with the recorder.
    fn fail(&mut self, problem: String) {
        // whoever did not really pay for something, whoever acts by now
        if let Some((odd, _, random)) = self.wrong_payment
            && !problem.starts_with(AI_ODDITY)
        {
            let by = if random { RANDOM_ODDITY } else { AI_ODDITY };
            self.problem.get_or_insert(format!("{by}{odd}"));
            return;
        }
        let problem = match problem.strip_prefix(AI_ODDITY) {
            Some(what)
                if what != MANA_GONE
                    // random players pay for mana like the AI
                    && what != UNNOTICED
                    && what != TAPPED_FOR_NOTHING
                    // until `RandomPlayer` no longer leaves these spells to the AI
                    && what != TOO_MANY_PRINTS
                    && what != NO_CARDS
                    // nor does `RandomPlayer` know a name if there is none
                    && what != MORPHLING
                    && what != NO_X_COLORS
                    && self.acting.is_some_and(|p| self.is_random(p)) =>
            {
                format!("{RANDOM_ODDITY}{what}")
            }
            _ => problem,
        };
        self.problem.get_or_insert(problem);
    }

    /// Notes the first place where the engine did what the rules say and Java's code does not, unless the game was
    /// not the same before that. A game that goes on to differ after it is not compared further: see [`Replayed`].
    fn notice(&mut self, g: &Game) {
        if self.problem.is_none() && self.bug.is_none() {
            self.bug = g.java_bug.get();
        }
    }

    fn is_random(&self, p: PlayerId) -> bool {
        self.records.iter().take(500).any(|r| r.kind() == "random" && player(r.get(1)) == Some(p))
    }

    /// The next unused choice of this kind that fits.
    fn find(&self, kind: &str, fits: impl Fn(&Record) -> bool) -> Option<usize> {
        (self.at..self.until).find(|i| {
            let r = &self.records[*i];
            !r.used && r.kind() == kind && fits(r)
        })
    }

    fn next(&mut self, kind: &str, fits: impl Fn(&Record) -> bool) -> Option<&Record> {
        let i = self.find(kind, fits)?;
        self.records[i].used = true;
        Some(&self.records[i])
    }

    fn is(&self, id: JavaId, card: CardId) -> bool {
        self.ids.get(&id) == Some(&card)
    }

    fn java(&self, card: CardId) -> Option<JavaId> {
        self.ids.iter().find(|(_, c)| **c == card).map(|(id, _)| *id)
    }

    fn target(&self, text: &str) -> Option<Target> {
        // how much of something it gets, and whether it is the card of a spell and not the spell
        let text = text.split(['*', '!']).next().unwrap_or(text);
        // an ability, with how many things on the stack are below it
        if let Some((id, below)) = text.split_once('@') {
            let source = rf_engine::state::Obj { id: *self.ids.get(&id.parse().ok()?)?, stay: 0 };
            return Some(Target::Ability(OnStack { item: below.parse().unwrap_or(GONE), you: PlayerId(0), source }));
        }
        player(text).map(Target::Player).or_else(|| {
            let id = self.ids.get(&text.parse().ok()?)?;
            // only who and what matters here, not which stay in a zone
            Some(Target::Card(rf_engine::state::Obj { id: *id, stay: 0 }))
        })
    }

    // --- comparing ---

    fn compare(&mut self, g: &Game, priority: PlayerId) {
        self.notice(g);
        if self.problem.is_some() {
            return;
        }
        rf_engine::seen::there(g.turn, g.battlefield.iter().map(|id| g.name(*id)));
        let Some(start) = (self.at..self.records.len()).find(|i| self.records[*i].kind() == "state") else {
            let result = self.records.iter().find(|r| r.kind() == "over").map_or("no result", |r| r.get(1));
            self.fail(format!("{ALREADY_OVER}: {result}"));
            return;
        };
        let mut end = start + 1;
        while self.records.get(end).is_some_and(|r| STATE[1..].contains(&r.kind())) {
            end += 1;
        }
        self.until = start;
        self.compare_block(g, Some(priority), start, end);
    }

    /// Compares the state in these lines. Nobody has priority in the last one.
    fn compare_block(&mut self, g: &Game, priority: Option<PlayerId>, start: usize, end: usize) {
        self.match_new_tokens(g);
        self.match_tokens(g, start, end);
        self.match_effects(g, start, end);
        let mut differences = Vec::new();
        for r in &self.records[start..end] {
            match r.kind() {
                "state" => priority.into_iter().for_each(|p| self.compare_turn(g, r, p, &mut differences)),
                "player" => self.compare_player(g, r, &mut differences),
                "commander" => self.compare_commanders(g, r, &mut differences),
                "planes" => {
                    let java: Vec<_> = list(r.get(1)).filter_map(|id| self.ids.get(&id).copied()).collect();
                    if java != g.active_planes() {
                        let here: Vec<_> = g.active_planes().iter().map(|id| g.name(*id)).collect();
                        differences.push(format!("planes: Java {}, here {here:?}", r.get(1)));
                    }
                }
                "planardeck" => {
                    let Some(p) = player(r.get(1)) else { continue };
                    let java: Vec<_> = list(r.get(2)).filter_map(|id| self.ids.get(&id).copied()).collect();
                    if java != g.player(p).planar_deck {
                        differences.push(format!("{} planar deck: Java {}", r.get(1), r.get(2)));
                    }
                }
                // see `compare_details`
                "permanent" if priority.is_none() && self.is_down(g, r.id(1)) => {}
                "permanent" => self.compare_permanent(g, r, priority.is_none(), &mut differences),
                _ => {}
            }
        }
        let named: BTreeSet<_> = self.records[start..end]
            .iter()
            .filter(|r| r.kind() == "permanent")
            .filter_map(|r| self.ids.get(&r.id(1)))
            .collect();
        for id in g.battlefield.iter().filter(|id| !named.contains(id) && !lies_with_loser(g, **id)) {
            differences.push(format!("{}: here but not in Java", g.name(*id)));
        }
        // those who have lost are not listed
        let listed: Vec<_> = state_players(&self.records[start..]).filter_map(|r| player(r.get(1))).collect();
        // and in a draw that is nobody. Java: `Player.intentionalDraw`
        let draw = priority.is_none() && g.winner == Some(None) && listed.is_empty();
        // or the recorder stopped the game there: `Game.setGameOver`
        let draw = draw || listed.is_empty() && g.turn as usize > LONGEST_GAME * g.player_ids().count();
        for p in g.alive().into_iter().filter(|p| !listed.contains(p) && !draw) {
            differences.push(format!("{} has lost in Java, not here", g.player(p).name));
        }
        if self.records.iter().take(500).any(|r| r.kind() == "writes") {
            // Forge keeps the keywords of a player on a card there, and the type that amass gives
            // and the action of taking a companion into the hand belongs to one
            let own = |r: &&Record| {
                let name = r.get(2);
                let kept = ["Keyword Effects", "Amass Effect"].contains(&name) || name.ends_with(" Companion Effect");
                r.kind() == "effect" && !kept
            };
            // what it made for an Adventure stays when the player and the card are gone
            let left = |r: &Record| player(r.get(3)).is_some_and(|p| g.player(p).lost);
            let own = |r: &&Record| own(r) && !(r.get(2).ends_with("'s Adventure") && left(r));
            let java = self.records[start..end].iter().filter(own);
            // one recorder wrote each of them twice
            let java: BTreeMap<_, _> = java.rev().map(|r| (r.id(1), r)).collect();
            let mut java: Vec<_> =
                java.values().map(|r| format!("{} of {}", effect_name(r.get(2)), r.get(3))).collect();
            let other = |id: &CardId| {
                let c = g.card(*id);
                c.commander || c.companion || c.rules.is(CoreType::Dungeon) || c.rules.is_planar()
            };
            let here = g.cards_in(Zone::Command).into_iter().filter(|id| !other(id) && !lies_with_loser(g, *id));
            let mut here: Vec<_> = here.map(|id| format!("{} of p{}", g.name(id), g.card(id).controller.0)).collect();
            let others = (0..g.cards.len()).map(|i| CardId(i as u32)).filter(|id| !lies_with_loser(g, *id));
            here.extend(others.filter_map(|id| self.kept_on_card(g, id)));
            // `applyPayingManaEffects`: what mana does to the spell it was spent on waits there
            for s in &g.stack {
                let Some(card) = s.spell.map(|id| g.card(id)) else { continue };
                let counters = card.spent.iter().filter(|m| m.spec.as_ref().is_some_and(|s| s.counters.is_some()));
                let safe = card.spent.iter().filter(|m| m.spec.as_ref().is_some_and(|s| s.no_counter.is_some()));
                let safe = safe.filter(|_| card.cant_be_countered);
                // Java: the end of `GameActionUtil.addExtraKeywordCost`
                for _ in counters.clone().count()..card.enters_with.len() {
                    here.push(format!("Chorus of the Conclave's Effect of p{}", card.controller.0));
                }
                for m in counters.take(card.enters_with.len()).chain(safe) {
                    here.push(format!("{}'s Effect of p{}", m.source.rules.name, card.controller.0));
                }
            }
            java.sort_unstable();
            here.sort_unstable();
            if java != here {
                differences.push(format!("effects: Java {java:?}, here {here:?}"));
            }
        }
        // the first recordings with dungeons did not say where players are
        if self.records.iter().any(|r| r.kind() == "dungeon") {
            let java = self.records[start..end].iter().filter(|r| r.kind() == "dungeon");
            let mut java: Vec<_> = java.map(|r| format!("{} of {} in {}", r.get(2), r.get(3), r.get(4))).collect();
            let here = g.cards_in(Zone::Command).into_iter().filter(|id| !lies_with_loser(g, *id)).map(|id| g.card(id));
            let here = here.filter(|c| c.rules.is(CoreType::Dungeon)).map(|c| {
                let room = c.marks.room.map_or("null", |r| &c.rules.rooms[r].name);
                format!("{} of p{} in {room}", c.rules.name, c.controller.0)
            });
            let mut here: Vec<_> = here.collect();
            java.sort_unstable();
            here.sort_unstable();
            if java != here {
                differences.push(format!("dungeons: Java {java:?}, here {here:?}"));
            }
        }
        if self.version >= 2 {
            self.compare_details(g, (start, end), priority.is_none(), &mut differences);
        } else {
            self.compare_counters(g, start, &mut differences);
        }
        self.compare_combat(g, start, end, &mut differences);
        self.compare_stack(g, start, end, &mut differences);
        self.note_wrong_payment(g, start);
        if differences.len() == 1 && self.targeted_again(g, start, end) {
            self.fail(format!("{AI_ODDITY}it chose another target for a trigger that was on the stack"));
            return;
        }
        if let Some(odd) = self.suspect.take().filter(|_| !differences.is_empty()) {
            self.fail(odd);
            return;
        }
        let stack = self.records[start..end].iter().filter(|r| r.kind() == "onstack");
        if stack.zip(g.stack.iter().rev()).any(|(r, s)| divides_less(r.get(4), s)) {
            // it only shows once that resolves
            self.suspect = Some(format!("{AI_ODDITY}it divided less among its targets than there is"));
        }
        if differences.is_empty() {
            differences.extend(self.never_asked(g, start));
            if !differences.is_empty() && self.played_although_barred(g, start) {
                self.fail(format!("{AI_ODDITY}it cast a spell although a play effect may not cast anything"));
                return;
            }
        }
        if differences.is_empty() {
            self.note_unasked(g, start);
            self.states += 1;
            self.at = end;
            self.until =
                (end..self.records.len()).find(|i| self.records[*i].kind() == "state").unwrap_or(self.records.len());
            let drawn = self.records[self.at..self.until].iter().filter(|r| r.kind() == "draw");
            g.drawn.set(drawn.filter_map(|r| Some((r.get(1).to_owned(), r.get(2).parse().ok()?))));
        } else if self.refused_the_only_one(g, start, &differences) {
            self.fail(format!("{AI_ODDITY}{REFUSED}"));
        } else if (self.at..start).any(|i| self.passed_flagbearer(g, i)) {
            self.fail(format!("{AI_ODDITY}{NO_FLAGBEARER}"));
        } else if self.assigned_less_than_nothing(start) {
            self.blame_for_damage(g);
            self.fail(format!("{AI_ODDITY}{NEGATIVE_DAMAGE}"));
        } else if g.battlefield.iter().any(|id| destroys_the_damaged(g, *id)) && self.assigned_too_little(start) {
            self.fail(UNDERASSIGNED.to_owned());
        } else if differences.iter().flat_map(|d| d.lines()).all(is_refund) && self.gave_up(self.at, start) {
            self.fail(format!("{AI_ODDITY}it paid part of a cost and then gave up"));
        } else if self.paid_twice(self.at, start) {
            self.fail(format!("{AI_ODDITY}{PAID_TWICE}"));
        } else if self.too_few_counters(self.at, start) {
            self.fail(format!("{AI_ODDITY}it paid fewer counters than a cost asks for"));
        } else if (self.at..start).any(|i| self.free_of_extra(g, i)) {
            self.fail(format!("{AI_ODDITY}{NO_EXTRA}"));
        } else if (self.at..start).any(|i| self.lost_target(g, i)) {
            self.fail(format!("{AI_ODDITY}it cast a spell with a target that the spell cannot have"));
        } else if let Some(odd) = self.paid_too_much(g, start, &differences) {
            self.fail(format!("{AI_ODDITY}{odd}"));
        } else if self.milled_for_other_x(start, &differences) {
            self.fail(format!("{AI_ODDITY}it chose another X for a trigger that has one"));
        } else if self.animated_in_thought(g, start, &differences) {
            self.fail(format!("{AI_ODDITY}it counted what it only thought about among what it had animated"));
        } else if self.named_anything(start) {
            self.fail(format!("{AI_ODDITY}{MORPHLING}"));
        } else if self.soul_burn(start, &differences) {
            self.fail(format!("{AI_ODDITY}{NO_X_COLORS}"));
        } else if self.left_equipment(g, start, end) {
            self.fail(format!("{AI_ODDITY}it did not choose what to attach an equipment to"));
        } else if self.tapped_for_nothing(g, start, &differences) {
            self.fail(format!("{AI_ODDITY}{TAPPED_FOR_NOTHING}"));
        } else {
            self.fail(differences.join("\n"));
        }
    }

    /// Whether nobody gained life from Soul Burn, the only card that asks for the colors that were spent on X, and
    /// nothing else is different.
    fn soul_burn(&self, start: usize, differences: &[String]) -> bool {
        let burnt = |r: &Record| r.kind() == "move" && r.get(2) == "Stack" && r.get(4) == "Soul Burn";
        let less = |d: &String| {
            let (java, here) = d.strip_prefix('p')?.split_once(" life: Java ")?.1.split_once(", here ")?;
            Some(java.parse::<i32>().ok()? < here.parse().ok()?)
        };
        self.records[self.at..start].iter().any(burnt) && differences.len() == 1 && less(&differences[0]) == Some(true)
    }

    /// Whether a card was named before this state although there was none that could be.
    fn named_anything(&self, start: usize) -> bool {
        let mut here = self.records[self.at..start].iter();
        here.any(|r| r.kind() == "cardname" && r.get(2).is_empty())
            && here.any(|r| r.kind() == "choose" && r.get(3) == "name" && r.get(4) == "Morphling")
    }

    /// Whether the line that nobody asked for says yes to casting a card that a rule here forbids to cast. Java's
    /// `getSpellsFromPlayEffect` and `PlayerControllerAi.playSaFromPlayEffect` never ask `StaticAbilityCantBeCast`.
    fn played_although_barred(&self, g: &Game, start: usize) -> bool {
        let Some(r) = self.records[self.at.min(start)..start]
            .iter()
            .find(|r| r.kind() == "confirm" && !r.used && r.get(2).starts_with("action") && r.get(3) == "yes")
        else {
            return false;
        };
        let card = r.get(2).rsplit(' ').next().and_then(|id| id.parse().ok()).and_then(|id| self.ids.get(&id));
        player(r.get(1)).zip(card).is_some_and(|(p, id)| g.barred_from_casting(p, *id))
    }

    /// Something that happened or was decided in Java before this state and that nobody here wanted to know,
    /// although the states are equal.
    ///
    /// Java also writes down choices that were none, for example of one counter out of one, and not how many
    /// there were to choose from. So only those kinds are here that are never about that.
    fn never_asked(&self, g: &Game, start: usize) -> Option<String> {
        let left = self.records[self.at.min(start)..start].iter().find(|r| {
            let kind = match r.kind() {
                // whether a cost can be paid at all is written down as well
                "confirm" => !r.get(2).starts_with("unless"),
                kind => ["act", "pass", "stack", "die", "coin", "shuffle", "scry", "sacrifice"].contains(&kind),
            };
            kind && !r.used && !self.came_to_nothing(g, r, start)
        })?;
        let what = match left.kind() {
            kind @ "act" => format!("{kind} {}", left.get(2)),
            kind @ "confirm" => format!("{kind} {}", left.get(2).split(' ').next().unwrap_or_default()),
            kind => kind.to_owned(),
        };
        // the place of the card is not the same in every kind of line
        let card = match left.kind() {
            "act" => left.get(3),
            "confirm" => left.get(2).rsplit(' ').next().unwrap_or_default(),
            _ => left.get(2),
        };
        let card = card.parse().ok().and_then(|id| self.ids.get(&id)).map_or("no card", |id| g.name(*id));
        Some(format!("only in Java, {what} of {card}: {}", left.fields.join(" ")))
    }

    fn is_down(&self, g: &Game, id: JavaId) -> bool {
        self.ids.get(&id).is_some_and(|id| g.card(*id).face.is_down())
    }

    /// Whether an ability was paid for with what it costs itself, and not with what something else allows instead.
    fn paid_own_cost(&self, act: usize, source: JavaId) -> bool {
        let after = || self.records[act..].iter().take_while(|r| r.kind() != "stack");
        let (mut mana, mut parts) = (String::new(), Vec::new());
        // `2 T Sac<1/CARDNAME/this token>`
        for (i, piece) in self.records[act].get(6).split(['<', '>']).enumerate() {
            if i % 2 == 0 { mana.push_str(piece) } else { parts.push(piece) }
        }
        let needs_mana = mana
            .split(' ')
            .any(|w| !w.is_empty() && w != "0" && w.chars().all(|c| c.is_ascii_digit() || "WUBRGCSX/P".contains(c)));
        let with_mana = || after().any(|r| r.kind() == "paid" && r.id(2) == source && !r.get(4).is_empty());
        let costs = after().find(|r| r.kind() == "costs" && r.id(1) == source).map_or("", |r| r.get(4));
        parts.iter().all(|p| costs.contains(p)) && (!needs_mana || with_mana())
    }

    /// Whether nothing was decided or done in a line that nobody asked for.
    fn came_to_nothing(&self, g: &Game, r: &Record, start: usize) -> bool {
        match r.kind() {
            // there was no card to look at
            "scry" => r.get(2).is_empty() && r.get(3).is_empty(),
            // there was nothing to sacrifice, or Forge's AI only thought about emerge and nothing has moved, or it
            // was a cost, which is read from what the cost was paid with. A random player tries a cost out before it
            // decides to cast something, so the same is there twice
            "sacrifice" => {
                let paid = |c: &Record| {
                    let with = c.get(2).split(';').filter_map(|l| l.strip_prefix("Sacrificed="));
                    c.kind() == "costs" && c.get(1) == r.get(2) && with.into_iter().any(|ids| ids == r.get(3))
                };
                let here = &self.records[self.at.min(start)..start];
                let moved = |id: JavaId| here.iter().any(|m| m.kind() == "move" && m.id(1) == id);
                // what was tried out is excused only if all of it that has gone went for what was used
                let again = |s: &Record| {
                    let named = |id: JavaId| list(s.get(3)).any(|other| other == id);
                    let same = s.kind() == "sacrifice" && (s.get(1), s.id(2)) == (r.get(1), r.id(2));
                    s.used && same && list(r.get(3)).filter(|id| moved(*id)).all(named)
                };
                // a card that could have been cast like that and is still in the hand has cost nothing, and whatever
                // has gone since then went for something else
                let tried = |id: &CardId| {
                    let about = |o: &Record| match o.kind() {
                        "act" => o.id(3) == r.id(2),
                        "costs" | "paid" | "move" => [o.id(1), o.id(2)][usize::from(o.kind() == "paid")] == r.id(2),
                        _ => false,
                    };
                    g.card(*id).zone == Zone::Hand && !here.iter().any(about)
                };
                let tried = self.ids.get(&r.id(2)).is_some_and(tried);
                // nothing has been paid yet before somebody says what they do: that was the cost of another card that
                // Forge's AI thought about first
                let mut after = here.iter().skip_while(|o| !std::ptr::eq(*o, r));
                let thought = after.any(|a| a.kind() == "act" && a.get(1) == r.get(1) && a.id(3) != r.id(2));
                tried || thought || !list(r.get(3)).any(moved) || here.iter().any(|s| paid(s) || again(s))
            }
            // Java asks first and only then finds out whether it is possible at all. Whoever wanted to play a card
            // that cannot be played still has it where it was, and whoever did not want to pay has paid nothing
            "confirm" => {
                let (what, id) = r.get(2).split_once(' ').unwrap_or_default();
                let here = &self.records[self.at.min(start)..start];
                let card = id.parse::<JavaId>().ok();
                let picked = |p: &Record| p.kind() == "picks" && Some(p.id(2)) == card && p.get(4) == id;
                let moved = |m: &Record| m.kind() == "move" && Some(m.id(1)) == card;
                let own = card.and_then(|c| self.ids.get(&c)).map(|c| &g.card(*c).rules.triggers);
                let costs = own.is_some_and(|all| all.iter().any(|t| t.immediate && t.cost.is_some()));
                // `PlayerControllerAi.chooseContraptionsToCrank` asks itself whether it would use the trigger of each,
                // also if that has no target then. What it cranks is written down and compared as a choice
                let is_contraption = |id: &CardId| g.card(*id).rules.types.has_subtype("Contraption");
                let cranks = || {
                    let mut after = here.iter().skip_while(|o| !std::ptr::eq(*o, r));
                    card.and_then(|id| self.ids.get(&id)).is_some_and(is_contraption)
                        && after.any(|c| c.kind() == "choose" && c.get(3) == "entity")
                };
                // `PlayEffect` asks about the only card there is, even if it is a land and no more can be played, or a
                // spell that may not be cast. That one is put on the stack and back, which only its next move tells
                let not_played = || {
                    let before = here.iter().take_while(|b| !std::ptr::eq(*b, r)).last();
                    before.filter(|b| b.kind() == "picks" && b.get(2) == id).is_some_and(|b| {
                        let land = self.ids.get(&b.id(4)).is_some_and(|id| g.card(*id).whole.is(CoreType::Land));
                        let after = here.iter().skip_while(|o| !std::ptr::eq(*o, r));
                        let mut moves = after.filter(|m| m.kind() == "move" && m.id(1) == b.id(4));
                        match (moves.next(), moves.next()) {
                            (None, _) => land,
                            (Some(to), Some(next)) => to.get(3) == "Stack" && next.get(2) == to.get(2),
                            _ => false,
                        }
                    })
                };
                match (what, r.get(3)) {
                    ("action", "yes") => here.iter().any(picked) && !here.iter().any(moved) || not_played(),
                    ("trigger", "no") => costs || cranks(),
                    ("trigger", _) => cranks(),
                    _ => false,
                }
            }
            // `AiController` returns every way to play a land at once: the other side, or what another effect
            // allows. `PhaseHandler` tries them all, and by the second one the card is on the battlefield
            "act" if r.get(2) == "land" => {
                let before = self.records[self.at.min(start)..start].iter().take_while(|b| !std::ptr::eq(*b, r));
                let played = before.filter(|b| b.kind() == "act" && b.get(2) == "land" && b.get(3) == r.get(3));
                let there = self.ids.get(&r.id(3)).is_some_and(|id| g.card(*id).zone == Zone::Battlefield);
                there && played.count() > 0
            }
            _ => false,
        }
    }

    /// Counters on cards that are not on the battlefield, such as the time counters of suspended ones.
    fn compare_counters(&mut self, g: &Game, start: usize, differences: &mut Vec<String>) {
        if !self.has_counters {
            return;
        }
        for r in &self.records[self.counted.min(start)..start] {
            match r.kind() {
                // what enters with counters has them a little earlier. Only Skullbriar and the like keep them,
                // and nothing is written down about that. Java: `StaticAbilityCountersRemain`
                "move" if COUNTERS_REMAIN.contains(&r.get(4)) && !["Hand", "Library"].contains(&r.get(3)) => {}
                "move" => drop(self.counters_on.remove(&r.id(1))),
                // how far somebody is in a dungeon is compared there
                "counters" if r.get(2) != "LEVEL" => {
                    let n = r.get(4).parse().unwrap_or(0);
                    self.counters_on.entry(r.id(1)).or_default().insert(r.get(2).to_owned(), n);
                }
                _ => {}
            }
        }
        self.counted = start;
        let show = |counters: Vec<(&str, i32)>| {
            let mut counters: Vec<_> = counters.into_iter().filter(|(_, n)| *n > 0).collect();
            counters.sort_unstable();
            counters.iter().map(|(kind, n)| format!("{kind}={n}")).collect::<Vec<_>>().join(",")
        };
        let mut ids: Vec<_> = self.ids.iter().collect();
        ids.sort_unstable();
        for (java, id) in ids {
            let card = g.card(*id);
            if matches!(card.zone, Zone::Battlefield | Zone::PhasedOut | Zone::Nowhere) {
                continue;
            }
            let on = self.counters_on.get(java).into_iter().flatten();
            let java = show(on.map(|(kind, n)| (kind.as_str(), *n)).collect());
            let here = show(card.counters.iter().map(|(kind, n)| (kind.name(), *n)).collect());
            if java != here {
                let zone = card.zone;
                differences.push(format!("{} in {zone:?} counters: Java {java}, here {here}", g.name(*id)));
            }
        }
    }

    /// Who attacks whom, and who blocks them.
    fn compare_combat(&self, g: &Game, start: usize, end: usize, differences: &mut Vec<String>) {
        let fight = |attacker: String, defender: String, mut blockers: Vec<String>| {
            blockers.sort_unstable();
            format!("{attacker} > {defender} < {}", blockers.join("+"))
        };
        let named = |id: CardId| self.java(id).map_or_else(|| g.name(id).to_owned(), |id| id.to_string());
        let java = self.records[start..end].iter().filter(|r| r.kind() == "fight");
        let mut java: Vec<_> = java
            .map(|r| {
                let blockers = r.get(3).split(',').filter(|b| !b.is_empty()).map(str::to_owned).collect();
                fight(r.get(1).to_owned(), r.get(2).to_owned(), blockers)
            })
            .collect();
        let attacks = g.combat.iter().flat_map(|c| &c.attacks).filter(|a| g.snap(a.attacker.id).obj == a.attacker);
        let mut here: Vec<_> = attacks
            .map(|a| {
                let defender = match a.defender {
                    Target::Player(p) => format!("p{}", p.0),
                    // Java: `Combat.removeFromCombat` leaves a card that does not exist in its place, also
                    // when it phases out
                    Target::Card(o) if g.snap(o.id).obj != o || g.card(o.id).zone != Zone::Battlefield => {
                        "-1".to_owned()
                    }
                    Target::Card(o) => named(o.id),
                    Target::Ability(_) => String::new(),
                };
                let blockers = a.blockers.iter().filter(|b| g.snap(b.id).obj == **b).map(|b| named(b.id));
                fight(named(a.attacker.id), defender, blockers.collect())
            })
            .collect();
        java.sort_unstable();
        here.sort_unstable();
        if java != here {
            java.retain(|f| here.iter().position(|h| h == f).map(|i| here.remove(i)).is_none());
            differences.push(format!("combat: Java {java:?}, here {here:?}"));
        }
    }

    /// Whether this spell was cast with a target that is only legal as long as the card is not on the stack
    /// yet. `ComputerUtil.handlePlayingSpellAbility` moves it there with the targets that it has.
    fn lost_target(&self, g: &Game, i: usize) -> bool {
        let r = &self.records[i];
        if r.kind() != "stack" || r.get(1) != "spell" {
            return false;
        }
        let (Some(id), Some(p)) = (self.ids.get(&r.id(2)).copied(), player(r.get(3))) else { return false };
        let target = self.target(r.get(6)).filter(|_| g.card(id).zone != Zone::Stack);
        let now = |t| if let Target::Card(o) = t { Target::Card(g.snap(o.id).obj) } else { t };
        target.map(now).is_some_and(|t| g.could_target(p, id, t) && !g.could_target_on_stack(p, id, t))
    }

    /// `PlayerControllerAi.playSaFromPlayEffect` casts a spell that costs one of several things in addition
    /// without choosing any of them. People have to.
    fn forgot_extra(&self, g: &Game, d: &Decision) -> bool {
        let costs = self.find("costs", |r| Some(r.id(1)) == d.source.and_then(|id| self.java(id)));
        costs.is_some_and(|i| self.free_of_extra(g, i))
    }

    /// Whether something was just exiled from a graveyard to help to pay.
    fn delved(&self) -> bool {
        let from_grave = |r: &Record| r.kind() == "move" && r.get(2) == "Graveyard" && r.get(3) == "Exile";
        self.records[self.at..self.until].windows(2).any(|w| w[0].kind() == "help" && from_grave(&w[1]))
    }

    /// It can take until something resolves before it shows, but hardly longer than a turn.
    fn note_wrong_payment(&mut self, g: &Game, end: usize) {
        self.wrong_payment = self.wrong_payment.filter(|(_, turn, _)| *turn == g.turn);
        if let Some((i, odd)) = (self.at..end).find_map(|i| Some((i, self.paid_wrongly(g, i)?))) {
            let act = self.records[self.at..=i].iter().rev().find(|r| r.kind() == "act");
            let by = act.and_then(|r| player(r.get(1)));
            self.wrong_payment = Some((odd, g.turn, by.is_some_and(|p| self.is_random(p))));
        }
    }

    /// Several Equipment of the same name give a creature abilities with the same words. Which of them it was only
    /// shows in whose counters change next.
    fn by_giver(&self, g: &Game, d: &Decision, act: usize, picked: usize) -> usize {
        let given = |i: usize| match &d.choices[i] {
            Choice::Activate(id, n) => {
                let a = &g.card(*id).rules.activated[*n];
                a.giver.map(|giver| (*id, a.text.as_str(), a.cost_text.as_str(), giver.id))
            }
            _ => None,
        };
        let Some((id, text, cost, _)) = given(picked) else { return picked };
        let alike = (0..d.choices.len()).filter_map(|i| given(i).map(|a| (i, a)));
        let alike: Vec<_> =
            alike.filter(|(_, (i, t, c, _))| (*i, *t, *c) == (id, text, cost)).map(|(i, (.., by))| (i, by)).collect();
        if alike.len() < 2 {
            return picked;
        }
        let mut changes = self.records[act..].iter().filter(|r| r.kind() == "counters");
        let next = changes.find_map(|r| {
            let of = self.ids.get(&r.id(1))?;
            alike.iter().find(|(_, by)| by == of).map(|(i, _)| *i)
        });
        next.unwrap_or(picked)
    }

    /// Costs for which `AiCostDecision` chooses something that does not pay them.
    fn paid_wrongly(&self, g: &Game, i: usize) -> Option<&'static str> {
        let r = &self.records[i];
        match r.kind() {
            "act" if r.get(6).contains("SubCounter<All/") && r.get(6).contains("/OriginalHost") => {
                Some("it removed as many counters from an Equipment as there are on the creature")
            }
            "act" if r.get(6).contains("withTotalCMCGE") => {
                Some("it exiled cards from any graveyard to pay for something")
            }
            "costs" if !r.get(2).contains("Revealed=") => {
                let card = self.ids.get(&r.id(1)).map(|id| g.name(*id));
                let wants =
                    card == Some("Close Encounter") && self.records[self.at..i].iter().any(|p| p.kind() == "act");
                wants.then_some("it chose no creature for a cost that asks for one")
            }
            _ => None,
        }
    }

    /// `ComputerUtilMana.calculateManaCost` pays a trigger as often as there is mana, up to nine times, and never
    /// looks at `AnnounceMax$`.
    fn paid_too_often(&self, g: &Game, d: &Decision) -> bool {
        let most = d.choices.iter().filter_map(|c| if let Choice::Number(n) = c { Some(*n) } else { None }).max();
        d.question == Question::X && self.paid_x(g, d).is_some_and(|x| most.is_some_and(|most| x > most))
    }

    /// `HauntAi` takes the worst creature without asking whether the card can target it.
    fn haunts_anything(&self, d: &Decision) -> bool {
        let source = d.source.and_then(|id| self.java(id));
        matches!(d.question, Question::Target { .. })
            && self.find("stack", |r| Some(r.id(2)) == source && r.get(7).starts_with("Haunt (")).is_some()
    }

    /// Whether this is what such a spell cost, and it was nothing.
    fn free_of_extra(&self, g: &Game, i: usize) -> bool {
        let r = &self.records[i];
        let free = |p: &Record| p.kind() == "paying" && p.id(2) == r.id(1) && p.get(3) == "{0}";
        r.kind() == "costs"
            && r.get(4).is_empty()
            && self.ids.get(&r.id(1)).is_some_and(|id| !g.card(*id).whole.one_of.is_empty())
            && self.records[self.at..i].iter().any(free)
    }

    /// The X that a triggered ability is paid with as it resolves. The AI decides that again then, whatever
    /// it had in mind as the ability went on the stack.
    fn paid_x(&self, g: &Game, d: &Decision) -> Option<i32> {
        let source = d.source.and_then(|id| self.java(id));
        self.find("cost", |r| Some(r.id(2)) == source && r.get(3) == "yes")?;
        let i = self.find("paying", |r| Some(r.id(2)) == source && r.get(3) != "{0}")?;
        let paid = self.records[i..self.until].iter().find(|r| r.kind() == "paid" && Some(r.id(2)) == source)?;
        let cost = self.records[i].get(3);
        let spent = paid.get(4).split(',').filter(|m| !m.is_empty()).count() as i32;
        match cost.matches("{X}").count() as i32 {
            // the same cost any number of times
            0 => {
                let mut costs = g.card(d.source?).rules.triggers.iter().filter_map(|t| t.cost.as_ref());
                let once = costs.find_map(|c| c.times_x.as_ref())?.mana_value();
                (once > 0).then(|| spent / once)
            }
            n => Some((spent - mana_value(cost)) / n),
        }
    }

    /// Whether a trampler dealt damage to the player since the last state although its only blocker
    /// got less than lethal damage. Nobody is asked when all of it has to go to the blocker.
    fn assigned_too_little(&self, until: usize) -> bool {
        let last = |id: &str, field: usize| {
            let mut states = self.records[..self.at].iter().rev().filter(|r| r.kind() == "permanent");
            states.find(|r| r.get(1) == id).map(|r| r.get(field).to_owned()).unwrap_or_default()
        };
        self.records[self.at..until].iter().filter(|r| r.kind() == "damage").any(|r| {
            let shares: Vec<_> = r.get(2).split(',').filter_map(|s| s.split_once('=')).collect();
            let ([("rest", _), (blocker, n)] | [(blocker, n), ("rest", _)]) = shares[..] else { return false };
            let toughness = last(blocker, 8).split_once('/').and_then(|(_, t)| t.parse::<i32>().ok());
            let lethal = toughness.unwrap_or(0) - last(blocker, 7).parse().unwrap_or(0);
            n.parse().is_ok_and(|n: i32| n < lethal) && !last(r.get(1), 11).contains("Deathtouch")
        })
    }

    /// `ComputerUtilCombat.distributeAIDamage` gives a blocker that it cannot kill `Card.getLethalDamage`, and
    /// that is negative if others have assigned more than enough to it. So there is more left than there was.
    fn assigned_less_than_nothing(&self, until: usize) -> bool {
        let mut assigned = self.records[self.at..until].iter().filter(|r| r.kind() == "damage");
        assigned.any(|r| r.get(2).split(',').any(|share| share.contains("=-")))
    }

    /// Whoever controls the attacker has assigned that, whoever was asked last.
    fn blame_for_damage(&mut self, g: &Game) {
        let line = self.records[self.at..].iter().find(|r| r.kind() == "damage" && r.get(2).contains("=-"));
        let attacker = line.and_then(|r| self.ids.get(&r.id(1)));
        self.acting = attacker.map(|id| g.card(*id).controller).or(self.acting);
    }

    /// `AnimateAi.becomeAnimated` tries an effect out on a copy of each permanent that it could target, and with
    /// `RememberAnimated$` the spell then remembers all of them. Whether that is all that is different: permanents
    /// that Forge's AI controls got counters from its own spell as it resolved, and it could have targeted them.
    fn animated_in_thought(&self, g: &Game, until: usize, differences: &[String]) -> bool {
        let now = &self.records[self.at..until];
        let remembers = |id: CardId| {
            let spell = g.card(id).rules.spell.as_ref().map(|e| format!("{:?}", e.op));
            spell.is_some_and(|op| op.contains("Animate {") && op.contains("remember: true"))
        };
        let mut resolved = now.iter().filter(|r| r.kind() == "move" && r.get(2) == "Stack").map(|r| r.id(1));
        let spell = resolved.find_map(|java| Some((java, *self.ids.get(&java)?)).filter(|(_, id)| remembers(*id)));
        let Some((java, spell)) = spell else { return false };
        let cast = self.records[..self.at].iter().rev().find(|r| r.kind() == "stack" && r.id(2) == java);
        let Some(you) = cast.and_then(|r| player(r.get(3))).filter(|p| !self.is_random(*p)) else { return false };
        let thought_about = |name: &str| {
            let own = g.battlefield.iter().filter(|id| g.name(**id) == name && g.card(**id).controller == you);
            own.copied().any(|id| {
                let got = |r: &Record| r.kind() == "counters" && self.is(r.id(1), id) && r.get(3) == "0";
                now.iter().any(got) && g.could_target(you, spell, Target::Card(g.obj(id)))
            })
        };
        differences.iter().flat_map(|d| d.lines()).all(|l| {
            let name = l.strip_suffix(", here -").and_then(|l| l.split_once(" counters: Java "));
            name.is_some_and(|(name, _)| thought_about(name))
        })
    }

    /// Forge's AI chooses the cards for every part of a cost before it pays any, and can choose the
    /// same ones twice. The second time they do not go anywhere.
    fn paid_twice(&self, from: usize, to: usize) -> bool {
        let records = &self.records[from..to];
        let nowhere = |r: &Record| r.kind() == "move" && r.get(2) == r.get(3);
        // for what a trigger offers as well
        let pays = |r: &Record| r.kind() == "confirm" && r.get(2).starts_with("unless") || r.kind() == "cost";
        records.iter().any(nowhere) && records.iter().any(pays)
    }

    /// `MillAi.doTriggerNoCost` sets the X of any trigger that mills X cards to what could still be paid, also if
    /// it is the X that was paid for the spell.
    fn milled_for_other_x(&self, until: usize, differences: &[String]) -> bool {
        let resolved = |id: JavaId| {
            let mut now = self.records[self.at..until].iter();
            now.any(|r| r.kind() == "paying" && r.id(2) == id)
        };
        let mills = |r: &&Record| {
            let text = r.get(7);
            r.kind() == "stack" && r.get(1) == "trigger" && text.contains("mill") && text.contains(" X cards")
        };
        differences.first().is_some_and(|d| d.contains(" library: Java "))
            && self.records[..until].iter().rev().take(2000).find(mills).is_some_and(|r| resolved(r.id(2)))
    }

    /// The AI looks at every way to cast a card, and these do not leave each other alone. All copies of a
    /// spell share the list of colors that are taken off (`SpellAbility.pipsToReduce`), and looking at
    /// another way empties it. A permission can be applied to a spell that has it already.
    fn paid_too_much(&self, g: &Game, until: usize, differences: &[String]) -> Option<&'static str> {
        let [one] = differences else { return None };
        let (what, values) = one.split_once(": Java ")?;
        let (java, here) = values.split_once(", here ")?;
        let sum = |s: &str| s.split(',').map(|n| n.parse::<i32>()).sum::<Result<i32, _>>().ok();
        let more = sum(here)? - sum(java)?;
        // what triggers because of the spell can have costs of its own
        let of_spell = |r: &Record| r.kind() == "costs" && (r.get(3).contains("Reduce") || r.get(4).contains("/card/"));
        let at = (self.at..until).rev().find(|i| of_spell(&self.records[*i]))?;
        let (costs, spell) = (&self.records[at], self.records[at].id(1));
        let before = |kind: &str, field: usize| {
            self.records[self.at..at].iter().rev().find(|r| r.kind() == kind && r.id(field) == spell)
        };
        if what.ends_with(" mana") && costs.get(3).contains("Reduce") {
            let paid = before("paid", 2)?.get(4).split(',').filter(|m| !m.is_empty()).count();
            let spent = g.card(*self.ids.get(&spell)?).spent.len();
            return (more == 1 && paid == spent + 1)
                .then_some("it paid life to pay less mana, and then all of the mana");
        }
        if what.ends_with(" life") && before("act", 3)?.get(10) == "other" {
            let life: i32 = costs.get(4).split_once("/card/")?.0.parse().ok()?;
            return (more * 2 == life).then_some("it paid the life for a spell twice");
        }
        None
    }

    /// `AiCostDecision.visit(CostRemoveAnyCounter)` goes on with the counters it did not mind losing,
    /// however few they are.
    fn too_few_counters(&self, from: usize, to: usize) -> bool {
        let Some(act) = (from..to).find(|i| self.records[*i].kind() == "act") else { return false };
        let source = self.records[act].id(3);
        let cost = self.records[act].get(6).split_once("RemoveAnyCounter<").and_then(|(_, rest)| rest.split_once('/'));
        let Some(wanted) = cost.and_then(|(n, _)| n.parse::<i32>().ok()) else { return false };
        let Some(end) = (act..to).find(|i| self.records[*i].kind() == "costs" && self.records[*i].id(1) == source)
        else {
            return false;
        };
        let number = |r: &Record, i| r.get(i).parse::<i32>().unwrap_or(0);
        let lost =
            self.records[act..end].iter().filter(|r| r.kind() == "counters").map(|r| number(r, 3) - number(r, 4));
        // what it lost for mana would only make this larger
        lost.filter(|n| *n > 0).sum::<i32>() < wanted
    }

    /// `AttachAi.isUsefulAttachAction` refuses a tapped creature that will not untap, also when
    /// equip has resolved and one has to be chosen.
    fn left_equipment(&self, g: &Game, start: usize, end: usize) -> bool {
        self.records[start..end].iter().filter(|r| r.kind() == "permanent" && r.get(10) == "-").any(|r| {
            let Some(id) = self.ids.get(&r.id(1)).and_then(|id| g.card(*id).attached_to) else { return false };
            let host = g.card(id);
            let equipped = |r: &Record| r.kind() == "onstack" && r.get(1) == "ability";
            let before = self.records[..start].iter().rposition(|r| r.kind() == "state").unwrap_or(0);
            host.tapped
                && (!host.exerted_by.is_empty() || g.has(id, Kw::StaysTapped))
                && self.records[before..start].iter().any(|s| equipped(s) && s.id(2) == r.id(1))
        })
    }

    /// Pairs new tokens, which have no common id, by name and order.
    fn match_tokens(&mut self, g: &Game, start: usize, end: usize) {
        for i in start..end {
            let r = &self.records[i];
            let taken: BTreeSet<_> = self.ids.values().copied().collect();
            if r.kind() == "waiting" && !self.ids.contains_key(&r.id(1)) {
                let exile = player(r.get(3)).map_or(&[][..], |p| &g.player(p).exile);
                let new = exile
                    .iter()
                    .copied()
                    .find(|id| g.card(*id).token && !taken.contains(id) && g.name(*id) == r.get(2));
                if let Some(id) = new {
                    let java = r.id(1);
                    self.ids.insert(java, id);
                }
                continue;
            }
            // one that phased out before anybody had priority
            if r.kind() == "phased" && !self.ids.contains_key(&r.id(1)) {
                let mut new = g.phased.iter().map(|p| p.card);
                let is_new = |id: &CardId| g.card(*id).token && !taken.contains(id) && g.name(*id) == r.get(2);
                if let Some(id) = new.find(is_new) {
                    let java = r.id(1);
                    self.ids.insert(java, id);
                }
                continue;
            }
            if r.kind() != "permanent" || r.get(4) != "token" || self.ids.contains_key(&r.id(1)) {
                continue;
            }
            let new = g.battlefield.iter().copied().find(|id| {
                g.card(*id).token
                    && !taken.contains(id)
                    // a copy of a face-down card has no name
                    && g.card(*id).rules.name == r.get(2)
                    && Some(g.card(*id).controller) == player(r.get(3))
            });
            if let Some(id) = new {
                let java = r.id(1);
                self.ids.insert(java, id);
            }
        }
    }

    /// What Forge makes an effect in the command zone for, and the engine keeps on the card it is about.
    fn kept_on_card(&self, g: &Game, id: CardId) -> Option<String> {
        let card = g.card(id);
        let called = |name: &str| format!("{name} ({})", self.java(id).map_or_else(String::new, |id| id.to_string()));
        match card.zone {
            Zone::Exile => {
                let adventure = || card.whole.face(Face::Secondary).map_or("", |f| &f.name);
                match card.adventurer {
                    Some(p) => Some(format!("{}'s Adventure of p{}", called(adventure()), p.0)),
                    None if card.warped => Some(format!("Warped {} of p{}", called(&card.whole.name), card.owner.0)),
                    None => None,
                }
            }
            Zone::Battlefield if card.unearthed => Some(format!("Unearth Effect of p{}", card.owner.0)),
            Zone::Battlefield => {
                // called what the permanent was at that time, even if it has mutated since
                let copy = g.card(card.prepared?);
                let name = g.stickered_name(&copy.whole.name, id, copy.timestamp);
                Some(format!("{}'s Prepared Spell of p{}", called(&name), copy.owner.0))
            }
            _ => None,
        }
    }

    /// Pairs objects in the command zone by name and owner.
    fn match_effects(&mut self, g: &Game, start: usize, end: usize) {
        for i in start..end {
            let r = &self.records[i];
            if !matches!(r.kind(), "effect" | "named") || self.ids.contains_key(&r.id(1)) {
                continue;
            }
            let fits =
                |id: &CardId| g.name(*id) == effect_name(r.get(2)) && Some(g.card(*id).controller) == player(r.get(3));
            let taken: BTreeSet<_> = self.ids.values().copied().collect();
            let java = r.id(1);
            if let Some(id) = g.cards_in(Zone::Command).into_iter().find(|id| fits(id) && !taken.contains(id)) {
                self.ids.insert(java, id);
            }
        }
    }

    fn compare_turn(&self, g: &Game, r: &Record, priority: PlayerId, out: &mut Vec<String>) {
        let here = (g.turn, Some(g.phase), Some(g.active), Some(priority));
        let java = (r.id(1), phase(r.get(2)), player(r.get(3)), player(r.get(4)));
        if here != java {
            out.push(format!("turn: Java {java:?}, here {here:?}"));
        }
        let day = g.night.map_or("-", |night| if night { "night" } else { "day" });
        if r.fields.len() > 5 && r.get(5) != day {
            out.push(format!("day or night: Java {}, here {day}", r.get(5)));
        }
    }

    fn cards(&self, g: &Game, ids: &str) -> Vec<String> {
        list(ids).map(|id| self.ids.get(&id).map_or_else(|| format!("#{id}"), |c| g.name(*c).to_owned())).collect()
    }

    fn compare_player(&self, g: &Game, r: &Record, out: &mut Vec<String>) {
        let Some(p) = player(r.get(1)) else { return };
        let me = g.player(p);
        let mut field = |name: &str, java: String, here: String| {
            if java != here {
                out.push(format!("{} {name}: Java {java}, here {here}", r.get(1)));
            }
        };
        field("life", r.get(2).to_owned(), me.life.to_string());
        field("lands played", r.get(3).to_owned(), me.lands_played.to_string());
        field("mana", r.get(4).to_owned(), me.mana().map(|n| n.to_string()).join(","));
        // older recordings do not have them
        if r.fields.len() > 9 {
            let mut counters: Vec<_> = me.counters.iter().map(|(k, n)| format!("{}={n}", k.name())).collect();
            counters.sort_unstable();
            field("counters", r.get(9).to_owned(), counters.join(","));
        }
        for (i, name, here, ordered) in [
            (5, "library", &me.library, true),
            (6, "hand", &me.hand, false),
            (7, "graveyard", &me.graveyard, true),
            (8, "exile", &me.exile, false),
            // older recordings do not have them either
            (10, "attraction deck", &me.attraction_deck, true),
            (11, "junkyard", &me.junkyard, true),
            (12, "contraption deck", &me.contraption_deck, true),
            (14, "sideboard", &me.sideboard, false),
        ] {
            if i >= r.fields.len() && here.is_empty() {
                continue;
            }
            let mut java: Vec<_> = list(r.get(i)).map(|id| self.ids.get(&id).copied()).collect();
            let mut here: Vec<_> = here.iter().copied().map(Some).collect();
            if !ordered {
                java.sort_unstable();
                here.sort_unstable();
            }
            if java != here {
                let names: Vec<_> = here.iter().flatten().map(|c| g.name(*c).to_owned()).collect();
                let java = self.cards(g, r.get(i));
                let at = java.iter().zip(&names).take_while(|(a, b)| a == b).count().saturating_sub(1);
                let show = |l: &[String]| {
                    format!("{} cards [{}]", l.len(), l.iter().skip(at).take(6).cloned().collect::<Vec<_>>().join(", "))
                };
                field(name, show(&java), show(&names));
            }
        }
    }

    fn compare_commanders(&self, g: &Game, r: &Record, out: &mut Vec<String>) {
        let Some(p) = player(r.get(1)) else { return };
        let counts = |text: &str| -> BTreeSet<_> {
            let pairs = text.split(',').filter_map(|x| x.split_once('='));
            pairs.filter_map(|(id, n)| Some((*self.ids.get(&id.parse().ok()?)?, n.parse::<i32>().ok()?))).collect()
        };
        let me = g.player(p);
        let java: BTreeSet<_> = list(r.get(2)).filter_map(|id| self.ids.get(&id).copied()).collect();
        let here = me.command.iter().copied().filter(|id| g.card(*id).commander).collect();
        let dealt: BTreeSet<_> = me.commander_damage.iter().copied().collect();
        let casts = me.commanders.iter().map(|id| (*id, g.card(*id).commander_casts)).filter(|(_, n)| *n > 0);
        for (what, same) in [
            ("command zone", java == here),
            ("commander damage", counts(r.get(3)) == dealt),
            ("commander casts", counts(r.get(4)) == casts.collect()),
        ] {
            if !same {
                out.push(format!("{} {what}: Java {}", r.get(1), r.fields[2..].join(" ")));
            }
        }
    }

    fn compare_permanent(&self, g: &Game, r: &Record, last: bool, out: &mut Vec<String>) {
        let name = r.get(2);
        let Some(id) = self.ids.get(&r.id(1)).copied() else {
            out.push(format!("{name}: unknown token in Java"));
            return;
        };
        let c = g.card(id);
        if c.zone != Zone::Battlefield {
            out.push(format!("{name}: on the battlefield in Java, in {:?} here", c.zone));
            return;
        }
        let creature = c.rules.is(CoreType::Creature);
        let mut field = |what: &str, java: &str, here: &str| {
            if java != here {
                out.push(format!("{name} {what}: Java {java}, here {here}"));
            }
        };
        field("name", name, &c.rules.name);
        field("kind", r.get(4), if c.token { "token" } else { "card" });
        field("controller", r.get(3), &format!("p{}", c.controller.0));
        field("tapped", r.get(5), if c.tapped { "tapped" } else { "untapped" });
        field("sickness", r.get(6), if creature && !c.settled && !g.has(id, Kw::Haste) { "sick" } else { "ready" });
        field("damage", r.get(7), &c.damage.to_string());
        let size = if creature { format!("{}/{}", c.now.power, c.now.toughness) } else { "-".to_owned() };
        // Java does not ask any more what its own abilities make of it once the game is over, such as those that count
        // the life of players or whether it has dealt damage
        let counts = || {
            let own = |s: &rf_engine::rules::Static| matches!(s, rf_engine::rules::Static::Continuous { .. });
            last && c.rules.statics.iter().any(|s| own(s))
        };
        // a size of `*/*` is not looked at again once the game is over. Java: `GameAction.checkStateEffects` ends
        // before `checkStaticAbilities`
        let defines =
            |s: &Arc<rf_engine::rules::Static>| matches!(&**s, rf_engine::rules::Static::Continuous { cda: true, .. });
        if !counts() && (g.winner.is_none() || !c.rules.statics.iter().any(defines)) {
            field("size", r.get(8), &size);
        }
        let mut counters: Vec<_> = c.counters.iter().map(|(k, n)| format!("{}={n}", k.name())).collect();
        counters.sort_unstable();
        let counters = if counters.is_empty() { "-".to_owned() } else { counters.join(",") };
        field("counters", r.get(9), &counters);
        field("attached to", r.get(10), &self.host(c));
        let names =
            |text: &str| text.split(',').filter(|k| !k.is_empty()).map(str::to_lowercase).collect::<BTreeSet<_>>();
        // the engine keeps some rules that are not keywords with them, described in lower case
        let own = |k: &Kw| {
            // nor does the recorder write down these
            let compared = !matches!(
                k,
                Kw::Ascend | Kw::Storied | Kw::Phasing | Kw::SplitSecond | Kw::StartYourEngines | Kw::Enlist
            );
            compared && k.name().starts_with(char::is_uppercase)
        };
        let mut here: BTreeSet<_> = c.now.kws.iter().filter(own).map(|k| k.name().to_lowercase()).collect();
        // Forge calls it that even if it is only hexproof from something
        // and one from its own colors is none if it has no color. Java: `StaticAbilityContinuous` splits it up
        let from = |n: &&rf_engine::layers::Named| {
            n.name.starts_with("Hexproof") && (&*n.name != "Hexproof:CardColors" || c.rules.colors.0 != 0)
        };
        here.extend(c.rules.named.iter().filter(from).map(|_| "hexproof".to_owned()));
        here.extend(c.rules.named.iter().filter(|n| n.name.starts_with("Toxic")).map(|_| "toxic".to_owned()));
        let java = names(r.get(11));
        if !counts() {
            field("keywords", &format!("{java:?}"), &format!("{here:?}"));
        }
        if r.fields.len() > 12 {
            field("face", r.get(12), &java_state(c, c.rules.face));
        }
    }

    /// `CounterAi.willPayUnlessCost` asks whether an optional trigger is worth paying for with
    /// `doTriggerNoCostWithSubs`. `CloneAi.cloneTgtAI` then adds a target to those the trigger on the
    /// stack has already, whatever their number may be.
    fn targeted_again(&self, g: &Game, start: usize, end: usize) -> bool {
        let asked = |r: &Record| r.kind() == "confirm" && r.get(2).starts_with("unless");
        let java = self.records[start..end].iter().filter(|r| r.kind() == "onstack");
        self.records[self.at..start].iter().any(asked)
            && java.zip(g.stack.iter().rev()).any(|(r, s)| {
                let java: Vec<_> = r.get(4).split([',', ';']).filter_map(|t| self.target(t)).collect();
                let here: Vec<_> = s.steps.iter().flat_map(|s| &s.targets).map(|t| plain(g, *t)).collect();
                let one = |s: &rf_engine::state::Step| {
                    s.effect.target.as_ref().is_none_or(|t| t.max == rf_engine::rules::Amount::Fixed(1))
                };
                s.trigger.as_ref().is_some_and(|t| t.optional.is_some())
                    && s.steps.iter().all(one)
                    && java.len() == here.len() + 1
                    && java.starts_with(&here)
            })
    }

    fn compare_stack(&self, g: &Game, start: usize, end: usize, out: &mut Vec<String>) {
        let java: Vec<_> = self.records[start..end].iter().filter(|r| r.kind() == "onstack").collect();
        // what those who have lost had there is gone in Java
        let ours: Vec<_> = g.stack.iter().rev().filter(|s| !g.player(s.ctx.you).lost).collect();
        if java.len() != ours.len() {
            let names: Vec<_> = java.iter().map(|r| self.cards(g, r.get(2)).join("")).collect();
            let here: Vec<_> = ours.iter().map(|s| s.ctx.source.rules.name.as_str()).collect();
            out.push(format!("stack: Java {names:?}, here {here:?}"));
            return;
        }
        for (r, s) in java.iter().zip(ours) {
            self.compare_item(g, r.get(1), r.id(2), r.get(3), r.get(4), s, out);
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the fields of a stack line")]
    fn compare_item(
        &self,
        g: &Game,
        kind: &str,
        source: JavaId,
        who: &str,
        targets: &str,
        s: &StackItem,
        out: &mut Vec<String>,
    ) {
        let name = &s.ctx.source.rules.name;
        let here = if s.spell.is_some() || s.lost_card {
            "spell"
        } else if s.trigger.is_some() {
            "trigger"
        } else {
            "ability"
        };
        if kind != here || !self.is(source, s.ctx.source.obj.id) || player(who) != Some(s.ctx.you) {
            out.push(format!(
                "stack item: Java {kind} of {} by {who}, here {here} of {name}",
                self.cards(g, &source.to_string()).join("")
            ));
        }
        let java: Vec<_> = targets.split([',', ';']).filter_map(|t| self.target(t)).collect();
        let here: Vec<_> = s.steps.iter().flat_map(|s| &s.targets).map(|t| plain(g, *t)).collect();
        let unique = |s: &&rf_engine::state::Step| s.effect.target.as_ref().is_some_and(|t| t.unique);
        let apart = s.steps.iter().filter(unique).count();
        if java != here
            && apart > 1
            && java.len() == apart
            && java.iter().any(|t| java.iter().filter(|u| *u == t).count() > 1)
        {
            // `SpellAbility.canTarget` does not allow what an earlier mode targets
            out.push(format!("{AI_ODDITY}it chose one target for modes that need different ones"));
        } else if java != here
            && s.text.contains("explores")
            && !self.is_random(s.ctx.you)
            && java.iter().any(|t| is_protected(g, *t, s.ctx.source.obj.id))
        {
            out.push(format!("{AI_ODDITY}{EXPLORES}"));
        } else if java != here && **name == *"Lazotep Quarry" {
            // `SpecialCardAi.TheScarabGod` takes the best creature of an opponent's graveyard for any card that says
            // `AILogic$ TheScarabGod`, whatever that card allows
            out.push(format!(
                "{AI_ODDITY}it targeted a card in an opponent's graveyard that the ability does not allow"
            ));
        } else if java != here && self.passed_flagbearer_with(g, kind, s.ctx.you, &java) {
            out.push(format!("{AI_ODDITY}{NO_FLAGBEARER}"));
        } else if java != here {
            out.push(format!("targets of {name}: Java {targets}, here {here:?}"));
        }
    }

    /// What has just gone on the stack, with the line that Java has about it.
    fn compare_stacked(&mut self, g: &Game, r: &[String], top: &StackItem) {
        // the copy of a card that nobody was asked about before it was cast
        let (java, id) = (r[2].parse().unwrap_or(0), top.ctx.source.obj.id);
        let cast = |m: &Record| m.kind() == "move" && m.id(1) == java && m.get(2) == "None" && m.get(3) == "Stack";
        if !self.ids.contains_key(&java)
            && self.java(id).is_none()
            && self.records.iter().any(|m| cast(m) && [g.name(id), g.card(id).whole.name.as_str()].contains(&m.get(4)))
        {
            self.ids.insert(java, id);
        }
        let mut differences = Vec::new();
        self.compare_item(g, &r[1], r[2].parse().unwrap_or(0), &r[3], &r[6], top, &mut differences);
        // whoever put it there has decided what it does, whoever was asked last
        self.acting = Some(top.ctx.you);
        if !differences.is_empty() && self.assigned_less_than_nothing(self.until) {
            self.blame_for_damage(g);
            self.fail(format!("{AI_ODDITY}{NEGATIVE_DAMAGE}"));
        } else if !differences.is_empty() {
            self.fail(differences.join("\n"));
        }
    }

    /// What was paid for a spell or an activated ability that has just gone on the stack. The mana comes from
    /// the recording, but if it does not fit the cost here, the engine pays in its own way.
    fn compare_costs(&mut self, g: &Game, at: usize, top: &StackItem) {
        let r = &self.records[at];
        if r.get(1) == "trigger" {
            return;
        }
        let mut differences = Vec::new();
        let name = g.name(top.ctx.source.obj.id);
        // Java only says what was paid with mana, and an ability can have removed X counters instead
        let taken = |r: &Record| r.kind() == "counters" && self.is(r.id(1), top.ctx.source.obj.id);
        let nothing = r.get(1) == "ability"
            && top.ctx.x == 0
            && self.records[self.at..at].iter().any(|r| r.kind() == "act" && r.get(6).starts_with("SubCounter<X/"))
            && !self.records[self.at..at].iter().any(taken);
        // the X of Dyfed, the Guiding Hand is something that was left over: no counter is removed for it
        let other_cost = nothing || r.get(1) == "ability" && r.get(4) == "0";
        // a copy of a spell has the X of the spell, and only Forge's AI chooses it again for its own copy
        let again = top.spell.is_some_and(|s| g.card(s).cast.is_some_and(|c| c.copied)) && !self.is_random(top.ctx.you);
        if r.get(4) != top.ctx.x.to_string() && !other_cost && again {
            self.fail(format!("{AI_ODDITY}{COPY_X}"));
            return;
        }
        if r.get(4) != top.ctx.x.to_string() && !other_cost {
            differences.push(format!("X of {name}: Java {}, here {}", r.get(4), top.ctx.x));
        }
        let kicked = if top.ctx.extras.times_kicked() > 0 { "kicked" } else { "-" };
        if r.get(1) == "spell" && r.get(5) != kicked {
            differences.push(format!("{name}: Java {}, here {kicked}", r.get(5)));
        }
        let paid = |p: &&Record| p.kind() == "paid" && p.id(2) == r.id(2) && p.get(3) == "yes";
        // what the card replaces itself is "paid" with nothing after that, such as being exiled instead of dying
        // and before a spell is on the stack, something was paid for its trigger that casts it
        let put = |p: &Record| p.kind() == "move" && p.id(1) == r.id(2) && p.get(3) == "Stack";
        let start = (self.at..at).rev().find(|i| r.get(1) == "spell" && put(&self.records[*i])).unwrap_or(self.at);
        let all = || self.records[start..at].iter().rev().filter(paid);
        if let Some(paid) = all().find(|p| !p.get(4).is_empty()).or_else(|| all().next()) {
            let java = paid.get(4).split(',').filter_map(|m| m.split_once(':')?.0.parse().ok());
            let mut java: Vec<usize> = java.collect();
            let mut here: Vec<_> = top.ctx.spent.iter().map(|m| m.kind).collect();
            java.sort_unstable();
            here.sort_unstable();
            if java != here {
                let show = |kinds: &[usize]| kinds.iter().map(|k| &"WUBRGC"[*k..=*k]).collect::<String>();
                differences.push(format!("mana for {name}: Java {}, here {}", show(&java), show(&here)));
            }
        }
        if !differences.is_empty() {
            self.fail(differences.join("\n"));
        }
    }

    // --- answering ---

    /// The copy of a card that has to be cast, which is only asked about now: Java numbers it when it is cast.
    fn match_cast_copy(&mut self, g: &Game, d: &Decision) {
        let Some(id) = d.source.filter(|id| self.java(*id).is_none() && g.card(*id).zone == Zone::Stack) else {
            return;
        };
        let new = |r: &Record| r.get(2) == "None" && r.get(3) == "Stack" && !self.ids.contains_key(&r.id(1));
        let called = |r: &Record| r.get(4) == g.name(id) || r.get(4) == g.card(id).whole.name;
        if let Some(i) = self.find("move", |r| new(r) && called(r)) {
            self.ids.insert(self.records[i].id(1), id);
        }
    }

    fn answer(&mut self, g: &Game, d: &Decision) -> Option<Vec<usize>> {
        // whoever decides for them: Forge's AI or a random player of the other side (`createMindSlaveController`)
        self.acting = Some(PlayerId(u8::try_from(g.who_decides(d.player)).unwrap_or(d.player.0)));
        self.match_new_tokens(g);
        self.match_entering_token(g, d);
        self.match_cast_copy(g, d);
        let source = d.source.and_then(|id| self.java(id));
        let yes_no = |yes: bool| Some(vec![usize::from(!yes)]);
        let number = |n: i32| d.choices.iter().position(|c| *c == Choice::Number(n)).map(|i| vec![i]);
        match &d.question {
            Question::Priority => self.act(g, d),
            // Forge's AI never pays by hand: the payment comes from the recording
            Question::PayMana(_) => {
                d.choices.iter().position(|c| *c == Choice::Text(rf_engine::decide::PAY_AUTO.into())).map(|i| vec![i])
            }
            // asked only of a person who pays by hand, which Forge's AI never is: nothing is picked by hand
            Question::Convoke(_) | Question::Improvise(_) | Question::Delve(_) => Some(Vec::new()),
            // `PlayerControllerAi.chooseTarget` takes the first
            Question::OldTarget => Some(vec![0]),
            // Forge's AI leaves every target as it is: `PlayerControllerAi.chooseNewTargetsFor`
            Question::NewTarget { chosen, .. } => {
                // what a copy targets is written down like this too, right before it goes on the stack
                let of_a_copy = |i: usize| {
                    let mut next = self.records[i + 1..].iter().filter(|r| r.kind() != "costs");
                    next.next().is_some_and(|r| r.kind() == "stack" && Some(r.id(2)) == source)
                };
                let wanted = |i: &usize| {
                    let r = &self.records[*i];
                    !r.used && r.kind() == "retarget" && Some(r.id(2)) == source && !of_a_copy(*i)
                };
                let Some(i) = (self.at..self.until).find(wanted) else { return Some(Vec::new()) };
                let targets = self.records[i].get(3).to_owned();
                if targets == "-" && d.min > 0 {
                    self.fail(format!("{AI_ODDITY}{KEPT_TARGET}"));
                    return None;
                }
                let Some(target) = targets.split(',').nth(*chosen).and_then(|t| self.target(t)) else {
                    self.records[i].used = true;
                    return Some(Vec::new());
                };
                self.records[i].used = targets.split(',').count() == chosen + 1;
                Some(vec![d.choices.iter().position(|c| is_choice(c, target))?])
            }
            Question::Splice => {
                let Some(r) = self.next("splice", |r| player(r.get(1)) == Some(d.player) && Some(r.id(2)) == source)
                else {
                    return Some(Vec::new());
                };
                let ids = r.get(3).to_owned();
                let at = |id| d.choices.iter().position(|c| matches!(c, Choice::Card(x) if self.is(id, *x)));
                list(&ids).map(at).collect()
            }
            Question::PayAttack(_) => {
                let i = self.find("attackcost", |r| Some(r.id(2)) == source)?;
                let paid = self.records[i].get(3) == "yes";
                self.paying = paid.then_some(i);
                yes_no(paid)
            }
            Question::Enlist(_) => {
                // Forge's AI pays nothing for an attacker that it does not enlist for
                let Some(i) = self.find("attackcost", |r| Some(r.id(2)) == source) else { return Some(Vec::new()) };
                self.check_enlisted_land(i);
                let at = |id| d.choices.iter().position(|c| matches!(c, Choice::Card(x) if self.is(id, *x)));
                list(self.records[i].get(4)).map(at).collect()
            }
            Question::Gift => {
                let i = self.find("stack", |r| Some(r.id(2)) == source)?;
                // older recordings have it on that line
                let promised = match self.next("gift", |r| Some(r.id(1)) == source) {
                    Some(r) => player(r.get(2)),
                    None => player(self.records[i].get(9)),
                };
                Some(
                    d.choices
                        .iter()
                        .position(|c| matches!(c, Choice::Player(p) if Some(*p) == promised))
                        .into_iter()
                        .collect(),
                )
            }
            Question::Times(Extra::Announced(_)) => {
                // Forge's AI does not name any, which is the same as none
                let i = self.find("announce", |r| Some(r.id(2)) == source);
                // and some recordings only show what was paid
                let shown = || Some(self.times_raised(g, d.source?).unwrap_or(0));
                number(i.map_or_else(shown, |i| self.records[i].get(4).parse().ok())?)
            }
            Question::Extra(extra) | Question::Times(extra) => {
                let n = match self.find("costs", |r| Some(r.id(1)) == source) {
                    Some(i) => self.records[i].get(3).split(',').find_map(|o| {
                        let (name, n) = o.split_once('=').unwrap_or((o, "1"));
                        if *extra == Extra::CasualtyX && name == Extra::Casualty.name() {
                            return n.parse::<i32>().ok().map(|n| n + 1);
                        }
                        (name == extra.name()).then(|| n.parse().ok())?
                    }),
                    None => match self.find("stack", |r| Some(r.id(2)) == source) {
                        Some(i) => (self.records[i].get(5) == "kicked").then_some(1),
                        // it went back, and nothing tells what would have been paid
                        None => {
                            self.find("move", |r| Some(r.id(1)) == source && r.get(3) == "Stack")?;
                            None
                        }
                    },
                };
                let n = n.unwrap_or(0);
                if extra.repeats() { number(n) } else { yes_no(n > 0) }
            }
            // there is no line for it, but the mana follows
            Question::MoreMana { usual } => {
                let i = self.find("paying", |r| Some(r.id(2)) == source)?;
                let mana: Vec<_> = self.records[i].get(3).split(['{', '}']).filter(|s| !s.is_empty()).collect();
                let mana = rf_cards::mana::ManaCost::parse(&mana.join(" "));
                number((mana.map_or(0, |m| m.mana_value()) - usual).max(0))
            }
            Question::Exert => {
                let i = self.find("exert", |r| player(r.get(1)) == Some(d.player));
                yes_no(i.is_some_and(|i| list(self.records[i].get(2)).any(|id| Some(id) == source)))
            }
            // Forge's AI never asks for help
            Question::Assist | Question::Help => Some(vec![0; d.min]),
            Question::OneCost => {
                let i = self.find("costs", |r| Some(r.id(1)) == source)?;
                let java = self.records[i].get(4).to_owned();
                let parts = |text: &str| Cost::parse(text).map_or_else(|_| Vec::new(), |c| c.parts);
                let fits = |c: &Choice| {
                    let Choice::Text(text) = c else { return false };
                    let parts = parts(text);
                    !parts.is_empty() && parts.iter().all(|p| java.contains(&format!("{}/", p.args.join("/"))))
                };
                // what is left is the one that only costs mana
                let mana = |c: &Choice| matches!(c, Choice::Text(text) if parts(text).is_empty());
                let found = d.choices.iter().position(fits).or_else(|| d.choices.iter().position(mana))?;
                Some(vec![found])
            }
            Question::X if self.acting_for_mana => {
                let i = self.find("made", |r| Some(r.id(2)) == source)?;
                number(self.records[i].get(6).parse().ok()?)
            }
            Question::X if self.paid_x(g, d).is_some() => number(self.paid_x(g, d)?),
            Question::X if self.announced.iter().any(|(id, _)| Some(*id) == d.source) => {
                let i = self.announced.iter().rposition(|(id, _)| Some(*id) == d.source)?;
                number(self.announced.remove(i).1)
            }
            Question::X if self.suspends(d).is_some() => {
                let here = || self.records[self.at..self.until].iter();
                // one land or artifact can have made several
                let paid = here().find(|r| r.kind() == "paid" && Some(r.id(2)) == source && !r.get(4).is_empty());
                let made = paid.map(|r| r.get(4).split(',').count());
                let made = made.unwrap_or_else(|| here().filter(|r| r.kind() == "mana").count());
                let cost = g.card(d.source?).rules.suspend.as_ref()?.1.mana.mana_value();
                number(i32::try_from(made).ok()? - cost)
            }
            Question::X if self.given_for_trigger(source).is_some() => number(self.given_for_trigger(source)?),
            // nothing tapped for a trigger's "tap any number" cost: the X of the stack is that of what it made then
            Question::X if self.tapped_none_for_trigger(g, d) => number(0),
            // something turned face up for X. Only what was paid says how much
            Question::X if self.special_paid(source).is_some() => number(self.special_paid(source)?),
            Question::X if !self.records[self.at..self.until].iter().any(|r| !r.used && r.kind() == "stack") => {
                // a triggered ability that wants X life as it resolves; only the life says how much
                let next = self.records[self.until..].iter();
                let next = next.take(3).find(|r| r.kind() == "player" && player(r.get(1)) == Some(d.player));
                let Some(next) = next else {
                    // whoever gives all of it has lost before there is another state
                    let over = self.records[self.at..].iter().any(|r| r.kind() == "over");
                    return d.choices.len().checked_sub(1).filter(|_| over).map(|i| vec![i]);
                };
                number(g.player(d.player).life - next.get(2).parse::<i32>().ok()?)
            }
            // life that is paid as something enters is only to be seen in what is left
            Question::X if self.find("stack", |r| Some(r.id(2)) == source).is_none() => {
                let next = self.records.get(self.until..)?.iter();
                let mut lives = next.filter(|r| r.kind() == "player" && player(r.get(1)) == Some(d.player));
                number(g.player(d.player).life - lives.next()?.get(2).parse::<i32>().ok()?)
            }
            Question::X => {
                let i = self.find("stack", |r| Some(r.id(2)) == source)?;
                let x: i32 = self.records[i].get(4).parse().ok()?;
                if let Some(Target::Card(o)) = self.target(self.records[i].get(6))
                    && wrong_x(g, d.source?, o.id, x)
                {
                    self.fail(format!("{AI_ODDITY}{OTHER_X}"));
                }
                number(x)
            }
            Question::Mode => {
                let modes = match self.next("modes", |r| Some(r.id(1)) == source) {
                    Some(r) => r.fields.get(2..)?.to_vec(),
                    // an effect that casts a spell does not ask, but the stack shows what it was
                    None => {
                        let i = self.find("stack", |r| Some(r.id(2)) == source)?;
                        let on_stack = self.records[i].fields.get(11..)?.to_vec();
                        if self.without_mode(g, d.source) {
                            self.fail(format!("{AI_ODDITY}it cast a spell without choosing any of its modes"));
                            return None;
                        }
                        let offered = |m: &String| d.choices.contains(&Choice::Mode(m.clone()));
                        on_stack.into_iter().filter(offered).collect()
                    }
                };
                // choosing none is written as one without a name
                let modes: Vec<_> = modes.into_iter().filter(|m| !m.is_empty()).collect();
                if modes.len() > d.max {
                    self.fail(TOO_MANY_MODES.to_owned());
                }
                if self.has_modes_twice(source, &modes) {
                    self.fail(format!("{RECORDER_FAULT}{MODES_TWICE}"));
                    return None;
                }
                if d.source.is_some_and(|id| worth_too_much(g, id, &modes)) {
                    self.fail(format!("{AI_ODDITY}{TOO_MANY_PRINTS}"));
                    return None;
                }
                // a mode chosen twice is offered twice
                let mut picked: Vec<usize> = Vec::new();
                for m in modes {
                    let fits = |i: &usize| !picked.contains(i) && d.choices[*i] == Choice::Mode(m.clone());
                    let i = (0..d.choices.len()).find(fits)?;
                    picked.push(i);
                }
                Some(picked)
            }
            Question::KeepTargets { old, part } => {
                let i = self.find("stack", |r| Some(r.id(2)) == source)?;
                let targets = self.records[i].get(6).split(';').nth(*part)?;
                let same = |a: Target, b: &Target| match (a, b) {
                    (Target::Card(a), Target::Card(b)) => a.id == b.id,
                    (a, b) => a == *b,
                };
                let java: Vec<_> = targets.split(',').filter(|t| !t.is_empty() && *t != "-").collect();
                let kept = |(t, o): (&&str, &Target)| self.target(t).is_some_and(|t| same(t, o));
                yes_no(java.len() == old.len() && java.iter().zip(old).all(kept))
            }
            Question::Target { part, chosen, .. } => {
                if self.without_mode(g, d.source) {
                    self.fail(format!("{AI_ODDITY}it cast a spell without choosing any of its modes"));
                    return None;
                }
                if source.is_some_and(|id| self.was_aborted(id)) {
                    self.fail(format!("{AI_ODDITY}{NO_TARGETS}"));
                    return None;
                }
                let i = self.find("stack", |r| Some(r.id(2)) == source)?;
                if self.forgot_mode(g, i) {
                    self.fail(format!("{AI_ODDITY}it lost the mode of a triggered ability that it copied"));
                    return None;
                }
                let targets = self.records[i].get(6).split(';').nth(*part)?.to_owned();
                let before = self.records[..self.at].iter();
                let again = before.filter(|r| r.kind() == "stack" && Some(r.id(2)) == source);
                let again = again.filter(|r| r.get(1) == "ability").any(|r| r.get(6) == targets);
                // some are chosen one at a time
                let left = if d.max == 1 || *chosen > 0 { (*chosen, 1) } else { (0, usize::MAX) };
                let named = targets.split(',').filter(|t| !t.is_empty() && *t != "-");
                if let Some(from) = d.source
                    && named.clone().filter_map(|t| self.target(t)).any(|t| guarded_by_x(g, t, from))
                {
                    self.fail(format!("{AI_ODDITY}it chose a target before X counted"));
                    return None;
                }
                let wanted = named.skip(left.0).take(left.1).map(|t| {
                    let t = self.target(t)?;
                    d.choices.iter().position(|c| is_choice(c, t))
                });
                let wanted: Option<Vec<_>> = wanted.collect();
                // `CharmEffect` copies the chosen mode, but the mode itself keeps the targets the AI gave
                // it. `CountersMultiplyAi` finds them the next time and does not look for others.
                // It may also only have thought about it then, and the target has left since.
                let left = targets.split(',').any(|t| {
                    let away = |o: Obj| !matches!(g.card(o.id).zone, Zone::Battlefield | Zone::Stack);
                    matches!(self.target(t), Some(Target::Card(o)) if away(o))
                });
                let here = |c: &Choice| matches!(c, Choice::Card(id) if g.card(*id).zone == Zone::Battlefield);
                let explores = self.records[i].get(7).contains("explores") && !self.is_random(d.player);
                let mut named = targets.split(',').filter_map(|t| self.target(t));
                if wanted.is_none() && explores && named.any(|t| d.source.is_some_and(|from| is_protected(g, t, from)))
                {
                    self.fail(format!("{AI_ODDITY}{EXPLORES}"));
                } else if wanted.is_none() && (again || left && d.choices.iter().all(here)) && is_modal(g, d.source?) {
                    self.fail(format!("{AI_ODDITY}it kept the target a mode had the last time"));
                } else if wanted.is_none() && self.target_has_left(g, d, i) {
                    self.fail(format!("{AI_ODDITY}it kept a target from before that has left its zone"));
                } else if wanted.is_none() && self.passed_flagbearer(g, i) {
                    self.fail(format!("{AI_ODDITY}{NO_FLAGBEARER}"));
                }
                wanted
            }
            Question::Share { of, .. } => {
                let i = self.find("stack", |r| Some(r.id(2)) == source)?;
                let shares = self.records[i].get(6).split([',', ';']).filter_map(|t| t.split_once('*'));
                let this = |t: &str| self.target(t) == Some(plain(g, *of));
                let share = shares.filter(|(t, _)| this(t)).find_map(|(_, n)| n.parse().ok())?;
                number(share)
            }
            // `PlayerControllerAi.divideShield` gives nobody anything, and random players leave it at that
            Question::Shield { .. } => number(0),
            // `PlayerControllerAi.chooseAbilityToModifyWith` never takes one, and random players leave it at that
            Question::ChangeRoll | Question::RollAgain => Some(Vec::new()),
            Question::Choose(Wanted::Objects) if d.about.as_deref() == Some(CHANGE_DICE) => Some(Vec::new()),
            // they go on the stack next
            Question::OrderCopies => {
                let window = self.records[self.at..self.until].iter().filter(|r| !r.used && r.kind() == "stack");
                let mut order: Vec<usize> = Vec::new();
                for r in window {
                    let targets: Vec<_> =
                        r.get(6).split([',', ';']).filter_map(|t| self.target(t.split('*').next()?)).collect();
                    let this = |i: &usize| !order.contains(i) && targets.iter().any(|t| is_choice(&d.choices[*i], *t));
                    order.extend((0..d.choices.len()).find(this));
                }
                let rest: Vec<_> = (0..d.choices.len()).filter(|i| !order.contains(i)).collect();
                order.extend(rest);
                Some(order)
            }
            Question::OrderTriggers => {
                let window: Vec<_> = (self.at..self.until)
                    .filter(|i| {
                        let r = &self.records[*i];
                        !r.used && r.kind() == "stack" && r.get(1) == "trigger" && player(r.get(3)) == Some(d.player)
                    })
                    .collect();
                // the surest matches first, so that the others are left for what is not so clear
                let mut places = vec![None; window.len()];
                // a recording can also know only one of the things that it is about, such as the blocker
                let sure = [(true, 4), (true, 3), (true, 2), (true, 1), (true, 0), (false, 2), (false, 1), (false, 0)];
                for (text, cause) in sure {
                    for (place, i) in
                        window.iter().enumerate().filter(|(p, _)| places[*p].is_none()).collect::<Vec<_>>()
                    {
                        let r = &self.records[*i];
                        let causes: Vec<_> = match self.about(*i) {
                            Some(about) => {
                                let named = about.fields[2..].iter().filter_map(|f| f.split_once('='));
                                named.flat_map(|(_, t)| t.split(',')).filter_map(|t| self.target(t)).collect()
                            }
                            None => r.get(8).split(',').filter_map(|t| self.target(t)).collect(),
                        };
                        let same = |c: &Choice| {
                            let Choice::Trigger { source, about, amount, text: t } = c else { return false };
                            // how much life it is about, or damage
                            let named = self.about(*i).into_iter().flat_map(|r| &r.fields[2..]);
                            let mut amounts = named.filter_map(|f| f.split_once("Amount=#")?.1.parse::<i32>().ok());
                            self.is(r.id(2), *source)
                                && (cause == 0 || amounts.all(|n| n == *amount))
                                && (!text || same_text(g, *source, t, r.get(7)) || same_end(t, r.get(7)))
                                && match cause {
                                    // exactly these cards, such as the tokens that are exiled then, or none; and
                                    // first of all those that are also about the players whom Java names
                                    3 | 4 => {
                                        let cards = |of: &mut dyn Iterator<Item = Target>| -> BTreeSet<CardId> {
                                            let card = |t| if let Target::Card(o) = t { Some(o.id) } else { None };
                                            of.filter_map(card).collect()
                                        };
                                        let players = causes.iter().filter(|t| matches!(t, Target::Player(_)));
                                        cards(&mut about.iter().copied()) == cards(&mut causes.iter().copied())
                                            && (cause == 3 || players.clone().all(|t| about.contains(t)))
                                    }
                                    2 => about.iter().all(|t| causes.contains(&plain(g, *t))),
                                    1 => {
                                        let about: Vec<_> = about.iter().map(|t| plain(g, *t)).collect();
                                        !causes.is_empty() && causes.iter().all(|t| about.contains(t))
                                    }
                                    _ => true,
                                }
                        };
                        let open = |i: &usize| !places.contains(&Some(*i)) && same(&d.choices[*i]);
                        places[place] = (0..d.choices.len()).find(open);
                    }
                }
                let mut order: Vec<_> = places.into_iter().flatten().collect();
                // triggers Java never put on the stack have no targets; they go wherever
                order.extend((0..d.choices.len()).filter(|i| !order.contains(i)).collect::<Vec<_>>());
                Some(order)
            }
            Question::Attack => {
                let attacks = self.next("attack", |_| true)?.get(2).to_owned();
                let picked = attacks.split(',').filter(|a| !a.is_empty()).map(|a| {
                    let (id, defender) = a.split_once('>')?;
                    let wanted = Choice::Attack(
                        *self.ids.get(&id.parse().ok()?)?,
                        match self.target(defender)? {
                            Target::Card(o) => Target::Card(g.obj(o.id)),
                            t => t,
                        },
                    );
                    d.choices.iter().position(|c| *c == wanted)
                });
                picked.collect()
            }
            Question::Band(attacker) => {
                let attacker = self.java(*attacker)?.to_string();
                let attack = self.records[..self.until].iter().rev().find(|r| r.kind() == "attack")?;
                let mut bands = attack.get(3).split(',').map(|b| b.split('+').collect::<Vec<_>>());
                let Some(band) = bands.find(|b| b.contains(&attacker.as_str())) else { return Some(Vec::new()) };
                let others = band.iter().filter_map(|id| self.ids.get(&id.parse().ok()?));
                let others: Vec<_> = others.map(|id| Choice::Card(*id)).collect();
                Some(d.choices.iter().position(|c| others.contains(c)).into_iter().collect())
            }
            Question::Block(blocker) => {
                let Some(i) = self.find("block", |r| player(r.get(1)) == Some(d.player)) else {
                    return Some(Vec::new());
                };
                let blocker = self.java(*blocker)?.to_string();
                let blocks = self.records[i].get(2).split(',').filter_map(|a| {
                    let (attacker, blockers) = a.split_once('<')?;
                    let attacker = self.ids.get(&attacker.parse().ok()?)?;
                    blockers.split('+').any(|b| b == blocker).then_some(*attacker)
                });
                let blocks: Vec<_> = blocks.collect();
                // who blocks one of a band blocks all of it, even those that it could not block alone
                let band = |id: CardId| g.combat.iter().flat_map(|c| &c.attacks).find(|a| a.attacker.id == id);
                let mut bands: BTreeMap<_, Option<usize>> = BTreeMap::new();
                for id in blocks {
                    let at = d.choices.iter().position(|c| *c == Choice::Card(id));
                    let known = bands.entry(band(id).map(|a| a.band)).or_default();
                    *known = known.or(at);
                }
                bands.into_values().collect()
            }
            Question::CombatDamage(a, b) => {
                let attacker = &g.card(*a).rules;
                let (divides, tramples) = (attacker.divides_damage, g.card(*a).now.kws.has(Kw::Trample));
                let (a, b) = (self.java(*a)?, self.java(*b)?.to_string());
                let i = self.find("damage", |r| r.id(1) == a)?;
                // Butcher Orgg, which only divides it like that if its controller says so
                let past = self.records[i].get(2).split(',').any(|s| s.starts_with("rest="));
                if divides && !tramples && past && d.choices.len() == 1 {
                    self.fail(format!("{AI_ODDITY}it divided damage as it liked after it had said no to that"));
                    return None;
                }
                let shares = self.records[i].get(2).split(',').filter_map(|s| s.split_once('='));
                let share = shares.filter(|(id, _)| *id == b).find_map(|(_, n)| n.parse().ok()).unwrap_or(0);
                // ComputerUtilCombat.getEnoughDamageToKill counts what would change the damage, but how
                // much is lethal does not depend on that
                let least =
                    d.choices.iter().filter_map(|c| if let Choice::Number(n) = c { Some(*n) } else { None }).min();
                let changes = |c: &rf_engine::state::Card| {
                    c.zone == Zone::Battlefield
                        && c.rules.replacements.iter().any(|r| matches!(r.on, Occasion::Damaged { .. }))
                };
                // what kills it without waste is offered first, and nothing goes past a blocker that gets less
                let goes_past = self.records[i].get(2).split(',').any(|s| s.starts_with("rest="));
                let first = if let Some(Choice::Number(n)) = d.choices.first() { *n } else { 0 };
                let too_little = least.is_some_and(|least| share < least) || goes_past && share < first;
                if too_little && g.cards.iter().any(changes) {
                    self.fail(format!(
                        "{AI_ODDITY}it assigned less than lethal damage to a blocker and the rest past it"
                    ));
                }
                if number(share).is_none() && share > 0 && g.battlefield.iter().any(|id| destroys_the_damaged(g, *id)) {
                    self.fail(UNDERASSIGNED.to_owned());
                }
                number(share)
            }
            // only a person can do that in Forge
            Question::May(text) if text == rf_engine::decide::SERUM_POWDER => yes_no(false),
            Question::May(text) => {
                // `PlayEffect` first asks which card to play, and Forge's AI can choose none of them. Then nothing asks
                // whether to play it (Quicksilver Sea, seed 97000, game 25)
                if text.starts_with("play ") {
                    let refused = |r: &Record| {
                        r.get(3) == "refused" && player(r.get(1)) == Some(d.player) && Some(r.id(2)) == source
                    };
                    if let Some(i) = self.find("picks", refused) {
                        self.done(i);
                        return yes_no(false);
                    }
                }
                let r = self.next("confirm", |r| !r.get(2).starts_with("unless"))?;
                let (wanted, trigger) = (r.get(3) == "yes", r.get(2).starts_with("trigger"));
                // it can be wanted and then not be paid for, with or without a line that says so
                let asked = |r: &Record| trigger && player(r.get(1)) == Some(d.player) && Some(r.id(2)) == source;
                // the one who decides need not be the one who controls the trigger (`OptionalDecider$`)
                let paying = |r: &Record| (trigger || player(r.get(1)) == Some(d.player)) && Some(r.id(2)) == source;
                let left = |i: usize| {
                    if self.records[i].get(3) == "no" {
                        self.was_refused(i)
                    } else {
                        self.has_payments && self.find("paying", paying).is_none()
                    }
                };
                yes_no(wanted && !self.find("cost", asked).is_some_and(left))
            }
            Question::PayUnless { .. } => {
                let r =
                    self.next("confirm", |r| r.get(2).starts_with("unless") && player(r.get(1)) == Some(d.player))?;
                yes_no(r.get(3) == "yes")
            }
            // Java offers it as an ability of its own with the same text, so what was paid has to tell
            Question::AbilityCost => {
                let source = source?;
                let i = self.records[..self.until]
                    .iter()
                    .rposition(|r| r.used && r.kind() == "act" && r.get(2) == "use" && r.id(3) == source)?;
                let own = self.paid_own_cost(i, source);
                Some(vec![if own { 0 } else { d.choices.len() - 1 }])
            }
            Question::Miracle => {
                let asked = format!("trigger {}", source?);
                self.next("confirm", |r| r.get(2) == asked);
                yes_no(self.find("pending", |r| Some(r.id(2)) == source && r.get(3).ends_with("Miracle")).is_some())
            }
            Question::PlayAs => {
                // `PlayEffect` first asks which card to play. If there is only one it says that this is not
                // optional, but takes no for an answer, and that is not a question of its own here.
                // if it is a copy that is played, what is picked is the card
                let copy = d.source.filter(|id| g.card(*id).token);
                let original =
                    |c: JavaId| self.ids.get(&c).is_some_and(|id| copy.is_some_and(|copy| g.name(*id) == g.name(copy)));
                // only what comes before the spell is on the stack: what comes after is for the next one that is played
                let until_cast = (self.at..self.until)
                    .find(|i| self.records[*i].kind() == "stack" && !self.records[*i].used)
                    .unwrap_or(self.until);
                let picks = (self.at..until_cast).find(|i| {
                    let r = &self.records[*i];
                    let about_it = |c: JavaId| Some(c) == source || original(c);
                    let about_it = r.get(3) == "refused" || list(r.get(4)).any(about_it);
                    !r.used && r.kind() == "picks" && about_it && player(r.get(1)) == Some(d.player)
                });
                if let Some(i) = picks {
                    self.done(i);
                }
                let picks = picks.map(|i| &self.records[i]);
                // it is asked whether to play the card first, and can still fail to do it after that
                let mut asked = None;
                if picks.is_none_or(|r| r.get(3) != "refused") {
                    let asks = self.next("confirm", |r| r.get(2).starts_with("action"));
                    asked = asks.filter(|r| r.get(3) == "yes").map(|r| r.get(2).to_owned());
                }
                let mut source = source;
                if let (None, Some(copy)) = (source, copy) {
                    // the copy of a card, which Java numbers when it is cast
                    let new = |r: &Record| r.get(1) == "spell" && !self.ids.contains_key(&r.id(2));
                    if let Some(i) = self.find("stack", new) {
                        source = Some(self.records[i].id(2));
                        self.ids.insert(self.records[i].id(2), copy);
                    }
                }
                let wanted = self.find("stack", |r| r.get(1) == "spell" && Some(r.id(2)) == source).map(|i| {
                    let r = &self.records[i];
                    (r.get(9).to_owned(), r.get(10).to_owned())
                });
                let land = self.find("move", |r| Some(r.id(1)) == source && r.get(3) == "Battlefield");
                // a card that was discovered does not go to the hand if it turns out that it can't be cast, whether or
                // not it was on the stack already
                if wanted.is_none() && asked.as_ref().is_some_and(|by| self.discovers(by)) {
                    return Some(vec![0]);
                }
                // the only way, which went on the stack and was not paid for: Illusionary Mask casting a card that asks
                // for an additional cost (seed 99200, game 53)
                let tried = || self.find("move", |r| Some(r.id(1)) == source && r.get(3) == "Stack").is_some();
                if wanted.is_none() && asked.is_some() && d.choices.len() == 1 && tried() {
                    return Some(vec![0]);
                }
                let picked = d.choices.iter().position(|c| {
                    let Choice::CastAs(id, way) = c else { return false };
                    if g.as_face(*id, way.face).rules.is(CoreType::Land) {
                        return land.is_some() && wanted.is_none();
                    }
                    let Some((face, alt)) = &wanted else { return false };
                    let here = g.way_alt(*id, *way).map_or_else(|| "-".to_owned(), |a| format!("{a:?}"));
                    // Java marks a spell cast for its madness cost, which is not a choice here
                    let same = here == *alt || way.alt.is_none() && alt == "Madness" || here == "Fuse" && alt == "-";
                    let one_of = || !g.as_face(*id, g.face_cast(*id, *way)).rules.one_of.is_empty();
                    let same = same || here == "-" && alt == "OtherCost" && one_of();
                    // cast face down because an effect says so, as with Illusionary Mask
                    let same = same || here == "-" && alt == "FaceDown" && way.face.is_down();
                    *face == format!("{:?}", java_face(g.face_cast(*id, *way))) && same
                });
                Some(picked.into_iter().collect())
            }
            Question::PayTrigger(_) => yes_no(self.paid_trigger(d)?),
            Question::Sacrifice if let Some(answer) = self.sacrificed(d) => Some(answer),
            Question::Discard | Question::Find(_) => match self.picked(d) {
                Some(answer) => answer,
                // recordings from before picks were written down; `DigEffect` moves what was picked
                // in reverse
                None if matches!(&d.question, Question::Find(what) if what.starts_with("looked-at")) => {
                    if d.min == 0 && self.chose_nothing(d) {
                        return Some(Vec::new());
                    }
                    self.moved(g, d).map(|picked| picked.into_iter().rev().collect())
                }
                None => self.moved(g, d),
            },
            Question::Reveal | Question::Who => self.picked(d)?,
            Question::KeepLegend => {
                // Java asks for no card in particular, and newer recordings have what was chosen
                let i = self
                    .find("choose", |r| (r.get(2), r.get(3)) == ("-1", "entity") && player(r.get(1)) == Some(d.player));
                let kept = i.and_then(|i| {
                    let id = self.records[i].id(4);
                    d.choices.iter().position(|c| matches!(c, Choice::Card(x) if self.is(id, *x)))
                });
                match (i, kept) {
                    (Some(i), Some(kept)) => {
                        self.records[i].used = true;
                        Some(vec![kept])
                    }
                    _ => self.moved(g, d),
                }
            }
            Question::Sacrifice => self.moved(g, d),
            // `AiController.chooseSingleReplacementEffect` takes the first, and effects in the command zone
            // come before spells on the stack in `Game.forEachCardInGame`
            Question::DiscardInstead => {
                let i = self.find("picks", |r| r.get(3) == "unless" && player(r.get(1)) == Some(d.player))?;
                yes_no(list(self.records[i].get(4)).count() == 1)
            }
            Question::CardName => {
                let name = self.next("cardname", |r| player(r.get(1)) == Some(d.player))?.get(2).to_owned();
                Some(vec![d.choices.iter().position(|c| *c == Choice::Text(name.clone()))?])
            }
            Question::DrawUpTo => {
                number(self.next("number", |r| player(r.get(1)) == Some(d.player))?.get(3).parse().ok()?)
            }
            Question::ScryBottom | Question::ScryTop | Question::Surveil => {
                let bottom = d.question != Question::ScryTop;
                let i = self.find("scry", |r| player(r.get(1)) == Some(d.player))?;
                let cards: Vec<_> = list(self.records[i].get(if bottom { 3 } else { 2 })).collect();
                // the order on top is only asked for if more than one card stays there
                let done = !bottom || list(self.records[i].get(2)).count() < 2;
                self.records[i].used = done;
                let picked = cards
                    .iter()
                    .map(|id| d.choices.iter().position(|c| matches!(c, Choice::Card(x) if self.is(*id, *x))));
                picked.collect()
            }
            Question::AttachTo if let Some(answer) = self.picked_host(d) => Some(answer),
            Question::AttachTo => {
                // newer recordings say what was chosen
                let said = self.find("choose", |r| self.chose(r, Wanted::Objects, d));
                if let Some(answer) = said.and_then(|i| self.chosen(&self.records[i], Wanted::Objects, d)) {
                    said.into_iter().for_each(|i| self.done(i));
                    return Some(answer);
                }
                let aura = self.java(d.source?)?;
                let next = self.records[self.until..].iter();
                let host = next.filter(|r| r.kind() == "permanent").find(|r| r.id(1) == aura).map(|r| r.id(10));
                // if it is gone already, so is what it was on
                let host = host.or_else(|| {
                    let mut gone = self.records[self.at..self.until].iter().rev();
                    let died = |r: &&Record| r.kind() == "move" && r.get(2) == "Battlefield" && r.get(3) == "Graveyard";
                    gone.find(|r| died(r) && r.id(1) == aura)?;
                    gone.find(died).map(|r| r.id(1))
                })?;
                Some(vec![d.choices.iter().position(|c| matches!(c, Choice::Card(id) if self.is(host, *id)))?])
            }
            Question::Arrange if let Some(order) = self.ordered(d) => Some(order),
            Question::Arrange if self.moved_order(d).is_some() => self.moved_order(d),
            Question::Arrange => {
                let cards: Vec<_> =
                    d.choices.iter().filter_map(|c| if let Choice::Card(id) = c { Some(*id) } else { None }).collect();
                let mut order = self.arranged(&cards)?;
                // each card put on top covers the one before
                let next = state_players(&self.records[self.until..]);
                let tops: Vec<_> = next.filter_map(|r| self.ids.get(&list(r.get(5)).next()?).copied()).collect();
                if tops.contains(&order[0]) {
                    order.reverse();
                }
                order.iter().map(|id| cards.iter().position(|c| c == id)).collect()
            }
            Question::ManaColor => self.one_color(d),
            Question::Choose(wanted) => {
                // Java asks about each kind of counter in the order in which it finds them, which is another one each
                // time. So the answer to a kind or +1/+1 is the one that names that kind, if there is one
                let kind = match &d.choices[..] {
                    [Choice::Text(one), Choice::Text(kind)] if *wanted == Wanted::Counter && one == "P1P1" => {
                        Some(kind)
                    }
                    _ => None,
                };
                let named = kind.and_then(|kind| {
                    self.find("choose", |r| self.chose(r, *wanted, d) && r.get(4) == kind)
                        .or_else(|| self.find("choose", |r| self.chose(r, *wanted, d) && r.get(4) == "P1P1"))
                });
                let Some(i) = named.or_else(|| self.find("choose", |r| self.chose(r, *wanted, d))) else {
                    return match wanted {
                        Wanted::Type => self.entering_type(d),
                        Wanted::Colors => self.one_color(d),
                        // not every recorder has a line of its own for that
                        Wanted::Objects => self.picked(d)?,
                        _ => None,
                    };
                };
                let name = self.records[i].get(4);
                let offered = || d.choices.iter().any(|c| matches!(c, Choice::Text(t) if t == name));
                if *wanted == Wanted::Name
                    && d.source.is_some_and(|id| g.gives_chosen_name(id))
                    && !offered()
                    && g.cards.iter().any(|c| c.printed.name == name)
                {
                    // `RandomPlayer.chooseCardName` took the name of a token from a card that had its rules, which
                    // no person can name, until it was repaired (game 79 of the run a17)
                    let token = !g.cards.iter().any(|c| c.printed.name == name && !c.token);
                    if token && self.is_random(d.player) {
                        self.fail(format!("{RECORDER_FAULT}a random player named a token"));
                        return None;
                    }
                    self.fail(format!("{AI_ODDITY}it named a card of another kind than it was asked for"));
                    return None;
                }
                let answer = self.chosen(&self.records[i], *wanted, d);
                if answer.is_some() {
                    self.done(i);
                }
                answer
            }
            Question::Pay(how) => match how {
                Paying::Tap if !self.acting_for_mana => {
                    // a trigger that comes of it can have paid nothing
                    self.paid_with(d, "Tapped").filter(|a| d.allows(a)).or_else(|| self.taps(d))
                }
                Paying::Tap => self.taps(d),
                Paying::Untap => self.paid_with(d, "Untapped"),
                Paying::Unattach => self.paid_with(d, "Unattached"),
                Paying::ToLibrary if self.paid_twice(self.at, self.until) => {
                    self.fail(format!("{AI_ODDITY}{PAID_TWICE}"));
                    None
                }
                Paying::Exile | Paying::Return | Paying::ToLibrary | Paying::ToGraveyard => self.moved(g, d),
                // without a line about it nobody can tell, and it does not matter
                Paying::Reveal => self
                    .paid_with(d, "Revealed")
                    .filter(|picked| picked.len() >= d.min)
                    .or_else(|| self.shown(d))
                    .or_else(|| Some((0..d.min).collect())),
                Paying::Exert => self.paid_with(d, "Exerted"),
                Paying::GainControl => {
                    let paid = self.paid_with(d, "ControlGainedCards").filter(|a| !a.is_empty());
                    paid.or_else(|| self.gained(d))
                }
                Paying::Forage => {
                    let for_mana = self.paid_with.iter().find(|(card, _)| Some(*card) == d.source);
                    let text = match for_mana {
                        Some((_, text)) => text.as_str(),
                        None => self.records[self.find("costs", |r| Some(r.id(1)) == source)?].get(2),
                    };
                    let lists = text.split(';');
                    let n = lists.filter_map(|l| l.strip_prefix("Foraged=")).flat_map(list).count();
                    let wanted = if n == 3 { "exile three cards" } else { "sacrifice a Food" };
                    Some(vec![d.choices.iter().position(|c| *c == Choice::Text(wanted.to_owned()))?])
                }
                Paying::Counters | Paying::PutCounters => {
                    let known = |f: &Self, r: &Record| {
                        d.choices.iter().any(|c| matches!(c, Choice::Card(id) if f.is(r.id(1), *id)))
                    };
                    let id = match self.counters(*how == Paying::PutCounters, known) {
                        Some(i) => self.records[i].id(1),
                        // no counter at all is not written down, but it is paid with something
                        None => {
                            let of = |r: &Record| r.kind() == "costs" && Some(r.id(1)) == source;
                            let r = self.records[self.at..self.until].iter().find(|r| of(r))?;
                            let on = r.get(2).split(';').find_map(|l| l.strip_prefix("CounterPut="))?;
                            on.parse().ok()?
                        }
                    };
                    Some(vec![d.choices.iter().position(|c| matches!(c, Choice::Card(x) if self.is(id, *x)))?])
                }
                Paying::Whose => {
                    let i = self.find("move", |r| matches!(r.get(3), "Exile" | "Library"))?;
                    let owner = g.card(*self.ids.get(&self.records[i].id(1))?).owner;
                    Some(vec![d.choices.iter().position(|c| *c == Choice::Player(owner))?])
                }
            },
            Question::CounterKind => {
                let i = self.counters(false, |_, r| Some(r.id(1)) == source).or_else(|| {
                    // which permanent it is has been found out from the same line
                    (self.at..self.until).rfind(|i| {
                        let r = &self.records[*i];
                        r.kind() == "counters" && Some(r.id(1)) == source && r.get(4) != r.get(3)
                    })
                })?;
                let kind = self.records[i].get(2).to_owned();
                Some(vec![d.choices.iter().position(|c| *c == Choice::Text(kind.clone()))?])
            }
            Question::Draft => {
                let name = self.next("draft", |r| player(r.get(1)) == Some(d.player))?.get(3).to_owned();
                Some(vec![d.choices.iter().position(|c| *c == Choice::Text(name.clone()))?])
            }
            Question::OpeningHand => {
                // older recordings begin after that
                let used = self.next("opening", |r| player(r.get(1)) == Some(d.player));
                let used = used.map_or_else(String::new, |r| r.get(2).to_owned());
                let used = list(&used);
                used.map(|id| d.choices.iter().position(|c| matches!(c, Choice::Card(x) if self.is(id, *x)))).collect()
            }
            Question::Replacement => {
                let who = d.player;
                let r = self.next("replace", |r| player(r.get(1)) == Some(who)).map(|r| (r.id(2), r.get(3).to_owned()));
                let Some((host, text)) = r else { return Some(vec![0]) };
                let of = |c: &Choice, same: bool| match c {
                    Choice::Replacement { source, text: t } => {
                        // Java names the keyword
                        let guarded = text.starts_with("Protection") && t.ends_with("is protected from damage");
                        self.is(host, *source) && (!same || guarded || same_text(g, *source, t, &text))
                    }
                    _ => false,
                };
                let find = |same| d.choices.iter().position(|c| of(c, same));
                // what an effect says about a card comes from that effect in Java, and from the card here; and a token
                // that is about to enter is not known yet
                let says = |c: &Choice| matches!(c, Choice::Replacement { source, text: t } if same_text(g, *source, t, &text));
                let said = || d.choices.iter().position(says);
                // `Modular 4 (This creature enters with four +1/+1 counters on it...)`, if only one can be meant
                let counters = || {
                    let ours = |c: &Choice| matches!(c, Choice::Replacement { text, .. } if text.ends_with(" enters with counters."));
                    let mut all = (0..d.choices.len()).filter(|i| ours(&d.choices[*i]));
                    let one = all.next().filter(|_| text.contains("enters with") && text.contains("counter"));
                    one.filter(|_| all.next().is_none())
                };
                // the keywords of a player are on a card of their own in Java
                let own = |c: &Choice| {
                    let ours = matches!(c, Choice::Replacement { text, .. } if text == "Protection from everything");
                    ours && text.starts_with("Protection") && !self.ids.contains_key(&host)
                };
                let players = || d.choices.iter().position(own);
                Some(vec![find(true).or_else(|| find(false)).or_else(said).or_else(counters).or_else(players)?])
            }
            // what it decided is written down with the next state
            Question::Untap => {
                let id = source?;
                // newer recordings say what was decided, as something else can happen instead
                let fits = |r: &Record| r.id(2) == id && player(r.get(1)) == Some(d.player) && r.get(3) == "binary";
                if let Some(r) = self.next("choose", fits) {
                    return yes_no(r.get(4) == "yes");
                }
                let next = self.records[self.until..].iter();
                let tapped = next.filter(|r| r.kind() == "permanent").find(|r| r.id(1) == id)?.get(5) == "tapped";
                yes_no(!tapped)
            }
            // only the next state tells
            Question::UntapSome => {
                if let Some(answer) = self.picked(d) {
                    return answer;
                }
                let next = self.records[self.until..].iter().skip(1).take_while(|r| r.kind() != "state");
                let untapped: Vec<_> =
                    next.filter(|r| r.kind() == "permanent" && r.get(5) == "untapped").map(|r| r.id(1)).collect();
                let picked =
                    |c: &Choice| matches!(c, Choice::Card(id) if untapped.iter().any(|java| self.is(*java, *id)));
                Some((0..d.choices.len()).filter(|i| picked(&d.choices[*i])).take(d.max).collect())
            }
            Question::DamageSource | Question::Source => self.chosen_one(d),
            // there is no line for it, but the next state says which doors are open
            Question::Door(doors) => {
                let next = self.records[self.until..].iter().take_while(|r| r.kind() != "act");
                let then = next.filter(|r| r.kind() == "permanent").find(|r| Some(r.id(1)) == source)?.get(12);
                let now = g.card(d.source?).face;
                let open = |door: Face| now == Face::Original || now == door;
                let after = |door: Face| {
                    let is = |d: Face| open(d) != (d == door);
                    match (is(Face::LeftSplit), is(Face::RightSplit)) {
                        (true, true) => "Original",
                        (true, false) => "LeftSplit",
                        (false, true) => "RightSplit",
                        (false, false) => "EmptyRoom",
                    }
                };
                Some(vec![doors.iter().position(|door| after(*door) == then)?])
            }
            Question::Protection => {
                let r = self.next("protection", |r| player(r.get(1)) == Some(d.player))?;
                let chosen = Choice::Text(r.get(2).to_owned());
                Some(vec![d.choices.iter().position(|c| *c == chosen)?])
            }
            Question::Keyword => {
                let chosen =
                    Choice::Text(self.next("keyword", |r| player(r.get(1)) == Some(d.player))?.get(2).to_owned());
                Some(vec![d.choices.iter().position(|c| *c == chosen)?])
            }
            // only asked if the game has begun again: a hand that is not kept is shuffled away
            Question::Mulligan => yes_no(self.find("shuffle", |r| player(r.get(1)) == Some(d.player)).is_some()),
            Question::Bottom => self.moved(g, d),
        }
    }

    /// What was done if it was to suspend the card that asks.
    fn suspends(&self, d: &Decision) -> Option<&Record> {
        let source = d.source.and_then(|id| self.java(id))?;
        let acts = self.records[self.at..self.until].iter().filter(|r| r.kind() == "act");
        acts.filter(|r| r.get(2) == "special" && r.get(8) == "Suspend").find(|r| r.id(3) == source)
    }

    /// Which of several ways to cast a card that only differ in what they cost was used, such as warp twice.
    /// The line does not say, but the mana follows.
    fn by_mana_paid(&self, g: &Game, d: &Decision, act: usize, extra: Option<&str>, card: CardId) -> Option<usize> {
        let r = &self.records[act];
        let java = r.id(3);
        let discarded =
            self.find("costs", |l| l.id(1) == java).is_some_and(|i| self.records[i].get(2).contains("Discarded="));
        let fits = d.choices.iter().enumerate().filter_map(|(i, c)| {
            // the usual way to cast it is one of them
            let (id, way) = match c {
                Choice::CastAs(id, way) => (*id, *way),
                Choice::Cast(id) => (*id, Way::default()),
                _ => return None,
            };
            if id != card || r.get(2) != "cast" || !way_fits(g, r, &self.ids, extra, card, way) {
                return None;
            }
            let rules = &g.as_face(card, way.face).rules;
            let instead = g.may_play(way.permit).filter(|m| m.instead_of_mana).and_then(|m| m.cost);
            let usual = || rules.mana_cost.as_ref().map(|m| m.mana_value());
            let cost = instead.map(|c| c.mana.mana_value());
            // flashback from an effect, with or without retrace on top of it: only what was discarded says which
            let discards = way.alt.is_some_and(|a| {
                rules.ways[a].cost.parts.iter().any(|p| matches!(p.pay, rf_engine::rules::Pay::Discard(_)))
            });
            let cost = cost.or_else(|| way.alt.map(|a| rules.ways[a].cost.mana.mana_value())).or_else(usual)?;
            // what is paid on top of the mana cost of the card
            let more = way.alt.is_some_and(|a| {
                matches!(rules.ways[a].pays, rf_engine::rules::Pays::Adds | rf_engine::rules::Pays::Same)
            });
            let cost = if more { cost + usual().unwrap_or(0) } else { cost };
            Some((i, cost, discards != discarded))
        });
        let fits: Vec<_> = fits.collect();
        if fits.len() < 2 {
            return None;
        }
        let after = self.records[act + 1..self.until].iter().take_while(|r| r.kind() != "stack");
        let paid = i32::try_from(after.filter(|r| r.kind() == "mana").count()).ok()?;
        // convoke and the like pay for a part of the usual cost, but not of one without any mana
        let fits = fits.into_iter().filter(|(_, cost, _)| *cost > 0 || paid == 0);
        fits.min_by_key(|(_, cost, other)| ((cost - paid).abs(), *other)).map(|(i, ..)| i)
    }

    fn chose(&self, r: &Record, wanted: Wanted, d: &Decision) -> bool {
        let kind = match wanted {
            Wanted::Objects => "entity",
            Wanted::Number => "number",
            Wanted::Type => "type",
            Wanted::Counter => "counter",
            Wanted::Name => "name",
            Wanted::Colors => "colors",
            Wanted::Ability => "ability",
            Wanted::Vote => "vote",
            Wanted::Sticker => "sticker",
            Wanted::Either => "binary",
            Wanted::Sector => "sector",
        };
        // a token that enters as a copy has not been seen yet
        let unseen = |s: CardId| self.java(s).is_none() && !self.ids.contains_key(&r.id(2));
        // Java does not say which card asks for a sector that is not for a creature
        let unnamed = wanted == Wanted::Sector && r.get(2) == "-1";
        let source = unnamed || d.source.is_none_or(|s| self.is(r.id(2), s) || unseen(s));
        player(r.get(1)) == Some(d.player) && r.get(3) == kind && source
    }

    /// Whether an ability was activated with a target that had been in the zone it looks at but is gone.
    fn target_has_left(&self, g: &Game, d: &Decision, stacked: usize) -> bool {
        let zone = |c: &Choice| if let Choice::Card(id) = c { Some(g.card(*id).zone) } else { None };
        let Some(from) = d.choices.first().and_then(zone) else { return false };
        let r = &self.records[stacked];
        let mut targets = r.get(6).split([',', ';']).filter(|t| !t.is_empty() && *t != "-");
        r.get(1) == "ability"
            && d.choices.iter().all(|c| zone(c) == Some(from))
            && targets.any(|t| {
                let was_there = |m: &&Record| m.kind() == "move" && m.get(1) == t && m.get(2) == format!("{from:?}");
                matches!(self.target(t), Some(Target::Card(o)) if g.card(o.id).zone != from)
                    && self.records[..self.at].iter().any(|m| was_there(&m))
            })
    }

    /// What a recorded choice picks from these choices.
    fn chosen(&self, r: &Record, wanted: Wanted, d: &Decision) -> Option<Vec<usize>> {
        let text = r.get(4);
        let find = |fits: &dyn Fn(&Choice) -> bool| d.choices.iter().position(fits);
        let object = |t: &str| {
            let t = self.target(t)?;
            find(&|c| match (c, t) {
                (Choice::Card(id), Target::Card(o)) => *id == o.id,
                (Choice::Player(p), Target::Player(q)) => *p == q,
                _ => false,
            })
        };
        let parts = || text.split(',').filter(|t| !t.is_empty());
        match wanted {
            Wanted::Objects => parts().map(object).collect(),
            Wanted::Number => {
                let wanted = Choice::Number(text.parse().unwrap_or(i32::MIN));
                // equal results are told apart by their place in the list, which only some lines say
                let place = r.get(5).parse::<usize>().ok().filter(|i| d.choices.get(*i) == Some(&wanted));
                Some(vec![place.or_else(|| find(&|c| *c == wanted))?])
            }
            Wanted::Type | Wanted::Counter => {
                Some(vec![find(&|c| matches!(c, Choice::Text(t) if t.eq_ignore_ascii_case(text)))?])
            }
            Wanted::Sticker => {
                let fits = |c: &Choice| matches!(c, Choice::Text(t) if t == text);
                if text == "-" { Some(Vec::new()) } else { Some(vec![find(&fits)?]) }
            }
            Wanted::Name => {
                let named = find(&|c| *c == Choice::Text(text.to_owned()));
                // where it matters which card it is, all that fit are there
                Some(vec![named.or_else(|| find(&|c| *c == Choice::Text("another card".to_owned())))?])
            }
            Wanted::Colors => {
                let mask: u8 = text.parse().ok()?;
                let names = ["white", "blue", "black", "red", "green"];
                let picked = names.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0);
                picked.map(|(_, n)| find(&|c| *c == Choice::Text((*n).to_owned()))).collect()
            }
            // Java's place in the list it was given, which has the same abilities in the same order
            Wanted::Ability | Wanted::Vote => {
                parts().map(|i| i.parse().ok().filter(|i| *i < d.choices.len())).collect()
            }
            Wanted::Either => Some(vec![usize::from(text != "yes")]),
            Wanted::Sector => find(&|c| *c == Choice::Text(text.to_owned())).map(|i| vec![i]),
        }
    }

    fn act(&mut self, g: &Game, d: &Decision) -> Option<Vec<usize>> {
        let i = (self.at..self.until)
            .find(|i| matches!(self.records[*i].kind(), "act" | "pass") && !self.records[*i].used)?;
        // some plans of the AI tap for mana first, without saying so. Mana that it took out of the pool to think
        // about it and put back has no tap before it.
        let tapped = |m: usize| {
            let tap = (self.at..m).rfind(|j| self.records[*j].kind() == "tap")?;
            (!self.records[tap].used).then_some((m, tap))
        };
        let mut loose = (self.at..i).filter(|j| self.records[*j].kind() == "mana" && !self.records[*j].used);
        if let Some((mana, tap)) = loose.find_map(tapped) {
            (self.acting_for_mana, self.records[tap].used, self.floating) = (true, true, true);
            self.records[mana].used = true;
            let card = *self.ids.get(&self.records[tap].id(1))?;
            return Some(vec![d.choices.iter().position(|c| matches!(c, Choice::MakeMana(id, _) if *id == card))?]);
        }
        self.records[i].used = true;
        self.acting_for_mana = self.records[i].get(5) == "mana";
        self.paid_with.clear();
        if self.tapped_when_gone(i) {
            self.fail(format!("{AI_ODDITY}{MANA_GONE}"));
            return None;
        }
        if self.doubles_what_left(i) {
            self.fail(format!("{AI_ODDITY}{LEFT_SINCE}"));
            return None;
        }
        if self.sacrificed_twice(i) {
            self.fail(format!("{AI_ODDITY}it paid with something it had already given up for mana"));
        }
        let r = &self.records[i];
        if r.kind() == "pass" {
            return Some(vec![0]);
        }
        let card = *self.ids.get(&r.id(3))?;
        if self.sacrificed_too_often(i) {
            self.fail(format!("{AI_ODDITY}it paid a sacrifice with something already sacrificed for mana"));
            return None;
        }
        // what is done to the spell then is not done to it: Undersimplify and Denied! counter nothing
        let java = self.records[i].id(3);
        let stacked = (i..self.until).find(|j| self.records[*j].kind() == "stack" && self.records[*j].id(2) == java);
        if stacked.is_some_and(|j| self.records[j].get(6).split([',', ';']).any(|t| t.contains('!'))) {
            let blame = if self.is_random(d.player) { RANDOM_ODDITY } else { AI_ODDITY };
            self.fail(format!("{blame}{SPELL_CARD}"));
            return None;
        }
        let r = &self.records[i];
        // recordings from before ways to cast were written down have optional costs among what was paid
        let extra = self.find("costs", |l| l.id(1) == r.id(3)).and_then(|i| {
            let mut options = self.records[i].get(3).split(',');
            options.find(|o| matches!(*o, "Buyback" | "Entwine" | "Offering")).map(str::to_owned)
        });
        let by_cost = || self.by_mana_paid(g, d, i, extra.as_deref(), card);
        let picked = by_cost().or_else(|| {
            d.choices.iter().position(|c| match (r.get(2), c) {
                ("land", Choice::PlayLand(id)) | ("cast", Choice::Cast(id)) => {
                    *id == card && way_fits(g, r, &self.ids, extra.as_deref(), card, Way::default())
                }
                ("land", Choice::PlayLandAs(id, way)) | ("cast", Choice::CastAs(id, way)) => {
                    *id == card && way_fits(g, r, &self.ids, extra.as_deref(), card, *way)
                }
                ("special", c) => special_fits(g, r, card, c),
                ("use", Choice::Activate(id, n) | Choice::MakeMana(id, n))
                    if *id == card && (r.get(5) == "mana") == matches!(c, Choice::MakeMana(..)) =>
                {
                    let a = &g.card(card).rules.activated[*n];
                    same_text(g, card, &a.text, r.get(4)) && (a.cost_text.is_empty() || a.cost_text == r.get(6))
                }
                _ => false,
            })
        });
        let any = || {
            d.choices.iter().position(|c| match c {
                Choice::Activate(id, _) => r.get(2) == "use" && *id == card,
                Choice::MakeMana(id, _) => r.get(5) == "mana" && *id == card,
                _ => false,
            })
        };
        // abilities from keywords have Forge's reminder text, which is not here
        let same_cost = || {
            let activated = &g.card(card).rules.activated;
            // `4 {R} {R}` and `{4}{R}{R}` are the same cost
            let plain = |text: &str| text.chars().filter(|c| !matches!(c, ' ' | '{' | '}')).collect::<String>();
            let fits = |c: &Choice| {
                matches!(c, Choice::Activate(id, n) if r.get(2) == "use" && r.get(5) != "mana" && *id == card
                    && !r.get(6).is_empty() && plain(&activated[*n].cost_text) == plain(r.get(6)))
            };
            // a card can have several that cost the same, such as Swampcycling and Islandcycling
            let words = |text: &str| -> BTreeSet<String> {
                text.split(|c: char| !c.is_alphanumeric()).map(str::to_lowercase).collect()
            };
            let java = words(r.get(4));
            // not every text is the same here, but what needs a target does in Java too
            let stacked = self.records[i..self.until].iter().find(|s| s.kind() == "stack" && s.id(2) == r.id(3));
            let aimed = stacked.map(|s| s.get(6).chars().any(|c| c.is_ascii_digit()));
            let alike = |c: &Choice| match c {
                Choice::Activate(_, n) => {
                    let targets = activated[*n].effect.chain().any(|e| e.target.is_some());
                    // how much of its text is in that, because a long text shares some words with any other
                    let own = words(&activated[*n].text);
                    (aimed == Some(targets), own.intersection(&java).count() * 100 / own.len().max(1))
                }
                _ => (false, 0),
            };
            let fitting = d.choices.iter().enumerate().filter(|(_, c)| fits(c));
            fitting.rev().max_by_key(|(_, c)| alike(c)).map(|(i, _)| i)
        };
        let picked = picked.or_else(same_cost);
        if picked.is_none() && self.dying_blocker(g, d.player, r) {
            self.fail(format!("{AI_ODDITY}{DYING_BLOCKER}"));
            return None;
        }
        if self.paid_with_none(g, i) {
            self.fail(format!("{AI_ODDITY}{NO_CARDS}"));
            return None;
        }
        if self.x_below_minimum(i) {
            self.fail(format!("{AI_ODDITY}it paid less for X than the cost allows"));
            return None;
        }
        let picked = picked.or_else(any).map(|p| self.by_giver(g, d, i, p));
        let answer = picked.map(|i| self.by_payment(g, d, card, i)).map(|i| vec![i]);
        // `StaticAbilityCantBeCast` needs `Card.getCastFrom`, which is only known once the spell is on the
        // stack; `AiController.canPlaySa` sets it before it asks, other places that ask do not
        if answer.is_none() && r.get(2) == "cast" && g.barred_from_zone(d.player, card) {
            self.fail(format!("{AI_ODDITY}it cast a spell from a zone that nothing can be cast from"));
            return None;
        }
        if self.borrowed_permission(g, d.player, i) {
            self.fail(format!("{AI_ODDITY}it cast a spell for free as another effect allows, without using that up"));
            return None;
        }
        if answer.is_none() && r.get(2) == "cast" && self.explores_sole_permanent(g, d.player, card) {
            self.fail(format!("{AI_ODDITY}it cast a spell with a target that the spell cannot have"));
            return None;
        }
        if answer.is_none() && r.get(2) == "use" && self.chose_for_other_x(g, card) {
            self.fail(format!("{AI_ODDITY}{OTHER_X}"));
            return None;
        }
        if answer.is_none() && r.get(6).contains("RevealFromExile<") && r.get(6).contains("NotedFor") {
            self.fail(format!("{AI_ODDITY}it used an ability without the card that has to be revealed for it"));
            return None;
        }
        if answer.is_none() && r.get(6).contains("Sac<") {
            // what it sacrificed for mana is gone by the time it pays the sacrifice
            let gone = |i: usize| self.records[i].kind() == "move" && self.records[i].get(3) == "Graveyard";
            let for_mana = (self.at..self.until).any(|i| gone(i) && self.records[i - 1].kind() == "tap");
            if for_mana {
                self.fail(format!("{AI_ODDITY}it paid a sacrifice with something already sacrificed for mana"));
            }
        }
        answer
    }

    /// How Java paid the mana for this: everything between its `paying` and `paid` lines. Payments for
    /// the mana abilities it used are in between and have lines of their own.
    fn payment(&mut self, g: &Game, p: PlayerId, source: CardId) -> Option<Payment> {
        let source = self.java(source)?;
        // triggers pay nothing when they go on the stack
        let about = |r: &Record| player(r.get(1)) == Some(p) && r.id(2) == source;
        let start = self.find("paying", |r| about(r) && r.get(3) != "{0}").or_else(|| self.find("paying", about))?;
        self.records[start].used = true;
        if self.paid_with.iter().all(|(card, _)| self.java(*card) != Some(source)) {
            self.paid_with.clear();
        }
        let (mut out, mut depth) = (Payment::default(), 0);
        // what was tapped or exiled; Java also writes down who could help when it only wonders
        let mut given_up = Vec::new();
        for i in start + 1..self.until {
            // an ability that was paid for, and then something else comes before it made any mana
            if depth == 1 && self.records[i].kind() == "paid" && self.records[i].get(3) == "yes" {
                let host = self.records[i].id(2);
                let next = self.after_replacements(i + 1);
                // triggers are paid for as well, but nothing is tapped for them
                let mut before = self.records[start..i].iter().rev().skip_while(|r| r.kind() != "paying").skip(1);
                let tapped = before
                    .by_ref()
                    .take_while(|r| !matches!(r.kind(), "paying" | "paid" | "made"))
                    .any(|r| r.kind() == "tap" && r.id(1) == host);
                if tapped
                    && next.is_none_or(|r| r.kind() != "made" || r.id(2) != host)
                    && let Some(card) = self.ids.get(&host).copied()
                {
                    out.uses.push(ManaUse { card, ability: makes_nothing(g, card), made: Vec::new(), x: 0 });
                }
            }
            let stale = self.records[i].kind() == "made" && self.new_mana(i).is_empty();
            let r = &mut self.records[i];
            match r.fields[0].as_str() {
                "made" if stale => r.used = true,
                "paying" => depth += 1,
                "paid" if depth > 0 => depth -= 1,
                "paid" => {
                    let mana = r.get(4).split(',').filter_map(|m| m.split_once(':'));
                    let spent = mana.filter_map(|(kind, id)| Some((kind.parse().ok()?, id.parse::<JavaId>().ok()?)));
                    let spent: Vec<(usize, JavaId)> = spent.collect();
                    let spent = spent.into_iter().map(|(kind, id)| Some((kind, *self.ids.get(&id)?)));
                    out.spent = spent.collect();
                    break;
                }
                "mana" => r.used = true,
                "help" if depth == 0 => {
                    let help: Vec<_> = helpers(r.get(2)).collect();
                    for (id, s) in help.into_iter().filter_map(|(id, s)| Some((*self.ids.get(&id)?, s))) {
                        out.helpers.retain(|(known, _)| *known != id);
                        out.helpers.push((id, s));
                    }
                }
                "tap" | "move" if depth == 0 => given_up.extend(self.ids.get(&r.id(1)).copied()),
                "made" => {
                    r.used = true;
                    if depth == 0 {
                        self.made(g, i, &mut out);
                    }
                }
                _ => {}
            }
        }
        let (helpers, uses) = (&mut out.helpers, &out.uses);
        helpers.retain(|(id, _)| given_up.contains(id) && uses.iter().all(|u| u.card != *id));
        if self.pays_for_effect(start) && out.uses.iter().any(|u| g.mana_costs_more(p, u.card, u.ability)) {
            self.fail(format!("{AI_ODDITY}it left out what a mana ability costs in addition"));
        }
        Some(out)
    }

    /// Whether what is paid for there is an effect: that comes after somebody passed, and not after a player
    /// did something.
    fn pays_for_effect(&self, start: usize) -> bool {
        let before = self.records[..start].iter().rev().find(|r| matches!(r.kind(), "act" | "pass"));
        before.is_some_and(|r| r.kind() == "pass")
    }

    /// The kinds of mana in a `made` line that are new. Mana that stays but becomes colorless, for example, is
    /// on the next such line again. The `mana` lines after it only have what was added.
    fn new_mana(&self, i: usize) -> Vec<usize> {
        let mut made = kinds(self.records[i].get(5));
        let after = self.records[i..self.until].iter().skip_while(|r| r.kind() == "made");
        let added: Vec<usize> =
            after.take_while(|r| r.kind() == "mana").filter_map(|r| r.get(2).parse().ok()).collect();
        if !added.is_empty() {
            made.retain(|k| added.contains(k));
        }
        made
    }

    /// The next thing that is paid for or makes mana. What replaces mana is "paid" with nothing before that.
    fn after_replacements(&self, mut from: usize) -> Option<&Record> {
        let next = |from: usize| {
            (from..self.until).find(|i| match self.records[*i].kind() {
                "made" => !self.new_mana(*i).is_empty(),
                kind => matches!(kind, "paying" | "paid"),
            })
        };
        loop {
            let i = next(from)?;
            let r = &self.records[i];
            let tapped = self.records[from..i].iter().any(|t| t.kind() == "tap" && t.id(1) == r.id(2));
            let paid = next(i + 1).filter(|j| self.records[*j].kind() == "paid" && self.records[*j].id(2) == r.id(2));
            match paid {
                Some(j) if r.kind() == "paying" && r.get(3) == "{0}" && !tapped => from = j + 1,
                _ => return Some(r),
            }
        }
    }

    /// Adds the use of the mana ability that this line is about.
    fn made(&mut self, g: &Game, i: usize, out: &mut Payment) {
        let new = self.new_mana(i);
        let r = &self.records[i];
        if r.get(3) == "trigger" {
            if let Some(last) = out.uses.last_mut() {
                last.made.extend(new);
            }
            return;
        }
        let Some(card) = self.ids.get(&r.id(2)).copied() else { return };
        // one ability can make mana several times
        let mut since = self.records[self.at..i].iter().rev();
        let again = since.find(|l| l.kind() == "made" || l.kind() == "paid" && l.id(2) == r.id(2));
        if again.is_some_and(|l| l.kind() == "made" && l.id(2) == r.id(2)) {
            if let Some(last) = out.uses.last_mut() {
                last.made.extend(new);
            }
            return;
        }
        // whatever was tapped since the last mana was made is part of the cost; what the line itself
        // says includes earlier uses
        let mut tapped = Vec::new();
        for r in self.records[self.at..i].iter_mut().rev().take_while(|r| r.kind() != "made") {
            if r.kind() == "tap" && !r.used {
                r.used = true;
                tapped.insert(0, r.get(1).to_owned());
            }
        }
        // so are its own counters, if nobody has to be asked about them
        let (host, cost) = (self.records[i].id(2), self.records[i].get(4).to_owned());
        let own = |sign: &str| cost.split(' ').any(|p| p.starts_with(sign) && !p.to_uppercase().contains("/ANY"));
        let (down, up) = (own("SubCounter<"), own("AddCounter<"));
        for r in self.records[self.at..i].iter_mut().rev().take_while(|r| r.kind() != "made") {
            let n = |i| r.get(i).parse::<i32>().unwrap_or(0);
            if r.kind() == "counters" && r.id(1) == host && (down && n(4) < n(3) || up && n(4) > n(3)) {
                r.used = true;
            }
        }
        let r = &self.records[i];
        let rest = r.get(7).split(';').filter(|l| !l.starts_with("Tapped")).map(str::to_owned);
        let lines: Vec<_> = std::iter::once(format!("Tapped={}", tapped.join(","))).chain(rest).collect();
        self.paid_with.push((card, lines.join(";")));
        out.uses.push(ManaUse {
            card,
            ability: which_ability(g, card, r),
            made: new,
            x: r.get(6).parse().unwrap_or(0),
        });
    }

    /// Recordings from before payments were written down: whatever made mana right after being
    /// tapped, and what the pool is in the next state.
    fn payment_from_taps(&mut self, g: &Game, p: PlayerId, source: CardId) -> Payment {
        // every attacker and blocker is paid for on its own
        let paid = self.paying.take().filter(|i| *i >= self.at).unwrap_or(self.until);
        let end = self.find("stack", |_| true).unwrap_or(self.until).min(paid);
        let mut out = Payment::default();
        let mut tapped = None;
        for i in self.at..end {
            if self.records[i].used {
                continue;
            }
            match self.records[i].kind() {
                "tap" => tapped = Some(i),
                // several players can pay for the same effect
                "mana" if player(self.records[i].get(1)) != Some(p) => tapped = None,
                // a tap that makes no mana pays for something else
                "mana" => {
                    let Some(tap) = tapped.take() else { continue };
                    let kind = self.records[i].get(2).split(',').next().and_then(|k| k.parse().ok());
                    if let (Some(card), Some(kind)) = (self.ids.get(&self.records[tap].id(1)).copied(), kind) {
                        let gone = |r: &Record| r.kind() == "move" && r.id(1) == self.records[tap].id(1);
                        let sacrificed = self.records[tap..i].iter().any(gone);
                        let abilities = &g.card(card).rules.activated;
                        let ability = abilities.iter().position(|a| {
                            a.is_mana
                                && a.cost.uses_up_source() == sacrificed
                                && makes(a, kind)
                                && a.cost.has(&Pay::Tap)
                        });
                        let ability = ability.unwrap_or(usize::MAX);
                        out.uses.push(ManaUse { card, ability, made: vec![kind], x: 0 });
                    }
                    self.records[tap].used = true;
                    self.records[i].used = true;
                }
                _ => {}
            }
        }
        // a mana ability used on its own is not paid for with itself
        out.uses.retain(|u| !self.acting_for_mana || u.card != source);
        let next = state_players(&self.records[self.until..]).find(|r| player(r.get(1)) == Some(p));
        out.left = next.map(|r| {
            let mut pool = [0; 6];
            r.get(4).split(',').zip(&mut pool).for_each(|(n, slot)| *slot = n.parse().unwrap_or(0));
            pool
        });
        out
    }

    /// The cards a part of a cost was paid with, out of those that were not used for another part.
    /// The cards among these that were revealed to pay for turning something face up, which has no line
    /// of its own about what it was paid with.
    fn shown(&self, d: &Decision) -> Option<Vec<usize>> {
        let reveals = self.records[self.at..self.until].iter().filter(|r| r.kind() == "reveal");
        let at = |r: &Record| -> Option<Vec<usize>> {
            let of = |id| d.choices.iter().position(|c| matches!(c, Choice::Card(x) if self.ids.get(&id) == Some(x)));
            list(r.get(2)).map(of).collect()
        };
        reveals.filter_map(at).find(|picked| picked.len() >= d.min && picked.len() <= d.max)
    }

    fn paid_with(&mut self, d: &Decision, what: &str) -> Option<Vec<usize>> {
        let source = d.source?;
        let java = self.java(source)?;
        // paying for a mana ability comes before paying for what needs the mana
        let has = |text: &str| text.split(';').any(|l| l.split('=').next() == Some(what));
        let while_paying = self.paid_with.iter().position(|(card, text)| *card == source && has(text));
        let line = match while_paying {
            Some(_) => None,
            None if self.acting_for_mana => Some((self.find("made", |r| r.id(2) == java)?, 7)),
            None => Some((self.find("costs", |r| r.id(1) == java)?, 2)),
        };
        let text = match (while_paying, line) {
            (Some(i), _) => &mut self.paid_with[i].1,
            (None, Some((i, field))) => &mut self.records[i].fields[field],
            _ => return None,
        };
        let mut picked = Vec::new();
        let mut lists: Vec<(String, Vec<JavaId>)> = text
            .split(';')
            .filter_map(|l| l.split_once('='))
            .map(|(key, ids)| (key.to_owned(), list(ids).collect()))
            .collect();
        let last = while_paying.is_some();
        for (_, ids) in lists.iter_mut().filter(|(key, _)| key == what) {
            ids.retain(|id| {
                let found = d.choices.iter().position(|c| matches!(c, Choice::Card(x) if self.ids.get(id) == Some(x)));
                let take = found.filter(|f| picked.len() < d.max && !picked.contains(f));
                picked.extend(take);
                take.is_none()
            });
        }
        let left = |(key, ids): &(String, Vec<JavaId>)| {
            format!("{key}={}", ids.iter().map(ToString::to_string).collect::<Vec<_>>().join(","))
        };
        // a mana ability has an entry for each time it is used
        lists.retain(|(key, _)| !last || key != what);
        *text = lists.iter().map(left).collect::<Vec<_>>().join(";");
        Some(picked)
    }

    /// What its payer controls by the next time the state is written down, of these. The AI that pays for an ability
    /// as it resolves is not asked about it, and nothing else tells which one it was.
    fn gained(&mut self, d: &Decision) -> Option<Vec<usize>> {
        let dump = self.records.get(self.until + 1..)?;
        let mut picked = Vec::new();
        for r in dump.iter().take_while(|r| !matches!(r.kind(), "state" | "pass" | "act")) {
            if r.kind() != "permanent" || player(r.get(3)) != Some(d.player) {
                continue;
            }
            let found = d.choices.iter().position(|c| matches!(c, Choice::Card(x) if self.is(r.id(1), *x)));
            picked.extend(found.filter(|f| picked.len() < d.max && !picked.contains(f)));
        }
        // a cumulative upkeep makes a part of the cost for each counter, and the AI decides them all before it pays
        if picked.len() < d.min {
            self.fail(format!("{AI_ODDITY}{PAID_TWICE}"));
            return None;
        }
        Some(picked)
    }

    /// What was tapped next, without making mana.
    fn taps(&mut self, d: &Decision) -> Option<Vec<usize>> {
        let mut picked = Vec::new();
        for r in self.records[self.at..self.until].iter_mut().filter(|r| r.kind() == "tap" && !r.used) {
            let id = self.ids.get(&r.id(1));
            let found = d.choices.iter().position(|c| matches!(c, Choice::Card(x) if Some(x) == id));
            if let Some(found) = found.filter(|f| picked.len() < d.max && !picked.contains(f)) {
                picked.push(found);
                r.used = true;
            }
        }
        Some(picked)
    }

    /// The next permanent that gained or lost counters. One line can be about several of them.
    fn counters(&mut self, up: bool, fits: impl Fn(&Self, &Record) -> bool) -> Option<usize> {
        let i = self.find("counters", |r| {
            let n = |i| r.get(i).parse::<i32>().unwrap_or(0);
            (n(4) > n(3)) == up && fits(self, r)
        })?;
        let left: i32 = self.records[i].get(3).parse::<i32>().ok()? - self.records[i].get(4).parse::<i32>().ok()?;
        if left.abs() <= 1 {
            self.records[i].used = true;
        } else {
            self.records[i].fields[3] =
                (self.records[i].get(4).parse::<i32>().ok()? + left - left.signum()).to_string();
        }
        Some(i)
    }

    /// `Card.getAllPossibleAbilities` already lists every other way to pay for a spell, and then
    /// `ComputerUtilAbility.getOriginalAndAltCostAbilities` lets each permission change those once more. So a
    /// permission that says nothing about the cost also goes with the cost that another one offers, and
    /// the limit of that one is not counted.
    fn borrowed_permission(&self, g: &Game, p: PlayerId, act: usize) -> bool {
        let r = &self.records[act];
        let java = r.id(3);
        if r.get(2) != "cast" || r.get(9) == "-" || r.get(10) != "-" {
            return false;
        }
        let Some(card) = self.ids.get(&java).copied() else { return false };
        let paying = self.records[act..self.until].iter().find(|r| r.kind() == "paying" && r.id(2) == java);
        // something else than mana can be the other cost
        let other = self.records[act..self.until].iter().find(|r| r.kind() == "costs" && r.id(1) == java);
        let free = paying.is_some_and(|r| r.get(3) == "{0}") && other.is_none_or(|r| r.get(4).is_empty());
        let offers = |c: &rf_engine::state::Card| {
            c.controller == p
                && c.rules
                    .statics
                    .iter()
                    .any(|s| matches!(&**s, rf_engine::rules::Static::MayPlay(m) if m.free || m.cost.is_some()))
        };
        let costs = g.card(card).whole.mana_cost.as_ref().is_some_and(|m| m.mana_value() > 0);
        free && costs && g.cards.iter().any(offers)
    }

    /// Whether X is less than the `XMin` of what is cast or used here, which `Cost` does not allow.
    fn x_below_minimum(&self, act: usize) -> bool {
        let least = self.records[act].get(6).split(' ').find_map(|part| part.strip_prefix("XMin"));
        let Some(least) = least.and_then(|n| n.parse::<i32>().ok()) else { return false };
        let source = self.records[act].id(3);
        let stack = (act..self.until).find(|i| self.records[*i].kind() == "stack" && self.records[*i].id(2) == source);
        stack.and_then(|i| self.records[i].get(4).parse::<i32>().ok()).is_some_and(|x| x < least)
    }

    /// Whether what this card's ability targets does not fit the X that was paid.
    fn chose_for_other_x(&self, g: &Game, card: CardId) -> bool {
        let Some(java) = self.java(card) else { return false };
        let Some(i) = self.find("stack", |r| r.get(1) == "ability" && r.id(2) == java) else { return false };
        let (Ok(x), Some(Target::Card(o))) = (self.records[i].get(4).parse(), self.target(self.records[i].get(6)))
        else {
            return false;
        };
        wrong_x(g, card, o.id, x)
    }

    /// Some abilities can be paid for in two ways, which Forge describes alike. Then what was paid
    /// tells which it was.
    fn by_payment(&self, g: &Game, d: &Decision, card: CardId, picked: usize) -> usize {
        let ability = |c: &Choice| match c {
            Choice::Activate(id, n) if *id == card => Some(&g.card(card).rules.activated[*n]),
            _ => None,
        };
        let Some(first) = ability(&d.choices[picked]) else { return picked };
        let same = |i: &usize| ability(&d.choices[*i]).is_some_and(|a| a.text == first.text && a.tag == first.tag);
        let all: Vec<_> = (0..d.choices.len()).filter(same).collect();
        let Some(java) = self.java(card) else { return picked };
        let (Some(costs), true) = (self.find("costs", |r| r.id(1) == java), all.len() > 1) else { return picked };
        let parts = self.records[costs].get(4);
        let paying = self.find("paying", |r| r.id(2) == java && r.get(3) != "{0}");
        let mana = paying.map_or("{0}", |i| self.records[i].get(3));
        let fits = |i: &&usize| {
            let Some(a) = ability(&d.choices[**i]) else { return false };
            let Ok(cost) = Cost::parse(&a.cost_text) else { return false };
            let mut own = cost.parts.iter().filter(|p| !p.args.is_empty());
            let written = |p: &CostPart| match p.kind {
                // Java only says how many and from what, not which kind
                CostKind::SubCounter => {
                    let from = p.arg(2).unwrap_or("CARDNAME");
                    format!("{}/{from}/", p.arg(0).unwrap_or_default())
                }
                _ => format!("{}/", p.args.join("/")),
            };
            own.all(|p| parts.contains(&written(p))) && cost.mana.unwrap_or_default().mana_value() == mana_value(mana)
        };
        std::iter::once(&picked).chain(&all).find(fits).copied().unwrap_or(picked)
    }

    /// `choosePostBlockValueAbility` lets a creature that will die in combat use an ability without
    /// asking `canPlay` whether it may be used now.
    /// `AiCostDecision` then pays a discard with however many cards there are.
    fn dying_blocker(&self, g: &Game, p: PlayerId, act: &Record) -> bool {
        let Some(card) = self.ids.get(&act.id(3)).copied() else { return false };
        let hand = g.player(p).hand.len() as i32;
        // too few cards, or none of the kind (Borborygmos Enraged with no land: recordings `rec-unused3`, game 95)
        let no_cards = |i: usize, a: &Activated| {
            let of = |p: &rf_engine::rules::Part| matches!(p.pay, Pay::Discard(What::Cards(_)));
            a.cost.parts.iter().any(|p| of(p) && matches!(p.amount, Amount::Fixed(n) if n > hand))
                || a.cost.parts.iter().any(of) && !g.can_activate(p, card, i, a)
        };
        let blocking = g.combat.iter().flat_map(|c| &c.attacks).flat_map(|a| &a.blockers).any(|b| b.id == card);
        act.get(2) == "use"
            && g.phase == Phase::DeclareBlockers
            && blocking
            && g.card(card).rules.activated.iter().enumerate().any(|(i, a)| {
                same_text(g, card, &a.text, act.get(4)) && (!g.usable_now(p, card, i, a) || no_cards(i, a))
            })
    }

    /// Whether something is tapped for mana after it was sacrificed for other mana.
    fn tapped_when_gone(&self, act: usize) -> bool {
        let end = (act..self.until).find(|i| self.records[*i].kind() == "stack").unwrap_or(self.until);
        let left = |r: &Record| r.kind() == "move" && r.get(2) == "Battlefield" && r.get(3) == "Graveyard";
        (act..end).filter(|i| left(&self.records[*i])).any(|i| {
            let id = self.records[i].id(1);
            let mut after = self.records[i..end].iter().skip_while(|r| !(r.kind() == "tap" && r.id(1) == id));
            after.any(|r| r.kind() == "made" && r.get(3) == "ability" && r.id(2) == id)
        })
    }

    /// Whether this doubles counters on a permanent that left the battlefield and came back, for which
    /// nothing happened in Java although it is there and has some.
    fn doubles_what_left(&self, act: usize) -> bool {
        let source = self.records[act].id(3);
        let Some(i) = (act..self.until).find(|i| self.records[*i].kind() == "stack") else { return false };
        let stacked = &self.records[i];
        let says = [stacked.get(7), stacked.get(11)].into_iter().any(|t| t.starts_with("Double the number of"));
        let Ok(target) = stacked.get(6).parse::<JavaId>() else { return false };
        let moved = |r: &Record| r.kind() == "move" && r.id(1) == target;
        if stacked.id(2) != source
            || !says
            || !self.records[..act].iter().any(|r| moved(r) && r.get(2) == "Battlefield")
        {
            return false;
        }
        // from the last time it was on the stack to the next state
        let later = &self.records[i + 1..];
        let later = &later[..later.iter().position(|r| r.kind() == "act" && r.id(3) == source).unwrap_or(later.len())];
        let Some(last) = later.iter().rposition(|r| r.kind() == "onstack" && r.id(2) == source) else { return false };
        let mut resolves = later[last..].iter().take_while(|r| r.kind() != "state");
        !resolves.any(|r| r.kind() == "counters" && r.id(1) == target || moved(r))
    }

    /// Whether what this action sacrifices or exiles had been used that way for mana before.
    fn sacrificed_twice(&self, act: usize) -> bool {
        let source = self.records[act].id(3);
        let Some(costs) = self.find("costs", |r| r.id(1) == source) else { return false };
        let of = |i: &usize, kind: &str| self.records[*i].kind() == kind && self.records[*i].id(2) == source;
        // a cost without mana pays nothing after everything else
        let paying = (act..costs).find(|i| of(i, "paying") && self.records[*i].get(3) != "{0}");
        let Some(paid) = paying.and_then(|start| (start..costs).find(|i| of(i, "paid"))) else { return false };
        let lists = self.records[costs].get(2).split(';');
        // what it tapped for mana cannot be tapped again
        let between = || self.records[act..paid].iter();
        let mut tapped = lists.clone().filter_map(|l| l.strip_prefix("Tapped=")).flat_map(list);
        let for_mana = |id: JavaId| between().any(|r| r.kind() == "made" && r.get(3) == "ability" && r.id(2) == id);
        let times = |id: JavaId| self.records[act..costs].iter().filter(|r| r.kind() == "tap" && r.id(1) == id).count();
        if tapped.any(|id| for_mana(id) && times(id) == 1) {
            return true;
        }
        let lists: Vec<_> = lists
            .flat_map(|l| l.strip_prefix("Sacrificed=").or_else(|| l.strip_prefix("Exiled=")))
            .flat_map(list)
            .collect();
        // the other parts of the cost come before the mana, and are paid with what they pay with
        let start = paying.unwrap_or(act);
        self.records[start..paid]
            .iter()
            .any(|r| r.kind() == "move" && matches!(r.get(3), "Graveyard" | "Exile") && lists.contains(&r.id(1)))
    }

    /// Whether the action on this line needs more sacrifices than there were besides those for mana.
    fn sacrificed_too_often(&self, act: usize) -> bool {
        let cost = self.records[act].get(6);
        let Some((n, what)) = cost.split_once("Sac<").and_then(|(_, rest)| rest.split_once('/')) else { return false };
        let (Ok(n), false) = (n.parse::<usize>(), what.starts_with("CARDNAME") || what.starts_with("NICKNAME")) else {
            return false;
        };
        let Some(end) = self.find("stack", |_| true) else { return false };
        let gone = |i: &usize| self.records[*i].kind() == "move" && self.records[*i].get(2) == "Battlefield";
        let moves: Vec<_> = (act + 1..end).filter(gone).collect();
        let for_mana = |i: &&usize| {
            let (before, r) = (&self.records[**i - 1], &self.records[**i]);
            before.kind() == "tap" && before.id(1) == r.id(1) && r.id(1) != self.records[act].id(3)
        };
        let for_mana = moves.iter().filter(for_mana).count();
        for_mana > 0 && moves.len() - for_mana < n
    }

    /// What Forge's AI picked when asked for the same thing, if the recording has that. It picks one
    /// at a time until it has enough or wants no more, or a whole list at once.
    fn picked(&mut self, d: &Decision) -> Option<Option<Vec<usize>>> {
        let source = d.source.and_then(|id| self.java(id));
        let mut out = Vec::new();
        let mut found = false;
        while out.len() < d.max {
            // Java also asks for a player where there is only one
            let player_too = d.choices.iter().any(|c| matches!(c, Choice::Player(_)));
            // a choice between other things is for another question
            let offered = |r: &Record| {
                let open = |t: &str| self.target(t).is_some_and(|t| d.choices.iter().any(|c| is_choice(c, t)));
                r.get(4).split(',').filter(|t| !t.is_empty()).all(open)
            };
            let same = |r: &Record| {
                // what was picked for something else that the same card does is left for that
                let nothing = r.get(4).is_empty() && d.min > 0 && r.get(3) == "one";
                player(r.get(1)) == Some(d.player)
                    && (r.get(2) == "-" || Some(r.id(2)) == source)
                    && (player_too || !r.get(4).starts_with('p'))
                    && !nothing
                    && offered(r)
            };
            // a random player can also want none of them
            let none = d.min == 0 && d.source.is_some() && out.is_empty() && self.is_random(d.player);
            let alone = (self.at..self.until).find(|i| {
                let r = &self.records[*i];
                let twin = self.records.get(i + 1).is_some_and(|p| p.kind() == "picks" && p.get(4) == r.get(4));
                !r.used
                    && r.kind() == "choose"
                    && r.get(3) == "entity"
                    && same(r)
                    && !twin
                    && (none || !r.get(4).is_empty())
                    && offered(r)
            });
            let Some(i) = self.find("picks", same).into_iter().chain(alone).min() else { break };
            self.done(i);
            let r = &self.records[i];
            found = true;
            let how = if r.kind() == "choose" { "all" } else { r.get(3) }.to_owned();
            let ids = r.get(4).to_owned();
            if how == "refused" && d.min > 0 {
                self.fail(format!("{AI_ODDITY}{REFUSED}"));
            }
            for id in ids.split(',').filter(|id| !id.is_empty()) {
                let Some(target) = self.target(id) else { return Some(None) };
                let Some(i) = d.choices.iter().position(|c| is_choice(c, target)) else { return Some(None) };
                out.push(i);
            }
            if how != "one" || ids.is_empty() {
                break;
            }
        }
        // Forge's AI can get a list together one by one, and then the list is recorded as well
        let whole = |r: &Record| {
            let picked: Option<Vec<_>> = list(r.get(4)).map(|id| self.ids.get(&id).copied()).collect();
            let same = |ids: &Vec<CardId>| {
                let chosen = |i: &usize| matches!(d.choices[*i], Choice::Card(id) if ids.contains(&id));
                ids.len() == out.len() && out.iter().all(chosen)
            };
            r.get(3) == "all" && Some(r.id(2)) == source && picked.as_ref().is_some_and(same)
        };
        if out.len() > 1
            && let Some(i) = self.find("picks", whole)
        {
            self.records[i].used = true;
        }
        // an empty list too
        if found
            && out.is_empty()
            && d.max > 1
            && let Some(next) = self.find("picks", |r| Some(r.id(2)) == source)
            && self.records[next].get(3) == "all"
            && self.records[next].get(4).is_empty()
            && self.records[next - 1].used
            && self.records[next - 1].get(3) == "one"
        {
            self.records[next].used = true;
        }
        found.then_some(Some(out))
    }

    /// One colour. Some recordings have that in a line of its own, whatever it is for.
    fn one_color(&mut self, d: &Decision) -> Option<Vec<usize>> {
        let mask: u8 = self.next("color", |r| player(r.get(1)) == Some(d.player))?.get(2).parse().ok()?;
        let name = ["white", "blue", "black", "red", "green"].get(mask.trailing_zeros() as usize)?.to_string();
        Some(vec![d.choices.iter().position(|c| *c == Choice::Text(name.clone()))?])
    }

    /// The type chosen for something that is entering, which is recorded in the same way.
    fn entering_type(&mut self, d: &Decision) -> Option<Vec<usize>> {
        let source = d.source.and_then(|id| self.java(id));
        // a token that is only just entering is not known yet
        let new = |id: JavaId| source.is_none() && !self.ids.contains_key(&id);
        let i = self.find("type", |r| Some(r.id(2)) == source || new(r.id(2)))?;
        self.records[i].used = true;
        let wanted = self.records[i].get(3).to_owned();
        Some(vec![d.choices.iter().position(|c| *c == Choice::Text(wanted.clone()))?])
    }

    /// The one card or player that was chosen. Older recordings call that `choose`.
    fn chosen_one(&mut self, d: &Decision) -> Option<Vec<usize>> {
        if let Some(answer) = self.picked(d) {
            return answer;
        }
        let source = d.source.and_then(|id| self.java(id));
        let r = self.next("choose", |r| Some(r.id(2)) == source)?;
        let wanted = if r.get(3) == "entity" { r.get(4) } else { r.get(3) }.to_owned();
        let target = self.target(&wanted)?;
        d.choices.iter().position(|c| is_choice(c, target)).map(|i| vec![i])
    }

    /// Whether nobody even tried to pay after this `cost` line said that it is not possible, right after
    /// the trigger was wanted. The AI's opinion about that can be wrong.
    fn was_refused(&self, i: usize) -> bool {
        let source = self.records[i].id(2);
        let mut later = self.records[i..self.until].iter();
        i > 0
            && self.records[i - 1].used
            && self.records[i - 1].kind() == "confirm"
            && !later.any(|r| r.kind() == "paying" && r.id(2) == source)
    }

    /// Whether this card went to the stack and right back. Java: `MagicStack.abortIllegalAddition`.
    fn was_aborted(&self, id: JavaId) -> bool {
        let start = self.records[..self.at].iter().rposition(|r| r.kind() == "state").unwrap_or(0);
        let moves = self.records[start..self.until].iter().filter(|r| r.kind() == "move" || r.kind() == "stack");
        let moves: Vec<_> = moves.collect();
        moves.windows(2).any(|w| {
            let moved = |r: &Record| r.kind() == "move" && r.id(1) == id;
            moved(w[0]) && moved(w[1]) && w[0].get(3) == "Stack" && w[1].get(2) == "Stack"
        })
    }

    /// How much mana was paid beyond what else a special action of this card costs, if it has X in its cost.
    fn special_paid(&self, source: Option<JavaId>) -> Option<i32> {
        let own = |r: &Record| Some(r.id(2)) == source;
        let act = self.records[self.at..self.until].iter().rfind(|r| r.kind() == "act" && r.used)?;
        if act.get(2) != "special" || Some(act.id(3)) != source {
            return None;
        }
        let now = &self.records[self.at..self.until];
        let cost = now.iter().find(|r| r.kind() == "paying" && own(r) && r.get(3).contains("{X}"))?.get(3).to_owned();
        let paid = now.iter().find(|r| r.kind() == "paid" && own(r) && r.get(3) == "yes")?.get(4);
        let symbols = cost.split(['{', '}']).filter(|s| !s.is_empty());
        let (x, rest): (Vec<_>, Vec<_>) = symbols.partition(|s| *s == "X");
        let rest: i32 = rest.iter().map(|s| s.parse().unwrap_or(1)).sum();
        Some((paid.split(',').filter(|m| !m.is_empty()).count() as i32 - rest) / x.len() as i32)
    }

    /// Whether a spell went on the stack with each of the modes that were chosen for it twice.
    ///
    /// That comes from `RandomPlayer.chooseModeForAbility`, which leaves spells with pawprints to
    /// `PlayerControllerAi.chooseModeForAbility`. That one expects that the AI has thought about the spell before and
    /// has set the list of modes. As nobody has, it makes the list now with `CharmAi.checkApiLogic`, which chains the
    /// modes to the spell itself, and then `CharmEffect.makeChoices` chains them again.
    fn has_modes_twice(&self, source: Option<JavaId>, modes: &[String]) -> bool {
        let stack = self.find("stack", |r| Some(r.id(2)) == source);
        let there = stack.and_then(|i| self.records[i].fields.get(11..)).unwrap_or_default();
        let there: Vec<_> = there.iter().filter(|m| !m.is_empty()).collect();
        !modes.is_empty() && there.len() == 2 * modes.len() && there.into_iter().eq(modes.iter().chain(modes))
    }

    /// Whether a cost of "any number of cards" that have something together was paid with none. `CostExile.canPay`
    /// looks for cards that have `withTotalManaSymbols_...`, as if that were about each of them, and is content with
    /// the none that it finds, as nobody has explained `1+` to it.
    fn paid_with_none(&self, g: &Game, act: usize) -> bool {
        let id = self.records[act].id(3);
        let costs = self.records[act + 1..self.until].iter().find(|r| r.kind() == "costs");
        // the same with an X of 0, if the cards have to have four types between them
        let ways = self.ids.get(&id).map(|id| &g.card(*id).rules.ways);
        let escapes = self.records[act].get(8) == "Escape"
            && ways.into_iter().flatten().any(|w| {
                let set = |p: &Part| matches!(&p.pay, Pay::Exile { what: What::Set(..), .. });
                w.alt == Alt::Escape && w.cost.parts.iter().any(set)
            });
        costs.is_some_and(|r| {
            let paid = r.fields.last().map_or("", String::as_str);
            r.id(1) == id && (paid.starts_with("1+/") && paid.ends_with('/') || escapes && r.get(2) == "-")
        })
    }

    /// The number that was announced for a spell that costs more for it, if it says so itself: creatures to tap, or how
    /// often to pay some mana.
    fn times_raised(&self, g: &Game, card: CardId) -> Option<i32> {
        let id = self.java(card)?;
        let rules = &g.card(card).printed;
        let own = |s: &std::sync::Arc<Static>| match &**s {
            Static::Price(p) => match &p.change {
                Change::More(cost, _) => Some((**cost).clone()),
                _ => None,
            },
            _ => None,
        };
        let more = rules.statics.iter().find_map(own)?;
        let line = |kind: &str, at: usize| {
            let window = self.records[self.at..self.until].iter();
            window.clone().find(|r| r.kind() == kind && r.id(at) == id)
        };
        if more.parts.iter().any(|p| matches!(p.pay, Pay::TapOthers { .. })) {
            let costs = self.records[self.at..self.until].iter().filter(|r| r.kind() == "costs" && r.id(1) == id);
            // the other list gets shorter as they are tapped here
            let of = |l: &str| Some(list(l.strip_prefix("TappedCards=")?).count());
            let tapped = |r: &Record| r.get(2).split(';').find_map(of);
            return costs.filter_map(tapped).max().and_then(|n| i32::try_from(n).ok());
        }
        let each = Some(more.mana.mana_value()).filter(|n| *n > 0)?;
        let mana: Vec<_> = line("paying", 2)?.get(3).split(['{', '}']).filter(|s| !s.is_empty()).collect();
        let mana = rf_cards::mana::ManaCost::parse(&mana.join(" ")).ok()?.mana_value();
        Some((mana - rules.mana_cost.as_ref()?.mana_value()).max(0) / each)
    }

    /// Whether what `action 12` is about is an ability of card 12 that discovers.
    fn discovers(&self, action: &str) -> bool {
        let Some(id) = action.strip_prefix("action ").and_then(|id| id.parse::<JavaId>().ok()) else { return false };
        let last = self.records[..self.until].iter().rev().find(|r| r.kind() == "stack" && r.id(2) == id);
        last.is_some_and(|r| r.get(7).to_lowercase().contains("discover"))
    }

    /// How many counters or cards were given up for a triggered ability as it resolved, if any were.
    fn given_for_trigger(&self, source: Option<JavaId>) -> Option<i32> {
        let now = &self.records[self.at..self.until];
        let cost = now.iter().position(|r| r.kind() == "cost" && Some(r.id(2)) == source)?;
        // the mana comes last
        let given: Vec<_> = now[cost + 1..].iter().take_while(|r| r.kind() != "paying").collect();
        let taken = given.iter().filter(|r| r.kind() == "counters" && Some(r.id(1)) == source);
        let mut taken = taken
            .filter_map(|r| Some(r.get(3).parse::<i32>().ok()? - r.get(4).parse::<i32>().ok()?))
            .filter(|n| *n > 0);
        let left = |r: &&&Record| r.kind() == "move" && matches!(r.get(2), "Battlefield" | "Graveyard");
        let cards = given.iter().filter(|r| left(r) || r.kind() == "tap");
        taken.next().or(Some(cards.count() as i32).filter(|n| *n > 0))
    }

    /// A triggered ability that costs tapping any number of permanents, which Java paid without tapping any and
    /// without mana (Yotia Declares War: recordings `rec-unused1`, game 298).
    fn tapped_none_for_trigger(&self, g: &Game, d: &Decision) -> bool {
        let Some(id) = d.source else { return false };
        let source = self.java(id);
        let taps = |c: &rf_engine::rules::Cost| {
            c.parts.iter().any(|p| matches!(p.pay, Pay::TapOthers { .. }) && !matches!(p.amount, Amount::Fixed(_)))
        };
        if !g.card(id).rules.triggers.iter().filter_map(|t| t.cost.as_ref()).any(taps) {
            return false;
        }
        let now = &self.records[self.at..self.until];
        let Some(cost) = now.iter().position(|r| r.kind() == "cost" && Some(r.id(2)) == source && r.get(3) == "yes")
        else {
            return false;
        };
        let mut next = now[cost + 1..].iter();
        next.next().is_some_and(|r| r.kind() == "paying" && Some(r.id(2)) == source && r.get(3) == "{0}")
    }

    /// Whether a triggered ability with a cost was paid for: wanted first, and then possible.
    fn paid_trigger(&mut self, d: &Decision) -> Option<bool> {
        let source = d.source.and_then(|id| self.java(id))?;
        let asked = format!("trigger {source}");
        let Some(wanted) = self.next("confirm", |r| player(r.get(1)) == Some(d.player) && r.get(2) == asked) else {
            // `PlayerControllerAi.playTrigger` asks nobody for one that does not use the stack. The only one with
            // a cost puts cards from exile into a graveyard
            let paid = |r: &Record| !r.used && r.kind() == "move" && (r.get(2), r.get(3)) == ("Exile", "Graveyard");
            return Some(self.records[self.at..self.until].iter().any(paid));
        };
        let wanted = wanted.get(3) == "yes";
        // the one who decides need not be the one who controls the trigger (`OptionalDecider$`)
        let mine = |r: &Record| r.id(2) == source;
        // it can want to pay, find nothing to do that with that it does not need, and leave it
        // there is no such line for one that costs nothing
        let wanted = wanted && self.next("cost", mine).is_none_or(|r| r.get(3) == "yes");
        Some(wanted && (!self.has_payments || self.find("paying", mine).is_some()))
    }

    /// What was chosen to be sacrificed. Older recordings only have what moved.
    fn sacrificed(&mut self, d: &Decision) -> Option<Vec<usize>> {
        let source = d.source.and_then(|id| self.java(id));
        let same = |r: &Record| player(r.get(1)) == Some(d.player) && Some(r.id(2)) == source;
        // a random player tries it out before it decides to cast something
        let act = (self.at..self.until).rfind(|i| self.records[*i].kind() == "act" && self.records[*i].used);
        let i = (act.unwrap_or(self.at)..self.until).find(|i| {
            let r = &self.records[*i];
            r.kind() == "sacrifice" && !r.used && same(r)
        });
        let i = i.or_else(|| self.find("sacrifice", same))?;
        self.records[i].used = true;
        let ids = self.records[i].get(3).to_owned();
        list(&ids).map(|id| d.choices.iter().position(|c| matches!(c, Choice::Card(x) if self.is(id, *x)))).collect()
    }

    /// Whether the next thing this player chose for the same card was nothing. What goes to the bottom of
    /// a library then was not picked.
    fn chose_nothing(&mut self, d: &Decision) -> bool {
        let source = d.source.and_then(|id| self.java(id));
        let same = |r: &Record| player(r.get(1)) == Some(d.player) && Some(r.id(2)) == source && r.get(3) == "entity";
        let Some(i) = self.find("choose", same).filter(|i| self.records[*i].get(4).is_empty()) else { return false };
        self.records[i].used = true;
        true
    }

    /// Whether Forge's AI answered this with nothing although it was asked for something.
    fn refused_to_choose(&self, d: &Decision) -> bool {
        let source = d.source.and_then(|id| self.java(id));
        d.question == Question::Choose(Wanted::Objects)
            && d.min > 0
            && !self.is_random(d.player)
            && self.records[self.at..self.until].iter().any(|r| {
                r.kind() == "picks"
                    && r.get(3) == "refused"
                    && player(r.get(1)) == Some(d.player)
                    && Some(r.id(2)) == source
                    && r.of.is_some_and(|(_, min, _)| min > 0)
            })
    }

    /// Whether what this line puts on the stack had to target a Flagbearer and does not.
    fn passed_flagbearer(&self, g: &Game, i: usize) -> bool {
        let r = &self.records[i];
        let targets: Vec<_> = r.get(6).split([',', ';']).filter_map(|t| self.target(t.split('*').next()?)).collect();
        r.kind() == "stack" && player(r.get(3)).is_some_and(|p| self.passed_flagbearer_with(g, r.get(1), p, &targets))
    }

    /// Whether these targets leave out every Flagbearer of the opponents.
    fn passed_flagbearer_with(&self, g: &Game, kind: &str, by: PlayerId, targets: &[Target]) -> bool {
        let bears = |id: CardId| g.card(id).rules.types.has_subtype("Flagbearer") && g.card(id).controller != by;
        kind != "trigger"
            && !targets.is_empty()
            && g.battlefield.iter().any(|id| bears(*id))
            && !targets.iter().any(|t| matches!(t, Target::Card(o) if bears(o.id)))
    }

    /// Whether these differences are about a card for which Forge's AI chose nothing before this state, although it
    /// had to choose the only thing there was: `CloneAi.chooseSingleCard` with `AiChoiceLogic$ BestOppCtrl`. Nobody is
    /// asked about that here.
    fn refused_the_only_one(&self, g: &Game, until: usize, differences: &[String]) -> bool {
        self.records[self.at..until].iter().any(|r| {
            let only = r.of == Some((1, 1, 1));
            let by_ai = player(r.get(1)).is_some_and(|p| !self.is_random(p));
            let about = self.ids.get(&r.id(2)).map(|id| g.name(*id));
            r.kind() == "picks"
                && r.get(3) == "refused"
                && only
                && by_ai
                && about.is_some_and(|name| differences.iter().any(|d| d.contains(name)))
        })
    }

    /// What an Aura or Equipment was attached to. `AttachEffect.resolve` does not allow nothing, but
    /// `AttachAi.chooseSingleCard` answers that if it no longer likes the only target.
    fn picked_host(&mut self, d: &Decision) -> Option<Vec<usize>> {
        let source = d.source.and_then(|id| self.java(id));
        let refused = |r: &Record| {
            r.get(3) == "refused" && player(r.get(1)) == Some(d.player) && source.is_some_and(|id| r.id(2) == id)
        };
        if d.min > 0 && self.find("picks", refused).is_some() {
            self.fail(format!("{AI_ODDITY}{REFUSED}"));
            return None;
        }
        let fits = |f: &Self, r: &Record| {
            let target = f.target(r.get(4))?;
            d.choices.iter().position(|c| is_choice(c, target))
        };
        let i = (self.at..self.until).find(|i| {
            let r = &self.records[*i];
            !r.used && r.kind() == "picks" && player(r.get(1)) == Some(d.player) && fits(self, r).is_some()
        })?;
        self.done(i);
        fits(self, &self.records[i]).map(|i| vec![i])
    }

    /// A line has been answered to. The same choice can be in two lines next to each other: "choose"
    /// says what any effect chose, "picks" which cards or players were picked out and how.
    fn done(&mut self, i: usize) {
        self.records[i].used = true;
        let other = match self.records[i].kind() {
            "choose" => i + 1,
            "picks" if i > 0 => i - 1,
            _ => return,
        };
        let twins = |a: &Record, b: &Record| {
            a.kind() == "choose"
                && b.kind() == "picks"
                && a.get(3) == "entity"
                && a.get(1) == b.get(1)
                && a.get(4) == b.get(4)
        };
        if other < self.records.len() && twins(&self.records[i.min(other)], &self.records[i.max(other)]) {
            self.records[other].used = true;
        }
    }

    /// The order this player put exactly these cards in.
    fn ordered(&mut self, d: &Decision) -> Option<Vec<usize>> {
        let order = |f: &Self, r: &Record| -> Option<Vec<usize>> {
            let at = |id| d.choices.iter().position(|c| matches!(c, Choice::Card(x) if f.is(id, *x)));
            let order: Vec<_> = list(r.get(3)).map(at).collect::<Option<_>>()?;
            (order.len() == d.choices.len()).then_some(order)
        };
        let i = (self.at..self.until).find(|i| {
            let r = &self.records[*i];
            !r.used && r.kind() == "order" && player(r.get(1)) == Some(d.player) && order(self, r).is_some()
        })?;
        self.records[i].used = true;
        order(self, &self.records[i])
    }

    /// The order in which all of these cards moved, the last time if they did so more than once.
    fn order_moved(&self, cards: &[CardId]) -> Option<Vec<CardId>> {
        let mut order: Vec<CardId> = Vec::new();
        for r in self.records[self.at..self.until].iter().rev().filter(|r| r.kind() == "move") {
            let id = self.ids.get(&r.id(1)).copied();
            order.extend(id.filter(|id| cards.contains(id) && !order.contains(id)));
        }
        order.reverse();
        (order.len() == cards.len()).then_some(order)
    }

    /// `AiBlockController.makeRequiredBlocks` puts a creature that has to block in front of the first
    /// attacker it can, even alone in front of one that takes two. `removeIllegalBlocks` undoes that
    /// and leaves it out, although there was another attacker it had to block then.
    fn check_lost_block(&mut self, g: &Game, blocker: CardId) {
        let attacks = || g.combat.iter().flat_map(|c| &c.attacks);
        let open = |menace| {
            let mut attackers = attacks().map(|a| a.attacker.id).filter(|id| g.has(*id, Kw::Menace) == menace);
            attackers.any(|id| g.can_block(blocker, id))
        };
        let blocks = attacks().flat_map(|a| &a.blockers).any(|b| b.id == blocker);
        if !blocks && open(true) && open(false) {
            self.fail(format!("{AI_ODDITY}it left out a creature that had to block"));
        }
    }

    /// Java's AI chooses what to enlist before it pays what attacking costs, and can tap the same
    /// creature for mana then: `CostEnlist.doPayment` does not mind that it is tapped already.
    fn check_enlisted_land(&mut self, cost: usize) {
        let enlisted: Vec<_> = list(self.records[cost].get(4)).collect();
        // enlisting it taps it too, but that makes no mana
        let before = &self.records[self.at..cost];
        let for_mana = |id: &JavaId| {
            before.iter().any(|r| r.kind() == "made" && r.get(3) == "ability" && r.id(2) == *id)
                || before
                    .windows(2)
                    .any(|r| r[0].kind() == "tap" && r[0].id(1) == *id && matches!(r[1].kind(), "mana" | "color"))
        };
        if enlisted.iter().any(for_mana) {
            self.fail(format!("{AI_ODDITY}it enlisted a creature already tapped for mana"));
        }
    }

    /// `ExploreAi.canPlay` takes `ComputerUtilCard.getBestCreatureAI` of all permanents it controls, which is the
    /// only one there is, whether or not that is a creature.
    fn explores_sole_permanent(&self, g: &Game, p: PlayerId, card: CardId) -> bool {
        let own: Vec<_> = g.battlefield.iter().copied().filter(|id| g.card(*id).controller == p).collect();
        let next = self.find("stack", |r| Some(r.id(2)) == self.java(card) && r.get(1) == "spell");
        let target = next.and_then(|i| self.target(self.records[i].get(6)));
        let explores = g.card(card).rules.spell.as_ref().is_some_and(|e| format!("{:?}", e.op).contains("Explore"));
        let Some(t @ Target::Card(o)) = target else { return false };
        explores && own == [o.id] && !g.could_target(p, card, t)
    }

    /// Whether the spell that goes on the stack next has none of the modes that it needs.
    fn without_mode(&self, g: &Game, card: Option<CardId>) -> bool {
        let Some(card) = card else { return false };
        let next = self.find("stack", |r| Some(r.id(2)) == self.java(card) && r.get(1) == "spell");
        next.is_some_and(|i| self.modeless(g, card, &self.records[i].fields))
    }

    /// Whether a triggered ability went on the stack without a mode although the same one had a mode before.
    /// `CharmAi.checkApiLogic` takes the mode away as it looks for new targets for a copy, and only puts one
    /// back for spells. Seen in seed 6103600, game 147.
    ///
    /// So that nothing else hides behind it, it has to be a copy here too: something is resolving, which is
    /// never so when triggered abilities go on the stack by themselves, and the original is still on the stack
    /// with a mode. In the recording, the last one of the same ability has to have had a mode.
    fn forgot_mode(&self, g: &Game, i: usize) -> bool {
        let modes = |r: &Record| r.fields.get(11..).is_some_and(|m| m.iter().any(|m| !m.is_empty()));
        let this = &self.records[i];
        let same = |r: &&Record| {
            r.kind() == "stack" && r.get(1) == "trigger" && r.id(2) == this.id(2) && r.get(7) == this.get(7)
        };
        let original = |s: &StackItem| {
            let modal = s.steps.iter().position(|s| matches!(s.effect.op, Op::Charm { .. }));
            let source = self.java(s.ctx.source.obj.id);
            s.trigger.is_some() && source == Some(this.id(2)) && modal.is_some_and(|at| s.steps.len() > at + 1)
        };
        g.resolving_item.is_some()
            && g.stack.iter().any(original)
            && this.get(1) == "trigger"
            && this.fields.get(11..).is_some_and(|m| !m.is_empty())
            && !modes(this)
            && self.records[..i].iter().rev().find(same).is_some_and(modes)
    }

    /// `CharmEffect.makeChoices` goes on if `PlayerControllerAi.chooseModeForAbility` returns nothing.
    fn modeless(&self, g: &Game, card: CardId, stack: &[String]) -> bool {
        let spell = &g.card(card).rules.spell;
        let modal = spell.as_ref().is_some_and(|e| matches!(&e.op, Op::Charm { min: Amount::Fixed(n), .. } if *n > 0));
        let source = self.java(card);
        let said = self.records[self.at..self.until].iter().any(|r| r.kind() == "modes" && Some(r.id(1)) == source);
        let modes = stack.get(11..).unwrap_or_default();
        modal && !said && !modes.is_empty() && modes.iter().all(String::is_empty)
    }

    /// Whether something stays tapped only in Java, because Forge's AI tapped it for a mana ability while it paid for
    /// a spell, and then did not pay the rest of what that ability costs: Apprentice Wizard, whose {U} the AI did not
    /// have, for a copy that Discord, Lord of Disharmony lets it cast with mana of any type (seed 99300, game 29).
    fn tapped_for_nothing(&self, g: &Game, until: usize, differences: &[String]) -> bool {
        let records = &self.records[self.at..until];
        let unpaid = |id: JavaId| {
            let tapped = records.iter().position(|r| r.kind() == "tap" && r.id(1) == id);
            tapped.is_some_and(|i| records[i..].iter().any(|r| r.kind() == "paid" && r.id(2) == id && r.get(3) == "no"))
        };
        let taps: Vec<_> =
            records.iter().filter(|r| r.kind() == "tap").map(|r| r.id(1)).filter(|id| unpaid(*id)).collect();
        let names: Vec<_> = taps.iter().filter_map(|id| self.ids.get(id)).map(|id| g.name(*id)).collect();
        let lines: Vec<_> = differences.iter().flat_map(|d| d.lines()).filter(|d| !d.starts_with("  ")).collect();
        !lines.is_empty()
            && lines.iter().all(|d| {
                d.strip_suffix(" tapped: Java tapped, here untapped").is_some_and(|name| names.contains(&name))
            })
    }

    /// Whether mana was made there for a cost that was not paid in the end.
    fn gave_up(&self, start: usize, end: usize) -> bool {
        let mut records = self.records[start..end].iter().skip_while(|r| r.kind() != "made");
        records.any(|r| r.kind() == "paid" && r.get(3) == "no")
    }

    /// Forge's AI sometimes tries something that then fails, and gets priority again.
    fn skip_failed_actions(&mut self, g: &Game, p: PlayerId) -> bool {
        self.acting = Some(p);
        let mut failed = false;
        while self.problem.is_none() {
            let Some(i) = self.find("act", |r| r.get(2) != "land") else { return failed };
            let of = self.records[i].id(3);
            let no = |r: &Record| r.kind() == "paid" && r.id(2) == of && r.get(3) == "no";
            if self.records[i].get(2) == "special" && !self.records[i..self.until].iter().any(no) {
                return failed;
            }
            let between = || self.records[i + 1..self.until].iter();
            let has = |kind: &str| between().any(|r| r.kind() == kind);
            if first_of(&self.records[self.at..self.until]) == Some(i - self.at)
                && has("mana")
                && !has("made")
                && !has("paying")
                && !has("stack")
                && self.records[i].get(5) != "mana"
                && self.records.iter().any(|r| r.kind() == "made")
            {
                // `abandonCast` refunds the mana that the last successful use of the same ability was
                // paid with, because the ability still has it
                self.fail(format!("{AI_ODDITY}it gave up and got back mana it had spent before"));
                return failed;
            }
            let acted = (i + 1..self.until)
                .any(|i| matches!(self.records[i].kind(), "stack" | "move" | "tap" | "pass" | "confirm"));
            let first = (self.at..self.until).find(|i| matches!(self.records[*i].kind(), "act" | "pass"));
            let paid =
                (i + 1..self.until).any(|i| matches!(self.records[i].kind(), "tap" | "move" | "made" | "counters"));
            let refunded = (i + 1..self.until).any(|i| self.records[i].kind() == "mana");
            // the recorder stopped the game in the middle of it, which says nothing about the AI
            let breaks_off = self.until == self.records.len()
                && self.records.last().is_some_and(|r| r.kind() == "end" && r.get(1) != "done");
            if paid
                && !breaks_off
                && first == Some(i)
                // what triggers because something was tapped for mana says nothing about the ability
                && !self.records[i + 1..self.until].iter().any(|r| r.kind() == "stack" && r.get(1) != "trigger")
                && self.records[i].get(5) != "mana"
            {
                self.fail(format!("{AI_ODDITY}it paid part of a cost and then gave up"));
                return failed;
            }
            if acted || first != Some(i) || self.until == self.records.len() {
                return failed;
            }
            failed = true;
            self.at = self.until;
            self.compare(g, p);
            if refunded && self.problem.as_ref().is_some_and(|p| p.lines().all(is_refund)) {
                self.problem = None;
                self.fail(format!("{AI_ODDITY}it paid part of a cost and then gave up"));
            }
        }
        failed
    }

    /// The order in which these cards moved, if all of them did.
    fn moved_order(&self, d: &Decision) -> Option<Vec<usize>> {
        let mut order = Vec::new();
        for r in self.records[self.at..self.until].iter().filter(|r| r.kind() == "move" && r.get(3) == "Library") {
            let found = d.choices.iter().position(|c| matches!(c, Choice::Card(id) if self.is(r.id(1), *id)));
            order.extend(found.filter(|i| !order.contains(i)));
        }
        (order.len() == d.choices.len()).then_some(order)
    }

    /// Cards that were in no deck, in the order both sides made them.
    fn match_made(&mut self, g: &Game) {
        let taken: BTreeSet<_> = self.ids.values().copied().collect();
        let all = (0..g.cards.len()).map(|i| CardId(i as u32));
        let mut new: Vec<_> = all.filter(|id| !g.card(*id).token && !taken.contains(id)).collect();
        for r in &self.records[self.at..self.until] {
            if new.is_empty() {
                return;
            }
            if r.kind() == "move" && r.get(2) == "-" && r.get(3) == "None" && !self.ids.contains_key(&r.id(1)) {
                // Java can call a card by the name of a special printing here, and only here
                let shown = || {
                    let mut later = self.records[self.at..].iter();
                    later.find(|l| l.kind() == "permanent" && l.id(1) == r.id(1)).map(|l| l.get(2))
                };
                // by its front if it is face down already
                let called = |name: &str| {
                    let named = |id: &CardId| g.card(*id).whole.name == name || g.card(*id).printed.name == name;
                    new.iter().position(named)
                };
                let Some(i) = called(r.get(4)).or_else(|| called(shown()?)) else { return };
                self.ids.insert(r.id(1), new.remove(i));
            }
            if r.kind() == "move" && r.get(2) == "-" && r.get(3) == "Command" && !self.ids.contains_key(&r.id(1)) {
                let dungeon = |id: &CardId| g.card(*id).rules.is(CoreType::Dungeon) && g.name(*id) == r.get(4);
                if let Some(i) = new.iter().position(dungeon) {
                    self.ids.insert(r.id(1), new.remove(i));
                }
            }
        }
    }

    /// Tokens made since the last state, in the order both sides made them.
    fn match_new_tokens(&mut self, g: &Game) {
        self.match_made(g);
        self.match_effects(g, self.at, self.until);
        let taken: BTreeSet<_> = self.ids.values().copied().collect();
        let there = |id: &CardId| g.card(*id).token && !taken.contains(id);
        // those that are gone again count as well
        let gone = |id: &CardId| {
            let card = g.card(*id);
            card.zone == Zone::Nowhere && card.last.as_ref().is_some_and(|s| s.zone == Zone::Battlefield)
        };
        let all = || (0..g.cards.len()).map(|i| CardId(i as u32)).filter(there);
        let mut new: Vec<_> = g.battlefield.iter().copied().filter(there).collect();
        let with_gone = all().any(|id| gone(&id));
        if with_gone {
            new = all().filter(|id| gone(id) || g.card(*id).zone == Zone::Battlefield).collect();
        }
        let mut new = new.into_iter();
        for i in self.at..self.until {
            let r = &self.records[i];
            if r.kind() == "move" && r.get(2) == "-" && r.get(3) == "Battlefield" && !self.ids.contains_key(&r.id(1)) {
                // the older of two Roles is gone before anybody can look
                let left = |l: &Record| l.kind() == "move" && l.id(1) == r.id(1) && l.get(2) == "Battlefield";
                let role = |id: &CardId| g.name(*id) == r.get(4) && g.card(*id).rules.types.has_subtype("Role");
                if !with_gone && self.records[i..self.until].iter().any(left) && g.battlefield.iter().any(role) {
                    continue;
                }
                let (java, Some(id)) = (r.id(1), new.next()) else { break };
                self.ids.insert(java, id);
            }
        }
        // effects that resolved spells leave behind, some of which may be over already
        let mut new: Vec<_> = (0..g.cards.len()).map(|i| CardId(i as u32)).collect();
        new.retain(|id| g.card(*id).effect_of.is_some() && !taken.contains(id));
        for i in self.at..self.until {
            let r = &self.records[i];
            if r.kind() == "move" && r.get(3) == "Command" && !self.ids.contains_key(&r.id(1)) {
                let Some(at) = new.iter().position(|id| g.name(*id) == r.get(4)) else { continue };
                let java = r.id(1);
                self.ids.insert(java, new.remove(at));
            }
        }
    }

    /// A token that is asked about before it is on the battlefield, which is the next new one of that name.
    fn match_entering_token(&mut self, g: &Game, d: &Decision) {
        let entering = |id: &CardId| g.card(*id).token && g.card(*id).zone == Zone::Nowhere;
        let Some(id) = d.source.filter(entering).filter(|id| self.java(*id).is_none()) else { return };
        let enters = |r: &&Record| {
            let new = r.kind() == "move" && r.get(2) == "-" && r.get(3) == "Battlefield";
            new && r.get(4) == g.name(id) && !self.ids.contains_key(&r.id(1))
        };
        // newer recordings say which token it is just before the first choice about it
        let told = |r: &&Record| r.kind() == "token" && r.get(2) == g.name(id) && !self.ids.contains_key(&r.id(1));
        let here = &self.records[self.at..self.until];
        if let Some(java) = here.iter().find(told).or_else(|| here.iter().find(enters)).map(|r| r.id(1)) {
            self.ids.insert(java, id);
        }
    }

    /// The order these cards have in the next state, in a library or graveyard.
    fn arranged(&self, cards: &[CardId]) -> Option<Vec<CardId>> {
        let wanted: BTreeSet<_> = cards.iter().copied().collect();
        state_players(&self.records[self.until..]).find_map(|r| {
            [5, 7].iter().find_map(|i| {
                let order: Vec<_> = list(r.get(*i))
                    .filter_map(|id| self.ids.get(&id).copied())
                    .filter(|id| wanted.contains(id))
                    .collect();
                (order.len() == cards.len()).then_some(order)
            })
        })
    }

    /// Cards chosen to be moved are the ones that moved next.
    fn moved(&mut self, g: &Game, d: &Decision) -> Option<Vec<usize>> {
        let mut picked = Vec::new();
        for i in self.at..self.until {
            let r = &self.records[i];
            // the same card can have moved right before that, and what was not picked can move as well
            let other = match &d.question {
                Question::KeepLegend => r.get(3) != "Graveyard",
                Question::Find(what) if what == "looked-at cards to put into Battlefield" => r.get(3) != "Battlefield",
                _ => false,
            };
            // all but one of them go
            let enough = picked.len() == d.max && d.question != Question::KeepLegend;
            if r.used || other || r.kind() != "move" || enough {
                continue;
            }
            let found = d.choices.iter().position(|c| match c {
                Choice::Card(id) => self.is(r.id(1), *id) && r.get(2) == format!("{:?}", g.card(*id).zone),
                _ => false,
            });
            if let Some(found) = found.filter(|f| !picked.contains(f)) {
                picked.push(found);
                self.records[i].used = true;
            }
        }
        if d.question == Question::Sacrifice && picked.len() < d.min {
            let gone = |i: usize| self.records[i].kind() == "move" && self.records[i].get(3) == "Graveyard";
            if (self.at + 1..self.until).any(|i| gone(i) && self.records[i - 1].kind() == "tap") {
                self.fail(format!("{AI_ODDITY}it paid a sacrifice with something already sacrificed for mana"));
            }
        }
        if d.question == Question::KeepLegend {
            return (0..d.choices.len()).find(|i| !picked.contains(i)).map(|i| vec![i]);
        }
        Some(picked)
    }
}

/// Some effects that are made for a card have its id in their name in Java, and others do not.
fn effect_name(name: &str) -> String {
    // a card that is face down has no name
    let name = name.strip_prefix("Face-down card (").and_then(|n| n.split_once(')')).map_or(name, |(_, rest)| rest);
    // the number is that of an ability
    if name.starts_with("Static Effect #") {
        return "Static Effect".to_owned();
    }
    if name.starts_with("Airbend ") {
        return "Airbend".to_owned();
    }
    if !["'s Effect", "'s Boon", "'s Regeneration", "'s Heist Effect"].iter().any(|kind| name.ends_with(kind)) {
        return name.to_owned();
    }
    // an effect made by an effect has the names of both
    let mut parts = name.split(" (");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        match part.split_once(')') {
            Some((id, rest)) if id.parse::<u32>().is_ok() => out.push_str(rest),
            _ => out = format!("{out} ({part}"),
        }
    }
    out
}

fn is_choice(c: &Choice, t: Target) -> bool {
    match (c, t) {
        (Choice::Card(id), Target::Card(o)) => *id == o.id,
        (Choice::Player(p), Target::Player(q)) => *p == q,
        (Choice::Ability { below, .. }, Target::Ability(a)) => *below as u64 == a.item,
        _ => false,
    }
}

/// The first thing a player did.
fn first_of(records: &[Record]) -> Option<usize> {
    records.iter().position(|r| matches!(r.kind(), "act" | "pass") && !r.used)
}

/// Whether an ability can make this kind of mana.
fn makes(a: &Activated, kind: usize) -> bool {
    a.effect.chain().any(|e| match &e.op {
        Op::Mana(m) => match &m.kinds {
            Kinds::One(set) | Kinds::Each(set) | Kinds::Different(set) => set & (1 << kind) != 0,
            Kinds::Fixed(list) => list.iter().any(|k| usize::from(*k) == kind),
            Kinds::Like(_) | Kinds::LikeEach(_) => true,
            Kinds::Identity => false,
            // whether it can be this one depends on the game
            Kinds::Chosen { .. } | Kinds::ColorsOf(_) | Kinds::Again | Kinds::Noted => true,
            Kinds::Marked | Kinds::Symbols { .. } => true,
        },
        _ => false,
    })
}

/// Whether an ability of this card lets its controller choose a mode.
fn is_modal(g: &Game, card: CardId) -> bool {
    g.card(card).rules.activated.iter().any(|a| matches!(a.effect.op, Op::Charm { .. }))
}

/// The ability of this card that can be used for mana without getting any, such as that of Arcane
/// Signet without a commander, or of a land for which no colour was chosen.
fn makes_nothing(g: &Game, card: CardId) -> usize {
    let chosen = g.card(card).chosen.colors.is_some();
    let nothing = |a: &Activated| {
        a.is_mana
            && a.effect.chain().any(|e| match &e.op {
                Op::Mana(m) => {
                    matches!(m.kinds, Kinds::Identity | Kinds::Each(0) | Kinds::Noted)
                        || !chosen && matches!(m.kinds, Kinds::Chosen { or: 0, .. })
                }
                _ => false,
            })
    };
    let abilities = &g.card(card).rules.activated;
    abilities.iter().position(|a| nothing(a)).or_else(|| abilities.iter().position(|a| a.is_mana)).unwrap_or(usize::MAX)
}

/// The mana ability of this card that a `made` line is about.
fn which_ability(g: &Game, card: CardId, r: &Record) -> usize {
    let wanted = kinds(r.get(5));
    let fit = |a: &Activated| {
        let cost = if a.cost_text.is_empty() { "T" } else { &a.cost_text };
        let makes_all = wanted.iter().all(|k| makes(a, *k));
        let (costs, says) = (cost == r.get(4), same_text(g, card, &a.text, r.get(8)));
        // something else can have changed what it makes
        (a.is_mana, costs && says, makes_all, costs, says)
    };
    let abilities = g.card(card).rules.activated.iter().enumerate();
    abilities.max_by_key(|(i, a)| (fit(a), std::cmp::Reverse(*i))).map_or(usize::MAX, |(i, _)| i)
}

/// The mana value of a cost such as `{2}{W}`.
fn mana_value(text: &str) -> i32 {
    let spaced = text.replace(['{', '}'], " ");
    rf_cards::mana::ManaCost::parse(&spaced).map_or(0, |m| m.mana_value())
}

/// Kinds of mana as the recording lists them.
fn kinds(text: &str) -> Vec<usize> {
    text.split(',').filter_map(|k| k.parse().ok()).collect()
}

/// `12=...,13=...`
fn helpers(text: &str) -> impl Iterator<Item = (JavaId, Option<ManaSymbol>)> {
    text.split(',').filter_map(|h| {
        let (id, shard) = h.split_once('=')?;
        let symbol = ManaSymbol::parse(shard.trim_matches(['{', '}'])).filter(|s| s.kinds() != 0);
        Some((id.parse().ok()?, symbol))
    })
}

/// Whether an ability of this card targets something "with power X" or "with mana value X", and
/// this is not.
fn wrong_x(g: &Game, card: CardId, target: CardId, x: i32) -> bool {
    let target = g.card(target);
    let wrong = |p: &Prop| match p {
        Prop::Power(Cmp::Eq, Amount::Count(_)) => target.now.power != x,
        Prop::ManaValue(Cmp::Eq, Amount::Count(c)) if **c == Count::XPaid => {
            target.rules.mana_cost.as_ref().map_or(0, |m| m.mana_value()) != x
        }
        _ => false,
    };
    let targets = g.card(card).rules.activated.iter().filter_map(|a| a.effect.target.as_ref());
    targets.flat_map(|t| &t.filter.0).flat_map(|a| &a.props).any(|(_, p)| wrong(p))
}

/// What Java calls the state that a card is in with this face.
fn java_state(c: &rf_engine::state::Card, face: Face) -> String {
    let version = |color: u8| format!("Specialize{}", ["W", "U", "B", "R", "G"][usize::from(color)]);
    match &c.specialized {
        // it has been face down, and is its front again or stays like that
        Some((_, front)) if Arc::ptr_eq(front, &c.whole) => format!("{:?}", java_face(face)),
        Some(_) if c.whole.name.is_empty() => "FaceDown".to_owned(),
        Some((color, _)) => version(*color),
        // one that was made as that right away
        None => match face {
            Face::Specialized(color) => version(color),
            face => format!("{:?}", java_face(face)),
        },
    }
}

/// A bestowed card or a prototype is only changed in Java, not in another state.
fn java_face(face: Face) -> Face {
    match face {
        Face::Bestowed | Face::Prototype => Face::Original,
        Face::Cloaked => Face::FaceDown,
        face => face,
    }
}

/// Java's refund untaps the lands that had made the mana, or puts it back into the pool.
fn is_refund(difference: &str) -> bool {
    difference.ends_with(" tapped: Java untapped, here tapped") || difference.contains(" mana: Java ")
}

/// Whether the shares in the targets of an `onstack` line are less than what is divided here.
fn divides_less(targets: &str, s: &StackItem) -> bool {
    let share = |t: &str| t.split_once('*').and_then(|(_, n)| n.parse::<i32>().ok());
    let java: i32 = targets.split([',', ';']).filter_map(share).sum();
    java > 0 && java < s.steps.iter().flat_map(|s| &s.shares).sum()
}

/// Whether an `act` line plays the card this way. Older recordings only have cards that can be played
/// in one way.
fn way_fits(g: &Game, r: &Record, ids: &HashMap<JavaId, CardId>, extra: Option<&str>, card: CardId, way: Way) -> bool {
    if r.fields.len() <= 7 {
        let alt = g.way_alt(card, way).map(|a| format!("{a:?}"));
        return Way { alt: None, ..way } == Way::default() && alt.as_deref() == extra;
    }
    // a commander that waits can be cast because of an effect that is only an object there
    let usual = |java: JavaId| ids.get(&java).is_some_and(|id| g.name(*id) == "Commander Effect");
    let host = if r.get(9).parse().is_ok_and(usual) { "-" } else { r.get(9) };
    // with a permission, only the text says that it is the second spell of the card
    let cleaves = g.way_alt(card, way) == Some(Alt::Cleave);
    if r.get(2) == "cast" && cleaves != r.get(4).starts_with("(You may cast this spell for its cleave cost") {
        return false;
    }
    // with several permissions, Java says which card gives it
    let permitted = match (way.permit, host.parse::<JavaId>()) {
        (Some(Permit::Static(id, _)), Ok(java)) => ids.get(&java) == Some(&id),
        (_, Ok(java)) => !ids.contains_key(&java),
        _ => true,
    };
    // one card can have several, with or without another cost
    let permitted = permitted
        && r.fields.get(10).is_none_or(|price| {
            (price == "other") == g.may_play(way.permit).is_some_and(|m| m.free || m.cost.is_some())
        });
    if g.may_play(way.permit).is_some_and(|m| m.instead_of_mana) {
        // together with a permission or something optional the line does not tell, but the mana does
        let told = r.get(8) == "OtherCost" || r.get(8) == "-" && r.get(10) == "-";
        return r.get(7) == format!("{:?}", way.face) && told;
    }
    let alt = match g.way_alt(card, way) {
        // Java knows this from the face alone
        None | Some(Alt::Fuse) => "-".to_owned(),
        // only a spell that is not the usual one
        Some(Alt::Cleave) => if way.permit.is_none() { "OtherCost" } else { "-" }.to_owned(),
        Some(alt) => format!("{alt:?}"),
    };
    let face = match g.face_cast(card, way) {
        // Java names the face that has the ability
        face if face.is_down() => Face::Original,
        face => java_face(face),
    };
    // a spell that always costs one of several things in addition is not a basic one in Java
    let one_of = || !g.as_face(card, g.face_cast(card, way)).rules.one_of.is_empty();
    // a person only decides while casting it whether to offer something
    let told = if r.get(8) == "-" && extra == Some("Offering") { "Offering" } else { r.get(8) };
    let alt_fits = told == alt || alt == "-" && told == "OtherCost" && one_of();
    let face = if face == Face::Original { java_state(g.card(card), face) } else { format!("{face:?}") };
    r.get(7) == face && alt_fits && (host != "-") == way.permit.is_some() && permitted
}

/// Only who and what, not which stay in a zone.
fn plain(g: &Game, t: Target) -> Target {
    let anywhere = |o: Obj| Obj { id: o.id, stay: 0 };
    match t {
        Target::Card(o) => Target::Card(anywhere(o)),
        Target::Ability(a) => {
            let item = g.place_on_stack(a).map_or(GONE, |n| n as u64);
            Target::Ability(OnStack { item, you: PlayerId(0), source: anywhere(a.source) })
        }
        t => t,
    }
}

/// Whether both mean the same of a token that is exiled or sacrificed at the end of something: `ExileCombat at
/// EndCombat` here, and `Exile Name (12) at the end of combat.` in Java.
fn same_end(here: &str, java: &str) -> bool {
    let verb = java.split(' ').next().unwrap_or_default();
    java.contains(" at the ") && here.contains(" at ") && !verb.is_empty() && here.starts_with(verb)
}

/// Forge writes `CARDNAME` where the engine has the name, except in what other cards give. It also
/// explains keywords, as in `Evolve (Whenever ...`, and writes `Echo {G}{G} (...` for `Echo:G G`.
fn same_text(g: &Game, card: CardId, here: &str, java: &str) -> bool {
    let keyword = here.split_once(':').and_then(|(name, _)| java.strip_prefix(name));
    if keyword.is_some_and(|rest| rest.starts_with([' ', '—']) && rest.contains('(')) {
        return true;
    }
    let explained = !here.is_empty() && java.strip_prefix(here).is_some_and(|rest| rest.starts_with(" ("));
    // `NICKNAME` is what Forge calls a legend by, the part of its name before the comma
    let name = g.name(card);
    let nick = name.split(',').next().unwrap_or(name);
    let plain = |text: &str| text.replace("CARDNAME", name).replace("NICKNAME", nick);
    here == java || explained || plain(here) == plain(java)
}

/// Whether a permanent cannot be a target of this, whatever else is asked of targets.
fn is_protected(g: &Game, target: Target, from: CardId) -> bool {
    let Target::Card(o) = target else { return false };
    g.card(o.id).zone == Zone::Battlefield && (g.card(o.id).now.kws.has(Kw::Shroud) || g.is_guarded_from(o.id, from))
}

/// Whether this cannot be a target only because of the X that was paid. `AiController.canPlaySa`
/// chooses targets while the spell is still in the hand, where `Card.getCMC` leaves X out. A person
/// chooses them in `PlaySpellAbility.playAbility` after X, and with the spell on the stack.
fn guarded_by_x(g: &Game, target: Target, from: CardId) -> bool {
    let Target::Card(o) = target else { return false };
    if g.card(from).zone != Zone::Stack || g.card(from).x_paid == 0 || !g.is_guarded_from(o.id, from) {
        return false;
    }
    let mut before = g.clone();
    before.card_mut(from).x_paid = 0;
    !before.is_guarded_from(o.id, from)
}

/// One player's end of a shared [`Follower`].
struct Seat(Rc<RefCell<Follower>>);

impl Agent for Seat {
    /// Nothing looks at the blocks of Forge's AI: `InputBlock.onOk` asks `CombatUtil.validateBlocks` only for a
    /// person. `AiBlockController.makeRequiredBlocks` puts a creature that has to block alone in front of something
    /// that takes two, `removeIllegalBlocks` takes it away again, and another one is never sent along.
    fn refused(&mut self, g: &Game, why: &Refusal) -> Then {
        self.0.borrow_mut().notice(g);
        let Refusal::MustBlock { blocker, attacker } = *why else { return Then::Change };
        let mut f = self.0.borrow_mut();
        let p = g.card(blocker).controller;
        let declares = g.player(p).blocks_by.unwrap_or(p);
        if f.problem.is_some() || f.is_random(declares) {
            return Then::Change;
        }
        // newer recordings have Java's own judgement, and only if that is the same are the blocks left as they are
        let line = f.records[f.at..f.until].iter().find(|r| r.kind() == "block" && player(r.get(1)) == Some(declares));
        match line.map(|r| r.get(3)) {
            Some("illegal") => return Then::Keep,
            Some("legal") => return Then::Change,
            _ => {}
        }
        if !g.needs_several_blockers(attacker) {
            f.check_lost_block(g, blocker);
            return Then::Change;
        }
        let nobody = f.java(attacker).map(|id| format!("{id}<"));
        let mut lines = f.records[f.at..f.until].iter().filter(|r| r.kind() == "block");
        let unblocked = lines
            .any(|r| player(r.get(1)) == Some(declares) && r.get(2).split(',').any(|a| Some(a) == nobody.as_deref()));
        if unblocked { Then::LeaveUnblocked } else { Then::Change }
    }

    fn blockers_declared(&self, g: &Game, blockers: &[CardId]) -> Option<Vec<CardId>> {
        let f = self.0.borrow();
        let p = g.card(*blockers.first()?).controller;
        let line = f.records[f.at..f.until].iter().find(|r| r.kind() == "block" && player(r.get(1)) == Some(p))?;
        let all = line.get(2).split(',').filter_map(|a| a.split_once('<')).flat_map(|(_, b)| b.split('+'));
        Some(all.filter_map(|id| f.ids.get(&id.parse().ok()?).copied()).collect())
    }

    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        // Java does not ask this, and acts as if the answer was the first
        if g.java_skips.get() {
            return vec![0];
        }
        self.0.borrow_mut().notice(g);
        let mut f = self.0.borrow_mut();
        if f.problem.is_none() {
            let follower = &mut *f;
            follower.offers.fight(g, d, &follower.ids, follower.at, follower.until);
            match f.answer(g, d) {
                Some(answer) if d.allows(&answer) => return answer,
                _ if f.forgot_extra(g, d) => {
                    f.fail(format!("{AI_ODDITY}{NO_EXTRA}"));
                }
                _ if f.paid_too_often(g, d) => {
                    f.fail(format!("{AI_ODDITY}it paid more often for a trigger than that allows"));
                }
                _ if d.question == Question::Choose(Wanted::Name) => {
                    let why = if f.named_anything(f.until) { MORPHLING } else { WRONG_NAME };
                    f.fail(format!("{AI_ODDITY}{why}"));
                }
                _ if f.refused_to_choose(d) => {
                    f.fail(format!("{AI_ODDITY}{REFUSED}"));
                }
                _ if f.haunts_anything(d) => {
                    f.fail(format!("{AI_ODDITY}it let a card haunt a creature that it cannot target"));
                }
                answer => {
                    let card = d.source.map_or("", |id| g.name(id));
                    let choices: Vec<_> = d.choices.iter().take(30).map(|c| describe(g, c)).collect();
                    let wanted: Vec<_> = f.records[f.at..f.until].iter().map(|r| r.fields.join(" ")).collect();
                    f.fail(format!(
                        "question {:?} {card}: answer {answer:?} not possible, choices {choices:?}, Java did {wanted:?}",
                        d.question
                    ));
                }
            }
        }
        // ends the game
        vec![usize::MAX]
    }

    fn has_priority(&mut self, g: &Game, p: PlayerId, choices: &[Choice]) -> bool {
        self.0.borrow_mut().notice(g);
        let mut f = self.0.borrow_mut();
        if std::mem::take(&mut f.floating) {
            return false;
        }
        f.compare(g, p);
        let failed = f.skip_failed_actions(g, p);
        if f.problem.is_none() {
            let f = &mut *f;
            f.offers.compare(g, p, &f.ids, f.at, choices);
        }
        // the engine does not ask when passing is all it allows
        if choices.len() == 1 && f.problem.is_none() {
            match f.next("pass", |_| true) {
                Some(_) => {}
                None => {
                    if f.find("act", |r| f.dying_blocker(g, p, r)).is_some() {
                        f.fail(format!("{AI_ODDITY}{DYING_BLOCKER}"));
                    }
                    if f.find("act", |_| true).is_some_and(|i| f.paid_with_none(g, i)) {
                        f.fail(format!("{AI_ODDITY}{NO_CARDS}"));
                    }
                    let act = f.next("act", |_| true).map(|r| r.fields.join(" "));
                    f.fail(format!("only passing is possible here, but Java did {act:?}"));
                }
            }
        }
        failed
    }

    fn offer_mana(&self) -> bool {
        true
    }

    /// Java may well have asked, so that choice is done with.
    fn settled(&mut self, g: &Game, d: &Decision, answer: &[usize]) {
        self.0.borrow_mut().notice(g);
        let mut f = self.0.borrow_mut();
        f.acting = Some(PlayerId(u8::try_from(g.who_decides(d.player)).unwrap_or(d.player.0)));
        if let (Question::Enlist(_), Some(source)) = (&d.question, d.source) {
            let java = f.java(source);
            if let Some(i) = f.find("attackcost", |r| Some(r.id(2)) == java) {
                f.check_enlisted_land(i);
            }
            return;
        }
        if matches!(d.question, Question::NewTarget { chosen: 0, .. }) && d.min > 0 && !answer.is_empty() {
            let java = d.source.and_then(|id| f.java(id));
            if f.find("retarget", |r| Some(r.id(2)) == java && r.get(3) == "-").is_some() {
                f.fail(format!("{AI_ODDITY}{KEPT_TARGET}"));
            }
            return;
        }
        if d.question == Question::Mode && d.max == 0 {
            let java = d.source.and_then(|id| f.java(id));
            if f.find("modes", |r| Some(r.id(1)) == java && !r.get(2).is_empty()).is_some() {
                // whoever chose the modes, not whoever had priority before
                f.acting = Some(d.player);
                f.fail(TOO_MANY_MODES.to_owned());
            }
            return;
        }
        let wanted = match d.question {
            Question::Choose(wanted) => wanted,
            _ if d.choices.is_empty() || d.max == 0 => return,
            Question::CombatDamage(..) => {
                // only one amount is possible here, which need not be what Forge's AI assigned
                let before = f.problem.take();
                f.answer(g, d);
                let odd = f.problem.take();
                f.problem = before;
                f.suspect = f.suspect.take().or(odd);
                return;
            }
            Question::Discard
            | Question::Find(_)
            | Question::Reveal
            | Question::Who
            | Question::DamageSource
            | Question::Source
            | Question::UntapSome => {
                f.picked(d);
                return;
            }
            Question::AttachTo => {
                f.picked_host(d);
                return;
            }
            Question::Sacrifice => {
                f.sacrificed(d);
                return;
            }
            Question::PayTrigger(_) => {
                f.paid_trigger(d);
                return;
            }
            Question::May(_) => {
                f.next("confirm", |r| !r.get(2).starts_with("unless"));
                return;
            }
            _ => return,
        };
        f.match_new_tokens(g);
        if let Some(i) = f.find("choose", |r| f.chose(r, wanted, d))
            && f.chosen(&f.records[i], wanted, d).as_deref() == Some(answer)
        {
            f.done(i);
        }
    }

    /// Copies get a new id in Java, which first shows when they go on the stack.
    fn copied(&mut self, _: &Game, copy: CardId) {
        let mut f = self.0.borrow_mut();
        let new = f.find("stack", |r| r.get(1) == "spell" && !f.ids.contains_key(&r.id(2)));
        if let Some(java) = new.map(|i| f.records[i].id(2)) {
            f.ids.insert(java, copy);
        }
    }

    fn planar_die(&mut self, _: &Game, _: PlayerId) -> Option<usize> {
        let mut f = self.0.borrow_mut();
        // the symbols are the first two sides of what Java rolls, and no other side makes a difference
        Some(match f.next("planar", |_| true)?.get(1) {
            "Planeswalk" => 0,
            "Chaos" => 1,
            _ => 2,
        })
    }

    fn die(&mut self, _: &Game, sides: i32) -> Option<i32> {
        let mut f = self.0.borrow_mut();
        f.next("die", |r| r.get(1) == sides.to_string())?.get(2).parse().ok()
    }

    fn coin(&mut self, _: &Game, p: PlayerId) -> Option<bool> {
        let mut f = self.0.borrow_mut();
        let heads = f.next("coin", |r| player(r.get(1)) == Some(p))?.get(2) == "heads";
        Some(heads)
    }

    /// Forge's AI drops triggers it sees no use for.
    fn leaves_out(&mut self, g: &Game, p: PlayerId, card: CardId, text: &str) -> bool {
        self.0.borrow_mut().notice(g);
        let mut f = self.0.borrow_mut();
        if f.problem.is_some() {
            return false;
        }
        f.match_new_tokens(g);
        let Some(source) = f.java(card) else { return false };
        // the same card can have one for each player
        let waits = |r: &Record| !r.used && r.kind() == "pending" && r.id(2) == source && player(r.get(1)) == Some(p);
        let goes_on = |r: &Record| {
            let trigger = !r.used && r.kind() == "stack" && r.get(1) == "trigger";
            trigger && r.id(2) == source && player(r.get(3)) == Some(p)
        };
        // a card can have several; the text says which one is meant if Java has the same text
        let named = f.records[f.at..f.until].iter().any(|r| waits(r) && same_text(g, card, text, r.get(3)));
        // what else the card says is not meant by a text that Java words differently
        let others = |java: &str| g.card(card).rules.triggers.iter().any(|t| same_text(g, card, &t.text, java));
        let this = |java: &str| if named { same_text(g, card, text, java) } else { !others(java) };
        let window = || f.records[f.at..f.until].iter();
        let waiting = window().filter(|r| waits(r) && this(r.get(3))).count();
        if waiting > window().filter(|r| goes_on(r) && this(r.get(7))).count() {
            let left = f.find("pending", |r| waits(r) && this(r.get(3)));
            left.into_iter().for_each(|i| f.records[i].used = true);
            let is_state = |t: &std::sync::Arc<Trigger>| t.event == Event::State && t.text == text;
            if g.card(card).rules.triggers.iter().any(is_state) {
                // it triggers again at once, and that never ends
                f.fail(format!("{AI_ODDITY}it left out an ability that triggers on a state"));
                return false;
            }
            return true;
        }
        false
    }

    fn settles_triggers(&self, _: &Game, p: PlayerId) -> bool {
        self.0.borrow().is_random(p)
    }

    fn makes_piles(&self, _: &Game, p: PlayerId) -> bool {
        self.0.borrow().is_random(p)
    }

    fn zone_order(&mut self, g: &Game, p: PlayerId, cards: &[CardId], to: Zone) -> Option<Vec<CardId>> {
        self.0.borrow_mut().notice(g);
        let mut f = self.0.borrow_mut();
        // what cannot be destroyed, for example, may be part of what they put in order
        let asked = |f: &Follower, r: &Record| -> Option<Vec<CardId>> {
            let all = list(r.get(3)).filter_map(|id| f.ids.get(&id).copied());
            let order: Vec<_> = all.filter(|id| cards.contains(id)).collect();
            (order.len() == cards.len()).then_some(order)
        };
        let i = (f.at..f.until).find(|i| {
            let r = &f.records[*i];
            let there = r.kind() == "order" && r.get(2) == format!("{to:?}") && player(r.get(1)) == Some(p);
            !r.used && there && asked(&f, r).is_some()
        });
        if let Some(i) = i {
            f.records[i].used = true;
            return asked(&f, &f.records[i]);
        }
        let moved = f.records[f.at..f.until].iter().filter(|r| r.kind() == "move" && r.get(2) == "Battlefield");
        let mut order: Vec<CardId> = Vec::new();
        for id in moved.filter_map(|r| f.ids.get(&r.id(1)).copied()) {
            if cards.contains(&id) && !order.contains(&id) {
                order.push(id);
            }
        }
        // umbra armor went in the place of what it was on
        for (i, r) in f.records[f.at..f.until].iter().enumerate().filter(|(_, r)| r.kind() == "move") {
            let Some(aura) = f.ids.get(&r.id(1)).copied().filter(|_| r.get(2) == "Battlefield") else { continue };
            let Some(host) = g.card(aura).attached_to else { continue };
            if cards.contains(&aura) || !cards.contains(&host) || order.contains(&host) {
                continue;
            }
            let before = f.records[f.at..f.at + i].iter().filter(|r| r.kind() == "move");
            let before: Vec<_> = before.filter_map(|r| f.ids.get(&r.id(1)).copied()).collect();
            let at = order.iter().position(|id| !before.contains(id)).unwrap_or(order.len());
            order.insert(at, host);
        }
        // what did not leave after all can go anywhere
        order.extend(cards.iter().filter(|id| !order.contains(id)).copied().collect::<Vec<_>>());
        Some(order)
    }

    fn stacked(&mut self, g: &Game, p: PlayerId) -> Option<i32> {
        self.0.borrow_mut().notice(g);
        let mut f = self.0.borrow_mut();
        // the source can be an effect that has just been made
        f.match_new_tokens(g);
        let until = f.until;
        f.note_wrong_payment(g, until);
        let top = g.stack.last()?;
        let at = f.find("stack", |_| true);
        let Some(r) = f.next("stack", |_| true).map(|r| r.fields.clone()) else {
            let spell = f.ids.iter().find(|(_, id)| top.spell == Some(**id)).map(|(java, _)| *java);
            if spell.is_some_and(|id| f.was_aborted(id)) {
                f.fail(format!("{AI_ODDITY}{NO_TARGETS}"));
                return None;
            }
            if top.trigger.as_ref().is_some_and(|t| matches!(t.event, Event::Moves { .. })) && f.delved() {
                f.fail(format!("{AI_ODDITY}{UNNOTICED}"));
                return None;
            }
            f.fail(format!("stack: {} (p{}) went on it here but not in Java", top.ctx.source.rules.name, p.0));
            return None;
        };
        // what was just made can have triggered already
        f.match_made(g);
        // DamageDealAi, for example, calls setXManaCostPaid while it thinks about a triggered ability that
        // uses the X of its spell, and so gets to choose X again without paying anything
        let x: i32 = r[4].parse().unwrap_or(0);
        if top.trigger.as_ref().and_then(|t| t.cost.as_ref()).is_some_and(|c| c.mana.symbols.contains(&ManaSymbol::X)) {
            f.announced.push((top.ctx.source.obj.id, x));
            f.compare_stacked(g, &r, top);
            return None;
        }
        let uses_x = || top.trigger.as_ref().is_some_and(|t| format!("{:?}", t.effect).contains("XPaid"));
        let chosen = (r[1] == "trigger" && x != 0 && x != top.ctx.x && uses_x()).then_some(x);
        if chosen.is_some() && f.other_x.is_none() {
            f.other_x = Some(format!("{}, {x} instead of {}", top.ctx.source.rules.name, top.ctx.x));
        }
        if r[1] == "spell" && f.modeless(g, top.ctx.source.obj.id, &r) {
            f.fail(format!("{AI_ODDITY}it cast a spell without choosing any of its modes"));
            return None;
        }
        f.compare_stacked(g, &r, top);
        f.compare_costs(g, at.unwrap_or(0), top);
        f.compare_cause(g, at.unwrap_or(0), top);
        chosen.filter(|_| f.take_x)
    }

    fn payment(&mut self, g: &Game, p: PlayerId, source: CardId) -> Option<Payment> {
        self.0.borrow_mut().notice(g);
        let mut f = self.0.borrow_mut();
        f.acting = Some(p);
        Some(f.payment(g, p, source).unwrap_or_else(|| f.payment_from_taps(g, p, source)))
    }

    fn mana_use(&mut self, _: &Game, _: PlayerId, u: &mut ManaUse) {
        let mut f = self.0.borrow_mut();
        let Some(source) = f.java(u.card) else { return };
        // an effect can say that they use it, which Java writes down like any other use
        if !f.acting_for_mana {
            f.next("act", |r| r.get(2) == "use" && r.id(3) == source && r.get(5) == "mana");
        }
        while let Some(made) = f.next("made", |r| r.id(2) == source && r.get(3) != "trigger") {
            u.made.extend(kinds(made.get(5)));
        }
        // what triggers on it made more
        let more = f.next("made", |r| r.get(3) == "trigger").map(|r| kinds(r.get(5)));
        u.made.extend(more.unwrap_or_default());
    }

    fn chooses_random_targets(&self) -> bool {
        true
    }

    fn random_cards(&mut self, g: &Game, _: PlayerId, from: &[CardId], n: usize) -> Option<Vec<CardId>> {
        self.0.borrow_mut().notice(g);
        let mut f = self.0.borrow_mut();
        if n < from.len() {
            let choices = from.iter().copied().map(Choice::Card).collect();
            let d = Decision {
                player: PlayerId(0),
                question: Question::Discard,
                source: None,
                choices,
                min: n,
                max: n,
                about: None,
            };
            return f.moved(g, &d).map(|picked| picked.into_iter().map(|i| from[i]).collect());
        }
        f.order_moved(from).or_else(|| f.arranged(from))
    }

    fn revealed(&mut self, _: &Game, _: PlayerId, from: &[CardId], n: usize) -> Option<Vec<CardId>> {
        let mut f = self.0.borrow_mut();
        let shown = |f: &Follower, r: &Record| -> Option<Vec<CardId>> {
            let ids: Vec<_> = list(r.get(2)).map(|id| f.ids.get(&id).copied()).collect::<Option<_>>()?;
            (ids.len() == n && ids.iter().all(|id| from.contains(id))).then_some(ids)
        };
        let i = (f.at..f.until).find(|i| {
            let r = &f.records[*i];
            !r.used && r.kind() == "reveal" && shown(&f, r).is_some()
        })?;
        // every player is shown them
        let cards = f.records[i].get(2).to_owned();
        while f.next("reveal", |r| r.get(2) == cards).is_some() {}
        shown(&f, &f.records[i])
    }

    fn random_name(&mut self, g: &Game, _: PlayerId, names: &[&str], before: usize) -> Option<usize> {
        self.0.borrow_mut().notice(g);
        let mut f = self.0.borrow_mut();
        let made = f.records[f.at..f.until].iter().filter(|r| r.kind() == "move" && r.get(2) == "-");
        // a token that is a copy of any card is on the battlefield at once
        // out of a short list of spells one is cast at once
        let spells = names.len() < 10;
        let there = |r: &&Record| ["None", "Battlefield"].contains(&r.get(3)) || spells && r.get(3) == "Stack";
        let new = made.filter(there).filter(|r| !f.ids.contains_key(&r.id(1)));
        let picked = new.skip(before).filter_map(|r| names.iter().position(|n| *n == r.get(4))).next();
        if let Some(Err(why)) = picked.map(|i| g.library.find(names[i])) {
            f.fail(format!("{NOT_HERE}{why}"));
        }
        // or the name that an effect made now has with it, as the next state says (Discord, Lord of Disharmony). No
        // card is made, so it does not matter whether it could be played
        if picked.is_none() && !spells {
            let effects: Vec<_> = f.records[f.at..f.until]
                .iter()
                .filter(|r| r.kind() == "move" && r.get(2) == "-" && r.get(3) == "Command")
                .map(|r| r.id(1))
                .collect();
            let next = (f.until + 1..f.records.len()).find(|i| f.records[*i].kind() == "state");
            let kept = f.records[f.until..next.unwrap_or(f.records.len())]
                .iter()
                .filter(|r| r.kind() == "keeps" && effects.contains(&r.id(1)));
            let mut named =
                kept.filter_map(|r| r.get(2).split(';').find_map(|m| m.strip_prefix("N=")).map(str::to_owned));
            // the recorder writes commas as spaces, and the newest name is the last one
            let plain = |n: &str| n.replace([',', ';', '=', '\t'], " ");
            let picked = named.next_back().and_then(|list| {
                let last = list.split(',').next_back().unwrap_or_default().to_owned();
                names.iter().position(|n| plain(n) == last)
            });
            // unless Java casts a copy of it later (Booster Tutor, seed 99300, game 38)
            if let Some(Err(why)) = picked.map(|i| g.library.find(names[i])) {
                let name = names[picked.unwrap_or_default()];
                let cast =
                    |r: &Record| r.kind() == "move" && r.get(2) == "None" && r.get(3) == "Stack" && r.get(4) == name;
                if f.records[f.until..].iter().any(cast) {
                    f.fail(format!("{NOT_HERE}{why}"));
                }
            }
            return picked;
        }
        // `PlayEffect` leaves out what Forge's AI should not have in a deck, such as Ignorant Bliss
        if spells { picked.or(Some(names.len())) } else { picked }
    }

    fn offered(&mut self, _: &Game, p: PlayerId, names: &[&str], _: usize) -> Option<Vec<usize>> {
        let f = self.0.borrow();
        let i = f.find("draft", |r| player(r.get(1)) == Some(p))?;
        f.records[i].get(2).split('|').map(|name| names.iter().position(|n| *n == name)).collect()
    }

    fn offered_cards(&mut self, _: &Game, p: PlayerId, from: &[CardId], n: usize) -> Option<Vec<CardId>> {
        let f = self.0.borrow();
        let picked = |r: &Record| list(r.get(4)).find_map(|id| f.ids.get(&id).filter(|id| from.contains(id)));
        let i = f.find("picks", |r| player(r.get(1)) == Some(p) && picked(r).is_some())?;
        // only the one that was chosen is known
        let one = *picked(&f.records[i])?;
        Some([one].into_iter().chain(from.iter().copied().filter(|id| *id != one)).take(n).collect())
    }

    fn move_order(&mut self, _: &Game, cards: &[CardId]) -> Option<Vec<CardId>> {
        self.0.borrow().order_moved(cards)
    }

    fn shuffled(&mut self, g: &Game, p: PlayerId) -> Option<Vec<CardId>> {
        let mut f = self.0.borrow_mut();
        f.match_made(g);
        let order = f.next("shuffle", |r| player(r.get(1)) == Some(p))?.get(2).to_owned();
        let mut order: Vec<_> = list(&order).map(|id| f.ids.get(&id).copied()).collect::<Option<_>>()?;
        // a token that was put there is about to be gone, and not in the recording any more
        let tokens = g.player(p).library.iter().filter(|id| g.card(**id).token && !order.contains(id));
        let tokens: Vec<_> = tokens.copied().collect();
        order.extend(tokens);
        Some(order)
    }
}

fn describe(g: &Game, c: &Choice) -> String {
    match c {
        Choice::Card(id)
        | Choice::PlayLand(id)
        | Choice::Cast(id)
        | Choice::PlayLandAs(id, _)
        | Choice::CastAs(id, _)
        | Choice::Special(id, _)
        | Choice::Activate(id, _)
        | Choice::MakeMana(id, _)
        | Choice::Attack(id, _) => g.name(*id).to_owned(),
        c => format!("{c:?}"),
    }
}

struct Replayed {
    states: usize,
    offers: offers::Offers,
    problem: Option<String>,
    other_x: Option<String>,
    notes: details::Notes,
}

/// Whether this is the special action of this card that a line says.
fn special_fits(g: &Game, r: &Record, card: CardId, c: &Choice) -> bool {
    // two kinds belong to no face and have no name
    let nameless = r.get(7) == "null" && r.get(8) == "-";
    match c {
        // an ability that does not use the stack
        Choice::Activate(id, n) if *id == card && g.card(card).rules.activated[*n].immediate => {
            let a = &g.card(card).rules.activated[*n];
            // `AnimateEffectBase` for a cost to end it, such as that of a Licid, has no text of its own in Java
            same_text(g, card, &a.text, r.get(4)) || nameless && a.text == "end this effect"
        }
        Choice::Special(id, kind) => {
            let named = match r.get(8) {
                // older recordings call it the same when something cloaked is turned up for its mana cost
                "TurnUp" if r.get(4).contains("its manacost cost") => "Unmanifest",
                // `StaticAbilityContinuous.buildIgnoreEffectAbility`
                _ if nameless => "Ignore",
                named => named,
            };
            *id == card && named == format!("{kind:?}")
        }
        // `AnimateEffectBase` for a cost to end it, such as that of a Licid
        Choice::Activate(id, n) => {
            let a = &g.card(*id).rules.activated[*n];
            *id == card && nameless && a.immediate && a.text == "end this effect"
        }
        _ => false,
    }
}

/// To choose several things Forge's AI chooses one after another. Some recordings have those choices
/// too, right before the line that has all of them.
fn skip_inner_picks(records: &mut [Record]) {
    for i in 0..records.len() {
        let whole = |r: &Record| r.kind() == "choose" && r.get(3) == "entity" && !r.get(4).is_empty();
        let twin = |r: &Record, p: &Record| p.kind() == "picks" && p.get(4) == r.get(4) && p.get(1) == r.get(1);
        if !whole(&records[i]) || !records.get(i + 1).is_some_and(|p| twin(&records[i], p) && p.get(3) == "all") {
            continue;
        }
        let parts: Vec<String> = records[i].get(4).split(',').map(str::to_owned).collect();
        let Some(start) = i.checked_sub(parts.len()) else { continue };
        let one = |r: &Record, part: &str| r.kind() == "picks" && r.get(3) == "one" && r.get(4) == part;
        let own = start > 0 && records[start - 1].kind() == "choose" && twin(&records[start - 1], &records[start]);
        if !own && records[start..i].iter().zip(&parts).all(|(r, part)| one(r, part)) {
            records[start..i].iter_mut().for_each(|r| r.used = true);
        }
    }
}

/// `AttachEffect` lets the player "choose" what an Aura spell enchants among its one target. If the Aura asks for
/// something else too before it enters, such as Metamorphic Alteration, that answer is not the one to the question.
fn skip_aura_targets(records: &mut [Record]) {
    let mut targets: HashMap<String, String> = HashMap::new();
    for i in 0..records.len() {
        let r = &records[i];
        if r.kind() == "stack" && r.get(1) == "spell" {
            targets.insert(r.get(2).to_owned(), r.get(6).to_owned());
        }
        let Some(p) = records.get(i + 1) else { break };
        let own = r.kind() == "choose" && r.get(3) == "entity" && targets.get(r.get(2)).is_some_and(|t| t == r.get(4));
        let twin = p.kind() == "picks" && p.get(3) == "one" && (1..=2).chain(4..=4).all(|f| p.get(f) == r.get(f));
        if !own || !twin {
            continue;
        }
        let id = r.get(2);
        let rest = || records[i + 2..].iter().take_while(|r| r.kind() != "state");
        let leaves = |r: &Record| r.kind() == "move" && r.get(1) == id && r.get(2) == "Stack";
        // any other spell can choose its own target too, such as one that populates and has a creature as a target
        let enters = rest().find(|r| leaves(r)).is_some_and(|r| r.get(3) == "Battlefield");
        let asks = rest().take_while(|r| !leaves(r)).any(|r| r.kind() == "choose" && r.get(2) == id);
        if enters && asks {
            records[i].used = true;
            records[i + 1].used = true;
        }
    }
}

/// Whether these modes of a spell are worth more than it has.
fn worth_too_much(g: &Game, id: CardId, modes: &[String]) -> bool {
    let Some(Op::Charm { modes: all, prints, max, .. }) = g.card(id).rules.spell.as_ref().map(|e| &e.op) else {
        return false;
    };
    let worth = |m: &String| all.iter().position(|(_, text)| text == m).and_then(|i| prints.get(i));
    let rf_engine::rules::Amount::Fixed(most) = max else { return false };
    modes.iter().filter_map(worth).sum::<usize>() > usize::try_from(*most).unwrap_or(0)
}

/// Whether it has an ability that destroys a creature because it was dealt damage.
fn destroys_the_damaged(g: &Game, id: CardId) -> bool {
    let rules = &g.card(id).rules;
    rules.triggers.iter().any(|t| t.text.contains("dealt damage, destroy it"))
}

/// What differs is only blamed on an X that Forge's AI chose again if nothing differs with that X.
fn replay(library: &Library, text: &str) -> Result<Replayed, String> {
    let done = replay_with(library, text, false)?;
    if done.problem.is_none() || done.other_x.is_none() {
        return Ok(done);
    }
    let mut done = replay_with(library, text, true)?;
    if let (None, Some(what)) = (&done.problem, &done.other_x) {
        // nobody else could have done it if all of them are random
        let first = text.split("\nstate\t").nth(1).unwrap_or_default();
        let all = first.matches("\nplayer\t").count();
        let blame = if text.matches("\nrandom\t").count() >= all { RANDOM_ODDITY } else { AI_ODDITY };
        done.problem = Some(format!("{blame}it chose X again for a triggered ability\n  of {what}"));
    }
    Ok(done)
}

fn replay_with(library: &Library, text: &str, take_x: bool) -> Result<Replayed, String> {
    rf_engine::seen::next_game();
    let mut notes = details::Notes::new();
    let mut records = details::read(text, &mut notes);
    let offers = offers::take(&mut records);
    // nobody is asked about a cost that has to be paid
    records.retain(|r| r.kind() != "confirm" || !r.get(2).starts_with("must "));
    // a game that was stopped can end in the middle of a state
    if let [.., last, end] = &records[..]
        && end.get(1) != "done"
        && STATE.contains(&last.kind())
        && let Some(state) = records.iter().rposition(|r| r.kind() == "state")
    {
        let end = records.len() - 1;
        records.drain(state..end);
    }
    if rf_engine::seen::is_on() {
        crate::silent::note_java(records.iter().map(|r| &r.fields[..]));
    }
    let version = records.iter().find(|r| r.kind() == "version").and_then(|r| r.get(1).parse().ok()).unwrap_or(1);
    // the state after somebody has won is for the end
    let mut last_state = Vec::new();
    if let Some(at) = records.iter().position(|r| r.kind() == "final") {
        let n = records[at + 1..].iter().take_while(|r| STATE.contains(&r.kind())).count();
        last_state = records.drain(at..=at + n).skip(1).collect();
    }
    skip_inner_picks(&mut records);
    skip_aura_targets(&mut records);
    // what was going on when Java was stopped is left out
    if records.last().is_some_and(|r| r.kind() == "end" && r.get(1).starts_with("failed"))
        && let Some(state) = records.iter().rposition(|r| r.kind() == "state")
        && let Some(act) = records[state..].iter().position(|r| matches!(r.kind(), "act" | "pass" | "attack"))
    {
        let end = records.len() - 1;
        records.drain(state + act..end);
    }
    let first = records.iter().position(|r| r.kind() == "state").ok_or(NO_STATE)?;
    // newer recordings say where each card was before the first turn
    let placed = records.iter().any(|r| r.kind() == "card" && r.get(4) == "Library");
    let players = state_players(&records[first..]).count();
    let nobody = (0..players).map(|i| (format!("p{i}"), Vec::new())).collect();
    let mut game = Game::new(library.clone(), nobody, 0, true);
    game.guarded = true;
    game.planechase = records.iter().any(|r| r.kind() == "planechase");
    let mut ids = HashMap::new();
    let mut names: HashMap<String, _> = HashMap::new();
    let mut named = |name: &str| match names.get(name) {
        Some(rules) => Ok(std::sync::Arc::clone(rules)),
        None => {
            let rules = library.find(name).map_err(|e| e.to_string())?;
            names.insert(name.to_owned(), std::sync::Arc::clone(&rules));
            Ok::<_, String>(rules)
        }
    };
    if let Some(hand) = records.iter().take(500).find(|r| r.kind() == "hand").and_then(|r| r.get(1).parse().ok()) {
        for p in game.player_ids() {
            (game.player_mut(p).hand_size, game.player_mut(p).max_hand) = (hand, Some(hand));
        }
    }
    for r in records.iter().filter(|r| r.kind() == "card") {
        let mut rules = named(r.get(3))?;
        let p = player(r.get(2)).ok_or("bad player")?;
        // the printing of an Attraction decides which results visit it
        if !r.get(5).is_empty() {
            std::sync::Arc::make_mut(&mut rules).lights = r.get(5).split(',').filter_map(|l| l.parse().ok()).collect();
        }
        let start = match r.get(4) {
            // some are there from the start, put there from an opening hand
            "Battlefield" => {
                ids.insert(r.id(1), game.place(rules, p, Zone::Battlefield));
                continue;
            }
            "Hand" => Zone::Hand,
            "Command" => Zone::Command,
            "Companion" => Zone::Sideboard,
            "AttractionDeck" => Zone::AttractionDeck,
            "Sideboard" => Zone::Sideboard,
            "ContraptionDeck" => Zone::ContraptionDeck,
            "PlanarDeck" => Zone::PlanarDeck,
            // the plane that is face up when the game begins
            "PlaneUp" => Zone::Command,
            "StickerSheets" => Zone::StickerSheets,
            _ => Zone::Library,
        };
        let card = game.create(rules, p, Zone::Nowhere, false);
        ids.insert(r.id(1), card);
        if placed {
            game.card_mut(card).zone = start;
            game.zone_list(p, start).into_iter().for_each(|l| l.push(card));
            if r.get(4) == "PlaneUp" {
                game.player_mut(p).planes.push(card);
                game.planes_of = p;
            } else if start == Zone::Command {
                game.make_commander(card);
            }
            if r.get(4) == "Companion" {
                game.make_companion(card);
            }
        }
    }
    // the colors that a computer player circled on each Cryptic Spires, as `GameAction.runPreOpeningHandActions` asks
    for r in records[..first].iter().filter(|r| r.kind() == "choose" && r.get(3) == "colors") {
        if let (Some(card), Ok(mask)) = (ids.get(&r.id(2)).copied(), r.get(4).parse::<u8>()) {
            game.card_mut(card).marked = rf_cards::mana::Colors(mask);
        }
    }
    // what opening hands did besides that is only in the lines before
    for r in &records[..first] {
        match (r.kind(), ids.get(&r.id(1)).copied()) {
            ("counters", Some(card)) if game.card(card).zone == Zone::Battlefield => {
                let n = r.get(4).parse().unwrap_or(0);
                let counters = &mut game.card_mut(card).counters;
                counters.retain(|(kind, _)| kind.name() != r.get(2));
                counters.push((CounterKind::named(r.get(2)), n));
                counters.retain(|(_, n)| *n > 0);
            }
            ("move", None) if r.get(3) == "Exile" => {
                let owned = |p: &&Record| p.kind() == "player" && list(p.get(8)).any(|id| id == r.id(1));
                let Some(p) = state_players(&records[first..]).find(owned).and_then(|p| player(p.get(1))) else {
                    continue;
                };
                let card = game.create(named(r.get(4))?, p, Zone::Exile, false);
                game.zone_list(p, Zone::Exile).into_iter().for_each(|l| l.push(card));
                ids.insert(r.id(1), card);
            }
            _ => {}
        }
    }
    for r in state_players(&records[first..]).filter(|_| !placed) {
        let p = player(r.get(1)).ok_or("bad player")?;
        let own =
            [(10, Zone::AttractionDeck), (12, Zone::ContraptionDeck), (13, Zone::StickerSheets), (14, Zone::Sideboard)];
        for (i, zone) in [(5, Zone::Library), (6, Zone::Hand)].into_iter().chain(own) {
            for id in list(r.get(i)) {
                let card = *ids.get(&id).ok_or("unlisted card")?;
                game.card_mut(card).zone = zone;
                game.zone_list(p, zone).into_iter().for_each(|l| l.push(card));
            }
        }
    }
    game.active = player(records[first].get(3)).ok_or("bad active player")?;
    // the recorder also stops games that go on for too long, whatever is happening then
    let turn = records.iter().rev().find(|r| r.kind() == "state").and_then(|r| r.get(1).parse::<i32>().ok());
    let cut_short = records.last().is_some_and(|r| r.get(1) != "done");
    // what is done with opening hands comes before the first state
    // and so can something that triggers in the command zone
    let at = records.iter().rposition(|r| r.kind() == "card").map_or(first, |i| i + 1).min(first);
    let at = records[..at].iter().position(|r| r.kind() == "pending").unwrap_or(at);
    // effects of cards that are still in a hand, if the recording does not say what was done with them
    let told = records[..first].iter().any(|r| r.kind() == "opening");
    let longest = LONGEST_GAME * game.player_ids().count();
    let stopped = cut_short || turn.is_some_and(|n| usize::try_from(n).is_ok_and(|n| n > longest));
    let from_hands: Vec<(JavaId, JavaId)> = records[..first]
        .iter()
        .filter(|_| !told)
        .filter(|r| r.kind() == "move" && r.get(3) == "Command")
        .filter_map(|made| {
            let called = |r: &&Record| matches!(r.kind(), "named" | "effect") && r.id(1) == made.id(1);
            let name = records.iter().find(called)?.get(2);
            Some((made.id(1), name.rsplit_once(" (")?.1.split_once(')')?.0.parse().ok()?))
        })
        .collect();
    let from_hands: Vec<_> = from_hands.iter().filter_map(|(made, id)| Some((*made, *ids.get(id)?))).collect();
    // what they did in the first upkeep can be on the stack already
    let start = records[..first].iter().position(|r| r.kind() == "pending" || r.kind() == "stack").unwrap_or(first);
    let follower = Follower {
        has_payments: records.iter().any(|r| r.kind() == "paying"),
        has_counters: records.iter().any(|r| r.kind() == "counters"),
        version,
        types_of: BTreeMap::new(),
        last_state,
        notes,
        records,
        offers,
        at: if from_hands.is_empty() { at } else { start },
        until: first,
        ids,
        counters_on: BTreeMap::new(),
        counted: 0,
        states: 0,
        problem: None,
        paying: None,
        acting: None,
        paid_with: Vec::new(),
        acting_for_mana: false,
        floating: false,
        take_x,
        announced: Vec::new(),
        other_x: None,
        wrong_payment: None,
        suspect: None,
        bug: None,
    };
    let follower = Rc::new(RefCell::new(follower));
    let mut agents: Vec<Box<dyn Agent>> = (0..players).map(|_| Box::new(Seat(Rc::clone(&follower))) as _).collect();
    let mut opened = Ok(());
    for (made, id) in from_hands {
        opened = opened.and_then(|()| game.open_with(&mut agents, id));
        let effect = game.cards_in(Zone::Command).into_iter().max();
        follower.borrow_mut().ids.extend(effect.map(|effect| (made, effect)));
    }
    let end = opened.and_then(|()| game.resume(&mut agents, 1000));

    follower.borrow_mut().notice(&game);
    if matches!(end, Ok(Outcome::Finished(_))) {
        follower.borrow_mut().compare_end(&game);
    }
    let f = follower.borrow();
    let left = f.records[f.at..].iter().filter(|r| r.kind() == "state").count();
    let problem = f.problem.clone().or_else(|| match end {
        Ok(_) if left > 0 && !cut_short => Some(format!("the game ended here, {left} states before Java's")),
        // after the last state there is only the result left to compare
        Ok(end) if !cut_short => other_result(&f.records, end),
        Ok(_) => None,
        Err(stop) => Some(format!("{stop:?}")),
    });
    // Java stopping in the middle is not a difference
    let unfinished = |p: &String| {
        let asked = ["question", "only passing is possible here, but Java did None"];
        let half_done = cut_short && p.starts_with("stack: ") && p.contains("went on it here but not in Java");
        // what it could not pay for changed nothing, which the state after it would have shown
        let gave_up = cut_short
            && p.starts_with("only passing is possible here")
            && f.records.iter().rfind(|r| r.kind() == "paid").is_some_and(|r| r.get(3) == "no");
        // `Record.priority` ends a game after so many turns
        stopped && p.starts_with(ALREADY_OVER)
            || half_done
            || gave_up
            || stopped && asked.iter().any(|s| p.starts_with(s))
    };
    let problem = problem.filter(|p| !(left == 0 && unfinished(p)));
    // Java's mistake was avoided here and the game differs from there on: that is what differs
    let problem = problem.map(|p| match f.bug {
        Some(what) => format!("{JAVA_MISTAKE}{what}\n  it would have said: {p}"),
        None => p,
    });
    let problem = problem.map(|p| {
        let log = game.log.as_deref().unwrap_or_default();
        let recent: Vec<_> = log
            .iter()
            .rev()
            .take(std::env::var("LOGLINES").ok().and_then(|v| v.parse().ok()).unwrap_or(6))
            .rev()
            .map(|l| format!("    {}", l.line()))
            .collect();
        format!("{p}\n  in turn {} {:?}, after:\n{}", game.turn, game.phase, recent.join("\n"))
    });
    let (offers, other_x, notes) = (f.offers.clone(), f.other_x.clone(), f.notes.clone());
    Ok(Replayed { states: f.states, offers, problem, other_x, notes })
}

/// Whether a card is in a zone of somebody who has lost. Java: `Game.getCardsIn` only looks at those of
/// `getPlayers`, who are still in the game. That matters where nobody takes the cards away, as the last to
/// lose is the end of the game.
fn lies_with_loser(g: &Game, id: CardId) -> bool {
    let c = g.card(id);
    match c.zone {
        Zone::Battlefield | Zone::PhasedOut => g.player(c.controller).lost,
        // an effect can be with another player than its owner
        Zone::Command => !g.players.iter().any(|p| !p.lost && p.command.contains(&id)),
        Zone::Stack => false,
        _ => g.player(c.owner).lost,
    }
}

/// How the game ended, if that was different in Java.
fn other_result(records: &[Record], end: Outcome) -> Option<String> {
    let java = records.iter().find(|r| r.kind() == "over")?.get(1);
    let here = match end {
        Outcome::Finished(Some(p)) => format!("p{}", p.0),
        Outcome::Finished(None) => "draw".to_owned(),
        other => format!("{other:?}"),
    };
    (java != here).then(|| format!("result: Java {java}, here {here}"))
}

/// The names of cards that were cast, activated or on the battlefield, and of those that a player who
/// chooses at random played or used.
fn used(text: &str) -> [BTreeSet<&str>; 3] {
    let (mut names, mut seen, mut at_random) = (HashMap::new(), BTreeSet::new(), BTreeSet::new());
    let mut led = BTreeSet::new();
    let mut players = BTreeSet::new();
    for line in text.lines() {
        let fields: Vec<_> = line.split('\t').collect();
        let get = |i: usize| fields.get(i).copied().unwrap_or_default();
        // the card and, if it did not only lie there, who used it
        let (card, player) = match fields[0] {
            "card" => {
                names.insert(get(1), get(3));
                continue;
            }
            "random" => {
                players.insert(get(1));
                continue;
            }
            "commander" => {
                led.extend(get(2).split(','));
                continue;
            }
            "permanent" => (get(1), ""),
            "stack" => (get(2), get(3)),
            "act" => (get(3), get(1)),
            // the sheet that a sticker is from
            "choose" if get(3) == "sticker" && get(4) != "-" => (get(5), get(1)),
            _ => continue,
        };
        seen.insert(card);
        if players.contains(player) {
            at_random.insert(card);
        }
    }
    [seen, at_random, led].map(|cards| cards.into_iter().filter_map(|id| names.get(id).copied()).collect())
}

/// A recorded game that was replayed here.
struct Compared {
    name: String,
    /// States that were equal.
    states: usize,
    problem: Option<String>,
    offers: offers::Offers,
    notes: details::Notes,
    /// What was cast, activated or on the battlefield, if all of the game matches.
    cards: Vec<String>,
    /// Those of them that a player who chooses at random played or used.
    at_random: Vec<String>,
    /// Those that were somebody's commander when the game began.
    commanders: Vec<String>,
    /// Java did not play it to the end, so only a part of it was compared.
    cut_short: bool,
}

/// What is wrong with a recording that ends before there was anything to compare. It says nothing about the engine.
const NO_STATE: &str = "no state was recorded";

/// Replays every game in these folders.
fn replay_all(res: &Path, folders: &[&str]) -> io::Result<Vec<Compared>> {
    let mut files = Vec::new();
    for folder in folders {
        // those that were packed are in a folder of their own
        files.extend(fs::read_dir(folder)?.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.is_file()));
    }
    files.sort_by_key(|p| p.file_stem().and_then(|s| s.to_str()?.parse::<u32>().ok()));
    let library = &Library::load_as_written(res)?;
    let threads = std::thread::available_parallelism().map_or(1, Into::into).min(files.len().div_ceil(50)).max(1);
    let next = AtomicUsize::new(0);
    let work = || -> io::Result<Vec<_>> {
        let mut done = Vec::new();
        loop {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(file) = files.get(at) else { break };
            let text = fs::read_to_string(file)?;
            let (states, problem, offers, notes) = match replay(library, &text) {
                Ok(r) => (r.states, r.problem, r.offers, r.notes),
                Err(e) => (0, Some(e), offers::Offers::default(), details::Notes::new()),
            };
            let [cards, at_random, commanders] = match problem {
                None => used(&text).map(|names| names.into_iter().map(str::to_owned).collect()),
                Some(_) => [Vec::new(), Vec::new(), Vec::new()],
            };
            let name = file.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let cut_short = text.lines().all(|l| l != "end\tdone");
            done.push((at, Compared { name, states, problem, offers, notes, cards, at_random, commanders, cut_short }));
        }
        Ok(done)
    };
    let mut games: Vec<_> = std::thread::scope(|scope| {
        let jobs: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        let done = jobs.into_iter().map(|j| j.join().unwrap_or_else(|e| std::panic::resume_unwind(e)));
        done.collect::<io::Result<Vec<_>>>()
    })?
    .into_iter()
    .flatten()
    .collect();
    games.sort_by_key(|(at, _)| *at);
    Ok(games.into_iter().map(|(_, g)| g).collect())
}

/// Which cards were used in a recorded game that matches completely, out of all that can be played.
/// Forge's AI only plays what it likes, and how it likes to, so a card that a player used who chooses
/// at random has been compared better.
///
/// `what` asks for names instead of how many there are. All lists but `--unused` can be given to
/// `tools/lockstep.sh` to prefer the other cards.
pub fn exercised(res: &Path, what: Option<&str>, folders: &[&str]) -> io::Result<ExitCode> {
    let games = replay_all(res, folders)?;
    let seen: BTreeSet<&str> = games.iter().flat_map(|g| &g.cards).map(String::as_str).collect();
    let at_random: BTreeSet<&str> = games.iter().flat_map(|g| &g.at_random).map(String::as_str).collect();
    let library = Library::load_as_written(res)?;
    let playable: Vec<String> =
        library.cards.entries.iter().filter_map(|e| library.rules(e).ok()).map(|r| r.name).collect();
    let all = playable.len();
    let wanted = |how: &str, name: &str| match how {
        "--used" => seen.contains(name),
        "--random" => at_random.contains(name),
        "--only-ai" => seen.contains(name) && !at_random.contains(name),
        _ => !seen.contains(name),
    };
    if let Some(how) = what {
        playable.iter().filter(|n| wanted(how, n)).for_each(|n| println!("{n}"));
        return Ok(ExitCode::SUCCESS);
    }
    let count = |how: &str| playable.iter().filter(|n| wanted(how, n)).count();
    let matching = games.iter().filter(|g| g.problem.is_none());
    let empty = games.iter().filter(|g| g.problem.as_deref() == Some(NO_STATE)).count();
    println!("{} of {} games match Java completely", matching.clone().count(), games.len() - empty);
    if empty > 0 {
        println!("{empty} more have no state to compare");
    }
    println!("{} of these only up to where the recording breaks off early", matching.filter(|g| g.cut_short).count());
    println!("{} of {all} playable cards were used in them:", count("--used"));
    println!("  {} by a player who chooses at random", count("--random"));
    println!("  {} only by Forge's AI, or without being played", count("--only-ai"));
    println!("{} were not used", count("--unused"));
    Ok(ExitCode::SUCCESS)
}

/// Lists the cards that can be played and were used in at least so many recorded games that match, or with no number
/// those that were somebody's commander in one. It can be given to `tools/lockstep.sh` to prefer the other cards.
pub fn often_used(res: &Path, times: Option<usize>, folders: &[&str]) -> io::Result<ExitCode> {
    let mut games: BTreeMap<String, usize> = BTreeMap::new();
    for game in replay_all(res, folders)? {
        let cards = if times.is_some() { game.cards } else { game.commanders };
        cards.into_iter().for_each(|c| *games.entry(c).or_default() += 1);
    }
    let library = Library::load_as_written(res)?;
    let names = library.cards.entries.iter().filter_map(|e| library.rules(e).ok()).map(|r| r.name);
    let often = |n: &String| games.get(n).is_some_and(|had| *had >= times.unwrap_or(1));
    names.filter(often).for_each(|n| println!("{n}"));
    Ok(ExitCode::SUCCESS)
}

/// Lists the fewest recorded games that still use every card which is used in any that match, after those named in a
/// file. The largest gain comes first, which is not always the very fewest.
pub fn fewest(res: &Path, kept: &Path, folders: &[&str]) -> io::Result<ExitCode> {
    let kept = fs::read_to_string(kept)?;
    let mut kept: BTreeSet<&str> =
        kept.lines().filter_map(|l| l.split_whitespace().next()).filter(|l| !l.starts_with('#')).collect();
    let games = replay_all(res, folders)?;
    let mut have: HashSet<&str> = HashSet::new();
    let mut left: Vec<&Compared> = Vec::new();
    for game in &games {
        if kept.remove(game.name.as_str()) {
            println!("{}", game.name);
            have.extend(game.cards.iter().map(String::as_str));
        } else {
            left.push(game);
        }
    }
    kept.iter().for_each(|name| eprintln!("no game {name}"));
    // what a game adds only ever gets less, so one that still adds the most it could is the best
    let mut order: std::collections::BinaryHeap<_> = left.iter().enumerate().map(|(i, g)| (g.cards.len(), i)).collect();
    while let Some((hoped, i)) = order.pop() {
        let adds = left[i].cards.iter().filter(|c| !have.contains(c.as_str())).count();
        if adds == 0 {
            continue;
        }
        if adds < hoped {
            order.push((adds, i));
            continue;
        }
        println!("{}", left[i].name);
        have.extend(left[i].cards.iter().map(String::as_str));
    }
    Ok(ExitCode::SUCCESS)
}

/// With `known`, a list of card names from before a change, also says how many new cards were used.
pub fn run(res: &Path, folder: &str, known: Option<&str>, verbose: bool) -> io::Result<ExitCode> {
    let mut exercised = BTreeSet::new();
    let (mut same, mut states, mut odd, mut not_here) = (0, 0, 0, Vec::new());
    let mut faulty: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut empty = Vec::new();
    let mut kinds: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut offers = offers::Total::default();
    let mut oddities: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut mistakes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let games = replay_all(res, &[folder])?;
    let all = games.len();
    let cut_short = games.iter().filter(|g| g.cut_short && g.problem.is_none()).count();
    let mut notes = details::Notes::new();
    let mut differing = details::Differing::new();
    for Compared { name, states: compared, problem, offers: possible, notes: noted, cards, .. } in games {
        offers.add(&name, possible);
        noted.into_iter().for_each(|(what, n)| *notes.entry(what).or_default() += n);
        states += compared;
        exercised.extend(cards);
        match problem {
            None => same += 1,
            Some(p) if p == NO_STATE => empty.push(name),
            Some(p) if p.starts_with(AI_ODDITY) => {
                odd += 1;
                let what = p.lines().next().unwrap_or_default().trim_start_matches(AI_ODDITY);
                oddities.entry(what.to_owned()).or_default().push(name);
            }
            Some(p) if p.starts_with(RECORDER_FAULT) => {
                let what = p.lines().next().unwrap_or_default().trim_start_matches(RECORDER_FAULT);
                faulty.entry(what.to_owned()).or_default().push(name);
            }
            Some(p) if p.starts_with(JAVA_MISTAKE) => {
                let what = p.lines().next().unwrap_or_default().trim_start_matches(JAVA_MISTAKE);
                // what differs after the mistake, so that nobody has to take it for the mistake's doing
                if verbose {
                    println!("game {name}: {p}\n");
                }
                mistakes.entry(what.to_owned()).or_default().push(name);
            }
            Some(p) if p.starts_with(NOT_HERE) => not_here.push((name, p.trim_start_matches(NOT_HERE).to_owned())),
            Some(p) => {
                details::sort_out(&name, &p, &mut differing);
                // one example of each kind is enough
                let first = p.lines().next().unwrap_or_default();
                let kind = first.split([':', '(']).next().unwrap_or(first).to_owned();
                let kind = if verbose { format!("{name} {kind}") } else { kind };
                kinds.entry(kind).or_insert_with(|| (0, format!("game {name}: {p}"))).0 += 1;
            }
        }
    }
    let mut kinds: Vec<_> = kinds.into_values().collect();
    kinds.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (n, example) in kinds.iter().take(if verbose { usize::MAX } else { 25 }) {
        println!("{n} like {example}\n");
    }
    if verbose {
        details::tell_kinds(&differing);
    }
    println!("{same} of {} games match Java completely; {states} states compared equal", all - empty.len());
    if !empty.is_empty() {
        println!("{} more have no state to compare: game {}", empty.len(), empty.join(", "));
    }
    println!("{cut_short} of these were only compared up to where the recording breaks off early");
    offers.tell(verbose);
    details::tell(&notes, verbose);
    if odd > 0 {
        println!("{odd} more match until Forge's AI did something its own rules do not allow");
    }
    if verbose {
        for (what, games) in &oddities {
            println!("  {}: {what}, as in game {}", games.len(), games[0]);
        }
    }
    // always in full: each game that is not compared to the end is named, so that it can be looked at
    let mistaken = mistakes.values().map(Vec::len).sum::<usize>();
    println!("{mistaken} more match until Forge's known mistake, where the engine follows the rules instead");
    for (what, games) in &mistakes {
        println!("  {}: {what}, game {}", games.len(), games.join(", "));
    }
    // always in full, because these games prove less than they seem to
    for (what, games) in &faulty {
        println!("{} recordings are at fault, {what}: game {}", games.len(), games.join(", "));
    }
    // always there, so that everybody sees it shrink
    println!("{} more match until Java made a card that cannot be played here yet", not_here.len());
    not_here.iter().filter(|_| verbose).for_each(|(name, why)| println!("  game {name}: {why}"));
    if let Some(known) = known {
        let library = Library::load_as_written(res)?;
        let known = fs::read_to_string(known)?;
        let known: BTreeSet<&str> = known.lines().collect();
        let playable = library.cards.entries.iter().filter_map(|e| library.rules(e).ok());
        let new: Vec<_> = playable.map(|r| r.name).filter(|n| !known.contains(n.as_str())).collect();
        let unused: Vec<_> = new.iter().filter(|n| !exercised.contains(*n)).collect();
        println!("{} of {} new cards were used in the games that match", new.len() - unused.len(), new.len());
        if verbose {
            unused.iter().for_each(|n| println!("  never used: {n}"));
        }
    }
    Ok(if same + odd + mistaken + not_here.len() == all { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
