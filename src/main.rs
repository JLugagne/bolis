#![forbid(unsafe_code)]

mod check;
mod cli;
mod config;
mod diff;
mod error;
mod frontmatter;
mod fsutil;
mod git;
mod hash;
mod init;
mod refs;
mod skeleton;
mod skill;
mod stamp;
mod surface;
mod upgrade;

use std::path::Path;
use std::process;

use clap::Parser;

use crate::cli::{Cli, Command};
use crate::config::Config;
use crate::error::{Result, io};
use crate::fsutil::{canonical_root, discover_root};

fn main() {
    let cli = Cli::parse();
    match run(cli) {
        Ok(code) => process::exit(code),
        Err(err) => {
            eprintln!("error: {err}");
            process::exit(err.exit_code());
        }
    }
}

fn run(cli: Cli) -> Result<i32> {
    let root = match cli.root.as_deref() {
        Some(value) => canonical_root(Path::new(value))?,
        None => discover_root()?,
    };
    if !root.is_dir() {
        return Err(io(format!(
            "repository root is not a directory: {}",
            root.display()
        )));
    }
    let config = Config::load(&root, cli.config.as_deref())?;
    let format = cli.format;

    match cli.command {
        Command::Init { force } => init::run(format, &config, force),
        Command::Check { documents } => check::run(format, &config, &documents),
        Command::Diff {
            documents,
            full_diff,
            max_lines,
        } => diff::run(format, &config, &documents, full_diff, max_lines),
        Command::Skeleton {
            inputs,
            paths_only,
            no_ignore,
            max_lines,
        } => skeleton::run(format, &config, &inputs, paths_only, no_ignore, max_lines),
        Command::Stamp {
            documents,
            require_reason_if_unedited,
            reason,
        } => stamp::run(
            format,
            &config,
            &documents,
            require_reason_if_unedited,
            reason.as_deref(),
        ),
        Command::Skill {
            install,
            path,
            force,
        } => skill::run(format, &config, install, path.as_deref(), force),
        Command::Upgrade {
            check,
            version,
            force,
        } => upgrade::run(format, check, version.as_deref(), force),
    }
}
