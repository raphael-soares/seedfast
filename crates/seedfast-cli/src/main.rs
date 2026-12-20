mod args;
mod render;

use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser as _;
use seedfast_core::control::{
    ControlError, ErrorKind, Hidden, Request, Response, Target, call, call_within,
};
use seedfast_core::model::{Filter, StateFilter};
use seedfast_core::paths::Paths;
use serde_json::Value;

use crate::args::{Cli, Command, ConfigAction};

/// A locked keyring waits up to 30 seconds for the user to unlock it.
const KEYRING_WAIT: Duration = Duration::from_secs(40);

/// What went wrong and the exit code that says so: 2 bad request, 3 the app
/// is not running, 1 anything else.
struct Failure {
    code: u8,
    message: String,
}

impl Failure {
    fn bad_request(message: impl Into<String>) -> Self {
        Self {
            code: 2,
            message: message.into(),
        }
    }

    fn other(message: impl Into<String>) -> Self {
        Self {
            code: 1,
            message: message.into(),
        }
    }
}

impl From<ControlError> for Failure {
    fn from(err: ControlError) -> Self {
        let code = if matches!(err, ControlError::NotRunning) {
            3
        } else {
            1
        };
        Self {
            code,
            message: err.to_string(),
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            let _ = writeln!(std::io::stderr().lock(), "seedfast: {}", failure.message);
            ExitCode::from(failure.code)
        }
    }
}

fn run(command: Command) -> Result<(), Failure> {
    let socket = Paths::from_env()
        .map_err(|err| Failure::other(err.to_string()))?
        .control_socket();
    match command {
        Command::List { filter, json } => {
            let filter = filter.as_deref().map(parse_filter).transpose()?;
            let torrents = list(&socket, filter.unwrap_or_default())?;
            if json {
                out(&Value::Array(torrents).to_string())
            } else {
                torrents.iter().try_for_each(|t| out(&render::line(t)))
            }
        }
        Command::Add {
            source,
            category,
            path,
        } => {
            let save_path = path
                .map(|path| {
                    std::path::absolute(&path)
                        .map_err(|err| Failure::bad_request(format!("Bad path {path}: {err}")))
                })
                .transpose()?;
            let answer = ask(
                &socket,
                &Request::Add {
                    target: target(&source)?,
                    category,
                    save_path,
                },
            )?;
            out(answer["hash"].as_str().unwrap_or_default())
        }
        Command::Start { hashes } => {
            let hashes = targets(&socket, &hashes)?;
            ask(&socket, &Request::Start { hashes }).map(drop)
        }
        Command::Stop { hashes } => {
            let hashes = targets(&socket, &hashes)?;
            ask(&socket, &Request::Stop { hashes }).map(drop)
        }
        Command::Delete { with_files, hashes } => {
            if hashes.iter().any(|hash| hash == "all") {
                return Err(Failure::bad_request(
                    "delete needs the hashes of the torrents to remove, not all",
                ));
            }
            let hashes = targets(&socket, &hashes)?;
            let answer = ask(&socket, &Request::Delete { hashes, with_files })?;
            if let Some(warning) = answer["warning"].as_str() {
                let _ = writeln!(std::io::stderr().lock(), "seedfast: {warning}");
            }
            Ok(())
        }
        Command::Category { name, hashes } => {
            let hashes = targets(&socket, &hashes)?;
            ask(
                &socket,
                &Request::SetCategory {
                    hashes,
                    category: name,
                },
            )
            .map(drop)
        }
        Command::ApiPassword => api_password(&socket),
        Command::Config {
            action: ConfigAction::Apply { file },
        } => {
            let toml = std::fs::read_to_string(&file).map_err(|err| {
                Failure::bad_request(format!("Can't read {}: {err}", file.display()))
            })?;
            ask(&socket, &Request::ApplyConfig { toml }).map(drop)
        }
    }
}

fn api_password(socket: &Path) -> Result<(), Failure> {
    let mut password = String::new();
    std::io::stdin()
        .read_to_string(&mut password)
        .map_err(|err| Failure::bad_request(format!("Can't read the password: {err}")))?;
    if password.ends_with('\n') {
        password.pop();
        if password.ends_with('\r') {
            password.pop();
        }
    }
    if password.is_empty() {
        return Err(Failure::bad_request("The password is empty."));
    }
    let request = Request::ApiPassword {
        password: Hidden(password),
    };
    match call_within(socket, &request, KEYRING_WAIT) {
        Err(ControlError::TimedOut) => Err(Failure::other(
            "The keyring did not answer. Unlock it and run this again.",
        )),
        answer => answered(answer?).map(drop),
    }
}

fn out(text: &str) -> Result<(), Failure> {
    writeln!(std::io::stdout().lock(), "{text}").map_err(|err| Failure::other(err.to_string()))
}

fn ask(socket: &Path, request: &Request) -> Result<Value, Failure> {
    answered(call(socket, request)?)
}

fn answered(response: Response) -> Result<Value, Failure> {
    match response {
        Response::Ok(value) => Ok(value),
        Response::Err { kind, message } => Err(Failure {
            code: if kind == ErrorKind::BadRequest { 2 } else { 1 },
            message,
        }),
    }
}

fn list(socket: &Path, filter: Filter) -> Result<Vec<Value>, Failure> {
    match ask(socket, &Request::List { filter })? {
        Value::Array(torrents) => Ok(torrents),
        _ => Err(Failure::other(
            "seedfast answered a list with something else",
        )),
    }
}

fn target(source: &str) -> Result<Target, Failure> {
    if source.starts_with("magnet:") {
        return Ok(Target::Magnet(source.to_owned()));
    }
    if source.contains("://") {
        return Err(Failure::bad_request(
            "Only magnet links and .torrent files can be added.",
        ));
    }
    let file = PathBuf::from(source);
    std::fs::read(&file)
        .map(|bytes| Target::from_file_bytes(&bytes))
        .map_err(|err| Failure::bad_request(format!("Can't read {}: {err}", file.display())))
}

fn parse_filter(text: &str) -> Result<Filter, Failure> {
    if let Some(name) = text.strip_prefix("state:") {
        return StateFilter::ALL
            .into_iter()
            .find(|state| state.label().eq_ignore_ascii_case(name))
            .map(Filter::State)
            .ok_or_else(|| {
                let names: Vec<String> = StateFilter::ALL
                    .iter()
                    .map(|state| state.label().to_lowercase())
                    .collect();
                Failure::bad_request(format!(
                    "Unknown state {name}. Use one of: {}",
                    names.join(", ")
                ))
            });
    }
    Ok(if let Some(tag) = text.strip_prefix("tag:") {
        Filter::Tag(tag.to_owned())
    } else if let Some(host) = text.strip_prefix("tracker:") {
        Filter::Tracker(host.to_owned())
    } else {
        Filter::Category(text.to_owned())
    })
}

/// `all` is every torrent; anything else is a hash or its first characters,
/// which must name exactly one torrent the app has.
fn targets(socket: &Path, args: &[String]) -> Result<Vec<String>, Failure> {
    let hashes: Vec<String> = list(socket, Filter::All)?
        .iter()
        .filter_map(|t| t["hash"].as_str().map(ToOwned::to_owned))
        .collect();
    if args.iter().any(|arg| arg == "all") {
        return Ok(hashes);
    }
    args.iter()
        .map(|arg| {
            let prefix = arg.to_ascii_lowercase();
            let mut matches = hashes.iter().filter(|hash| hash.starts_with(&prefix));
            match (matches.next(), matches.next()) {
                (Some(hash), None) => Ok(hash.clone()),
                (None, _) => Err(Failure::other(format!("No torrent matches {arg}."))),
                (Some(_), Some(_)) => Err(Failure::bad_request(format!(
                    "{arg} matches several torrents. Give more of the hash."
                ))),
            }
        })
        .collect()
}
