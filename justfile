build:
	cargo build
	cargo run -- --print-schema > muxrs-schema.json

test: build
	cargo fmt
	cargo clippy
	cargo test

push: test
	git push origin main

install: test
  cargo install --path .
