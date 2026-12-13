//! Type lines.

use std::collections::HashSet;
use std::fmt;

use crate::{CoreType, Supertype};

/// Every subtype name.
#[derive(Clone, Debug, Default)]
pub struct TypeLists {
    all: HashSet<String>,
    /// Those that contain a space, which need care when splitting a type line.
    multiword: Vec<String>,
    /// The same names by the heading they are under, in order.
    sections: Vec<(String, Vec<String>)>,
}

impl TypeLists {
    /// Reads `res/lists/TypeLists.txt`.
    pub fn parse(text: &str) -> Self {
        let all: HashSet<String> = text
            .lines()
            .map(crate::text::trim)
            .filter(|l| !l.is_empty() && !l.starts_with(['#', '[']))
            .map(|l| l.split(':').next().unwrap_or(l).to_owned())
            .collect();
        let mut sections: Vec<(String, Vec<String>)> = Vec::new();
        for line in text.lines().map(crate::text::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            match line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                Some(heading) => sections.push((heading.to_owned(), Vec::new())),
                None => sections
                    .iter_mut()
                    .last()
                    .into_iter()
                    .for_each(|(_, names)| names.push(line.split(':').next().unwrap_or(line).to_owned())),
            }
        }
        let mut multiword: Vec<String> = all.iter().filter(|l| l.contains(' ')).cloned().collect();
        // longest first, so a name never hides a longer one that starts with it
        multiword.sort_by_key(|n| std::cmp::Reverse(n.len()));
        Self { all, multiword, sections }
    }

    /// The names under a heading such as `CreatureTypes`.
    pub fn section(&self, heading: &str) -> &[String] {
        self.sections.iter().find(|(h, _)| h == heading).map_or(&[], |(_, names)| names)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.all.contains(name)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeLine {
    pub supertypes: Vec<Supertype>,
    pub core: Vec<CoreType>,
    pub subtypes: Vec<String>,
}

impl TypeLine {
    pub fn parse(text: &str, lists: &TypeLists) -> Self {
        let mut line = Self::default();
        let mut rest = text;
        while !rest.is_empty() {
            let word = lists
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

    fn add(&mut self, word: &str) {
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
        let lists = TypeLists::parse("[PlanarTypes]\nBolas's Meditation Realm\nAlara\n");
        let line = TypeLine::parse("Plane Bolas's Meditation Realm", &lists);
        assert_eq!(line.core, [CoreType::Plane]);
        assert_eq!(line.subtypes, ["Bolas's Meditation Realm"]);
    }
}
