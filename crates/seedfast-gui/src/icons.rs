use seedfast_core::model::State;

fastframe_icons::icons! {
    /// Every icon the interface draws. Shared Lucide icons come from
    /// fastframe-icons; the rest are Lucide files copied to `assets/icons/`.
    pub enum Icon {
        prefix: "seedfast-icon-",
        directory: "../assets/icons/",
        ArrowDown => "arrow-down",
        ArrowUp => "arrow-up",
        Bell => "bell",
        Book => "book",
        Check => lucide "check",
        ChevronDown => lucide "chevron-down",
        ChevronLeft => lucide "chevron-left",
        ChevronRight => lucide "chevron-right",
        CircleAlert => lucide "circle-alert",
        Clock => lucide "clock",
        CloudOff => "cloud-off",
        Download => "download",
        Ellipsis => lucide "ellipsis",
        ExternalLink => lucide "external-link",
        EyeOff => lucide "eye-off",
        Film => "film",
        File => "file",
        Filter => "funnel",
        Folder => "folder",
        FolderOpen => "folder-open",
        Gamepad => "gamepad-2",
        Gauge => "gauge",
        Globe => "globe",
        Inbox => "inbox",
        Info => lucide "info",
        Layers => "layers",
        LogOut => lucide "log-out",
        Magnet => "magnet",
        Megaphone => "megaphone",
        Pause => lucide "pause",
        Play => lucide "play",
        Plug => "plug",
        Plus => lucide "plus",
        RadioTower => "radio-tower",
        Refresh => lucide "refresh-cw",
        RotateCcw => "rotate-ccw",
        ScrollText => "scroll-text",
        Search => lucide "search",
        Server => "server",
        Sliders => "sliders-horizontal",
        Settings => lucide "settings",
        Square => lucide "square",
        Tag => "tag",
        Tags => "tags",
        Trash => lucide "trash-2",
        Tv => "tv",
        Users => lucide "users",
        TriangleAlert => "triangle-alert",
        X => lucide "x",
        Zap => "zap",
    }
}

/// The icon beside a torrent's state, so colour is never the only signal.
#[must_use]
pub fn state_icon(state: State) -> Icon {
    match state {
        State::Downloading | State::ForcedDl => Icon::ArrowDown,
        State::MetaDl | State::ForcedMetaDl => Icon::Magnet,
        State::Uploading | State::ForcedUp | State::StalledUp => Icon::ArrowUp,
        State::StoppedUp => Icon::Check,
        State::StoppedDl => Icon::Pause,
        State::QueuedDl | State::QueuedUp => Icon::Clock,
        State::StalledDl => Icon::TriangleAlert,
        State::CheckingDl
        | State::CheckingUp
        | State::CheckingResumeData
        | State::Allocating
        | State::Moving => Icon::Refresh,
        State::Error | State::MissingFiles | State::Unknown => Icon::CircleAlert,
    }
}

/// The icon's raw SVG, for rasterizers outside egui such as the tray.
#[must_use]
pub fn svg(icon: Icon) -> &'static str {
    std::str::from_utf8(icon.bytes()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_glyphs_are_complete_svg_documents() {
        for icon in [Icon::ArrowDown, Icon::ArrowUp, Icon::CloudOff] {
            let svg = svg(icon);
            assert!(svg.contains("<svg") && svg.contains("</svg>"), "{icon:?}");
        }
    }
}
