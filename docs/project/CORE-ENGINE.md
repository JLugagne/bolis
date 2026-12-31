---
watches:
  - "src/config.rs"
  - "src/error.rs"
  - "src/frontmatter.rs"
  - "src/fsutil.rs"
  - "src/git.rs"
  - "src/hash.rs"
  - "src/refs.rs"
  - "src/surface.rs"
hash_mode: surface
code_hash: sha256:ec3954eefce62b9f077908fa8e26f758d5be22d47f26f31911e8f04b9a2789fc
---
# Core engine

Deterministic filesystem scanning, YAML frontmatter parsing, Tree-sitter surface extraction, Merkle hashing, path-reference verification, and Git history lookup powering all `bolis` subcommands.

## Key files

- `src/config.rs` — loads optional `.bolis.yml` (v1), enforces resource bounds (`max_file_bytes`, `max_depth`, `max_watched_files`), and compiles ignore matchers (`DEFAULT_IGNORE` or config `ignore`, optional root `.gitignore`, optional `.bolisignore`, and per-document `ignore`).
- `src/error.rs` — `BolisError` variants and `exit_code()` mapping (`Validation` → `1`; `Config`/`Io`/`ResourceBound`/`PathEscape` → `2`).
- `src/fsutil.rs` — repo root discovery/canonicalization, path confinement (`resolve_existing_inside`, `resolve_write_inside`), and bounded `walk_repo` with cyclic/escaping symlink protection.
- `src/frontmatter.rs` — parses YAML frontmatter at byte offset 0 (`parse_document`), validates `watches`/`ignore`/`hash_mode`/`code_hash`, and surgically updates only the top-level `code_hash` line (`set_code_hash`).
- `src/surface.rs` — official Tree-sitter extraction (`extract_surface`) for `Lang`: Go, TypeScript, TSX, JavaScript (direct, deferred `export { ... }`, `export default`, and CommonJS `module.exports`/`exports.*`), Rust (including inline `pub mod` blocks), and Zig. Excludes bodies, private items, initializer values, and comments; keeps one canonical line per declaration for hashing and carries display lines with 1-based source line numbers for `skeleton`, including multiline Zig containers.
- `src/hash.rs` — collects watched leaves (`collect_document_files`), computes flat Merkle SHA-256 hashes (`compute_document_hash`), and drives single-file skeleton extraction (`skeleton_for_file`).
- `src/refs.rs` — scans Markdown body outside frontmatter and fenced code blocks (`check_document_references`) for relative links/images and backticked repo paths, returning 1-based `BrokenRef` items.
- `src/git.rs` — direct `git` process helpers (`resolve_code_hash_base`, `diff_changes_from_base`, `get_blob_at`, `untracked_files`) with explicit `BaseOutcome` fallbacks when Git history is absent.
- `Cargo.toml` — crate manifest, Tree-sitter grammars, upgrade HTTP/TLS/archive dependencies, and package version (drives release tagging).

## Wiring & data flow

1. `Config::load` + `fsutil::walk_repo` build a confined, sorted snapshot of `RepoFile` entries.
2. `frontmatter::parse_document` extracts `watches`, `ignore`, `hash_mode`, `code_hash`, and exact line offsets (preserving CRLF/LF and comments).
3. `hash::compute_document_hash` filters the snapshot with `Config::gitignore_for`, hashes each leaf according to `HashMode` (`Surface` → `surface::extract_surface`; `Raw` → `normalize_text`/bytes; `Paths` → paths only), and hashes the sorted `(rel, leaf_hash)` list.
4. `refs::check_document_references` verifies Markdown links and backticked path candidates against canonicalized paths inside `config.root`.
5. `git::resolve_code_hash_base` locates the commit that last touched the `code_hash` line via `git blame` so `diff` can compare against the stamped state.

## Gotchas & invariants

- **Ignore precedence:** after built-in hard exclusions (`.git/**`, etc.), global ignores apply in order: `.bolis.yml` `ignore` (or `DEFAULT_IGNORE`) → root `.gitignore` → `.bolisignore` → per-document `ignore` (`!path` negation in later layers re-includes non-hard-excluded paths). Only root `.gitignore` is read, never nested `.gitignore` files or Git index state.
- **Surface fallbacks:** unsupported text files and Tree-sitter parse errors fall back to raw leaf hashing (parse errors emit a `Warning`); binary files and oversized files are skipped in `surface` mode.
- **No shell execution:** `src/git.rs` invokes `git` with argument arrays only and never runs commands from config.
- **Backtick path rule (`src/refs.rs`):** inline backtick tokens containing `/` with no spaces or placeholders are verified as real paths when formatted like `./<path>`, matching a top-level repo entry, or ending with a file extension.
