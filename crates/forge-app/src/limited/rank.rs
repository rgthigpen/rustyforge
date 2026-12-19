//! How good a card is for drafting: Forge's rankings (`res/draft/rankings/*.rnk`, and a cube's own) and what
//! `CardRanker` makes of them with the cards that go with it. Java: `ReadDraftRankings`, `DraftRankCache`,
//! `CardRanker`.

use std::collections::HashMap;
use std::path::Path;

use forge_cards::mana::Colors;

use super::Limited;
use super::packs::Card;
use super::rules::{HintType, Rule};

/// Ranks by edition and then card name, as a number from 0 to 1 where 0 is the best. Java: `ReadDraftRankings`.
#[derive(Clone, Debug, Default)]
pub struct Rankings {
    by_set: HashMap<String, HashMap<String, f64>>,
    /// The sets that a file of their own name has ranked.
    own: Vec<String>,
}

impl Rankings {
    /// Every `.rnk` file of a folder. Forge reads them in the order the system lists them, and where two files rank
    /// the same set the later one wins (`one.rnk` has cards of KHM, NEO, SNC and DMU, and so does a file of each). Here
    /// the file that is named like the set wins, whatever the order, and otherwise the one that comes last by name.
    pub fn load_dir(dir: &Path) -> Self {
        let mut files: Vec<_> =
            std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
        files.sort();
        let mut out = Self::default();
        for file in files.iter().filter(|f| f.is_file()) {
            if let Ok(text) = std::fs::read_to_string(file) {
                let stem = file.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
                out.read_file(&text, &stem);
            }
        }
        out
    }

    /// One file, named `stem`.
    fn read_file(&mut self, text: &str, stem: &str) {
        let mut file = Self::default();
        file.read(text);
        for (set, ranks) in file.by_set {
            let own = set.to_lowercase() == stem;
            if own {
                self.own.push(set.clone());
                self.by_set.insert(set, ranks);
            } else if !self.own.contains(&set) {
                self.by_set.entry(set).or_default().extend(ranks);
            }
        }
    }

    /// One file: `#1|Captain of the Watch|R|M10` per line. It ends at the first empty line, and the ranks are divided by
    /// the highest in that edition, within the file.
    pub fn read(&mut self, text: &str) {
        let mut entries: Vec<(String, String, i64)> = Vec::new();
        let mut max: HashMap<String, i64> = HashMap::new();
        for line in text.lines() {
            if line.is_empty() {
                break;
            }
            if line.starts_with("//") {
                continue;
            }
            let parts: Vec<&str> = line.split('|').collect();
            let [rank, name, _, set, ..] = parts[..] else { continue };
            let Ok(rank) = rank.trim().get(1..).unwrap_or("").parse::<i64>() else { continue };
            let set = set.trim().to_owned();
            let top = max.entry(set.clone()).or_insert(rank);
            *top = (*top).max(rank);
            entries.push((set, strip_accents(name.trim()), rank));
        }
        for (set, name, rank) in entries {
            self.by_set.entry(set.clone()).or_default().insert(name, rank as f64 / max[&set] as f64);
        }
    }

    /// Java: `ReadDraftRankings.getRanking`.
    pub fn get(&self, name: &str, set: &str) -> Option<f64> {
        let safe = strip_accents(name).replace(" // ", " ");
        self.by_set.get(set)?.get(&safe).copied()
    }
}

/// `StringUtils.stripAccents`: the letters without their accents (what a decomposition leaves), and `Ł` and `Đ`.
pub fn strip_accents(text: &str) -> String {
    text.chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'À'..='Å' | 'Ā' | 'Ă' | 'Ą' => 'A',
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'Ç' | 'Ć' | 'Ĉ' | 'Ċ' | 'Č' => 'C',
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
            'Ď' => 'D',
            'ď' => 'd',
            'È'..='Ë' | 'Ē' | 'Ĕ' | 'Ė' | 'Ę' | 'Ě' => 'E',
            'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
            'Ĝ' | 'Ğ' | 'Ġ' | 'Ģ' => 'G',
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
            'Ì'..='Ï' | 'Ĩ' | 'Ī' | 'Ĭ' | 'Į' | 'İ' => 'I',
            'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' => 'i',
            'Ñ' | 'Ń' | 'Ņ' | 'Ň' => 'N',
            'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
            'Ò'..='Ö' | 'Ō' | 'Ŏ' | 'Ő' => 'O',
            'ò'..='ö' | 'ō' | 'ŏ' | 'ő' => 'o',
            'Ŕ' | 'Ř' => 'R',
            'ŕ' | 'ř' => 'r',
            'Ś' | 'Ŝ' | 'Ş' | 'Š' => 'S',
            'ś' | 'ŝ' | 'ş' | 'š' => 's',
            'Ţ' | 'Ť' => 'T',
            'ţ' | 'ť' => 't',
            'Ù'..='Ü' | 'Ũ' | 'Ū' | 'Ŭ' | 'Ů' | 'Ű' | 'Ų' => 'U',
            'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' => 'u',
            'Ý' | 'Ŷ' | 'Ÿ' => 'Y',
            'ý' | 'ÿ' | 'ŷ' => 'y',
            'Ź' | 'Ż' | 'Ž' => 'Z',
            'ź' | 'ż' | 'ž' => 'z',
            'Ł' => 'L',
            'ł' => 'l',
            'Đ' => 'D',
            'đ' => 'd',
            other => other,
        })
        .collect()
}

/// How much each kind of match with a card's `DeckHints` is worth, and how many a `DeckNeeds` wants. Java:
/// `CardRanker.typeFactors` and `typeThresholds`.
fn factor(kind: HintType) -> f64 {
    match kind {
        HintType::Ability | HintType::Keyword | HintType::Type => 3.0,
        HintType::Color => 1.0,
        HintType::Name => 10.0,
    }
}

fn threshold(kind: HintType) -> f64 {
    match kind {
        HintType::Ability => 5.0,
        HintType::Color => 10.0,
        HintType::Keyword | HintType::Type => 8.0,
        HintType::Name => 2.0,
    }
}

/// A score that cannot be had: a basic land, or a card without a ranking.
const UNPICKABLE: f64 = -100.0;

impl Limited {
    /// The rule of a card, which every printing Forge lists has.
    pub fn rule(&self, card: &Card) -> Option<&Rule> {
        self.rules.get(&card.name)
    }

    /// `CardRanker.getRawScore`: 0 to 100, higher is better. `custom` is a cube's own rankings, which Forge then uses
    /// before its own (halved when they are not found).
    pub fn raw_score(&self, card: &Card, custom: Option<&Rankings>) -> f64 {
        if matches!(card.name.as_str(), "Plains" | "Island" | "Swamp" | "Mountain" | "Forest") {
            return UNPICKABLE;
        }
        let rank = match custom {
            Some(own) => match own.get(&card.name, "CUSTOM") {
                Some(r) => Some(r / 2.0),
                None => self.rankings().get(&card.name, &card.set).map(|r| (r + 1.0) / 2.0),
            },
            None => self.rankings().get(&card.name, &card.set),
        };
        rank.map_or(UNPICKABLE, |r| 100.0 - 100.0 * r)
    }

    /// `CardRanker.getScoreForDeckHints`: what the other cards add to a card and what it asks of them.
    fn hint_score(&self, card: &Rule, others: &[&Rule]) -> f64 {
        let mut score = 0.0;
        for other in others {
            if let Some(hints) = &other.hints {
                for (kind, n) in self.rules.filter_by_type(hints, &[card]) {
                    score += n as f64 * factor(kind);
                }
            }
        }
        if let Some(needs) = &card.needs {
            for (kind, n) in self.rules.filter_by_type(needs, others) {
                score -= (threshold(kind) - n as f64).max(0.0) / threshold(kind) * factor(kind);
            }
        }
        score
    }

    /// `CardRanker.getScores`: every card of a list with the cards that go with it, best first (a stable order).
    pub fn rank_in_deck<'a>(&self, cards: &'a [Card], custom: Option<&Rankings>) -> Vec<&'a Card> {
        let rules: Vec<Option<&Rule>> = cards.iter().map(|c| self.rule(c)).collect();
        let mut scored: Vec<(f64, &Card)> = Vec::with_capacity(cards.len());
        for (i, card) in cards.iter().enumerate() {
            let mut score = self.raw_score(card, custom);
            if let Some(rule) = rules[i] {
                if rule.no_ai {
                    score -= 20.0;
                }
                let others: Vec<&Rule> =
                    rules.iter().enumerate().filter(|(j, _)| *j != i).filter_map(|(_, r)| *r).collect();
                score += self.hint_score(rule, &others);
            }
            scored.push((score, card));
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.into_iter().map(|(_, c)| c).collect()
    }

    /// `CardRanker.rankCardsInPack`: the cards of a pack with the cards drafted so far, best first. A card that is
    /// not in the colours chosen so far, when no more can be, loses 50.
    pub fn rank_in_pack<'a>(
        &self,
        pack: &'a [Card],
        deck: &[Card],
        chosen: Colors,
        can_add_colors: bool,
        custom: Option<&Rankings>,
    ) -> Vec<&'a Card> {
        let deck_rules: Vec<&Rule> = deck.iter().filter_map(|c| self.rule(c)).collect();
        let mut scored: Vec<(f64, &Card)> = Vec::with_capacity(pack.len());
        for card in pack {
            let mut score = self.raw_score(card, custom);
            if let Some(rule) = self.rule(card) {
                if rule.no_ai {
                    score -= 20.0;
                }
                if !can_add_colors && rule.deckbuilding.0 & !chosen.0 != 0 {
                    score -= 50.0;
                }
                score += self.hint_score(rule, &deck_rules);
            }
            scored.push((score, card));
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        scored.into_iter().map(|(_, c)| c).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_are_scaled_within_a_file_and_stop_at_a_blank_line() {
        let mut r = Rankings::default();
        r.read("//Rank|Name|Rarity|Set\n#1|Lightning Bolt|C|LEA\n#2|Dandân|C|LEA\n#4|Black Lotus|R|LEA\n\n#1|After|C|LEA\n");
        assert_eq!(r.get("Lightning Bolt", "LEA"), Some(0.25));
        assert_eq!(r.get("Dandan", "LEA"), Some(0.5));
        assert_eq!(r.get("Dandân", "LEA"), Some(0.5));
        assert_eq!(r.get("After", "LEA"), None);
        assert_eq!(r.get("Lightning Bolt", "M10"), None);
    }

    #[test]
    fn accents() {
        assert_eq!(strip_accents("Lim-Dûl the Necromancer"), "Lim-Dul the Necromancer");
        assert_eq!(strip_accents("Jötun Grunt"), "Jotun Grunt");
    }
}
