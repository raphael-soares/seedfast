# seedfast: design

A self-contained BitTorrent client for the desktop, in the fastframe family
(syncfast, Spotifast, ZapFast). seedfast runs the BitTorrent engine itself:
it opens and downloads, with no other program to install, no server to point
at and no sign-in.

Revision 2 (2026-12-18). Revision 1 made seedfast a client of qBittorrent's
Web API; the owner dropped that for a self-contained app. Core work for the
Web API client (tasks 2 to 4 of the first plan) is discarded.

## Intent

The owner mostly opens his torrent client to watch downloads and seeding.
Adding by hand is rare, and when it happens it is a magnet copied from a
site. Radarr and Sonarr add the rest. The qBittorrent Qt window shows
everything to everyone and cannot be themed past colors and icons
(`qbittorrent-adwaita` hit that ceiling).

He wants an app that stands on its own and that his setup adapts to, not the
other way around. Compatibility with his current qBittorrent profile is not a
goal; missing pieces become seedfast features.

## Goals

- Open and work: the engine starts with the app, with sane defaults and no
  first-run screen.
- Watch transfers at a glance: list with configurable columns, category
  sidebar, total speed always visible.
- Keep advanced use one click down: per-torrent detail with files, trackers,
  peers and pieces; state, tag and tracker filters; speed limits; log.
- Add a torrent from a magnet link or a `.torrent` file with a short sheet.
- Live in the tray and keep seeding with the window closed.
- Serve Radarr and Sonarr as their download client.
- Look and behave like the other fastframe apps. Public, like syncfast.

## Non-goals

- Search, RSS.
- Remote control of another machine's engine (seedfast is local).
- A full qBittorrent Web API: only the part Radarr and Sonarr use.
- Keeping the owner's qBittorrent profile, settings or WebUI.

## Anti-goals

- A stripped dashboard that sends the owner elsewhere for routine work
  (files, trackers, pausing, moving, deleting with files).
- A web page in a window.
- Visuals that drift from the fastframe family or the Noctalia palette.
- Losing torrents or their state on a crash or restart.

## Approaches

### Engine

| Approach | Trade-off | Verdict |
|---|---|---|
| librqbit 9.x (pure Rust, the rqbit engine) | Magnet, DHT, persistence, UPnP, global rate limits, file selection, uTP (experimental) out of the box; plain cargo build in the Flatpak. Categories, tags, seeding goals and queueing are not in it and become seedfast's | **Chosen by the owner** |
| libtorrent-rasterbar through our own cxx bridge | qBittorrent's engine with every feature, but no mature Rust binding: a C++ bridge, async alerts and a C++ build in the Flatpak are ours to write and keep | Rejected |
| Client of an external qBittorrent (revision 1) | No engine work, but needs another program running and a sign-in | Rejected by the owner |

### Where the engine runs

| Approach | Trade-off | Verdict |
|---|---|---|
| In the app process, like the qBittorrent desktop app | One process, plain install; closing the window keeps the app in the tray, seeding; Quit stops everything | **Chosen by the owner** |
| A separate `seedfastd` user service with the window and CLI as clients | Seeds with no UI at all, but two processes, a protocol between them and an extra install step for the Flatpak | Rejected |

### Radarr and Sonarr

| Approach | Trade-off | Verdict |
|---|---|---|
| A qBittorrent-compatible subset of the Web API served by seedfast | The Arr apps see a "qBittorrent" and keep categories; one client for everything; needs seedfast running | **Chosen by the owner** |
| Transmission RPC | Smaller, but the Arr apps use labels instead of categories | Rejected |
| Keep a separate qbittorrent-nox for the Arr apps | Two clients, two seeding places | Rejected |

## Decisions (made with the owner)

### Engine

- librqbit runs inside `seedfast-gui`, on the backend thread's tokio
  runtime, with persistence on. The app is resident (fastframe shell): the
  window closes into the tray and the engine keeps going; Quit from the menu
  or tray stops the engine cleanly and exits.
- No connection screen, no login. Defaults: downloads to
  `$XDG_DOWNLOAD_DIR` (`~/Downloads`), DHT, UPnP, TCP and uTP, and a listen
  port picked at random (49152 to 65535) on first run and kept. The owner's
  config sets 9386, the port his router already knows.
- librqbit with `fastresume` on (no re-hash of the library on every start),
  JSON persistence in `$XDG_DATA_HOME/seedfast/engine/`, default features
  off and rustls.
- seedfast derives the qBittorrent-style states (`downloading`, `stalledDL`,
  `uploading`, `stalledUP`, `stoppedDL`, `stoppedUP`, `checkingDL`,
  `metaDL`, `error`, `missingFiles`) once, in core, from librqbit's
  `initializing | live | paused | error`, `finished`, speeds and its own
  store. The GUI and the Arr API share that mapping.
- No queueing in v1: every torrent runs.

### Main window

Follows syncfast's ADR 0004 (Apple HIG structure, fastframe visuals):

```
┌──────────────┬────────────────────────────────────────────────┐
│ All          │ [+ Add] [Start] [Stop] [Delete]   ↓ 12 MB/s ↑ 1 MB/s │
│ Movies       ├────────────────────────────────────────────────┤
│ Shows        │ Name          Size  Progress  ↓    ↑   ETA  Ratio │
│ Games        │ You.Can.See…  21G   ███░ 64%  9M   1M  4m   0.01  │
│   Switch     │ Come.And.See  9G    done      -    0   -    3.38  │
│ Books        │                                                │
├──────────────┤                                                │
│ ▸ Advanced   │                                                │
│   States     │                                                │
│   Tags       │                                                │
│   Trackers   │                                                │
└──────────────┴────────────────────────────────────────────────┘
```

- **Sidebar:** "All" plus categories nested by `/` (`Games/Switch` under
  `Games`), with counts. A collapsed "Advanced" section filters by state,
  tag and tracker; its open state persists.
- **Toolbar:** Add, Start, Stop, Delete (asks whether to delete files too),
  and total down and up speed always visible.
- **List:** many columns (name, size, progress, state, down and up speed,
  ETA, ratio, seeds, peers, category, tags, added on, save path). The owner
  picks which show and their order; the choice persists. Sortable.
  Multi-select acts on all selected.
- **Row context menu:** start, stop, recheck, set category, set tags, move
  data, copy magnet, open folder, delete.

### Advanced (one click down)

- **Torrent detail:** General (paths, hash, dates, totals, ratio), Files
  (tree with include and skip, progress per file), Trackers (URLs only:
  librqbit keeps no per-tracker status, and the set is fixed at add time),
  Peers (live, connected peers), pieces bar (polled only while visible).
- **Speed limits:** global down and up limits, and an alternative-limits
  toggle.
- **Log:** seedfast's own log of engine events.
- **Settings** (in the app, since there is no WebUI any more): download
  folder, categories and their folders, listen port, DHT and UPnP, speed
  limits, seeding goals, the Radarr/Sonarr API, notifications, columns.

### Adding

- seedfast registers as the `x-scheme-handler/magnet` and
  `application/x-bittorrent` handler and takes `.torrent` drops. A second
  launch hands its magnet or file to the running instance.
- A short sheet: category (remembers the last one), save path (the
  category's by default), file list once metadata is known, "Add".
- A magnet resolves its metadata without downloading (librqbit's list-only
  add) while the sheet shows "Fetching files…", with no timeout. "Add"
  after metadata adds from the fetched `.torrent` bytes (no second fetch).
  "Add" before metadata makes it a pending magnet (below). "Cancel" drops
  the fetch. The info-hash is checked against the session first: a magnet
  already in the list opens that torrent instead and is never removed.
- **Pending magnets:** librqbit has no torrent until metadata arrives, so
  seedfast keeps magnets added before that (from the sheet or the Arr API)
  in its own store, shows them as "Fetching metadata" (`metaDL` to the Arr
  apps), resumes the fetch on restart, and deletes them by dropping the
  fetch. They never enter librqbit's session without metadata.

### Categories, tags and seeding goals

librqbit has none of these; seedfast keeps them in its own store next to the
engine's persistence (one file per torrent hash or a single JSON, builder's
call), written atomically.

- **Categories:** name and folder. A torrent in a category downloads to that
  folder unless its save path was set by hand.
- **Tags:** free strings per torrent.
- **History librqbit lacks:** per hash, `added_on`, `completed_on`,
  seeding seconds and an uploaded-bytes base, so ratio and seeding time
  survive restarts and moves. A torrent in librqbit's store with no seedfast
  entry (crash between writes) comes back uncategorised with
  `added_on = now`. Keyed by info-hash (librqbit's ids change on re-add);
  a single JSON written atomically, before librqbit's `stop` on Quit.
- **Seeding goals:** global ratio and seeding time limits, off by default;
  reaching one stops the torrent (as qBittorrent's default action).
- **Category change relabels only.** The folder applies when a torrent is
  added. "Move data" is the explicit action (and the Arr API's
  `setLocation`): pause, move the files, delete without files, re-add at the
  new folder with `overwrite`, keeping the history above.
- **Recheck** is the same delete-and-re-add with `overwrite`, which reruns
  librqbit's initial check.
- **Delete:** with files, librqbit may report "deleted, but could not delete
  files"; that is a warning, not a failure.

### Radarr and Sonarr (qBittorrent API subset)

- seedfast serves `/api/v2`, off by default, turned on in Settings, with
  bind address (default `127.0.0.1`) and port (default 8080) there. The
  owner's Radarr and Sonarr run in containers reaching the host through
  `host.docker.internal`, so his config binds beyond loopback. Username and
  password set there, password in the keyring; no localhost bypass.
- Only what the Arr apps call: `auth/login`, `app/version`,
  `app/webapiVersion`, `app/preferences` (the fields they read),
  `torrents/info` (with `category` filter), `torrents/properties`,
  `torrents/files`, `torrents/add` (urls and files, `category`, `savepath`,
  `paused`/`stopped`), `torrents/delete`, `torrents/setCategory`,
  `torrents/categories`, `torrents/createCategory`, `torrents/pause` and
  `resume` (and the 5.x `stop`/`start`), `torrents/setForceStart`,
  `torrents/topPrio` (a no-op answering 200), `torrents/setLocation` (move
  data), `torrents/filePrio` (0 skips, anything else includes; librqbit has
  no priority levels). `content_path` follows librqbit's folder rule
  (multi-file torrents in a subfolder named after the torrent, single-file
  ones in the output folder). Speeds are converted from librqbit's MiB/s to
  bytes per second. Answers mirror qBittorrent
  5.x's JSON field names and states.
- Builder call to confirm: the exact list comes from Radarr's and Sonarr's
  qBittorrent client source; anything they call that is missing above gets
  added, anything listed they never call gets dropped.

### Tray and notifications

- Tray icon with current speed in the tooltip; menu: Open, Stop All /
  Resume All, Quit.
- Notifications (fastframe), never "torrent added":
  - a download finished;
  - a download with no progress for a set time (default 30 minutes, in
    Settings), once per torrent until it moves again;
  - an error, at once, once per torrent until it clears.

### Command line

`seedfast-cli` (list, add, start, stop, delete, set category; JSON or text)
talks to the running app over its own Unix socket in `$XDG_RUNTIME_DIR`
with JSON requests, separate from the single-instance slot that hands over
magnets. With no app running it says so and
exits non-zero; it does not start an engine of its own.

### Shape of the code

- `seedfast-core`: the engine wrapper over librqbit (add, actions, stats,
  persistence location), the torrent model the UI and API read, categories,
  tags and seeding goals, the alert watcher, config.
- `seedfast-api`: the qBittorrent-compatible HTTP server (axum; librqbit's
  own HTTP API is rqbit's and stays off).
- `seedfast-cli`, `seedfast-gui` as in syncfast.

Packaging and process as syncfast: Flatpak on GitHub Pages
(`io.github.raphael_soares.seedfast`), release-please, CI, lefthook, English
only, MIT, fastframe at the version syncfast pins.

## Calls made without the owner (correct any)

- **Import from qBittorrent:** a one-shot action in Settings reads a
  qBittorrent profile's `BT_backup` (each `.torrent` with its `.fastresume`
  save path, category, tags, `added_time`, `completed_time`,
  `total_uploaded` and `seeding_time`) and adds those torrents to seedfast
  with `overwrite`, checking the data in place, so the seeding and its
  ratio move over without downloading again. Not ongoing sync.
- **Seeds and peers columns** count connected peers (seeders by librqbit's
  per-peer flag) and say so in their header tooltip; there are no swarm
  totals without scrape.
- **Quit** writes seedfast's store, then calls librqbit's `stop` (which
  pauses everything and waits about a second).
- **Engine fails to start** (port taken, folder unwritable): the window
  shows the reason over the list with a button to Settings; the tray stays.
- **What carries over from revision 1's work:** the GUI shell, theme,
  widgets, single instance, alert rules, config and paths. The Web API
  client, session, maindata model and connection screen are removed.

## Media stack change (dotfiles, separate from the repo)

Once seedfast covers daily use: Radarr and Sonarr point at seedfast's API,
the existing seeding is imported, qBittorrent and its autostart are removed,
seedfast autostarts hidden and takes the magnet handler, `docs/media.md` and
`docs/design-system.md` are updated, and `qbittorrent-adwaita` is archived.

## Left to the builder

- Refresh rate of the list (about 1 s visible, slower hidden).
- How the column chooser looks, within ADR 0004.
- CLI command names and output, following `syncfast-cli`.
- Tests: core against a real librqbit session on loopback (a local tracker
  or two sessions seeding each other in a temp dir); the API against
  recorded Radarr and Sonarr request shapes; GUI through the accessibility
  tree with `egui_kittest`.
