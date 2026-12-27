# The RustyForge server

A program that holds many tables for people who play over the internet. Nobody at a table runs it, so nobody at the
table can look into the others' cards or remove them to win, and the game does not end when a player's computer does.

The app cannot open or join a server's table yet: the screens for it are not made. The robot can (`dev/robot.rs`).

## Start

From a checkout of the commit that the players' app was released from:

    docker compose -f docker/compose.yaml up -d --build
    docker compose -f docker/compose.yaml logs

The first build downloads the two base images, the Rust crates and Forge's card folder, and compiles for some minutes.
It needs about 2 GB of free memory; the finished image has about 240 MB. A running server needs 1 GB and more for its
tables (40 tables of Commander: 2.3 GB).

The log shows the server's **address** (`RFS1-...`). It is not a secret. The **password**, needed to open a table, is
made the first time and kept in the data volume:

    docker compose -f docker/compose.yaml exec rustyforge cat /data/password

To choose it yourself, set `RUSTYFORGE_PASSWORD`. To have it printed at the start, add `--show-password`.

Without Docker: `cargo run --release -p rf-app --no-default-features --bin rustyforge-server -- --res FORGE_RES`.

## Settings

| variable | flag | default |
|---|---|---|
| `RUSTYFORGE_DATA` | `--data` | `/data` in the image |
| `RUSTYFORGE_PASSWORD` | `--password` | made and kept |
| `RUSTYFORGE_TABLES` | `--tables` | 40 |
| `RUSTYFORGE_AWAY_MINUTES` | `--away-minutes` | 5 |
| `RUSTYFORGE_PORT` | `--port` | 4433 in the image |
| `RUSTYFORGE_RELAY` | `--relay` | the public relays; an `https://` address of your own |

`--relay off` uses no relay. Then only a program that is given the server's IP address finds it, which the app is not.

Connections are found through public relays, and go directly where the routers allow it. Publishing the UDP port helps
with that; `network_mode: host` may help more.

## What it does at a table

- Opening a table needs the password. Joining one needs only its address (the server's and the table's code).
- Who opened the table sets it up and starts it. If they leave in the lobby, whoever sat down longest ago does.
- During a match nobody can be removed, but somebody who has been away for 5 minutes, by anybody at the same match.
  They forfeit; no computer ever takes a person's place.
- A table that nobody is connected to for 30 minutes is closed, and one that is over and empty at once.
- The log names tables by number only: no names, decks, hands, codes, tokens or passwords.

## What it cannot prevent

- **Whoever runs the machine can read every hand**: the game is in the program's memory. Choose a host that all
  players trust.
- Players telling each other what they hold, or somebody playing for somebody else.
- A changed app can tell lies about its own version. It still only gets what its seat may see.
- Somebody with the password can open tables up to the limit and keep others from opening theirs.

## Stopping and starting again

Tables are kept. Stop the program, restart the machine or lose the process: at the next start every table is there with
its number and code, and the games go on where they were. The players' programs try again for 5 minutes by themselves;
after that they can go back to the table by hand. Somebody who was away starts their 5 minutes anew.

- A program that is stopped loses nothing. One that is killed may lose what was done in its very last instant before the
  table was written down (a Start pressed in the lobby, say), which is then done again.
- After a **power cut** or a crash of the machine, the last second or so of the games may be missing. Such a game goes on
  from a little earlier, and the check after the match counts it as unknown.
- A table that cannot be brought back (damaged files, or another version of the program wrote them) is moved aside in
  the data volume, the log says `table N: not brought back`, and the server runs on. It is removed after 14 days.

## Keeping it

The data volume has the server's key and password, and in `tables/` what every running table holds: **the decks and the
shuffle of every game, so who can read it can read every hand**. Who has the key can pose as your server: keep the
volume to yourself. If the key is lost, the server has a new address.

## Updating

Server and app must be the same version, or they refuse each other. When the app has a new release, check out its
commit and run `up -d --build` again. The address and password stay.

**Updating ends the tables that are running**: what one version saved, the next cannot use. Update when nobody plays.
