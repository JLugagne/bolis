use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use globset::{GlobBuilder, GlobMatcher};
use serde::Serialize;

use crate::cli::{OutputFormat, Warning, write_stdout, writeln_stdout};
use crate::config::Config;
use crate::error::{Result, escape, io};
use crate::fsutil::{RepoFile, path_to_rel, resolve_existing_inside, walk_repo};
use crate::hash::{SkeletonFileResult, skeleton_for_file};
use crate::surface::DisplayLine;

#[derive(Debug, Serialize)]
struct SkeletonDoc {
    path: String,
    lines: Vec<String>,
    #[serde(skip_serializing_if = "is_false")]
    fallback: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Serialize)]
struct SkippedDoc {
    path: String,
    reason: String,
}

#[derive(Debug, Serialize)]
struct JsonOut {
    paths: Option<Vec<String>>,
    files: Vec<SkeletonDoc>,
    skipped: Vec<SkippedDoc>,
    warnings: Vec<Warning>,
    truncated: bool,
}

pub fn run(
    format: OutputFormat,
    config: &Config,
    inputs: &[String],
    paths_only: bool,
    no_ignore: bool,
    max_lines: Option<usize>,
) -> Result<i32> {
    let walk = walk_repo(&config.root, config.max_depth)?;
    let files_by_rel: BTreeMap<String, RepoFile> = walk
        .files
        .iter()
        .map(|file| (file.rel.clone(), file.clone()))
        .collect();

    let mut matched: BTreeSet<String> = BTreeSet::new();
    let gitignore = if no_ignore {
        None
    } else {
        Some(config.gitignore_for(&[])?)
    };

    for input in inputs {
        let normalized = input.strip_prefix("./").unwrap_or(input);
        if has_glob_meta(normalized) {
            let matcher = build_glob(normalized)?;
            for file in &walk.files {
                if matcher.is_match(&file.rel) {
                    matched.insert(file.rel.clone());
                }
            }
            continue;
        }
        let path_part = normalized.trim_end_matches('/');
        if path_part.is_empty() {
            continue;
        }
        let candidate = Path::new(path_part);
        let full = if candidate.is_absolute() {
            candidate.to_path_buf()
        } else {
            config.root.join(candidate)
        };
        match fs::symlink_metadata(&full) {
            Ok(_) => {
                let canon = resolve_existing_inside(&config.root, &full)?;
                if canon.is_dir() {
                    let rel_prefix =
                        path_to_rel(canon.strip_prefix(&config.root).unwrap_or(&canon));
                    for file in &walk.files {
                        let in_prefix = rel_prefix.is_empty()
                            || file.rel == rel_prefix
                            || file.rel.starts_with(&format!("{rel_prefix}/"));
                        if in_prefix {
                            matched.insert(file.rel.clone());
                        }
                    }
                } else if canon.is_file() {
                    let rel =
                        path_to_rel(canon.strip_prefix(&config.root).map_err(|_| {
                            escape(format!("path escapes repository root: {input}"))
                        })?);
                    let _ = files_by_rel.contains_key(&rel);
                    matched.insert(rel);
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(io(format!("cannot access {input}: {err}"))),
        }
    }

    let selected: Vec<RepoFile> = matched
        .into_iter()
        .filter(|rel| {
            if let Some(gitignore) = &gitignore {
                !crate::config::is_ignored(gitignore, rel, false)
            } else {
                true
            }
        })
        .filter_map(|rel| files_by_rel.get(&rel).cloned())
        .collect();

    if selected.is_empty() {
        return Err(crate::error::validation(
            "skeleton inputs matched zero files",
        ));
    }

    if paths_only {
        let mut visible = Vec::new();
        for file in selected {
            let bytes = fs::read(&file.canonical)
                .map_err(|e| io(format!("cannot read {}: {e}", file.rel)))?;
            if !crate::hash::is_binary(&bytes) {
                visible.push(file);
            }
        }
        let mut paths: Vec<String> = visible.iter().map(|file| file.rel.clone()).collect();
        paths.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        let truncated = max_lines.is_some_and(|limit| paths.len() > limit);
        match format {
            OutputFormat::Json => {
                let value = JsonOut {
                    paths: Some(if let Some(limit) = max_lines {
                        paths.into_iter().take(limit).collect()
                    } else {
                        paths
                    }),
                    files: Vec::new(),
                    skipped: Vec::new(),
                    warnings: Vec::new(),
                    truncated,
                };
                let encoded = serde_json::to_string(&value).map_err(|e| io(e.to_string()))?;
                writeln_stdout(&encoded)?;
            }
            OutputFormat::Text | OutputFormat::Md => {
                use std::fmt::Write as _;
                let mut buf = String::new();
                let shown = max_lines.unwrap_or(paths.len());
                for path in paths.iter().take(shown) {
                    let _ = writeln!(buf, "{path}");
                }
                if truncated {
                    let omitted = paths.len().saturating_sub(shown);
                    let _ = writeln!(buf, "... truncated ({omitted} lines omitted)");
                }
                write_stdout(&buf)?;
            }
        }
        return Ok(0);
    }

    let mut files_out: Vec<SkeletonDoc> = Vec::new();
    let mut skipped: Vec<SkippedDoc> = Vec::new();
    let mut warnings: Vec<Warning> = walk
        .escaped_symlinks
        .iter()
        .map(|path| {
            Warning::new(
                path,
                "symlink_escape",
                "symlink resolves outside repository root and is excluded",
            )
        })
        .collect();
    let mut text_lines: Vec<String> = Vec::new();

    for file in &selected {
        match skeleton_for_file(config, file)? {
            SkeletonFileResult::Surface { lines: display } => {
                let lines: Vec<String> = display.iter().map(format_display_line).collect();
                text_lines.push(format!("# {}", file.rel));
                text_lines.extend(lines.iter().cloned());
                files_out.push(SkeletonDoc {
                    path: file.rel.clone(),
                    lines,
                    fallback: false,
                });
            }
            SkeletonFileResult::RawFallback {
                lines: display,
                warning,
            } => {
                warnings.push(warning);
                let lines: Vec<String> = display.iter().map(format_display_line).collect();
                text_lines.push(format!("# {}", file.rel));
                text_lines.extend(lines.iter().cloned());
                files_out.push(SkeletonDoc {
                    path: file.rel.clone(),
                    lines,
                    fallback: true,
                });
            }
            SkeletonFileResult::Unsupported => {
                skipped.push(SkippedDoc {
                    path: file.rel.clone(),
                    reason: "unsupported".to_string(),
                });
                text_lines.push(format!("# {} (skipped: unsupported)", file.rel));
            }
            SkeletonFileResult::Binary => {
                skipped.push(SkippedDoc {
                    path: file.rel.clone(),
                    reason: "binary".to_string(),
                });
            }
            SkeletonFileResult::TooLarge { warning } => {
                warnings.push(warning);
                skipped.push(SkippedDoc {
                    path: file.rel.clone(),
                    reason: "file_too_large".to_string(),
                });
            }
        }
    }

    let total_lines = text_lines.len();
    let truncated = max_lines.is_some_and(|limit| total_lines > limit);

    match format {
        OutputFormat::Json => {
            let value = JsonOut {
                paths: None,
                files: files_out,
                skipped,
                warnings,
                truncated,
            };
            let encoded = serde_json::to_string(&value).map_err(|e| io(e.to_string()))?;
            writeln_stdout(&encoded)?;
        }
        OutputFormat::Text | OutputFormat::Md => {
            use std::fmt::Write as _;
            let mut buf = String::new();
            let shown = max_lines.unwrap_or(total_lines);
            for line in text_lines.iter().take(shown) {
                let _ = writeln!(buf, "{line}");
            }
            if truncated {
                let omitted = total_lines.saturating_sub(shown);
                let _ = writeln!(buf, "... truncated ({omitted} lines omitted)");
            }
            if !skipped.is_empty() {
                let names: Vec<String> = skipped
                    .iter()
                    .map(|item| format!("{} ({})", item.path, item.reason))
                    .collect();
                let _ = writeln!(buf, "skipped: {}", names.join(", "));
            }
            for warning in &warnings {
                let _ = writeln!(
                    buf,
                    "warning {} {}: {}",
                    warning.code, warning.path, warning.message
                );
            }
            write_stdout(&buf)?;
        }
    }

    Ok(0)
}

fn format_display_line(line: &DisplayLine) -> String {
    format!("L{}: {}", line.line, line.text)
}

fn has_glob_meta(input: &str) -> bool {
    input.contains('*') || input.contains('?') || input.contains('[')
}

fn build_glob(pattern: &str) -> Result<GlobMatcher> {
    let glob = GlobBuilder::new(pattern)
        .literal_separator(true)
        .backslash_escape(false)
        .build()
        .map_err(|e| io(format!("invalid input glob {pattern:?}: {e}")))?;
    Ok(glob.compile_matcher())
}
