use clap::{Args, Parser, Subcommand};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

mod button;
mod color;
mod extra_forms;
mod form;
mod highlight;
mod mandatory;
mod util;

#[derive(Parser)]
#[command(
    version,
    about = "Reviewable remediations for 4D conversion diagnostics"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Plan or apply obsolete ENABLE/DISABLE BUTTON replacements.
    EnableButton(Common),
    /// Plan or apply grouped legacy scrollable-area conversions.
    ScrollableArea {
        #[command(flatten)]
        common: Common,
        /// Original conversion log in JSON format (planning only).
        #[arg(long, conflicts_with = "apply_reviewed")]
        log: Option<PathBuf>,
    },
    /// Set not_null=true and never_null=false on fields marked mandatory.
    Mandatory {
        /// Isolated copied project's Sources directory.
        #[arg(long)]
        root: PathBuf,
        /// Apply the deterministic catalog changes.
        #[arg(long, requires = "confirm_isolated_copy")]
        apply: bool,
        /// Assert that the target is an isolated copy closed in 4D.
        #[arg(long)]
        confirm_isolated_copy: bool,
    },
    /// Add radio groups using the legacy same-prefix heuristic.
    RadioGroup(Automatic),
    /// Make black-and-white form objects dark-mode aware.
    DarkMode(Automatic),
    /// Replace log-identified highlight buttons with SVG-backed buttons.
    HighlightButton {
        #[command(flatten)]
        common: Automatic,
        /// Original conversion log in JSON format.
        #[arg(long)]
        log: PathBuf,
    },
    /// Replace obsolete object color calls using a local 4D SVG indexed palette.
    ObjectSetColor {
        #[command(flatten)]
        common: Common,
        /// Local 4D SVG colors.json containing the 256-entry indexed palette.
        #[arg(long)]
        palette: PathBuf,
    },
}

#[derive(Args)]
struct Automatic {
    /// Isolated copied project's Sources directory.
    #[arg(long)]
    root: PathBuf,
    /// Apply deterministic changes.
    #[arg(long, requires = "confirm_isolated_copy")]
    apply: bool,
    /// Assert that the target is an isolated copy closed in 4D.
    #[arg(long)]
    confirm_isolated_copy: bool,
}

#[derive(Args)]
struct Common {
    /// Isolated copied project's Sources directory.
    #[arg(long)]
    root: PathBuf,
    /// JSON plan whose individual candidates were reviewed.
    #[arg(long, requires = "confirm_isolated_copy")]
    apply_reviewed: Option<PathBuf>,
    /// Assert that the target is an isolated copy closed in 4D.
    #[arg(long)]
    confirm_isolated_copy: bool,
}

fn root(path: &Path) -> Result<PathBuf, String> {
    if path.is_symlink() {
        return Err("--root must not be a symbolic link".into());
    }
    let path = path
        .canonicalize()
        .map_err(|e| format!("cannot resolve root: {e}"))?;
    if !path.is_dir() {
        return Err("--root must be an existing directory".into());
    }
    Ok(path)
}

fn read_plan(path: &Path) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|e| format!("cannot read plan: {e}"))?;
    serde_json::from_slice(&bytes).map_err(|e| format!("invalid plan: {e}"))
}

fn run() -> Result<Value, String> {
    match Cli::parse().command {
        Command::EnableButton(args) => {
            let root = root(&args.root)?;
            match args.apply_reviewed {
                Some(path) => button::apply(&root, &read_plan(&path)?),
                None => button::plan(&root),
            }
        }
        Command::ScrollableArea { common, log } => {
            let root = root(&common.root)?;
            match common.apply_reviewed {
                Some(path) => form::apply(&root, &read_plan(&path)?),
                None => form::plan(&root, log.as_deref()),
            }
        }
        Command::Mandatory {
            root: path, apply, ..
        } => mandatory::run(&root(&path)?, apply),
        Command::RadioGroup(args) => extra_forms::run(&root(&args.root)?, args.apply, false),
        Command::DarkMode(args) => extra_forms::run(&root(&args.root)?, args.apply, true),
        Command::HighlightButton { common, log } => {
            highlight::run(&root(&common.root)?, &log, common.apply)
        }
        Command::ObjectSetColor { common, palette } => {
            let root = root(&common.root)?;
            match common.apply_reviewed {
                Some(path) => color::apply(&root, &palette, &read_plan(&path)?),
                None => color::plan(&root, &palette),
            }
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(value) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&value).expect("JSON serialization")
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}
