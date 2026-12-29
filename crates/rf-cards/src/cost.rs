//! Ability costs such as `2 T Sac<1/Creature.Other/another creature>`.

use crate::expr::Amount;
use crate::mana::ManaCost;
use crate::text::split_nested;

/// A cost other than mana. Arguments keep their script order; see [`CostKind::max_args`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostPart {
    pub kind: CostKind,
    pub args: Vec<String>,
}

impl CostPart {
    pub fn arg(&self, i: usize) -> Option<&str> {
        self.args.get(i).map(String::as_str)
    }

    /// How many or how much. Costs without a number count as one.
    pub fn amount(&self) -> Amount {
        match self.kind {
            CostKind::Unattach | CostKind::RevealChosen => Amount::Fixed(1),
            _ => self.arg(0).map_or(Amount::Fixed(1), Amount::parse),
        }
    }
}

macro_rules! cost_kinds {
    ($($variant:ident($token:literal, $min:literal..=$max:literal)),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum CostKind { $($variant),* }

        impl CostKind {
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// The name in scripts, before any `<`.
            pub const fn token(self) -> &'static str {
                match self { $(Self::$variant => $token),* }
            }

            const fn min_args(self) -> usize {
                match self { $(Self::$variant => $min),* }
            }

            /// Arguments are separated by `/`; the last one may itself contain slashes.
            pub const fn max_args(self) -> usize {
                match self { $(Self::$variant => $max),* }
            }
        }
    };
}

cost_kinds! {
    Tap("T", 0..=0),
    Untap("Q", 0..=0),
    Forage("Forage", 0..=0),
    PromiseGift("PromiseGift", 0..=0),
    TapType("tapXType", 2..=3),
    UntapType("untapYType", 2..=3),
    SubCounter("SubCounter", 2..=5),
    RemoveAnyCounter("RemoveAnyCounter", 3..=4),
    AddCounter("AddCounter", 2..=4),
    AddCounterYou("AddCounterYou", 2..=2),
    PayLife("PayLife", 1..=2),
    PayEnergy("PayEnergy", 1..=1),
    PayShards("PayShards", 1..=1),
    GainLife("GainLife", 2..=3),
    GainControl("GainControl", 2..=3),
    Unattach("Unattach", 1..=2),
    ChooseColor("ChooseColor", 1..=1),
    ChooseCreatureType("ChooseCreatureType", 1..=1),
    DamageYou("DamageYou", 1..=1),
    Mill("Mill", 1..=1),
    FlipCoin("FlipCoin", 1..=1),
    RollDice("RollDice", 3..=4),
    RemoveStoredRoll("RemoveStoredRoll", 3..=6),
    Discard("Discard", 2..=3),
    AddMana("AddMana", 2..=3),
    Sacrifice("Sac", 2..=3),
    Exile("Exile", 2..=3),
    ExileFromHand("ExileFromHand", 2..=3),
    ExileFromGrave("ExileFromGrave", 2..=3),
    ExileFromStack("ExileFromStack", 2..=3),
    ExileFromTop("ExileFromTop", 2..=3),
    ExileAnyGrave("ExileAnyGrave", 2..=3),
    ExileSameGrave("ExileSameGrave", 2..=3),
    ExileCtrlOrGrave("ExileCtrlOrGrave", 2..=3),
    ExiledMoveToGrave("ExiledMoveToGrave", 2..=3),
    Return("Return", 2..=3),
    ChooseCard("ChooseCard", 2..=3),
    Reveal("Reveal", 2..=3),
    RevealFromExile("RevealFromExile", 2..=3),
    RevealOrChoose("RevealOrChoose", 2..=3),
    RevealChosen("RevealChosen", 1..=2),
    Behold("Behold", 2..=3),
    BeholdExile("BeholdExile", 2..=3),
    Draw("Draw", 2..=2),
    PutCardToLibFromHand("PutCardToLibFromHand", 3..=4),
    PutCardToLibFromGrave("PutCardToLibFromGrave", 3..=4),
    PutCardToLibFromSameGrave("PutCardToLibFromSameGrave", 3..=4),
    PutCardToLibFromBattlefield("PutCardToLibFromBattlefield", 3..=4),
    Exert("Exert", 2..=3),
    Enlist("Enlist", 2..=3),
    CollectEvidence("CollectEvidence", 1..=1),
    Blight("Blight", 1..=1),
    Teamwork("Teamwork", 1..=1),
}

impl CostKind {
    fn from_token(token: &str) -> Option<Self> {
        match token {
            "Tap" => Some(Self::Tap),
            "Untap" => Some(Self::Untap),
            _ => Self::ALL.iter().copied().find(|k| k.token() == token),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub mana: Option<ManaCost>,
    /// `Mana<cost\restriction>`: how the mana may be spent or when it is paid.
    pub mana_restriction: Option<String>,
    /// `XMin1`: the smallest X that may be chosen.
    pub x_min: Option<i32>,
    /// `Waterbend<n>`: mana that can also be paid by tapping permanents.
    pub waterbend: Option<ManaCost>,
    /// The cost has to be paid if it can be.
    pub mandatory: bool,
    /// Everything that is not mana, in script order.
    pub parts: Vec<CostPart>,
}

impl Cost {
    /// Parses a cost. Forge treats unknown parts as free; here they are errors.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut cost = Self::default();
        let mut loose = ManaCost::default();
        let mut has_loose = false;
        for part in split_nested(text, ' ', Some(('<', '>')), usize::MAX) {
            if let Some(n) = part.strip_prefix("XMin") {
                cost.x_min = Some(n.parse().map_err(|_| part.to_owned())?);
                has_loose = true;
                continue;
            }
            if part == "Mandatory" {
                cost.mandatory = true;
                continue;
            }
            let (token, args) = match part.split_once('<') {
                Some((token, rest)) => (token, Some(rest.split('>').next().unwrap_or(rest))),
                None => (part, None),
            };
            match token {
                "Mana" if args.is_some() => {
                    let (mana, restriction) = match args.unwrap_or_default().split_once('\\') {
                        Some((mana, r)) => (mana, Some(r.to_owned())),
                        None => (args.unwrap_or_default(), None),
                    };
                    cost.mana = Some(ManaCost::parse(mana).map_err(|e| format!("{part}: {e}"))?);
                    cost.mana_restriction = restriction;
                }
                "Waterbend" if args.is_some() => {
                    let mana = ManaCost::parse(args.unwrap_or_default());
                    cost.waterbend = Some(mana.map_err(|e| format!("{part}: {e}"))?);
                }
                _ => {
                    if let Some(kind) = CostKind::from_token(token) {
                        let args = args.map_or_else(Vec::new, |a| split_nested(a, '/', None, kind.max_args().max(1)));
                        if args.len() < kind.min_args() || args.len() > kind.max_args() {
                            return Err(part.to_owned());
                        }
                        cost.parts.push(CostPart { kind, args: args.into_iter().map(str::to_owned).collect() });
                    } else if let Ok(mana) = ManaCost::parse(part) {
                        loose.generic += mana.generic;
                        loose.symbols.extend(mana.symbols);
                        has_loose = true;
                    } else {
                        return Err(part.to_owned());
                    }
                }
            }
        }
        if cost.mana.is_none() && has_loose {
            cost.mana = Some(loose);
        }
        Ok(cost)
    }

    pub fn has(&self, kind: CostKind) -> bool {
        self.parts.iter().any(|p| p.kind == kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mana_and_other_parts() {
        let c = Cost::parse("2 B T Sac<1/Creature.Other/another creature>").unwrap();
        assert_eq!(c.mana.as_ref().unwrap().mana_value(), 3);
        assert!(c.has(CostKind::Tap));
        assert_eq!(c.parts[1].args, ["1", "Creature.Other", "another creature"]);
    }

    #[test]
    fn unknown_parts_are_errors() {
        assert_eq!(Cost::parse("1 Frobnicate<2>"), Err("Frobnicate<2>".to_owned()));
    }
}
