use std::fs;
use std::path::Path;

use serde_json::json;

use crate::cli::{OutputFormat, write_stdout, writeln_stdout};
use crate::config::Config;
use crate::error::{Result, io};
use crate::frontmatter::{parse_document, set_code_hash};
use crate::fsutil::{resolve_write_inside, walk_repo};
use crate::hash::compute_document_hash;

pub fn run(format: OutputFormat, config: &Config, force: bool) -> Result<i32> {
    let config_file = config.root.join(".bolis.yml");
    let config_existed = config_file.exists();
    let mut config_written = false;
    if !config_existed || force {
        let content = default_config(&config.docs_dir);
        fs::write(&config_file, content)
            .map_err(|e| io(format!("cannot write {}: {e}", config_file.display())))?;
        config_written = true;
    }

    let docs_dir_abs = resolve_write_inside(&config.root, Path::new(&config.docs_dir))?;
    fs::create_dir_all(&docs_dir_abs)
        .map_err(|e| io(format!("cannot create {}: {e}", docs_dir_abs.display())))?;
    let docs_canon = fs::canonicalize(&docs_dir_abs)
        .map_err(|e| io(format!("cannot resolve {}: {e}", docs_dir_abs.display())))?;
    if !docs_canon.starts_with(&config.root) {
        return Err(crate::error::escape(format!(
            "docs_dir escapes repository root: {}",
            config.docs_dir
        )));
    }

    let index_path = docs_canon.join("INDEX.md");
    let index_existed = index_path.exists();
    let mut index_written = false;
    if !index_existed || force {
        let starter = starter_index();
        fs::write(&index_path, &starter)
            .map_err(|e| io(format!("cannot write {}: {e}", index_path.display())))?;
        let rel = index_path
            .strip_prefix(&config.root)
            .map(crate::fsutil::path_to_rel)
            .map_err(|_| crate::error::escape("INDEX.md escapes repository root"))?;
        let walk = walk_repo(&config.root, config.max_depth)?;
        let watches = vec!["**".to_string()];
        let outcome = compute_document_hash(
            config,
            &rel,
            &watches,
            &[],
            crate::config::HashMode::Paths,
            &walk.files,
        )?;
        if let Some(hash) = outcome.hash {
            let bytes = fs::read(&index_path)
                .map_err(|e| io(format!("cannot read {}: {e}", index_path.display())))?;
            let parsed = parse_document(bytes);
            let updated = set_code_hash(&parsed, &hash)
                .map_err(|e| crate::error::io(format!("cannot stamp INDEX.md: {e}")))?;
            fs::write(&index_path, updated)
                .map_err(|e| io(format!("cannot write {}: {e}", index_path.display())))?;
        }
        index_written = true;
    }

    match format {
        OutputFormat::Json => {
            let value = json!({
                "ok": true,
                "config_path": ".bolis.yml",
                "config_written": config_written,
                "docs_dir": config.docs_dir,
                "index_path": index_path.strip_prefix(&config.root).map(crate::fsutil::path_to_rel).unwrap_or_else(|_| "INDEX.md".to_string()),
                "index_written": index_written,
            });
            let encoded = serde_json::to_string(&value).map_err(|e| io(e.to_string()))?;
            writeln_stdout(&encoded)?;
        }
        OutputFormat::Text | OutputFormat::Md => {
            use std::fmt::Write as _;
            let mut buf = String::new();
            if config_written {
                let _ = writeln!(buf, "wrote .bolis.yml");
            }
            if index_written {
                let _ = writeln!(
                    buf,
                    "wrote {}",
                    index_path
                        .strip_prefix(&config.root)
                        .map(crate::fsutil::path_to_rel)
                        .unwrap_or_else(|_| "INDEX.md".to_string())
                );
            }
            if !config_written && !index_written {
                let _ = writeln!(buf, "init: nothing to do");
            }
            write_stdout(&buf)?;
        }
    }
    Ok(0)
}

fn default_config(docs_dir: &str) -> String {
    format!(
        "version: 1\ndocs_dir: {docs_dir}\ndefault_hash_mode: surface\nmax_file_bytes: 1048576\nmax_depth: 64\nmax_watched_files: 50000\ncheck_references: true\n"
    )
}

fn starter_index() -> String {
    "---\nwatches:\n  - \"**\"\nhash_mode: paths\n---\n# Project index\n\nStarter discovery document managed by bolis.\n".to_string()
}
