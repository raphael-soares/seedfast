# 0001: Embedded librqbit instead of driving qBittorrent

## Context
The first design made seedfast a window over an external qBittorrent, talking to its Web API. That needs another program installed and running, an address to point at and a sign-in before the first download. The owner dropped it: seedfast should open and work, like the qBittorrent desktop app, and the setup adapts to it. libtorrent-rasterbar through a C++ bridge was the other way to get a full engine, but no mature Rust binding exists, and the bridge, its async alerts and a C++ build in the Flatpak would all be ours to write and keep. A separate `seedfastd` user service with the window and CLI as clients seeds with no UI, but means two processes, a protocol between them and an extra install step for the Flatpak. The design spec (revision 2) records the options.

## Decision
- The BitTorrent engine is librqbit 9.x, a pure Rust crate, running inside `seedfast-gui` on the backend thread's tokio runtime. `Cargo.toml` turns its default features off and uses rustls.
- One `Engine` (`seedfast-core::engine`) per process wraps the librqbit `Session`. The window, the control socket for the CLI and the Radarr and Sonarr API all hold clones of that same handle.
- There is no connection screen and no login. A first run downloads to `XDG_DOWNLOAD_DIR` (else `~/Downloads`), with DHT, UPnP, local peer discovery, TCP and uTP on, and a listen port picked at random from 49152 to 65535 and saved so it stays the same.
- The session runs with `fastresume` and JSON persistence in `$XDG_DATA_HOME/seedfast/engine/`, plus the DHT's own state file there, so a restart does not re-hash the library and does not lose the torrent list.
- The app is resident. Closing the window keeps the engine running in the tray; **Quit** calls `Engine::stop`, which aborts metadata fetches, saves the store (ADR 0002) and then stops the session.
- What librqbit has no place for is seedfast's: categories, tags, seeding goals, history, the qBittorrent-style states (derived once in core from librqbit's phase, `finished`, speeds and the store, so the window and the API share the mapping) and the stall and error alerts. There is no queue; every torrent runs.
- Changing the engine settings (listen port, DHT, UPnP, local peer discovery, download folder) restarts the engine. Speed limits apply to the running session.

## Consequences
- seedfast has no external dependency at runtime and the Flatpak builds with plain cargo.
- Seeding only happens while the app runs. There is no separate daemon.
- seedfast controls only its own engine. Reading another machine's qBittorrent is out of scope, and `seedfast-core` has no Web API client.
- librqbit's limits become seedfast's: trackers are shown as URLs only (no per-tracker status), there are no priority levels (a file is included or skipped), and "move data" and "recheck" are a removal and a re-add inside the engine, with the transfer totals carried in the store.
- Its quirks need care in the code that wraps it; ADR 0005 is one.
- The earlier Web API client was removed, not kept as a second mode. Anyone moving from qBittorrent uses the importer (README).
