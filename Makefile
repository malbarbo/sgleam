WASM_TARGET = wasm32-wasip1
WASM_OPT = wasm-opt -Oz --enable-bulk-memory --enable-mutable-globals --enable-sign-ext --enable-nontrapping-float-to-int

.PHONY: release release-min release-nightly wasm wasm-test wasm-nightly test test-rs test-wasm test-wasm-cli check check-wamr test-wamr docs clean

NIGHTLY_BIN = target/min-nightly/x86_64-unknown-linux-gnu/release/sgleam

release:
	cargo build --release
	objcopy --remove-section=.eh_frame --remove-section=.eh_frame_hdr target/release/sgleam

# The smallest build: strips the debug info and the unwind tables and turns
# PIE off. `cargo rustc` applies -no-pie only to the final binary, so the
# proc-macros stay PIC dylibs. A target dir of its own keeps the cache of
# `release`.
release-min:
	cargo rustc --release -p sgleam --bin sgleam --target-dir target/min -- \
	    -C relocation-model=static -C link-arg=-no-pie
	strip --strip-all target/min/release/sgleam
	objcopy --remove-section=.eh_frame --remove-section=.eh_frame_hdr target/min/release/sgleam
	@echo "Built target/min/release/sgleam"
	@ls -lh target/min/release/sgleam

# Like release-min, but rebuilds std with optimize_for_size, which needs
# nightly and `rustup component add rust-src --toolchain nightly`. It saves
# about 500 KiB over release-min, at the cost of about 1:30 on the first
# build. The panic handler and its messages stay: only the debug info, the
# unwind tables and PIE go.
release-nightly:
	cargo +nightly rustc --release \
	    -Z build-std=std,panic_abort \
	    -Z build-std-features=optimize_for_size \
	    --target x86_64-unknown-linux-gnu \
	    -p sgleam --bin sgleam --target-dir target/min-nightly -- \
	    -C relocation-model=static -C link-arg=-no-pie
	strip --strip-all $(NIGHTLY_BIN)
	objcopy --remove-section=.eh_frame --remove-section=.eh_frame_hdr $(NIGHTLY_BIN)
	@echo "Built $(NIGHTLY_BIN)"
	@ls -lh $(NIGHTLY_BIN)

WASM_BIN = target/$(WASM_TARGET)/release-small/sgleam.wasm
wasm:
	cargo build -p wasm --target $(WASM_TARGET) --profile release-small
	$(WASM_OPT) $(WASM_BIN) -o $(WASM_BIN)

# Like wasm, plus the `wasm-backend` feature, which adds the `run`, `test` and
# `check` exports that the dual run and wasm/bench use. Used by test-wasm-cli, never by a release
# build. A target dir of its own keeps it from replacing the binary of wasm.
WASM_TEST_DIR = target/wasm-test
WASM_TEST_BIN = $(WASM_TEST_DIR)/$(WASM_TARGET)/release-small/sgleam.wasm
wasm-test:
	cargo build -p wasm --target $(WASM_TARGET) --profile release-small --features wasm-backend --target-dir $(WASM_TEST_DIR)
	$(WASM_OPT) $(WASM_TEST_BIN) -o $(WASM_TEST_BIN)

# Like wasm, but rebuilds std with optimize_for_size, which needs nightly and
# `rustup component add rust-src --toolchain nightly`. A target dir of its own
# keeps the cache of `wasm`.
WASM_NIGHTLY_DIR = target/wasm-nightly
WASM_NIGHTLY_BIN = $(WASM_NIGHTLY_DIR)/$(WASM_TARGET)/release-small/sgleam.wasm
wasm-nightly:
	cargo +nightly build -p wasm \
	    -Z build-std=std,panic_abort \
	    -Z build-std-features=optimize_for_size \
	    --target $(WASM_TARGET) \
	    --profile release-small \
	    --target-dir $(WASM_NIGHTLY_DIR)
	$(WASM_OPT) $(WASM_NIGHTLY_BIN) -o $(WASM_NIGHTLY_BIN)
	@echo "Built $(WASM_NIGHTLY_BIN)"
	@ls -lh $(WASM_NIGHTLY_BIN)

test: test-rs test-wasm test-wasm-cli

test-rs:
	cargo test

test-wasm: wasm
	deno test --config wasm/tests/deno.json --allow-read wasm/tests/

# Runs the CLI integration tests against both the native binary and the Deno
# WASM wrapper, asserting both backends produce identical output. Requires
# the wasm32-wasip1 target and Deno. CI should enable this only on one
# platform (e.g., Linux) to avoid redundant WASM runs across the matrix.
test-wasm-cli: wasm-test
	cargo test -p sgleam --features wasm-backend --test cli

check:
	cargo clippy --all-targets -- -D warnings
	cargo clippy --target $(WASM_TARGET) -p wasm -- -D warnings
	cargo clippy --target $(WASM_TARGET) -p wasm --features wasm-backend -- -D warnings
	cargo fmt -- --check
	cargo run -- format --check lib/sgleam/*.gleam lib/sgleam/internal/*.gleam
	deno fmt --check wasm/tests/ wasm/sgleam.ts wasm/bench/ lib/sgleam/sgleam_ffi.mjs

# `sgleam wasm` on WAMR. Both need cmake and the source of WAMR in WAMR_DIR,
# as an absolute path, so CI does not run them. They name the packages because
# the crate `wasm` turns wasmtime on. The feature `wasm-repl` runs each session
# of the REPL of the tests on `sgleam wasm-repl` as well.
WAMR_FLAGS = -p engine -p sgleam --no-default-features --features wamr --target-dir target/wamr
check-wamr:
	cargo clippy $(WAMR_FLAGS) --features sgleam/wasm-repl --all-targets -- -D warnings

test-wamr:
	INSTA_UPDATE=no cargo test $(WAMR_FLAGS) --features sgleam/wasm-repl

docs:
	bash docs/build-docs.sh

clean:
	rm -rf dist/docs
