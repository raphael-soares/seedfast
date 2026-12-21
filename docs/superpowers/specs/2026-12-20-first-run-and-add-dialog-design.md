# First-run import, one-step add dialog and main window actions

## Intent

Someone who comes from qBittorrent opens seedfast and finds an empty window:
the import is three clicks deep and wants a hidden folder. The add dialog
takes two steps, the first nearly empty, and hides which folder a torrent
goes to. The owner asked for the parts of qBittorrent that work well to be
brought over, and expects his torrents and categories to be there.

## Goals

- With qBittorrent on the machine and an empty list, importing is one click
  on the first screen.
- The import brings every category with its folder, not only the ones a
  torrent uses.
- Adding a torrent is one dialog that shows where it goes, how much room is
  left and what is inside.
- Resume, Stop and Remove are reachable with the mouse without a context
  menu.

## Non-goals

- Several magnet links in one go. Manual adds are rare here.
- Moving the detail view out of its window, new columns, a queue.
- The dotfiles cutover (Radarr, Sonarr, autostart). It has its own spec.

## Anti-goals

- An import that changes a category folder the user already set in seedfast.
- A dialog that jumps in size when the file list arrives.
- Arrows or tree lines in the sidebar. The file tree is the only tree.

## Approaches

**Finding qBittorrent**

1. Look in the two places it keeps its data (the system package and the
   Flatpak) and offer what is there. Picked: the Flatpak already has access
   to the home folder, and the user never has to find `BT_backup`.
2. Keep only the folder chooser and explain the path. Rejected: that is what
   exists and what failed.
3. Import without asking on first run. Rejected: adding torrents that start
   seeding is not something to do behind the user's back.

**The add dialog**

1. One wide sheet: the source on top, options on the left, files on the
   right. Picked: it is qBittorrent's dialog, and nothing moves when the
   metadata arrives.
2. Keep two steps and tidy each. Rejected: the first step stays an empty box.

**The file list**

1. One tree widget used by the add dialog and the detail's Files tab.
   Picked: the two lists show the same thing and had drifted apart (sizes
   are misaligned in one of them).

## Design

### Import

- `import::detect(home)` looks at `~/.local/share/qBittorrent/BT_backup` and
  at `~/.var/app/org.qbittorrent.qBittorrent/data/qBittorrent/BT_backup`, in
  that order, and returns the first with a `.fastresume` in it, as a source:
  the folder, the number of torrents, the categories file beside it
  (`~/.config/qBittorrent/categories.json`, or the Flatpak's
  `config/qBittorrent/categories.json`), the number of categories and whether
  qBittorrent's `lockfile` is there.
- A folder the user picks by hand goes through the same lookup, so its
  categories come too when the file is where qBittorrent keeps it.
- The import creates each category of the file that seedfast lacks, with its
  folder. A category seedfast already has keeps its folder. The report says
  how many categories were added.
- The window asks for the source once, when the engine starts.
- Empty list, no search, the All filter, a source found: the empty state
  reads "Bring your torrents from qBittorrent", says how many torrents and
  categories it found, and has "Import from qBittorrent" as the main button
  with "Add Torrent…" beside it. While it runs it says "Importing…". The
  result goes to the log and, when something failed, to the error line.
- Settings > Import shows the source found with an Import button, and keeps
  "Choose…" for another folder.
- When the lockfile is there, both places say: "qBittorrent looks open. Quit
  it first, or both will download the same files."

### Add dialog

One sheet, 860 wide at most.

- Top: the link field with "Choose File…" beside it. A link that parses as a
  magnet is taken as it is typed or pasted; there is no "Add Magnet" button.
  A file shows its name in the field. Another link or file replaces the
  source, and the pending magnet of the old one is dropped as Cancel does.
- Opening the dialog with a magnet on the clipboard fills the field. Ctrl+V
  in the main window, with no field focused and a magnet on the clipboard,
  opens the dialog with it.
- Left column: Category; Save to, showing the folder the torrent will go to
  (the category's, a parent's or the default, with the home folder as `~`),
  a button to choose another and one to go back; under it "412 GB free" and,
  once the files are known, "18.4 GB needed", in the warning color when it
  does not fit; Tags as chips with a + that offers the known tags and a new
  one; "Start right away".
- Right column: the torrent's name and "7 of 8 files, 18.4 GB", then the file
  tree in a box of fixed height. Before a source: "Paste a magnet link or
  choose a .torrent file." While a magnet fetches: a spinner, "Fetching the
  file list…" and "You can add it now: every file downloads."
- Add is off until there is a source and at least one file is kept.

### File tree

- Folders fold; the top level starts open, the rest closed.
- A folder's box is ticked, empty or mixed, and ticking it sets everything
  inside. Its size is the sum.
- Files of a torrent with more than one entry at the top hang from a row
  named after the torrent, so there is always one box for everything. "Select
  All" and "Select None" go.
- Sizes sit in a right-aligned column. The detail's Files tab keeps its
  percent column and its rule that the last wanted file cannot be skipped.

### Main window

- With rows selected the toolbar shows Resume, Stop and Remove before the
  search field. Resume is off when none of them is stopped, Stop when all
  are.
- The sidebar foot shows the free space of the download folder's disk under
  the speeds.
- The detail's Options tab edits tags with the same chips as the add dialog.

## Decided by the builder

- Free space comes from `statvfs` on the nearest folder that exists, read on
  the backend thread.
- Where the tree keeps which folders are open.
- The icon of each new button.

## Proof

- Core tests: detect in both layouts, categories read from the file, import
  keeps an existing category's folder.
- Window tests: the empty state offers the import, a pasted magnet is taken,
  a folder's box sets its files, the selection toolbar sends each action,
  tags are added and removed from the detail.
- On the machine, after the release: the six torrents and ten categories of
  the owner's qBittorrent show in seedfast with one click, all complete.
