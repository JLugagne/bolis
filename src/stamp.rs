use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::cli::{OutputFormat, write_stdout, writeln_stdout};
use crate::config::Config;
use crate::error::{Result, io, validation};
use crate::frontmatter::{parse_document, set_code_hash};
use crate::fsutil::{path_to_rel, resolve_existing_inside, walk_repo};
use crate::git::{BaseOutcome, get_blob_at, is_git_repository, is_tracked, resolve_code_hash_base};
use crate::hash::compute_document_hash;

#[derive(Debug)]
struct PlannedStamp {
    rel: String,
    target: PathBuf,
    old_hash: Option<String>,
    new_hash: String,
    matched_files: usize,
    updated_bytes: Vec<u8>,
}

#[derive(Debug, Serialize)]
struct StampDocOut {
    path: String,
    old_hash: Option<String>,
    new_hash: String,
    matched_files: usize,
    reason: Option<String>,
}

#[derive(Debug, Serialize)]
struct StampOut {
    ok: bool,
    documents: Vec<StampDocOut>,
    reason: Option<String>,
}

pub fn run(
    format: OutputFormat,
    config: &Config,
    documents: &[String],
    require_reason_if_unedited: bool,
    reason: Option<&str>,
) -> Result<i32> {
    let reason_nonempty = reason.filter(|value| !value.is_empty());
    let walk = walk_repo(&config.root, config.max_depth)?;
    let mut planned: Vec<PlannedStamp> = Vec::new();
    for input in documents {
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
        let canon = resolve_existing_inside(&config.root, &full)?;
        if !canon.is_file() {
            return Err(io(format!("document is not a file: {input}")));
        }
        let rel = path_to_rel(canon.strip_prefix(&config.root).map_err(|_| {
            crate::error::escape(format!("document escapes repository root: {input}"))
        })?);
        let bytes = fs::read(&canon).map_err(|e| io(format!("cannot read {rel}: {e}")))?;
        let parsed = parse_document(bytes);
        if parsed.invalid() {
            return Err(validation(format!(
                "cannot stamp {rel}: invalid_frontmatter"
            )));
        }
        if !parsed.is_managed() {
            return Err(validation(format!(
                "cannot stamp {rel}: document has no watches key"
            )));
        }
        let fm = parsed.frontmatter.as_ref().expect("managed");
        let mode = parsed.hash_mode(config.default_hash_mode);
        let watches = fm.watches.clone().unwrap_or_default();
        let outcome = compute_document_hash(config, &rel, &watches, &fm.ignore, mode, &walk.files)?;
        let Some(new_hash) = outcome.hash else {
            return Err(validation(format!("cannot stamp {rel}: empty_watch")));
        };

        if require_reason_if_unedited && reason_nonempty.is_none() && parsed.stored_hash().is_some()
        {
            let must_block = check_unedited_requires_reason(config, &rel, &parsed)?;
            if must_block {
                return Err(validation(format!(
                    "cannot stamp {rel}: document body is unchanged or Git history is unavailable; pass a non-empty --reason"
                )));
            }
        }

        let updated = set_code_hash(&parsed, &new_hash)
            .map_err(|err| validation(format!("cannot stamp {rel}: {err}")))?;
        if updated != parsed.bytes {
            planned.push(PlannedStamp {
                rel,
                target: canon,
                old_hash: parsed.stored_hash().map(str::to_string),
                new_hash,
                matched_files: outcome.matched_files,
                updated_bytes: updated,
            });
        } else {
            // Nothing to write, but still report the document.
            planned.push(PlannedStamp {
                rel,
                target: canon,
                old_hash: parsed.stored_hash().map(str::to_string),
                new_hash,
                matched_files: outcome.matched_files,
                updated_bytes: Vec::new(),
            });
        }
    }

    for item in &planned {
        if item.updated_bytes.is_empty() {
            continue;
        }
        write_atomic(&config.root, &item.target, &item.updated_bytes)?;
    }

    let docs_out: Vec<StampDocOut> = planned
        .iter()
        .map(|item| StampDocOut {
            path: item.rel.clone(),
            old_hash: item.old_hash.clone(),
            new_hash: item.new_hash.clone(),
            matched_files: item.matched_files,
            reason: reason_nonempty.map(str::to_string),
        })
        .collect();
    let result = StampOut {
        ok: true,
        documents: docs_out,
        reason: reason_nonempty.map(str::to_string),
    };

    match format {
        OutputFormat::Json => {
            let encoded = serde_json::to_string(&result).map_err(|e| io(e.to_string()))?;
            writeln_stdout(&encoded)?;
        }
        OutputFormat::Text | OutputFormat::Md => {
            use std::fmt::Write as _;
            let mut buf = String::new();
            for doc in &result.documents {
                let _ = writeln!(
                    buf,
                    "stamped {} {} -> {} ({} files)",
                    doc.path,
                    doc.old_hash.as_deref().unwrap_or("-"),
                    doc.new_hash,
                    doc.matched_files
                );
            }
            if let Some(reason) = &result.reason {
                let _ = writeln!(buf, "reason: {reason}");
            }
            write_stdout(&buf)?;
        }
    }
    Ok(0)
}

fn check_unedited_requires_reason(
    config: &Config,
    rel: &str,
    parsed: &crate::frontmatter::ParsedDoc,
) -> Result<bool> {
    if !is_git_repository(&config.root) {
        // Fail closed for an already initialized document without Git history.
        return Ok(true);
    }
    if !is_tracked(&config.root, rel) {
        // Untracked documents permit initial stamping without a reason.
        return Ok(false);
    }
    let base = match resolve_code_hash_base(&config.root, rel, parsed) {
        BaseOutcome::Base { commit } => commit,
        BaseOutcome::Untracked => return Ok(false),
        BaseOutcome::Unavailable(_) => return Ok(true),
    };
    let Some(old_bytes) = get_blob_at(&config.root, &base, rel) else {
        return Ok(true);
    };
    let old_doc = parse_document(old_bytes);
    let unchanged = old_doc.body() == parsed.body();
    Ok(unchanged)
}

fn write_atomic(root: &Path, target: &Path, bytes: &[u8]) -> Result<()> {
    // Verify target confinement one more time before any write.
    let canon = resolve_existing_inside(root, target)?;
    if canon != target {
        // Target changed under us; use the canonical resolved path.
    }
    let parent = canon.parent().ok_or_else(|| {
        io(format!(
            "target has no parent directory: {}",
            canon.display()
        ))
    })?;
    let metadata = fs::metadata(&canon)
        .map_err(|e| io(format!("cannot read metadata {}: {e}", canon.display())))?;
    let mut temp = tempfile::Builder::new()
        .prefix(".bolis-")
        .tempfile_in(parent)
        .map_err(|e| {
            io(format!(
                "cannot create temporary file in {}: {e}",
                parent.display()
            ))
        })?;
    temp.write_all(bytes)
        .map_err(|e| io(format!("cannot write temporary file: {e}")))?;
    temp.as_file()
        .set_permissions(metadata.permissions())
        .map_err(|e| io(format!("cannot set permissions on temporary file: {e}")))?;
    temp.as_file()
        .sync_all()
        .map_err(|e| io(format!("cannot sync temporary file: {e}")))?;
    temp.persist(&canon).map_err(|e| {
        io(format!(
            "cannot rename temporary file over {}: {e}",
            canon.display()
        ))
    })?;
    Ok(())
}
