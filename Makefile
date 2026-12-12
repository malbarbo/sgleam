WASM_TARGET = wasm32-wasip1
WASM_OPT = wasm-opt -Oz --enable-bulk-memory --enable-mutable-globals --enable-sign-ext --enable-nontrapping-float-to-int

.PHONY: release release-min release-nightly wasm wasm-test wasm-nightly test test-rs test-wasm test-wasm-cli check check-wamr test-wamr docs clean

NIGHTLY_BIN = target/min-nightly/x86_64-unknown-linux-gnu/release/sgleam

release:
	cargo build --release
	objcopy --remove-section=.eh_frame --remove-section=.eh_frame_hdr target/release/sgleam

# Build mínimo: strip debug info + remove unwind tables + disable PIE.
# Usa `cargo rustc` para aplicar -no-pie só ao binário final (proc-macros
# continuam sendo dylibs PIC). Target-dir dedicado evita invalidar o cache
# do `release` normal.
release-min:
	cargo rustc --release -p sgleam --bin sgleam --target-dir target/min -- \
	    -C relocation-model=static -C link-arg=-no-pie
	strip --strip-all target/min/release/sgleam
	objcopy --remove-section=.eh_frame --remove-section=.eh_frame_hdr target/min/release/sgleam
	@echo "Artefato em target/min/release/sgleam"
	@ls -lh target/min/release/sgleam

# Como release-min, mas recompila std com optimize_for_size (requer nightly
# + `rustup component add rust-src --toolchain nightly`). Reduz ~500 KiB
# sobre release-min ao custo de ~1:30 na primeira build. Panic handler e
# mensagens permanecem (só removemos debug/unwind/PIE, não panic info).
release-nightly:
	cargo +nightly rustc --release \
	    -Z build-std=std,panic_abort \
	    -Z build-std-features=optimize_for_size \
	    --target x86_64-unknown-linux-gnu \
	    -p sgleam --bin sgleam --target-dir target/min-nightly -- \
	    -C relocation-model=static -C link-arg=-no-pie
	strip --strip-all $(NIGHTLY_BIN)
	objcopy --remove-section=.eh_frame --remove-section=.eh_frame_hdr $(NIGHTLY_BIN)
	@echo "Artefato em $(NIGHTLY_BIN)"
	@ls -lh $(NIGHTLY_BIN)

WASM_BIN = target/$(WASM_TARGET)/release-small/sgleam.wasm
wasm:
	cargo build -p wasm --target $(WASM_TARGET) --profile release-small
	$(WASM_OPT) $(WASM_BIN) -o $(WASM_BIN)

# Like wasm, plus the `wasm-backend` feature, which adds the `run` export that
# the dual run and wasm/bench use. Used by test-wasm-cli, never by a release
# build. A target dir of its own keeps it from replacing the binary of wasm.
WASM_TEST_DIR = target/wasm-test
WASM_TEST_BIN = $(WASM_TEST_DIR)/$(WASM_TARGET)/release-small/sgleam.wasm
wasm-test:
	cargo build -p wasm --target $(WASM_TARGET) --profile release-small --features wasm-backend --target-dir $(WASM_TEST_DIR)
	$(WASM_OPT) $(WASM_TEST_BIN) -o $(WASM_TEST_BIN)

# Como wasm, mas recompila std com optimize_for_size (requer nightly +
# `rustup component add rust-src --toolchain nightly`). Target-dir dedicado
# evita invalidar o cache do `wasm` normal.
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
	@echo "Artefato em $(WASM_NIGHTLY_BIN)"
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
	deno fmt --check wasm/tests/ wasm/sgleam.ts lib/sgleam/sgleam_ffi.mjs

# `sgleam wasm` on WAMR. Both need cmake and the source of WAMR in WAMR_DIR,
# as an absolute path, so CI does not run them. They name the packages because
# the crate `wasm` turns wasmtime on.
WAMR_FLAGS = -p engine -p sgleam --no-default-features --features wamr --target-dir target/wamr
check-wamr:
	cargo clippy $(WAMR_FLAGS) --all-targets -- -D warnings

test-wamr:
	INSTA_UPDATE=no cargo test $(WAMR_FLAGS)

docs:
	bash docs/build-docs.sh

clean:
	rm -rf dist/docs
