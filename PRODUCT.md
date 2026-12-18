# Product

## What seedfast is

A small Linux desktop BitTorrent client. The engine (librqbit) runs inside the app, so it opens and downloads with nothing else to install, no server to point at and no sign-in. A tray-resident window shows downloads and seeding, with files, trackers and peers one click down. Radarr and Sonarr can use it as a qBittorrent download client, and a `seedfast` command steers the running app from the shell.

It is for one person who mostly watches downloads and seeding, adds a magnet now and then, and lets Radarr and Sonarr add the rest.

## What it is not

- Not a front end for another client. It does not drive a qBittorrent or any other server, local or remote.
- Not a drop-in qBittorrent. It serves only the part of the qBittorrent Web API that Radarr and Sonarr use, and has no WebUI.
- Not a seedbox or a daemon. Seeding happens while the app runs, which is as long as it sits in the tray.
- Not a search or streaming tool. It has no torrent search and no media player.
- Not a service. There is no seedfast account, server or telemetry.
- Not available outside Linux or outside Flatpak.

## Principles

1. **Open and work.** The engine starts with the app, with defaults that need no setup. See [ADR 0001](docs/adr/0001-embedded-librqbit.md).
2. **The everyday view first, the advanced view one click down.** The list, categories and total speed up front; states, tags, trackers, files and peers behind a click.
3. **Nothing lost on a crash.** Categories, tags and history are kept beside the engine and recovered when the two disagree. See [ADR 0002](docs/adr/0002-store-beside-engine-persistence.md).
4. **Radarr and Sonarr are first-class.** The API subset they need is served with a password and no localhost exemption. See [ADR 0003](docs/adr/0003-qbittorrent-api-subset.md).
5. **Flatpak is the only channel.** One install path on every distribution. Only releases reach users.
6. **Small and quiet.** One window, one tray icon, English text, two notifications that matter (a download finished, a download stalled) and one for an error.
