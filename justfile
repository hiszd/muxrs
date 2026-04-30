test:
    cargo fmt
    cargo clippy
    cargo build

push: test
  git push origin main
