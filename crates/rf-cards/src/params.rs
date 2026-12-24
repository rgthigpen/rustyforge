//! `Key$ Value | Key$ Value` lists, the syntax of every ability line.

use crate::text::trim;

/// Parameters in script order. Names ignore case, as in Forge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Params(Vec<(String, String)>);

impl Params {
    /// Parses a line. Later duplicates win; they are returned as the second value.
    pub fn parse(line: &str) -> (Self, Vec<String>) {
        let mut params = Self::default();
        let mut duplicates = Vec::new();
        for piece in line.split('|') {
            let (key, value) = piece.split_once('$').unwrap_or((piece, ""));
            let (key, value) = (trim(key), trim(value));
            if key.is_empty() && value.is_empty() {
                continue;
            }
            if let Some(slot) = params.0.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
                duplicates.push(key.to_owned());
                value.clone_into(&mut slot.1);
            } else {
                params.0.push((key.to_owned(), value.to_owned()));
            }
        }
        (params, duplicates)
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Replaces or adds a value.
    pub fn set(&mut self, key: &str, value: &str) {
        self.remove(key);
        self.0.push((key.to_owned(), value.to_owned()));
    }

    pub fn remove(&mut self, key: &str) {
        self.0.retain(|(k, _)| !k.eq_ignore_ascii_case(key));
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_keep_later_dollar_signs() {
        let (p, dup) = Params::parse("DB$ Pump | NumAtt$ Count$Valid Creature.YouCtrl");
        assert_eq!(p.get("numatt"), Some("Count$Valid Creature.YouCtrl"));
        assert!(dup.is_empty());
    }
}
