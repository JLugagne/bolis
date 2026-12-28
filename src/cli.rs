use std::io::Write;

use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;

use crate::error::{Result, io};

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Text,
    Md,
    Json,
}

#[derive(Debug, Parser)]
#[command(
    name = "bolis",
    version,
    about = "Deterministic freshness enforcement and structural skeleton for repository discovery documents"
)]
pub struct Cli {
    /// Repository root. Defaults to the nearest parent with .git or .bolis.yml, then the current directory.
    #[arg(long, global = true)]
    pub root: Option<String>,

    /// Explicit configuration file path. This path is exempt from repository root confinement.
    #[arg(long, global = true)]
    pub config: Option<String>,

    /// Output format: text, md or json.
    #[arg(long, global = true, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Create .bolis.yml and a starter <docs_dir>/INDEX.md
    Init {
        /// Overwrite existing scaffold files.
        #[arg(long)]
        force: bool,
    },
    /// Validate document frontmatter, watched file hashes and path references
    Check {
        /// Explicit document paths. Without paths, discover all Markdown files under docs_dir.
        #[arg(value_name = "DOCUMENT")]
        documents: Vec<String>,
    },
    /// Show watched changes since the base commit of code_hash
    Diff {
        /// Explicit document paths. Without paths, use every managed document.
        #[arg(value_name = "DOCUMENT")]
        documents: Vec<String>,

        /// Show the filtered unified code diff in surface mode.
        #[arg(long)]
        full_diff: bool,

        /// Maximum number of diff output lines. Defaults to 400.
        #[arg(long, value_name = "N", default_value_t = 400)]
        max_lines: usize,
    },
    /// Print canonical public surfaces for files, directories or globs
    Skeleton {
        /// Files, directories or globs, relative to the repository root.
        #[arg(value_name = "INPUT", required = true)]
        inputs: Vec<String>,

        /// Print only matched relative paths.
        #[arg(long)]
        paths_only: bool,

        /// Ignore .bolis.yml, .gitignore and .bolisignore patterns. Built-in hard exclusions still apply.
        #[arg(long)]
        no_ignore: bool,

        /// Maximum number of output lines.
        #[arg(long, value_name = "N")]
        max_lines: Option<usize>,
    },
    /// Recompute code_hash in managed document frontmatter
    Stamp {
        /// Managed document paths.
        #[arg(value_name = "DOCUMENT", required = true)]
        documents: Vec<String>,

        /// Require --reason when the Markdown body is unchanged since the base commit.
        #[arg(long)]
        require_reason_if_unedited: bool,

        /// Reason for updating code_hash without a document body change.
        #[arg(long, value_name = "TEXT")]
        reason: Option<String>,
    },
    /// Print or install the bolis agent skill
    Skill {
        /// Install the skill into <path>/bolis/SKILL.md.
        #[arg(long)]
        install: bool,

        /// Base skill directory. Defaults to <root>/.claude/skills.
        #[arg(long, value_name = "DIR")]
        path: Option<String>,

        /// Overwrite an existing installed skill file.
        #[arg(long)]
        force: bool,
    },
    /// Update the bolis executable from GitHub Releases
    Upgrade {
        /// Check for a newer release without installing it.
        #[arg(long)]
        check: bool,

        /// Install a specific release tag (for example v0.1.2).
        #[arg(long, value_name = "TAG", value_parser = clap::builder::NonEmptyStringValueParser::new())]
        version: Option<String>,

        /// Reinstall even when the current version matches the target.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Clone, Serialize)]
pub struct Warning {
    pub path: String,
    pub code: String,
    pub message: String,
}

impl Warning {
    pub fn new(
        path: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            code: code.into(),
            message: message.into(),
        }
    }
}

/// Write to stdout while exiting cleanly on BrokenPipe (e.g. when piped to `head`).
pub fn write_stdout(content: &str) -> Result<()> {
    let mut out = std::io::stdout().lock();
    match out.write_all(content.as_bytes()) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(io(format!("cannot write stdout: {err}"))),
    }
}

pub fn writeln_stdout(line: &str) -> Result<()> {
    let mut out = std::io::stdout().lock();
    match writeln!(out, "{line}") {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(io(format!("cannot write stdout: {err}"))),
    }
}
