//! String helpers that match the Java ones the scripts were written against.

/// `String.trim()`: strips ASCII control characters and spaces, but not Unicode spaces.
pub fn trim(s: &str) -> &str {
    s.trim_matches(|c| c <= ' ')
}

/// `TextUtil.splitWithParenthesis`: splits on `sep` outside `open`/`close`, skipping empty
/// pieces. At most `limit` pieces; the last keeps any remaining separators.
pub fn split_nested(s: &str, sep: char, brackets: Option<(char, char)>, limit: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0u32, 0);
    for (i, c) in s.char_indices() {
        if let Some((open, close)) = brackets {
            if c == close && depth > 0 {
                depth -= 1;
            } else if c == open {
                depth += 1;
            }
        }
        if c == sep && depth == 0 && out.len() + 1 < limit {
            if i > start {
                out.push(&s[start..i]);
            }
            start = i + c.len_utf8();
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

/// `String.split(":")`: like `str::split`, without trailing empty pieces.
pub fn split_java(s: &str, sep: char) -> Vec<&str> {
    let mut out: Vec<_> = s.split(sep).collect();
    while out.len() > 1 && out.last() == Some(&"") {
        out.pop();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_split_keeps_bracketed_spaces() {
        let parts = split_nested("2 T Sac<1/Creature.Other/another creature>", ' ', Some(('<', '>')), usize::MAX);
        assert_eq!(parts, ["2", "T", "Sac<1/Creature.Other/another creature>"]);
    }

    #[test]
    fn limited_split_leaves_the_rest_in_the_last_piece() {
        assert_eq!(split_nested("1/Creature/a 1/1 token", '/', None, 3), ["1", "Creature", "a 1/1 token"]);
    }
}
