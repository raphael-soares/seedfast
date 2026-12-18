# AGENTS.md

## Layout
- `crates/seedfast-core`: library with all logic and I/O (qBittorrent Web API client, session, incremental sync model, actions, config, keyring, alert rules). No egui, eframe, winit or fastframe UI crates; `tests/boundary.rs` enforces it.
- `crates/seedfast-cli`: binary `seedfast` (list, add, start, stop, delete, set category). Commands only translate to `seedfast_core`.
- `crates/seedfast-gui`: binary `seedfast-gui` (egui + fastframe). Uses the core as a library.
- `crates/seedfast-testkit`: a fake qBittorrent engine on `tiny_http`, for tests only.

## Rules
- seedfast talks to qBittorrent 5.x only through the Web API (`/api/v2`).
- Flatpak is the only distribution channel. Code that behaves differently in the sandbox is gated on `FLATPAK_ID` and nothing else.
- `ui/` only draws and emits `Action`. All I/O goes through the backend (`Command`/`Event`).
- No literal colour outside `theme.rs`, except the tray's own ink.
- Never log the password, the `SID` cookie or a full magnet URI (log the info hash).
- All UI text is English. Buttons use Title Case and a verb, with `…` when they ask for more input.
- No em or en dashes anywhere (code, comments, docs, commits).
- Comments default to zero; see the `comentarios` skill. Structural decisions go in `docs/adr/`.
- Commits follow Conventional Commits and carry no `Co-Authored-By`; lefthook enforces both.
- Tests assert observable behaviour (see the `testes` skill). API tests run against the fake engine and the fixtures recorded from a real engine in `crates/seedfast-testkit/fixtures/`.
- Definition of done: `just check` is green and the new behaviour has a test.
- The generic GUI code (theme, icons, widgets, instance, window state) is copied from syncfast, not shared through a crate (ADR 0001). A fix in one copy is ported by hand to the other.

## Environment
- Toolchain is pinned in `rust-toolchain.toml`. Run `mise install` and `just hooks` once per clone.
- Dev mode: `just run-gui-dev` / `just run-cli-dev <args>` use `./.dev/` and `SEEDFAST_KEYSTORE=memory`.
- `just capture-fixtures` records the API fixtures from a throwaway engine (`QBT_BIN`, default `qbittorrent-nox`).
- The `[patch.crates-io]` block in `Cargo.toml` pins the crmne egui and winit forks. If it ever stops resolving against the fastframe tag, remove the whole block (fastframe works with upstream egui and winit) and note it here.
