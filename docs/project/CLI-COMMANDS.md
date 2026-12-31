---
watches:
  - "src/main.rs"
  - "src/cli.rs"
  - "src/check.rs"
  - "src/diff.rs"
  - "src/init.rs"
  - "src/skeleton.rs"
  - "src/skill.rs"
  - "src/skill.md"
  - "src/stamp.rs"
  - "src/upgrade.rs"
  - "tests/**"
hash_mode: surface
code_hash: sha256:2912c44c15cabd210a879ea167bb186e36f1fbe7bbee2a06b43196cdbca24ba8
---
# CLI commands & embedded skill

Clap CLI schema, subcommand handlers (`init`, `check`, `diff`, `skeleton`, `stamp`, `skill`, `upgrade`), embedded agent skill distribution, and end-to-end integration tests.

## Key files

- `src/main.rs` — parses `Cli`, resolves root (`--root` or `discover_root`) and `Config::load`, dispatches to subcommand `run(...)`, and exits with `BolisError::exit_code()`.
- `src/cli.rs` — defines `Cli`, `Command`, `OutputFormat` (`Text`, `Md`, `Json`), global flags (`--root`, `--config`, `--format`), and `Warning`.
- `src/init.rs` — scaffolds `.bolis.yml` and a stamped starter `docs/project/INDEX.md` (`hash_mode: paths`); skips existing files unless `--force`.
- `src/check.rs` — discovers managed/unmanaged Markdown under `docs_dir` (or explicit document paths), validates frontmatter, hashes, and path references, warns (`doc_too_long`) when a document exceeds 90 lines, and emits `CheckResult`.
- `src/diff.rs` — resolves each document's base commit via `src/git.rs`, filters watched changes, and renders surface diffs or `--full-diff` unified diffs capped by `--max-lines` (default `400`).
- `src/skeleton.rs` — prints canonical public surfaces (or `--paths-only`) for explicit files, directories, or globs; prefixes each line with `L<line>:` for direct source reads, splits Zig container fields and `pub fn` on separate lines, and supports `--no-ignore` and `--max-lines`.
- `src/stamp.rs` — validates preconditions (frontmatter, non-empty watches, references), enforces `--require-reason-if-unedited` against the Git base commit when requested, and atomically writes the new `code_hash` via a sibling temp file.
- `src/skill.rs` & `src/skill.md` — embeds `src/skill.md` via `include_str!`; `bolis skill` prints it and `bolis skill --install [--path DIR] [--force]` writes `SKILL.md` into the local `.claude` and `.agents` skill directories (or a custom `--path`).
- `src/upgrade.rs` — queries GitHub Releases over HTTPS (latest or `--version <TAG>`), downloads the platform archive, verifies it against `SHA256SUMS`, extracts `bolis`, and atomically replaces the current executable; supports `--check`, `--force`, `GITHUB_TOKEN`, and output formats.
- `tests/cli.rs` & `tests/` — end-to-end integration test suites (`tests/cli.rs`, `tests/surface_languages.rs`, `tests/safety_and_config.rs`, `tests/diff_modes.rs`).

## Wiring & contracts

- Every subcommand module exposes `pub fn run(...) -> Result<i32>` and consumes `Config` + core helpers from [CORE-ENGINE.md](CORE-ENGINE.md).
- `src/upgrade.rs` is the exception: it ignores repository `Config` and talks directly to GitHub Releases, but shares the global `--format` output contract.
- `src/check.rs` exports `collect_document_paths` (shared with `src/diff.rs`) and `is_markdown_path`.
- Exit code contract: `0` success; `1` validation failure (`stale`, `uninitialized`, `empty_watch`, `invalid_frontmatter`, broken refs, unedited stamp without required reason, empty skeleton match); `2` usage, config, path escape, resource bound, I/O, or upgrade/network failure.
- Run `bolis skeleton src/` whenever exact struct fields or function signatures are needed.

## Gotchas & invariants

- **`bolis check` works without `.git`:** it reads only the filesystem. `bolis diff` and `bolis stamp --require-reason-if-unedited` degrade gracefully with explicit warnings/fallbacks when Git history is unavailable.
- **`bolis upgrade` trust boundary:** requests require HTTPS and trusted GitHub hosts (`api.github.com`, `github.com`, GitHub release-asset hosts); redirects are revalidated and the bearer token is sent only to `api.github.com`. SHA-256 verification precedes archive extraction and atomic replacement.
- **Surgical atomic stamping:** `src/stamp.rs` updates only the top-level `code_hash` line via `frontmatter::set_code_hash`, preserving comments, key order, CRLF/LF, file permissions, and body bytes.
- **Zero `unsafe` code:** `src/main.rs` enforces `#![forbid(unsafe_code)]`; stdout writes in `src/cli.rs` (`write_stdout`/`writeln_stdout`) handle `BrokenPipe` cleanly without `libc::signal`.
- **Skill sync:** after editing `src/skill.md`, rebuild and run `./scripts/bolis skill --install --force` to refresh local skill copies; `tests/cli.rs` verifies `skill --install` behavior.
