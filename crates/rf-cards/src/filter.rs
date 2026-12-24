//! "Valid" expressions such as `Creature.YouCtrl+powerGE4,Planeswalker`.

/// Matches when any of its alternatives does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter(pub Vec<Alternative>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alternative {
    /// A leading `!` inverts the whole alternative.
    pub negated: bool,
    /// `Card`, `Permanent`, `Player`, a type name, ...
    pub base: String,
    /// Every property must hold.
    pub props: Vec<Property>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Property {
    pub negated: bool,
    pub name: String,
}

impl Filter {
    pub fn parse(text: &str) -> Self {
        Self(text.split(',').filter(|a| !a.is_empty()).map(Alternative::parse).collect())
    }
}

impl Alternative {
    fn parse(text: &str) -> Self {
        let (base, props) = text.split_once('.').unwrap_or((text, ""));
        let (negated, base) = strip_not(base);
        let props = props.split('+').filter(|p| !p.is_empty()).map(|p| {
            let (negated, name) = strip_not(p);
            Property { negated, name: name.to_owned() }
        });
        Self { negated, base: base.to_owned(), props: props.collect() }
    }
}

fn strip_not(s: &str) -> (bool, &str) {
    s.strip_prefix('!').map_or((false, s), |rest| (true, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alternatives_and_properties() {
        let f = Filter::parse("Creature.YouCtrl+!token,!Land");
        assert_eq!(f.0.len(), 2);
        assert_eq!(f.0[0].props[1], Property { negated: true, name: "token".into() });
        assert!(f.0[1].negated && f.0[1].props.is_empty());
    }
}
