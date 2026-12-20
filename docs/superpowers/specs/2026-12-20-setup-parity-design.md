# seedfast 0.2: Noctalia theme and what the owner's media setup needs

## Intent

The owner replaces qBittorrent with seedfast on his machine, including the
media stack (Radarr, Sonarr and the `media-*` scripts in his dotfiles). seedfast
must follow the desktop palette like syncfast does, and must cover the things
his qBittorrent setup does today that seedfast cannot do yet. The dotfiles
change is a separate design (`~/.dotfiles/docs/superpowers/specs/2026-12-20-seedfast-cutover-design.md`)
and starts once this version is released.

## Goals

- A Noctalia template in the repo, so the app recolors with the desktop.
- The media scripts keep speaking the qBittorrent Web API to seedfast.
- The API password and the settings can be set without opening the window.
- Three behaviors come over from qBittorrent: a copy of each `.torrent` in a
  folder, files skipped by name pattern, and extra trackers from a list URL.

## Non-goals

- No "skip the password on localhost" option. The rule in the README stays.
- No torrent queue (limits on active downloads). The owner accepted losing it.
- No tracker scrape, so no swarm seeder count.
- No encryption preference, no WebUI, no `app/setPreferences`.
- No change to the dotfiles here.

## Anti-goals

- A settings screen that grows a wall of switches. The three new options stay
  one click down, each with one plain sentence.
- An API route that answers but lies (a no-op that returns 200 for something
  seedfast does not do).

## Constraints

- Follow the repo's conventions: ADR for architecture decisions, the API
  subset is listed in ADR 0003, UI text plain and short.
- The Flatpak reads host XDG paths, so the template, the CLI and the app share
  `~/.config/seedfast`.

## Approaches

**Scripts reach seedfast how?**

1. Through the qBittorrent API, with the missing routes added. Picked: the
   scripts and their tested `jq` filters stay, and Radarr and Sonarr use the
   same road.
2. Through the `seedfast` CLI. Rejected: rewrites five scripts and needs the
   CLI to grow JSON for files, properties and tags.

**Local scripts and the password** (decided by the owner)

1. Scripts sign in with the API user and password. Picked.
2. A localhost bypass option. Rejected: undoes a documented rule and lets any
   local program steer the torrents.
3. CLI over the socket. Rejected with approach 2 above.

**Noctalia template home**

1. `contrib/noctalia/seedfast/` in this repo, same shape as syncfast's, ready
   to be offered to the Noctalia community catalog. Picked. Until the catalog
   has it, the dotfiles register it as a user template.

## Design

### Theme template

`contrib/noctalia/seedfast/` with `seedfast-dark.json`, `seedfast-light.json`
and `template.toml`, mapped from syncfast's files:

- output `$XDG_CONFIG_HOME/seedfast/themes/noctalia.json`
- post hook `flatpak run io.github.raphael_soares.seedfast reload-themes`,
  silent on failure (the Flatpak's command is `seedfast-gui`, which answers it)
- `requires_path = "$XDG_CONFIG_HOME/seedfast"`

The app already loads `noctalia.json` and answers `reload-themes`, and its 16
palette keys are the same as syncfast's. The README gains a short "Follow the
desktop colors" section.

### API additions

All behind the existing session auth, added to ADR 0003:

- `GET transfer/info`: `connection_status`, `dl_info_speed`,
  `up_info_speed`, `dl_info_data`, `up_info_data`, `dht_nodes`. The status is
  `connected` while the engine listens and the DHT table has nodes (or DHT is
  off), `disconnected` otherwise. `firewalled` is never sent: the engine
  cannot tell. The data counters are the session's and restart with the
  engine.
- `POST torrents/createTags`: `tags` comma separated. A tag now exists without
  a torrent: the store gains a set of known tags, `torrents/tags` and the
  sidebar read it, and ADR 0002 records the store change.
- `POST torrents/deleteTags`: `tags` comma separated. Forgets the tags and
  takes them off every torrent. It comes with `createTags`: a tag the store
  remembers needs a way to be forgotten.
- `torrents/info` gains `last_activity` (epoch seconds of the last time the
  torrent moved data, kept in the store). The engine tracks it.

`torrents/removeCategories` is already served. `torrents/info` already has
every other field the scripts read.

`num_complete` (seeders in the swarm) has no honest source: librqbit does not
scrape trackers. The field is left out. The owner accepted that his cleanup
rule for big swarms stops firing; ratio and seeding time still apply.

### Password without the window

A CLI command, `seedfast api-password`, reads the password from stdin and
stores it in the keyring through the running app (over the control socket, so
one process owns the keyring). With no app running it exits 3 like the other
commands. An empty password is refused. The dotfiles deploy pipes the value
from `media.env`. The control task hands the request to the worker that owns
the keyring; the password never reaches a log or a `Debug` print, and the CLI
gives up with a clear message when the keyring does not answer in time.

### Settings without the window

`seedfast config apply <file>` takes a partial `config.toml`, merges it into
the running app's settings, saves and applies them as the settings screen
would (an engine change restarts the engine, an API change restarts the API).
Unknown keys are refused, with nothing applied. It is what `app/setPreferences`
was for the owner's deploy: `config.toml` cannot be a symlink, because the app
saves by renaming a new file over it.

### Copy of each `.torrent`

The three options below live in a new `[adding]` table, not under `[engine]`,
so changing one never restarts the engine.

`adding.torrent_copy_dir`, off when empty. When a torrent is added and its
metadata is known (right away for a file, after metadata for a magnet), its
`.torrent` is written there as `<name>.torrent`, never overwriting a different
torrent of the same name (the hash is appended then). A write failure is a log
line, never a failed add. Import from qBittorrent does not copy.

### Files skipped by name

`adding.skip_patterns`, a list of glob patterns matched against each file's
name, case insensitive. Default is empty.

- The add sheet shows matching files unticked and always sends the selection
  the user ended with, so a file ticked back is downloaded.
- An add that names no selection (the API, the CLI, a magnet opened from a
  site once its sheet is confirmed untouched) gets the patterns applied.
- Moving, rechecking and importing never apply them: those keep the selection
  the torrent already has.
- When every file matches, every file is skipped; the torrent sits with
  nothing to download, which is the point for a torrent that is only junk.

### Trackers from a list

`adding.tracker_list_url`, off when empty. The list (one URL per line) is
fetched at start and once a day, kept in the state folder, and added to every
new public torrent. Private torrents never get them. Torrents already in the
list keep the trackers they were added with. A failed fetch keeps the
last good list and writes one log line.

### Settings

The three options go where their neighbors are: the copy folder and the skip
patterns under General, the tracker list under Connection. Each is one row
with one sentence.

## Decided by the builder

- Exact socket messages for `api-password` and `config apply`.
- Where `transfer/info` reads its counters from.
- How the tracker list refresh is scheduled.
- Whether the three options need an ADR (the tracker list fetches a URL at
  start, which is new behavior worth one).

## Proof

- API: tests beside `crates/seedfast-api/tests/arr.rs` for the three routes.
- Core: tests for copy naming and collision, pattern matching, the private
  torrent exclusion and the kept list on a failed fetch.
- CLI: `api-password` with the app running and not running.
- CLI: `config apply` with a good file, an unknown key and no app running.
- Template: a test that swaps each `{{ ... }}` for a sample color and loads
  both files as palettes, so a missing or misspelled key fails.
