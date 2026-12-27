use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::process::Command;

use crate::frontmatter::{ParsedDoc, parse_document};

#[derive(Debug, Clone)]
pub struct GitOutput {
    pub success: bool,
    pub stdout: Vec<u8>,
}

pub fn run_git(root: &Path, args: &[&str]) -> Option<GitOutput> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("LC_ALL", "C")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .output()
        .ok()?;
    Some(GitOutput {
        success: output.status.success(),
        stdout: output.stdout,
    })
}

pub fn is_git_repository(root: &Path) -> bool {
    run_git(root, &["rev-parse", "--is-inside-work-tree"])
        .filter(|out| out.success)
        .map(|out| String::from_utf8_lossy(&out.stdout).trim() == "true")
        .unwrap_or(false)
}

pub fn is_tracked(root: &Path, rel: &str) -> bool {
    run_git(root, &["ls-files", "--error-unmatch", "--", rel])
        .map(|out| out.success)
        .unwrap_or(false)
}

#[derive(Debug, Clone)]
pub enum BaseOutcome {
    Base { commit: String },
    Untracked,
    Unavailable(String),
}

pub fn resolve_code_hash_base(root: &Path, rel: &str, doc: &ParsedDoc) -> BaseOutcome {
    if !is_git_repository(root) {
        return BaseOutcome::Unavailable("repository has no Git history".to_string());
    }
    if !is_tracked(root, rel) {
        return BaseOutcome::Untracked;
    }
    let Some(line) = doc.code_hash_line() else {
        return BaseOutcome::Unavailable("document has no code_hash to blame".to_string());
    };
    let line_arg = line.to_string();
    let range = format!("{line_arg},{line_arg}");
    let blame = match run_git(root, &["blame", "-L", &range, "--porcelain", "--", rel]) {
        Some(out) if out.success => out,
        _ => return BaseOutcome::Unavailable("git blame failed for code_hash".to_string()),
    };
    let Some(sha) = parse_blame_sha(&blame.stdout) else {
        return BaseOutcome::Unavailable("git blame returned no commit".to_string());
    };
    if sha.bytes().all(|b| b == b'0') {
        // The code_hash line is uncommitted. Blame HEAD for the previous committed line.
        let head_blob = match get_blob_at(root, "HEAD", rel) {
            Some(bytes) => bytes,
            None => {
                return BaseOutcome::Unavailable("no committed code_hash in HEAD".to_string());
            }
        };
        let head_doc = parse_document(head_blob);
        let Some(head_line) = head_doc.code_hash_line() else {
            return BaseOutcome::Unavailable("no committed code_hash in HEAD".to_string());
        };
        let hl = head_line.to_string();
        let head_range = format!("{hl},{hl}");
        let head_blame = match run_git(
            root,
            &["blame", "-L", &head_range, "--porcelain", "HEAD", "--", rel],
        ) {
            Some(out) if out.success => out,
            _ => {
                return BaseOutcome::Unavailable("cannot blame HEAD code_hash line".to_string());
            }
        };
        let Some(head_sha) = parse_blame_sha(&head_blame.stdout) else {
            return BaseOutcome::Unavailable("HEAD blame returned no commit".to_string());
        };
        if head_sha.bytes().all(|b| b == b'0') {
            return BaseOutcome::Unavailable("HEAD code_hash line is not committed".to_string());
        }
        if !commit_exists(root, &head_sha) {
            return BaseOutcome::Unavailable(format!("base commit {head_sha} is unavailable"));
        }
        if is_shallow_boundary(root, &head_sha) {
            return BaseOutcome::Unavailable(format!(
                "base commit {head_sha} is unavailable in a shallow clone"
            ));
        }
        return BaseOutcome::Base { commit: head_sha };
    }
    if !commit_exists(root, &sha) {
        return BaseOutcome::Unavailable(format!("base commit {sha} is unavailable"));
    }
    if is_shallow_boundary(root, &sha) {
        return BaseOutcome::Unavailable(format!(
            "base commit {sha} is unavailable in a shallow clone"
        ));
    }
    BaseOutcome::Base { commit: sha }
}

fn is_shallow_boundary(root: &Path, sha: &str) -> bool {
    let Some(out) = run_git(root, &["rev-parse", "--is-shallow-repository"]) else {
        return false;
    };
    if !out.success || String::from_utf8_lossy(&out.stdout).trim() != "true" {
        return false;
    }
    let Some(path_out) = run_git(root, &["rev-parse", "--git-path", "shallow"]) else {
        return false;
    };
    if !path_out.success {
        return false;
    }
    let path_str = String::from_utf8_lossy(&path_out.stdout).trim().to_string();
    let path = Path::new(&path_str);
    let full = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    let Ok(contents) = fs::read_to_string(full) else {
        return false;
    };
    contents.lines().any(|line| line.trim() == sha)
}

fn parse_blame_sha(stdout: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(stdout);
    let first = text.lines().next()?;
    let sha = first.split_whitespace().next()?;
    if sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(sha.to_string())
    } else {
        None
    }
}

pub fn commit_exists(root: &Path, commit: &str) -> bool {
    let spec = format!("{commit}^{{commit}}");
    run_git(root, &["cat-file", "-e", &spec])
        .map(|out| out.success)
        .unwrap_or(false)
}

pub fn get_blob_at(root: &Path, commit: &str, rel: &str) -> Option<Vec<u8>> {
    let spec = format!("{commit}:{rel}");
    let out = run_git(root, &["cat-file", "blob", &spec])?;
    if out.success { Some(out.stdout) } else { None }
}

pub fn untracked_files(root: &Path) -> HashSet<String> {
    let mut result = HashSet::new();
    let Some(out) = run_git(root, &["ls-files", "--others", "-z"]) else {
        return result;
    };
    if !out.success {
        return result;
    }
    for raw in out.stdout.split(|b| *b == 0) {
        if raw.is_empty() {
            continue;
        }
        let rel = String::from_utf8_lossy(raw).to_string();
        let full = root.join(&rel);
        if fs::symlink_metadata(&full)
            .map(|m| m.file_type().is_file())
            .unwrap_or(false)
        {
            result.insert(rel);
        } else if let Ok(canon) = fs::canonicalize(&full)
            && canon.starts_with(root)
            && canon.is_file()
        {
            result.insert(rel);
        }
    }
    result
}

#[derive(Debug, Clone)]
pub enum GitChange {
    Added(String),
    Modified(String),
    Deleted(String),
    Renamed(String, String),
}

pub fn diff_changes_from_base(root: &Path, base: &str) -> Option<Vec<GitChange>> {
    let out = run_git(
        root,
        &["diff", "--name-status", "-z", "--find-renames", base, "--"],
    )?;
    if !out.success {
        return None;
    }
    let parts: Vec<&[u8]> = out.stdout.split(|b| *b == 0).collect();
    let mut changes = Vec::new();
    let mut idx = 0;
    while idx < parts.len() {
        let status_raw = parts[idx];
        if status_raw.is_empty() {
            idx += 1;
            continue;
        }
        let status = String::from_utf8_lossy(status_raw).to_string();
        idx += 1;
        if idx >= parts.len() {
            break;
        }
        let first = String::from_utf8_lossy(parts[idx]).to_string();
        idx += 1;
        let kind = status.chars().next().unwrap_or('M');
        match kind {
            'R' | 'C' => {
                if idx >= parts.len() {
                    break;
                }
                let second = String::from_utf8_lossy(parts[idx]).to_string();
                idx += 1;
                if kind == 'R' {
                    changes.push(GitChange::Renamed(first, second));
                } else {
                    changes.push(GitChange::Added(second));
                }
            }
            'A' => changes.push(GitChange::Added(first)),
            'D' => changes.push(GitChange::Deleted(first)),
            'M' | 'T' | 'U' => changes.push(GitChange::Modified(first)),
            _ => changes.push(GitChange::Modified(first)),
        }
    }
    Some(changes)
}
