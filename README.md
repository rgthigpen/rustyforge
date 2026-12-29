# RustyForge

RustyForge is a Magic: The Gathering game for the desktop, written in Rust. You can play and test decks against the
computer or with friends online. It plays 34,242 of the 34,493 cards in its card library.

## Game types

- Constructed, one on one or free-for-all, in Standard, Pioneer, Modern, Legacy, Vintage, Pauper, Historic and other
  formats. In a match of three or five games you can sideboard between them.
- Commander, Brawl, Oathbreaker, Tiny Leaders and Duel Commander.
- Planechase. Each player brings their own planar deck, or the table shares one.
- Draft and sealed from any set with boosters, from packs you mix yourself, or from your own cubes. After the draft you
  play three rounds against the rest of your pod. Commander sets are drafted for tables of up to four.
- Puzzles. There are 383 boards with a goal, such as winning this turn. You can restart one at any time, and the list
  shows which ones you have solved.
- Online games, drafts and sealed with friends. One player opens a table and the others join with a short code. Every
  player's computer has a part in the shuffle and checks the match afterwards.
- Tables and tournaments on a [server of your own](docs/SERVER.md), for when nobody at the table should run the game.

The app also has a deck builder with Scryfall-style search, deck stats, import and export. There are six looks to
choose from: Anvil, Neon, Basic dark, Basic light, 8-bit and 16-bit. You can use any card's art as your avatar. Games
keep a log, and you can undo back to the start of the turn. Card pictures come from Scryfall, and the app updates
itself when a new version comes out.

## Install

Get the newest version from the [latest release](https://github.com/rgthigpen/rustyforge/releases/latest):

- macOS: the `.dmg` file, `aarch64` for Apple silicon or `x64` for Intel
- Windows: the setup program
- Linux: the AppImage

**You will have to allow RustyForge the first time.** The installers are not signed with a paid certificate, so macOS
and Windows warn that they don't know who made the app:

- **Windows** says "Windows protected your PC" when you start the setup program. Choose "More info", then "Run anyway".
- **macOS** says that it can't check the app for malicious software when you first open it. Choose "Done", open System
  Settings, Privacy & Security, scroll down to the message about RustyForge and choose "Open Anyway".
- **Linux** shows no warning, but the AppImage has to be made executable: `chmod +x RustyForge_*.AppImage`.

Only download RustyForge from the releases page above.

## The rules and the computer player

The engine follows the Comprehensive Rules and each card's Oracle text. If it can't play a card correctly, it leaves
the card out and says why. `rf playable` lists those cards. Recorded games are replayed after every change to check
that the engine still plays them the same way.

The computer player plays ahead on copies of the game and plays out combats before it attacks or blocks. It aims to be
a fair, reasonable opponent for testing decks. It never looks at cards it isn't allowed to see.

## Build from source

You need Rust and the card data folder (`forge-gui/res` in a checkout of Forge). Put the checkout next to this folder
as `../forge`, or set `FORGE_RES` to its `forge-gui/res` folder.

```
cargo run --release -p rf-app --bin rustyforge                # the desktop app
cargo run --release -- play decks/red.dck decks/green.dck     # a game in the terminal
cargo run --release -- sim decks/red.dck decks/green.dck 1000 # computer against computer
cargo run --release -- playable                               # which cards play, and what is missing
cargo run --release -- show Bonecrusher Giant                 # one card as the engine reads it
```

Decks are `.dck` files.

## Test

```
cargo test                                         # the engine, the computer player and the cards
cargo run --profile checked -- stress 10000        # random decks, checking the game state as they play
tools/check.sh                                     # everything, before a change goes in
```

Every pull request is tested on GitHub (`.github/workflows/pull-request.yml`) and has to pass before it is merged.

[docs/PORTING.md](docs/PORTING.md) explains how cards are added and how the recorded games are made and checked.
[docs/RELEASING.md](docs/RELEASING.md) explains how a release is made.

## Layout

- `crates/rf-cards` reads card scripts into typed abilities.
- `crates/rf-engine` is the rules engine. A whole game is plain data, so the computer player can copy it and look
  ahead.
- `crates/rf-ai` is the computer player. `crates/rf-ai-base` is the last accepted version, and a new version has to
  beat it (`rf bench`).
- `crates/rf-net` connects players for online games.
- `crates/rf-app` is the desktop app (Tauri): the table, menus, deck builder, draft and online play.
- `crates/rf-cli` is the `rf` command for the terminal.
- `tools` holds the scripts for checks, packing the cards and building the installers.

## Credits and license

RustyForge started from [Forge](https://github.com/Card-Forge/forge). Its card scripts are where our card list and the
first version of each card's logic came from. Thanks to everyone who wrote them. RustyForge is a separate project and
isn't supported by Forge's developers.

RustyForge is licensed under GPL-3.0-or-later. It uses the Grenze and Grenze Gotisch fonts and Andrew Gioia's Mana
font, all under the SIL Open Font License 1.1 (see `crates/rf-app/NOTICE`). Magic: The Gathering is © Wizards of the
Coast. RustyForge is not affiliated with or endorsed by Wizards of the Coast.
