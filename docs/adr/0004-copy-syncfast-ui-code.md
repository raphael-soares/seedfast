# 0004: Copy syncfast's UI code instead of sharing it

## Context
seedfast follows syncfast's look and structure (Apple HIG layout with fastframe visuals). The generic window code is the same in both: the theme, the icon set, the widgets, single-instance handling, the saved window state and appearance. The fastframe crates already share the parts that are truly common. What is left is app-level egui code, not a stable library: syncfast edits it as its screens need.

## Decision
- The generic GUI code is copied from `syncfast-gui` into `seedfast-gui`, and not moved into a shared crate or a git dependency: `theme.rs`, `icons.rs`, `appearance.rs`, `instance.rs`, `gui_state.rs` and `ui/widgets/`.
- The fastframe crates stay a dependency (`Cargo.toml`), so what is truly common is still shared.
- Each copy is the owner of its own code. A fix in one is ported by hand to the other; there is no sync step.
- The copies are allowed to diverge where seedfast needs it. Today `theme.rs`, `icons.rs`, `instance.rs`, `gui_state.rs` and, in `ui/widgets/`, `sidebar_row.rs`, `status_badge.rs` and `inline_error.rs` differ from syncfast's, and the sidebar's directory tree is flat and arrow-free like a GNOME sidebar, not a disclosure tree.
- Nothing in `seedfast-core` takes part: the UI boundary of the core is the same as in syncfast's ADR 0001, and the copies live only in `seedfast-gui`.

## Consequences
- seedfast builds alone. No cross-repository path or git dependency, no extra crate to release, and the Flatpak vendors one workspace.
- A bug can be fixed in one app and stay in the other until someone ports it. The cost is accepted because the widget set is small and each app changes it for its own screens.
- When a third app needs the same code, or the copies drift enough to hurt, the answer is a shared crate and a new ADR, not a third copy.
- Reviewers should look for a copied file in a diff and ask whether the same fix belongs in syncfast.
