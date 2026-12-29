# AGENTS.md

## Layout
- `crates/seedfast-core`: library with all logic and I/O (the librqbit engine, the store beside it, config, keyring, control socket, qBittorrent importer, alert rules, torrent model). No egui, eframe, winit or fastframe UI crates.
- `crates/seedfast-api`: the qBittorrent Web API subset for Radarr and Sonarr (axum), served over the core's `Engine`.
- `crates/seedfast-cli`: binary `seedfast` (list, add, start, stop, delete, category). It sends each command to the running app over the control socket and does not start an engine.
- `crates/seedfast-gui`: binary `seedfast-gui` (egui + fastframe). Runs the engine and the API server, and uses the core as a library.

## Rules
- The engine is librqbit, embedded. seedfast has no client for any other server (ADR 0001).
- Flatpak is the only distribution channel. Code that behaves differently in the sandbox is gated on `FLATPAK_ID` and nothing else.
- `ui/` only draws and emits `Action`. All I/O goes through the backend (`Command`/`Event`).
- No literal colour outside `theme.rs`, except the tray's own ink.
- Never log the password, the `SID` cookie or a full magnet URI (log the info hash).
- All UI text is English. Buttons use Title Case and a verb, with `…` when they ask for more input.
- No em or en dashes anywhere (code, comments, docs, commits).
- Comments default to zero; see the `code-comments` skill. Structural decisions go in `docs/adr/`.
- Commits follow Conventional Commits and carry no `Co-Authored-By`; lefthook enforces both.
- Tests assert observable behaviour (see the `writing-tests` skill). Core tests run a real librqbit session on loopback; API tests send recorded Radarr and Sonarr request shapes; GUI tests go through the accessibility tree with `egui_kittest`.
- Definition of done: `just check` is green and the new behaviour has a test.
- The generic GUI code (theme, icons, widgets, instance, window state) is copied from syncfast, not shared through a crate (ADR 0004). A fix in one copy is ported by hand to the other.
- A magnet never enters librqbit until its metadata is in hand (ADR 0005); do not call `Session::delete` on a torrent without metadata.

## Docs
- `PRODUCT.md` (scope and principles), `CONTRIBUTING.md`, `docs/adr/`, `docs/superpowers/specs/` (the design spec).

## Environment
- Toolchain is pinned in `rust-toolchain.toml`. Run `mise install` and `just hooks` once per clone.
- Dev mode: `just run-gui-dev` / `just run-cli-dev <args>` use `./.dev/` and `SEEDFAST_KEYSTORE=memory`.
- The `[patch.crates-io]` block in `Cargo.toml` pins the crmne egui and winit forks. If it ever stops resolving against the fastframe tag, remove the whole block (fastframe works with upstream egui and winit) and note it here.
