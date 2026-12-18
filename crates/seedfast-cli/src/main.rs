mod args;
mod render;

use std::io::{BufRead as _, Write as _};
use std::process::ExitCode;

use clap::Parser as _;
use seedfast_core::actions;
use seedfast_core::add::{AddOptions, Source, add};
use seedfast_core::api::{ApiError, Session};
use seedfast_core::config::{Config, ConfigError, remember, resolve};
use seedfast_core::endpoint::Endpoint;
use seedfast_core::model::{Filter, Model, StateFilter, Torrent, sync};
use seedfast_core::paths::Paths;
use seedfast_core::secret::secrets_from_env;

use crate::args::{Cli, Command};

/// What went wrong and the exit code that says so: 2 usage, 3 engine
/// unreachable or sign-in refused, 4 the engine refused the request.
struct Failure {
    code: u8,
    message: String,
}

impl Failure {
    fn usage(message: impl Into<String>) -> Self {
        Self {
            code: 2,
            message: message.into(),
        }
    }

    fn refused(message: impl Into<String>) -> Self {
        Self {
            code: 4,
            message: message.into(),
        }
    }
}

impl From<ApiError> for Failure {
    fn from(err: ApiError) -> Self {
        let code = match err {
            ApiError::Unreachable(_)
            | ApiError::Auth
            | ApiError::Banned
            | ApiError::TooOld { .. } => 3,
            ApiError::Http { .. } => 4,
            ApiError::Decode(_) => 1,
        };
        Self {
            code,
            message: err.to_string(),
        }
    }
}

impl From<ConfigError> for Failure {
    fn from(err: ConfigError) -> Self {
        match err {
            ConfigError::NoProfile => Self::usage(
                "No qBittorrent connection is set up. Run `seedfast login` or set SEEDFAST_URL.",
            ),
            other => Self {
                code: 1,
                message: other.to_string(),
            },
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
    let paths = Paths::from_env().map_err(|err| Failure::usage(err.to_string()))?;
    let mut config = Config::load(&paths)?;
    let secrets = secrets_from_env();
    if let Command::Login {
        url,
        user,
        profile,
        password_stdin,
    } = command
    {
        let password = if password_stdin {
            let mut line = String::new();
            std::io::stdin()
                .lock()
                .read_line(&mut line)
                .map_err(|err| Failure::usage(err.to_string()))?;
            Some(line.trim_end_matches(['\r', '\n']).to_owned())
        } else {
            std::env::var("SEEDFAST_PASSWORD").ok()
        };
        let endpoint = Endpoint {
            url,
            username: user,
        };
        let session = Session::connect(&endpoint, password.as_deref())?;
        let version = session.version().to_owned();
        let base = endpoint.base().to_owned();
        remember(
            &paths,
            &mut config,
            secrets.as_ref(),
            &profile,
            endpoint,
            password.as_deref(),
        )?;
        return out(&format!("Signed in to qBittorrent {version} at {base}."));
    }

    let env = |key: &str| std::env::var(key).ok();
    let (endpoint, password) = resolve(&config, secrets.as_ref(), &env)?;
    let session = Session::connect(&endpoint, password.as_deref())?;
    match command {
        Command::List { filter, json } => {
            let filter = filter.as_deref().map(parse_filter).transpose()?;
            let torrents: Vec<Torrent> = model(&session)?
                .torrents()
                .filter(|t| filter.as_ref().is_none_or(|f| f.matches(t)))
                .collect();
            if json {
                out(&render::json(&torrents).to_string())
            } else {
                torrents.iter().try_for_each(|t| out(&render::line(t)))
            }
        }
        Command::Add {
            source,
            category,
            path,
        } => {
            let source = match Command::add_file(&source) {
                Some(file) => Source::File {
                    name: file.file_name().map_or_else(
                        || "file.torrent".into(),
                        |n| n.to_string_lossy().into_owned(),
                    ),
                    bytes: std::fs::read(&file).map_err(|err| {
                        Failure::usage(format!("Can't read {}: {err}", file.display()))
                    })?,
                },
                None => Source::Magnet(source),
            };
            let opts = AddOptions {
                category,
                save_path: path,
                hold_for_files: false,
            };
            out(&add(&session, &source, &opts)?)
        }
        Command::Start { hashes } => Ok(actions::start(&session, &targets(&session, &hashes)?)?),
        Command::Stop { hashes } => Ok(actions::stop(&session, &targets(&session, &hashes)?)?),
        Command::Delete { with_files, hashes } => {
            if hashes.iter().any(|hash| hash == "all") {
                return Err(Failure::usage(
                    "delete needs the hashes of the torrents to remove, not all",
                ));
            }
            Ok(actions::delete(
                &session,
                &targets(&session, &hashes)?,
                with_files,
            )?)
        }
        Command::Category { name, hashes } => Ok(actions::set_category(
            &session,
            &targets(&session, &hashes)?,
            &name,
        )?),
        Command::Login { .. } => Ok(()),
    }
}

fn out(text: &str) -> Result<(), Failure> {
    writeln!(std::io::stdout().lock(), "{text}").map_err(|err| Failure {
        code: 1,
        message: err.to_string(),
    })
}

fn model(session: &Session) -> Result<Model, Failure> {
    let mut model = Model::default();
    sync(session, &mut model)?;
    Ok(model)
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
                Failure::usage(format!(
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
/// which must name exactly one torrent the engine has.
fn targets(session: &Session, args: &[String]) -> Result<Vec<String>, Failure> {
    if args.iter().any(|arg| arg == "all") {
        return Ok(Vec::new());
    }
    let model = model(session)?;
    args.iter()
        .map(|arg| {
            let prefix = arg.to_ascii_lowercase();
            let mut matches = model.torrents().filter(|t| t.hash.starts_with(&prefix));
            match (matches.next(), matches.next()) {
                (Some(torrent), None) => Ok(torrent.hash),
                (None, _) => Err(Failure::refused(format!("No torrent matches {arg}."))),
                (Some(_), Some(_)) => Err(Failure::refused(format!(
                    "{arg} matches several torrents. Give more of the hash."
                ))),
            }
        })
        .collect()
}
