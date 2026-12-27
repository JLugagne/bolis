<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/logo-light.svg">
    <img alt="bolis logo" src="assets/logo-light.svg" width="520">
  </picture>
</p>

# bolis

`bolis` is a deterministic, language-agnostic command-line tool implemented in Rust. It keeps lightweight discovery documents in `docs/project` synchronized with repository structure and public code surfaces. It provides freshness enforcement and a structural skeleton. It is not a business specification engine, traceability engine, API documentation generator or vector index.

## Quick start

### Install a prebuilt binary (Linux)

Install the latest release with the install script:

```bash
curl -fsSL https://raw.githubusercontent.com/JLugagne/bolis/main/scripts/install.sh | sh
bolis --help
```

The script detects Linux `x86_64` or `aarch64`, downloads the matching GitHub Release archive and installs `bolis` to `~/.local/bin/bolis`. Customize with `BOLIS_INSTALL_DIR=/usr/local/bin` or pin a version with `BOLIS_VERSION=0.1.1`.

Download and extract an archive manually if you prefer:

```bash
mkdir -p ~/.local/bin
curl -fsSL https://github.com/JLugagne/bolis/releases/latest/download/bolis-x86_64-unknown-linux-gnu.tar.gz \
  | tar -xz -C ~/.local/bin
bolis --help
```

Use `bolis-aarch64-unknown-linux-gnu.tar.gz` on ARM64 Linux.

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

# Update code_hash after reviewing a document.
./scripts/bolis stamp docs/project/INDEX.md docs/project/DEVELOPMENT.md
```

See [docs/project/INDEX.md](docs/project/INDEX.md) for the architecture overview and [docs/project/DEVELOPMENT.md](docs/project/DEVELOPMENT.md) for the development workflow.

## Commands

```text
bolis init [--force]
bolis check [DOCUMENT...] [--format text|md|json]
bolis diff [DOCUMENT...] [--full-diff] [--max-lines N] [--format text|md|json]
bolis skeleton <FILE|DIR|GLOB>... [--paths-only] [--no-ignore] [--max-lines N] [--format text|md|json]
bolis stamp <DOCUMENT>... [--require-reason-if-unedited] [--reason TEXT] [--format text|md|json]
bolis skill [--install] [--path DIR] [--force]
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
