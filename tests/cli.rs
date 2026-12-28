use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use tempfile::TempDir;

fn bolis(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_bolis"))
        .args(args)
        .current_dir(root)
        .output()
        .expect("run bolis")
}

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

fn json(output: &Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout).expect("valid json")
}

#[test]
fn init_check_stamp_and_ignored_test_files() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(
        root,
        "src/main.go",
        "package main\nfunc Exported() {}\nfunc private() {}\n",
    );
    write(root, "src/main_test.go", "package main\nfunc TestX() {}\n");
    write(
        root,
        "docs/project/api.md",
        "---\nwatches:\n  - \"src/**\"\n---\n# API\nSee `src/main.go`.\n",
    );

    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(1));
    let value = json(&out);
    assert_eq!(value["docs"][0]["status"], "uninitialized");

    let out = bolis(root, &["stamp", "docs/project/api.md"]);
    assert_eq!(out.status.code(), Some(0));
    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(value["docs"][0]["matched_files"], 1);

    // Private body changes do not change a surface hash.
    write(
        root,
        "src/main.go",
        "package main\nfunc Exported() { println(1) }\nfunc private() { println(2) }\n",
    );
    let out = bolis(root, &["check"]);
    assert_eq!(out.status.code(), Some(0));

    // Exported signature changes make the hash stale.
    write(
        root,
        "src/main.go",
        "package main\nfunc Exported(x int) {}\n",
    );
    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(json(&out)["docs"][0]["status"], "stale");
}

#[test]
fn references_report_exact_lines_and_skip_false_positives() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(root, "internal/api/server.go", "package api\n");
    write(root, "cmd/app/main.go", "package main\n");
    write(
        root,
        "docs/project/README.md",
        "# Refs\n\nOk `internal/api/server.go`, `docs/project/`, `cmd/app/main.go:42`.\nIgnore `https://example.com/a/b`, `/api/v1/users`, `net/http`, `--foo/bar`, `internal/<ctx>/app`.\n```go\nmissing/ignored.go\n```\nBroken `missing/file.go`.\n[bad](missing.md)\n[escape](../../../etc/passwd)\n",
    );

    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(1));
    let value = json(&out);
    assert_eq!(value["docs"][0]["status"], "unmanaged");
    let refs = value["docs"][0]["broken_refs"].as_array().unwrap();
    assert_eq!(refs.len(), 3);
    assert_eq!(refs[0]["line"], 8);
    assert_eq!(refs[0]["ref"], "missing/file.go");
    assert_eq!(refs[1]["line"], 9);
    assert_eq!(refs[2]["line"], 10);
}

#[test]
fn skeleton_handles_ignores_paths_only_and_unsupported_files() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(
        root,
        ".bolis.yml",
        "version: 1\nignore:\n  - \"src/b.go\"\n",
    );
    write(root, "src/a.go", "package a\nfunc Exported() {}\n");
    write(root, "src/b.go", "package b\nfunc Hidden() {}\n");
    write(root, "package-lock.json", "{\"lockfileVersion\": 3}\n");

    let out = bolis(root, &["skeleton", "src", "--paths-only"]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "src/a.go\n");

    let out = bolis(root, &["skeleton", "src", "--no-ignore", "--paths-only"]);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "src/a.go\nsrc/b.go\n");

    let out = bolis(root, &["skeleton", "package-lock.json", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["files"].as_array().unwrap().len(), 0);
    assert_eq!(value["skipped"][0]["reason"], "unsupported");
    assert!(!String::from_utf8_lossy(&out.stdout).contains("lockfileVersion"));

    let out = bolis(root, &["skeleton", "src", "--max-lines", "1"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("truncated"));

    let out = bolis(root, &["skeleton", "nothing/**"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn stamp_preserves_crlf_comments_permissions_and_body() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(root, "src/a.go", "package a\n");
    let original = "---\r\n# keep\r\ncustom: 1\r\nwatches:\r\n  - \"src/**\"\r\n---\r\n# Body\r\n\r\nText.\r\n";
    write(root, "docs/project/doc.md", original);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            root.join("docs/project/doc.md"),
            fs::Permissions::from_mode(0o640),
        )
        .unwrap();
    }
    let out = bolis(root, &["stamp", "docs/project/doc.md"]);
    assert_eq!(out.status.code(), Some(0));
    let bytes = fs::read(root.join("docs/project/doc.md")).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains("# keep\r\ncustom: 1\r\n"));
    assert!(text.contains("code_hash: sha256:"));
    assert!(text.ends_with("---\r\n# Body\r\n\r\nText.\r\n"));
    assert!(!text.replace("\r\n", "").contains('\n'));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(root.join("docs/project/doc.md"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o640);
    }
}

#[test]
fn stamp_requires_reason_for_unchanged_body() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(root, "src/a.go", "package a\nfunc A() {}\n");
    write(
        root,
        "docs/project/doc.md",
        "---\nwatches:\n  - \"src/**\"\n---\n# Doc\n",
    );
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .expect("git");
        assert!(status.success());
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    assert_eq!(
        bolis(root, &["stamp", "docs/project/doc.md"]).status.code(),
        Some(0)
    );
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    write(root, "src/a.go", "package a\nfunc A(x int) {}\n");

    let before = fs::read(root.join("docs/project/doc.md")).unwrap();
    let out = bolis(
        root,
        &[
            "stamp",
            "docs/project/doc.md",
            "--require-reason-if-unedited",
        ],
    );
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(fs::read(root.join("docs/project/doc.md")).unwrap(), before);

    let out = bolis(
        root,
        &[
            "stamp",
            "docs/project/doc.md",
            "--require-reason-if-unedited",
            "--reason",
            "reviewed upgrade",
        ],
    );
    assert_eq!(out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out.stdout).contains("reviewed upgrade"));
    assert_ne!(fs::read(root.join("docs/project/doc.md")).unwrap(), before);
}

#[test]
fn diff_reports_watched_changes_and_falls_back_without_git() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(root, "src/a.go", "package a\nfunc A() {}\n");
    write(
        root,
        "docs/project/api.md",
        "---\nwatches:\n  - \"src/**\"\n---\n# API\n",
    );
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .expect("git");
        assert!(status.success());
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    assert_eq!(
        bolis(root, &["stamp", "docs/project/api.md"]).status.code(),
        Some(0)
    );
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    write(root, "src/a.go", "package a\nfunc A(x int) {}\n");
    write(root, "src/new.go", "package a\nfunc New() {}\n");

    let out = bolis(root, &["diff", "docs/project/api.md", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    let doc = &value["documents"][0];
    assert_eq!(doc["fallback"], false);
    assert_eq!(doc["files"]["modified"][0], "src/a.go");
    assert_eq!(doc["files"]["added"][0], "src/new.go");
    let text = doc["lines"].as_array().unwrap();
    assert!(
        text.iter()
            .any(|line| line.as_str().unwrap().contains("+func A(x int)"))
    );

    // Without git history, diff emits a warning and the current skeleton.
    let temp2 = TempDir::new().unwrap();
    let root2 = temp2.path();
    write(root2, "src/a.go", "package a\nfunc A() {}\n");
    write(
        root2,
        "docs/project/api.md",
        "---\nwatches:\n  - \"src/**\"\n---\n# API\n",
    );
    let out = bolis(root2, &["diff", "docs/project/api.md", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["documents"][0]["fallback"], true);
    assert!(!value["warnings"].as_array().unwrap().is_empty());
    assert!(
        value["documents"][0]["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap().contains("# src/a.go"))
    );
}

#[test]
fn modes_and_resource_bounds() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(root, ".bolis.yml", "version: 1\nmax_file_bytes: 5\n");
    write(root, "src/a.txt", "hello\n");
    write(
        root,
        "docs/project/paths.md",
        "---\nwatches:\n  - \"src/**\"\nhash_mode: paths\n---\n# Paths\n",
    );
    write(
        root,
        "docs/project/big.md",
        "---\nwatches:\n  - \"big.bin\"\n---\n# Big\n",
    );
    write(root, "big.bin", "too-large-file");
    assert_eq!(
        bolis(root, &["stamp", "docs/project/paths.md"])
            .status
            .code(),
        Some(0)
    );
    // Paths mode ignores content changes and max_file_bytes.
    write(root, "src/a.txt", "changed content\n");
    assert_eq!(
        bolis(root, &["check", "docs/project/paths.md"])
            .status
            .code(),
        Some(0)
    );

    let out = bolis(root, &["check", "docs/project/big.md", "--format", "json"]);
    assert_eq!(out.status.code(), Some(1));
    let value = json(&out);
    assert_eq!(value["docs"][0]["status"], "empty_watch");
    assert_eq!(value["docs"][0]["matched_files"], 0);
    assert_eq!(value["warnings"][0]["code"], "file_too_large");
}

#[test]
fn skill_installs_in_claude_and_agents_directories() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    let out = bolis(root, &["skill", "--install"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["written"], true);
    assert_eq!(value["skipped"], false);
    assert_eq!(value["paths"].as_array().unwrap().len(), 2);
    for path in [
        ".claude/skills/bolis/SKILL.md",
        ".agents/skills/bolis/SKILL.md",
    ] {
        let content = fs::read_to_string(root.join(path)).expect(path);
        assert!(content.contains("name: bolis"));
    }

    let out = bolis(root, &["skill", "--install"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["written"], false);
    assert_eq!(value["skipped"], true);
}

#[test]
fn check_warns_when_document_exceeds_90_lines() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    let lines_90 = (1..=90)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let lines_91 = (1..=91)
        .map(|i| format!("line {i}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";

    write(root, "docs/project/exact90.md", &lines_90);
    write(root, "docs/project/over90.md", &lines_91);

    let out = bolis(root, &["check", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["ok"], true);
    let warnings = value["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0]["path"], "docs/project/over90.md");
    assert_eq!(warnings[0]["code"], "doc_too_long");
    let msg = warnings[0]["message"].as_str().unwrap();
    assert!(msg.contains("91"), "expected line count in message: {msg}");
    assert!(msg.contains("90"), "expected limit in message: {msg}");
    assert!(
        msg.to_ascii_lowercase().contains("split"),
        "expected split guidance in message: {msg}"
    );

    let out_text = bolis(root, &["check", "docs/project/over90.md"]);
    assert_eq!(out_text.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out_text.stdout);
    assert!(stdout.contains("warning doc_too_long docs/project/over90.md:"));
}

#[test]
fn skill_prints_text_json_and_installs_to_custom_path_with_force() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    let out_text = bolis(root, &["skill"]);
    assert_eq!(out_text.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&out_text.stdout).contains("name: bolis"));

    let out_json = bolis(root, &["skill", "--format", "json"]);
    assert_eq!(out_json.status.code(), Some(0));
    let value = json(&out_json);
    assert_eq!(value["name"], "bolis");
    assert!(value["content"].as_str().unwrap().contains("bolis check"));

    let custom = root.join("custom-skills");
    let out_install = bolis(
        root,
        &["skill", "--install", "--path", custom.to_str().unwrap()],
    );
    assert_eq!(out_install.status.code(), Some(0));
    let target = custom.join("bolis/SKILL.md");
    assert!(target.exists());

    fs::write(&target, "stale skill").unwrap();
    let out_force = bolis(
        root,
        &[
            "skill",
            "--install",
            "--path",
            custom.to_str().unwrap(),
            "--force",
        ],
    );
    assert_eq!(out_force.status.code(), Some(0));
    assert_eq!(json(&out_force)["written"], true);
    assert!(fs::read_to_string(&target).unwrap().contains("name: bolis"));
}

#[test]
fn stamp_json_edited_body_and_no_git_fail_closed() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();
    write(root, "src/a.go", "package a\nfunc A() {}\n");
    write(
        root,
        "docs/project/doc.md",
        "---\nwatches:\n  - \"src/**\"\n---\n# Doc\n",
    );

    // Initial stamp with --format json.
    let out = bolis(root, &["stamp", "docs/project/doc.md", "--format", "json"]);
    assert_eq!(out.status.code(), Some(0));
    let value = json(&out);
    assert_eq!(value["ok"], true);
    assert_eq!(value["documents"][0]["matched_files"], 1);

    // Without Git, an already-stamped doc fails closed when --require-reason-if-unedited is set.
    let out_fail = bolis(
        root,
        &[
            "stamp",
            "docs/project/doc.md",
            "--require-reason-if-unedited",
        ],
    );
    assert_eq!(out_fail.status.code(), Some(1));

    // Re-stamping with an unchanged hash is a clean no-op write.
    let out_noop = bolis(root, &["stamp", "docs/project/doc.md"]);
    assert_eq!(out_noop.status.code(), Some(0));

    // In a Git repo, editing the document body allows stamping without --reason.
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .expect("git");
        assert!(status.success());
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "test@example.com"]);
    git(&["config", "user.name", "Test"]);
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);

    write(root, "src/a.go", "package a\nfunc A(x int) {}\n");
    let mut doc = fs::read_to_string(root.join("docs/project/doc.md")).unwrap();
    doc.push_str("\nUpdated body.\n");
    fs::write(root.join("docs/project/doc.md"), doc).unwrap();

    let out_edited = bolis(
        root,
        &[
            "stamp",
            "docs/project/doc.md",
            "--require-reason-if-unedited",
        ],
    );
    assert_eq!(out_edited.status.code(), Some(0));
}

// @test(CLI-UPGRADE-001.E4#977f28c2)
#[test]
fn upgrade_help_and_empty_version_usage_errors() {
    let temp = TempDir::new().unwrap();
    let root = temp.path();

    let out = bolis(root, &["upgrade", "--help"]);
    assert_eq!(out.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("--check"));
    assert!(stdout.contains("--version"));
    assert!(stdout.contains("--force"));

    let out = bolis(root, &["upgrade", "--version", ""]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("--version"));
}

#[test]
#[cfg(unix)]
fn broken_stdout_pipe_exits_cleanly_without_panic() {
    use std::process::Stdio;

    let temp = TempDir::new().unwrap();
    let root = temp.path();

    let mut child = Command::new(env!("CARGO_BIN_EXE_bolis"))
        .arg("skill")
        .current_dir(root)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn bolis");

    // Close the reader end immediately to trigger BrokenPipe on stdout write.
    drop(child.stdout.take());
    let output = child.wait_with_output().expect("wait bolis");
    assert_eq!(output.status.code(), Some(0));
    assert!(
        output.stderr.is_empty(),
        "expected empty stderr on broken pipe, got: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}
