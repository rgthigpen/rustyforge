//! Compares which attacks and blocks are allowed with what Forge says, on boards that nobody played.
//!
//! `tools/lockstep/Combats.java` sets up small random boards full of cards that force, forbid, limit or tax attacks
//! and blocks, tries declarations and writes down which of them a person could make. This sets up the same boards.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::process::ExitCode;
use std::{fs, io};

use forge_engine::Library;
use forge_engine::decide::Refusal;
use forge_engine::rules::{Phase, Zone};
use forge_engine::state::{Attack, CardId, Combat, Game, PlayerId, Target};

/// What is different in a position, with the names of the cards that are there.
struct Found {
    position: String,
    cards: Vec<String>,
    what: String,
}

#[derive(Default)]
struct Total {
    positions: usize,
    /// Those that cannot be set up here, or look different already.
    skipped: BTreeMap<String, usize>,
    single: usize,
    /// How often the answer would be another one if what a creature has to block came in the opposite order. Java
    /// has that order from a `HashMap` with timestamps. It is written down, so these are compared like the others.
    arbitrary: usize,
    /// Declarations of Forge's AI that end the same: those that a person could make, and the others.
    by_ai: [usize; 2],
    /// What went wrong in Java.
    broken: BTreeMap<String, usize>,
    /// Those that were left out because something has to be paid.
    paid: usize,
    /// Positions where Java refuses all blocks that were tried.
    stuck: usize,
    attacks: [usize; 2],
    blocks: [usize; 2],
    found: BTreeMap<&'static str, Vec<Found>>,
}

/// What Forge's AI declared for a player, whether a person could have, and what becomes of it here.
struct Settled {
    player: PlayerId,
    declared: String,
    legal: bool,
    here: Vec<(CardId, CardId)>,
}

/// A position as it is read line by line.
struct Board {
    game: Game,
    ids: HashMap<String, CardId>,
    names: Vec<String>,
    position: String,
    /// Who blocks.
    you: PlayerId,
    settled: Vec<Settled>,
    /// Whether Java allows any of the blocks that were tried.
    possible: bool,
    /// Why nothing more of it is compared.
    broken: Option<String>,
}

const ME: PlayerId = PlayerId(0);

impl Board {
    fn new(library: &Library, position: &str, players: usize) -> Self {
        let decks = (0..players).map(|i| (format!("p{i}"), Vec::new())).collect();
        let mut game = Game::new(library.clone(), decks, 1, false);
        (game.active, game.phase) = (ME, Phase::DeclareAttackers);
        let position = position.to_owned();
        Self {
            game,
            ids: HashMap::new(),
            names: Vec::new(),
            position,
            you: PlayerId(1),
            settled: Vec::new(),
            possible: false,
            broken: None,
        }
    }

    fn card(&self, id: &str) -> Option<CardId> {
        self.ids.get(id).copied()
    }

    fn whom(&self, t: &str) -> Option<Target> {
        match t.strip_prefix('p') {
            Some(n) => Some(Target::Player(PlayerId(n.parse().ok()?))),
            None => Some(Target::Card(self.game.obj(self.card(t)?))),
        }
    }

    fn attacks(&self, list: &str) -> Option<Vec<(CardId, Target)>> {
        let attack = |a: &str| a.split_once('>').and_then(|(a, d)| Some((self.card(a)?, self.whom(d)?)));
        list.split(',').filter(|a| !a.is_empty()).map(attack).collect()
    }

    /// Pairs of a blocker and an attacker.
    fn blocks(&self, list: &str) -> Option<Vec<(CardId, CardId)>> {
        let block = |b: &str| b.split_once('<').and_then(|(a, b)| Some((self.card(b)?, self.card(a)?)));
        list.split(',').filter(|b| !b.is_empty()).map(block).collect()
    }

    fn told(&self, list: &str) -> String {
        let name = |id: &str| self.card(id).map_or_else(|| id.to_owned(), |c| format!("{}({id})", self.game.name(c)));
        let pair = |p: &str| match (p.split_once('>'), p.split_once('<')) {
            (Some((a, d)), _) => format!("{} > {}", name(a), name(d)),
            (_, Some((a, b))) => format!("{} < {}", name(a), name(b)),
            _ => p.to_owned(),
        };
        format!("[{}]", list.split(',').filter(|p| !p.is_empty()).map(pair).collect::<Vec<_>>().join(", "))
    }

    /// Turns around the order of what each creature has to block.
    fn turn_orders(&mut self) {
        for id in self.ids.values() {
            self.game.card_mut(*id).marks.must_block.reverse();
        }
    }

    /// Checks that everything looks the same before anything is declared.
    fn look(&mut self, lines: &[Vec<&str>]) {
        self.game.refresh();
        for l in lines.iter().filter(|l| l[0] == "card") {
            let Some(id) = self.card(l[1]) else { continue };
            // a new controller has it since this turn, unless Forge says otherwise
            self.game.card_mut(id).settled = l[5] == "ready";
            let c = self.game.card(id);
            let here = if c.rules.is(forge_cards::CoreType::Creature) {
                format!("{}/{}", c.now.power, c.now.toughness)
            } else {
                "-".to_owned()
            };
            if here != l[7] {
                self.broken = Some(format!("{} is {} in Java and {here} here", l[2], l[7]));
                return;
            }
        }
    }
}

impl Total {
    fn note(&mut self, kind: &'static str, board: &Board, what: String) {
        let found = Found { position: board.position.clone(), cards: board.names.clone(), what };
        self.found.entry(kind).or_default().push(found);
    }

    fn line(&mut self, board: &mut Board, l: &[&str]) {
        let you = board.you;
        match l[0] {
            "mayattack" => {
                let mut here: Vec<_> = board.game.may_attack(ME);
                for (a, t) in board.attacks(l[1]).unwrap_or_default() {
                    match here.iter().position(|h| *h == (a, t)) {
                        Some(i) => {
                            here.remove(i);
                            self.single += 1;
                        }
                        None => {
                            let text = format!("{} > {}", board.game.name(a), board.game.target_name(t));
                            self.note("a single attack that only Java allows", board, text);
                        }
                    }
                }
                for (a, t) in here {
                    let text = format!("{} > {}", board.game.name(a), board.game.target_name(t));
                    self.note("a single attack that only we allow", board, text);
                }
            }
            "attack" => {
                let Some(attacks) = board.attacks(l[1]) else { return };
                let (allowed, refusal) = board.game.allowed_attack(ME, &attacks);
                if let Some(why) = board.game.allowed_attack(ME, &allowed).1 {
                    let text = format!("{}: {}", board.told(l[1]), why.text(&board.game));
                    self.note("an attack that is still wrong after we changed it", board, text);
                }
                self.judge(board, true, l, refusal);
            }
            "fight" => {
                let Some(attacks) = board.attacks(l[1]) else { return };
                let attack = |(i, (id, defender)): (usize, &(CardId, Target))| Attack {
                    attacker: board.game.obj(*id),
                    defender: *defender,
                    band: i,
                    blocked: false,
                    blockers: Vec::new(),
                };
                let attacks = attacks.iter().enumerate().map(attack).collect();
                for id in l[2].split(',').filter_map(|id| board.card(id)).collect::<Vec<_>>() {
                    board.game.card_mut(id).tapped = true;
                }
                if let Some(Target::Player(p)) = board.whom(l[3]) {
                    board.you = p;
                }
                board.game.combat = Some(Combat { attacks, ..Combat::default() });
                board.game.phase = Phase::DeclareBlockers;
                board.game.refresh();
            }
            "must" => {
                let (Some(blocker), Some(attacker)) = (board.card(l[1]), board.card(l[2])) else { return };
                let attacker = board.game.obj(attacker);
                board.game.card_mut(blocker).marks.must_block.push((attacker, false));
            }
            "mayblock" => {
                let game = &board.game;
                let own = game.battlefield.iter().copied().filter(|id| game.card(*id).controller == you);
                let all = game.combat.iter().flat_map(|c| c.attacks.iter().map(move |a| (c, a)));
                let attacked = all.filter(|(c, a)| game.defends(you, c, a)).map(|(_, a)| a);
                let attackers: Vec<_> = attacked.map(|a| a.attacker.id).collect();
                let both = own.flat_map(|b| attackers.iter().map(move |a| (b, *a)));
                let mut here: Vec<_> = both.filter(|(b, a)| game.can_block(*b, *a)).collect();
                for (b, a) in board.blocks(l[1]).unwrap_or_default() {
                    match here.iter().position(|h| *h == (b, a)) {
                        Some(i) => {
                            here.remove(i);
                            self.single += 1;
                        }
                        None => {
                            let text = format!("{} < {}", board.game.name(a), board.game.name(b));
                            self.note("a single block that only Java allows", board, text);
                        }
                    }
                }
                for (b, a) in here {
                    let text = format!("{} < {}", board.game.name(a), board.game.name(b));
                    self.note("a single block that only we allow", board, text);
                }
            }
            "block" => {
                let Some(blocks) = board.blocks(l[1]) else { return };
                let refusal = board.game.refuses_blocks(you, &blocks);
                board.turn_orders();
                self.arbitrary += usize::from(board.game.refuses_blocks(you, &blocks).is_some() != refusal.is_some());
                board.turn_orders();
                let changed = board.game.changes_blocks(you, &blocks);
                let fine = if refusal.is_some() { matches!(changed, Some((_, true))) } else { changed.is_none() };
                if board.possible && !fine {
                    self.note("blocks that we change to wrong ones", board, board.told(l[1]));
                }
                self.judge(board, false, l, refusal);
            }
            "broken" => *self.broken.entry(l[1].to_owned()).or_default() += 1,
            "aiblock" => {
                let (Some(Target::Player(p)), Some(blocks)) = (board.whom(l[1]), board.blocks(l[2])) else { return };
                // these are paid for, or not
                if blocks.iter().any(|(b, a)| board.game.costs_to_block(*b, *a)) {
                    self.paid += 1;
                    return;
                }
                let why = board.game.refuses_blocks(p, &blocks).map(|why| why.text(&board.game));
                let legal = l[3] == "legal";
                if legal == why.is_some() {
                    let text = format!("{}: {}", board.told(l[2]), why.as_deref().unwrap_or("nothing wrong"));
                    self.note("blocks of Forge's AI that are judged differently", board, text);
                    return;
                }
                let mut here = board.game.blocks_after(p, &blocks, legal);
                here.sort_unstable();
                board.settled.push(Settled { player: p, declared: l[2].to_owned(), legal, here });
            }
            "ends" => {
                let (Some(Target::Player(p)), Some(mut java)) = (board.whom(l[1]), board.blocks(l[2])) else { return };
                let Some(i) = board.settled.iter().position(|s| s.player == p) else { return };
                let Settled { declared, legal, here, .. } = board.settled.remove(i);
                java.sort_unstable();
                if java == here {
                    self.by_ai[usize::from(!legal)] += 1;
                    return;
                }
                let pair = |(b, a): &(CardId, CardId)| format!("{} < {}", board.game.name(*a), board.game.name(*b));
                let here: Vec<_> = here.iter().map(pair).collect();
                let text = format!("{} becomes {} in Java and {here:?} here", board.told(&declared), board.told(l[2]));
                self.note("blocks of Forge's AI that end differently", board, text);
            }
            _ => {}
        }
    }

    fn judge(&mut self, board: &Board, attack: bool, l: &[&str], refusal: Option<Refusal>) {
        let count = if attack { &mut self.attacks } else { &mut self.blocks };
        let java = l[2] == "yes";
        if java == refusal.is_none() {
            count[usize::from(!java)] += 1;
            return;
        }
        let told = board.told(l[1]);
        let why = refusal.map(|why| why.text(&board.game));
        match (attack, why) {
            (true, Some(why)) => self.note("an attack that only Java accepts", board, format!("{told}: {why}")),
            (true, None) => self.note("an attack that only we accept", board, told),
            (false, Some(why)) => self.note("blocks that only Java accepts", board, format!("{told}: {why}")),
            (false, None) => {
                let java = l.get(3).copied().unwrap_or_default();
                self.note("blocks that only we accept", board, format!("{told}: Java says {java}"));
            }
        }
    }

    fn position(&mut self, library: &Library, lines: &[Vec<&str>]) {
        let first = &lines[0];
        let mut board = Board::new(library, first[1], first[2].parse().unwrap_or(2));
        for l in lines.iter().filter(|l| l[0] == "card") {
            let owner = PlayerId(l[3][1..].parse().unwrap_or(0));
            let Ok(rules) = library.find(l[2]) else {
                *self.skipped.entry(format!("{} cannot be played here", l[2])).or_default() += 1;
                return;
            };
            let id = board.game.place(rules, owner, Zone::Battlefield);
            let card = board.game.card_mut(id);
            (card.tapped, card.settled) = (l[4] == "tapped", l[5] == "ready");
            board.ids.insert(l[1].to_owned(), id);
            board.names.push(l[2].to_owned());
        }
        for l in lines.iter().filter(|l| l[0] == "card" && l[6] != "-") {
            if let (Some(id), host) = (board.card(l[1]), board.card(l[6])) {
                board.game.card_mut(id).attached_to = host;
            }
        }
        board.look(lines);
        if let Some(why) = board.broken.take() {
            *self.skipped.entry(why).or_default() += 1;
            return;
        }
        self.positions += 1;
        let mut blocks = lines.iter().filter(|l| l[0] == "block").peekable();
        let any = blocks.peek().is_some();
        board.possible = blocks.any(|l| l[2] == "yes");
        self.stuck += usize::from(any && !board.possible);
        for l in lines {
            self.line(&mut board, l);
        }
    }
}

/// Compares files that `Combats.java` wrote.
pub fn run(res: &Path, files: &[&str], verbose: bool) -> io::Result<ExitCode> {
    let library = Library::load(res)?;
    let mut total = Total::default();
    for file in files {
        let text = fs::read_to_string(file)?;
        let lines: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
        let starts: Vec<_> = (0..lines.len()).filter(|i| lines[*i][0] == "position").collect();
        for (n, start) in starts.iter().enumerate() {
            let end = starts.get(n + 1).copied().unwrap_or(lines.len());
            total.position(&library, &lines[*start..end]);
        }
    }
    let shown = if verbose { usize::MAX } else { 8 };
    for (kind, found) in &mut total.found {
        // the smallest boards say the most
        found.sort_by_key(|f| f.cards.len());
        println!("{} times {kind}:", found.len());
        for f in found.iter().take(shown) {
            println!("  position {} ({}): {}", f.position, f.cards.join(", "), f.what);
        }
    }
    let skipped: usize = total.skipped.values().sum();
    if skipped > 0 {
        let mut why: Vec<_> = total.skipped.iter().collect();
        why.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        println!("{skipped} positions look different already:");
        why.iter().take(shown).for_each(|(why, n)| println!("  {n} times {why}"));
    }
    if total.stuck > 0 {
        println!("{} positions where Java refuses whatever was tried, also no block at all", total.stuck);
    }
    if total.arbitrary > 0 {
        println!("{} groups of blocks where the arbitrary order of what has to be blocked decides", total.arbitrary);
    }
    for (why, n) in &total.broken {
        println!("{n} positions where Java gave up: {why}");
    }
    let ([fine, wrong], paid) = (total.by_ai, total.paid);
    println!(
        "{fine} declarations of Forge's AI end the same that a person could make, and {wrong} that a person could not; \
         {paid} have costs and are left out"
    );
    let different: usize = total.found.values().map(Vec::len).sum();
    let ([attacks, no_attacks], [blocks, no_blocks]) = (total.attacks, total.blocks);
    println!(
        "{} positions: both allow {} single attacks and blocks, {attacks} attacks and {blocks} groups of blocks, \
         both refuse {no_attacks} attacks and {no_blocks} groups of blocks; {different} differ",
        total.positions, total.single
    );
    Ok(if different == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}
