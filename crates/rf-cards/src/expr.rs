//! Amounts: numbers, SVar names and `Count$...` expressions.

/// A calculated amount, `scope>source$body/operator`. The engine gives the parts their meaning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expr {
    /// `Spawner`, `CastSA`, ...: the ability to evaluate this for, if not the current one.
    pub scope: Option<String>,
    /// `Count`, `SVar`, `TriggerCount`, `Targeted`, ...
    pub source: String,
    pub body: String,
    /// Arithmetic applied to the result: `Plus.1`, `Times.X`, ...
    pub operators: Vec<String>,
}

impl Expr {
    /// `None` if `text` has no `source$` part.
    pub fn parse(text: &str) -> Option<Self> {
        let (source, rest) = text.split_once('$')?;
        let (scope, source) = match source.split_once('>') {
            Some((scope, source)) => (Some(scope.to_owned()), source),
            None => (None, source),
        };
        if source.is_empty() || !source.chars().all(|c| c.is_ascii_alphanumeric() || "_.".contains(c)) {
            return None;
        }
        let mut pieces = rest.split('/');
        let body = pieces.next().unwrap_or_default().to_owned();
        Some(Self { scope, source: source.to_owned(), body, operators: pieces.map(str::to_owned).collect() })
    }

    /// `source$` plus the first word of the body, which decides what is counted.
    pub fn head(&self) -> String {
        let word = self.body.split([' ', '.', '$', '<', '_']).next().unwrap_or_default();
        format!("{}${word}", self.source)
    }
}

/// A number in a cost or keyword: fixed, or named and worked out later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Amount {
    Fixed(i32),
    Named(String),
}

impl Amount {
    pub fn parse(text: &str) -> Self {
        text.parse().map_or_else(|_| Self::Named(text.to_owned()), Self::Fixed)
    }
}

impl std::fmt::Display for Amount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Fixed(n) => write!(f, "{n}"),
            Self::Named(s) => f.write_str(s),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operators_follow_the_body() {
        let e = Expr::parse("SVar$X/Plus.1").unwrap();
        assert_eq!((e.source.as_str(), e.body.as_str()), ("SVar", "X"));
        assert_eq!(e.operators, ["Plus.1"]);
    }

    #[test]
    fn scope_names_another_ability() {
        let e = Expr::parse("Spawner>Sacrificed$CardPower").unwrap();
        assert_eq!((e.scope.as_deref(), e.source.as_str()), (Some("Spawner"), "Sacrificed"));
    }
}
