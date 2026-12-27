---
watches:
  - "Dockerfile"
  - "compose.yaml"
  - "Makefile"
  - "scripts/**"
  - ".github/**"
code_hash: sha256:ac3b9722e2c52bc5e0525cf2273296e2f47c3a95fc7ca109e6345e6c26290634
---
# Development workflow

This repository builds, tests and documents `bolis` through Docker. Rust is not required on the host.

## Docker workflow

`Dockerfile` defines a Rust builder stage and a minimal Debian runtime stage. `compose.yaml` defines the `builder` service for development commands and the `bolis` service for running the built image.

Shared host folders keep Docker builds fast:

- `.docker-cache` holds the Cargo registry and target caches.
- Cargo uses `/cache/cargo` and `/cache/target` inside the builder container.
- `.dockerignore` excludes Git, CI files, documentation and local caches from the build context.

```bash
make build
make test
make fmt
make clippy
make lint-doc
./scripts/bolis --help
docker compose build bolis
docker compose run --rm bolis --help
```

`scripts/bolis` runs the CLI through `docker compose run` from the repository root.

## Documentation lint

`make lint-doc` runs `bolis check` in the builder container. It validates frontmatter, recomputes watched hashes and checks path references in every managed document under `docs/project/`.

The same command runs as the `lint-doc` step in `.github/workflows/ci.yml`. A stale document or broken reference fails the step with exit code 1.

When public code changes:

1. Run `./scripts/bolis diff docs/project/INDEX.md` to review watched changes.
2. Update the affected document body.
3. Run `./scripts/bolis stamp docs/project/INDEX.md docs/project/DEVELOPMENT.md`.
4. Run `make lint-doc`.

## Continuous integration

`.github/workflows/ci.yml` runs on pull requests and pushes to `main`:

- formatting with `cargo fmt --all -- --check`
- linting with `cargo clippy --all-targets -- -D warnings`
- tests with `cargo test`
- documentation lint with the `lint-doc` step
- a Docker runtime image build

## Dependency automation

`.github/dependabot.yml` updates Cargo, Docker and GitHub Actions dependencies:

- version updates wait three days through `cooldown.default-days: 3`
- Dependabot security updates for CVEs bypass cooldown automatically
- Cargo minor and patch updates are grouped and prefixed with `deps(scope)`

`.github/workflows/dependabot-automerge.yml` runs after a successful CI workflow run for a Dependabot pull request. It approves the pull request, squash-merges it and deletes the branch. It then dispatches the auto-tag workflow because pushes made with `GITHUB_TOKEN` do not trigger push workflows.

`.github/workflows/auto-tag.yml` creates the `v<version>` tag from `Cargo.toml` on `main` when the tag does not exist yet. Bump the package version in `Cargo.toml` to create the next release tag.

`.github/workflows/release.yml` builds prebuilt Linux binaries for `x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu` on native GitHub runners and publishes them as GitHub Release archives named `bolis-<target>.tar.gz`. The auto-tag workflow dispatches the release workflow when a tag has no release yet.

`scripts/install.sh` downloads the matching archive from the latest GitHub Release and installs `bolis` to `BOLIS_INSTALL_DIR` (default `~/.local/bin`). `BOLIS_VERSION` pins a specific release version.

## Agent skill

The `bolis skill` subcommand embeds `src/skill.md`. Install or refresh the local skill with:

```bash
./scripts/bolis skill --install --force
```

The installed skill is written to both `.claude/skills/bolis/SKILL.md` and `.agents/skills/bolis/SKILL.md`. Pass `--path DIR` to install only under a custom skills directory.
