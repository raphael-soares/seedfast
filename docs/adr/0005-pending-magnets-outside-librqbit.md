# 0005: Pending magnets stay outside librqbit until metadata arrives

## Context
A magnet has no file list, size or name until peers send the metadata, which can take long or never happen. librqbit accepts such a magnet as a managed torrent, but its `Session::delete` loads the torrent's metadata with `.expect("TODO")` (librqbit 9.1.0, `session.rs`), so deleting a torrent that has none panics. In the app that is the backend thread. A user can delete a magnet that is still fetching, and so can Radarr or Sonarr, through the API.

The add sheet also wants the file list before anything is added, and must never remove a torrent the user already had.

## Decision
- `Engine::add` with a magnet never gives the magnet to librqbit as a torrent. It writes a `Pending` record to the store (magnet, category, tags, save path, selected files, stopped flag, added time; ADR 0002) and spawns a task that fetches the metadata with librqbit's list-only add, which adds nothing to the session. The record is on disk before `add` returns.
- When the metadata arrives, the task adds the torrent from the fetched `.torrent` bytes, so the metadata is not fetched twice, then moves the record into `entries`. A failed fetch or add is tried again after 60 seconds, with no other limit. When the engine starts it resumes the fetch of every pending record.
- Until then the torrent is a row built from the record: state `metaDL` ("Fetching metadata" in the window), no size, no files. `has_metadata` is false. Start and stop skip it, and setting a category, tags or the files to download edit the record.
- Deleting a pending magnet removes its record and aborts its fetch task. It never calls `Session::delete`, so the panic cannot be reached. A torrent that is in the session always has metadata.
- A hash is looked up in the session and in `pending` before any add, and an add of one the engine already has is refused (`EngineError::Exists`) with nothing touched.
- The add sheet reads a magnet's file list with the same list-only call, so no torrent is created while the sheet is open:
  - **Cancel** drops the fetch and nothing else. It has nothing to remove, so it cannot remove a torrent that was already in the list.
  - A magnet or file whose hash is already in the list closes the sheet and selects that row; nothing is added or removed.
  - **Add** after the metadata arrived adds from the fetched bytes. **Add** before it makes the magnet a pending one.
- A `.torrent` file has its metadata already and goes straight into librqbit.

## Consequences
- A magnet that never finds peers stays in the list as `metaDL`, retrying each minute, until the user deletes it. That is intended: nothing is lost on a restart, and a slow magnet is not dropped on its own.
- The pending list is seedfast's code to keep right: the record and the task must both go on a delete, and the engine must treat the hash as taken while it is pending.
- The guard is in seedfast, so an upgrade of librqbit that fixes `delete` does not change the design; revisit this ADR only if a future version also lists a magnet's metadata state reliably.
- Radarr and Sonarr, which add magnets without metadata, get the same behaviour through the API.
