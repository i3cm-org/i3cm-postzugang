# Checks of the drone and the module code. Run them on a build host, not on a workstation.
.PHONY: all test test-drone test-module wasm clippy fmt-check

all: fmt-check clippy test wasm

test: test-drone test-module

test-drone:
	cargo test --locked

test-module:
	cd module/ops && cargo test --locked -p postzugang-logic

wasm:
	cd module/ops && cargo build --locked --release --target wasm32-wasip2 -p postzugang-ops

clippy:
	cargo clippy --locked --all-targets -- -D warnings
	cd module/ops && cargo clippy --locked -p postzugang-logic --all-targets -- -D warnings

fmt-check:
	cargo fmt --check
	cd module/ops && cargo fmt --check
