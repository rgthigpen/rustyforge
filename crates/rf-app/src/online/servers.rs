//! The servers that a player has added: what each is called, its address and the password that opens a table on it. Kept
//! in a file of its own, which only its owner may read. The password is never given to the page (`Servers::shown`), never
//! logged and never printed.

use std::path::Path;

use rf_net::Address;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::proto::MOST_NAME;

/// Most servers that are kept.
pub const MOST_SERVERS: usize = 20;
/// The longest password that is kept, in characters.
const MOST_PASSWORD: usize = 200;

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub name: String,
    /// The server's own address, without a table's code.
    pub address: String,
    pub password: String,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server").field("name", &self.name).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Servers {
    pub list: Vec<Server>,
    /// The address of the server that tables are opened on; none for this computer.
    pub chosen: Option<String>,
}

/// The address of the server that a text means; a table's address means the server it is on.
pub fn server_of(text: &str) -> Result<String, String> {
    let address: Address = text.parse().map_err(|_| "That is not a whole address".to_owned())?;
    Ok(Address::server(address.server).to_string())
}

/// A server's name as people's names are cleaned: no control characters, one space between words, not too long.
fn clean_name(raw: &str) -> String {
    let seen: String = raw.chars().filter(|c| c.is_whitespace() || !c.is_control()).collect();
    let words: Vec<&str> = seen.split_whitespace().collect();
    let joined: String = words.join(" ").chars().take(MOST_NAME).collect();
    joined.trim().to_owned()
}

impl Servers {
    fn at(&self, address: &str) -> Option<usize> {
        let wanted = server_of(address).ok()?;
        self.list.iter().position(|s| s.address == wanted)
    }

    /// The server that an address (of it or of one of its tables) is of, if it was added.
    pub fn find(&self, address: &str) -> Option<&Server> {
        self.at(address).map(|i| &self.list[i])
    }

    /// Adds a server, or changes the one at `old`. No password, or an empty one, keeps the one that is there. The server
    /// is chosen.
    pub fn save_one(
        &mut self,
        old: Option<&str>,
        name: &str,
        address: &str,
        password: Option<&str>,
    ) -> Result<(), String> {
        let name = clean_name(name);
        if name.is_empty() {
            return Err("Give the server a name".into());
        }
        let address = server_of(address)?;
        let password = password.filter(|p| !p.is_empty());
        if password.is_some_and(|p| p.chars().count() > MOST_PASSWORD) {
            return Err("That password is too long".into());
        }
        let i = old.and_then(|o| self.at(o));
        if self.list.iter().enumerate().any(|(n, s)| Some(n) != i && s.address == address) {
            return Err("That server is in the list".into());
        }
        if let Some(i) = i {
            let s = &mut self.list[i];
            (s.name, s.address) = (name, address.clone());
            if let Some(p) = password {
                p.clone_into(&mut s.password);
            }
        } else {
            if self.list.len() >= MOST_SERVERS {
                return Err("There is no room for another server".into());
            }
            let password = password.ok_or("The password is missing")?.to_owned();
            self.list.push(Server { name, address: address.clone(), password });
        }
        self.chosen = Some(address);
        Ok(())
    }

    pub fn forget(&mut self, address: &str) {
        if let Some(i) = self.at(address) {
            let gone = self.list.remove(i);
            if self.chosen.as_ref() == Some(&gone.address) {
                self.chosen = None;
            }
        }
    }

    pub fn choose(&mut self, address: Option<&str>) {
        self.chosen = address.and_then(|a| self.at(a)).map(|i| self.list[i].address.clone());
    }

    /// What the page may know: never a password.
    pub fn shown(&self) -> Value {
        let list: Vec<Value> = self
            .list
            .iter()
            .map(|s| json!({ "name": s.name, "address": s.address, "password": !s.password.is_empty() }))
            .collect();
        json!({ "list": list, "chosen": self.chosen })
    }
}

/// The file; none or a damaged one is no servers.
pub fn load(path: &Path) -> Servers {
    let mut servers: Servers =
        std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    servers.list.truncate(MOST_SERVERS);
    servers
}

/// Writes the file in one piece, readable by this user only.
pub fn save(path: &Path, servers: &Servers) -> Result<(), String> {
    let text = serde_json::to_string(servers).map_err(|e| e.to_string())?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    use std::io::Write;
    let mut file = options.open(&tmp).map_err(|e| e.to_string())?;
    file.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    drop(file);
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Addresses of servers: of the keys made of one repeated byte, those that are a key at all.
    fn some(n: usize) -> Vec<String> {
        let all = (0..=u8::MAX).map(|b| Address::server(rf_net::ServerId([b; 32])).to_string());
        let some: Vec<String> = all.filter(|a| a.parse::<Address>().is_ok()).take(n).collect();
        assert_eq!(some.len(), n);
        some
    }

    // two servers, and a table of the first
    fn addresses() -> (String, String, String) {
        let all = some(2);
        let table = all[0].parse::<Address>().unwrap().table(rf_net::Code::generate()).to_string();
        (all[0].clone(), all[1].clone(), table)
    }

    #[test]
    fn a_table_address_means_its_server() {
        let (a, _, table) = addresses();
        assert_eq!(server_of(&table).unwrap(), a);
        assert_eq!(server_of(&a.to_lowercase().replace('-', " ")).unwrap(), a);
        assert!(server_of("K7MQ2-XRD4B").is_err());
        assert!(server_of(&a[..a.len() - 1]).is_err());
    }

    #[test]
    fn adding_changing_and_forgetting() {
        let (a, b, table) = addresses();
        let mut s = Servers::default();
        assert!(s.save_one(None, "  ", &a, Some("p")).is_err());
        assert!(s.save_one(None, "Friday", "nonsense", Some("p")).is_err());
        assert!(s.save_one(None, "Friday", &a, None).is_err());
        s.save_one(None, "  Friday \u{7} server  ", &table, Some("tin mug")).unwrap();
        assert_eq!(s.list[0].name, "Friday server");
        assert_eq!(s.chosen.as_deref(), Some(a.as_str()));
        assert!(s.save_one(None, "Again", &a, Some("p")).is_err());
        // an unchanged password box keeps it
        s.save_one(Some(&a), "Sunday", &b, Some("")).unwrap();
        assert_eq!((s.list[0].address.as_str(), s.list[0].password.as_str()), (b.as_str(), "tin mug"));
        assert!(!s.shown().to_string().contains("tin mug"));
        assert!(!format!("{s:?}").contains("tin mug"));
        assert!(s.find(&b).is_some() && s.find(&a).is_none());
        s.forget(&b);
        assert!(s.list.is_empty() && s.chosen.is_none());
    }

    #[test]
    fn at_most_twenty_and_a_file_of_its_owner() {
        let mut s = Servers::default();
        let all = some(MOST_SERVERS + 1);
        for a in &all[..MOST_SERVERS] {
            s.save_one(None, &"x".repeat(40), a, Some("p")).unwrap();
        }
        assert_eq!(s.list[0].name.chars().count(), MOST_NAME);
        assert!(s.save_one(None, "one more", &all[MOST_SERVERS], Some("p")).is_err());
        let path = std::env::temp_dir().join(format!("rf-servers-{}", std::process::id())).join("servers.json");
        save(&path, &s).unwrap();
        assert_eq!(load(&path), s);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
