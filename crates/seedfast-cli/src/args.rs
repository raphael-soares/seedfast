use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// A qBittorrent client for the shell. The connection comes from the app's
/// profile, or from `SEEDFAST_URL`, `SEEDFAST_USER` and `SEEDFAST_PASSWORD`.
#[derive(Debug, Parser)]
#[command(name = "seedfast", version)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Show the torrents: hash, progress, state and name.
    List {
        /// A category (with its subcategories), state:NAME, tag:NAME or tracker:HOST.
        #[arg(long)]
        filter: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Add a magnet link, an http link to a .torrent, or a .torrent file.
    Add {
        source: String,
        #[arg(long)]
        category: Option<String>,
        /// Save here instead of the category's folder.
        #[arg(long)]
        path: Option<String>,
    },
    /// Start torrents (a hash, its first characters, or all).
    Start {
        #[arg(required = true)]
        hashes: Vec<String>,
    },
    /// Stop torrents (a hash, its first characters, or all).
    Stop {
        #[arg(required = true)]
        hashes: Vec<String>,
    },
    /// Remove torrents from the list, and their data with --with-files.
    Delete {
        #[arg(long)]
        with_files: bool,
        #[arg(required = true)]
        hashes: Vec<String>,
    },
    /// Move torrents to a category; an empty name removes it.
    Category {
        name: String,
        #[arg(required = true)]
        hashes: Vec<String>,
    },
    /// Save the connection the app and the shell use, checking it first.
    Login {
        #[arg(long, default_value = "http://127.0.0.1:8080")]
        url: String,
        #[arg(long, default_value = "admin")]
        user: String,
        #[arg(long, default_value = "default")]
        profile: String,
        /// Read the password from the first line of stdin (else
        /// `SEEDFAST_PASSWORD`; else none, for an engine that skips sign-in).
        #[arg(long)]
        password_stdin: bool,
    },
}

impl Command {
    /// The file `add` reads, when the source is not a link.
    pub fn add_file(source: &str) -> Option<PathBuf> {
        let link = ["magnet:", "http://", "https://"]
            .iter()
            .any(|prefix| source.starts_with(prefix));
        (!link).then(|| PathBuf::from(source))
    }
}
