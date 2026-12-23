//! Updates: a few seconds after the start, in the background, the app looks for a newer version and downloads it.
//! The main menu says where that is ([`Status`]: looking, downloading, ready, up to date), so that a player who starts
//! a game at once knows a new version is on its way; a game is never touched. The player's "Restart" installs it. A
//! version that is not installed is downloaded again at the next start: installing it on quit could ask for a password
//! on macOS and Linux and would open the installer on Windows.

use std::sync::Mutex;
use std::time::Duration;

use forge_app::setup::{self, Settings};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::{Update, UpdaterExt};

/// How long the app has to start before it looks for an update.
const WAIT: Duration = Duration::from_secs(5);

/// A newer version that was downloaded, and waits.
struct Ready {
    update: Update,
    bytes: Vec<u8>,
}

/// Where the look for a newer version is, as the main menu shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    /// This build does not look, or the player turned it off.
    #[default]
    Off,
    /// About to look, or looking.
    Checking,
    /// A newer version is coming: how much of it is here, if the server said how big it is.
    Downloading { version: String, percent: Option<u8> },
    /// It is here and waits for a restart.
    Ready { version: String },
    /// There is nothing newer.
    Current,
    /// The look did not work (no internet, a server that does not answer, a bad download).
    Failed,
}

#[derive(Default)]
pub struct Updates {
    ready: Mutex<Option<Ready>>,
    status: Mutex<Status>,
}

impl Updates {
    /// The number of the version that waits for a restart.
    pub fn version(&self) -> Option<String> {
        self.ready.lock().ok()?.as_ref().map(|r| r.update.version.clone())
    }

    /// Where the look is now.
    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Installs the version that waits and starts the app again; an error if there is none or it did not work.
    pub fn restart(&self, app: &AppHandle) -> Result<(), String> {
        let ready = self.ready.lock().map_err(|e| e.to_string())?.take().ok_or("No update is ready.")?;
        ready.update.install(&ready.bytes).map_err(|e| e.to_string())?;
        app.restart()
    }
}

/// Whether this build knows where to look for updates and whom to trust: the `updater` of `tauri.ship.json`, which an
/// ordinary build does not have.
pub fn configured(config: &tauri::Config) -> bool {
    config.plugins.0.contains_key("updater")
}

/// Whether to look: the player did not turn it off, and this build can.
pub fn wanted(settings: &Settings, configured: bool) -> bool {
    configured && settings.auto_update
}

/// Tells the window where the look is (event `update_state`), and keeps it for a window that asks later.
fn set(app: &AppHandle, status: Status) {
    if let Ok(mut s) = app.state::<Updates>().status.lock() {
        if *s == status {
            return;
        }
        s.clone_from(&status);
    }
    let _ = app.emit("update_state", &status);
}

/// Looks, in a thread of its own after `WAIT`, if the build can and the settings say so. The menu says "checking"
/// from the start. Whatever goes wrong (no internet, a server that does not answer, a bad download) is a quiet line in
/// the menu and one for the developer.
pub fn watch(app: &AppHandle, configured: bool) {
    if !configured || !wanted(&setup::load(&setup::settings_file()), true) {
        return;
    }
    set(app, Status::Checking);
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("update".into()).spawn(move || {
        std::thread::sleep(WAIT);
        match tauri::async_runtime::block_on(look(&app)) {
            Ok(Some(version)) => eprintln!("Version {version} is ready"),
            Ok(None) => set(&app, Status::Current),
            Err(e) => {
                eprintln!("No update: {e}");
                set(&app, Status::Failed);
            }
        }
    });
    if let Err(e) = spawned {
        eprintln!("No thread to look for updates: {e}");
    }
}

async fn look(app: &AppHandle) -> Result<Option<String>, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else { return Ok(None) };
    let version = update.version.clone();
    set(app, Status::Downloading { version: version.clone(), percent: None });
    let mut got: u64 = 0;
    let bytes = update
        .download(
            |chunk, total| {
                got += chunk as u64;
                // in steps of 5%, so that the window is not told every few kilobytes
                if let Some(total) = total.filter(|t| *t > 0) {
                    let percent = u8::try_from((got * 100 / total).min(100)).unwrap_or(100) / 5 * 5;
                    set(app, Status::Downloading { version: version.clone(), percent: Some(percent) });
                }
            },
            || {},
        )
        .await
        .map_err(|e| e.to_string())?;
    *app.state::<Updates>().ready.lock().map_err(|e| e.to_string())? = Some(Ready { update, bytes });
    set(app, Status::Ready { version: version.clone() });
    let _ = app.emit("update", &version);
    // for trying an update without a click: install it as soon as it is here
    if std::env::var_os("RUSTYFORGE_INSTALL_UPDATE").is_some() {
        app.state::<Updates>().restart(app)?;
    }
    Ok(Some(version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_looks_only_when_it_can_and_may() {
        let on = Settings::default();
        let off = Settings { auto_update: false, ..Settings::default() };
        assert!(wanted(&on, true));
        assert!(!wanted(&off, true));
        // a build without the updater's keys never looks, whatever the settings say
        assert!(!wanted(&on, false));
        assert!(!configured(&tauri::Config::default()));
    }
}
