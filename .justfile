set positional-arguments

silent_source := env("SILENT_SOURCE_DIR", "../silent")

export CARGO_BUILD_JOBS := "1"
export CMAKE_BUILD_PARALLEL_LEVEL := "1"

# List available recipes
default:
    @just --list

# Build Linux x86_64 with the host's static Qt headers
build:
    python3 -I "{{silent_source}}/scripts/plugin-nix.py" build linux --max-jobs 1 --cores 1 --out-link result-linux

# Cross-build Windows x86_64 and its matching host import library
build-win:
    python3 -I "{{silent_source}}/scripts/plugin-nix.py" build windows --max-jobs 1 --cores 1 --out-link result-windows

# Cross-build both macOS architectures sequentially
build-apple: build-apple-arm build-apple-x86

build-apple-arm:
    python3 -I "{{silent_source}}/scripts/plugin-nix.py" build aarch64-apple-darwin --max-jobs 1 --cores 1 --out-link result-apple-arm

build-apple-x86:
    python3 -I "{{silent_source}}/scripts/plugin-nix.py" build x86_64-apple-darwin --max-jobs 1 --cores 1 --out-link result-apple-x86

# Build every platform sequentially
build-all: build build-win build-apple

# Build locally; extra arguments go to CMake (e.g. -DRUST_PROFILE=release)
build-local *cmake_args:
    cmake -S . -B build "$@"
    cmake --build build --parallel 1

# Run Rust checks and the Linux wrapper/loader tests
test *cmake_args:
    CARGO_TARGET_DIR=build/cargo CARGO_ENCODED_RUSTFLAGS=-Crelocation-model=pic cargo test -- --test-threads=1
    CARGO_TARGET_DIR=build/cargo-test CARGO_ENCODED_RUSTFLAGS=-Crelocation-model=pic cargo test --all-features -- --test-threads=1
    cmake -S . -B build "$@" -DFIAT_TESTS=ON
    cmake --build build --parallel 1
    ctest --test-dir build --parallel 1 --output-on-failure

# Check Rust formatting and lint both feature configurations
lint:
    cargo fmt -- --check
    CARGO_TARGET_DIR=build/cargo CARGO_ENCODED_RUSTFLAGS=-Crelocation-model=pic cargo clippy --all-targets -- -D warnings
    CARGO_TARGET_DIR=build/cargo-test CARGO_ENCODED_RUSTFLAGS=-Crelocation-model=pic cargo clippy --all-targets --all-features -- -D warnings

# Remove local CMake and Cargo build artifacts
clean:
    rm -rf build target
