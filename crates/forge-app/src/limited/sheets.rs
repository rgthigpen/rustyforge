//! Print sheets: the lists of printings, with weights, that a booster slot draws from. Java: `PrintSheet`,
//! `BoosterGenerator.makeSheet`, `tryGetStaticSheet` and the sheets that editions and `res/blockdata/printsheets.txt`
//! define.

use std::sync::Arc;

use forge_engine::rng::JavaRandom;

use super::Limited;
use super::data::Pc;
use super::java::{Chm, split_paren, split_with};

/// A print sheet: printings and weights, in the order Forge's `ItemPool` goes through them.
#[derive(Clone, Debug, Default)]
pub struct Sheet {
    items: Vec<(Pc, u32)>,
}

impl Sheet {
    fn of(chm: &Chm<Pc>) -> Self {
        Self { items: chm.iter().map(|(k, n)| (*k, n)).collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// How many different cards there are.
    pub fn distinct(&self) -> usize {
        self.items.len()
    }

    /// Java: `PrintSheet.toFlatList`.
    pub fn flat(&self) -> Vec<Pc> {
        self.items.iter().flat_map(|(pc, n)| std::iter::repeat_n(*pc, *n as usize)).collect()
    }

    /// `removeAll`: one of each of these goes from the sheet (and the card with it when none is left).
    pub fn remove_all(&mut self, cards: &[Pc]) {
        for pc in cards {
            if let Some(at) = self.items.iter().position(|(p, _)| p == pc) {
                if self.items[at].1 > 1 {
                    self.items[at].1 -= 1;
                } else {
                    self.items.remove(at);
                }
            }
        }
    }

    pub fn contains(&self, pc: Pc) -> bool {
        self.items.iter().any(|(p, _)| *p == pc)
    }

    /// Java: `PrintSheet.random(number, wantUnique)`.
    pub fn random(&self, mut number: i64, unique: bool, rng: &JavaRandom) -> Vec<Pc> {
        let mut out = Vec::new();
        let total: u32 = self.items.iter().map(|(_, n)| *n).sum();
        if total == 0 {
            return out;
        }
        // a request for more cards than there are different ones gets the whole sheet, each once
        let distinct = i64::try_from(self.items.len()).unwrap_or(i64::MAX);
        while number >= distinct {
            out.extend(self.items.iter().map(|(pc, _)| *pc));
            number -= distinct;
        }
        let mut taken: Vec<Pc> = Vec::new();
        for _ in 0..number {
            let at = rng.below(total as usize) as u32;
            let skip = if unique { taken.as_slice() } else { &[] };
            let pick = self.roulette(0, at, skip);
            out.push(pick);
            if unique {
                taken.push(pick);
            }
        }
        out
    }

    /// Java: `PrintSheet.fetchRoulette`.
    fn roulette(&self, start: u32, at: u32, skip: &[Pc]) -> Pc {
        let mut sum = start;
        for (pc, n) in &self.items {
            sum += n;
            if sum > at && !skip.contains(pc) {
                return *pc;
            }
        }
        // the cards at the end were all to be skipped: start over from the beginning
        let total: u32 = self.items.iter().map(|(_, n)| *n).sum();
        let mut sum = total + 1;
        for (pc, n) in &self.items {
            sum += n;
            if sum > at && !skip.contains(pc) {
                return *pc;
            }
        }
        self.items[0].0
    }
}

/// One operator of a slot such as `Common:!dfc:fromSheet("X")`, for the cards it lets through.
enum Test {
    Dfc,
    Land,
    BasicRarity,
    Rarity(char),
    Names(Vec<String>),
    Color(String),
    Sets(Vec<String>),
    InSheet(Vec<Pc>),
}

impl Limited {
    fn test(&self, t: &Test, pc: Pc) -> bool {
        let rec = self.data.rec(pc);
        let rule = self.rules.get(&rec.name);
        match t {
            Test::Dfc => rule.is_some_and(|r| r.dfc),
            Test::Land => rule.is_some_and(|r| r.is(forge_cards::CoreType::Land)),
            Test::BasicRarity => rec.rarity == 'L',
            Test::Rarity(c) => rec.rarity == *c,
            Test::Names(names) => names.contains(&rec.name),
            Test::Color(c) => rule.is_some_and(|r| match c.as_str() {
                "colorless" => r.colors == forge_cards::mana::Colors::NONE,
                other => forge_cards::mana::Colors::from_name(other).is_some_and(|c| r.colors.intersects(c)),
            }),
            Test::Sets(sets) => self.in_sets(rec.edition, sets),
            Test::InSheet(cards) => cards.contains(&pc),
        }
    }

    fn in_sets(&self, edition: usize, sets: &[String]) -> bool {
        sets.iter().any(|s| self.data.find_edition(s) == Some(edition))
    }

    /// The sheet that `tryGetStaticSheet` finds, if there is one.
    pub fn static_sheet(&self, name: &str) -> Option<Arc<Sheet>> {
        // the edition may be spelled differently from its code
        let first = name.split(' ').next().unwrap_or("");
        let e = self.data.find_edition(first)?;
        let real = format!("{}{}", self.data.editions[e].code, &name[first.len()..]);
        let key = real.to_lowercase();
        if let Some(found) = self.statics.lock().ok()?.get(&key) {
            return found.clone();
        }
        let built = self.build_static(&real, e).map(Arc::new);
        self.statics.lock().ok()?.insert(key, built.clone());
        built
    }

    /// A sheet of `printsheets.txt`, or of an edition's sections: a collector numbered one, or a list of requests.
    fn build_static(&self, name: &str, edition: usize) -> Option<Sheet> {
        let ed = &self.data.editions[edition];
        let lower = name.to_lowercase();
        // the editions' sheets are added after those of the file, and win
        for (section, lines) in &ed.sections {
            if format!("{} {section}", ed.code).to_lowercase() != lower || self.is_slot(ed, section) {
                continue;
            }
            if section == "conjured" {
                return None;
            }
            if super::data::is_numbered(section) {
                let mut chm = Chm::new();
                for line in lines {
                    if let Some(rec) = self.rec_of_line(edition, line) {
                        let pc = Pc { rec, foil: false };
                        chm.add(pc, self.data.hash(pc), 1);
                    }
                }
                return Some(Sheet::of(&chm));
            }
            return Some(self.pool_sheet(lines));
        }
        let lines = self.file_sheets.get(&lower)?;
        Some(self.pool_sheet(lines))
    }

    fn is_slot(&self, ed: &super::data::Edition, section: &str) -> bool {
        ed.meta("BoosterSlots").is_some_and(|s| s.split(',').any(|n| n == section))
            || section.ends_with("Types")
            || super::data::RESERVED_SECTIONS.contains(&section)
    }

    /// The printing that a line of a numbered section is.
    fn rec_of_line(&self, edition: usize, line: &str) -> Option<u32> {
        let (number, _, name) = super::data::entry(line)?;
        let canon = self.rules.canonical(&name)?;
        self.data
            .of_card(edition, &canon)
            .iter()
            .copied()
            .find(|r| self.data.recs[*r as usize].number == number)
            // conspiracies and the like are not in the card database that the sheet asks
            .filter(|r| !self.data.recs[*r as usize].variant)
    }

    /// `new PrintSheet(name, CardPool.fromCardList(lines))`: the cards are first put in a pool, in the order of lines,
    /// and then the pool's cards in the sheet; the placeholders (see `pool`) are left out.
    fn pool_sheet(&self, lines: &[String]) -> Sheet {
        let pool = self.pool(lines);
        let mut sheet = Chm::new();
        for (card, n) in pool.iter() {
            if let Ok(pc) = card {
                sheet.add(*pc, self.data.hash(*pc), n);
            }
        }
        Sheet::of(&sheet)
    }

    /// `CardPool.fromCardList(lines)`: `2 Name|SET|[12]` per line. A request that finds no card is put in the pool as
    /// the placeholder that Forge makes ("unsupported", of the edition `???`), which is the card's name here: it takes
    /// its place in the pool, and so changes the order of the cards, but a sheet leaves it out.
    pub(crate) fn pool(&self, lines: &[String]) -> Chm<Result<Pc, String>> {
        let mut pool: Chm<Result<Pc, String>> = Chm::new();
        for line in lines {
            if line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            let line = line.trim();
            let (count, request) = match line.split_once(char::is_whitespace) {
                Some((c, rest)) if c.chars().all(|ch| ch.is_ascii_digit()) && !c.is_empty() => {
                    (c.parse().unwrap_or(1), rest.trim())
                }
                _ => (1, line),
            };
            match self.request(request) {
                Some(pc) => pool.add(Ok(pc), self.data.hash(pc), count),
                None => {
                    let name = split_with(request, '|', usize::MAX, None).first().cloned().unwrap_or_default();
                    let name = name.strip_suffix('+').unwrap_or(&name).to_owned();
                    let hash = super::data::card_hash(&name, "???", "N.A.", 1, false);
                    pool.add(Err(name), hash, count);
                }
            }
        }
        pool
    }

    /// `Name|SET|[12]`, `Name|SET|2` or just `Name`: the printing a card request names, foil if the name ends in `+`.
    pub fn request(&self, request: &str) -> Option<Pc> {
        let parts = split_with(request, '|', usize::MAX, None);
        // a space that is left at the end of a name is not found, as in Forge
        let name = parts.first()?.as_str();
        let (name, foil) = name.strip_suffix('+').map_or((name, false), |n| (n, true));
        let canon = self.rules.canonical(name)?;
        let rec = match parts.get(1) {
            Some(set) => {
                self.data.request(&canon, set, parts.get(2).map(String::as_str)).or_else(|| self.data.newest(&canon))
            }
            None => self.data.newest(&canon),
        }?;
        Some(Pc { rec, foil })
    }

    /// `getPrintSheet`: a sheet made from every card there is, and kept.
    pub fn print_sheet(&self, key: &str) -> Result<Arc<Sheet>, String> {
        let lower = key.to_lowercase();
        if let Some(found) = self.cache.lock().map_err(|e| e.to_string())?.get(&lower) {
            return Ok(Arc::clone(found));
        }
        let sheet = Arc::new(self.make_sheet(key, None)?);
        self.cache.lock().map_err(|e| e.to_string())?.insert(lower, Arc::clone(&sheet));
        Ok(sheet)
    }

    /// `BoosterGenerator.makeSheet`: `src` is the cards to choose from, or every card there is.
    pub fn make_sheet(&self, key: &str, src: Option<Vec<Pc>>) -> Result<Sheet, String> {
        let parts = split_paren(key, ' ', 2);
        let mut sets: Vec<String> = parts.get(1).map(|s| s.split(' ').map(str::to_owned).collect()).unwrap_or_default();
        let mut ops: Vec<String> = split_paren(parts.first().map_or("", String::as_str), ':', usize::MAX);
        let (mut tests, inverted) = self.extra_tests(&mut ops)?;
        let mut source: Option<Vec<Pc>> = src;
        // operators that bring their own cards
        let mut i = 0;
        while i < ops.len() {
            let code = ops[i].clone();
            let lower = code.to_lowercase();
            if lower.starts_with("fromsheet") || lower.starts_with("wholesheet") {
                let name = strip(code.get(10..).unwrap_or(""), "()\" ");
                let sheet =
                    self.static_sheet(&name).ok_or_else(|| format!("PrintSheet Error: no sheet {name} for {key}"))?;
                source = Some(sheet.flat());
                sets.clear();
            } else if lower.starts_with("promo") || lower.starts_with("name") {
                let list = strip(code.get(5..).unwrap_or(""), "() ");
                let mut cards = Vec::new();
                for n in split_with(&list, ',', usize::MAX, Some(('"', '"'))) {
                    cards.push(self.request(&n).ok_or_else(|| format!("no card {n}"))?);
                }
                source = Some(cards);
                sets.clear();
            } else {
                i += 1;
                continue;
            }
            ops.remove(i);
        }
        let _ = inverted;
        let main = ops.first().map(|s| s.trim().to_owned());
        let cards: Vec<Pc> = match source {
            Some(v) => v,
            None => self.cards_in(&sets),
        };
        let (set_names, with_sets) = (sets.clone(), !sets.is_empty());
        let pass = |pc: Pc, tests: &[(bool, Test)], rarity: Option<char>| {
            (!with_sets || self.in_sets(self.data.rec(pc).edition, &set_names))
                && tests.iter().all(|(invert, t)| self.test(t, pc) != *invert)
                && rarity.is_none_or(|r| self.data.rec(pc).rarity == r)
        };
        let mut chm = Chm::new();
        let mut add = |rarity: Option<char>, weight: u32, tests: &mut Vec<(bool, Test)>| {
            for &pc in &cards {
                if pass(pc, tests, rarity) {
                    chm.add(pc, self.data.hash(pc), weight);
                }
            }
        };
        match main.as_deref().map(str::to_lowercase).as_deref() {
            None | Some("any") => add(None, 1, &mut tests),
            Some("uncommonrare") => {
                add(Some('R'), 1, &mut tests);
                add(Some('U'), 3, &mut tests);
            }
            Some("raremythic") => {
                add(Some('M'), 1, &mut tests);
                add(Some('R'), 2, &mut tests);
            }
            Some("uncommonraremythic") => {
                add(Some('M'), 1, &mut tests);
                add(Some('R'), 2, &mut tests);
                add(Some('U'), 4, &mut tests);
            }
            Some(other) => return Err(format!("Booster generator: operator could not be parsed - {other}")),
        }
        Ok(Sheet::of(&chm))
    }

    /// `buildExtraPredicate`: the operators that are a test on the cards, taken out of `ops`.
    fn extra_tests(&self, ops: &mut Vec<String>) -> Result<(Vec<(bool, Test)>, bool), String> {
        let mut tests = Vec::new();
        let mut i = 0;
        while i < ops.len() {
            if ops[i].is_empty() {
                ops.remove(i);
                continue;
            }
            let mut op = ops[i].clone();
            if op.ends_with('s') {
                op.pop();
            }
            let invert = op.starts_with('!');
            if invert {
                op.remove(0);
            }
            let low = op.to_lowercase();
            let test = match low.as_str() {
                "dfc" => Some(Test::Dfc),
                "land" => Some(Test::Land),
                "basicland" => Some(Test::BasicRarity),
                "timeshifted" | "special" => Some(Test::Rarity('S')),
                "mythic" => Some(Test::Rarity('M')),
                "rare" => Some(Test::Rarity('R')),
                "uncommon" => Some(Test::Rarity('U')),
                "common" => Some(Test::Rarity('C')),
                _ if low.starts_with("name(") => {
                    let inner = strip(&op[4..], "() ");
                    Some(Test::Names(split_with(&inner, ',', usize::MAX, Some(('"', '"')))))
                }
                _ if low.starts_with("color(") => {
                    let inner = strip(op.get(7..).unwrap_or(""), "()\" ").to_lowercase();
                    ["black", "blue", "green", "red", "white", "colorless"]
                        .contains(&inner.as_str())
                        .then_some(Test::Color(inner))
                }
                _ if low.starts_with("fromsets(") => {
                    let inner = strip(op.get(10..).unwrap_or(""), "()\" ");
                    Some(Test::Sets(inner.split(',').map(str::to_owned).collect()))
                }
                _ if low.starts_with("fromsheet(") && invert => {
                    let name = strip(&op[9..], "()\" ");
                    let sheet = self.static_sheet(&name).ok_or_else(|| format!("no sheet {name}"))?;
                    Some(Test::InSheet(sheet.flat()))
                }
                _ => None,
            };
            match test {
                Some(t) => {
                    ops.remove(i);
                    tests.push((invert, t));
                }
                None => i += 1,
            }
        }
        Ok((tests, false))
    }

    /// Every printing in these editions, in the order of Java's list of all cards; all of them if there are no sets.
    fn cards_in(&self, sets: &[String]) -> Vec<Pc> {
        if sets.is_empty() {
            return self.data.all.iter().map(|r| Pc { rec: *r, foil: false }).collect();
        }
        let mut ids: Vec<u32> = Vec::new();
        for s in sets {
            if let Some(e) = self.data.find_edition(s) {
                ids.extend(self.data.of_edition(e).iter().filter(|r| !self.data.recs[**r as usize].variant));
            }
        }
        ids.sort_by(|a, b| {
            let (x, y) = (&self.data.recs[*a as usize], &self.data.recs[*b as usize]);
            x.name.to_lowercase().cmp(&y.name.to_lowercase()).then(x.edition.cmp(&y.edition)).then(a.cmp(b))
        });
        ids.dedup();
        ids.into_iter().map(|rec| Pc { rec, foil: false }).collect()
    }
}

/// `StringUtils.strip(text, chars)`.
fn strip(text: &str, chars: &str) -> String {
    text.trim_matches(|c| chars.contains(c)).to_owned()
}
