use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::Context as _;
use fastframe_instance::Claim;
use fastframe_shell::{Lease, Shell, Waker};
use seedfast_core::paths::Paths;
use seedfast_gui::app::{App, app_id};
use seedfast_gui::gui_state::{self, GuiState};
use seedfast_gui::instance::{self, Inbox, Request};
use seedfast_gui::theme::size;

const WINDOW_ICON: &[u8] = include_bytes!("../assets/app-icon/seedfast-256.png");
const LOG_FILTER: &str = "warn,zbus=error,seedfast_gui=info,seedfast_core=info";
const USAGE: &str =
    "usage: seedfast-gui [--start-hidden | reload-themes | <magnet-uri | file-path | file-uri>]";

#[derive(Debug, Clone, PartialEq, Eq)]
enum Launch {
    Open,
    StartHidden,
    ReloadThemes,
    /// A magnet link or the absolute path of a `.torrent`.
    Add(String),
}

/// `file:///a%20b.torrent` as a path. Only local URIs, as a file manager
/// hands them.
fn file_uri_path(uri: &str) -> Result<PathBuf, String> {
    let rest = uri
        .strip_prefix("file://")
        .ok_or_else(|| format!("\"{uri}\" is not a file URI"))?;
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = rest
                .get(i + 1..i + 3)
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .ok_or_else(|| format!("\"{uri}\" has a broken escape"))?;
            out.push(hex);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    let path = String::from_utf8(out).map_err(|_| format!("\"{uri}\" is not UTF-8"))?;
    Ok(PathBuf::from(path))
}

fn add_target(arg: &str) -> Result<String, String> {
    if arg.starts_with("magnet:?") {
        return Ok(arg.to_owned());
    }
    let path = if arg.starts_with("file://") {
        file_uri_path(arg)?
    } else {
        let path = PathBuf::from(arg);
        if path.is_absolute() {
            path
        } else {
            std::env::current_dir()
                .map_err(|err| format!("cannot resolve \"{arg}\": {err}"))?
                .join(path)
        }
    };
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| format!("\"{}\" is not UTF-8", path.display()))
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Launch, String> {
    let mut args = args.into_iter();
    let launch = match args.next().as_deref() {
        None => Launch::Open,
        Some("--start-hidden") => Launch::StartHidden,
        Some("reload-themes") => Launch::ReloadThemes,
        Some(other) if other.starts_with('-') => {
            return Err(format!("unknown argument \"{other}\""));
        }
        Some(target) => Launch::Add(add_target(target)?),
    };
    match args.next() {
        None => Ok(launch),
        Some(extra) => Err(format!("unexpected argument \"{extra}\"")),
    }
}

fn main() -> ExitCode {
    // Without logging nothing can be reported, but the app still runs.
    let _ = fastframe_log::Logging::new("seedfast-gui", env!("CARGO_PKG_VERSION"))
        .filter(LOG_FILTER)
        .init();
    let launch = match parse_args(std::env::args().skip(1)) {
        Ok(launch) => launch,
        Err(message) => {
            log::error!("{message}; {USAGE}");
            return ExitCode::from(2);
        }
    };
    let result = match launch {
        Launch::ReloadThemes => return reload_themes(),
        Launch::Open => run(false, Request::Show),
        Launch::StartHidden => run(true, Request::Show),
        Launch::Add(target) => run(false, Request::Add(target)),
    };
    result.unwrap_or_else(|err| {
        log::error!("{err:#}");
        ExitCode::FAILURE
    })
}

fn reload_themes() -> ExitCode {
    match instance::ask_to_reload_themes() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            log::error!("not running");
            ExitCode::FAILURE
        }
        Err(err) => {
            log::error!("cannot reach the running seedfast: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(start_hidden: bool, request: Request) -> anyhow::Result<ExitCode> {
    let paths = Paths::from_env().context("cannot find the user's folders")?;
    let waker = Waker::default();
    let inbox = Inbox::default();
    let _claim = match instance::claim(&request, &inbox, &waker) {
        Claim::First(guard) => guard,
        Claim::Running(_) => return Ok(ExitCode::SUCCESS),
        Claim::Declined | Claim::Unanswered => {
            log::error!("seedfast is already running but did not answer");
            return Ok(ExitCode::FAILURE);
        }
    };
    if matches!(request, Request::Add(_)) {
        inbox.push(request);
    }
    let gui = GuiState::load(&gui_state::file(&paths));
    let app = App::new(&paths, &waker, inbox, gui).context("cannot start the backend")?;
    Shell::new(app, &waker)
        .start_hidden(start_hidden)
        .idle(fastframe_tray::idle)
        .run(|lease: Lease<App>| {
            let geometry = lease.peek(App::geometry);
            eframe::run_native(
                "Torrents",
                native_options(geometry),
                Box::new(move |cc| {
                    let mut app = lease.take(&cc.egui_ctx);
                    app.attach(&cc.egui_ctx);
                    Ok(Box::new(Window {
                        app,
                        recovery_checked: false,
                    }))
                }),
            )
        })
        .map_err(|err| anyhow::anyhow!("the window failed: {err}"))?;
    Ok(ExitCode::SUCCESS)
}

fn native_options(geometry: fastframe_shell::window::Geometry) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Torrents")
        .with_app_id(app_id())
        .with_inner_size(size::WINDOW_DEFAULT);
    match eframe::icon_data::from_png_bytes(WINDOW_ICON) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(err) => log::warn!("cannot load the window icon: {err}"),
    }
    let viewport = geometry
        .apply(viewport)
        .with_min_inner_size(size::WINDOW_MIN);
    eframe::NativeOptions {
        viewport,
        // The geometry lives in gui.json; eframe's own copy would fight it.
        persist_window: false,
        ..Default::default()
    }
}

/// eframe's view of one window; the app goes back to the shell when it drops.
struct Window {
    app: fastframe_shell::Held<App>,
    recovery_checked: bool,
}

impl eframe::App for Window {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        self.app.window_colour().to_normalized_gamma_f32()
    }

    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if !std::mem::replace(&mut self.recovery_checked, true) {
            fastframe_shell::window::recover_offscreen(ctx, frame);
        }
        self.app.window_logic(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.app.frame_ui(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAGNET: &str = "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c";

    fn parse(args: &[&str]) -> Result<Launch, String> {
        parse_args(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn the_embedded_window_icon_is_a_square_png() {
        let icon = eframe::icon_data::from_png_bytes(WINDOW_ICON).unwrap();

        assert_eq!((icon.width, icon.height), (256, 256));
    }

    #[test]
    fn no_argument_opens_the_window() {
        assert_eq!(parse(&[]), Ok(Launch::Open));
        assert_eq!(parse(&["--start-hidden"]), Ok(Launch::StartHidden));
        assert_eq!(parse(&["reload-themes"]), Ok(Launch::ReloadThemes));
    }

    #[test]
    fn magnets_and_paths_become_adds() {
        assert_eq!(parse(&[MAGNET]), Ok(Launch::Add(MAGNET.to_owned())));
        assert_eq!(
            parse(&["/home/ada/a.torrent"]),
            Ok(Launch::Add("/home/ada/a.torrent".to_owned()))
        );
        assert_eq!(
            parse(&["file:///home/ada/Big%20Buck%20Bunny.torrent"]),
            Ok(Launch::Add("/home/ada/Big Buck Bunny.torrent".to_owned()))
        );
    }

    #[test]
    fn relative_path_is_made_absolute() {
        let Ok(Launch::Add(path)) = parse(&["a.torrent"]) else {
            panic!("not an add");
        };

        assert!(PathBuf::from(&path).is_absolute());
        assert!(path.ends_with("/a.torrent"));
    }

    #[test]
    fn broken_and_extra_arguments_are_refused() {
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["file:///a%2"]).is_err());
        assert!(parse(&[MAGNET, "/b"]).is_err());
    }
}
