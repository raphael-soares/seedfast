# 0003: A qBittorrent API subset for Radarr and Sonarr

## Context
Radarr and Sonarr add and watch downloads through a download client, and their qBittorrent client keeps categories, reads progress and removes finished torrents. With the engine inside seedfast (ADR 0001), the options were to serve what that client calls, to offer Transmission RPC (smaller, but the Arr apps use labels there instead of categories) or to keep a separate qbittorrent-nox for them (two clients, two places seeding). Serving the qBittorrent subset keeps categories and one client for everything.

## Decision
- The `seedfast-api` crate serves `/api/v2` over axum, on the same `Engine` as the window. It is off by default and turned on in **Settings > Radarr and Sonarr**, with a bind address (default `127.0.0.1`), a port (default 8080) and a username (default `admin`). A change restarts the server.
- The calls come from reading the qBittorrent clients of Radarr and Sonarr (`QBittorrentProxyV2.cs` and `QBittorrent.cs`); the crate's own docs list each request and parameter. Served:
  - `auth/login`, `auth/logout`, `app/version` (`v5.0.0`), `app/webapiVersion` (`2.11.0`) and `app/preferences` (only the fields they read: the save path, the ratio and seeding-time limits as off, `queueing_enabled` off and `dht`).
  - `torrents/info` (with `category`, and also `filter`, `tag`, `hashes`, `sort`, `reverse`, `limit`, `offset`), `torrents/properties`, `torrents/files`, `torrents/categories`, `torrents/tags`. A row of `torrents/info` has `last_activity`: the last second the torrent sent or received data, or `added_on` if it never did. It has no `num_complete`, because nothing scrapes trackers for a swarm's size.
  - `torrents/add` (urlencoded magnets and multipart files, with `category`, `savepath`, `tags` and `stopped` or `paused`; the options the engine has no use for are accepted and ignored), `torrents/delete`, `torrents/setCategory`, `torrents/createCategory`, `torrents/editCategory`, `torrents/removeCategories`, `torrents/addTags`, `torrents/removeTags`, `torrents/createTags`, `torrents/deleteTags` (a tag can exist with no torrent; deleting one takes it off every torrent).
  - `transfer/info`, with `connection_status` (`connected` when DHT is off or its table has a node, else `disconnected`; never `firewalled`, which the engine cannot tell), `dl_info_speed`, `up_info_speed`, `dl_info_data`, `up_info_data` (since the engine started) and `dht_nodes`.
  - `torrents/pause` and `stop`, `resume` and `start`, `recheck`, `setLocation` (move data, absolute paths only), `filePrio` (0 skips a file, anything else includes it) and `setForceStart`.
  - `torrents/topPrio` answers 409 as qBittorrent does with queueing off, and `torrents/setShareLimits` is not served (404); both are calls they ignore the answer to.
- Answers mirror qBittorrent 5.x field names and states. The states come from the one mapping in core, a magnet without metadata is `metaDL`, and speeds are bytes per second. There is no WebUI and no other route.
- Auth is a login and a session cookie:
  - Every route except `auth/login` answers 403 without a valid `SID` cookie. That includes `app/webapiVersion`, which the Arr apps probe unauthenticated and read 403 as "supported".
  - A wrong login answers 200 with `Fails.`, as qBittorrent does. `SID` is 16 random bytes in hex, `HttpOnly`, `SameSite=Strict`. At most 32 sessions are kept; the oldest is dropped first.
  - The password is in the system keyring (`SEEDFAST_KEYSTORE=memory` swaps in an in-process store for tests and dev mode), never in `config.toml`. Username and password are compared in constant time.
  - **There is no "bypass authentication for localhost".** With no password set nobody can log in, so enabling the API without one serves nothing. The Arr apps in containers reach the host through its address, where a localhost exemption would be wrong anyway.
- Request bodies are capped at 64 MiB, room for a large `.torrent` in a multipart upload.
- A port that is taken is reported in the window ("Radarr and Sonarr cannot connect" and the reason); the rest of the app keeps running.

## Consequences
- The default port 8080 is qBittorrent's WebUI port, so a machine that still runs qBittorrent needs one of them moved.
- Reaching the API from a container means binding beyond loopback, which exposes a password-protected port to the network the host is on. That is the user's choice in Settings, and the default stays on loopback.
- A new Arr release that calls something missing fails visibly (404 or 403), and the route is added to the crate with a test beside the recorded request shape.
- The seeding goals are seedfast's own and are not reported as qBittorrent's global limits.
