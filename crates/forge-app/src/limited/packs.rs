//! Opening a booster pack. Java: `SealedTemplate`, `SealedTemplateWithSlots`, `BoosterSlot`, `BoosterGenerator`,
//! `UnOpenedProduct`, and what `CardEdition` reads for them (`Booster=`, `BoosterSlots=`, the foil and replacement
//! rules). The same seed opens the same packs here as in Forge as far as the order of Java's hash maps can be followed.

use forge_engine::rng::JavaRandom;
use serde::{Deserialize, Serialize};

use super::Limited;
use super::data::{Edition, Pc};
use super::java::{hash_map_order, split_paren};
use super::sheets::Sheet;

/// A printing as the rest of the app names it: with `set` and `number` it is a deck line `Name|SET|[number]`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Card {
    pub name: String,
    /// The edition's code.
    pub set: String,
    pub number: String,
    pub foil: bool,
    /// `C`, `U`, `R`, `M`, `S`, `L`: as the edition lists it.
    pub rarity: char,
    /// 1 for the card's first printing in its edition, by collector number: what Forge calls the art index.
    pub art: usize,
}

impl Card {
    /// `PaperCard.hashCode`, with which Forge's pools of cards are ordered.
    pub fn hash(&self) -> i32 {
        super::data::card_hash(&self.name, &self.set, &self.number, self.art, self.foil)
    }

    /// The line of a deck that has `count` of it. Java: `CardDb.CardRequest.compose`.
    pub fn line(&self, count: usize) -> crate::decks::Line {
        crate::decks::Line {
            count,
            name: self.name.clone(),
            set: Some(self.set.clone()),
            art: (!self.number.is_empty()).then(|| format!("[{}]", self.number)),
        }
    }
}

/// What a pack is made of: slots of a kind of card, a number of each. Java: `SealedTemplate`.
#[derive(Clone, Debug, Default)]
pub struct Template {
    /// The edition it is for; the foil rules of that edition apply.
    pub name: Option<String>,
    pub slots: Vec<(String, u32)>,
    /// Slots with their own replacement chances. Java: `SealedTemplateWithSlots`.
    pub named: Option<Vec<BoosterSlot>>,
}

/// `BoosterSlot`: a base kind of card, and kinds that replace it with a chance, in turn.
#[derive(Clone, Debug, Default)]
pub struct BoosterSlot {
    pub name: String,
    base: Option<String>,
    /// The running sum of the chances, and what replaces the base below it.
    replace: Vec<(f32, String)>,
}

impl BoosterSlot {
    fn parse(name: &str, lines: &[String]) -> Self {
        let mut slot = Self { name: name.to_owned(), ..Self::default() };
        let mut start = 0.0f32;
        for line in lines {
            let Some((key, value)) = line.split_once('=') else { continue };
            if key.eq_ignore_ascii_case("Base") {
                slot.base = Some(value.to_owned());
            } else if key.eq_ignore_ascii_case("Replace")
                && let Some((pct, what)) = value.split_once(' ')
            {
                start += java_float(pct);
                // a `TreeMap`: a chance that came out the same as an earlier one replaces it
                slot.replace.retain(|(k, _)| *k != start);
                slot.replace.push((start, what.to_owned()));
            }
        }
        slot.replace.sort_by(|a, b| a.0.total_cmp(&b.0));
        slot
    }

    /// `replaceSlot`: one draw tells what a card of the slot is taken from.
    fn replace(&self, rng: &JavaRandom) -> Option<&str> {
        let r = rng.float();
        self.replace.iter().find(|(k, _)| r < *k).map(|(_, v)| v.as_str()).or(self.base.as_deref())
    }
}

/// `Float.parseFloat`, which takes `.5F`.
fn java_float(text: &str) -> f32 {
    text.trim().trim_end_matches(['f', 'F', 'd', 'D']).parse().unwrap_or(0.0)
}

impl Template {
    /// `SealedTemplate.Reader.parseSlots`: `10 Common, 3 Uncommon:!dfc, 1 RareMythic`.
    pub fn parse(name: Option<&str>, text: &str) -> Self {
        let mut slots = Vec::new();
        for desc in split_paren(text, ',', usize::MAX) {
            let kv = split_paren(&desc, ' ', 2);
            if let [n, what] = &kv[..] {
                slots.push((what.replace(';', ","), n.parse().unwrap_or(0)));
            }
        }
        Self { name: name.map(str::to_owned), slots, named: None }
    }

    /// `SealedTemplate.genericDraftBooster`.
    pub fn generic() -> Self {
        Self::parse(None, "10 Common, 3 Uncommon, 1 RareMythic, 1 BasicLand")
    }

    /// `SealedTemplate.genericNoSlotBooster`: 15 cards of anything, for a cube.
    pub fn any_15() -> Self {
        Self::parse(None, "15 Any")
    }

    pub fn cards(&self) -> u32 {
        self.slots.iter().map(|(_, n)| n).sum()
    }

    /// `SealedTemplate.hasSlot`: the slot's kind is what comes before a space, `:` or `!`.
    fn has_slot(&self, kind: &str) -> bool {
        self.slots.iter().any(|(s, _)| first_word(s) == kind)
    }
}

fn first_word(slot: &str) -> &str {
    slot.split([' ', ':', '!']).next().unwrap_or("")
}

/// What an edition says about foils and replacements in its boosters, with Forge's defaults.
struct Rules {
    /// `foil=notsupported` or anything else that is not old style or modern.
    foil: bool,
    foil_chance: f64,
    foil_in_common: bool,
    replace_chance: f64,
    replace_with: String,
    extra_foil_sheet: String,
    must_contain: String,
    replace_slot_sheet: String,
    sheet_replace: [String; 2],
    name: String,
}

impl Rules {
    fn of(e: &Edition) -> Self {
        let get = |k: &str| e.meta(k).unwrap_or("").to_owned();
        let foil = matches!(
            e.meta("foil").unwrap_or("newstyle").to_lowercase().as_str(),
            "oldstyle" | "classic" | "newstyle" | "modern"
        );
        let (chance, with) = match e.meta("ChanceReplaceCommonWith").unwrap_or("0F Common").split_once(' ') {
            Some((c, w)) => (java_float(c).into(), w.to_owned()),
            None => (0.0, "Common".to_owned()),
        };
        Self {
            foil,
            // the default is a float that is widened, and the chance is divided by a float
            foil_chance: e
                .meta("FoilChanceInBooster")
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(f64::from(21.43f32))
                / f64::from(100.0f32),
            foil_in_common: e.meta("FoilAlwaysInCommonSlot").is_none_or(|v| v.eq_ignore_ascii_case("true")),
            replace_chance: chance,
            replace_with: with,
            extra_foil_sheet: get("AdditionalSheetForFoils"),
            must_contain: get("BoosterMustContain"),
            replace_slot_sheet: get("BoosterReplaceSlotFromPrintSheet"),
            sheet_replace: [get("SheetReplaceCardFromSheet"), get("SheetReplaceCardFromSheet2")],
            name: e.name.clone(),
        }
    }
}

impl Limited {
    /// The pack of an edition: its `Booster=` line, and its `BoosterSlots=`. Java: `CardEdition.getBoosterTemplate`.
    pub fn template(&self, code: &str) -> Option<Template> {
        let e = &self.data.editions[self.data.find_edition(code)?];
        let text = e.meta("Booster")?;
        let mut tpl = Template::parse(Some(&e.code), text);
        if let Some(names) = e.meta("BoosterSlots") {
            tpl.named = Some(names.split(',').map(|n| BoosterSlot::parse(n, e.section(n).unwrap_or(&[]))).collect());
        }
        Some(tpl)
    }

    /// The packs of `boosters-special.txt` and `starters.txt`, by name. Java: `StaticData.getSpecialBoosters`,
    /// `getTournamentPacks`.
    pub fn special_template(&self, name: &str) -> Option<Template> {
        self.specials.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(n, text)| Template::parse(Some(n), text))
    }

    /// A sheet, one printing after the other as Java goes through it, each with its hash code, for tools/limited.
    pub fn debug_sheet(&self, sheet: &Sheet) -> Vec<String> {
        sheet
            .flat()
            .into_iter()
            .map(|pc| {
                let c = self.card_of(pc);
                format!("{}|{}|{}|{}{};", c.name, c.set, c.number, if c.foil { "foil" } else { "" }, self.data.hash(pc))
                    .replace(' ', "_")
            })
            .collect()
    }

    pub(crate) fn card_of(&self, pc: Pc) -> Card {
        let r = self.data.rec(pc);
        Card {
            name: r.name.clone(),
            set: self.data.editions[r.edition].code.clone(),
            number: r.number.clone(),
            foil: pc.foil,
            rarity: r.rarity,
            art: r.art,
        }
    }

    /// The printing of a card, if it is one that the editions have.
    pub fn find(&self, card: &Card) -> Option<Pc> {
        let e = self.data.find_edition(&card.set)?;
        let rec = self
            .data
            .of_card(e, &card.name)
            .iter()
            .copied()
            .find(|r| self.data.recs[*r as usize].number == card.number)?;
        Some(Pc { rec, foil: card.foil })
    }

    /// `UnOpenedProduct.get` for a pack of an edition or a special pack: the cards, as printings.
    pub fn open(&self, tpl: &Template, rng: &JavaRandom) -> Result<Vec<Card>, String> {
        Ok(self.open_pc(tpl, rng)?.into_iter().map(|pc| self.card_of(pc)).collect())
    }

    pub(crate) fn open_pc(&self, tpl: &Template, rng: &JavaRandom) -> Result<Vec<Pc>, String> {
        match &tpl.named {
            Some(named) => self.open_slots(tpl, named, rng),
            None => self.open_plain(tpl, rng),
        }
    }

    /// `BoosterGenerator.getBoosterPack(SealedTemplateWithSlots)`: every edition-level rule is left out, each slot
    /// has its own chances.
    fn open_slots(&self, tpl: &Template, named: &[BoosterSlot], rng: &JavaRandom) -> Result<Vec<Pc>, String> {
        let mut result = Vec::new();
        for (slot, n) in &tpl.slots {
            let mut kind = slot.trim();
            let all_foil = kind.ends_with('+');
            if all_foil {
                kind = &kind[..kind.len() - 1];
            }
            let booster = named.iter().find(|b| b.name == kind).ok_or_else(|| format!("no slot {kind}"))?;
            // `Collectors.groupingBy` into a `HashMap`: the groups go by the hash of what they are taken from
            let mut groups: Vec<(Option<String>, u32)> = Vec::new();
            for _ in 0..*n {
                let what = booster.replace(rng).map(str::to_owned);
                match groups.iter_mut().find(|(k, _)| *k == what) {
                    Some(g) => g.1 += 1,
                    None => groups.push((what, 1)),
                }
            }
            let keys: Vec<String> = groups.iter().map(|(k, _)| k.clone().unwrap_or_default()).collect();
            for i in hash_map_order(&keys) {
                let (Some(sheet), count) = (&groups[i].0, groups[i].1) else { continue };
                if sheet.is_empty() || count == 0 {
                    continue;
                }
                let (sheet, convert) = match sheet.strip_suffix('+') {
                    Some(s) => (s, true),
                    None => (sheet.as_str(), false),
                };
                let code = tpl.name.clone().unwrap_or_default();
                let ps = self.print_sheet(&format!("{sheet} {code}")).or_else(|_| self.print_sheet(sheet))?;
                let picked = ps.random(i64::from(count), true, rng);
                result.extend(picked.into_iter().map(|pc| if all_foil || convert { foiled(pc) } else { pc }));
            }
        }
        Ok(result)
    }

    /// `BoosterGenerator.getBoosterPackInternal` for a template without slots of its own.
    #[allow(clippy::too_many_lines)]
    fn open_plain(&self, tpl: &Template, rng: &JavaRandom) -> Result<Vec<Pc>, String> {
        let mut result: Vec<Pc> = Vec::new();
        let edition = tpl.name.as_deref().and_then(|c| self.data.find_edition(c));
        let rules = edition.map(|e| Rules::of(&self.data.editions[e]));
        let has_slots = !tpl.slots.is_empty();
        let mut has_foil = rules.as_ref().is_some_and(|r| has_slots && rng.double() < r.foil_chance && r.foil);
        let foil_at_end = has_foil && rules.as_ref().is_some_and(|r| r.foil_in_common);
        let name = rules.as_ref().map_or("", |r| r.name.as_str());

        // what kind of foil: drawn until one is valid for the pack, even if there is no foil
        let mut foil_kind = ' ';
        while foil_kind == ' ' {
            foil_kind = match rng.below(10) + 1 {
                1 => 'R',
                2 | 3 => 'U',
                4..=6 => 'C',
                7 if edition.is_some() && name == "Time Spiral" => 'S',
                8 if edition.is_some() && name == "Vintage Masters" && rng.below(53) <= 7 => 'S',
                9 if edition.is_some() && tpl.has_slot("dfc") => 'S',
                10 if edition.is_some() && name == "Planeshift" && rng.below(53) <= 3 => 'S',
                7..=10 => ' ',
                _ => 'C',
            };
        }
        let extra_foil = rules.as_ref().map_or("", |r| r.extra_foil_sheet.as_str());
        let mut replace_common = rules.as_ref().is_some_and(|r| has_slots && rng.double() < r.replace_chance);

        let mut foil_slot = String::new();
        if has_foil {
            foil_slot = if tpl.slots.len() > 1 {
                first_word(&tpl.slots[rng.below(tpl.slots.len())].0).to_owned()
            } else {
                first_word(&tpl.slots.first().ok_or("a pack without slots")?.0).to_owned()
            };
            let pick = |options: &[&str], fallback: &str| {
                options.iter().find(|o| tpl.has_slot(o)).map_or_else(|| fallback.to_owned(), |o| (*o).to_owned())
            };
            match foil_kind {
                'R' => foil_slot = pick(&["RareMythic", "Rare", "UncommonRare"], &foil_slot),
                'U' => foil_slot = pick(&["Uncommon", "UncommonRare"], &foil_slot),
                'C' => {
                    foil_slot = "Common".to_owned();
                    if tpl.has_slot("BasicLand") && rng.below(130) <= 20 {
                        foil_slot = "BasicLand".to_owned();
                    }
                }
                _ => foil_slot = pick(&["TimeShifted", "dfc", "Special"], &foil_slot),
            }
        }

        let mut held: Vec<Pc> = Vec::new();
        for (slot, count) in &tpl.slots {
            let mut slot_type = slot.clone();
            let convert = slot_type.ends_with('+');
            if convert {
                slot_type.pop();
            }
            let single = split_paren(&slot_type, ' ', usize::MAX).len() == 1;
            let set_code = if single { tpl.name.clone() } else { None };
            let with_set = set_code.as_deref().filter(|c| self.data.find_edition(c).is_some());
            let sheet_key = match with_set {
                Some(c) => format!("{} {c}", slot_type.trim()),
                None => slot_type.trim().to_owned(),
            };
            if sheet_key.starts_with("wholeSheet") {
                result.extend(self.print_sheet(&sheet_key)?.flat());
                continue;
            }
            let kind = first_word(&slot_type).to_owned();
            let foil_here = has_foil && kind == foil_slot;
            let mut num = i64::from(*count);
            if (!foil_at_end && foil_here) || (foil_at_end && has_foil && kind.starts_with("Common")) {
                num -= 1;
            }
            if name == "Planeshift" && kind.starts_with("Rare") && foil_slot.starts_with("Special") {
                num -= 1;
            }
            if replace_common && kind.starts_with("Common") {
                num -= 1;
                let with = rules.as_ref().map_or("Common", |r| r.replace_with.trim());
                let key = match with_set {
                    Some(c) => format!("{with} {c}"),
                    None => with.to_owned(),
                };
                result.extend(self.print_sheet(&key)?.random(1, true, rng));
                replace_common = false;
            }
            let ps = self.print_sheet(&sheet_key)?;
            let picked = ps.random(num, true, rng);
            result.extend(picked.into_iter().map(|pc| if convert { foiled(pc) } else { pc }));

            if foil_here {
                if !foil_at_end {
                    has_foil = false;
                    result.extend(self.foil_card(&ps, extra_foil, rng)?);
                } else if !extra_foil.is_empty() {
                    held.extend(self.foil_card(&ps, extra_foil, rng)?);
                } else if edition.is_some() {
                    if name == "Vintage Masters" {
                        // a rare slot that came out as the special one is a foil only one time in 30
                        if rng.below(30) == 1 || foil_slot != "Special" {
                            held.extend(self.foil_card(&ps, "", rng)?);
                        } else {
                            result.extend(ps.random(1, true, rng));
                        }
                    } else {
                        held.extend(self.foil_card(&ps, "", rng)?);
                    }
                }
            }
        }
        if has_foil && foil_at_end {
            result.extend(held);
        }

        if let Some(r) = &rules {
            if !r.must_contain.is_empty() {
                self.ensure_guaranteed(&mut result, tpl, &r.must_contain, rng)?;
            }
            if !r.replace_slot_sheet.is_empty() {
                self.replace_from_extra_sheet(&mut result, &r.replace_slot_sheet, rng);
            }
            for spec in &r.sheet_replace {
                if spec.is_empty() {
                    continue;
                }
                let (this, other) = spec.split_once('_').ok_or("SheetReplaceCardFromSheet needs two sheets")?;
                let sheet = self.static_sheet(this).ok_or_else(|| format!("no sheet {this}"))?;
                let mut candidates: Vec<Pc> = result.iter().copied().filter(|p| sheet.contains(*p)).collect();
                result.retain(|p| !candidates.contains(p));
                self.replace_from_extra_sheet(&mut candidates, other, rng);
                result.extend(candidates);
            }
        }
        Ok(result)
    }

    /// `ensureGuaranteedCardInBooster`: the pack has a card of these types, or one is put in.
    fn ensure_guaranteed(
        &self,
        result: &mut Vec<Pc>,
        tpl: &Template,
        types: &str,
        rng: &JavaRandom,
    ) -> Result<(), String> {
        let words: Vec<&str> = types.split(' ').filter(|w| !w.is_empty()).collect();
        let has_all = |pc: Pc| {
            self.rules.get(&self.data.rec(pc).name).is_some_and(|r| {
                let line = r.types.first().map_or("", String::as_str);
                words.iter().all(|w| line.split([' ', '-']).any(|x| x == *w))
            })
        };
        if result.iter().any(|pc| has_all(*pc)) {
            return Ok(());
        }
        let mut possible: Vec<Pc> = Vec::new();
        for (slot, _) in &tpl.slots {
            let key = match tpl.name.as_deref().filter(|c| self.data.find_edition(c).is_some()) {
                Some(c) => format!("{} {c}", slot.trim()),
                None => slot.trim().to_owned(),
            };
            for pc in self.print_sheet(&key)?.flat() {
                if has_all(pc) && !possible.contains(&pc) {
                    possible.push(pc);
                }
            }
        }
        if !possible.is_empty() {
            let pick = if possible.len() > 1 { possible[rng.below(possible.len())] } else { possible[0] };
            self.replace_card(result, pick);
        }
        Ok(())
    }

    /// `replaceCardFromExtraSheet`.
    fn replace_from_extra_sheet(&self, booster: &mut Vec<Pc>, key: &str, rng: &JavaRandom) {
        let Some(sheet) = self.static_sheet(key) else { return };
        if let Some(pick) = sheet.random(1, false, rng).first() {
            self.replace_card(booster, *pick);
        }
    }

    /// `BoosterGenerator.replaceCard`: the first card of a like rarity goes, and the new one comes last.
    fn replace_card(&self, booster: &mut Vec<Pc>, add: Pc) {
        let like = |r: char| match self.data.rec(add).rarity {
            'L' => r == 'L',
            'C' => r == 'C',
            'U' => r == 'U',
            'R' | 'M' => r == 'R' || r == 'M',
            _ => r == 'S',
        };
        let Some(at) = booster.iter().position(|pc| like(self.data.rec(*pc).rarity)) else { return };
        let old = booster.remove(at);
        booster.push(if old.foil { foiled(add) } else { add });
    }

    /// `addCardsFromExtraSheet`: cards of the same rarities as those that are there, from another sheet.
    fn add_from_extra_sheet(&self, dest: &mut Vec<Pc>, key: &str) -> Result<(), String> {
        let sheet = self.print_sheet(key)?;
        let allowed: Vec<char> = dest.iter().map(|pc| self.data.rec(*pc).rarity).collect();
        for pc in sheet.flat() {
            if !dest.contains(&pc) && allowed.contains(&self.data.rec(pc).rarity) {
                dest.push(pc);
            }
        }
        Ok(())
    }

    /// `generateFoilCard`: one card of the sheet that is the slot's, as a foil. With an extra sheet it is one of
    /// the distinct cards of the slot's sheet and the extra one's, shuffled.
    fn foil_card(&self, slot: &Sheet, extra: &str, rng: &JavaRandom) -> Result<Option<Pc>, String> {
        if extra.is_empty() {
            return Ok(slot.random(1, true, rng).first().map(|pc| foiled(*pc)));
        }
        let mut cards: Vec<Pc> = Vec::new();
        for pc in slot.flat() {
            if !cards.contains(&pc) {
                cards.push(pc);
            }
        }
        self.add_from_extra_sheet(&mut cards, extra)?;
        if cards.is_empty() {
            return Ok(None);
        }
        rng.shuffle(&mut cards);
        Ok(Some(foiled(cards[0])))
    }
}

fn foiled(pc: Pc) -> Pc {
    Pc { foil: true, ..pc }
}
