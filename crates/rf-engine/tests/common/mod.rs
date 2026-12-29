//! Sets up positions from card scripts and plays them from a list of moves.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

use rf_cards::compile::compile;
use rf_cards::script::RawCard;
use rf_cards::types::TypeLists;
use rf_engine::decide::{Refusal, Then};
use rf_engine::lower::lower;
use rf_engine::rules::{CardRules, Zone};
use rf_engine::state::{Attack, CardId, Target};
use rf_engine::{Agent, Choice, Decision, Game, Outcome, PlayerId, Question};

const TYPES: &str = "[BasicTypes]\nForest\nMountain\nIsland\nPlains\nSwamp\n[LandTypes]\nGate\nUrza's\nMine\nPower-Plant\nTower\n\
    [EnchantmentTypes]\nAura\nRoom\nSaga\nRole\nCurse\n[SpellTypes]\nArcane\nLesson\nAdventure\nOmen\n[ArtifactTypes]\nAttraction\nContraption\nEquipment\nBook\nFood\nTreasure\nPowerstone\nIncubator\nCommunicator\nVehicle\nSpacecraft\n\
    [CreatureTypes]\nBat\nCleric\nRigger\nRogue\nWarrior\nFrog\nHorror\nPhyrexian\nDemon\nWerewolf\nGoblin\nElf\nZombie\nBear\nBeast\nDinosaur\nWall\nBird\nTreefolk\nScarecrow\nGiant\nFaerie\nWizard\nHuman\nKnight\nDragon\nCat\nSamurai\nElemental\n\
    Skeleton\nTroll\nShaman\nDetective\nOtter\nAlly\nKithkin\nAngel\nSpirit\nWraith\nKor\nNomad\nSoldier\nMount\nBeaver\nFox\nPilot\nDwarf\nLizard\nLammasu\nImp\nSiren\nMerfolk\nSalamander\nSliver\nArtificer\nFlagbearer\nCyclops\nEfreet\nVampire\nMinotaur\nInsect\nMutant\nWolf\nAvatar\nDog\nEldrazi\nFungus\nGargoyle\nAdvisor\nNoble\nDauthi\nKraken\nLeviathan\nOctopus\nSerpent\nGamma\nNightmare\nScientist\nHalfling\nMinion\nPegasus\nCitizen\nConstruct\nApe\nHomunculus\nTime\nVarmint\nBoar\nDevil\nMoonfolk\nWarlock\nBorg\nSpecter\nEye\nOgre\nSpider\nKavu\nOyster\nRebel\nHorse\nIllusion\nBerserker\nCentaur\nAssassin\nHydra\nMonger\nOctopus\nOrc\nPirate\nShark\nSymbiote\nUnicorn\nVillain\nDryad\nGoat\nKraken\nMercenary\nPhoenix\nSnake\nNinja\nOoze\nThopter\nTurtle\nRobot\nSphinx\nGolem\nBarbarian\nIncarnation\nMyr\nDruid\nAssembly-Worker\nCockatrice\nMouse\nShapeshifter\nSpike\nLhurgoyf\nDjinn\nElder\nBeholder\nWurm\nMonk\nScout\nGod\nHippogriff\nProcessor\nSorcerer\nSerpent\nTime Lord\nDoctor\nArcher\nCyberman\nGenasi\nDrake\nCrocodile\nRat\nScorpion\nTiefling\nTrilobite\nSurvivor\nNephilim\nElephant\nVedalken\nClown\nStarfish\nMite\nGlimmer\nLeech\nOx\nPlant\nRhino\nSquid\nFractal\nGuest\nElk\nHero\nOuphe\nArchon\nPerformer\nHellion\nHippo\nGamer\nBeeble\nEmployee\nSquirrel\nAlien\nChimera\nOrgg\nAstartes\nDemigod\n[PlanarTypes]\nDominaria\nZendikar\nWildfire\nAlara\nKandoka\nCapenna\nApalapucia\n[WalkerTypes]\nNissa\nBolas\nJace\nKaito\n[BattleTypes]\nSiege\n";

/// Every card the tests use, as Forge scripts them.
const CARDS: [&str; 28] = [
    include_str!("given.txt"),
    include_str!("last.txt"),
    include_str!("cards.txt"),
    include_str!("battles.txt"),
    include_str!("blocking.txt"),
    include_str!("costs.txt"),
    include_str!("crew.txt"),
    include_str!("dungeons.txt"),
    include_str!("lasting.txt"),
    include_str!("layers.txt"),
    include_str!("longtail.txt"),
    include_str!("mana.txt"),
    include_str!("mechanics.txt"),
    include_str!("outside.txt"),
    include_str!("batch2.txt"),
    include_str!("share.txt"),
    include_str!("seldom.txt"),
    include_str!("rest.txt"),
    include_str!("watchers.txt"),
    include_str!("tail.txt"),
    include_str!("pieces.txt"),
    include_str!("refused.txt"),
    include_str!("helpers.txt"),
    include_str!("planes.txt"),
    include_str!("recorded.txt"),
    include_str!("mistakes.txt"),
    include_str!("five.txt"),
    include_str!("newer.txt"),
];

pub const ME: PlayerId = PlayerId(0);
pub const YOU: PlayerId = PlayerId(1);
/// Only in positions made with [`Position::with_players`].
pub const THIRD: PlayerId = PlayerId(2);

/// A library of these test cards only.
#[allow(dead_code)]
pub fn library(names: &[&str]) -> rf_engine::library::Library {
    let types = TypeLists::parse(TYPES);
    let entry = |name: &&str| {
        let first = format!("Name:{name}");
        let script = CARDS.iter().flat_map(|c| c.split("\n\n")).find(|s| s.trim().lines().next() == Some(&first));
        let (raw, problems) = RawCard::parse(script.unwrap_or_else(|| panic!("no test card {name}")));
        let (card, _) = compile(&raw, &types, |_| None);
        rf_cards::db::Entry { path: std::path::PathBuf::new(), raw, card, problems, printed: Default::default() }
    };
    let entries = names.iter().map(entry).collect();
    rf_engine::library::Library::of(rf_cards::db::CardDb::of(entries, types.clone()), Default::default())
}

pub fn rules(name: &str) -> Arc<CardRules> {
    let script = CARDS
        .iter()
        .flat_map(|c| c.split("\n\n"))
        .find(|s| s.trim().lines().next() == Some(&format!("Name:{name}")))
        .unwrap_or_else(|| panic!("no test card {name}"));
    let types = TypeLists::parse(TYPES);
    let (raw, problems) = RawCard::parse(script);
    assert!(problems.is_empty(), "{name}: {problems:?}");
    let (card, problems) = compile(&raw, &types, |_| None);
    assert!(problems.is_empty(), "{name}: {problems:?}");
    let token = |script: &str| {
        if let Some(name) = script.strip_prefix(rf_engine::lower::CARD) {
            // most cards have no rebalanced version
            let there = |line: &str| line.strip_prefix("Name:") == Some(name);
            if name.starts_with("A-") && !CARDS.iter().flat_map(|c| c.lines()).any(there) {
                return Err(format!("token {script}"));
            }
            return Ok(rules(name));
        }
        Ok(rules(match script {
            "b_1_1_bat_flying" | "u_1_1_faerie_flying" => "Bat Token",
            "w_1_1_cat_lifelink" => "Cat Token",
            "wu_2_2_detective" => "Detective Token",
            "r_1_1_goblin"
            | "r_1_1_devil_burn"
            | "u_1_1_fish"
            | "r_3_3_ogre"
            | "g_1_1_saproling"
            | "w_1_1_soldier"
            | "w_1_1_spirit_flying"
            | "w_1_1_ally"
            | "w_1_1_warrior"
            | "b_1_1_rat"
            | "u_1_1_bird_flying"
            | "u_4_3_salamander_warrior"
            | "wasp"
            | "c_5_5_a_djinn_flying" => "Goblin Token",
            "r_1_1_elemental" => "Elemental Token",
            "g_3_3_beast" => "Beast Token",
            "w_2_2_knight_vigilance" | "w_2_2_knight" => "Knight Token",
            "w_2_2_soldier" => "Soldier Token",
            "c_a_gold_sac" => "Gold Token",
            "g_2_1_spider_reach" => "Spider Token",
            "rg_4_4_beast_trample" => "Beast Token",
            "gu_0_0_fractal" => "Fractal Token",
            "cordyceps_infected" => "Cordyceps Infected",
            "b_2_2_zombie" => "Zombie Token",
            "g_2_2_wolf" => "Wolf Token",
            "b_5_5_demon_flying" => "Goblin Token",
            "r_2_2_rebel" => "Rebel Token",
            "c_3_3_a_phyrexian_golem"
            | "r_3_1_a_construct_haste"
            | "g_x_x_phyrexian_wurm_trample_toxic"
            | "c_x_x_a_horror"
            | "u_3_3_illusion_villain"
            | "plaguebearer_of_nurgle" => "Phyrexian Golem Token",
            "g_x_x_die" => "Die Token",
            "u_0_1_starfish" => "Starfish Token",
            "w_1_1_a_clown_robot" => "Clown Robot Token",
            "c_a_food_sac" => "Food Token",
            "incubator_c_0_0_a_phyrexian" => "Incubator Token",
            "volos_journal" => "Volo's Journal",
            "undercity" => "Undercity",
            "dungeon_of_the_mad_mage" => "Dungeon of the Mad Mage",
            "lost_mine_of_phandelver" => "Lost Mine of Phandelver",
            "tomb_of_annihilation" => "Tomb of Annihilation",
            "g_4_4_beast_trample" => "Beast Token",
            "rw_2_2_dinosaur_cat" => "Dinosaur Cat Token",
            "w_1_1_cat" | "w_1_1_cat_soldier_vigilance" => "Cat Token",
            "g_x_x_fungus_dinosaur" => "Fungus Dinosaur Token",
            "c_a_treasure_sac" => "Treasure Token",
            "c_3_3_a_robot" => "Robot Token",
            "c_a_map_sac_explore" => "Map Token",
            "ur_1_1_otter_prowess" => "Otter Token",
            "c_a_mutagen_sac" => "Mutagen Token",
            "c_a_clue_draw" => "Clue Token",
            "role_wicked" => "Wicked",
            // tokens in `pieces.txt` are named after their scripts
            other => other,
        }))
    };
    Arc::new(lower(&card, &types, &token).unwrap_or_else(|m| panic!("{name}: {m:?}")))
}

/// Follows a list of moves such as `cast Shock` or `attack Bear`, and otherwise does as little
/// as possible. A move waits until it is offered. Anything else on the list answers the question
/// that comes after a move; the engine does not ask when there is only one answer.
/// Everything that each player could do at some time.
pub type Offered = Rc<RefCell<BTreeSet<(PlayerId, String)>>>;

/// When a player gives up, as a look at the game.
pub type When = Rc<RefCell<Option<Box<dyn Fn(&Game) -> bool>>>>;

struct Scripted(PlayerId, Rc<RefCell<VecDeque<String>>>, Option<Told>, Rc<RefCell<Vec<String>>>, Offered, When);

/// Who was told what about an attack or blocks that are not allowed.
pub type Told = Rc<RefCell<Vec<(PlayerId, String)>>>;

/// Declares no attack, or no block for one creature, and goes on to the next move.
const NO_FIGHT: &str = "stay back";

const WAITS: [&str; 6] = ["respond", "main1", "declareattackers", "declareblockers", "main2", "end"];

fn is_move(text: &str) -> bool {
    // `then ...` waits for a question that is not asked right after a move
    let verbs = ["cast ", "use ", "mana ", "play ", "attack ", "special ", "then "];
    text == NO_FIGHT || WAITS.contains(&text) || verbs.iter().any(|v| text.starts_with(v)) || text.contains(" blocks ")
}

fn describe(g: &Game, c: &Choice) -> String {
    match c {
        Choice::Pass => "pass".to_owned(),
        Choice::PlayLand(id) => format!("play {}", g.name(*id)),
        Choice::Cast(id) => format!("cast {}", g.name(*id)),
        Choice::PlayLandAs(id, way) => format!("play {}", g.as_face(*id, way.face).rules.name),
        Choice::CastAs(id, way) => {
            let rules = &g.as_face(*id, way.face).rules;
            match way.alt {
                Some(i) => format!("cast {} with {:?}", rules.name, rules.ways[i].alt),
                None => format!("cast {}", rules.name),
            }
        }
        Choice::Special(id, kind) => format!("special {kind:?} {}", g.card(*id).whole.name),
        Choice::Activate(id, _) => format!("use {}", g.name(*id)),
        // with the place of the ability, as a land can have several
        Choice::MakeMana(id, i) => format!("mana {i} {}", g.name(*id)),
        Choice::Card(id) => g.name(*id).to_owned(),
        Choice::Player(p) => g.player(*p).name.clone(),
        Choice::Attack(id, Target::Player(THIRD)) => format!("attack {} at third", g.name(*id)),
        Choice::Attack(id, Target::Player(_)) => format!("attack {}", g.name(*id)),
        Choice::Attack(id, to) => format!("attack {} at {}", g.name(*id), g.target_name(*to)),
        Choice::Number(n) => n.to_string(),
        Choice::Ability { text: t, .. }
        | Choice::Text(t)
        | Choice::Mode(t)
        | Choice::Trigger { text: t, .. }
        | Choice::Replacement { text: t, .. } => t.clone(),
        Choice::Yes => "yes".to_owned(),
        Choice::No => "no".to_owned(),
    }
}

impl Agent for Scripted {
    /// Only ever asked about the seat's own player, whoever decides for them.
    fn concedes(&mut self, g: &Game, p: PlayerId) -> bool {
        assert_eq!(p, self.0, "the agent of another seat was asked");
        self.5.borrow().as_ref().is_some_and(|when| when(g))
    }

    /// Also there if passing is all that can be done, when nobody asks for a decision.
    fn has_priority(&mut self, g: &Game, p: PlayerId, choices: &[Choice]) -> bool {
        self.4.borrow_mut().extend(choices.iter().map(|c| (p, describe(g, c))));
        if let Some(combat) = &g.combat {
            let blocked = |a: &Attack| if a.blocked { " blocked" } else { "" };
            let by = |a: &Attack| a.blockers.iter().map(|b| g.name(b.id)).collect::<Vec<_>>().join(", ");
            let fights = combat.attacks.iter().map(|a| format!("{}{} [{}]", g.name(a.attacker.id), blocked(a), by(a)));
            let fights = format!("{:?}: {}", g.phase, fights.collect::<Vec<_>>().join("; "));
            if self.3.borrow().last() != Some(&fights) {
                self.3.borrow_mut().push(fights);
            }
        }
        false
    }

    fn refused(&mut self, g: &Game, why: &Refusal) -> Then {
        self.2.iter().for_each(|told| told.borrow_mut().push((self.0, why.text(g))));
        if self.2.is_some() { Then::AskAgain } else { Then::Change }
    }

    fn offer_mana(&self) -> bool {
        self.1.borrow().front().is_some_and(|m| m.starts_with("mana "))
    }

    fn settles_triggers(&self, _: &Game, _: PlayerId) -> bool {
        !JAVA_AI.with(Cell::get)
    }

    fn die(&mut self, _: &Game, _: i32) -> Option<i32> {
        DICE.with(|q| q.borrow_mut().pop_front())
    }

    fn planar_die(&mut self, _: &Game, _: PlayerId) -> Option<usize> {
        PLANAR.with(|q| q.borrow_mut().pop_front())
    }

    fn decide(&mut self, g: &Game, d: &Decision) -> Vec<usize> {
        if let Some(about) = &d.about {
            ABOUT.with(|a| a.borrow_mut().push(about.clone()));
        }
        let mut moves = self.1.borrow_mut();
        if matches!(d.question, Question::Priority | Question::Attack | Question::Block(_)) {
            while moves.front().is_some_and(|m| !is_move(m)) {
                moves.pop_front();
            }
        }
        let fight = matches!(d.question, Question::Attack | Question::Block(_));
        if fight && moves.front().is_some_and(|m| m == NO_FIGHT) {
            moves.pop_front();
            return Vec::new();
        }
        if d.question == Question::Priority {
            // `main2`, `end`, ... wait for that phase; `respond` waits for something to respond to
            if let Some(next) = moves.front() {
                let phase = format!("{:?}", g.phase).to_lowercase();
                if *next == phase || next == "respond" && !g.stack.is_empty() {
                    moves.pop_front();
                }
            }
        }
        if moves.front().is_some_and(|m| m == "nothing") {
            moves.pop_front();
            return Vec::new();
        }
        let mut picked = Vec::new();
        while picked.len() < d.max {
            let Some(next) = moves.front() else { break };
            let wanted = match d.question {
                Question::Block(id) => next.strip_prefix(&format!("{} blocks ", g.name(id))).unwrap_or(""),
                _ => next.strip_prefix("then ").unwrap_or(next),
            };
            // `Shock #1` is the second one, and `use Nicol Bolas, Planeswalker #1` the second ability that can be used
            let (name, skip) = match wanted.rsplit_once(" #").map(|(name, n)| (name, n.parse())) {
                Some((name, Ok(n))) => (name, n),
                _ => (wanted, 0),
            };
            let mut fits = (0..d.choices.len()).filter(|i| !picked.contains(i) && describe(g, &d.choices[*i]) == name);
            let found = fits.nth(skip);
            let Some(i) = found else { break };
            moves.pop_front();
            picked.push(i);
        }
        for i in 0..d.choices.len() {
            if picked.len() < d.min && !picked.contains(&i) {
                picked.push(i);
            }
        }
        picked
    }
}

thread_local! {
    /// Whether the players are told that they are Forge's AI, which Java's code does some things differently for.
    static JAVA_AI: Cell<bool> = const { Cell::new(false) };
}

/// From now on the players in this test act as Forge's AI does where Java's code makes a difference.
#[allow(dead_code)]
pub fn like_forge_ai() {
    JAVA_AI.with(|a| a.set(true));
}

thread_local! {
    /// Which sides the planar die shows next, 0 to 5. The planeswalker symbol is 0, the chaos symbol 1.
    pub static PLANAR: RefCell<VecDeque<usize>> = const { RefCell::new(VecDeque::new()) };
}

thread_local! {
    static DICE: RefCell<VecDeque<i32>> = const { RefCell::new(VecDeque::new()) };
}

/// Makes the next dice show these numbers, one after the other.
#[allow(dead_code)]
pub fn dice(results: &[i32]) {
    DICE.with(|q| *q.borrow_mut() = results.iter().copied().collect());
}

/// Makes the planar die show these sides, one after the other.
#[allow(dead_code)]
pub fn planar_rolls(sides: &[usize]) {
    PLANAR.with(|q| *q.borrow_mut() = sides.iter().copied().collect());
}

thread_local! {
    /// What the questions that came with words said they were about.
    pub static ABOUT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

pub struct Position {
    pub game: Game,
    /// What they were told about attacks and blocks that are not allowed, if they want to be asked again.
    pub told: Option<Told>,
    moves: Vec<Rc<RefCell<VecDeque<String>>>>,
    /// Who was fighting each time that changed and somebody had priority.
    pub fights: Rc<RefCell<Vec<String>>>,
    pub offered: Offered,
    gives_up: Vec<When>,
    /// Play from the very beginning, with what is done before the first turn.
    pub from_start: bool,
}

impl Position {
    /// Both players have ten lands' worth of library and nothing else. It is about to be my turn.
    pub fn new() -> Self {
        Self::with_players(2)
    }

    pub fn with_players(n: usize) -> Self {
        let names = ["me", "you", "third", "fourth"].into_iter().take(n);
        let decks = names.map(|name| (name.to_owned(), vec![rules("Forest"); 10])).collect();
        Self {
            game: Game::new(library(&[]), decks, 1, true),
            told: None,
            moves: (0..n).map(|_| Rc::default()).collect(),
            fights: Rc::default(),
            offered: Rc::default(),
            gives_up: (0..n).map(|_| Rc::default()).collect(),
            from_start: false,
        }
    }

    pub fn put(&mut self, p: PlayerId, zone: Zone, names: &[&str]) -> Vec<CardId> {
        names.iter().map(|n| self.game.place(rules(n), p, zone)).collect()
    }

    pub fn field(&mut self, p: PlayerId, names: &[&str]) -> Vec<CardId> {
        self.put(p, Zone::Battlefield, names)
    }

    pub fn hand(&mut self, p: PlayerId, names: &[&str]) -> Vec<CardId> {
        self.put(p, Zone::Hand, names)
    }

    pub fn moves(&mut self, p: PlayerId, moves: &[&str]) {
        self.moves[usize::from(p.0)].borrow_mut().extend(moves.iter().map(|m| (*m).to_owned()));
    }

    /// From now on `p` concedes as soon as `when` is true of the game.
    #[allow(dead_code)]
    pub fn concedes_when(&mut self, p: PlayerId, when: impl Fn(&Game) -> bool + 'static) {
        *self.gives_up[usize::from(p.0)].borrow_mut() = Some(Box::new(when));
    }

    /// Plays this many more turns. Every move must have been used by then.
    pub fn run(&mut self, turns: u32) -> Outcome {
        let mut agents: Vec<Box<dyn Agent>> = self
            .moves
            .iter()
            .zip(0..)
            .map(|(m, p)| {
                Box::new(Scripted(
                    PlayerId(p),
                    Rc::clone(m),
                    self.told.clone(),
                    Rc::clone(&self.fights),
                    Rc::clone(&self.offered),
                    Rc::clone(&self.gives_up[usize::from(p)]),
                )) as Box<dyn Agent>
            })
            .collect();
        let until = self.game.turn + turns;
        let shown = std::env::var_os("FORGE_SHOWN");
        if shown.is_some() {
            rf_engine::seen::start();
        }
        let played = if std::mem::take(&mut self.from_start) {
            self.game.play(&mut agents, until)
        } else {
            self.game.resume(&mut agents, until)
        };
        let outcome = played.unwrap_or_else(|e| panic!("{e:?}\n{}", self.log()));
        self.game.check().unwrap_or_else(|e| panic!("{e}\n{}", self.log()));
        for m in &self.moves {
            assert!(!m.borrow().iter().any(|m| is_move(m)), "never happened: {:?}\n{}", m.borrow(), self.log());
        }
        self.moves.iter().for_each(|m| m.borrow_mut().clear());
        // what is at work in tests counts for `rf proven` too
        if let Some(file) = shown {
            let all: String = rf_engine::seen::all().iter().map(|block| format!("{block}\n")).collect();
            let file = std::fs::OpenOptions::new().create(true).append(true).open(file);
            file.and_then(|mut f| std::io::Write::write_all(&mut f, all.as_bytes())).expect("FORGE_SHOWN");
        }
        outcome
    }

    pub fn log(&self) -> String {
        let lines: Vec<String> = self.game.log.iter().flatten().map(rf_engine::log::Entry::line).collect();
        lines.join("\n")
    }

    pub fn life(&self, p: PlayerId) -> i32 {
        self.game.player(p).life
    }

    pub fn zone(&self, id: CardId) -> Zone {
        self.game.card(id).zone
    }

    /// Names of the permanents a player controls, sorted.
    pub fn board(&self, p: PlayerId) -> Vec<&str> {
        let own = self.game.battlefield.iter().filter(|id| self.game.card(**id).controller == p);
        let mut names: Vec<_> = own.map(|id| self.game.name(*id)).collect();
        names.sort_unstable();
        names
    }
}
