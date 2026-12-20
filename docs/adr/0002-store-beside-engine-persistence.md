# 0002: A store beside librqbit's persistence

## Context
librqbit persists its torrent list and the progress it needs to resume, and nothing else. It has no categories, tags, added or completed dates, seeding time or lifetime transfer totals, and its upload and download counters restart whenever a torrent is paused, moved or rechecked. seedfast needs all of those to show ratio and seeding time that survive restarts, to file torrents in category folders and to hold magnets whose metadata has not arrived (ADR 0005). A crash can happen between librqbit's write and ours, so the two must be able to disagree without losing anything.

## Decision
- One JSON file, `$XDG_DATA_HOME/seedfast/store.json`, beside librqbit's own folder `$XDG_DATA_HOME/seedfast/engine/`. It is read by `Store::load` and written by `Store::save` in `seedfast-core::store`.
- It holds three maps and the set of known tags:
  - `categories`: by path (`Games/Switch` beside `Games`), each with an optional folder. A category without one uses its nearest ancestor's, then the download folder.
  - `entries`: by lowercase hex info-hash (librqbit's numeric ids change on a re-add). Each has the category, tags, `added_on`, `completed_on`, `seeding_seconds`, `uploaded_base`, `downloaded_base` and `moved_by_hand` (set by **Move Data**). The bases hold the totals from before the engine's current counters started; the engine's counters add to them, and the counters are folded into the bases before a stop, a move, a recheck or an exit.
  - `pending`: magnets still waiting for their metadata.
  - `tags`: the tags created on their own, so one shows before any torrent has it. Each entry also has `last_activity`, the last second it sent or received data.
- Every write goes through `fastframe_file::write`, which writes a temporary file beside the target, flushes it and renames it over the target, so a reader sees the old file or the new one. The store is saved after each change and again before the session stops on Quit.
- A missing file is an empty store. A file that cannot be parsed is an error (`StoreError::Damaged`) and the engine refuses to start, so a damaged store is never replaced by an empty one on the next save.
- Recovery reconciles the two sides at start (`adopt_unknown`):
  - A torrent librqbit holds and the store has never heard of (a crash between the two writes, or a deleted store) is kept, uncategorised, with `added_on` set to now.
  - A hash that is now in librqbit is dropped from `pending`.
  - A store entry for a torrent librqbit no longer holds is ignored: the list is built from librqbit's torrents plus `pending`.
  - Every pending magnet starts fetching its metadata again.
- Order of writes: a torrent file goes into librqbit first and then into the store, and a delete leaves librqbit first and then the store, so a crash between them leaves a torrent that recovery handles, never a ghost row. A magnet is the other way round: its `pending` record is saved before anything else happens (ADR 0005).
- A category change relabels the torrent only. Its folder applies when a torrent is added; **Move Data** is the explicit action.

## Consequences
- Ratio and seeding time are right after restarts and moves, but only as exact as the last save: a hard kill loses what happened since the previous one.
- The store is one file read whole on start. That is fine for a personal library and would need a rethink for tens of thousands of torrents.
- Settings live in a separate `config.toml` under `$XDG_CONFIG_HOME/seedfast/`, never a password; the API password is in the keyring.
- The importer (README) fills the same entries, so an imported torrent keeps its ratio and seeding time.
