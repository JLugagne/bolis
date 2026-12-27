use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::Serialize;

use crate::cli::{OutputFormat, Warning, write_stdout, writeln_stdout};
use crate::config::Config;
use crate::error::{BolisError, Result, io};
use crate::frontmatter::{parse_document, split_lines};
use crate::fsutil::{RepoFile, path_to_rel, resolve_existing_inside, walk_repo};
use crate::hash::compute_document_hash;
use crate::refs::{BrokenRef, check_document_references, top_level_entries};

const MAX_DOC_LINES_WARNING: usize = 90;

#[derive(Debug, Serialize)]
pub struct DocCheck {
    pub path: String,
    pub status: String,
    pub hash_mode: Option<String>,
    pub stored_hash: Option<String>,
    pub computed_hash: Option<String>,
    pub matched_files: usize,
    pub broken_refs: Vec<BrokenRef>,
}

#[derive(Debug, Serialize)]
pub struct CheckResult {
    pub ok: bool,
    pub docs: Vec<DocCheck>,
    pub warnings: Vec<Warning>,
}

pub fn run(format: OutputFormat, config: &Config, documents: &[String]) -> Result<i32> {
    let walk = walk_repo(&config.root, config.max_depth)?;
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

    let files_by_rel: BTreeMap<String, RepoFile> = walk
        .files
        .iter()
        .map(|file| (file.rel.clone(), file.clone()))
        .collect();

    let doc_paths = collect_document_paths(config, documents, &walk.files, &files_by_rel)?;

    let top_entries = if config.check_references {
        Some(top_level_entries(&config.root)?)
    } else {
        None
    };

    let mut docs = Vec::with_capacity(doc_paths.len());
    for rel in doc_paths {
        let abs = files_by_rel
            .get(&rel)
            .map(|file| file.canonical.clone())
            .unwrap_or_else(|| config.root.join(&rel));
        let bytes = fs::read(&abs).map_err(|e| io(format!("cannot read {rel}: {e}")))?;
        let parsed = parse_document(bytes);
        let line_count = split_lines(&parsed.bytes).len();
        if line_count > MAX_DOC_LINES_WARNING {
            warnings.push(Warning::new(
                &rel,
                "doc_too_long",
                format!(
                    "document has {line_count} lines (limit {MAX_DOC_LINES_WARNING}); consider splitting it into smaller sheets to keep files manageable"
                ),
            ));
        }
        let mode = parsed.hash_mode(config.default_hash_mode);
        let stored = parsed.stored_hash().map(str::to_string);

        let broken_refs = if let Some(entries) = &top_entries {
            check_document_references(
                &config.root,
                &rel,
                &parsed.bytes,
                parsed.body_start,
                parsed.has_closing,
                entries,
            )
        } else {
            Vec::new()
        };

        if parsed.invalid() {
            docs.push(DocCheck {
                path: rel,
                status: "invalid_frontmatter".to_string(),
                hash_mode: Some(mode.as_str().to_string()),
                stored_hash: stored,
                computed_hash: None,
                matched_files: 0,
                broken_refs,
            });
            continue;
        }

        if !parsed.is_managed() {
            docs.push(DocCheck {
                path: rel,
                status: "unmanaged".to_string(),
                hash_mode: None,
                stored_hash: None,
                computed_hash: None,
                matched_files: 0,
                broken_refs,
            });
            continue;
        }

        let fm = parsed.frontmatter.as_ref().expect("managed document");
        let watches = fm.watches.clone().unwrap_or_default();
        let outcome = compute_document_hash(config, &rel, &watches, &fm.ignore, mode, &walk.files)?;
        warnings.extend(outcome.warnings);
        let status = if outcome.hash.is_none() {
            "empty_watch"
        } else if stored.is_none() {
            "uninitialized"
        } else if stored.as_deref() == outcome.hash.as_deref() {
            "ok"
        } else {
            "stale"
        };
        docs.push(DocCheck {
            path: rel,
            status: status.to_string(),
            hash_mode: Some(mode.as_str().to_string()),
            stored_hash: stored,
            computed_hash: outcome.hash,
            matched_files: outcome.matched_files,
            broken_refs,
        });
    }

    docs.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    warnings.sort_by(|a, b| {
        (a.path.as_str(), a.code.as_str(), a.message.as_str()).cmp(&(
            b.path.as_str(),
            b.code.as_str(),
            b.message.as_str(),
        ))
    });
    warnings.dedup_by(|a, b| a.path == b.path && a.code == b.code && a.message == b.message);

    let ok = docs.iter().all(|doc| {
        !matches!(
            doc.status.as_str(),
            "stale" | "uninitialized" | "empty_watch" | "invalid_frontmatter"
        ) && doc.broken_refs.is_empty()
    });
    let result = CheckResult { ok, docs, warnings };

    match format {
        OutputFormat::Json => {
            let encoded = serde_json::to_string(&result).map_err(|e| io(e.to_string()))?;
            writeln_stdout(&encoded)?;
        }
        OutputFormat::Text | OutputFormat::Md => render_check_text(&result, format)?,
    }

    Ok(if result.ok { 0 } else { 1 })
}

pub(crate) fn collect_document_paths(
    config: &Config,
    explicit: &[String],
    files: &[RepoFile],
    files_by_rel: &BTreeMap<String, RepoFile>,
) -> Result<Vec<String>> {
    if !explicit.is_empty() {
        let mut out = Vec::new();
        for input in explicit {
            let candidate = Path::new(input);
            let full = if candidate.is_absolute() {
                candidate.to_path_buf()
            } else {
                let root_candidate = config.root.join(candidate);
                if root_candidate.exists() {
                    root_candidate
                } else {
                    std::env::current_dir()?.join(candidate)
                }
            };
            let canon = resolve_existing_inside(&config.root, &full).map_err(|err| {
                if matches!(err, BolisError::Io(_)) {
                    io(format!("explicit document does not exist: {input}"))
                } else {
                    err
                }
            })?;
            if !canon.is_file() {
                return Err(io(format!("explicit document is not a file: {input}")));
            }
            let rel = path_to_rel(canon.strip_prefix(&config.root).map_err(|_| {
                BolisError::PathEscape(format!("document escapes repository root: {input}"))
            })?);
            if rel.is_empty() {
                return Err(io(format!("invalid explicit document path: {input}")));
            }
            out.push(rel);
        }
        out.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        out.dedup();
        return Ok(out);
    }

    let docs_dir = config.docs_dir_abs()?;
    let prefix = path_to_rel(docs_dir.strip_prefix(&config.root).unwrap_or(&docs_dir));
    let mut out = Vec::new();
    for file in files {
        let in_docs = if prefix.is_empty() {
            true
        } else {
            file.rel == prefix || file.rel.starts_with(&format!("{prefix}/"))
        };
        if !in_docs {
            continue;
        }
        if files_by_rel.contains_key(&file.rel) && is_markdown_path(&file.rel) {
            out.push(file.rel.clone());
        }
    }
    out.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    out.dedup();
    Ok(out)
}

pub fn is_markdown_path(path: &str) -> bool {
    path.rsplit('.')
        .next()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
}

fn render_check_text(result: &CheckResult, format: OutputFormat) -> Result<()> {
    use std::fmt::Write as _;
    let mut buf = String::new();
    if format == OutputFormat::Md {
        let _ = writeln!(buf, "# bolis check\n");
    }
    for doc in &result.docs {
        let mut line = format!("{} {}", doc.status, doc.path);
        if doc.hash_mode.is_some() || doc.stored_hash.is_some() || doc.computed_hash.is_some() {
            line.push_str(&format!(
                " mode={} stored={} computed={} files={}",
                doc.hash_mode.as_deref().unwrap_or("-"),
                doc.stored_hash.as_deref().unwrap_or("-"),
                doc.computed_hash.as_deref().unwrap_or("-"),
                doc.matched_files
            ));
        }
        let _ = writeln!(buf, "{line}");
        for broken in &doc.broken_refs {
            let _ = writeln!(
                buf,
                "  broken_ref line {}: {}",
                broken.line, broken.reference
            );
        }
    }
    for warning in &result.warnings {
        let _ = writeln!(
            buf,
            "warning {} {}: {}",
            warning.code, warning.path, warning.message
        );
    }
    let _ = writeln!(buf, "ok: {}", result.ok);
    write_stdout(&buf)
}
