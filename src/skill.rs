use std::fs;
use std::path::PathBuf;

use serde::Serialize;

use crate::cli::OutputFormat;
use crate::config::Config;
use crate::error::{Result, io};

const SKILL_TEXT: &str = include_str!("skill.md");

#[derive(Debug, Serialize)]
struct InstallOut {
    path: String,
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
                println!(
                    "{}",
                    serde_json::to_string(&value).map_err(|e| io(e.to_string()))?
                );
            }
            OutputFormat::Text | OutputFormat::Md => {
                print!("{SKILL_TEXT}");
            }
        }
        return Ok(0);
    }

    let base = if let Some(path) = path {
        let candidate = PathBuf::from(path);
        if candidate.is_absolute() {
            candidate
        } else {
            std::env::current_dir()?.join(candidate)
        }
    } else {
        config.root.join(".claude").join("skills")
    };
    let skill_dir = base.join("bolis");
    let target = skill_dir.join("SKILL.md");
    let exists = target.exists();
    let written = if exists && !force {
        false
    } else {
        fs::create_dir_all(&skill_dir)
            .map_err(|e| io(format!("cannot create {}: {e}", skill_dir.display())))?;
        fs::write(&target, SKILL_TEXT)
            .map_err(|e| io(format!("cannot write {}: {e}", target.display())))?;
        true
    };

    let value = InstallOut {
        path: target.to_string_lossy().to_string(),
        written,
        skipped: !written,
    };
    // Match the compact installation summary used by the tropis skill command.
    println!(
        "{}",
        serde_json::to_string(&value).map_err(|e| io(e.to_string()))?
    );
    Ok(0)
}
