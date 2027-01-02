//! The command line.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};

use crate::units::parse_size;

/// Shows what filled up your disk since last time.
///
/// Scans PATH, compares it with the previous snapshot, prints what grew and
/// stores a new snapshot. The first run stores the baseline.
#[derive(Debug, Parser)]
#[command(
    version,
    args_conflicts_with_subcommands = true,
    after_help = "Exit codes:\n  0  done\n  1  failed, or the snapshot could not be stored\n  2  wrong usage\n  3  grew by more than --fail-over\n\nWith '-- COMMAND' the exit code is the one of the command."
)]
pub struct Cli {
    #[command(subcommand)]
    pub action: Option<Action>,

    #[command(flatten)]
    pub check: Check,
}

#[derive(Debug, Args)]
pub struct Check {
    /// Folder or drive to scan
    #[arg(default_value = ".")]
    pub path: PathBuf,

    /// Compare with an older snapshot: 12h, 7d, 2026-12-01, first or an id
    #[arg(long, value_name = "WHEN", default_value = "last")]
    pub since: String,

    /// Compare only, do not store a new snapshot
    #[arg(long)]
    pub no_save: bool,

    /// Exit with code 3 if the folder grew by more than SIZE
    #[arg(long, value_name = "SIZE", value_parser = parse_size)]
    pub fail_over: Option<u64>,

    #[command(flatten)]
    pub view: View,

    #[command(flatten)]
    pub scan: Scan,

    #[command(flatten)]
    pub store: StoreArgs,

    /// Run a command and show what it changed below PATH
    #[arg(last = true, value_name = "COMMAND", conflicts_with_all = ["since", "no_save", "fail_over"])]
    pub command: Vec<OsString>,
}

#[derive(Debug, Subcommand)]
pub enum Action {
    /// Store a snapshot without comparing, for scheduled runs
    Snap {
        /// Folder or drive to scan
        #[arg(default_value = ".")]
        path: PathBuf,
        #[command(flatten)]
        scan: Scan,
        #[command(flatten)]
        store: StoreArgs,
    },
    /// Compare two stored snapshots without scanning
    Diff {
        /// Folder the snapshots belong to
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Older snapshot: a time, first or an id
        #[arg(long, value_name = "WHEN", default_value = "first")]
        from: String,
        /// Newer snapshot: a time, last or an id
        #[arg(long, value_name = "WHEN", default_value = "last")]
        to: String,
        #[command(flatten)]
        view: View,
        #[command(flatten)]
        store: StoreArgs,
    },
    /// Browse the growth over time in the terminal
    View {
        /// Folder the snapshots belong to
        #[arg(default_value = ".")]
        path: PathBuf,
        #[command(flatten)]
        store: StoreArgs,
    },
    /// List stored snapshots
    List {
        /// Only those of this folder
        path: Option<PathBuf>,
        /// Print JSON
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        store: StoreArgs,
    },
    /// Remove old snapshots of a folder. Never touches scanned files
    #[command(group = clap::ArgGroup::new("rule").required(true).multiple(true))]
    Prune {
        /// Folder the snapshots belong to
        #[arg(default_value = ".")]
        path: PathBuf,
        /// Keep only the N newest
        #[arg(long, value_name = "N", group = "rule")]
        keep: Option<usize>,
        /// Remove those older than AGE, such as 90d. The newest always stays
        #[arg(long, value_name = "AGE", group = "rule")]
        older_than: Option<String>,
        /// Show what would be removed
        #[arg(long)]
        dry_run: bool,
        #[command(flatten)]
        store: StoreArgs,
    },
}

#[derive(Clone, Copy, Debug, Default, Args)]
pub struct View {
    /// Show at most N rows
    #[arg(short = 'n', long, value_name = "N", default_value_t = 10)]
    pub top: usize,

    /// Fold changes smaller than SIZE into their parent folder
    #[arg(long, value_name = "SIZE", default_value = "1MiB", value_parser = parse_size)]
    pub min: u64,

    /// Print JSON
    #[arg(long)]
    pub json: bool,

    /// Explain likely causes and how their owner cleans them up
    #[arg(long)]
    pub hints: bool,

    /// List every folder that could not be read
    #[arg(long)]
    pub skipped: bool,

    /// When to use colour
    #[arg(long, value_name = "WHEN", default_value = "auto", hide_possible_values = true)]
    pub color: Color,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Color {
    #[default]
    Auto,
    Always,
    Never,
}

#[derive(Clone, Copy, Debug, Args)]
pub struct Scan {
    /// Number of scanner threads
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u16).range(1..=512))]
    pub threads: Option<u16>,

    /// Also enter other file systems mounted below PATH
    #[arg(long)]
    pub cross_file_systems: bool,

    /// Do not show progress
    #[arg(short, long)]
    pub quiet: bool,

    /// Report progress to a program: one JSON object per line on standard
    /// error, also with --quiet
    #[arg(long, value_name = "FORMAT")]
    pub progress: Option<ProgressFormat>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum ProgressFormat {
    Json,
}

#[derive(Clone, Debug, Args)]
pub struct StoreArgs {
    /// Folder for whatgrew's snapshots [default: the user's data folder]
    #[arg(long, value_name = "DIR", env = "WHATGREW_DATA", hide_env_values = true)]
    pub data: Option<PathBuf>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn command_after_dashes() {
        let cli =
            Cli::try_parse_from(["whatgrew", "src", "--", "npm", "install", "--json"]).unwrap();
        assert_eq!(cli.check.command, ["npm", "install", "--json"]);
        assert!(!cli.check.view.json);
        assert!(Cli::try_parse_from(["whatgrew", "--no-save", "--", "ls"]).is_err());
    }

    #[test]
    fn prune_needs_a_rule() {
        assert!(Cli::try_parse_from(["whatgrew", "prune"]).is_err());
        assert!(Cli::try_parse_from(["whatgrew", "prune", "--keep", "3"]).is_ok());
    }
}
