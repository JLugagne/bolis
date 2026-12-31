<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/logo-light.svg">
    <img alt="bolis logo" src="assets/logo-light.svg" width="520">
  </picture>
</p>

# bolis

`bolis` keeps lightweight, always-fresh repository discovery documentation (`docs/project/`) so AI coding agents — and humans — can orient themselves in 1–2 reads instead of wasting turns exploring files blindly.

Implemented as a fast, deterministic, offline-first Rust CLI, `bolis` enforces documentation freshness against your real code surface, validates cited file paths, and extracts compact public code skeletons on demand.

## Why bolis?

AI coding agents routinely spend 5–10 turns running `ls`, `find`, and `grep` at the start of every task just to locate entrypoints, module boundaries, and shared helpers. Hand-written architecture docs solve this briefly, then silently rot as code evolves — turning into misleading context that is worse than no documentation at all.

`bolis` solves both halves of the problem:

- **Fast agent navigation (`docs/project/`):** organize repository topology into a tiny `INDEX.md` routing table plus concise atomic sheets (50–80 lines each) covering entrypoints, wiring, shared primitives, and local commands. `bolis check` emits a non-blocking `doc_too_long` warning above 90 lines so sheets stay small and scannable.
- **Mechanical freshness enforcement (`check`, `diff`, `stamp`):** each document declares the globs it watches and stores a `code_hash`. In `surface` mode, Tree-sitter hashes only public declarations (Go, TypeScript, TSX, JavaScript, Rust, Zig) — so internal refactors and comments never cause noise, while real contract or topology changes immediately flag the affected sheet in CI.
- **Automatic path-reference verification:** every backticked repo path and relative Markdown link in `docs/project/` is checked against the filesystem, catching broken links before they mislead an agent.
- **On-demand public skeletons (`skeleton`):** agents inspect exported types, interfaces, and function signatures without loading implementation bodies. Each line starts with its source line (`L42:`) for direct reads, and Zig container fields and `pub fn` declarations print one per line — keeping discovery docs compact and free of duplicated signatures.
- **Built-in agent workflow (`skill`):** `bolis skill --install` installs a ready-to-use `SKILL.md` teaching agents how to navigate via `docs/project/`, bootstrap docs in a new repository, and sync stale sheets without blind stamping.

`bolis` is intentionally scoped: it is a discovery-doc freshness gate and structural skeleton tool — **not** a business specification engine, traceability tool, API documentation generator, or vector index.

## Typical workflow

1. **Bootstrap:** run `bolis init` and `bolis skill --install`, then have your agent map the repo into concise `docs/project/` sheets and run `bolis stamp docs/project/*.md`.
2. **Navigate:** at task start, agents read `docs/project/INDEX.md`, open only the 1–2 relevant sheets, and run `bolis skeleton <path>` when they need exact public signatures.
3. **Keep fresh:** run `bolis check` in CI to catch stale docs and broken references; inspect exact changes with `bolis diff <doc>`, update the sheet if needed, and run `bolis stamp <doc>`.

## Quick start

### Install a prebuilt binary (Linux)

Install the latest release with the install script:

```bash
curl -fsSL https://raw.githubusercontent.com/JLugagne/bolis/main/scripts/install.sh | sh
bolis --help
```

The script detects Linux `x86_64` or `aarch64`, downloads the matching GitHub Release archive, verifies its SHA-256 checksum against `SHA256SUMS`, and installs `bolis` to `~/.local/bin/bolis`. Customize with `BOLIS_INSTALL_DIR=/usr/local/bin` or pin a release in CI with `BOLIS_VERSION=0.1.2`.

Download, verify and extract an archive manually if you prefer:

```bash
mkdir -p ~/.local/bin
tmp_dir="$(mktemp -d)"
curl -fsSL https://github.com/JLugagne/bolis/releases/latest/download/bolis-x86_64-unknown-linux-gnu.tar.gz \
  -o "${tmp_dir}/bolis-x86_64-unknown-linux-gnu.tar.gz"
curl -fsSL https://github.com/JLugagne/bolis/releases/latest/download/SHA256SUMS \
  -o "${tmp_dir}/SHA256SUMS"
(cd "${tmp_dir}" && grep ' bolis-x86_64-unknown-linux-gnu.tar.gz$' SHA256SUMS | sha256sum -c -)
tar -xzf "${tmp_dir}/bolis-x86_64-unknown-linux-gnu.tar.gz" -C ~/.local/bin bolis
rm -rf "${tmp_dir}"
bolis --help
```

Use `bolis-aarch64-unknown-linux-gnu.tar.gz` on ARM64 Linux.

### Upgrade an installed binary

Update an existing `bolis` executable in place from the latest GitHub Release:

```bash
bolis upgrade            # download, verify SHA-256 and replace the current binary
bolis upgrade --check    # report whether a newer release exists without writing
bolis upgrade --version v0.1.2   # install a specific release tag
bolis upgrade --force    # reinstall even when already on the target version
```

`bolis upgrade` resolves the current executable, downloads only HTTPS assets from trusted GitHub hosts, verifies the archive against the release `SHA256SUMS`, and replaces the executable atomically while preserving its permissions. Set `GITHUB_TOKEN` to authenticate GitHub API requests. Prebuilt binaries are available for Linux `x86_64` and `aarch64` only. The command supports the global `--format text|md|json` flag.

### Use in a CI pipeline

`bolis check` reads only the filesystem and never invokes Git, so it works out of the box with shallow clones (`fetch-depth: 1`). Pin a specific release tag (`v0.1.2`) in CI for reproducible builds.

#### Option 1 — Distroless container image (recommended)

Multi-arch (`linux/amd64`, `linux/arm64`) distroless images (`gcr.io/distroless/cc-debian12:nonroot`, ~32 MB, no shell) are published to GitHub Container Registry on every release as `:latest` and `:vX.Y.Z`:

```bash
docker run --rm -v "$PWD:/workspace" ghcr.io/jlugagne/bolis:v0.1.2 check --format md
```

**GitHub Actions:**

```yaml
jobs:
  lint-doc:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - name: Check project docs
        run: docker run --rm -v "$PWD:/workspace" ghcr.io/jlugagne/bolis:v0.1.2 check --format md
```

**Multi-stage Dockerfile / custom CI image:**

```dockerfile
COPY --from=ghcr.io/jlugagne/bolis:v0.1.2 /usr/local/bin/bolis /usr/local/bin/bolis
```

> The distroless image is built for pure filesystem commands (`check`, `skeleton`, `init`, `skill`) and has no shell. For shell-based CI runners (such as GitLab CI `image:`) use Option 2 below, or build the `runtime` target (which includes Git for `bolis diff`).

#### Option 2 — Pinned Linux binary (no Docker required)

Use the installer script with `BOLIS_VERSION` pinned — it downloads the release archive and verifies its SHA-256 against `SHA256SUMS`:

**GitHub Actions:**

```yaml
- name: Install bolis
  env:
    BOLIS_VERSION: "0.1.2"
    BOLIS_INSTALL_DIR: /usr/local/bin
  run: curl -fsSL https://raw.githubusercontent.com/JLugagne/bolis/v0.1.2/scripts/install.sh | sh
- name: Check project docs
  run: bolis check --format md
```

**GitLab CI:**

```yaml
lint-doc:
  image: debian:bookworm-slim
  before_script:
    - apt-get update && apt-get install -y --no-install-recommends curl ca-certificates
    - BOLIS_VERSION=0.1.2 BOLIS_INSTALL_DIR=/usr/local/bin sh -c "$(curl -fsSL https://raw.githubusercontent.com/JLugagne/bolis/v0.1.2/scripts/install.sh)"
  script:
    - bolis check --format md
```

### Build from source with Docker

Prerequisites: Docker with the Compose plugin. Rust is not required on the host.

```bash
git clone https://github.com/JLugagne/bolis.git
cd bolis
make build
install -Dm755 .docker-cache/target/release/bolis ~/.local/bin/bolis
bolis --help
```

If `~/.local/bin` is not in `PATH`, add it or choose another installation directory. To run without installing the binary on the host:

```bash
./scripts/bolis --help
```

To run the container image against another repository:

```bash
docker compose build bolis
docker run --rm -v /path/to/repo:/workspace bolis-bolis check --format json
```

## Development with Docker

Rust is not required on the host. All builds, tests and checks run in Docker with shared Cargo caches in `.docker-cache/`.

```bash
# Build the release binary in the shared target cache.
make build

# Run the test suite.
make test

# Run the LLVM test coverage report.
make coverage

# Check formatting and lints.
make fmt
make clippy

# Run bolis through Docker.
./scripts/bolis --help
./scripts/bolis check --format json
```

The shared folders are:

- `.docker-cache/cargo` for the Cargo registry and downloaded crates.
- `.docker-cache/target` for compiled build artifacts.

Both folders are ignored by Git and persist between Docker runs.

## Build and run the container image

```bash
docker compose build bolis
docker compose run --rm bolis --help
docker compose run --rm bolis check --format json
```

The runtime image contains the compiled `bolis` binary and Git. The build stage contains the Rust toolchain and the C parsers required by Tree-sitter.

## Documentation

Managed discovery documents live in `docs/project/` and are synchronized with the code surface by `bolis`.

```bash
# Validate document hashes and path references.
make lint-doc

# Review watched changes since the stored document hash.
./scripts/bolis diff docs/project/INDEX.md

# Update code_hash after reviewing documents.
./scripts/bolis stamp docs/project/*.md
```

Start at [docs/project/INDEX.md](docs/project/INDEX.md) to navigate the repository ([CORE-ENGINE.md](docs/project/CORE-ENGINE.md), [CLI-COMMANDS.md](docs/project/CLI-COMMANDS.md), and [DEVELOPMENT.md](docs/project/DEVELOPMENT.md)).

### Pre-commit hook

`bolis` does not manage Git hooks automatically. To gate commits locally with [pre-commit](https://pre-commit.com/), add a local hook in `.pre-commit-config.yaml`:

```yaml
repos:
  - repo: local
    hooks:
      - id: bolis-check
        name: bolis check
        entry: bolis check
        language: system
        pass_filenames: false
        always_run: true
```

## Commands

```text
bolis init [--force]
bolis check [DOCUMENT...] [--format text|md|json]
bolis diff [DOCUMENT...] [--full-diff] [--max-lines N] [--format text|md|json]
bolis skeleton <FILE|DIR|GLOB>... [--paths-only] [--no-ignore] [--max-lines N] [--format text|md|json]
bolis stamp <DOCUMENT>... [--require-reason-if-unedited] [--reason TEXT] [--format text|md|json]
bolis skill [--install] [--path DIR] [--force]
bolis upgrade [--check] [--version TAG] [--force]
```

Global flags are `--root <dir>`, `--config <path>` and `--format <text|md|json>`.

Exit codes:

- `0` success.
- `1` validation failure such as stale, uninitialized, empty_watch, invalid_frontmatter, broken references, an unchanged body without a required reason or an empty skeleton match.
- `2` usage error, invalid configuration, path confinement escape, resource bound abort or I/O failure.

## Agent skill

Run `bolis skill` to print the embedded agent skill. Run `bolis skill --install` to install it to `.claude/skills/bolis/SKILL.md` and `.agents/skills/bolis/SKILL.md`, or pass `--path DIR` to choose another skills directory. An existing file is skipped unless `--force` is passed.

## Dependency automation

`.github/dependabot.yml` updates Cargo, Docker and GitHub Actions dependencies. Version updates use a 3-day cooldown after release; Dependabot security (CVE) updates bypass the cooldown automatically.

Pull request CI runs formatting, Clippy, tests and a Docker image build. Dependabot pull requests are approved and squash-merged automatically after CI succeeds. The auto-tag workflow creates the `v<version>` tag from `Cargo.toml` on `main` when the tag does not exist yet.
