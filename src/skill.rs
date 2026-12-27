use std::fs;
use std::path::PathBuf;

use serde::Serialize;

use crate::cli::{OutputFormat, write_stdout, writeln_stdout};
use crate::config::Config;
use crate::error::{Result, io};

const SKILL_TEXT: &str = include_str!("skill.md");

#[derive(Debug, Serialize)]
struct InstallOut {
    path: String,
    paths: Vec<String>,
    written: bool,
    skipped: bool,
}

#[derive(Debug, Serialize)]
struct SkillTextOut {
    name: &'static str,
    content: &'static str,
}

pub fn run(
    format: OutputFormat,
    config: &Config,
    install: bool,
    path: Option<&str>,
    force: bool,
) -> Result<i32> {
    if !install {
        match format {
            OutputFormat::Json => {
                let value = SkillTextOut {
                    name: "bolis",
                    content: SKILL_TEXT,
                };
                let encoded = serde_json::to_string(&value).map_err(|e| io(e.to_string()))?;
                writeln_stdout(&encoded)?;
            }
            OutputFormat::Text | OutputFormat::Md => {
                write_stdout(SKILL_TEXT)?;
            }
        }
        return Ok(0);
    }

    let bases: Vec<PathBuf> = if let Some(path) = path {
        let candidate = PathBuf::from(path);
        if candidate.is_absolute() {
            vec![candidate]
        } else {
            vec![std::env::current_dir()?.join(candidate)]
        }
    } else {
        vec![
            config.root.join(".claude").join("skills"),
            config.root.join(".agents").join("skills"),
        ]
    };

    let mut paths = Vec::with_capacity(bases.len());
    let mut any_written = false;
    let mut any_skipped = false;
    for base in bases {
        let skill_dir = base.join("bolis");
        let target = skill_dir.join("SKILL.md");
        paths.push(target.to_string_lossy().to_string());
        if target.exists() && !force {
            any_skipped = true;
            continue;
        }
        fs::create_dir_all(&skill_dir)
            .map_err(|e| io(format!("cannot create {}: {e}", skill_dir.display())))?;
        fs::write(&target, SKILL_TEXT)
            .map_err(|e| io(format!("cannot write {}: {e}", target.display())))?;
        any_written = true;
    }

    let value = InstallOut {
        path: paths.first().cloned().unwrap_or_default(),
        paths,
        written: any_written,
        skipped: any_skipped,
    };
    // Match the compact installation summary used by the tropis skill command.
    let encoded = serde_json::to_string(&value).map_err(|e| io(e.to_string()))?;
    writeln_stdout(&encoded)?;
    Ok(0)
}
