---
watches:
  - "src/**"
  - "Cargo.toml"
  - "docs/specs/**"
ignore:
  - "docs/specs/**"
code_hash: sha256:230771f55734672c64cbe483ea05fb43d056781f5b095a6face161d8eb5e8513
---
# bolis project index

`bolis` is a deterministic, language-agnostic command-line tool written in Rust. It keeps lightweight discovery documents synchronized with repository structure and public code surfaces. It provides freshness enforcement and structural skeletons. It is not a business specification engine, a traceability engine, an API documentation generator or a vector index.

The normative specification lives in `docs/specs/`. This discovery document summarizes the implementation for reviewers and agents.

## Product scope

- `bolis check` validates managed document frontmatter, watched file hashes and path references.
- `bolis diff` reports watched changes since the base commit of `code_hash`.
- `bolis skeleton` prints canonical public declarations without function bodies.
- `bolis stamp` updates only the top-level `code_hash` value in document frontmatter.
- `bolis init` scaffolds `.bolis.yml` and a starter `docs/project/INDEX.md`.
- `bolis skill` prints or installs the embedded agent skill.

The tool supports hash modes `surface`, `raw` and `paths`. Supported surface languages are Go, TypeScript, TSX, JavaScript, Rust and Zig. Unsupported text files and parse failures fall back to raw leaf hashing.

## Architecture

### Entry point and commands

`src/main.rs` parses global flags with Clap and dispatches each subcommand. `src/cli.rs` defines the command line schema, output formats and warning payload. `src/error.rs` maps validation failures to exit code 1 and usage, configuration, path escape, resource bound and I/O failures to exit code 2.

### Configuration and documents

`src/config.rs` loads optional `.bolis.yml`, applies deterministic defaults, validates resource bounds and builds gitignore-style matchers from `.bolis.yml` ignore patterns, `.bolisignore` and per-document patterns. It never reads `.gitignore`.

`src/frontmatter.rs` parses fmpath-compatible frontmatter blocks at byte offset 0. It validates `watches`, `ignore`, `hash_mode` and `code_hash`, finds the top-level `code_hash` line for Git blame, and surgically edits that line without changing comments, key order, line endings or the Markdown body.

### Repository scanning and safety

`src/fsutil.rs` canonicalizes the repository root, confines every read and write inside that root, rejects escaping symlinks and walks the repository with depth bounds and cyclic symlink protection.

`src/refs.rs` extracts relative Markdown links, images and inline backtick path candidates while skipping frontmatter and fenced code blocks. It preserves exact one-based line numbers and reports broken references with the cited path.

### Hashing and extraction

`src/hash.rs` collects watched leaves, applies ignore precedence, skips oversized files or binary files in surface mode, normalizes CRLF in raw mode and computes SHA-256 leaf payloads. It builds the flat Merkle root over sorted relative paths and leaf hashes.

`src/surface.rs` uses official Tree-sitter bindings to extract public declarations and signatures. Comments, private declarations, initializer values and function or method bodies are excluded. Declarations are normalized into one line each and joined with LF.

### Command workflows

`src/check.rs` validates discovered or explicit documents and produces the JSON report with `ok`, `docs` and `warnings`. `src/diff.rs` resolves the base commit from Git blame, filters watched changes and emits surface or unified diffs with explicit Git-history fallbacks. `src/skeleton.rs` prints canonical surfaces, supports globs, directories, `--paths-only`, `--no-ignore` and `--max-lines`. `src/stamp.rs` verifies validation preconditions, checks unedited bodies when requested, and writes updates atomically through a temporary file in the target directory. `src/git.rs` invokes Git directly with argument arrays and never through a shell. `src/skill.rs` embeds `src/skill.md`.

## Documentation workflow

Managed discovery documents live in `docs/project/`. Their frontmatter declares watched globs and a `code_hash` maintained exclusively by `bolis stamp`.

```bash
./scripts/bolis check --format json
./scripts/bolis diff docs/project/INDEX.md
./scripts/bolis stamp docs/project/INDEX.md docs/project/DEVELOPMENT.md
make lint-doc
```

Run `bolis check` after code changes. Review the affected document, update the body when public contracts changed, then stamp it. `make lint-doc` runs the check in Docker and is the documentation lint step in CI.

Development and release automation are described in `docs/project/DEVELOPMENT.md`.
