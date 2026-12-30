# Releasing

The installers are built by the workflow `Release` on GitHub (`.github/workflows/release.yml`), which you start by
hand. It makes a draft release; you test it and publish it. Apps that are installed look at
`https://github.com/rgthigpen/rustyforge/releases/latest/download/latest.json` when they start, so publishing is what
sends an update to everybody.

## Before the key: a trial of every platform

`gh workflow run release.yml -f trial=true` (or Actions, Release, Run workflow, with "trial" ticked) checks and
tests everything and builds the installers for every platform, without the updater and its key, and makes no release:
the installers are only kept with the run, for a day. It shows that each platform builds before anything is signed.

## Once: the key for updates

An update is installed only if it is signed with your key. Make it, with no password if you like:

```
cargo install tauri-cli --locked --version "^2"
cargo tauri signer generate -w ~/rustyforge-updater.key
```

- Put the **public** key (`~/rustyforge-updater.key.pub`, one line) in `crates/rf-app/tauri.ship.json` in place of
  `REPLACE-WITH-PUBLIC-KEY: see docs/RELEASING.md`, and commit that.
- Store the **private** key and its password as secrets of the repository:

  ```
  gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/rustyforge-updater.key
  gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD     # type the password; leave it empty if there is none
  ```
- **Keep a backup of the private key** somewhere safe and apart from this computer. If it is lost, every app that is
  installed can never be updated again: people would have to install a new version by hand. Never commit it.

## Each release

1. Raise `version` in `[workspace.package]` of `Cargo.toml` (the app, its installers and `latest.json` all take it
   from there), and commit. An app only updates to a version that is higher than its own.
2. For new cards: put the new Forge commit in `crates/rf-app/FORGE_COMMIT`, in a checkout of Forge at that commit
   run `rf playable` here to see what the engine plays now (and `cargo test` with `FORGE_RES` pointing to it), and
   commit. The workflow takes the cards from that commit.
3. Push, then run the workflow: `gh workflow run release.yml` (or Actions, Release, Run workflow). It packs the
   cards and builds the installers on macOS (Apple silicon and Intel), Windows and Linux. Beside that it checks the code
   and tests the engine, the app and online play, in several jobs at once (`tools/app-tests.sh`). If all of it passes, it
   makes the draft release `vX.Y.Z` with the installers and `latest.json`. Its description lists what changed since
   the last release, one line for each commit (`tools/release.sh notes`); edit it in the draft if you want.
   Push no change of `.github/workflows` until the draft is there: GitHub does not let the workflow make a release of a
   commit whose workflows are not those of `main` ("Resource not accessible by integration").
4. Download the installers from the draft and try them on a computer you have. Check that the main menu shows the
   version, that cards load, that a game starts, and that two computers can play online (one opens a table, the
   other joins with the code; on two different networks if you can, such as one on a phone's hotspot). To test an update, install the previous release first, then
   publish the new one and start the old app: after a few seconds a line "Version X.Y.Z is ready" and "Restart" show
   in the main menu.
5. Publish the draft. Nobody gets the update before that.
6. If you run a server, update it now: apps with the new version refuse the old one ([SERVER.md](SERVER.md#updating)).

To try an installer on this computer without the key: `tools/ship.sh --local-trial` (FORGE_RES set as usual). The
installers are in `target/ship/bundle`. That build cannot update itself.

## Opening the app: it is not signed by Apple or Microsoft

The installers are not signed with a paid certificate (the updates are signed with your own key, which is a different
thing), so the systems warn the first time.

- **macOS**: the app is signed ad hoc. When it is opened for the first time, macOS says that it cannot check it for
  malicious software. Open System Settings, Privacy & Security, scroll down to the message about RustyForge and
  choose "Open Anyway". Or, in a terminal: `xattr -dr com.apple.quarantine /Applications/RustyForge.app`. This is
  needed once; updates that the app installs for itself do not ask again.
- **Windows**: SmartScreen says "Windows protected your PC". Choose "More info", then "Run anyway". The installer is
  for the current user only and needs no administrator rights.
- **Playing online**: the first time somebody opens or joins a table, Windows may ask whether RustyForge may use the
  network ("Windows Defender Firewall has blocked some features"). Allow it on private networks; without it a direct
  connection cannot be made, and the game goes through a relay, which is slower.
- **Linux**: make the AppImage executable (`chmod +x RustyForge_*.AppImage`) and run it. There is no `.deb`: the updater
  would hand it the AppImage.
