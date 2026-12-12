# RustyForge

A Rust rewrite of [Forge](https://github.com/Card-Forge/forge), the open-source Magic: The Gathering
rules engine. It reads Forge's card scripts as they are.

**Nothing is playable yet.** So far it loads every card and token script into typed data.

## Scope

In: the desktop game that `forge.sh` starts. Constructed, Commander and its variants, draft, sealed,
the deck editor, and every card mechanic, including Adventure cards such as Bonecrusher Giant.

Out: the RPG mode that `forge-adventure.sh` starts (map, shops, bosses), Quest, Rogue Commander,
Planar Conquest and the mobile apps.

## Stages

1. **Card scripts** (done): parse and check every script, and match Forge's own parser.
2. **Rules engine**: turns, the stack, combat and the most used effects, playable as text.
3. **Comparison**: replay recorded Java games and compare the state after each step.
4. **Breadth**: layers, replacement effects and the long tail of cards. Then AI, then the UI.

## Use

You need Rust and a Forge checkout. By default the checkout is expected next to this folder, at
`../forge`; otherwise set `FORGE_RES` to its `forge-gui/res` folder.

```
cargo run --release -- check -v              # problems in the scripts
cargo run --release -- show Bonecrusher Giant
cargo run --release -- coverage              # what the engine has to support, most used first
```

`tools/parity.sh FORGE_CHECKOUT FORGE_JAR` runs Forge's parser and this one over every script and
compares the results. It needs JDK 17 or later.

After updating the Forge checkout, refresh the list of effects, triggers and keywords:

```
tools/gen_enums.py ../forge > crates/forge-cards/src/generated.rs && cargo fmt
```

## Layout

- `crates/forge-cards`: the script loader. `script.rs` splits files into faces and lines,
  `compile.rs` turns the lines into typed abilities.
- `crates/forge-cli`: the `forge` command.

## License

GPL-3.0-or-later, like Forge. Not affiliated with Wizards of the Coast.
