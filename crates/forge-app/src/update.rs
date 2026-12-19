//! Updates: a few seconds after the start, in the background, the app looks for a newer version and downloads it.
//! Nothing is shown but a line in the main menu, and a game is never touched. The player's "Restart" installs it. A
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

#[derive(Default)]
pub struct Updates(Mutex<Option<Ready>>);

impl Updates {
    /// The number of the version that waits for a restart.
    pub fn version(&self) -> Option<String> {
        self.0.lock().ok()?.as_ref().map(|r| r.update.version.clone())
    }

    /// Installs the version that waits and starts the app again; an error if there is none or it did not work.
    pub fn restart(&self, app: &AppHandle) -> Result<(), String> {
        let ready = self.0.lock().map_err(|e| e.to_string())?.take().ok_or("No update is ready.")?;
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

/// Looks, in a thread of its own after `WAIT`, if the build can and the settings say so. Whatever goes wrong (no
/// internet, a server that does not answer, a bad download) is a line for the developer and nothing else.
pub fn watch(app: &AppHandle, configured: bool) {
    if !configured {
        return;
    }
    let app = app.clone();
    let spawned = std::thread::Builder::new().name("update".into()).spawn(move || {
        std::thread::sleep(WAIT);
        if !wanted(&setup::load(&setup::settings_file()), true) {
            return;
        }
        match tauri::async_runtime::block_on(look(&app)) {
            Ok(Some(version)) => eprintln!("Version {version} is ready"),
            Ok(None) => {}
            Err(e) => eprintln!("No update: {e}"),
        }
    });
    if let Err(e) = spawned {
        eprintln!("No thread to look for updates: {e}");
    }
}

async fn look(app: &AppHandle) -> Result<Option<String>, String> {
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else { return Ok(None) };
    let bytes = update.download(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
    let version = update.version.clone();
    *app.state::<Updates>().0.lock().map_err(|e| e.to_string())? = Some(Ready { update, bytes });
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
