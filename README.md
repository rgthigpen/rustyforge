# RustyForge

A Rust rewrite of [Forge](https://github.com/Card-Forge/forge), the open-source Magic: The Gathering
rules engine. It reads Forge's card scripts as they are.

The engine can play 34,041 of Forge's 34,482 cards. The desktop app plays games of 2 to 4 or more
players, and Commander, against the computer; the terminal plays two-player games.

## Scope

In: the desktop game that `forge.sh` starts. Constructed, Commander and its variants, draft, sealed,
the deck editor, Planechase, and every card mechanic, including Adventure cards such as Bonecrusher Giant.

Out: the RPG mode that `forge-adventure.sh` starts (map, shops, bosses), Quest, Rogue Commander,
Planar Conquest and the mobile apps.

The goal is every card that can realistically be played. Only cards that need physical dexterity,
such as Chaos Orb, may stay out. A card the engine does not fully understand is refused, with the
reason, instead of being played wrong. `forge playable` lists what is left to build.

Forge decides how every card and rule works. This project does not interpret the rules of Magic; it
has to do what the Java code does, and `tools/lockstep.sh` checks that it does.

## Stages

1. **Card scripts** (done): parse and check every script, and match Forge's own parser.
2. **Rules engine** (works, growing): turns, the stack, combat, triggers and the most used effects.
3. **Comparison** (works): Forge's AI plays games, which are replayed here comparing every state.
4. **Breadth**: everything `forge playable` lists, each batch checked by the comparison. Then a
   stronger AI, then the UI.

## Install

Download the newest version from the
[latest release](https://github.com/rgthigpen/rustyforge/releases/latest): a `.dmg` for macOS
(`aarch64` for Apple silicon, `x64` for Intel), a setup program for Windows and an AppImage for Linux. The app brings its cards, and looks for a
newer version when it starts (it can be turned off in Settings). The installers are not signed with
a paid certificate, so macOS and Windows ask you to confirm the first time: see
[docs/RELEASING.md](docs/RELEASING.md).

## Use

You need Rust and a Forge checkout. By default the checkout is expected next to this folder, at
`../forge`; otherwise set `FORGE_RES` to its `forge-gui/res` folder.

```
cargo run --release -p forge-app --bin rustyforge             # the desktop app
cargo run --release -- play decks/red.dck decks/green.dck     # you play the first deck
cargo run --release -- sim decks/red.dck decks/green.dck 1000 # automatic games
cargo run --release -- playable                               # what works, and what is missing
cargo run --release -- show Bonecrusher Giant                 # one card as it was parsed
```

Decks use Forge's `.dck` format.

## Test

```
cargo test                                         # includes rules situations with known outcomes
cargo run --profile checked -- stress 10000        # random decks, checking the state all the time
tools/check.sh                                     # everything, before a change is done
```

Three tools compare with Forge itself. They need JDK 17 or later and any
`forge-gui-desktop-*-jar-with-dependencies.jar`, which only supplies libraries. None touches the
Forge checkout or a Forge profile.

- `tools/lockstep.sh FORGE_CHECKOUT FORGE_JAR [GAMES] [SEED] [KNOWN]` lets Forge's AI play random decks of
  playable cards and replays the games here. Life, zones, library order, permanents, the stack and
  combat have to be equal each time a player gets priority. Where they differ, this engine is wrong.
  With `DECIDES=random` in front, Java plays anything that its rules allow, and not only what its AI likes.
  With `OFFERS=true`, everything that each player could have done is compared as well.
- `tools/combats.sh FORGE_CHECKOUT FORGE_JAR [BOARDS] [SEED]` compares which attacks and blocks are allowed on
  random boards. It needs the classes that `tools/lockstep.sh` compiles.
- `tools/parity.sh FORGE_CHECKOUT FORGE_JAR` compares how both read every card script.

After updating the Forge checkout, refresh the list of effects, triggers and keywords:

```
tools/gen_enums.py ../forge > crates/forge-cards/src/generated.rs && cargo fmt
```

[docs/PORTING.md](docs/PORTING.md) explains how to add cards.
[docs/AI_BUGS.md](docs/AI_BUGS.md) lists what Forge's AI does wrong, for when ours is written.

## Layout

- `crates/forge-cards`: the script loader. `script.rs` splits files into faces and lines,
  `compile.rs` turns the lines into typed abilities.
- `crates/forge-engine`: the rules. `lower.rs` translates scripts into `rules.rs`, and refuses what
  it does not know. `state.rs` is a whole game as plain data, so cloning it gives a copy to search.
  Players answer every question by picking from a list (`decide.rs`).
- `crates/forge-cli`: the `forge` command.
- `crates/forge-app`: the desktop app (Tauri). `tools/ship.sh` builds its installers, `docs/RELEASING.md` says how
  a release is made.

## License

GPL-3.0-or-later, like Forge. Not affiliated with Wizards of the Coast.
