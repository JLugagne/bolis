---
watches:
  - "src/**"
  - "tests/**"
  - "scripts/**"
  - ".github/**"
  - "Cargo.toml"
  - "Makefile"
  - "Dockerfile"
  - "compose.yaml"
hash_mode: paths
code_hash: sha256:353e5d3b720bd57703e1600b87bdd6e6aa604dccf9d341b5567b2449c9e9355e
---
# bolis project index

`bolis` is an offline-first Rust CLI that keeps lightweight discovery docs (`docs/project/`) synchronized with repository structure and public code surfaces, checks path references, and extracts Tree-sitter public skeletons. Normative specifications live in `docs/specs/`.

## Routing table

| If you are working on… | Read |
|---|---|
| Config, ignores, path safety, frontmatter, hashing, Tree-sitter surfaces, refs, or Git helpers | [CORE-ENGINE.md](CORE-ENGINE.md) |
| CLI flags, subcommands (`init`, `check`, `diff`, `skeleton`, `stamp`, `skill`, `upgrade`), embedded skill, or CLI tests | [CLI-COMMANDS.md](CLI-COMMANDS.md) |
| Docker builds, `Makefile` targets, CI workflows, Dependabot, releases, or local skill install | [DEVELOPMENT.md](DEVELOPMENT.md) |
| Normative rules, invariants, and ADRs/TDRs | `docs/specs/` |

## Entrypoints

- `src/main.rs` — CLI entrypoint, global flag parsing, and subcommand dispatch.
- `tests/cli.rs` — end-to-end CLI integration tests.
- `scripts/bolis` — wrapper to run the CLI inside Docker from the repo root.
- `.bolis.yml` — repository configuration for `bolis`.

## Core commands

```bash
make build       # compile release binary in Docker (.docker-cache)
make test        # run Rust test suite
make coverage    # run LLVM test coverage report in Docker
make fmt         # check rustfmt
make clippy      # run clippy with -D warnings
make lint-doc    # validate docs/project/ hashes and path references
./scripts/bolis skeleton src/   # inspect public Rust declarations
```
