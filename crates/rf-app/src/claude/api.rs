//! One request to the Messages API, and what can go wrong with it.

use std::time::Duration;

use serde_json::Value;

/// Sends a request to Claude. The real one goes to Anthropic; the tests have a stand-in.
pub trait Talk: Send + Sync {
    /// `body` is that of `POST /v1/messages`. Returns the message that came back, whatever its `stop_reason` is. Takes no
    /// longer than `most`, and tries once: trying again is up to who asks.
    fn send(&self, body: &Value, most: Duration) -> Result<Value, Trouble>;
}

/// Why no answer came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The key is not taken (401, 403).
    Key,
    /// There is no credit, or a limit of the account is reached (402, and the spend limits among 400 and 429). Trying
    /// again does not help.
    Credit,
    /// Too many requests, or too much going on there (429, 5xx), and how long to wait if it said so.
    Busy(Option<Duration>),
    /// There is no connection.
    Offline,
    /// No answer in time.
    Late,
    /// The request is not as it has to be (400 and the like), in the words of the API. Never has the key in it.
    Bad(String),
}

impl Trouble {
    /// Whether the same request may work a little later.
    pub fn passes(&self) -> bool {
        matches!(self, Self::Busy(_) | Self::Offline | Self::Late)
    }

    /// For the player at the table, in a few words.
    pub fn text(&self) -> &'static str {
        match self {
            Self::Key => "The key for Claude was refused.",
            Self::Credit => "There is no credit left for Claude.",
            Self::Busy(_) => "Claude is busy.",
            Self::Offline => "Claude can't be reached.",
            Self::Late => "Claude took too long.",
            Self::Bad(_) => "Claude didn't understand the question.",
        }
    }
}

/// Where the real requests go. Nothing else is ever sent the key.
const ANTHROPIC: &str = "https://api.anthropic.com";
/// The version of the API that the requests are written for.
const VERSION: &str = "2026-10-21";
/// The longest answer that is read.
const MOST_BYTES: u64 = 4 << 20;
/// The most characters of the API's words about a bad request that are kept.
const MOST_WORDS: usize = 300;
/// The most pages of the list of models that are read.
const MOST_PAGES: usize = 10;
/// How the API begins to say that the limit which the account's owner set is reached.
const USAGE_LIMIT: &str = "You have reached your specified API usage limits";

/// The real [`Talk`], with the key. It follows no redirect, so the key goes nowhere but to the address it was made for.
pub struct Https {
    /// Private, and in no `Debug`, error or log.
    key: String,
    base: String,
    agent: ureq::Agent,
}

impl std::fmt::Debug for Https {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Https({})", self.base)
    }
}

impl Https {
    /// To Anthropic.
    pub fn new(key: String) -> Self {
        let config = ureq::Agent::config_builder().https_only(true);
        Self::with(key, ANTHROPIC.to_owned(), config)
    }

    /// To a server on this computer, for the tests. No other address can be chosen.
    pub fn on_this_computer(key: String, port: u16) -> Self {
        let config = ureq::Agent::config_builder().proxy(None);
        Self::with(key, format!("http://127.0.0.1:{port}"), config)
    }

    fn with(key: String, base: String, config: ureq::config::ConfigBuilder<ureq::typestate::AgentScope>) -> Self {
        let config = config.http_status_as_error(false).max_redirects(0).user_agent("RustyForge").build();
        Self { key, base, agent: config.into() }
    }

    /// The ids of the models that this key can ask. Costs nothing.
    pub fn models(&self, most: Duration) -> Result<Vec<String>, Trouble> {
        let mut ids = Vec::new();
        let mut after: Option<String> = None;
        for _ in 0..MOST_PAGES {
            let mut url = format!("{}/v1/models?limit=1000", self.base);
            if let Some(after) = &after {
                url = format!("{url}&after_id={after}");
            }
            let request = self.agent.get(url).config().timeout_global(Some(most)).build();
            let answer = request.header("x-api-key", &self.key).header("anthropic-version", VERSION).call();
            let page = self.read(answer)?;
            let listed = page["data"].as_array().ok_or_else(|| Trouble::Bad("no list of models".to_owned()))?;
            ids.extend(listed.iter().filter_map(|m| m["id"].as_str().map(str::to_owned)));
            // only what can stand in an address as it is
            after = page["last_id"]
                .as_str()
                .filter(|_| page["has_more"] == true)
                .filter(|id| id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))
                .map(str::to_owned);
            if after.is_none() {
                break;
            }
        }
        Ok(ids)
    }

    /// The JSON of an answer that is one, or what went wrong. Of the errors of the library only their kind is used: their
    /// words could hold what was sent.
    fn read(&self, answer: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value, Trouble> {
        let mut answer = answer.map_err(|e| lost(&e))?;
        let status = answer.status().as_u16();
        let wait = answer
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(Duration::from_secs);
        let body = answer.body_mut().with_config().limit(MOST_BYTES).read_to_string();
        if (200..300).contains(&status) {
            let body = body.map_err(|e| lost(&e))?;
            return serde_json::from_str(&body).map_err(|_| Trouble::Bad("an answer that is no JSON".to_owned()));
        }
        let error: Value = body.ok().and_then(|b| serde_json::from_str(&b).ok()).unwrap_or_default();
        Err(trouble(status, &error, wait, &self.key))
    }
}

fn lost(e: &ureq::Error) -> Trouble {
    match e {
        ureq::Error::Timeout(_) => Trouble::Late,
        ureq::Error::Io(e) if matches!(e.kind(), std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock) => {
            Trouble::Late
        }
        ureq::Error::BodyExceedsLimit(_) => Trouble::Bad("an answer that is too long".to_owned()),
        _ => Trouble::Offline,
    }
}

/// What an answer with this status and error means.
fn trouble(status: u16, body: &Value, wait: Option<Duration>, key: &str) -> Trouble {
    let message = body["error"]["message"].as_str().unwrap_or_default();
    match status {
        401 | 403 => Trouble::Key,
        402 => Trouble::Credit,
        400 if message.starts_with(USAGE_LIMIT) => Trouble::Credit,
        429 if body["error"]["details"]["error_code"] == "enforced_spend_limit_reached" => Trouble::Credit,
        429 => Trouble::Busy(wait),
        408 | 409 | 500..=599 => Trouble::Busy(wait),
        _ => {
            let words = if message.is_empty() { format!("status {status}") } else { message.to_owned() };
            let words = if key.is_empty() { words } else { words.replace(key, "…") };
            Trouble::Bad(words.chars().take(MOST_WORDS).collect())
        }
    }
}

impl Talk for Https {
    fn send(&self, body: &Value, most: Duration) -> Result<Value, Trouble> {
        let url = format!("{}/v1/messages", self.base);
        let request = self.agent.post(url).config().timeout_global(Some(most)).build();
        let answer = request
            .header("x-api-key", &self.key)
            .header("anthropic-version", VERSION)
            .header("content-type", "application/json")
            .send(body.to_string());
        self.read(answer)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_a_status_means() {
        let of = |status, body: Value| trouble(status, &body, Some(Duration::from_secs(7)), "sekret");
        assert_eq!(of(401, json!({})), Trouble::Key);
        assert_eq!(of(403, json!({})), Trouble::Key);
        assert_eq!(of(402, json!({})), Trouble::Credit);
        let limit = format!("{USAGE_LIMIT}. Come back later.");
        assert_eq!(of(400, json!({ "error": { "message": limit } })), Trouble::Credit);
        let spent = json!({ "error": { "details": { "error_code": "enforced_spend_limit_reached" } } });
        assert_eq!(of(429, spent), Trouble::Credit);
        assert_eq!(of(429, json!({})), Trouble::Busy(Some(Duration::from_secs(7))));
        for status in [408, 409, 500, 503, 529] {
            assert!(matches!(of(status, json!({})), Trouble::Busy(_)), "{status}");
        }
        assert_eq!(of(404, json!({ "error": { "message": "no sekret here" } })), Trouble::Bad("no … here".into()));
        assert_eq!(of(302, json!({})), Trouble::Bad("status 302".into()));
        let long = of(400, json!({ "error": { "message": "x".repeat(1000) } }));
        assert_eq!(long, Trouble::Bad("x".repeat(MOST_WORDS)));
    }
}
