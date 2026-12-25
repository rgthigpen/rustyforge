//! Dungeons, and the initiative, which leads into one of them.

use std::sync::{Arc, OnceLock};

use rf_cards::{ApiType, CoreType, TriggerType};

use super::{Act, Io};
use crate::decide::{Choice, Question, Wanted};
use crate::log::Kind;
use crate::lower::{Aim, Lower, Lowered, Reader};
use crate::rules::{CardRules, Defined, Op, Zone};
use crate::state::{CardId, Cause, Ctx, Game, PlayerId, Step};
use crate::turn::Stop;
use crate::watched::{Key, Thing};

/// One room of a dungeon. What it does is a triggered ability of the dungeon.
#[derive(Clone, Debug, PartialEq)]
pub struct Room {
    pub name: String,
    /// The rooms after it.
    pub next: Vec<usize>,
    /// As Forge describes its ability.
    pub text: String,
}

/// Java: `VentureEffect`.
#[derive(Debug)]
struct Venture {
    who: Defined,
    /// What can be entered, sorted by name.
    dungeons: Vec<Arc<CardRules>>,
}

/// Java: `TakeInitiativeEffect`.
#[derive(Debug)]
struct TakeInitiative {
    who: Defined,
}

const ENTERABLE: [&str; 3] = ["dungeon_of_the_mad_mage", "lost_mine_of_phandelver", "tomb_of_annihilation"];

/// Java: `Player.createInitiativeEffect`.
const INITIATIVE: &str = "Name:The Initiative
T:Mode$ DamageDoneOnceByController | ValidSource$ Player | ValidTarget$ You | CombatDamage$ True \
| TriggerZones$ Command | Execute$ Take | TriggerDescription$ Whenever one or more creatures a player controls deal \
combat damage to you, that player takes the initiative.
SVar:Take:DB$ TakeInitiative | Defined$ TriggeredSource
T:Mode$ Phase | Phase$ Upkeep | TriggerZones$ Command | ValidPlayer$ You | Execute$ Venture | TriggerDescription$ \
Whenever you take the initiative and at the beginning of your upkeep, venture into Undercity. (If you're in a dungeon, \
advance to the next room. If not, enter Undercity. You can take the initiative even if you already have it.)
T:Mode$ TakesInitiative | ValidPlayer$ You | TriggerZones$ Command | Execute$ Venture | TriggerDescription$ Whenever \
you take the initiative and at the beginning of your upkeep, venture into Undercity. (If you're in a dungeon, advance \
to the next room. If not, enter Undercity. You can take the initiative even if you already have it.)
SVar:Venture:DB$ Venture | Dungeon$ Undercity";

/// The same object for every card, as it needs tokens to be made.
static RULES: OnceLock<Arc<CardRules>> = OnceLock::new();

pub(super) fn lower(l: Lower<'_>, api: ApiType, r: &Reader<'_>, aim: &Aim<'_, '_>) -> Lowered<Option<Op>> {
    let op: Arc<dyn Act> = match api {
        ApiType::Venture => {
            let names = match r.get("Dungeon") {
                None => &ENTERABLE[..],
                Some("Undercity") => &["undercity"],
                Some(d) => return Err(r.bad("Dungeon", d)),
            };
            let dungeons = names.iter().map(|n| l.token(n)).collect::<Lowered<_>>()?;
            Arc::new(Venture { who: aim.targets_first("You")?, dungeons })
        }
        ApiType::TakeInitiative => {
            // its own ability is read while this is being made
            if RULES.get().is_none() && l.face.name != "The Initiative" {
                let rules = crate::designations::scripted(INITIATIVE, l.types, l.tokens)?;
                RULES.get_or_init(|| rules);
            }
            Arc::new(TakeInitiative { who: aim.targets_first("You")? })
        }
        _ => return Ok(None),
    };
    Ok(Some(Op::Act(op)))
}

impl Lower<'_> {
    /// `K:Dungeon:First,Second`. Java: `CardFactoryUtil.addTriggerAbility`.
    pub(crate) fn rooms(self, details: &str, rules: &mut CardRules) -> Lowered<()> {
        let svars: Vec<_> = details.split(',').collect();
        let ability = |name: &str| match self.face.svars.get(name) {
            Some(rf_cards::ability::SVar::Ability(a)) => Ok(a),
            _ => Err(format!("room {name}")),
        };
        let param = |name: &str, key: &str| Ok::<_, String>(ability(name)?.params.get(key).unwrap_or_default());
        for (i, svar) in svars.iter().enumerate() {
            let name = param(svar, "RoomName")?.to_owned();
            let after: Vec<_> = param(svar, "NextRoom")?.split(',').filter(|n| !n.is_empty()).collect();
            let at = |n: &&str| svars.iter().position(|s| s == n).ok_or_else(|| format!("room {n}"));
            let next = after.iter().map(at).collect::<Lowered<Vec<_>>>()?;
            let mut text = format!("{name} — {}", param(svar, "SpellDescription")?.trim());
            if !after.is_empty() {
                let names = after.iter().map(|n| param(n, "RoomName")).collect::<Lowered<Vec<_>>>()?;
                text += &format!("  (Leads to: {})", names.join(", "));
            }
            // rooms are told apart by their number
            let line = format!("Mode$ RoomEntered | TriggerZones$ Command | ValidCard$ Dungeon.Self | ValidRoom$ {i}");
            let trigger = self.overridden(&line, self.sub(svar)?)?;
            rules.triggers.push(Arc::new(crate::rules::Trigger { text: text.clone(), ..trigger }));
            rules.rooms.push(Room { name, next, text });
        }
        Ok(())
    }
}

impl Act for Venture {
    fn run(&self, g: &mut Game, io: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            if g.cant_venture(p) {
                continue;
            }
            let dungeon = match g.dungeon_of(p) {
                Some(id) if !g.in_last_room(id) => id,
                old => {
                    if let Some(id) = old {
                        g.complete_dungeon(p, id);
                    }
                    let choices = self.dungeons.iter().map(|d| Choice::Text(d.name.clone())).collect();
                    let source = Some(ctx.source.obj.id);
                    let (question, words) = (Question::Choose(Wanted::Name), Some("Enter which dungeon?".to_owned()));
                    let picked = g.ask_about(io, p, question, source, choices, 1, 1, words)?;
                    let Some(i) = picked.first() else { continue };
                    let id = g.create(Arc::clone(&self.dungeons[*i]), p, Zone::Nowhere, false);
                    g.card_mut(id).zone = Zone::Command;
                    g.player_mut(p).command.push(id);
                    id
                }
            };
            let rules = Arc::clone(&g.card(dungeon).rules);
            let room = match g.card(dungeon).marks.room {
                None => 0,
                Some(now) => {
                    let next = &rules.rooms[now].next;
                    let choices = next.iter().map(|i| Choice::Mode(rules.rooms[*i].text.clone())).collect();
                    let source = Some(ctx.source.obj.id);
                    let picked = g.ask(io, p, Question::Choose(Wanted::Ability), source, choices, 1, 1)?;
                    next[picked.first().copied().unwrap_or(0)]
                }
            };
            g.card_mut(dungeon).marks.room = Some(room);
            g.note(Kind::Other, |s| s.player(p).verb("enters").text(format!(" {}", rules.rooms[room].name)));
            let card = g.snap(dungeon);
            let number = i32::try_from(room).unwrap_or(0);
            let cause = Cause { player: Some(p), amount: number, ..Cause::default() };
            g.happen_watched(TriggerType::RoomEntered, cause.with(Key::Card, [Thing::Card(card)]));
            g.player_mut(p).ventured += 1;
        }
        Ok(())
    }
}

impl Act for TakeInitiative {
    fn run(&self, g: &mut Game, _: Io<'_, '_>, ctx: &mut Ctx, steps: &[Step]) -> Result<(), Stop> {
        for p in g.defined_players(&self.who, ctx, steps) {
            g.take_initiative(p);
        }
        Ok(())
    }
}

impl Game {
    fn dungeon_of(&self, p: PlayerId) -> Option<CardId> {
        self.player(p).command.iter().copied().find(|id| self.card(*id).rules.is(CoreType::Dungeon))
    }

    fn in_last_room(&self, id: CardId) -> bool {
        let card = self.card(id);
        card.marks.room.is_some_and(|r| card.rules.rooms[r].next.is_empty())
    }

    /// Java: `GameAction.completeDungeon`.
    fn complete_dungeon(&mut self, p: PlayerId, id: CardId) {
        let card = self.snap(id);
        self.note(Kind::Other, |s| s.player(p).verb("completes").t(" ").named(id, &card.rules.name));
        self.player_mut(p).command.retain(|c| *c != id);
        self.player_mut(p).completed.push(Arc::clone(&card));
        let gone = self.card_mut(id);
        gone.zone = Zone::Nowhere;
        gone.stay += 1;
        self.player_event(TriggerType::DungeonCompleted, p, 0, None);
    }

    /// CR 704.5t. Java: `GameAction.stateBasedAction_Dungeon`.
    pub(crate) fn complete_dungeons(&mut self) -> bool {
        let mut changed = false;
        for p in self.alive() {
            let Some(id) = self.dungeon_of(p).filter(|id| self.in_last_room(*id)) else { continue };
            let busy = self.stack.iter().any(|s| s.trigger.is_some() && s.ctx.source.obj.id == id)
                || self.pending.iter().any(|t| t.ctx.source.obj.id == id)
                // one of its rooms has just been entered
                || self.waiting.iter().any(|w| {
                    let mut cards = w.cause.under(Key::Card);
                    cards.any(|t| matches!(t, Thing::Card(c) if c.obj.id == id))
                });
            if !busy {
                self.complete_dungeon(p, id);
                changed = true;
            }
        }
        if changed {
            self.refresh();
        }
        changed
    }

    /// Java: `GameAction.takeInitiative`.
    pub(crate) fn take_initiative(&mut self, p: PlayerId) {
        let Some(rules) = RULES.get() else { return };
        if self.initiative != Some(p) {
            self.pass_initiative(p, Arc::clone(rules));
            self.initiative = Some(p);
        }
        self.note(Kind::Game, |s| s.player(p).verb("takes").t(" the initiative"));
        self.player_event(TriggerType::TakesInitiative, p, 0, None);
    }

    /// CR 725.4: if who has the initiative leaves, the active player takes it, or else the next one.
    pub(crate) fn replace_lost_initiative(&mut self) {
        if let Some(p) = self.initiative.filter(|p| self.player(*p).lost) {
            let next = if self.active == p { self.next_player(p) } else { self.active };
            if !self.player(next).lost {
                self.take_initiative(next);
            }
        }
    }

    /// The dungeons this player has completed.
    pub(crate) fn completed_dungeons(&self, p: PlayerId) -> &[Arc<crate::state::Snap>] {
        &self.player(p).completed
    }
}
