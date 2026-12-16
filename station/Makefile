.POSIX:

CARGO = cargo

RUST_TARGET = $(shell rustc -Vv | grep '^host: ' | cut -d' ' -f2)

BIN = community-radio

all:
	RUSTFLAGS="$(RUSTFLAGS)" $(CARGO) build --target=$(RUST_TARGET) --release

run: all
	./target/$(RUST_TARGET)/release/$(BIN)

fmt:
	$(CARGO) +nightly fmt --all

clippy:
	RUSTFLAGS="$(RUSTFLAGS)" $(CARGO) clippy --target=$(RUST_TARGET) --release --all-features --all-targets -- -D warnings

test:
	RUSTFLAGS="$(RUSTFLAGS)" $(CARGO) test --target=$(RUST_TARGET) --release --all-features

.PHONY: all run fmt clippy test
