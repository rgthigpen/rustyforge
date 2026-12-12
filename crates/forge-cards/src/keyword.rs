//! `K:` lines.

use crate::Keyword;
use crate::cost::Cost;
use crate::expr::Amount;
use crate::text::{split_java, trim};

/// Which arguments a keyword takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeywordShape {
    Simple,
    Cost,
    Amount,
    CostAndAmount,
    CostAndType,
    Type,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeywordArgs {
    None,
    Cost(KeywordCost),
    /// Ward and kicker can offer several costs.
    Costs(Vec<Cost>),
    Amount(Amount),
    AmountAndCost(Amount, Cost),
    TypeAndCost(String, Cost),
    /// What the keyword applies to: a filter, a color or a card name.
    Type(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeywordCost {
    /// The card's own mana cost.
    Printed,
    Paid(Cost),
}

/// A `K:` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeywordLine {
    /// `None` for lines that are not keyword abilities, such as `etbCounter:P1P1:2` or
    /// `CARDNAME can't be countered.`; the engine handles those by their text.
    pub keyword: Option<Keyword>,
    pub args: KeywordArgs,
    /// Text after the keyword, without a flavor name.
    pub details: String,
    pub raw: String,
}

impl KeywordLine {
    /// Separates the keyword from its details, as `Keyword.getKeywordDetails` does.
    pub fn split(line: &str) -> (Option<Keyword>, &str) {
        if let Some((name, details)) = line.split_once(':') {
            let details = details.find(":Flavor ").map_or(details, |i| &details[..i]);
            return (Keyword::from_script(name), details);
        }
        if let Some(keyword) = Keyword::from_script(line) {
            return (Some(keyword), "");
        }
        match line.split_once(' ') {
            Some((first, rest)) => match Keyword::from_script(first) {
                Some(keyword) => (Some(keyword), rest),
                None => (None, ""),
            },
            None => (None, ""),
        }
    }

    pub fn parse(line: &str) -> Result<Self, String> {
        let (keyword, details) = Self::split(line);
        let args = match keyword {
            Some(k) => parse_args(k, details)?,
            None => KeywordArgs::None,
        };
        Ok(Self { keyword, args, details: details.to_owned(), raw: line.to_owned() })
    }
}

fn parse_args(keyword: Keyword, details: &str) -> Result<KeywordArgs, String> {
    let fields = split_java(details, ':');
    // text after `|` describes the cost to the player
    let cost = |text: &str| Cost::parse(trim(text.split('|').next().unwrap_or(text)));
    let single = |text: &str| match trim(text.split('|').next().unwrap_or(text)) {
        "ManaCost" | "" => Ok(KeywordArgs::Cost(KeywordCost::Printed)),
        text => Cost::parse(text).map(|c| KeywordArgs::Cost(KeywordCost::Paid(c))),
    };
    match keyword {
        Keyword::Kicker | Keyword::Ward if fields.len() > 1 => {
            return fields.into_iter().map(cost).collect::<Result<_, _>>().map(KeywordArgs::Costs);
        }
        Keyword::Suspend | Keyword::Vanishing | Keyword::Mayhem if details.is_empty() => return Ok(KeywordArgs::None),
        _ => {}
    }
    Ok(match keyword.shape() {
        KeywordShape::Simple if details.is_empty() => KeywordArgs::None,
        KeywordShape::Simple | KeywordShape::Type => KeywordArgs::Type(fields[0].to_owned()),
        KeywordShape::Cost => single(fields[0])?,
        KeywordShape::Amount => KeywordArgs::Amount(Amount::parse(fields[0])),
        KeywordShape::CostAndAmount => {
            let text = fields.get(1).ok_or_else(|| details.to_owned())?;
            KeywordArgs::AmountAndCost(Amount::parse(fields[0]), cost(text)?)
        }
        KeywordShape::CostAndType => {
            let text = fields.get(1).ok_or_else(|| details.to_owned())?;
            KeywordArgs::TypeAndCost(fields[0].to_owned(), cost(text)?)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> KeywordLine {
        KeywordLine::parse(s).unwrap()
    }

    #[test]
    fn multiword_names_beat_first_word_matches() {
        assert_eq!(parse("First Strike").keyword, Some(Keyword::FirstStrike));
        let k = parse("Enchant creature");
        assert_eq!((k.keyword, k.details.as_str()), (Some(Keyword::Enchant), "creature"));
    }

    #[test]
    fn kicker_can_have_two_costs() {
        assert!(matches!(parse("Kicker:1 U:1 B").args, KeywordArgs::Costs(c) if c.len() == 2));
    }

    #[test]
    fn rules_text_is_not_a_keyword() {
        assert_eq!(parse("CARDNAME can't be countered.").keyword, None);
    }
}
