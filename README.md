# RustyForge

A Magic: The Gathering game for the desktop, written in Rust, for playing and testing decks against the computer and
with friends. It plays 34,232 of the 34,482 cards that have scripts.

RustyForge began as a rewrite of [Forge](https://github.com/Card-Forge/forge) and still reads Forge's card scripts,
but it is its own program now: its own rules engine, computer player, table and menus. See
[Credits](#credits-and-license).

## What you can play

- **Constructed:** one on one or free-for-all, in Standard, Pioneer, Modern, Legacy, Vintage, Pauper, Historic and
  more.
- **Commander** and its variants: Brawl, Oathbreaker, Tiny Leaders and Duel Commander.
- **Planechase**, with each player's own planar deck, or one deck shared by the whole table.
- **Draft and sealed**, from any set with boosters, mixed packs or your own cubes, followed by three rounds against
  your pod. Commander draft is in progress.
- **Online with friends**: one player opens a table and the others join with a short code. Their computers connect
  directly, with a relay as a fallback.

It also has a deck builder with Scryfall-style search, deck stats, and import and export; two looks, Anvil and Neon;
avatars from any card's art; a game log; and undo to the start of the turn. Card pictures come from Scryfall. The app
updates itself when a new version is out.

## Install

Download the newest version from the [latest release](https://github.com/rgthigpen/rustyforge/releases/latest):

- macOS: the `.dmg`, `aarch64` for Apple silicon or `x64` for Intel.
- Windows: the setup program.
- Linux: the AppImage.

The installers are not signed with a paid certificate, so macOS and Windows ask you to confirm the first time. See
[docs/RELEASING.md](docs/RELEASING.md#opening-the-app-it-is-not-signed-by-apple-or-microsoft).

## How it works

- **Rules.** The engine follows the Comprehensive Rules and each card's Oracle text. A card it cannot play correctly is
  refused, with the reason, rather than played wrong. `forge playable` lists what is left.
- **Checked against Forge.** Recorded games of Forge's are replayed step by step and compared at every point a player
  gets priority. Today 28,177 of 29,050 recordings match completely; most of the rest stop where Forge's own AI
  breaks the rules. Where Forge itself breaks the rules, RustyForge follows the rules instead:
  [docs/PORTING.md](docs/PORTING.md#java-bugs-we-fixed) lists each fix and its evidence.
- **The computer player** is written for this game. It plays ahead on copies of the game, plays out combat, and is
  meant to be a reasonable, fair opponent for testing decks: it never looks at hidden cards. Mistakes of Forge's AI
  that ours must not repeat are in [docs/AI_BUGS.md](docs/AI_BUGS.md).

## Build from source

You need Rust and the card data: a checkout of Forge, whose `forge-gui/res` folder holds the card scripts. By default
it is expected next to this folder, at `../forge`; otherwise set `FORGE_RES` to its `forge-gui/res` folder.

```
cargo run --release -p forge-app --bin rustyforge             # the desktop app
cargo run --release -- play decks/red.dck decks/green.dck     # a game in the terminal
cargo run --release -- sim decks/red.dck decks/green.dck 1000 # games between computer players
cargo run --release -- playable                               # which cards play, and what is missing
cargo run --release -- show Bonecrusher Giant                 # one card as the engine reads it
```

Decks are `.dck` files.

## Test

```
cargo test                                         # the engine, the computer player and the app
cargo run --profile checked -- stress 10000        # random decks, checking the game state all the time
tools/check.sh                                     # everything, before a change is done
```

The comparison with Forge needs JDK 17 or later and a Forge build. None of these tools changes the Forge checkout or
a Forge profile.

- `tools/lockstep.sh` records games of Forge's and replays them here.
- `tools/combats.sh` compares which attacks and blocks are allowed on random boards.
- `tools/parity.sh` compares how both read every card script.
- `tools/limited/compare.sh` compares booster packs, drafts and sealed pools.

[docs/PORTING.md](docs/PORTING.md) explains how to add cards. [docs/RELEASING.md](docs/RELEASING.md) explains how a
release is made.

## Layout

- `crates/forge-cards`: reads card scripts into typed abilities.
- `crates/forge-engine`: the rules. A whole game is plain data, so a copy of it can be searched.
- `crates/forge-ai`: the computer player. `crates/forge-ai-base` is the last accepted version, which a new one has to
  beat (`forge bench`).
- `crates/forge-net`: the connection for online play.
- `crates/forge-app`: the desktop app (Tauri), with its table, menus, deck builder, draft and online play.
- `crates/forge-cli`: the `forge` command for the terminal.
- `tools`: the comparison with Forge, packing the cards, and building the installers.

## Credits and license

[Forge](https://github.com/Card-Forge/forge) is where RustyForge started. Its card scripts are the source of every
card's behaviour here, and its Java code was the first model for the rules; thanks to everyone who has written them.
RustyForge is not part of Forge and is not supported by its developers.

Licensed under GPL-3.0-or-later, as Forge is. Fonts: Grenze and Grenze Gotisch, and the Mana font by Andrew Gioia,
all under the SIL OFL 1.1 (see `crates/forge-app/NOTICE`). Magic: The
Gathering is © Wizards of the Coast; RustyForge is not affiliated with or endorsed by Wizards of the Coast.
