# UI cleanup

Approved by the owner on 2026-12-21, from screenshots of the installed 0.3.2.

## Intent

The window is used to watch torrents seed. Most of what it draws today is detail for the rare download: fifteen status phrases, eight columns, three action buttons in the header, a detail tab that repeats another. The cleanup keeps what a seeding list needs in sight and moves the rest one hover or one click away.

## Goals

- One-word statuses in the list.
- A list that always fits the window: no horizontal scroll, no column edges to drag.
- A header with the title, the search and the add button, nothing else.
- A torrent window whose header is the name, and whose tabs do not repeat each other.
- A file list without the row that repeats the torrent's name.
- A place to choose the theme.

## Non-goals

- The sidebar's state filters (`StateFilter`) keep their names and rules.
- No new appearance options besides the theme (no density, no text size).
- Trackers and Peers tabs stay as they are.

## Anti-goals

- A status the owner has to decode. Each word must be readable alone.
- A control that only does something in a state the app is rarely in, left permanently on screen.

## Approaches

1. **Clean the existing screens in place (chosen).** Same structure (sidebar, table, modal with tabs), fewer parts in each. It keeps the decisions already made for this app: table listings, minimal modal tabs, macOS and GNOME look.
2. **Replace the table with two-line rows** (name above, status and figures below). Rejected: the list layout was already tried and turned down for this app.
3. **Turn the torrent window into a side inspector.** Rejected: more to draw at once, and the inspector was moved out of the default view before.

## Design

### Status words

`State::label()` returns one of six words. `State::detail()` returns the precise phrase and is shown as the tooltip of the status cell and nowhere else.

| Word | States |
|---|---|
| Downloading | `Downloading`, `ForcedDl`, `MetaDl`, `ForcedMetaDl`, `Allocating` |
| Seeding | `Uploading`, `ForcedUp`, `StalledUp`, `QueuedUp` |
| Stalled | `StalledDl`, `QueuedDl` |
| Stopped | `StoppedDl`, `StoppedUp` |
| Checking | `CheckingDl`, `CheckingUp`, `CheckingResumeData`, `Moving` |
| Error | `Error`, `MissingFiles`, `Unknown` |

`detail()` keeps today's phrases, without commas: "Seeding, idle" becomes "Seeding with no peers downloading". The CLI's `list` prints the six words too; its `--json` output is untouched.

### List

- Default columns: Name, Status, Size, Down, Up, Ratio. The other thirteen stay in the header's context menu.
- Name takes 40% of the table's width. The other shown columns share the rest equally. With Name alone, it takes all of it. Columns cannot be resized, and text that does not fit is cut with an ellipsis and kept in the tooltip where it already is.
- A saved column set equal to the old default (Name, Status, Size, Down, Up, Time Left, Ratio, Category) becomes the new default on load. Any other saved set is kept.
- The state icon before the name is gone. A stopped torrent's name stays dimmed; an error stays red in the Status cell.

### List header

Title on the left, a search button and the add button on the right. The Resume, Stop and Remove buttons are gone: Space, Delete and the row menu already do those.

The search button turns into the search field when clicked, on Ctrl+F, or when a letter or a digit is typed while nothing else has the keyboard. The typed character lands in the field. The field goes back to a button when it loses focus while empty, and Escape empties it and closes it. While a search text is set, the field stays open.

### Sidebar

The Status section is not drawn while every torrent matches `StateFilter::Seeding` and no state filter is selected. It comes back as soon as one torrent is in another state.

### Tag page of the row menu

- The page is as wide as the rest of the menu (220).
- Each tag in use is one row with the tag's name: a check icon when every torrent of the selection has it, the tag icon otherwise. Clicking adds it or takes it off, and closes the menu.
- The "New tag…" field fills the menu's width at the foot.

### Torrent window

- Header: the name and the close button. No state icon, no summary line, no progress bar.
- Tabs: General, Files, Trackers, Peers. Options is gone.
- General card rows: Status (the word; while downloading, followed by the bar and the percent), Category (the combo), Tags (the chip editor), Save path (the path and "Move…"), Added. The four figures above it and "Show more" stay.

### Files

- No row for the torrent's own top folder. Its children are listed at the top level. Folders below it still fold.
- First row: a tri-state tick, "N files" and the total size. Ticking it selects all or none (the keep-one rule still applies in the torrent window).
- Larger entries first within a folder; folders are sized by their content.
- No separator lines between rows.
- The percent column shows only while the torrent is not complete.
- The add dialog uses the same component and gets the same changes.

### Appearance

Settings gets an Appearance pane with one row, Theme: System, Light, Dark, then one entry per theme file in the themes folder (Noctalia shows as "Noctalia" when `noctalia.json` exists). The choice is saved in `gui.json` as `theme`.

A `gui.json` with no `theme` key means `noctalia.json`, which falls back to System while that file does not exist. So an install that follows Noctalia today keeps doing it, and the pane shows System selected where the file is missing. Theme files that fail to load are listed under the row, one line each.

## Delivery

Two pull requests:

1. Status words, list, list header, sidebar, tag page.
2. Torrent window, files, Appearance.

Each is checked on screen from a local build before it is opened.

## Left to the builder

- Where the search-open flag lives (egui memory or the view model).
- How the table gets its widths from egui_extras.
- The exact wording of `State::detail()` for states not named above.
