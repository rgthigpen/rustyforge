//! The key file: `claude.json` beside the settings, which only its owner may read. The program never makes it and never
//! writes into it.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::Value;

use super::api::Https;
use super::{Access, MODEL};

/// The largest key file that is read.
const MOST_BYTES: u64 = 4096;
/// The longest key and model name.
const MOST_KEY: usize = 300;
const MOST_MODEL: usize = 100;
/// The highest limit that a game can be given.
const MOST_DOLLARS: f64 = 1000.0;
/// How long the try of the key may take.
const PATIENCE: Duration = Duration::from_secs(10);

/// Where the key file is.
pub fn file() -> PathBuf {
    crate::decks::app_dir().join("claude.json")
}

/// Reads the key file and tries the key. `None` if there is none or it does not work: the game shows nothing of
/// that, only the program's console says why.
pub fn open(file: &Path) -> Option<Access> {
    open_with(file, Https::new)
}

/// [`open`], with the key tried where `talk` sends it, for the tests.
pub fn open_with(file: &Path, talk: impl FnOnce(String) -> Https) -> Option<Access> {
    if !file.exists() {
        return None;
    }
    // only whoever made the file can want to know, and never the key
    let refused = |why: &str| eprintln!("{}: {why}", file.display());
    let Some(kept) = read(file) else {
        refused("not read: it has to be {\"key\": \"...\"}, and may have \"model\" and \"dollars\"");
        return None;
    };
    let talk = talk(kept.key);
    let models = match talk.models(PATIENCE) {
        Ok(models) => models,
        Err(trouble) => {
            refused(trouble.text());
            return None;
        }
    };
    if !models.contains(&kept.model) {
        refused(&format!("this key has no model {}", kept.model));
        return None;
    }
    Some(Access { talk: Arc::new(talk), model: kept.model, dollars: kept.dollars })
}

/// What the key file says. No `Debug`: it has the key.
struct Kept {
    key: String,
    model: String,
    dollars: Option<f64>,
}

fn read(file: &Path) -> Option<Kept> {
    let open = std::fs::File::open(file).ok()?;
    keep_to_the_owner(&open);
    let mut text = String::new();
    open.take(MOST_BYTES + 1).read_to_string(&mut text).ok()?;
    if text.len() as u64 > MOST_BYTES { None } else { parse(&text) }
}

/// Takes away what others than the owner may do with the file.
#[cfg(unix)]
fn keep_to_the_owner(file: &std::fs::File) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = file.metadata()
        && meta.is_file()
        && meta.permissions().mode() & 0o177 != 0
    {
        // if this fails the key is still used: it is the user's own file
        let _ = file.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
}

#[cfg(not(unix))]
fn keep_to_the_owner(_file: &std::fs::File) {}

/// Fields that are not known are passed over. A value that makes no sense spoils the file: a limit that was meant is not
/// to be dropped.
fn parse(text: &str) -> Option<Kept> {
    // (an editor of Windows may put a mark before the text)
    let json: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
    let key = json["key"].as_str()?.trim();
    if key.is_empty() || key.len() > MOST_KEY || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let model = match &json["model"] {
        Value::Null => MODEL,
        named => named.as_str()?.trim(),
    };
    let named = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
    if model.is_empty() || model.len() > MOST_MODEL || !model.bytes().all(named) {
        return None;
    }
    let dollars = match &json["dollars"] {
        Value::Null => None,
        limit => Some(limit.as_f64().filter(|d| *d > 0.0 && *d <= MOST_DOLLARS)?),
    };
    Some(Kept { key: key.to_owned(), model: model.to_owned(), dollars })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_key_file_says() {
        let k = parse(r#"{"key": "abc", "other": 1}"#).unwrap();
        assert_eq!((k.key.as_str(), k.model.as_str(), k.dollars), ("abc", MODEL, None));
        let k = parse(r#"{"key": " abc\n", "model": "claude-haiku-5-5", "dollars": 2}"#).unwrap();
        assert_eq!((k.key.as_str(), k.model.as_str(), k.dollars), ("abc", "claude-haiku-5-5", Some(2.0)));
        assert!(parse("\u{feff}{\"key\": \"abc\"}").is_some());
        for bad in [
            "",
            "[]",
            "{}",
            r#"{"key": ""}"#,
            r#"{"key": "a b"}"#,
            r#"{"key": 1}"#,
            r#"{"key": "a", "model": "x/y"}"#,
            r#"{"key": "a", "dollars": 0}"#,
            r#"{"key": "a", "dollars": "2"}"#,
            r#"{"key": "a", "dollars": 1e9}"#,
        ] {
            assert!(parse(bad).is_none(), "{bad}");
        }
    }
}
