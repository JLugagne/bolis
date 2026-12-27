use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::error::{Result, escape, io};

/// True when a repo-relative path contains a `.git` path component.
pub fn has_git_component(rel: &str) -> bool {
    rel.split('/').any(|part| part == ".git")
}

pub fn path_to_rel(path: &Path) -> String {
    let mut out = String::new();
    for (idx, comp) in path.components().enumerate() {
        if let Component::Normal(part) = comp {
            if idx > 0 {
                out.push('/');
            }
            out.push_str(&part.to_string_lossy());
        }
    }
    out
}

pub fn canonical_root(input: &Path) -> Result<PathBuf> {
    let abs = if input.is_absolute() {
        input.to_path_buf()
    } else {
        std::env::current_dir()?.join(input)
    };
    let canon = fs::canonicalize(&abs).map_err(|e| {
        io(format!(
            "cannot resolve repository root {}: {e}",
            abs.display()
        ))
    })?;
    if !canon.is_dir() {
        return Err(io(format!(
            "repository root is not a directory: {}",
            canon.display()
        )));
    }
    Ok(canon)
}

/// Find the repository root by inspecting the current directory and its parents.
pub fn discover_root() -> Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    let mut current = Some(cwd.as_path());
    while let Some(dir) = current {
        if dir.join(".git").exists() || dir.join(".bolis.yml").exists() {
            return canonical_root(dir);
        }
        current = dir.parent();
    }
    canonical_root(&cwd)
}

/// Resolve an existing path and verify that its canonical location stays inside root.
pub fn resolve_existing_inside(root: &Path, candidate: &Path) -> Result<PathBuf> {
    let full = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    };
    let canon = fs::canonicalize(&full).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            io(format!("path does not exist: {}", candidate.display()))
        } else {
            io(format!("cannot resolve path {}: {e}", candidate.display()))
        }
    })?;
    if !canon.starts_with(root) {
        return Err(escape(format!(
            "path escapes repository root: {}",
            candidate.display()
        )));
    }
    Ok(canon)
}

/// Resolve a relative path for writing. Existing target and existing ancestors must stay inside root.
pub fn resolve_write_inside(root: &Path, candidate: &Path) -> Result<PathBuf> {
    let full = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    };
    if full.exists() {
        let canon = fs::canonicalize(&full)?;
        if !canon.starts_with(root) {
            return Err(escape(format!(
                "path escapes repository root: {}",
                candidate.display()
            )));
        }
        return Ok(canon);
    }
    // Resolve the nearest existing ancestor and append the remaining components.
    let mut tail = Vec::new();
    let mut current = full.as_path();
    loop {
        if current.exists() {
            let canon = fs::canonicalize(current)?;
            if !canon.starts_with(root) {
                return Err(escape(format!(
                    "path escapes repository root: {}",
                    candidate.display()
                )));
            }
            let mut result = canon;
            for part in tail.iter().rev() {
                result.push(part);
            }
            return Ok(result);
        }
        let Some(name) = current.file_name() else {
            return Err(escape(format!(
                "path escapes repository root: {}",
                candidate.display()
            )));
        };
        tail.push(name.to_os_string());
        let Some(parent) = current.parent() else {
            return Err(escape(format!(
                "path escapes repository root: {}",
                candidate.display()
            )));
        };
        current = parent;
    }
}

#[derive(Debug, Clone)]
pub struct RepoFile {
    pub rel: String,
    /// Canonical absolute path of the regular file target.
    pub canonical: PathBuf,
}

#[derive(Debug, Default)]
pub struct WalkResult {
    pub files: Vec<RepoFile>,
    pub escaped_symlinks: Vec<String>,
}

/// Recursively collect regular files under the repository root.
/// Symlinks are followed only when they resolve inside the canonical root.
/// Cyclic symlinks terminate because visited canonical directories are tracked.
pub fn walk_repo(root: &Path, max_depth: usize) -> Result<WalkResult> {
    let mut result = WalkResult::default();
    let mut visited = HashSet::new();
    visited.insert(root.to_path_buf());
    let mut stack = vec![(root.to_path_buf(), String::new(), 0usize)];

    while let Some((dir, rel_dir, depth)) = stack.pop() {
        let read_dir = fs::read_dir(&dir)
            .map_err(|e| io(format!("cannot read directory {}: {e}", dir.display())))?;
        let mut entries: Vec<_> = read_dir
            .collect::<std::result::Result<Vec<_>, _>>()
            .map_err(|e| io(format!("cannot read directory {}: {e}", dir.display())))?;
        entries.sort_by_key(|entry| entry.file_name());

        // Reverse so stack pop visits entries in sorted order.
        for entry in entries.into_iter().rev() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name == ".git" {
                continue;
            }
            let child_depth = depth + 1;
            if child_depth > max_depth {
                return Err(crate::error::bound(format!(
                    "directory traversal exceeds max_depth {} at {}",
                    max_depth,
                    if rel_dir.is_empty() {
                        name.clone()
                    } else {
                        format!("{rel_dir}/{name}")
                    }
                )));
            }
            let rel = if rel_dir.is_empty() {
                name.clone()
            } else {
                format!("{rel_dir}/{name}")
            };
            let logical = entry.path();
            let file_type = entry
                .file_type()
                .map_err(|e| io(format!("cannot stat {}: {e}", logical.display())))?;

            if file_type.is_symlink() {
                let Ok(canon) = fs::canonicalize(&logical) else {
                    // Broken symlink: treat as excluded path.
                    continue;
                };
                if !canon.starts_with(root) {
                    result.escaped_symlinks.push(rel);
                    continue;
                }
                if canon.is_dir() {
                    if visited.insert(canon.clone()) {
                        stack.push((canon, rel, child_depth));
                    }
                } else if canon.is_file() {
                    result.files.push(RepoFile {
                        rel,
                        canonical: canon,
                    });
                }
                continue;
            }

            if file_type.is_dir() {
                let canon = fs::canonicalize(&logical)
                    .map_err(|e| io(format!("cannot resolve {}: {e}", logical.display())))?;
                if !canon.starts_with(root) {
                    result.escaped_symlinks.push(rel);
                    continue;
                }
                if visited.insert(canon.clone()) {
                    stack.push((canon, rel, child_depth));
                }
            } else if file_type.is_file() {
                let canon = fs::canonicalize(&logical)
                    .map_err(|e| io(format!("cannot resolve {}: {e}", logical.display())))?;
                if !canon.starts_with(root) {
                    result.escaped_symlinks.push(rel);
                    continue;
                }
                result.files.push(RepoFile {
                    rel,
                    canonical: canon,
                });
            }
        }
    }

    result
        .files
        .sort_by(|a, b| a.rel.as_bytes().cmp(b.rel.as_bytes()));
    result.files.dedup_by(|a, b| a.rel == b.rel);
    result.escaped_symlinks.sort();
    result.escaped_symlinks.dedup();
    Ok(result)
}
