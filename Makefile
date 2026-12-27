.PHONY: build test check fmt clippy lint-doc run

CARGO = docker compose run --rm --no-deps builder

build:
	$(CARGO) cargo build --release

test:
	$(CARGO) cargo test

check:
	$(CARGO) cargo check

fmt:
	$(CARGO) cargo fmt --all -- --check

clippy:
	$(CARGO) cargo clippy --all-targets -- -D warnings

lint-doc:
	$(CARGO) cargo run --quiet --release -- check

run:
	$(CARGO) cargo run --release -- $(ARGS)
