# The RustyForge server

A program without a window that holds many tables for people who play over the internet. Nobody at a table runs it, so
nobody at the table can look into the others' cards or remove them to win, and a game does not end when a player's
computer does. It is also what tournaments are played on.

- [What you need](#what-you-need)
- [Start it with Docker](#start-it-with-docker)
- [Use it from the app](#use-it-from-the-app)
- [Settings](#settings)
- [The password](#the-password)
- [Network](#network)
- [Day to day](#day-to-day): logs, stopping, restarting
- [Updating](#updating)
- [Backup and moving to another computer](#backup-and-moving-to-another-computer)
- [Without Docker](#without-docker)
- [Rules at a table](#rules-at-a-table) and [in a tournament](#rules-in-a-tournament)
- [What it cannot prevent](#what-it-cannot-prevent)
- [When something does not work](#when-something-does-not-work)

## What you need

- **The same version as the players.** Server and app refuse each other unless they were built from the same source and
  read the same cards. Use the commit of the release that the players have. The server came after 0.2.0, so that release
  cannot use one.
- **Memory:** about 1 GB for the program and its cards, however many tables there are, and then some for each table that
  is played. 40 four-player Commander tables at once took 2.3 GB in all. Building the image needs about 2 GB free.
- **Disk:** the image has about 240 MB. The build leaves several GB in Docker's build cache.
- **Internet:** the server has to reach out to the internet. Nothing has to reach in: no port has to be opened on your
  router ([Network](#network)).
- **Docker** with Compose, or a Rust compiler to run it [without Docker](#without-docker).

One server holds up to 40 tables at once. There is no need for a second one for a second game.

## Start it with Docker

There is no ready-made image: it is built on your machine, from a checkout of the version that the players have.

```bash
git clone https://github.com/rgthigpen/rustyforge
cd rustyforge
git checkout vX.Y.Z      # the version that the app's main menu shows
docker compose -f docker/compose.yaml up -d --build
```

The first build downloads two base images, the Rust crates and Forge's card folder, and compiles for some minutes. Then
the server starts, reads its cards for a few seconds, and says where it is:

```bash
docker compose -f docker/compose.yaml logs
```

```
address RFS1-...
the password is in /data/password
```

- The **address** is how the app finds the server. It is no secret, and stays the same as long as the server's data does.
- The **password** is needed to open a table. Show it with:

```bash
docker compose -f docker/compose.yaml exec rustyforge cat /data/password
```

The server starts again by itself when it crashes or Docker starts, until you stop it.

## Use it from the app

In the main menu, "Online with friends":

- **Add the server** once: "Add server", then its address, a name for it, and the password if you will open tables.
- **Open a table:** choose the server on the line "host on", then "Open table", "Draft or sealed" or "Tournament".
  "Copy" gives the table's address, to send to the others.
- **Join a table:** paste the table's address where a code goes, and "Join". That needs neither the password nor the
  server in your list.
- **Go back** after the app was closed: the same screen offers the table again.

Give the password only to people who may open tables. Everybody else needs only a table's address. Who has that address
can sit down at the table, so treat it like an invitation.

The app keeps its servers and their passwords in `servers.json` in its own folder, which only your user can read.

## Settings

With Docker, write them into a file `docker/.env`, next to `compose.yaml`. Git leaves that file alone, so an update does
not touch it. Set only what you want to change:

```
RUSTYFORGE_PASSWORD=choose-your-own
RUSTYFORGE_TABLES=10
RUSTYFORGE_AWAY_MINUTES=5
```

Then run `docker compose -f docker/compose.yaml up -d` again. The server restarts with the new settings, and tables that
are running go on.

| in `docker/.env` | flag | if not set | what it is |
|---|---|---|---|
| `RUSTYFORGE_PASSWORD` | `--password` | made and kept | [the password](#the-password) for opening tables |
| `RUSTYFORGE_TABLES` | `--tables` | 40 | most tables at once |
| `RUSTYFORGE_AWAY_MINUTES` | `--away-minutes` | 5 | how long somebody must be away before others may remove them |
| `RUSTYFORGE_PORT` | `--port` | 4433; without Docker any | the UDP port ([Network](#network)) |
| `RUSTYFORGE_RELAY` | `--relay` | the public relays | `https://` address of a relay of your own |

The flags are for running it [without Docker](#without-docker), where the variables work too. Two more settings are only
of use there, because the image has them set:

| variable | flag | if not set | what it is |
|---|---|---|---|
| `RUSTYFORGE_DATA` | `--data` | `rustyforge-server` in the current folder | where the server keeps everything |
| `FORGE_RES` | `--res` | `../forge/forge-gui/res` | the folder with the cards |

A flag goes before a variable. Flags that do something else: `--show-password` prints the password at the start,
`--health` tells by its exit code whether the server of this data folder is running, and `--stamp` prints the version
that is compared with the players' app.

If a setting that has to be a number is none, the server does not start, and its log only shows the list of flags.

## The password

If you do not set one, the server makes one at its first start and keeps it in its data. A password that you set is used
instead.

To have a **new one made**, delete the old one and restart:

```bash
docker compose -f docker/compose.yaml exec rustyforge rm /data/password
docker compose -f docker/compose.yaml restart
```

To **choose another**, change `RUSTYFORGE_PASSWORD` and run `up -d`. Either way, tables that are open go on, and whoever
opened one keeps it. People who open tables put the new password into the app with "Change" next to the server's name.

Each wrong guess costs two seconds. That slows guessing down but does not stop it, so do not choose a short word.

## Network

The server registers its address with a public lookup service, and the app finds it there. The two then connect directly
if the routers between them allow it, else through a public relay. Everything is encrypted from the app to the server; a
relay cannot read it. Relays and lookup are run by the makers of [iroh](https://www.iroh.computer), the network library,
who promise nothing about them.

- **Nothing has to be opened** on a router or firewall as long as the server may reach the internet.
- **For a faster, direct way**, forward the UDP port (4433) on the router to the machine. If you change
  `RUSTYFORGE_PORT`, Docker publishes the new number too.
- **A relay of your own:** set `RUSTYFORGE_RELAY`. The app does not have to be told. This has not been tried.
- `off` instead of a relay's address uses none. The app then does not find the server unless a direct way happens to work;
  it is meant for tests.

## Day to day

All commands are run from the root of the checkout.

| to | run |
|---|---|
| see the log | `docker compose -f docker/compose.yaml logs -f` |
| see whether it is well | `docker compose -f docker/compose.yaml ps` ("healthy") |
| restart it | `docker compose -f docker/compose.yaml restart` |
| stop it | `docker compose -f docker/compose.yaml stop` |
| start it again | `docker compose -f docker/compose.yaml start` |

The log names tables only by number, never people, decks, hands, addresses of tables or passwords:

| line | meaning |
|---|---|
| `address RFS1-...` | the server is up |
| `table 3: opened` | somebody opened a table |
| `table 3: match begun`, `match over` | a match, draft or tournament began or ended |
| `table 3: closed` | it is gone |
| `table 3: not brought back` | it could not be restored after a restart |
| `table 3: trouble`, `panic at ...` | a fault in the program, please report it |
| `stopped` | the server was told to stop, and did |

### Restarts and crashes

**Tables survive a restart.** Stop the program, restart the machine or lose the process: at the next start every table is
there with its number and address, and the games go on where they were. The players' apps try to come back for 5 minutes by
themselves; after that people go back to the table by hand. Who was away when the server stopped starts their 5 minutes
anew.

- A server that is stopped loses nothing. One that is killed may lose what was done in its very last instant (a Start
  pressed in the lobby, say), which is then done again.
- After a power cut or a crash of the machine, the last second or so of the games may be missing. Such a game goes on from
  a little earlier, and the check after the match counts it as unknown.
- A table whose files are damaged is moved aside in the data, the log says `not brought back`, and the server runs on. What
  was moved aside is deleted after 14 days.

## Updating

**The server does not update itself.** The app does: when a release comes out, players are offered it, and from then on
the updated app refuses a server of the old version ("You play a newer version"). So update the server soon after each
release.

**Updating ends the tables that are open.** What one version saved, another cannot use. Update when nobody plays, and not
in the middle of a tournament. The log shows which tables were begun and are not closed yet.

```bash
git fetch --tags
git checkout vX.Y.Z
docker compose -f docker/compose.yaml up -d --build
```

The new image is built while the old server runs on; only then is the server replaced, which takes some seconds. Address,
password and settings stay. Tables that were open show up in the log as `not brought back`.

- **New cards** come the same way: each release names the version of Forge's cards that it uses, and the build fetches it.
- **Only a release's own commit fits its app.** Another commit from `main` can be refused, even if the number is the
  same.
- **To go back**, check out the older tag and run the same command.
- Each update leaves the old image and build cache behind. `docker image prune` and `docker builder prune` free that
  space. They clean up after all your Docker projects, not only this one.

## Backup and moving to another computer

Everything the server keeps is in the Docker volume `rustyforge_rustyforge-data`:

| file | what it is |
|---|---|
| `key` | the server's identity. Whoever has it can pose as your server; without it the server gets a new address |
| `password` | the password, if the server made it |
| `tables/` | every open table, with the decks and the shuffle of each game |
| `alive` | written every few seconds, for the health check |

**Whoever can read the volume can read every hand**, so keep it and its copies to yourself.

To back it up into a file that only you can read:

```bash
docker compose -f docker/compose.yaml stop
(umask 077; docker run --rm --user root --entrypoint tar -v rustyforge_rustyforge-data:/data rustyforge-server -C /data -cp . > ~/rustyforge-data.tar)
docker compose -f docker/compose.yaml start
```

To bring it back, also on another computer (check out the same version there, and build it with
`docker compose -f docker/compose.yaml build`):

```bash
docker compose -f docker/compose.yaml down
docker run --rm -i --user root --entrypoint tar -v rustyforge_rustyforge-data:/data rustyforge-server -C /data -xp < ~/rustyforge-data.tar
docker compose -f docker/compose.yaml up -d
```

Never run two servers with the same key at once: players would reach one or the other. Copy `docker/.env` too, if you
have one.

**To remove the server:** `docker compose -f docker/compose.yaml down` removes the container and keeps the data. With
`-v` it deletes the data too, with the key: the address is then gone for good.

## Without Docker

You need Rust (the version in `docker/Dockerfile`), a C compiler, git, and Forge's `forge-gui/res` folder at the commit
that `crates/rf-app/FORGE_COMMIT` names. In the checkout of the version that the players have:

```bash
git init ../forge
git -C ../forge config core.autocrlf false
git -C ../forge config http.postBuffer 104857600
git -C ../forge remote add origin https://github.com/Card-Forge/forge
git -C ../forge sparse-checkout set --no-cone /forge-gui/res/
git -C ../forge fetch --depth 1 --filter=blob:none origin "$(cat crates/rf-app/FORGE_COMMIT)"
git -C ../forge checkout FETCH_HEAD
cargo build --locked --release -p rf-app --no-default-features --bin rustyforge-server
target/release/rustyforge-server --data ~/rustyforge-data --port 4433
```

It runs until Ctrl+C or a `SIGTERM`, saves its tables and says `stopped`. On Linux, systemd can keep it running. This
unit, `/etc/systemd/system/rustyforge.service`, gives it a user of its own and keeps its data in
`/var/lib/rustyforge`. Copy the program to `/usr/local/bin` and the `res` folder to `/usr/local/share/rustyforge/res`
first:

```ini
[Unit]
Description=RustyForge server
Wants=network-online.target
After=network-online.target

[Service]
ExecStart=/usr/local/bin/rustyforge-server
Environment=FORGE_RES=/usr/local/share/rustyforge/res
Environment=RUSTYFORGE_DATA=/var/lib/rustyforge
Environment=RUSTYFORGE_PORT=4433
DynamicUser=yes
StateDirectory=rustyforge
StateDirectoryMode=0700
Restart=on-failure
TimeoutStopSec=15

[Install]
WantedBy=multi-user.target
```

To update: check out the new version, get its cards with the last two `git` commands from above, build, replace the program and the `res` folder, and restart.

## Rules at a table

- Opening a table needs the password. Joining one needs only its address.
- Who opened the table sets it up and starts it. If they leave in the lobby, whoever sat down longest ago takes over.
- During a match nobody can be removed, not even by who opened the table, except somebody who has been away for 5 minutes:
  anybody in the same match can remove them. They forfeit. No computer ever takes a person's place.
- A table is closed when nobody has been connected for 30 minutes, and as soon as everybody has left after a match.
- After a match each player's app plays the games again and checks that the server dealt and ruled fairly.

## Rules in a tournament

- For 2 to 32 people who bring their own decks: duels (one, three or five games a match), or Commander at tables of three
  and four. Who opens it organises it, and may play or not.
- People join with the address, choose a deck and say ready. The organiser can remove people before the start, and starts
  it. From then on the decks are fixed and nobody else comes in. Between the games of a match people sideboard as usual.
- Duels are Swiss: nobody meets the same player twice while that can be avoided. Somebody without an opponent has a bye.
  Standings go by match points, then the usual tiebreakers.
- A round has 50 minutes, 60 minutes or no limit. When the time is up, a game goes on for the turn being played and 5
  more, and is then a draw. No new game begins. Each player's app checks that a game was not cut before that.
- The organiser starts the next round. It starts by itself once they have been away for 5 minutes.
- Who leaves forfeits and is not paired again. The organiser can remove somebody who has been away for 5 minutes, or who
  has left one question unanswered for that long after the round's time.
- Decks stay secret until the tournament is over. Then each player's app checks its games.
- An organiser who does not play can close the tournament at any time.
- It is saved like any table. Time while the server is down does not count.

`RUSTYFORGE_AWAY_MINUTES` changes the 5 minutes of being away in both lists.

## What it cannot prevent

- **Whoever runs the machine can read every hand**: the game is in the program's memory. Choose somebody whom all players
  trust, and who does not play.
- Players telling each other what they hold, or somebody playing for somebody else.
- A changed app can lie about its own version. It still only gets what its seat may see.
- Somebody with the password can open tables up to the limit and keep others from opening theirs.

## When something does not work

| the app or the log says | what it means |
|---|---|
| "No server answers there" | the server is down, has no internet, or the address is another server's. Look at `ps` and `logs` |
| "You play a newer version" | the app was updated and the server was not: [update it](#updating) |
| "The host plays a newer version" | the server is newer: the player has to update the app |
| "The host has a different build" | same number, other source: the server was not built from the release's own commit |
| "The host has different cards" | same program, other cards: the `res` folder is not at the commit in `FORGE_COMMIT` |
| "Wrong password" | the password in the app is not the server's: "Change" next to the server's name |
| "No table has that code" | the table is closed, or a part of its address is missing |
| "The server has as many tables as it takes" | the limit is reached: wait, or raise `RUSTYFORGE_TABLES` |
| "The server cannot save tables just now" | the data folder is full or cannot be written |
| `No cards: give --res or set FORGE_RES`, or a path and `No such file` | the folder with the cards is not where the server looks |
| `The key file is damaged` | restore `key` from a backup. If you delete it, the server gets a new address |
| the address is a new one | the data volume is new or was deleted. Restore a backup, or give people the new address |
| the build stops without an error of its own | too little memory: Docker needs about 2 GB free |
