use std::fs;
use std::path::{Component, Path, PathBuf};

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use serde::{Deserialize, Serialize};

use crate::error::{Result, config, escape, validation};
use crate::fsutil::resolve_existing_inside;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HashMode {
    Surface,
    Raw,
    Paths,
}

impl HashMode {
    pub fn as_str(self) -> &'static str {
        match self {
            HashMode::Surface => "surface",
            HashMode::Raw => "raw",
            HashMode::Paths => "paths",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "surface" => Some(HashMode::Surface),
            "raw" => Some(HashMode::Raw),
            "paths" => Some(HashMode::Paths),
            _ => None,
        }
    }
}

pub const DEFAULT_IGNORE: &[&str] = &[
    "**/.git/**",
    "**/node_modules/**",
    "**/vendor/**",
    "**/dist/**",
    "**/build/**",
    "**/*_test.go",
    "**/*.test.*",
    "**/*.spec.*",
];

#[derive(Debug, Clone)]
pub struct Config {
    pub root: PathBuf,
    pub docs_dir: String,
    pub default_hash_mode: HashMode,
    pub max_file_bytes: u64,
    pub max_depth: usize,
    pub max_watched_files: usize,
    pub check_references: bool,
    pub ignore_patterns: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    version: Option<u32>,
    docs_dir: Option<String>,
    default_hash_mode: Option<HashMode>,
    max_file_bytes: Option<u64>,
    max_depth: Option<usize>,
    max_watched_files: Option<usize>,
    check_references: Option<bool>,
    ignore: Option<Vec<String>>,
}

impl Config {
    pub fn load(root: &Path, explicit_config: Option<&str>) -> Result<Self> {
        let raw_bytes = if let Some(path) = explicit_config {
            let cfg_path = Path::new(path);
            let bytes = fs::read(cfg_path).map_err(|e| {
                config(format!(
                    "cannot read configuration {}: {e}",
                    cfg_path.display()
                ))
            })?;
            Some(bytes)
        } else {
            let default_path = root.join(".bolis.yml");
            match fs::symlink_metadata(&default_path) {
                Ok(_) => {
                    let canon = resolve_existing_inside(root, Path::new(".bolis.yml"))?;
                    let bytes = fs::read(&canon).map_err(|e| {
                        config(format!(
                            "cannot read configuration {}: {e}",
                            default_path.display()
                        ))
                    })?;
                    Some(bytes)
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
                Err(err) => {
                    return Err(config(format!(
                        "cannot inspect configuration {}: {err}",
                        default_path.display()
                    )));
                }
            }
        };

        let raw = match raw_bytes {
            Some(bytes) => {
                let text = String::from_utf8(bytes)
                    .map_err(|_| config("configuration file is not valid UTF-8"))?;
                serde_yaml_ng::from_str::<RawConfig>(&text)
                    .map_err(|e| config(format!("invalid configuration: {e}")))?
            }
            None => RawConfig {
                version: None,
                docs_dir: None,
                default_hash_mode: None,
                max_file_bytes: None,
                max_depth: None,
                max_watched_files: None,
                check_references: None,
                ignore: None,
            },
        };

        let version = raw.version.unwrap_or(1);
        if version != 1 {
            return Err(config(format!(
                "unsupported configuration version: {version}"
            )));
        }

        let docs_dir = raw.docs_dir.unwrap_or_else(|| "docs/project".to_string());
        validate_docs_dir(&docs_dir)?;

        let max_file_bytes = raw.max_file_bytes.unwrap_or(1_048_576);
        if max_file_bytes == 0 {
            return Err(config("max_file_bytes must be a positive integer"));
        }
        let max_depth = raw.max_depth.unwrap_or(64);
        if max_depth == 0 {
            return Err(config("max_depth must be a positive integer"));
        }
        let max_watched_files = raw.max_watched_files.unwrap_or(50_000);
        if max_watched_files == 0 {
            return Err(config("max_watched_files must be a positive integer"));
        }

        let mut ignore_patterns: Vec<String> = match raw.ignore {
            Some(patterns) => patterns,
            None => DEFAULT_IGNORE
                .iter()
                .map(|value| (*value).to_string())
                .collect(),
        };

        append_ignore_file(root, ".gitignore", &mut ignore_patterns)?;
        append_ignore_file(root, ".bolisignore", &mut ignore_patterns)?;

        // Validate global ignore syntax early.
        let _ = build_gitignore(root, &ignore_patterns)
            .map_err(|e| config(format!("invalid ignore pattern: {e}")))?;

        Ok(Self {
            root: root.to_path_buf(),
            docs_dir,
            default_hash_mode: raw.default_hash_mode.unwrap_or(HashMode::Surface),
            max_file_bytes,
            max_depth,
            max_watched_files,
            check_references: raw.check_references.unwrap_or(true),
            ignore_patterns,
        })
    }

    pub fn docs_dir_abs(&self) -> Result<PathBuf> {
        let candidate = resolve_config_relative(&self.root, &self.docs_dir)?;
        let canon = resolve_existing_inside(&self.root, &candidate)?;
        if !canon.is_dir() {
            return Err(config(format!(
                "docs_dir is not a directory: {}",
                self.docs_dir
            )));
        }
        Ok(canon)
    }

    pub fn gitignore_for(&self, doc_patterns: &[String]) -> Result<Gitignore> {
        let mut patterns = self.ignore_patterns.clone();
        patterns.extend(doc_patterns.iter().cloned());
        build_gitignore(&self.root, &patterns)
            .map_err(|e| validation(format!("invalid document ignore pattern: {e}")))
    }
}

fn validate_docs_dir(value: &str) -> Result<()> {
    if value.is_empty() {
        return Err(config("docs_dir must not be empty"));
    }
    let path = Path::new(value);
    if path.is_absolute() {
        return Err(config("docs_dir must be relative to the repository root"));
    }
    for comp in path.components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(config("docs_dir must not escape the repository root"));
            }
            _ => {}
        }
    }
    Ok(())
}

pub fn resolve_config_relative(root: &Path, rel: &str) -> Result<PathBuf> {
    let path = Path::new(rel);
    if path.is_absolute() {
        return Err(escape(format!("path must be relative: {rel}")));
    }
    let mut out = root.to_path_buf();
    for comp in path.components() {
        match comp {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(escape(format!("path escapes repository root: {rel}")));
            }
        }
    }
    Ok(out)
}

fn append_ignore_file(root: &Path, name: &str, patterns: &mut Vec<String>) -> Result<()> {
    let ignore_file = root.join(name);
    match fs::symlink_metadata(&ignore_file) {
        Ok(_) => {
            let canon = resolve_existing_inside(root, Path::new(name))?;
            let text = fs::read_to_string(&canon)
                .map_err(|e| config(format!("cannot read {}: {e}", ignore_file.display())))?;
            for line in text.lines() {
                if line.trim().is_empty() || line.trim_start().starts_with('#') {
                    continue;
                }
                patterns.push(line.to_string());
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(config(format!(
            "cannot inspect {}: {err}",
            ignore_file.display()
        ))),
    }
}

pub fn build_gitignore(root: &Path, patterns: &[String]) -> std::result::Result<Gitignore, String> {
    let mut builder = GitignoreBuilder::new(root);
    for pattern in patterns {
        builder
            .add_line(None, pattern)
            .map_err(|e| format!("{pattern:?}: {e}"))?;
    }
    builder.build().map_err(|e| e.to_string())
}

pub fn is_ignored(gitignore: &Gitignore, rel: &str, is_dir: bool) -> bool {
    gitignore
        .matched_path_or_any_parents(Path::new(rel), is_dir)
        .is_ignore()
}
