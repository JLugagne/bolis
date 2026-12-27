---
name: bolis
description: Keep repository discovery documents synchronized with code structure using the bolis CLI. Use when editing watched source files, updating docs/project documents, stamping code_hash, reviewing a structural diff or inspecting a public skeleton.
---

# bolis

`bolis` keeps lightweight discovery documents in `docs/project` synchronized with repository structure and public code surfaces. `bolis` provides freshness enforcement and a structural skeleton. It is not a business specification engine, traceability engine, API documentation generator or vector index. It never executes commands from configuration.

## Document frontmatter

Managed documents start with YAML frontmatter at byte offset 0:

```yaml
---
watches:
  - "internal/**"
  - "cmd/**"
ignore:
  - "**/testdata/**"
hash_mode: surface
code_hash: sha256:...
---
```

- `watches` is required for a managed document and lists repository-relative glob patterns.
- `ignore` is optional and uses gitignore syntax. A negation pattern `!path` re-includes a watched path.
- `hash_mode` is `surface`, `raw` or `paths`. The default comes from `.bolis.yml`.
- `code_hash` is managed by `bolis stamp`. Never compute it by hand.
- A Markdown file without `watches` is unmanaged. Its path references are still checked.

## Workflow

1. Run `bolis check` before and after changes. It reads only the filesystem and works without `.git`.
2. Inspect changed watched files since the document was stamped with `bolis diff <document>`.
   Use `--full-diff` for the filtered unified code diff or `--max-lines <N>` to cap output.
3. Inspect public contracts with `bolis skeleton <file|dir|glob>`. Use `--paths-only` for paths only.
4. Edit the document when a watched public contract changed.
5. Stamp updated documents with `bolis stamp <document>`. When only code changed and the document body is unchanged, pass `--require-reason-if-unedited --reason "<why>"`.

## Commands

````
bolis init [--force]
bolis check [DOCUMENT...] [--format text|md|json]
bolis diff [DOCUMENT...] [--full-diff] [--max-lines N] [--format text|md|json]
bolis skeleton <FILE|DIR|GLOB>... [--paths-only] [--no-ignore] [--max-lines N] [--format text|md|json]
bolis stamp <DOCUMENT>... [--require-reason-if-unedited] [--reason TEXT] [--format text|md|json]
bolis skill [--install] [--path DIR] [--force]
````

Global flags: `--root <dir>`, `--config <path>`, `--format <text|md|json>`.

Without `--path`, `bolis skill --install` writes the skill to `.claude/skills/bolis/SKILL.md` and `.agents/skills/bolis/SKILL.md`. Pass `--path DIR` to install only under a custom skills directory.

## Exit codes

- `0`: success.
- `1`: validation failure such as stale, uninitialized, empty_watch, invalid_frontmatter, broken references, unchanged body without a required reason or an empty skeleton match.
- `2`: usage error, invalid configuration, path escape, resource bound abort or I/O failure.

## Hash modes

- `surface`: Tree-sitter extracts public declarations for Go, TypeScript, TSX, JavaScript, Rust and Zig. Function bodies, private declarations and comments do not affect the hash. Syntax errors fall back to raw leaf hashing with a warning.
- `raw`: Hashes normalized text content (CRLF becomes LF) or raw bytes for binary files.
- `paths`: Hashes only watched file paths and never reads file content.
