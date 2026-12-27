mod common;

use std::fs;

use common::{bolis, git, init_git, json, write, write_bytes};
use tempfile::TempDir;

#[test]
fn diff_surface_full_diff_deletes_renames_and_truncation() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    write(root, "src/keep.go", "package s\nfunc Keep() {}\n");
    write(root, "src/remove.go", "package s\nfunc Remove() {}\n");
    write(
        root,
        "src/old.go",
        "package s\n\nconst Version = 1\nconst Label = \"x\"\nfunc Moved() {}\n",
    );
    write(root, "other/outside.go", "package o\nfunc Out() {}\n");
    write(
        root,
        "docs/project/api.md",
        "---\nwatches:\n  - \"src/**\"\nhash_mode: surface\n---\n# API\n",
    );

    init_git(root);
    assert_eq!(
        bolis(root, &["stamp", "docs/project/api.md"]).status.code(),
        Some(0)
    );
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);

    // Internal-only body edit in keep.go (ignored in surface mode, shown in --full-diff).
    write(
        root,
        "src/keep.go",
        "package s\nfunc Keep() { println(1) }\n",
    );
    // Delete remove.go.
    fs::remove_file(root.join("src/remove.go")).unwrap();
    // Rename old.go -> renamed.go inside scope and change signature.
    fs::remove_file(root.join("src/old.go")).unwrap();
    write(
        root,
        "src/renamed.go",
        "package s\n\nconst Version = 1\nconst Label = \"x\"\nfunc Moved(v int) {}\n",
    );
    // Move outside.go -> src/moved_in.go (out-of-scope -> in-scope = Added).
    fs::remove_file(root.join("other/outside.go")).unwrap();
    write(root, "src/moved_in.go", "package o\nfunc Out() {}\n");
    git(root, &["add", "-A"]);

    // Surface diff hides internal-only edit in keep.go, reports deleted + renamed + added.
    let out = bolis(root, &["diff", "docs/project/api.md", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    let doc = &value["documents"][0];
    assert_eq!(doc["fallback"], false);
    assert!(doc["files"]["modified"].as_array().unwrap().is_empty());
    assert_eq!(doc["files"]["deleted"][0], "src/remove.go");
    assert_eq!(doc["files"]["added"][0], "src/moved_in.go");
    assert_eq!(doc["files"]["renamed"][0]["from"], "src/old.go");
    assert_eq!(doc["files"]["renamed"][0]["to"], "src/renamed.go");

    // --full-diff includes the body-only edit in src/keep.go.
    let out_full = bolis(
        root,
        &[
            "diff",
            "docs/project/api.md",
            "--full-diff",
            "--format",
            "json",
        ],
    );
    assert_eq!(out_full.status.code(), Some(0));
    let doc_full = &json(&out_full)["documents"][0];
    assert_eq!(doc_full["files"]["modified"][0], "src/keep.go");

    // Text mode with --max-lines truncates cleanly.
    let out_trunc = bolis(root, &["diff", "docs/project/api.md", "--max-lines", "2"]);
    assert_eq!(out_trunc.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out_trunc.stdout).contains("truncated"));
}

#[test]
fn diff_raw_and_paths_modes_and_uncommitted_code_hash_blame() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    write(root, "cfg/app.toml", "port = 8080\n");
    write_bytes(root, "cfg/blob.bin", &[0, 1, 2, 3]);
    write(root, "tree/a.txt", "a\n");
    write(root, "tree/b.txt", "b\n");
    write(
        root,
        "docs/project/raw.md",
        "---\nwatches:\n  - \"cfg/**\"\nhash_mode: raw\n---\n# Raw\n",
    );
    write(
        root,
        "docs/project/paths.md",
        "---\nwatches:\n  - \"tree/**\"\nhash_mode: paths\n---\n# Paths\n",
    );

    init_git(root);
    assert_eq!(
        bolis(
            root,
            &["stamp", "docs/project/raw.md", "docs/project/paths.md"]
        )
        .status
        .code(),
        Some(0)
    );
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);

    // Modify text + binary in cfg/; modify + add + delete in tree/.
    write(root, "cfg/app.toml", "port = 9090\n");
    write_bytes(root, "cfg/blob.bin", &[0, 1, 2, 9]);
    write(root, "tree/a.txt", "changed content only\n");
    fs::remove_file(root.join("tree/b.txt")).unwrap();
    write(root, "tree/c.txt", "c\n");

    // Multi-doc text diff prints `# <doc>` headers for both documents.
    let out = bolis(root, &["diff"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("# docs/project/paths.md"), "{stdout}");
    assert!(stdout.contains("# docs/project/raw.md"), "{stdout}");
    assert!(stdout.contains("Binary files"), "{stdout}");
    assert!(stdout.contains("port = 9090"), "{stdout}");
    assert!(stdout.contains("tree/c.txt"), "{stdout}");
    assert!(stdout.contains("tree/b.txt"), "{stdout}");

    // Paths mode ignores content-only modification of tree/a.txt.
    let out_paths = bolis(root, &["diff", "docs/project/paths.md", "--format", "json"]);
    assert_eq!(out_paths.status.code(), Some(0));
    let doc_paths = &json(&out_paths)["documents"][0];
    assert!(
        doc_paths["files"]["modified"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(doc_paths["files"]["added"][0], "tree/c.txt");
    assert_eq!(doc_paths["files"]["deleted"][0], "tree/b.txt");

    // Re-stamp raw.md without committing -> code_hash line is uncommitted,
    // so diff blames HEAD to recover the base commit cleanly.
    assert_eq!(
        bolis(root, &["stamp", "docs/project/raw.md"]).status.code(),
        Some(0)
    );
    let out_uncommitted = bolis(root, &["diff", "docs/project/raw.md", "--format", "json"]);
    assert_eq!(out_uncommitted.status.code(), Some(0));
    assert_eq!(json(&out_uncommitted)["documents"][0]["fallback"], false);

    // Untracked managed document in Git falls back cleanly.
    write(
        root,
        "docs/project/new_doc.md",
        "---\nwatches:\n  - \"cfg/**\"\nhash_mode: raw\n---\n# New\n",
    );
    assert_eq!(
        bolis(root, &["stamp", "docs/project/new_doc.md"])
            .status
            .code(),
        Some(0)
    );
    let out_untracked = bolis(
        root,
        &["diff", "docs/project/new_doc.md", "--format", "json"],
    );
    assert_eq!(out_untracked.status.code(), Some(0));
    assert_eq!(json(&out_untracked)["documents"][0]["fallback"], true);

    // Unmanaged doc rejected by diff with exit 1.
    write(root, "docs/project/unmanaged.md", "# Plain\n");
    assert_eq!(
        bolis(root, &["diff", "docs/project/unmanaged.md"])
            .status
            .code(),
        Some(1)
    );
}
