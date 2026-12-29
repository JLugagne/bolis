---
watches:
  - "Dockerfile"
  - "compose.yaml"
  - "Makefile"
  - "scripts/**"
  - ".github/**"
hash_mode: raw
code_hash: sha256:e2d3f8a8ffc225a7452bf19d2acdab213c3a808eb2a4e5df5cd64230b2c6df3a
---
# Development workflow

Docker-first build, test, documentation lint, CI, Dependabot automation, and release pipeline. Rust is not required on the host.

## Key files

- `Dockerfile` — multi-stage build (Rust + Tree-sitter C compilers `builder`, Debian + Git `runtime`, and minimal `gcr.io/distroless/cc-debian12:nonroot` `distroless` for CI).
- `compose.yaml` — defines the `builder` service (used by `Makefile`) and the `bolis` runtime service.
- `Makefile` — primary developer commands (`build`, `test`, `coverage`, `check`, `fmt`, `clippy`, `lint-doc`, `run`).
- `.dockerignore` — excludes Git metadata, CI files, docs, and local caches from the Docker build context.
- `scripts/bolis` — runs the CLI via `docker compose run` from the repository root.
- `scripts/install.sh` — downloads the prebuilt Linux (`x86_64` or `aarch64`) release archive, verifies its SHA-256 against `SHA256SUMS`, and installs `bolis` to `BOLIS_INSTALL_DIR` (default `~/.local/bin`); supports `BOLIS_VERSION`.
- `.github/workflows/ci.yml` — PR and `main` CI pipeline.
- `.github/dependabot.yml` & `.github/workflows/dependabot-automerge.yml` — dependency update schedule and auto-merge.
- `.github/workflows/auto-tag.yml` & `.github/workflows/release.yml` — version tagging and GitHub Release binary builds.

## Local commands

```bash
make build       # release build using shared Docker Cargo/target caches
make test        # run cargo test
make coverage    # run LLVM test coverage report in Docker
make fmt         # cargo fmt --all -- --check
make clippy      # cargo clippy --all-targets -- -D warnings
make lint-doc    # bolis check on docs/project/
./scripts/bolis check --format md
./scripts/bolis skill --install --force
```

Shared Cargo registry and target caches persist in the gitignored `.docker-cache` directory (mounted at `/cache/cargo` and `/cache/target` inside the builder container).

## Documentation & skill workflow

- `make lint-doc` runs `bolis check` and matches the `lint-doc` job in `.github/workflows/ci.yml` (exit `1` on stale doc or broken ref).
- After code changes: run `./scripts/bolis diff <doc> --format md`, update the sheet if contracts/topology changed, stamp with `./scripts/bolis stamp <doc>` (or `--require-reason-if-unedited --reason "<why>"`), and verify with `make lint-doc`.
- Running `./scripts/bolis skill --install --force` installs the embedded `src/skill.md` into the local gitignored `.claude` and `.agents` skill directories (or a custom `--path DIR`).

## CI & release automation

- `.github/workflows/ci.yml` runs `fmt`, `clippy`, `test`, `lint-doc`, and builds both `runtime` and `distroless` Docker images (smoke-testing `bolis check` on `distroless`).
- `.github/dependabot.yml` runs version updates weekly (Monday 06:00 UTC) for Cargo, Docker, and GitHub Actions, grouped per ecosystem (`version-updates` only) with `open-pull-requests-limit: 1` and a 3-day cooldown. Security (CVE) updates bypass schedule, cooldown, grouping and the open-PR limit, so they open immediately.
- `.github/workflows/dependabot-automerge.yml` approves and squash-merges Dependabot PRs after CI passes, then dispatches `.github/workflows/auto-tag.yml` (needed because `GITHUB_TOKEN` pushes do not trigger push workflows).
- `.github/workflows/auto-tag.yml` runs on every push to `main` and on Dependabot dispatch (`workflow_dispatch` also accepts `bump: patch|minor|major`). If `Cargo.toml` version already has a tag or release, it bumps that SemVer component in `Cargo.toml` and `Cargo.lock`, commits `chore(release): v<version>` to `main`, and pushes an annotated `v<version>` tag (an explicit version bump in the PR is tagged as-is). It dispatches `.github/workflows/release.yml` to publish `bolis-<target>.tar.gz` + `SHA256SUMS` and multi-arch `distroless` images (`ghcr.io/jlugagne/bolis:latest` and `:v<version>`). Release runs are serialized per tag, archives are packed deterministically, binaries publish only after `build` and `docker-build` succeed, existing release assets are never overwritten (re-runs on a published tag fail instead of clobbering checksums), and `SHA256SUMS` is re-verified against the published release after upload.
