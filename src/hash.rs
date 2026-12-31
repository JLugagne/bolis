use std::fs;

use rayon::prelude::*;
use sha2::{Digest, Sha256};

use crate::cli::Warning;
use crate::config::{Config, HashMode, is_ignored};
use crate::error::{BolisError, Result, bound, io, validation};
use crate::frontmatter::compile_watch_set;
use crate::fsutil::{RepoFile, has_git_component};
use crate::surface::{DisplayLine, Lang, extract_surface};

type LeafOutcome = std::result::Result<(Option<(String, String)>, Vec<Warning>), BolisError>;

#[derive(Debug, Clone)]
pub struct HashOutcome {
    pub hash: Option<String>,
    pub matched_files: usize,
    pub warnings: Vec<Warning>,
}

pub fn sha256_hex(data: &[u8]) -> String {
    let digest = Sha256::digest(data);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub fn is_binary(bytes: &[u8]) -> bool {
    let prefix = &bytes[..bytes.len().min(8192)];
    if prefix.contains(&0) {
        return true;
    }
    std::str::from_utf8(bytes).is_err()
}

pub fn normalize_text(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' && bytes.get(i + 1) == Some(&b'\n') {
            out.push(b'\n');
            i += 2;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    out
}

fn hash_leaf(payload: &[u8]) -> String {
    sha256_hex(payload)
}

pub fn collect_document_files(
    config: &Config,
    doc_rel: &str,
    watches: &[String],
    doc_ignores: &[String],
    mode: HashMode,
    snapshot: &[RepoFile],
) -> Result<Vec<RepoFile>> {
    let watch_set = compile_watch_set(watches)
        .map_err(|e| validation(format!("invalid watch pattern: {e}")))?;
    let gitignore = config.gitignore_for(doc_ignores)?;

    let mut candidates: Vec<RepoFile> = Vec::new();
    for file in snapshot {
        if !watch_set.is_match(&file.rel) {
            continue;
        }
        if has_git_component(&file.rel) {
            continue;
        }
        if mode != HashMode::Paths && file.rel == doc_rel {
            continue;
        }
        if is_ignored(&gitignore, &file.rel, false) {
            continue;
        }
        candidates.push(file.clone());
    }

    if candidates.len() > config.max_watched_files {
        return Err(bound(format!(
            "document {doc_rel} watches {} files, exceeding max_watched_files {}",
            candidates.len(),
            config.max_watched_files
        )));
    }
    Ok(candidates)
}

pub fn compute_document_hash(
    config: &Config,
    doc_rel: &str,
    watches: &[String],
    doc_ignores: &[String],
    mode: HashMode,
    snapshot: &[RepoFile],
) -> Result<HashOutcome> {
    let candidates = collect_document_files(config, doc_rel, watches, doc_ignores, mode, snapshot)?;

    if candidates.is_empty() {
        return Ok(HashOutcome {
            hash: None,
            matched_files: 0,
            warnings: Vec::new(),
        });
    }

    let processed: Vec<LeafOutcome> = candidates
        .par_iter()
        .map(|file| process_leaf(config, file, mode))
        .collect();

    let mut leaves: Vec<(String, String)> = Vec::new();
    let mut warnings: Vec<Warning> = Vec::new();
    for item in processed {
        let (leaf, mut warns) = item?;
        warnings.append(&mut warns);
        if let Some(leaf) = leaf {
            leaves.push(leaf);
        }
    }

    if leaves.is_empty() {
        warnings.sort_by(|a, b| {
            (a.path.as_str(), a.code.as_str(), a.message.as_str()).cmp(&(
                b.path.as_str(),
                b.code.as_str(),
                b.message.as_str(),
            ))
        });
        return Ok(HashOutcome {
            hash: None,
            matched_files: 0,
            warnings,
        });
    }

    leaves.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    leaves.dedup_by(|a, b| a.0 == b.0);

    let mut root = Vec::new();
    root.extend_from_slice(b"bolis-v1\0");
    root.extend_from_slice(mode.as_str().as_bytes());
    root.push(0);
    for (rel, leaf_hash) in &leaves {
        root.extend_from_slice(rel.as_bytes());
        root.push(0);
        root.extend_from_slice(leaf_hash.as_bytes());
        root.push(b'\n');
    }
    let digest = sha256_hex(&root);
    warnings.sort_by(|a, b| {
        (a.path.as_str(), a.code.as_str(), a.message.as_str()).cmp(&(
            b.path.as_str(),
            b.code.as_str(),
            b.message.as_str(),
        ))
    });
    Ok(HashOutcome {
        hash: Some(format!("sha256:{digest}")),
        matched_files: leaves.len(),
        warnings,
    })
}

fn process_leaf(config: &Config, file: &RepoFile, mode: HashMode) -> LeafOutcome {
    let rel = file.rel.clone();
    if mode == HashMode::Paths {
        let mut payload = Vec::new();
        payload.extend_from_slice(b"paths\0");
        payload.extend_from_slice(rel.as_bytes());
        return Ok((Some((rel, hash_leaf(&payload))), Vec::new()));
    }

    let metadata =
        fs::metadata(&file.canonical).map_err(|e| io(format!("cannot stat {}: {e}", file.rel)))?;
    if metadata.len() > config.max_file_bytes {
        let warning = Warning::new(
            &rel,
            "file_too_large",
            format!(
                "skipped file larger than max_file_bytes {}",
                config.max_file_bytes
            ),
        );
        return Ok((None, vec![warning]));
    }

    let bytes =
        fs::read(&file.canonical).map_err(|e| io(format!("cannot read {}: {e}", file.rel)))?;
    let binary = is_binary(&bytes);

    if mode == HashMode::Raw {
        let mut payload = Vec::new();
        payload.extend_from_slice(b"raw\0");
        payload.extend_from_slice(rel.as_bytes());
        payload.push(0);
        if binary {
            payload.extend_from_slice(&bytes);
        } else {
            payload.extend_from_slice(&normalize_text(&bytes));
        }
        return Ok((Some((rel, hash_leaf(&payload))), Vec::new()));
    }

    // Surface mode.
    if binary {
        return Ok((None, Vec::new()));
    }
    let normalized = normalize_text(&bytes);
    let Ok(source) = std::str::from_utf8(&normalized) else {
        return Ok((None, Vec::new()));
    };

    match Lang::from_path(&file.rel) {
        Some(lang) => {
            let surface = extract_surface(source, lang);
            if surface.parse_error {
                let warning = Warning::new(
                    &rel,
                    "syntax_error",
                    format!(
                        "parse tree contains ERROR or MISSING nodes for {}; using raw leaf hashing",
                        lang.name()
                    ),
                );
                let mut payload = Vec::new();
                payload.extend_from_slice(b"raw\0");
                payload.extend_from_slice(rel.as_bytes());
                payload.push(0);
                payload.extend_from_slice(&normalized);
                return Ok((Some((rel, hash_leaf(&payload))), vec![warning]));
            }
            let canonical = surface.lines.join("\n");
            let mut payload = Vec::new();
            payload.extend_from_slice(b"surface\0");
            payload.extend_from_slice(rel.as_bytes());
            payload.push(0);
            payload.extend_from_slice(canonical.as_bytes());
            Ok((Some((rel, hash_leaf(&payload))), Vec::new()))
        }
        None => {
            let mut payload = Vec::new();
            payload.extend_from_slice(b"raw\0");
            payload.extend_from_slice(rel.as_bytes());
            payload.push(0);
            payload.extend_from_slice(&normalized);
            Ok((Some((rel, hash_leaf(&payload))), Vec::new()))
        }
    }
}

#[derive(Debug, Clone)]
pub enum SkeletonFileResult {
    Surface {
        lines: Vec<DisplayLine>,
    },
    RawFallback {
        lines: Vec<DisplayLine>,
        warning: Warning,
    },
    Unsupported,
    Binary,
    TooLarge {
        warning: Warning,
    },
}

/// Extract skeleton content for a single file for skeleton output.
pub fn skeleton_for_file(config: &Config, file: &RepoFile) -> Result<SkeletonFileResult> {
    let metadata =
        fs::metadata(&file.canonical).map_err(|e| io(format!("cannot stat {}: {e}", file.rel)))?;
    if metadata.len() > config.max_file_bytes {
        return Ok(SkeletonFileResult::TooLarge {
            warning: Warning::new(
                &file.rel,
                "file_too_large",
                format!(
                    "skipped file larger than max_file_bytes {}",
                    config.max_file_bytes
                ),
            ),
        });
    }
    let bytes =
        fs::read(&file.canonical).map_err(|e| io(format!("cannot read {}: {e}", file.rel)))?;
    if is_binary(&bytes) {
        return Ok(SkeletonFileResult::Binary);
    }
    let normalized = normalize_text(&bytes);
    let Ok(source) = std::str::from_utf8(&normalized) else {
        return Ok(SkeletonFileResult::Binary);
    };
    match Lang::from_path(&file.rel) {
        None => Ok(SkeletonFileResult::Unsupported),
        Some(lang) => {
            let surface = extract_surface(source, lang);
            if surface.parse_error {
                let warning = Warning::new(
                    &file.rel,
                    "syntax_error",
                    format!(
                        "parse tree contains ERROR or MISSING nodes for {}; showing raw lines",
                        lang.name()
                    ),
                );
                let lines: Vec<DisplayLine> = source
                    .lines()
                    .enumerate()
                    .map(|(index, line)| DisplayLine {
                        text: line.to_string(),
                        line: index + 1,
                    })
                    .collect();
                Ok(SkeletonFileResult::RawFallback { lines, warning })
            } else {
                Ok(SkeletonFileResult::Surface {
                    lines: surface.display,
                })
            }
        }
    }
}
