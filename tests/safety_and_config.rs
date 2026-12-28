mod common;

use std::fs;

use common::{bolis, json, write};
use tempfile::TempDir;

#[test]
fn init_scaffolds_idempotently_and_respects_force() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(root, "src/main.rs", "pub fn main() {}\n");

    // Initial run (JSON)
    let out = bolis(root, &["init", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(value["config_written"], true);
    assert_eq!(value["index_written"], true);
    assert!(root.join(".bolis.yml").exists());
    assert!(root.join("docs/project/INDEX.md").exists());

    // Generated docs pass check immediately.
    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json(&out)["ok"], true);

    // Second run without --force is a no-op and preserves custom content.
    write(root, "docs/project/INDEX.md", "# Custom\n");
    let out = bolis(root, &["init"]);
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("nothing to do"));
    assert_eq!(
        fs::read_to_string(root.join("docs/project/INDEX.md")).unwrap(),
        "# Custom\n"
    );

    // --force overwrites both files.
    let out = bolis(root, &["init", "--force"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("wrote .bolis.yml"));
    assert!(stdout.contains("wrote docs/project/INDEX.md"));
    assert!(
        fs::read_to_string(root.join("docs/project/INDEX.md"))
            .unwrap()
            .contains("code_hash: sha256:")
    );
}

#[test]
fn config_validation_external_config_and_bolisignore() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    // Unsupported version -> exit 2.
    write(root, ".bolis.yml", "version: 2\n");
    assert_eq!(bolis(root, &["check"]).status.code(), Some(2));

    // Unknown field -> exit 2.
    write(root, ".bolis.yml", "version: 1\nunknown_key: true\n");
    assert_eq!(bolis(root, &["check"]).status.code(), Some(2));

    // Zero resource bounds -> exit 2.
    for bad in [
        "version: 1\nmax_file_bytes: 0\n",
        "version: 1\nmax_depth: 0\n",
        "version: 1\nmax_watched_files: 0\n",
        "version: 1\ndocs_dir: \"../outside\"\n",
        "version: 1\ndocs_dir: \"/tmp/outside\"\n",
        "version: 1\ndocs_dir: \"\"\n",
    ] {
        write(root, ".bolis.yml", bad);
        assert_eq!(
            bolis(root, &["check"]).status.code(),
            Some(2),
            "expected exit 2 for config: {bad}"
        );
    }

    // Valid config with .bolisignore + per-doc negation re-include.
    write(root, ".bolis.yml", "version: 1\ncheck_references: false\n");
    write(root, ".bolisignore", "# comment\n\nsrc/ignored.go\n");
    write(root, "src/keep.go", "package s\npub\n");
    write(root, "src/ignored.go", "package s\nfunc X() {}\n");
    write(
        root,
        "docs/project/doc.md",
        "---\nwatches:\n  - \"src/**\"\nignore:\n  - \"!src/ignored.go\"\n---\n# Doc\nBroken ref `missing/file.go` ignored because check_references is false.\n",
    );

    assert_eq!(
        bolis(root, &["stamp", "docs/project/doc.md"]).status.code(),
        Some(0)
    );
    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(value["docs"][0]["matched_files"], 2);
    assert!(
        value["docs"][0]["broken_refs"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Explicit --config outside repo root + --root flag.
    let ext_dir = TempDir::new().unwrap();
    let ext_cfg = ext_dir.path().join("custom.yml");
    fs::write(&ext_cfg, "version: 1\ncheck_references: true\n").unwrap();
    let out = bolis(
        ext_dir.path(),
        &[
            "--root",
            root.to_str().unwrap(),
            "--config",
            ext_cfg.to_str().unwrap(),
            "check",
            "--format",
            "json",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        json(&out)["docs"][0]["broken_refs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // --root pointing to a file -> exit 2.
    let file_path = root.join("src/ignored.go");
    assert_eq!(
        bolis(root, &["--root", file_path.to_str().unwrap(), "check"])
            .status
            .code(),
        Some(2)
    );
}

#[test]
fn gitignore_applies_as_global_ignore_layer() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    write(
        root,
        ".gitignore",
        "# comment\n\ntarget/\n*.gen.rs\n!src/keep.gen.rs\n",
    );
    write(root, "src/keep.rs", "pub fn keep() {}\n");
    write(root, "src/keep.gen.rs", "pub fn keep_gen() {}\n");
    write(root, "src/skip.gen.rs", "pub fn skip_gen() {}\n");
    write(root, "target/debug/out.rs", "pub fn out() {}\n");
    write(
        root,
        "docs/project/doc.md",
        "---\nwatches:\n  - \"src/**\"\n  - \"target/**\"\n---\n# Doc\n",
    );

    assert_eq!(
        bolis(root, &["stamp", "docs/project/doc.md"]).status.code(),
        Some(0)
    );
    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(value["docs"][0]["matched_files"], 2);

    // Ignored file edits do not make the document stale.
    write(root, "src/skip.gen.rs", "pub fn skip_gen_v2() {}\n");
    write(root, "target/debug/out.rs", "pub fn out_v2() {}\n");
    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json(&out)["ok"], true);

    // Non-ignored file edits still make the document stale.
    write(root, "src/keep.rs", "pub fn keep_v2() {}\n");
    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json(&out)["docs"][0]["status"], "stale");

    // Per-document negation re-includes a .gitignore-excluded file.
    write(
        root,
        "docs/project/doc.md",
        "---\nwatches:\n  - \"src/**\"\nignore:\n  - \"!src/skip.gen.rs\"\n---\n# Doc\n",
    );
    assert_eq!(
        bolis(root, &["stamp", "docs/project/doc.md"]).status.code(),
        Some(0)
    );
    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json(&out)["docs"][0]["matched_files"], 3);

    // .bolisignore comes after .gitignore and can also re-include an excluded path.
    write(root, ".bolisignore", "!src/skip.gen.rs\n");
    write(
        root,
        "docs/project/doc.md",
        "---\nwatches:\n  - \"src/**\"\n---\n# Doc\n",
    );
    assert_eq!(
        bolis(root, &["stamp", "docs/project/doc.md"]).status.code(),
        Some(0)
    );
    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json(&out)["docs"][0]["matched_files"], 3);

    // skeleton honors global ignore patterns including .gitignore unless --no-ignore is passed.
    write(root, ".bolisignore", "");
    let out = bolis(
        root,
        &["skeleton", "src", "--paths-only", "--format", "json"],
    );
    let paths = json(&out)["paths"].clone();
    assert!(paths.as_array().unwrap().contains(&"src/keep.rs".into()));
    assert!(
        !paths
            .as_array()
            .unwrap()
            .contains(&"src/skip.gen.rs".into())
    );
    let out = bolis(
        root,
        &[
            "skeleton",
            "src",
            "--paths-only",
            "--no-ignore",
            "--format",
            "json",
        ],
    );
    let paths = json(&out)["paths"].clone();
    assert!(
        paths
            .as_array()
            .unwrap()
            .contains(&"src/skip.gen.rs".into())
    );
}

#[test]
#[cfg(unix)]
fn gitignore_symlink_escape_is_rejected() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new().unwrap();
    let outside = TempDir::new().unwrap();
    write(outside.path(), "ignore.txt", "secret/\n");
    symlink(
        outside.path().join("ignore.txt"),
        temp.path().join(".gitignore"),
    )
    .unwrap();

    assert_eq!(bolis(temp.path(), &["check"]).status.code(), Some(2));
}

#[test]
fn resource_bounds_max_depth_and_max_watched_files() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(root, ".bolis.yml", "version: 1\nmax_depth: 2\n");
    write(root, "a/b/c/deep.go", "package c\n");
    write(
        root,
        "docs/project/d.md",
        "---\nwatches:\n  - \"a/**\"\n---\n# Deep\n",
    );
    let out = bolis(root, &["check"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("max_depth"));

    // Exceeding max_watched_files -> exit 2.
    write(root, ".bolis.yml", "version: 1\nmax_watched_files: 1\n");
    write(root, "src/one.go", "package s\nfunc One() {}\n");
    write(root, "src/two.go", "package s\nfunc Two() {}\n");
    write(
        root,
        "docs/project/d.md",
        "---\nwatches:\n  - \"src/**\"\n---\n# Many\n",
    );
    let out = bolis(root, &["check"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("max_watched_files"));
}

#[test]
#[cfg(unix)]
fn symlinks_escaping_cyclic_broken_and_internal() {
    use std::os::unix::fs::symlink;

    let temp = TempDir::new().unwrap();
    let root = temp.path();
    let outside = TempDir::new().unwrap();
    fs::write(outside.path().join("secret.txt"), "top-secret\n").unwrap();

    write(root, "src/real.go", "package s\nfunc Real() {}\n");
    symlink(
        outside.path().join("secret.txt"),
        root.join("src/escape.go"),
    )
    .unwrap();
    symlink(
        root.join("src/missing_target.go"),
        root.join("src/broken.go"),
    )
    .unwrap();
    symlink(root.join("src"), root.join("src/cycle")).unwrap();
    symlink(root.join("src/real.go"), root.join("src/link_inside.go")).unwrap();

    write(
        root,
        "docs/project/doc.md",
        "---\nwatches:\n  - \"src/**\"\n---\n# Doc\n",
    );

    // Stamp succeeds despite escaping/cyclic/broken symlinks.
    assert_eq!(
        bolis(root, &["stamp", "docs/project/doc.md"]).status.code(),
        Some(0)
    );
    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["ok"], true);
    assert!(
        value["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["code"] == "symlink_escape" && w["path"] == "src/escape.go")
    );

    // Explicit escaping document path -> exit 2.
    let outside_doc = outside.path().join("secret.txt");
    assert_eq!(
        bolis(root, &["check", outside_doc.to_str().unwrap()])
            .status
            .code(),
        Some(2)
    );
    // Missing explicit doc -> exit 2.
    assert_eq!(
        bolis(root, &["check", "docs/project/nope.md"])
            .status
            .code(),
        Some(2)
    );
    // Directory passed as explicit doc -> exit 2.
    assert_eq!(
        bolis(root, &["check", "docs/project"]).status.code(),
        Some(2)
    );
}

#[test]
fn frontmatter_validation_errors_and_check_markdown_rendering() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(root, "src/a.go", "package a\nfunc A() {}\n");

    let invalid_cases = [
        (
            "docs/project/unclosed.md",
            "---\nwatches:\n  - \"src/**\"\n# no end\n",
        ),
        (
            "docs/project/bad_yaml.md",
            "---\nwatches: [unclosed\n---\n# bad\n",
        ),
        (
            "docs/project/bad_mode.md",
            "---\nwatches:\n  - \"src/**\"\nhash_mode: bogus\n---\n# bad\n",
        ),
        (
            "docs/project/empty_watches.md",
            "---\nwatches: []\n---\n# bad\n",
        ),
        (
            "docs/project/escape_watch.md",
            "---\nwatches:\n  - \"../src/**\"\n---\n# bad\n",
        ),
        (
            "docs/project/bad_hash.md",
            "---\nwatches:\n  - \"src/**\"\ncode_hash: md5:123\n---\n# bad\n",
        ),
    ];
    for (rel, content) in invalid_cases {
        write(root, rel, content);
        let out = bolis(root, &["check", rel, "--format", "json"]);
        assert_eq!(out.status.code(), Some(1), "case {rel}");
        assert_eq!(
            json(&out)["docs"][0]["status"],
            "invalid_frontmatter",
            "case {rel}"
        );
        assert_eq!(
            bolis(root, &["stamp", rel]).status.code(),
            Some(1),
            "stamp {rel}"
        );
    }

    // Unmanaged doc cannot be stamped.
    write(
        root,
        "docs/project/plain.md",
        "# Plain\nSee `missing/x.go`.\n",
    );
    assert_eq!(
        bolis(root, &["stamp", "docs/project/plain.md"])
            .status
            .code(),
        Some(1)
    );

    // Markdown output format renders heading, broken_ref, and ok: false.
    let out = bolis(root, &["check", "docs/project/plain.md", "--format", "md"]);
    assert_eq!(out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("# bolis check"));
    assert!(stdout.contains("unmanaged docs/project/plain.md"));
    assert!(stdout.contains("broken_ref line 2: missing/x.go"));
    assert!(stdout.contains("ok: false"));
}
