# 0006: Add-time options sit outside the engine table and are read live

## Context
Three options change what happens to a torrent as it is added: a folder that gets a copy of its `.torrent` file, file name patterns to leave out of the download, and a web address with a list of trackers to give to public torrents. qBittorrent has all three, and a setup that moves from it expects them.

The settings under `[engine]` (listen port, DHT, UPnP, download folder) are read when the engine starts, so a change to that table restarts the engine. A restart drops the API sessions of Radarr and Sonarr and closes the control socket for a moment. None of the three options needs that: they are looked at only when a torrent comes in.

## Decision
- The options live in their own table, `[adding]`: `torrent_copy_dir`, `skip_patterns` and `tracker_list_url`. Each is off when empty, and all are empty by default.
- The engine holds the current `[adding]` values and replaces them when the settings are saved (`Engine::set_adding`). A change takes effect on the next torrent added, with no restart.
- **Torrent copies.** After a torrent is added, its `.torrent` is written to the folder as `<name>.torrent`. When that name already holds another torrent the file is `<name>-<hash>.torrent`, and a torrent already there is not written again. A magnet gets its copy when its metadata arrives. A failed write is logged and the add goes on.
- **Skip patterns.** A pattern is a glob on the file's name, not its path, and ignores case: `*` is any run of characters, `?` is one. The patterns apply only to an add that names no selection: the command line, the API, and a magnet added before its metadata arrived. The add sheet shows the matching files unticked and sends the selection the user ended with, so a file ticked back on is downloaded.
- **Tracker list.** The address is fetched when the engine starts, when the address changes, and once a day after that. The answer is read as one address per line, up to 1 MiB, with a 30 second limit. The last good list is kept on disk and used while a fetch fails. Its trackers are added to public torrents only; a private torrent keeps its own.

## Consequences
- The tracker list is the only request the app makes over HTTP that is not BitTorrent traffic. It goes to an address the user typed, and nothing is fetched while the option is off.
- A list that changes helps only torrents added afterwards. Torrents already in the list keep the trackers they were added with.
- A pattern never touches a torrent that is already in the list, and it cannot override a choice made in the add sheet.
- A setting that has to restart the engine belongs in `[engine]`, and one that does not belongs elsewhere. Putting a restart-free option under `[engine]` would cost a restart on every change.
