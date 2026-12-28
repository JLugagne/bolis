# Security Policy

## Supported Versions

Security fixes are applied to the latest release on the `main` branch.

| Version | Supported |
| ------- | --------- |
| `0.1.x` | Yes       |
| `< 0.1` | No        |

## Reporting a Vulnerability

Please do **not** report security vulnerabilities through public GitHub issues or pull requests.

Instead, report them privately using GitHub Private Vulnerability Reporting:

- https://github.com/JLugagne/bolis/security/advisories/new

To help triage and resolve the issue quickly, please include:

- The affected `bolis` version or commit SHA.
- A description of the vulnerability and its potential impact.
- Steps to reproduce, including any minimal repository layout, `.bolis.yml`, document frontmatter, or source input required.
- Any suggested remediation or mitigation, if known.

### What to Expect

- We aim to acknowledge receipt within 5 business days.
- We will investigate, confirm severity, and work on a fix privately.
- Once a fix is ready, we will coordinate disclosure and publish a security advisory if appropriate.

## Security Model and Scope

`bolis` is a local, offline command-line tool designed to run safely on untrusted repository contents. Issues violating the following guarantees are in scope:

- **Path confinement:** `bolis` canonicalizes the repository root and rejects paths or symlinks that escape it for default `.bolis.yml`, `.gitignore`, `.bolisignore`, `docs_dir`, documents, watched source files, and Markdown reference targets. Cyclic symlinks must terminate without looping.
- **No command execution from repository data:** Configuration files and document frontmatter are parsed as data only and never executed as commands. External process invocation is restricted to calling `git` directly via argument arrays (never through a shell) with `--` path separators in `diff` and `stamp --require-reason-if-unedited`.
- **Resource bounds:** `bolis` enforces configurable bounds on file size (`max_file_bytes`, default `1048576`), traversal depth (`max_depth`, default `64`), and watched files per document (`max_watched_files`, default `50000`). Bypassing these bounds to cause unbounded memory use, panics, or infinite loops is in scope.
- **Parser safety:** `bolis` embeds Tree-sitter C parsers (Go, JavaScript, Rust, TypeScript, Zig). Crashes, memory corruption, or hangs triggered by crafted source files are in scope.

### Out of Scope

- Accessing paths explicitly supplied by the caller via `--root` or `--config` (explicit `--config` is intentionally exempt from repository root confinement).
- Issues caused by a compromised local `git` binary, host environment, or container runtime.

## Dependency Security

Cargo, Docker, and GitHub Actions dependencies are tracked via [`.github/dependabot.yml`](.github/dependabot.yml). Routine version updates use a 3-day cooldown, while Dependabot security (CVE) updates bypass the cooldown automatically.
