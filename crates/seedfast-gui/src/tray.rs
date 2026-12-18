//! The tray item: the transfer speeds as tooltip and a fixed menu. The pure
//! parts (tooltip text, menu state) are separate so they can be tested.

use fastframe_shell::Waker;
use fastframe_tray::{Config, DrawIcon, Event, IconColour, MenuItem};
use resvg::tiny_skia::{Pixmap, Transform};
use resvg::usvg;

use crate::snapshot::Snapshot;
use crate::ui::format;

pub const ID_OPEN: &str = "open";
pub const ID_TOGGLE_ALL: &str = "toggle-all";
pub const ID_QUIT: &str = "quit";

const TITLE: &str = "seedfast";
const ENGINE_STOPPED: &str = "seedfast: engine stopped";
const ICON_SVG: &str = include_str!("../assets/app-icon/seedfast.svg");
const ICON_VIEWBOX: f32 = 512.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    StopAll,
    ResumeAll,
    Quit,
}

#[must_use]
pub fn tooltip(down: u64, up: u64) -> String {
    format!("↓ {} ↑ {}", format::speed(down), format::speed(up))
}

/// What the item says on hover: the speeds, or that the engine is down.
#[must_use]
pub fn status_tooltip(snapshot: Option<&Snapshot>, engine_running: bool) -> String {
    if !engine_running {
        return ENGINE_STOPPED.to_owned();
    }
    let (down, up) = snapshot.map_or((0, 0), |s| (s.server.dl_info_speed, s.server.up_info_speed));
    tooltip(down, up)
}

/// What the menu says and allows, from the engine and the torrents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuState {
    pub running: bool,
    pub all_stopped: bool,
}

impl MenuState {
    #[must_use]
    pub fn of(snapshot: Option<&Snapshot>, engine_running: bool) -> Self {
        Self {
            running: engine_running,
            all_stopped: snapshot.is_some_and(Snapshot::all_stopped),
        }
    }

    fn toggle_label(self) -> &'static str {
        if self.all_stopped {
            "Resume All"
        } else {
            "Stop All"
        }
    }
}

#[must_use]
pub fn menu_items(state: MenuState) -> Vec<MenuItem> {
    vec![
        MenuItem::action(ID_OPEN, "Open"),
        MenuItem::action(ID_TOGGLE_ALL, state.toggle_label()).enabled(state.running),
        MenuItem::Separator,
        MenuItem::action(ID_QUIT, "Quit"),
    ]
}

#[must_use]
pub fn action(event: &Event, state: MenuState) -> Option<TrayAction> {
    match event {
        Event::Toggle | Event::Show | Event::Menu(ID_OPEN) => Some(TrayAction::Open),
        Event::Menu(ID_TOGGLE_ALL) if state.running => Some(if state.all_stopped {
            TrayAction::ResumeAll
        } else {
            TrayAction::StopAll
        }),
        Event::Menu(ID_QUIT) => Some(TrayAction::Quit),
        Event::Menu(_) => None,
    }
}

/// The app icon as straight-alpha RGBA, `size` pixels square. A blank icon
/// if it cannot be drawn.
#[must_use]
pub fn render(size: usize) -> Vec<u8> {
    draw_pixmap(size).map_or_else(
        || vec![0; size * size * 4],
        |pixmap| {
            pixmap
                .pixels()
                .iter()
                .flat_map(|pixel| {
                    let color = pixel.demultiply();
                    [color.red(), color.green(), color.blue(), color.alpha()]
                })
                .collect()
        },
    )
}

fn draw_pixmap(size: usize) -> Option<Pixmap> {
    let edge = u16::try_from(size.max(1)).ok()?;
    let tree = usvg::Tree::from_str(ICON_SVG, &usvg::Options::default()).ok()?;
    let mut pixmap = Pixmap::new(u32::from(edge), u32::from(edge))?;
    let scale = f32::from(edge) / ICON_VIEWBOX;
    resvg::render(
        &tree,
        Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    Some(pixmap)
}

const DRAW: DrawIcon = render;

#[derive(Debug)]
pub struct Tray {
    item: fastframe_tray::Tray,
    state: MenuState,
    tooltip: String,
}

impl Tray {
    /// `None` when the session has no bus for the item.
    #[must_use]
    pub fn spawn(waker: &Waker) -> Option<Self> {
        let state = MenuState::of(None, false);
        let wake = waker.clone();
        let mut tray = fastframe_tray::Tray::spawn(
            Config {
                id: "seedfast",
                title: TITLE.into(),
                icon: DRAW,
                template_icon: None,
                themed_icon: true,
                menu: menu_items(state),
            },
            move || wake.wake(),
        )?;
        tray.set_icon_colour(IconColour::Original);
        tray.set_tooltip(ENGINE_STOPPED);
        Some(Self {
            item: tray,
            state,
            tooltip: ENGINE_STOPPED.to_owned(),
        })
    }

    /// Updates only what changed since the last call.
    pub fn update(&mut self, snapshot: Option<&Snapshot>, engine_running: bool) {
        let state = MenuState::of(snapshot, engine_running);
        if state != self.state {
            for (item, old) in menu_items(state).iter().zip(menu_items(self.state)) {
                if *item == old {
                    continue;
                }
                if let MenuItem::Action {
                    id, label, enabled, ..
                } = item
                {
                    self.item.set_label(id, label.clone());
                    self.item.set_enabled(id, *enabled);
                }
            }
            self.state = state;
        }
        let tooltip = status_tooltip(snapshot, engine_running);
        if tooltip != self.tooltip {
            self.item.set_tooltip(tooltip.clone());
            self.tooltip = tooltip;
        }
    }

    #[must_use]
    pub fn events(&self) -> Vec<TrayAction> {
        self.item
            .events()
            .iter()
            .filter_map(|event| action(event, self.state))
            .collect()
    }

    #[must_use]
    pub fn is_shown(&self) -> bool {
        self.item.is_shown()
    }

    pub fn attach(&mut self) {
        self.item.attach();
    }

    pub fn create_item(&mut self) {
        self.item.create_item();
    }
}

#[cfg(test)]
mod tests {
    use seedfast_core::model::{ServerState, State, Torrent};

    use super::*;

    fn torrent(state: State) -> Torrent {
        Torrent {
            hash: "h".into(),
            state,
            ..Torrent::default()
        }
    }

    fn snapshot(states: &[State]) -> Snapshot {
        Snapshot {
            torrents: states.iter().copied().map(torrent).collect(),
            ..Snapshot::default()
        }
    }

    fn labels(items: &[MenuItem]) -> Vec<String> {
        items
            .iter()
            .map(|item| match item {
                MenuItem::Action { label, .. } => label.clone(),
                MenuItem::Separator => "---".to_owned(),
            })
            .collect()
    }

    fn toggle_enabled(items: &[MenuItem]) -> bool {
        items.iter().any(|item| {
            matches!(item, MenuItem::Action { id, enabled: true, .. } if *id == ID_TOGGLE_ALL)
        })
    }

    #[test]
    fn tooltip_formats_speeds() {
        assert_eq!(tooltip(1_200_000, 300_000), "↓ 1.2 MB/s ↑ 300.0 KB/s");
        assert_eq!(tooltip(0, 0), "↓ 0 B/s ↑ 0 B/s");
    }

    #[test]
    fn tooltip_when_engine_stopped() {
        let busy = Snapshot {
            server: ServerState {
                dl_info_speed: 5,
                up_info_speed: 6,
                ..ServerState::default()
            },
            ..snapshot(&[State::Downloading])
        };

        assert_eq!(
            status_tooltip(Some(&busy), false),
            "seedfast: engine stopped"
        );
        assert_eq!(status_tooltip(None, false), "seedfast: engine stopped");
        assert_eq!(status_tooltip(Some(&busy), true), "↓ 5 B/s ↑ 6 B/s");
    }

    #[test]
    fn menu_label_flips_when_all_stopped() {
        let active = snapshot(&[State::Downloading, State::StoppedUp]);
        let stopped = snapshot(&[State::StoppedUp, State::StoppedDl]);

        let active_menu = menu_items(MenuState::of(Some(&active), true));
        let stopped_menu = menu_items(MenuState::of(Some(&stopped), true));

        assert_eq!(labels(&active_menu), ["Open", "Stop All", "---", "Quit"]);
        assert_eq!(labels(&stopped_menu), ["Open", "Resume All", "---", "Quit"]);
    }

    #[test]
    fn stop_all_is_disabled_while_the_engine_is_not_running() {
        let snapshot = snapshot(&[State::Downloading]);

        assert!(toggle_enabled(&menu_items(MenuState::of(
            Some(&snapshot),
            true
        ))));
        assert!(!toggle_enabled(&menu_items(MenuState::of(
            Some(&snapshot),
            false
        ))));
    }

    #[test]
    fn menu_entries_map_to_tray_actions() {
        let running = MenuState::of(Some(&snapshot(&[State::Downloading])), true);
        let stopped = MenuState::of(Some(&snapshot(&[State::StoppedUp])), true);
        let down = MenuState::of(None, false);

        assert_eq!(
            action(&Event::Menu(ID_OPEN), running),
            Some(TrayAction::Open)
        );
        assert_eq!(action(&Event::Toggle, running), Some(TrayAction::Open));
        assert_eq!(action(&Event::Show, running), Some(TrayAction::Open));
        assert_eq!(
            action(&Event::Menu(ID_TOGGLE_ALL), running),
            Some(TrayAction::StopAll)
        );
        assert_eq!(
            action(&Event::Menu(ID_TOGGLE_ALL), stopped),
            Some(TrayAction::ResumeAll)
        );
        assert_eq!(action(&Event::Menu(ID_TOGGLE_ALL), down), None);
        assert_eq!(action(&Event::Menu(ID_QUIT), down), Some(TrayAction::Quit));
    }

    #[test]
    fn icon_draws_opaque_pixels_at_the_asked_size() {
        let rgba = render(64);

        assert_eq!(rgba.len(), 64 * 64 * 4);
        assert!(rgba.as_chunks::<4>().0.iter().any(|px| px[3] == 255));
    }
}
