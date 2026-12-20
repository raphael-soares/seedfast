use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// A `BitTorrent` client for the shell. It steers the running seedfast app.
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
    /// Add a magnet link or a .torrent file; prints the hash.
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
    /// Set the password Radarr and Sonarr log in with, read from standard input.
    ApiPassword,
    /// Change settings without opening the window.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
}

#[derive(Debug, Subcommand)]
pub enum ConfigAction {
    /// Lay the settings in a TOML file over the ones in use; the rest stay.
    Apply { file: PathBuf },
}
