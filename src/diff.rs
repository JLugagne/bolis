use std::collections::HashSet;
use std::fs;

use serde::Serialize;

use crate::check::collect_document_paths;
use crate::cli::{OutputFormat, Warning, write_stdout, writeln_stdout};
use crate::config::{Config, HashMode};
use crate::error::{Result, validation};
use crate::frontmatter::{compile_watch_set, parse_document};
use crate::fsutil::RepoFile;
use crate::git::{
    BaseOutcome, GitChange, diff_changes_from_base, get_blob_at, resolve_code_hash_base,
    untracked_files,
};
use crate::hash::{
    SkeletonFileResult, collect_document_files, is_binary, normalize_text, skeleton_for_file,
};
use crate::surface::{Lang, extract_surface};

#[derive(Debug, Clone, Serialize)]
struct RenamedFile {
    from: String,
    to: String,
}

#[derive(Debug, Clone, Default, Serialize)]
struct FileChanges {
    added: Vec<String>,
    modified: Vec<String>,
    deleted: Vec<String>,
    renamed: Vec<RenamedFile>,
}

#[derive(Debug, Serialize)]
struct DiffDocOut {
    path: String,
    mode: String,
    base_commit: Option<String>,
    fallback: bool,
    files: FileChanges,
    lines: Vec<String>,
    warnings: Vec<Warning>,
    truncated: bool,
}

#[derive(Debug, Serialize)]
struct DiffOut {
    documents: Vec<DiffDocOut>,
    warnings: Vec<Warning>,
    truncated: bool,
}

pub fn run(
    format: OutputFormat,
    config: &Config,
    documents: &[String],
    full_diff: bool,
    max_lines: usize,
) -> Result<i32> {
    let walk = crate::fsutil::walk_repo(&config.root, config.max_depth)?;
    let files_by_rel: std::collections::BTreeMap<String, RepoFile> = walk
        .files
        .iter()
        .map(|file| (file.rel.clone(), file.clone()))
        .collect();

    let doc_paths = collect_document_paths(config, documents, &walk.files, &files_by_rel)?;
    if doc_paths.is_empty() {
        return Err(validation("no managed documents found for diff"));
    }

    let mut outputs = Vec::new();
    let mut all_warnings = Vec::new();
    for rel in doc_paths {
        let abs = files_by_rel
            .get(&rel)
            .map(|file| file.canonical.clone())
            .unwrap_or_else(|| config.root.join(&rel));
        let bytes =
            fs::read(&abs).map_err(|e| crate::error::io(format!("cannot read {rel}: {e}")))?;
        let parsed = parse_document(bytes);
        if parsed.invalid() {
            return Err(validation(format!(
                "document {rel} has invalid frontmatter"
            )));
        }
        if !parsed.is_managed() {
            return Err(validation(format!(
                "document {rel} is not a managed document (missing watches)"
            )));
        }
        let fm = parsed.frontmatter.as_ref().expect("managed");
        let mode = parsed.hash_mode(config.default_hash_mode);
        let watches = fm.watches.clone().unwrap_or_default();
        let ignores = fm.ignore.clone();
        let watch_set = compile_watch_set(&watches)
            .map_err(|e| validation(format!("invalid watch pattern: {e}")))?;
        let gitignore = config.gitignore_for(&ignores)?;

        let base_outcome = if parsed.stored_hash().is_none() {
            BaseOutcome::Unavailable("document has no code_hash".to_string())
        } else {
            resolve_code_hash_base(&config.root, &rel, &parsed)
        };

        let mut doc_out = match base_outcome {
            BaseOutcome::Base { commit } => match diff_changes_from_base(&config.root, &commit) {
                Some(changes) => process_diff(
                    config, &rel, mode, &watch_set, &gitignore, &commit, changes, full_diff,
                    max_lines,
                )?,
                None => fallback_output(
                    config,
                    &rel,
                    mode,
                    &watches,
                    &ignores,
                    &watch_set,
                    &gitignore,
                    &walk.files,
                    "base commit is unavailable",
                    max_lines,
                )?,
            },
            BaseOutcome::Untracked => fallback_output(
                config,
                &rel,
                mode,
                &watches,
                &ignores,
                &watch_set,
                &gitignore,
                &walk.files,
                "document is untracked in Git",
                max_lines,
            )?,
            BaseOutcome::Unavailable(reason) => fallback_output(
                config,
                &rel,
                mode,
                &watches,
                &ignores,
                &watch_set,
                &gitignore,
                &walk.files,
                &reason,
                max_lines,
            )?,
        };
        doc_out.path = rel;
        all_warnings.extend(doc_out.warnings.clone());
        outputs.push(doc_out);
    }

    let any_truncated = outputs.iter().any(|doc| doc.truncated);
    let result = DiffOut {
        documents: outputs,
        warnings: all_warnings,
        truncated: any_truncated,
    };

    match format {
        OutputFormat::Json => {
            let encoded =
                serde_json::to_string(&result).map_err(|e| crate::error::io(e.to_string()))?;
            writeln_stdout(&encoded)?;
        }
        OutputFormat::Text | OutputFormat::Md => render_diff_text(&result, max_lines)?,
    }
    Ok(0)
}

#[allow(clippy::too_many_arguments)]
fn process_diff(
    config: &Config,
    doc_rel: &str,
    mode: HashMode,
    watch_set: &globset::GlobSet,
    gitignore: &ignore::gitignore::Gitignore,
    base: &str,
    raw_changes: Vec<GitChange>,
    full_diff: bool,
    max_lines: usize,
) -> Result<DiffDocOut> {
    let in_scope = |path: &str| -> bool {
        if !watch_set.is_match(path) {
            return false;
        }
        if crate::fsutil::has_git_component(path) {
            return false;
        }
        if mode != HashMode::Paths && path == doc_rel {
            return false;
        }
        !crate::config::is_ignored(gitignore, path, false)
    };

    let mut files = FileChanges::default();
    let mut entries: Vec<Entry> = Vec::new();
    let mut touched: HashSet<String> = HashSet::new();

    for change in raw_changes {
        match change {
            GitChange::Added(path) => {
                if !in_scope(&path) {
                    continue;
                }
                touched.insert(path.clone());
                files.added.push(path.clone());
                entries.push(Entry::Added(path));
            }
            GitChange::Modified(path) => {
                if !in_scope(&path) {
                    continue;
                }
                touched.insert(path.clone());
                files.modified.push(path.clone());
                entries.push(Entry::Modified(path));
            }
            GitChange::Deleted(path) => {
                if !in_scope(&path) {
                    continue;
                }
                touched.insert(path.clone());
                files.deleted.push(path.clone());
                entries.push(Entry::Deleted(path));
            }
            GitChange::Renamed(old, new) => {
                let old_ok = in_scope(&old);
                let new_ok = in_scope(&new);
                match (old_ok, new_ok) {
                    (true, true) => {
                        touched.insert(old.clone());
                        touched.insert(new.clone());
                        files.renamed.push(RenamedFile {
                            from: old.clone(),
                            to: new.clone(),
                        });
                        entries.push(Entry::Renamed(old, new));
                    }
                    (true, false) => {
                        touched.insert(old.clone());
                        files.deleted.push(old.clone());
                        entries.push(Entry::Deleted(old));
                    }
                    (false, true) => {
                        touched.insert(new.clone());
                        files.added.push(new.clone());
                        entries.push(Entry::Added(new));
                    }
                    (false, false) => {}
                }
            }
        }
    }

    for rel in untracked_files(&config.root) {
        if touched.contains(&rel) || !in_scope(&rel) {
            continue;
        }
        touched.insert(rel.clone());
        files.added.push(rel.clone());
        entries.push(Entry::Added(rel));
    }

    files.added.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    files
        .modified
        .sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    files.deleted.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    files.renamed.sort_by(|a, b| {
        (a.from.as_bytes(), a.to.as_bytes()).cmp(&(b.from.as_bytes(), b.to.as_bytes()))
    });
    entries.sort_by_key(|entry| entry.sort_key());

    let mut lines = Vec::new();
    let mut kept_files = FileChanges::default();
    let mut diff_lines = Vec::new();

    match mode {
        HashMode::Paths => {
            // Only the added, removed and renamed file list.
            for entry in entries {
                match entry {
                    Entry::Added(path) => kept_files.added.push(path),
                    Entry::Deleted(path) => kept_files.deleted.push(path),
                    Entry::Renamed(old, new) => {
                        kept_files.renamed.push(RenamedFile { from: old, to: new })
                    }
                    Entry::Modified(_) => {}
                }
            }
            kept_files
                .added
                .sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            kept_files
                .deleted
                .sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            kept_files.renamed.sort_by(|a, b| {
                (a.from.as_bytes(), a.to.as_bytes()).cmp(&(b.from.as_bytes(), b.to.as_bytes()))
            });
            render_file_lists(&kept_files, &mut lines);
        }
        HashMode::Surface => {
            for entry in entries {
                match entry {
                    Entry::Added(path) => {
                        let after = fs::read(config.root.join(&path)).unwrap_or_default();
                        kept_files.added.push(path.clone());
                        let after_lines = canonical_surface_lines(&path, &after);
                        if full_diff {
                            let before_lines: Vec<String> = Vec::new();
                            diff_lines.extend(unified_diff(
                                &before_lines,
                                &after_lines,
                                "/dev/null",
                                &format!("b/{path}"),
                            ));
                        } else {
                            diff_lines.extend(unified_diff(
                                &[],
                                &after_lines,
                                "/dev/null",
                                &format!("b/{path}"),
                            ));
                        }
                    }
                    Entry::Deleted(path) => {
                        let before = get_blob_at(&config.root, base, &path).unwrap_or_default();
                        kept_files.deleted.push(path.clone());
                        let before_lines = canonical_surface_lines(&path, &before);
                        diff_lines.extend(unified_diff(
                            &before_lines,
                            &[],
                            &format!("a/{path}"),
                            "/dev/null",
                        ));
                    }
                    Entry::Modified(path) => {
                        let before = get_blob_at(&config.root, base, &path).unwrap_or_default();
                        let after = fs::read(config.root.join(&path)).unwrap_or_default();
                        let before_surface = canonical_surface_lines(&path, &before);
                        let after_surface = canonical_surface_lines(&path, &after);
                        if full_diff {
                            let before_lines = text_lines(&before);
                            let after_lines = text_lines(&after);
                            if before != after {
                                kept_files.modified.push(path.clone());
                                diff_lines.extend(unified_diff(
                                    &before_lines,
                                    &after_lines,
                                    &format!("a/{path}"),
                                    &format!("b/{path}"),
                                ));
                            }
                        } else if before_surface != after_surface {
                            kept_files.modified.push(path.clone());
                            diff_lines.extend(unified_diff(
                                &before_surface,
                                &after_surface,
                                &format!("a/{path}"),
                                &format!("b/{path}"),
                            ));
                        }
                    }
                    Entry::Renamed(old, new) => {
                        let before = get_blob_at(&config.root, base, &old).unwrap_or_default();
                        let after = fs::read(config.root.join(&new)).unwrap_or_default();
                        kept_files.renamed.push(RenamedFile {
                            from: old.clone(),
                            to: new.clone(),
                        });
                        if full_diff {
                            let before_lines = text_lines(&before);
                            let after_lines = text_lines(&after);
                            if before_lines != after_lines {
                                diff_lines.extend(unified_diff(
                                    &before_lines,
                                    &after_lines,
                                    &format!("a/{old}"),
                                    &format!("b/{new}"),
                                ));
                            }
                        } else {
                            let before_surface = canonical_surface_lines(&old, &before);
                            let after_surface = canonical_surface_lines(&new, &after);
                            if before_surface != after_surface {
                                diff_lines.extend(unified_diff(
                                    &before_surface,
                                    &after_surface,
                                    &format!("a/{old}"),
                                    &format!("b/{new}"),
                                ));
                            }
                        }
                    }
                }
            }
            kept_files
                .added
                .sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            kept_files
                .modified
                .sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            kept_files
                .deleted
                .sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
            kept_files.renamed.sort_by(|a, b| {
                (a.from.as_bytes(), a.to.as_bytes()).cmp(&(b.from.as_bytes(), b.to.as_bytes()))
            });
            render_file_lists(&kept_files, &mut lines);
            lines.extend(diff_lines);
        }
        HashMode::Raw => {
            kept_files = files.clone();
            for entry in entries {
                let (before, after, old_label, new_label) = match entry {
                    Entry::Added(path) => {
                        let after = fs::read(config.root.join(&path)).unwrap_or_default();
                        (
                            Vec::new(),
                            after,
                            "/dev/null".to_string(),
                            format!("b/{path}"),
                        )
                    }
                    Entry::Deleted(path) => {
                        let before = get_blob_at(&config.root, base, &path).unwrap_or_default();
                        (
                            before,
                            Vec::new(),
                            format!("a/{path}"),
                            "/dev/null".to_string(),
                        )
                    }
                    Entry::Modified(path) => {
                        let before = get_blob_at(&config.root, base, &path).unwrap_or_default();
                        let after = fs::read(config.root.join(&path)).unwrap_or_default();
                        (before, after, format!("a/{path}"), format!("b/{path}"))
                    }
                    Entry::Renamed(old, new) => {
                        let before = get_blob_at(&config.root, base, &old).unwrap_or_default();
                        let after = fs::read(config.root.join(&new)).unwrap_or_default();
                        (before, after, format!("a/{old}"), format!("b/{new}"))
                    }
                };
                if is_binary(&before) || is_binary(&after) {
                    if before != after {
                        diff_lines.push(format!("Binary files {old_label} and {new_label} differ"));
                    }
                    continue;
                }
                let before_lines = text_lines(&before);
                let after_lines = text_lines(&after);
                diff_lines.extend(unified_diff(
                    &before_lines,
                    &after_lines,
                    &old_label,
                    &new_label,
                ));
            }
            lines.extend(diff_lines);
        }
    }

    let truncated = lines.len() > max_lines;
    Ok(DiffDocOut {
        path: doc_rel.to_string(),
        mode: mode.as_str().to_string(),
        base_commit: Some(base.to_string()),
        fallback: false,
        files: kept_files,
        lines,
        warnings: Vec::new(),
        truncated,
    })
}

enum Entry {
    Added(String),
    Modified(String),
    Deleted(String),
    Renamed(String, String),
}

impl Entry {
    fn sort_key(&self) -> (String, String) {
        match self {
            Entry::Added(path) => (path.clone(), "A".to_string()),
            Entry::Modified(path) => (path.clone(), "M".to_string()),
            Entry::Deleted(path) => (path.clone(), "D".to_string()),
            Entry::Renamed(old, new) => (format!("{old}->{new}"), "R".to_string()),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fallback_output(
    config: &Config,
    doc_rel: &str,
    mode: HashMode,
    watches: &[String],
    ignores: &[String],
    _watch_set: &globset::GlobSet,
    _gitignore: &ignore::gitignore::Gitignore,
    snapshot: &[RepoFile],
    reason: &str,
    max_lines: usize,
) -> Result<DiffDocOut> {
    let selected = collect_document_files(config, doc_rel, watches, ignores, mode, snapshot)?;
    let mut warnings = Vec::new();
    let mut lines = Vec::new();
    let mut skipped = Vec::new();
    let message = if mode == HashMode::Surface {
        format!("{reason}; showing current skeleton output")
    } else {
        format!("{reason}; showing matched file list")
    };
    warnings.push(Warning::new(doc_rel, "git_history_unavailable", message));

    if mode == HashMode::Surface {
        for file in &selected {
            match skeleton_for_file(config, file)? {
                SkeletonFileResult::Surface { lines: content } => {
                    lines.push(format!("# {}", file.rel));
                    lines.extend(content.into_iter().map(|line| line.text));
                }
                SkeletonFileResult::RawFallback {
                    lines: content,
                    warning,
                } => {
                    warnings.push(warning);
                    lines.push(format!("# {}", file.rel));
                    lines.extend(content.into_iter().map(|line| line.text));
                }
                SkeletonFileResult::Unsupported => {
                    skipped.push(format!("{} (unsupported)", file.rel));
                }
                SkeletonFileResult::Binary => {
                    skipped.push(format!("{} (binary)", file.rel));
                }
                SkeletonFileResult::TooLarge { warning } => {
                    warnings.push(warning);
                    skipped.push(format!("{} (file_too_large)", file.rel));
                }
            }
        }
        if !skipped.is_empty() {
            lines.push(format!("skipped: {}", skipped.join(", ")));
        }
    } else {
        for file in &selected {
            lines.push(file.rel.clone());
        }
    }

    let truncated = lines.len() > max_lines;
    Ok(DiffDocOut {
        path: doc_rel.to_string(),
        mode: mode.as_str().to_string(),
        base_commit: None,
        fallback: true,
        files: FileChanges::default(),
        lines,
        warnings,
        truncated,
    })
}

fn render_file_lists(files: &FileChanges, out: &mut Vec<String>) {
    if !files.added.is_empty() {
        out.push("Added:".to_string());
        for path in &files.added {
            out.push(format!("  {path}"));
        }
    }
    if !files.modified.is_empty() {
        out.push("Modified:".to_string());
        for path in &files.modified {
            out.push(format!("  {path}"));
        }
    }
    if !files.deleted.is_empty() {
        out.push("Deleted:".to_string());
        for path in &files.deleted {
            out.push(format!("  {path}"));
        }
    }
    if !files.renamed.is_empty() {
        out.push("Renamed:".to_string());
        for renamed in &files.renamed {
            out.push(format!("  {} -> {}", renamed.from, renamed.to));
        }
    }
}

fn render_diff_text(result: &DiffOut, max_lines: usize) -> Result<()> {
    use std::fmt::Write as _;
    let mut buf = String::new();
    let multiple = result.documents.len() > 1;
    for warning in &result.warnings {
        let _ = writeln!(
            buf,
            "warning {} {}: {}",
            warning.code, warning.path, warning.message
        );
    }
    for doc in &result.documents {
        if multiple {
            let _ = writeln!(buf, "# {}", doc.path);
        }
        let shown = max_lines.min(doc.lines.len());
        for line in doc.lines.iter().take(shown) {
            let _ = writeln!(buf, "{line}");
        }
        if doc.truncated {
            let omitted = doc.lines.len().saturating_sub(shown);
            let _ = writeln!(buf, "... truncated ({omitted} lines omitted)");
        }
    }
    write_stdout(&buf)
}

fn text_lines(bytes: &[u8]) -> Vec<String> {
    let normalized = normalize_text(bytes);
    String::from_utf8_lossy(&normalized)
        .lines()
        .map(|line| line.to_string())
        .collect()
}

fn canonical_surface_lines(rel: &str, bytes: &[u8]) -> Vec<String> {
    if bytes.is_empty() {
        return Vec::new();
    }
    if is_binary(bytes) {
        return vec!["<binary>".to_string()];
    }
    let normalized = normalize_text(bytes);
    let Ok(source) = std::str::from_utf8(&normalized) else {
        return vec!["<binary>".to_string()];
    };
    match Lang::from_path(rel) {
        Some(lang) => {
            let result = extract_surface(source, lang);
            if result.parse_error {
                source.lines().map(|line| line.to_string()).collect()
            } else {
                result.lines
            }
        }
        None => source.lines().map(|line| line.to_string()).collect(),
    }
}

#[derive(Debug, Clone)]
enum DiffOp {
    Equal(String),
    Delete(String),
    Insert(String),
}

fn unified_diff(
    old_lines: &[String],
    new_lines: &[String],
    old_label: &str,
    new_label: &str,
) -> Vec<String> {
    let ops = build_ops(old_lines, new_lines);
    if ops.iter().all(|op| matches!(op, DiffOp::Equal(_))) {
        return Vec::new();
    }
    let change_indices: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter_map(|(idx, op)| {
            if matches!(op, DiffOp::Equal(_)) {
                None
            } else {
                Some(idx)
            }
        })
        .collect();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for idx in change_indices {
        let start = idx.saturating_sub(3);
        let end = (idx + 4).min(ops.len());
        if let Some(last) = ranges.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
            continue;
        }
        ranges.push((start, end));
    }

    let mut out = vec![format!("--- {old_label}"), format!("+++ {new_label}")];
    for (start, end) in ranges {
        let old_before = ops[..start]
            .iter()
            .filter(|op| matches!(op, DiffOp::Equal(_) | DiffOp::Delete(_)))
            .count();
        let new_before = ops[..start]
            .iter()
            .filter(|op| matches!(op, DiffOp::Equal(_) | DiffOp::Insert(_)))
            .count();
        let old_count = ops[start..end]
            .iter()
            .filter(|op| matches!(op, DiffOp::Equal(_) | DiffOp::Delete(_)))
            .count();
        let new_count = ops[start..end]
            .iter()
            .filter(|op| matches!(op, DiffOp::Equal(_) | DiffOp::Insert(_)))
            .count();
        let old_start = if old_count == 0 {
            old_before
        } else {
            old_before + 1
        };
        let new_start = if new_count == 0 {
            new_before
        } else {
            new_before + 1
        };
        out.push(format!(
            "@@ -{old_start},{old_count} +{new_start},{new_count} @@"
        ));
        for op in &ops[start..end] {
            match op {
                DiffOp::Equal(line) => out.push(format!(" {line}")),
                DiffOp::Delete(line) => out.push(format!("-{line}")),
                DiffOp::Insert(line) => out.push(format!("+{line}")),
            }
        }
    }
    out
}

fn build_ops(old_lines: &[String], new_lines: &[String]) -> Vec<DiffOp> {
    let mut prefix = 0;
    while prefix < old_lines.len()
        && prefix < new_lines.len()
        && old_lines[prefix] == new_lines[prefix]
    {
        prefix += 1;
    }
    let mut old_end = old_lines.len();
    let mut new_end = new_lines.len();
    while old_end > prefix && new_end > prefix && old_lines[old_end - 1] == new_lines[new_end - 1] {
        old_end -= 1;
        new_end -= 1;
    }
    let old_mid = &old_lines[prefix..old_end];
    let new_mid = &new_lines[prefix..new_end];
    let mut ops: Vec<DiffOp> = Vec::new();
    for line in &old_lines[..prefix] {
        ops.push(DiffOp::Equal(line.clone()));
    }
    let n = old_mid.len();
    let m = new_mid.len();
    if n == 0 {
        for line in new_mid {
            ops.push(DiffOp::Insert(line.clone()));
        }
    } else if m == 0 {
        for line in old_mid {
            ops.push(DiffOp::Delete(line.clone()));
        }
    } else if n.saturating_mul(m) <= 4_000_000 {
        let cols = m + 1;
        let mut table = vec![0u32; (n + 1) * cols];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                table[i * cols + j] = if old_mid[i] == new_mid[j] {
                    table[(i + 1) * cols + (j + 1)] + 1
                } else {
                    table[(i + 1) * cols + j].max(table[i * cols + (j + 1)])
                };
            }
        }
        let mut i = 0;
        let mut j = 0;
        while i < n && j < m {
            if old_mid[i] == new_mid[j] {
                ops.push(DiffOp::Equal(old_mid[i].clone()));
                i += 1;
                j += 1;
            } else if table[(i + 1) * cols + j] >= table[i * cols + (j + 1)] {
                ops.push(DiffOp::Delete(old_mid[i].clone()));
                i += 1;
            } else {
                ops.push(DiffOp::Insert(new_mid[j].clone()));
                j += 1;
            }
        }
        while i < n {
            ops.push(DiffOp::Delete(old_mid[i].clone()));
            i += 1;
        }
        while j < m {
            ops.push(DiffOp::Insert(new_mid[j].clone()));
            j += 1;
        }
    } else {
        for line in old_mid {
            ops.push(DiffOp::Delete(line.clone()));
        }
        for line in new_mid {
            ops.push(DiffOp::Insert(line.clone()));
        }
    }
    for line in &old_lines[old_end..] {
        ops.push(DiffOp::Equal(line.clone()));
    }
    ops
}
