set positional-arguments

export CARGO_BUILD_JOBS := "1"
export CMAKE_BUILD_PARALLEL_LEVEL := "1"

# List available recipes
default:
    @just --list

# Build Linux x86_64 with the host's static Qt headers
build:
    nix --extra-experimental-features "nix-command flakes" build .#linux --max-jobs 1 --cores 1 --out-link result-linux

# Cross-build Windows x86_64 with SDK-derived host imports
build-win:
    nix --extra-experimental-features "nix-command flakes" build .#windows --max-jobs 1 --cores 1 --out-link result-windows

# Cross-build both macOS architectures sequentially
build-apple: build-apple-arm build-apple-x86

build-apple-arm:
    nix --extra-experimental-features "nix-command flakes" build .#aarch64-apple-darwin --max-jobs 1 --cores 1 --out-link result-apple-arm

build-apple-x86:
    nix --extra-experimental-features "nix-command flakes" build .#x86_64-apple-darwin --max-jobs 1 --cores 1 --out-link result-apple-x86

# Build every platform sequentially
build-all: build build-win build-apple

# Build build/fiat.reckless locally; extra arguments go to CMake (e.g. -DRUST_PROFILE=release)
build-local *cmake_args:
    cmake -S . -B build -DFIAT_TESTS=OFF "$@"
    cmake --build build --parallel 1

# Run standalone Rust tests
test:
    CARGO_TARGET_DIR=build/cargo CARGO_ENCODED_RUSTFLAGS=-Crelocation-model=pic cargo test --locked -- --test-threads=1
    CARGO_TARGET_DIR=build/cargo-test CARGO_ENCODED_RUSTFLAGS=-Crelocation-model=pic cargo test --locked --all-features -- --test-threads=1

# Run optional Linux wrapper/loader tests against an explicit matching checkout
test-host reckless_test_source_dir *cmake_args:
    source="$1"; shift; cmake -S . -B build-host-tests "-DRECKLESS_TEST_SOURCE_DIR=$source" "$@" -DFIAT_TESTS=ON
    cmake --build build-host-tests --parallel 1
    ctest --test-dir build-host-tests --parallel 1 --output-on-failure

# Check Rust formatting and lint both feature configurations
lint:
    cargo fmt -- --check
    CARGO_TARGET_DIR=build/cargo CARGO_ENCODED_RUSTFLAGS=-Crelocation-model=pic cargo clippy --all-targets -- -D warnings
    CARGO_TARGET_DIR=build/cargo-test CARGO_ENCODED_RUSTFLAGS=-Crelocation-model=pic cargo clippy --all-targets --all-features -- -D warnings

# Remove local CMake and Cargo build artifacts
clean:
    rm -rf build build-host-tests target
