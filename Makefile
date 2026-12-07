.PHONY: build install

build:
	cargo build --release

# Links ~/.local/bin/rexjump to the project binary, so `make build` updates it.
install: build
	mkdir -p $(HOME)/.local/bin
	ln -sf $(CURDIR)/target/release/rexjump $(HOME)/.local/bin/rexjump
