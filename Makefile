.PHONY: build test coverage check fmt clippy lint-doc run

CARGO = docker compose run --rm --no-deps builder

build:
	$(CARGO) cargo build --release

test:
	$(CARGO) cargo test

coverage:
	$(CARGO) sh -c 'set -e; \
		SYSROOT=$$(rustc --print sysroot); \
		HOST=$$(rustc -vV | awk "/^host:/ {print \$$2}"); \
		LLVM_BIN="$$SYSROOT/lib/rustlib/$$HOST/bin"; \
		[ -x "$$LLVM_BIN/llvm-cov" ] || rustup component add llvm-tools-preview >/dev/null; \
		export CARGO_TARGET_DIR=/tmp/cov-target; \
		export RUSTFLAGS="-C instrument-coverage"; \
		export LLVM_PROFILE_FILE="/tmp/bolis-cov-%p-%m.profraw"; \
		cargo test --quiet; \
		"$$LLVM_BIN/llvm-profdata" merge -sparse /tmp/bolis-cov-*.profraw -o /tmp/bolis.profdata; \
		"$$LLVM_BIN/llvm-cov" report --instr-profile=/tmp/bolis.profdata --ignore-filename-regex="(/cache/cargo|/rustc/|tests/)" /tmp/cov-target/debug/bolis'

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
