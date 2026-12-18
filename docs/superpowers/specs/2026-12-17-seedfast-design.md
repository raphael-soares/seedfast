# seedfast: design

A desktop client for qBittorrent, in the fastframe family (syncfast, Spotifast,
ZapFast). qBittorrent keeps doing the BitTorrent work; seedfast is the window
and the tray you look at.

## Intent

The owner mostly opens qBittorrent to watch downloads and seeding. Adding by
hand is rare, and when it happens it is a magnet copied from a site. The stock
Qt window shows everything to everyone, and theming it (the
`qbittorrent-adwaita` QSS theme) hit a ceiling: QSS changes colors and icons,
never layout, and its fixed GNOME blue fights the desktop design system, where
color comes from the Noctalia palette.

seedfast keeps qBittorrent's power reachable but moves it out of the way: the
everyday view up front, the advanced view one click down.

## Goals

- Watch transfers at a glance: list with configurable columns, category
  sidebar, total speed always visible.
- Keep conventional and advanced use possible: per-torrent detail with files,
  trackers, peers and pieces; state, tag and tracker filters.
- Add a torrent from a magnet link or a `.torrent` file with a short sheet.
- Live in the tray with the two notifications that matter.
- Look and behave like the other fastframe apps.
- Public, like syncfast: works with any qBittorrent 5.x, local or remote.

## Non-goals

- Search (no search plugins, no Prowlarr). The owner searches elsewhere and
  pastes the magnet.
- RSS.
- Radarr or Sonarr integration (release names stay raw). May come later.
- qBittorrent's preferences dialog. A menu item opens the engine's WebUI in the
  browser for that.
- Running BitTorrent itself (no libtorrent in seedfast).

## Anti-goals

- A stripped dashboard that forces the owner back to the WebUI for routine
  work (files, trackers, pausing, moving, deleting with files).
- A web page in a window (Tauri, alternative WebUI).
- Visuals that drift from the fastframe family or the Noctalia palette.

## Approaches

| Approach | Trade-off | Verdict |
|---|---|---|
| Rust + egui + fastframe, same model as syncfast | Reuses the owner's palette, fonts, tray, notifications, packaging and test style | **Chosen** |
| GTK4 / libadwaita | Gets the Noctalia palette through its GTK template, but looks GNOME, not fastframe, and shares nothing with syncfast | Rejected |
| Tauri or an alternative WebUI (VueTorrent) | A web page in a window; fonts, focus and tray differ from the other apps | Rejected |

## Decisions (made with the owner)

### Engine

- seedfast only talks to the qBittorrent Web API (`/api/v2`, qBittorrent
  5.x). It does not care what runs the engine.
- On the owner's machine the engine becomes `qbittorrent-nox` as a systemd
  user service, replacing the Qt app hidden in the tray. See "Media stack
  change".

### Connection (public app)

- First run: a connection screen with address (default
  `http://127.0.0.1:8080`), username and password. "Connect" checks
  `/api/v2/auth/login` and `/api/v2/app/version` and says plainly what failed
  (unreachable, wrong password, IP banned, version below 5.0).
- Password in the Secret Service keyring (as syncfast does with `oo7`), the
  rest in the config file.
- A localhost engine with "bypass authentication on localhost" works with an
  empty password.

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

- **Sidebar, up front:** "All" plus the engine's categories, nested by `/`
  (`Games/Switch` under `Games`), with counts.
- **Sidebar, collapsed "Advanced" section:** filters by state (downloading,
  seeding, completed, stopped, active, inactive, errored), by tag and by
  tracker. Collapsed by default; the open state persists.
- **Toolbar:** Add, Start, Stop, Delete (asks whether to delete files too),
  and total download and upload speed always visible.
- **List:** many columns available (name, size, progress, state, down and up
  speed, ETA, ratio, seeds, peers, availability, category, tags, added on,
  save path). The owner picks which show and their order; the choice
  persists. Sortable. Multi-select acts on all selected.
- **Row context menu:** start, stop, force start, recheck, reannounce, set
  category, set tags, set location, copy magnet, open folder, delete.

### Advanced (one click down)

- **Torrent detail:** double click (or Enter) opens a detail view with tabs:
  General (paths, hash, dates, totals, ratio, limits), Files (tree with
  priority and skip), Trackers (status, add, remove, edit), Peers (live), and
  the pieces bar.
- **Speed limits:** the alternative speed limit toggle and global limits, from
  a menu.
- **Log:** the engine's log, from a menu.
- **Engine settings:** a menu item opens the WebUI in the browser.

### Adding

- seedfast registers as the `x-scheme-handler/magnet` and
  `application/x-bittorrent` handler, and accepts `.torrent` files dropped on
  the window. A second launch with a magnet hands it to the running instance.
- A short sheet: category (remembers the last one used), save path (the
  category's by default), "Add".
- A magnet is added to the engine **stopped** as soon as the sheet opens. The
  sheet shows "Fetching files…" until metadata arrives, then the file list to
  check or uncheck. "Add" works at any point: before metadata it starts
  everything, after it applies the unchecked files (priority 0) and starts.
  "Cancel" removes the torrent. If seedfast closes mid-sheet, the torrent stays
  stopped and visible in the list.

### Tray and notifications

- Tray icon with current speed in the tooltip, and a menu with constant items:
  Open, Stop All / Resume All, Quit.
- Closing the window keeps the tray; Quit ends seedfast, never the engine.
- Notifications (fastframe), never "torrent added":
  - a download finished;
  - a download with no progress for a set time (default 30 minutes, in
    Settings), once per torrent until it moves again;
  - an error or missing files, at once, once per torrent until it clears.
  The core keeps the last time each torrent made progress; seedfast only
  notifies while it runs.

### Shape of the code

Same as syncfast:

- `seedfast-core`: Web API client, session (cookie SID, re-login on 403),
  incremental sync through `/api/v2/sync/maindata?rid=N`, the torrent model,
  actions.
- `seedfast-cli`: list, add, start, stop, delete, set category, as JSON or
  text, for scripts and agents. *(Builder call)* It reads the same config and
  keyring entry as the GUI; `SEEDFAST_URL`, `SEEDFAST_USER` and
  `SEEDFAST_PASSWORD` override them for headless use. Non-zero exit codes
  distinguish "engine unreachable" from "bad request".
- `seedfast-gui`: the window and the tray on fastframe.

### Calls made without the owner (correct any)

- **Detail view:** a pane that replaces the list in the content area, with a
  Back control and the toolbar kept; one torrent at a time. Peers and
  trackers poll only while their tab is visible.
- **Remote engine:** when the address is not loopback, actions that need the
  engine's filesystem (open folder, and folder pickers) are disabled with a
  tooltip saying why; set location and save path take typed paths. `.torrent`
  files always go up as multipart, never as a path.
- **Engine offline:** a banner over the list ("Can't reach qBittorrent,
  retrying"), retry with backoff, tray items stay but disable. A magnet or
  file arriving offline opens the sheet with Add disabled until the engine
  returns. An engine restart (`full_update` or a `rid` reset) triggers a full
  resync.
- **One connection** in v1. The config stores it as a named profile so more
  can come without migrating.
- **Settings:** a modal dialog like syncfast's, with Connection (editable
  after first run), Notifications (the stall timeout) and Columns panes.

Packaging and process as syncfast: Flatpak published on GitHub Pages
(`io.github.raphael_soares.seedfast`), release-please, CI, lefthook, English
only, MIT. The fastframe crates at the version syncfast pins.

## Media stack change (dotfiles, separate from the repo)

Today `media-deploy` seeds `~/.config/qBittorrent/qBittorrent.conf` for the Qt
app, `media/autostart` starts it hidden, `media-watchdog` reopens it in the
tray, and qBittorrent is the magnet handler. With seedfast:

- Install `qbittorrent-nox` and run it as a systemd user unit from
  `media/systemd`, keeping the same config directory, preferences
  (`preferences.json`), categories and WebUI on 8080, so Radarr, Sonarr and
  the `media-*` scripts keep working unchanged.
- Drop the Qt autostart; the watchdog restarts the unit instead of reopening
  the app.
- seedfast takes over the magnet handler.
- `media-deploy --check` reports the unit like the other `media-*` units.
- `docs/media.md` and `docs/design-system.md` (the qBittorrent line) updated.
- The `qbittorrent-adwaita` repo is archived once seedfast covers daily use.

## Left to the builder

- Sync interval (the WebUI polls about every 1.5 s), and slowing it when the
  window is hidden.
- How the column chooser looks, within ADR 0004.
- CLI command names and output format, following `syncfast-cli`.
- Whether peers and trackers in the detail use `sync/torrentPeers` or plain
  endpoints.
- Unit tests for the core against recorded API responses; GUI tests through
  the accessibility tree with `egui_kittest`.
