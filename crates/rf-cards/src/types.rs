//! Type lines.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::Arc;

use crate::{CoreType, Supertype};

/// Which card types a subtype goes with. A name can belong to several.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kinds(u16);

impl Kinds {
    pub const BASIC_LAND: Self = Self(1);
    pub const LAND: Self = Self(1 << 1);
    pub const CREATURE: Self = Self(1 << 2);
    pub const SPELL: Self = Self(1 << 3);
    pub const ENCHANTMENT: Self = Self(1 << 4);
    pub const ARTIFACT: Self = Self(1 << 5);
    pub const PLANESWALKER: Self = Self(1 << 6);
    pub const DUNGEON: Self = Self(1 << 7);
    pub const BATTLE: Self = Self(1 << 8);
    pub const PLANE: Self = Self(1 << 9);

    const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn has(self, kind: Self) -> bool {
        self.0 & kind.0 != 0
    }

    /// The subtypes that a section of `TypeLists.txt` has.
    fn section(name: &str) -> Self {
        match name {
            "BasicTypes" => Self::BASIC_LAND.union(Self::LAND),
            "LandTypes" => Self::LAND,
            "CreatureTypes" => Self::CREATURE,
            "SpellTypes" => Self::SPELL,
            "EnchantmentTypes" => Self::ENCHANTMENT,
            "ArtifactTypes" => Self::ARTIFACT,
            "WalkerTypes" => Self::PLANESWALKER,
            "DungeonTypes" => Self::DUNGEON,
            "BattleTypes" => Self::BATTLE,
            "PlanarTypes" => Self::PLANE,
            _ => Self::default(),
        }
    }
}

/// Every subtype name. Copies share the lists.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct TypeLists(Arc<Lists>);

#[derive(Debug, Default, PartialEq, Eq)]
struct Lists {
    all: HashMap<String, Kinds>,
    /// Those that contain a space, which need care when splitting a type line.
    multiword: Vec<String>,
    creatures: Arc<BTreeSet<String>>,
    /// The same names by the heading they are under, in order.
    sections: Vec<(String, Vec<String>)>,
}

/// There is only one, so it says nothing about what has it.
impl std::fmt::Debug for TypeLists {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TypeLists")
    }
}

impl TypeLists {
    /// Reads `res/lists/TypeLists.txt`.
    pub fn parse(text: &str) -> Self {
        let mut all: HashMap<String, Kinds> = HashMap::new();
        let mut section = Kinds::default();
        // editions add to headings that are there already
        let (mut sections, mut at): (Vec<(String, Vec<String>)>, usize) = (Vec::new(), 0);
        for line in text.lines().map(crate::text::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if let Some(name) = line.strip_prefix('[') {
                let name = name.trim_end_matches(']');
                section = Kinds::section(name);
                at = sections.iter().position(|(h, _)| h == name).unwrap_or(sections.len());
                if at == sections.len() {
                    sections.push((name.to_owned(), Vec::new()));
                }
                continue;
            }
            let name = line.split(':').next().unwrap_or(line).to_owned();
            if let Some((_, names)) = sections.get_mut(at)
                && !names.contains(&name)
            {
                names.push(name.clone());
            }
            let kinds = all.entry(name).or_default();
            *kinds = kinds.union(section);
        }
        let mut multiword: Vec<String> = all.keys().filter(|l| l.contains(' ')).cloned().collect();
        // longest first, so a name never hides a longer one that starts with it
        multiword.sort_by_key(|n| std::cmp::Reverse(n.len()));
        let creatures = all.iter().filter(|(_, k)| k.has(Kinds::CREATURE)).map(|(n, _)| n.clone()).collect();
        Self(Arc::new(Lists { all, multiword, creatures: Arc::new(creatures), sections }))
    }

    /// The names under a heading such as `CreatureTypes`.
    pub fn section(&self, heading: &str) -> &[String] {
        self.0.sections.iter().find(|(h, _)| h == heading).map_or(&[], |(_, names)| names)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.0.all.contains_key(name)
    }

    pub fn kinds(&self, name: &str) -> Kinds {
        self.0.all.get(name).copied().unwrap_or_default()
    }

    /// Every creature type.
    /// The land types that are not basic.
    pub fn special_lands(&self) -> BTreeSet<&str> {
        let special = self.0.all.iter().filter(|(_, k)| k.has(Kinds::LAND) && !k.has(Kinds::BASIC_LAND));
        special.map(|(name, _)| name.as_str()).collect()
    }

    pub fn creatures(&self) -> &Arc<BTreeSet<String>> {
        &self.0.creatures
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeLine {
    pub supertypes: Vec<Supertype>,
    pub core: Vec<CoreType>,
    pub subtypes: Vec<String>,
    /// The types that being every creature type stands for, without those lost since.
    pub every_creature: Option<Arc<BTreeSet<String>>>,
}

/// Subtypes and other groups of types that an effect takes away before it adds some.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cleared {
    pub supertypes: bool,
    pub core: bool,
    pub subtypes: bool,
    pub lands: bool,
    pub creatures: bool,
    pub artifacts: bool,
    pub enchantments: bool,
}

/// A change to a type line. Java: `CardChangedType`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeChange {
    pub clear: Cleared,
    pub remove: TypeLine,
    pub add: TypeLine,
    pub every_creature: bool,
    pub lists: TypeLists,
    /// A script that names several types as one, with a space instead of a comma, which Java forgets. Here each is added.
    pub joined: bool,
}

impl TypeChange {
    pub fn new(lists: &TypeLists) -> Self {
        Self {
            clear: Cleared::default(),
            remove: TypeLine::default(),
            add: TypeLine::default(),
            every_creature: false,
            lists: lists.clone(),
            joined: false,
        }
    }

    /// Applies this and leaves subtypes that no longer fit to the next step, as Java does.
    pub fn apply(&self, line: &mut TypeLine) {
        let lists = &self.lists;
        if self.clear.core {
            // CR 205.1a: instants and sorceries stay that
            line.core.retain(|t| matches!(t, CoreType::Instant | CoreType::Sorcery));
        }
        if self.clear.supertypes {
            line.supertypes.clear();
        }
        if self.clear.subtypes {
            line.subtypes.clear();
        } else if !line.subtypes.is_empty() {
            let gone = [
                (self.clear.lands, Kinds::LAND),
                (self.clear.creatures, Kinds::CREATURE),
                (self.clear.artifacts, Kinds::ARTIFACT),
                (self.clear.enchantments, Kinds::ENCHANTMENT),
            ];
            for (_, kind) in gone.iter().filter(|(clear, _)| *clear) {
                line.subtypes.retain(|t| !lists.kinds(t).has(*kind));
            }
            if self.clear.creatures {
                line.every_creature = None;
            }
        }
        let remove = &self.remove;
        let before = (line.core.len(), line.supertypes.len(), line.subtypes.len());
        line.core.retain(|t| !remove.core.contains(t));
        line.supertypes.retain(|t| !remove.supertypes.contains(t));
        line.subtypes.retain(|t| !remove.subtypes.contains(t));
        if before != (line.core.len(), line.supertypes.len(), line.subtypes.len()) {
            line.drop_unfit_subtypes(lists);
        }
        line.core.extend(self.add.core.iter().filter(|t| !line.core.contains(t)).copied().collect::<Vec<_>>());
        line.core.sort();
        let supertypes: Vec<_> = self.add.supertypes.iter().filter(|t| !line.supertypes.contains(t)).copied().collect();
        line.supertypes.extend(supertypes);
        line.supertypes.sort();
        let subtypes: Vec<_> = self.add.subtypes.iter().filter(|t| !line.subtypes.contains(t)).cloned().collect();
        line.subtypes.extend(subtypes);
        line.drop_unfit_subtypes(lists);
        if self.every_creature {
            line.every_creature = Some(Arc::clone(lists.creatures()));
        }
        if let Some(all) = &mut line.every_creature
            && remove.subtypes.iter().any(|t| all.contains(t))
        {
            Arc::make_mut(all).retain(|t| !remove.subtypes.contains(t));
        }
    }
}

impl TypeLine {
    pub fn parse(text: &str, lists: &TypeLists) -> Self {
        let mut line = Self::default();
        let mut rest = text;
        while !rest.is_empty() {
            let word = lists
                .0
                .multiword
                .iter()
                .map(String::as_str)
                .find(|m| rest.strip_prefix(m).is_some_and(|r| r.is_empty() || r.starts_with(' ')))
                .unwrap_or_else(|| rest.split(' ').next().unwrap_or(rest));
            line.add(word);
            rest = rest[word.len()..].strip_prefix(' ').unwrap_or("");
        }
        line.supertypes.sort();
        line.core.sort();
        line
    }

    /// Adds a core type, supertype or subtype by its name.
    pub fn add(&mut self, word: &str) {
        fn push<T: PartialEq>(list: &mut Vec<T>, item: T) {
            if !list.contains(&item) {
                list.push(item);
            }
        }
        // type names are case-sensitive, unlike effect names
        if let Some(t) = CoreType::ALL.iter().find(|t| t.name() == word) {
            push(&mut self.core, *t);
        } else if let Some(t) = Supertype::ALL.iter().find(|t| t.name() == word) {
            push(&mut self.supertypes, *t);
        } else if !word.is_empty() {
            push(&mut self.subtypes, word.to_owned());
        }
    }

    pub fn is(&self, t: CoreType) -> bool {
        self.core.contains(&t)
    }

    /// Whether it has a type of any kind with this name.
    pub fn has(&self, name: &str) -> bool {
        self.has_subtype(name)
            || self.core.iter().any(|t| t.name() == name)
            || self.supertypes.iter().any(|t| t.name() == name)
    }

    pub fn has_subtype(&self, name: &str) -> bool {
        self.subtypes.iter().any(|s| s == name)
            || self.every_creature.as_ref().is_some_and(|all| self.can_be_creature_types() && all.contains(name))
    }

    fn can_be_creature_types(&self) -> bool {
        self.is(CoreType::Creature) || self.is(CoreType::Kindred)
    }

    /// Java: `CardType.sanisfySubtypes`.
    pub fn drop_unfit_subtypes(&mut self, lists: &TypeLists) {
        if !self.can_be_creature_types() {
            self.every_creature = None;
        }
        let is = |t| self.core.contains(&t);
        let fitting = [
            (self.can_be_creature_types(), Kinds::CREATURE),
            (is(CoreType::Land), Kinds::LAND),
            (is(CoreType::Artifact), Kinds::ARTIFACT),
            (is(CoreType::Enchantment), Kinds::ENCHANTMENT),
            (is(CoreType::Instant) || is(CoreType::Sorcery), Kinds::SPELL),
            (is(CoreType::Planeswalker), Kinds::PLANESWALKER),
            (is(CoreType::Dungeon), Kinds::DUNGEON),
            (is(CoreType::Battle), Kinds::BATTLE),
            (is(CoreType::Plane), Kinds::PLANE),
        ];
        let allowed = fitting.iter().filter(|(fits, _)| *fits).fold(Kinds::default(), |all, (_, k)| all.union(*k));
        self.subtypes.retain(|t| lists.kinds(t).has(allowed));
    }
}

impl fmt::Display for TypeLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words = self.supertypes.iter().map(|t| t.name()).chain(self.core.iter().map(|t| t.name()));
        f.write_str(&words.collect::<Vec<_>>().join(" "))?;
        if !self.subtypes.is_empty() {
            write!(f, " - {}", self.subtypes.join(" "))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiword_subtypes_stay_whole() {
        let lists = TypeLists::parse("[PlanarTypes]\nBolas's Meditation Realm\nAlara\n[PlanarTypes]\nAlara\nFiora\n");
        assert_eq!(lists.section("PlanarTypes"), ["Bolas's Meditation Realm", "Alara", "Fiora"]);
        let line = TypeLine::parse("Plane Bolas's Meditation Realm", &lists);
        assert_eq!(line.core, [CoreType::Plane]);
        assert_eq!(line.subtypes, ["Bolas's Meditation Realm"]);
    }

    fn lists() -> TypeLists {
        let text =
            "[BasicTypes]\nIsland\nMountain\n[LandTypes]\nGate\n[CreatureTypes]\nElf\nBear\n[ArtifactTypes]\nFood\n";
        TypeLists::parse(text)
    }

    #[test]
    fn subtypes_leave_with_their_type() {
        let lists = lists();
        let mut line = TypeLine::parse("Artifact Creature Elf Food", &lists);
        let change = TypeChange { remove: TypeLine::parse("Creature", &lists), ..TypeChange::new(&lists) };
        change.apply(&mut line);
        assert_eq!(line.to_string(), "Artifact - Food");
    }

    #[test]
    fn a_land_turns_into_another() {
        let lists = lists();
        let mut line = TypeLine::parse("Land Island Gate", &lists);
        let clear = Cleared { lands: true, ..Cleared::default() };
        let change = TypeChange { clear, add: TypeLine::parse("Mountain", &lists), ..TypeChange::new(&lists) };
        change.apply(&mut line);
        assert_eq!(line.to_string(), "Land - Mountain");
    }

    #[test]
    fn every_creature_type_needs_a_creature() {
        let lists = lists();
        let all = TypeChange { every_creature: true, ..TypeChange::new(&lists) };
        let mut line = TypeLine::parse("Artifact Creature", &lists);
        all.apply(&mut line);
        assert!(line.has_subtype("Elf") && !line.has_subtype("Gate"));
        TypeChange { remove: TypeLine::parse("Elf", &lists), ..TypeChange::new(&lists) }.apply(&mut line);
        assert!(!line.has_subtype("Elf") && line.has_subtype("Bear"));
    }
}
