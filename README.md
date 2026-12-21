<p align="center">
  <img src="crates/seedfast-gui/assets/app-icon/seedfast.svg" alt="seedfast logo" width="88" height="88">
</p>

<h1 align="center">seedfast</h1>

<p align="center"><strong>A BitTorrent client for the Linux desktop that stands on its own: open it and download, with no server to set up and no sign-in.</strong></p>

<p align="center">
  <a href="#install"><strong>Install</strong></a> ·
  <a href="#radarr-and-sonarr">Radarr and Sonarr</a> ·
  <a href="#command-line">Command line</a> ·
  <a href="CONTRIBUTING.md">Contributing</a>
</p>

## What you get

- **Nothing to set up.** The BitTorrent engine runs inside the app. The first launch downloads to your Downloads folder with DHT, UPnP and a random listen port already on.
- **The everyday view first.** A sidebar with states and categories, a sortable list with the columns you choose. Tags stay folded until you open them. Drag a torrent onto a category to move it, or between rows to put the list in your own order.
- **Detail when you need it.** Open a torrent for its general facts, its files (tick the ones to download, with progress), its trackers and its connected peers.
- **Magnets and files.** Paste a magnet or drop a `.torrent` on the window. One dialog has the category, the folder with the room left on its disk, the tags and the files as a tree, so you can leave some out before anything downloads. seedfast also registers as the handler for `magnet:` links and `.torrent` files.
- **Quiet in the background.** Closing the window keeps seeding from the tray; **Quit** stops the engine. Notifications cover a finished download, a download with no progress for a while (30 minutes by default) and a torrent that stops on an error, each once.
- **Categories, tags and goals.** A category can keep its torrents in a folder of its own. A finished torrent can stop at a share ratio or a seeding time you set. Both goals are off by default.
- **Radarr and Sonarr.** seedfast can serve the part of the qBittorrent Web API they use, so they treat it as a qBittorrent download client.
- **From qBittorrent.** The first launch finds qBittorrent's torrents and offers to bring them over with their categories, tags and seeding history, without downloading anything again.

## Install

seedfast ships as a Flatpak for any Linux distribution. It bundles everything it needs.

```sh
flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --user https://raphael-soares.github.io/seedfast/io.github.raphael_soares.seedfast.flatpakref
flatpak run io.github.raphael_soares.seedfast
```

`flatpak update` brings later releases. Each [GitHub Release](https://github.com/raphael-soares/seedfast/releases) also carries the bundle for an offline install.

## Follow the desktop colors

seedfast is light or dark as the desktop asks, and **Settings > Appearance** can hold it to one of the two. With the Noctalia shell it can take the whole palette: [`contrib/noctalia/seedfast`](contrib/noctalia/seedfast) has a template that writes `~/.config/seedfast/themes/noctalia.json` and tells the running app to reload it, so the window changes with the desktop. seedfast uses that file as soon as it exists, and lists any other palette file in that folder under **Theme** by its name. Until the Noctalia community catalog carries it, copy the folder into your Noctalia templates and register it as a user template.

## Use

Press **+** above the list, paste a magnet with Ctrl+V over the list, or open a magnet link from a site. A magnet already on the clipboard fills the dialog when it opens. Pick a category, see where the torrent will be saved and how much room is left there, tick the files and folders you want, then **Add**. A magnet can be added before its file list arrives: every file downloads then.

Select rows and press Space to stop or resume them, Delete to remove them and Enter to see one in detail. Right-click a row to start, stop, recheck, set a category or tags, move the data, copy the magnet, open the folder or delete. Type over the list, or press Ctrl+F, to search by name.

Settings has these panes:

- **General**: the download folder and the categories, each with an optional folder. **Torrent copies** saves the `.torrent` of everything you add to a folder, and **Skip files named** leaves files such as `*.scr` out of new downloads.
- **Appearance**: the theme. System follows the desktop's light or dark setting, and each palette file in `~/.config/seedfast/themes` is listed by name.
- **Connection**: the listen port, DHT, UPnP and local peer discovery. A change to these restarts the engine. **Tracker list** takes a web address and adds its trackers to new public torrents; seedfast fetches it once a day.
- **Speed**: download and upload limits, and an alternative pair you can switch on.
- **Seeding**: the share ratio and seeding time goals.
- **Radarr and Sonarr**: the API server below.
- **Notifications**: how long a download may sit without progress (**Stalled after**) before it raises an alert.
- **Import**: bring torrents over from qBittorrent.

The tray menu has **Open**, **Stop All** (or **Resume All**) and **Quit**. The tooltip shows the download and upload speed.

## Radarr and Sonarr

The API is off until you turn it on. In **Settings > Radarr and Sonarr**:

1. Switch on **Enable API**.
2. Keep the address `127.0.0.1` when Radarr and Sonarr run on this computer. If they run in a container, use an address the container can reach, such as `0.0.0.0`, and give the container the host's name or address.
3. Pick a port. The default is `8080`, which is also qBittorrent's WebUI port: change one of them if both run.
4. Keep the username `admin` or choose another, then **Set Password**. The password is kept in the system keyring, not in the config file.

In Radarr or Sonarr, open **Settings > Download Clients**, add **qBittorrent** and fill in the same host, port, username and password. Use a category such as `radarr` or `tv`: seedfast creates it if it is new, and the torrent goes to the category's folder when it has one, else to the download folder. Until a password is set nobody can sign in, and there is no "skip the password on localhost" option.

seedfast answers as qBittorrent 5.0 (`app/version` is `v5.0.0`, `app/webapiVersion` is `2.11.0`). Only what Radarr and Sonarr call is served, plus a few common calls for scripts; there is no WebUI. [ADR 0003](docs/adr/0003-qbittorrent-api-subset.md) lists what is covered.

## Import from qBittorrent

seedfast looks for qBittorrent's torrents in `~/.local/share/qBittorrent/BT_backup` and, for the Flatpak, in `~/.var/app/org.qbittorrent.qBittorrent/data/qBittorrent/BT_backup`. When it finds them and your list is empty, the window offers **Import from qBittorrent**. **Settings > Import** has the same button at any time, and **Choose…** for a `BT_backup` folder somewhere else. Quit qBittorrent first, or both will download the same files.

Each torrent is added where qBittorrent kept its files, so the data is checked in place and not downloaded again. The categories of qBittorrent's `categories.json` are created with their folders, including the ones no torrent uses; a category seedfast already has keeps its folder. Tags, the added and completed dates, the uploaded and downloaded totals, the seeding time and whether the torrent was stopped come along. A torrent seedfast already has is skipped, and one that cannot be read is listed in the report while the rest go on. It is a one-time copy, not a sync.

## Command line

`seedfast` steers the running app over a local socket. It does not start an engine of its own: with no app running it says so and exits with 3.

```sh
seedfast list
seedfast list --filter Movies --json
seedfast list --filter state:seeding
seedfast add "magnet:?xt=urn:btih:..." --category Movies
seedfast add ./file.torrent --path ~/Torrents
seedfast stop 1a2b3c4d
seedfast start all
seedfast category Shows 1a2b3c4d
seedfast delete --with-files 1a2b3c4d
printf '%s' "$PASSWORD" | seedfast api-password
seedfast config apply ./settings.toml
```

`--filter` takes a category (with its subcategories), `state:NAME`, `tag:NAME` or `tracker:HOST`. A torrent is named by its hash or the first characters of it, as long as they match one torrent; `start` and `stop` also take `all`. `category` with an empty name (`seedfast category "" 1a2b3c4d`) removes the category. Exit codes: 0 done, 1 any other failure, 2 a bad request, 3 seedfast is not running.

`api-password` reads the Radarr and Sonarr password from standard input and stores it in the keyring. `config apply` lays the settings in a TOML file over the ones in use and leaves the rest alone, so a file with two lines changes two settings. Torrent copies, skip patterns and the tracker list are off until set ([ADR 0006](docs/adr/0006-add-time-options-outside-the-engine-table.md)).

With the Flatpak, run the same commands through it:

```sh
flatpak run --command=seedfast io.github.raphael_soares.seedfast list
```

## Building

```sh
mise install
just hooks
just check
```

`just run-gui-dev` runs the window against an isolated `./.dev/` tree. [CONTRIBUTING.md](CONTRIBUTING.md) has the rest, including the Flatpak build.

## How it works

seedfast embeds [librqbit](https://github.com/ikatson/rqbit), a BitTorrent engine written in Rust, in the app process. Categories, tags and history that the engine has no place for are kept beside it in one file, and Radarr and Sonarr reach the same engine through a small HTTP server inside the app. There is no seedfast account, server or telemetry. [PRODUCT.md](PRODUCT.md) says what seedfast is and is not, and the decisions are in [docs/adr/](docs/adr/).

## License

[MIT](LICENSE).
