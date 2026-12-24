//! Typed forms of `A:`, `T:`, `S:` and `R:` lines and of the SVars they use.

use std::collections::BTreeMap;

use crate::cost::Cost;
use crate::expr::Expr;
use crate::filter::Filter;
use crate::params::Params;
use crate::{ApiType, ReplacementType, StaticMode, TriggerType};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AbilityKind {
    /// `AB$`
    Activated,
    /// `SP$`
    Spell,
    /// `ST$`
    Static,
    /// `DB$`: only ever runs as part of something else.
    Sub,
}

impl AbilityKind {
    pub const ALL: [Self; 4] = [Self::Activated, Self::Spell, Self::Static, Self::Sub];

    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Activated => "AB",
            Self::Spell => "SP",
            Self::Static => "ST",
            Self::Sub => "DB",
        }
    }
}

/// A parameter that names an SVar of the same face.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub param: String,
    pub svar: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ability {
    pub kind: AbilityKind,
    pub api: ApiType,
    /// `None` for sub-abilities, and for spells that cost what the card costs.
    pub cost: Option<Cost>,
    /// `ValidTgts$`
    pub targets: Option<Filter>,
    pub params: Params,
    pub links: Vec<Link>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trigger {
    pub mode: TriggerType,
    pub params: Params,
    pub links: Vec<Link>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaticAbility {
    pub modes: Vec<StaticMode>,
    pub params: Params,
    pub links: Vec<Link>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub event: ReplacementType,
    pub params: Params,
    pub links: Vec<Link>,
}

/// What an SVar holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SVar {
    Ability(Ability),
    Trigger(Trigger),
    Static(StaticAbility),
    Replacement(Replacement),
    Number(i32),
    Expr(Expr),
    /// Anything else: AI hints, names, flags.
    Text(String),
}

/// SVars by lower-case name, since scripts ignore case.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SVars(BTreeMap<String, SVar>);

impl SVars {
    pub fn insert(&mut self, name: &str, value: SVar) {
        self.0.insert(name.to_ascii_lowercase(), value);
    }

    pub fn get(&self, name: &str) -> Option<&SVar> {
        self.0.get(&name.to_ascii_lowercase())
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &SVar)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v))
    }
}
