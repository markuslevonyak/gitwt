[private]
default:
    @just --list

# Build the debug binary.
build: fmt
    cargo build

# Check formatting, lints, and tests.
check:
    cargo fmt --all -- --check
    @just lint
    @just test

# Remove build artifacts.
clean:
    cargo clean

# Format Rust sources.
fmt:
    cargo fmt --all

# Install the release binary.
install:
    cargo install --path .

# Lint with Clippy.
lint:
    cargo clippy --all-targets --all-features -- -D warnings

# Run gitwt with the given arguments.
run *args:
    cargo run -- {{args}}

# Run the test suite.
test:
    cargo test
