#!/usr/bin/env bash
set -euo pipefail

cargo +1.91.0 build --locked --release --target aarch64-apple-darwin
cargo +1.91.0 build --locked --release --target x86_64-apple-darwin
mkdir -p dist/work
lipo -create target/aarch64-apple-darwin/release/fixerupper target/x86_64-apple-darwin/release/fixerupper -output dist/work/fixerupper
lipo dist/work/fixerupper -verify_arch arm64
lipo dist/work/fixerupper -verify_arch x86_64
dist/work/fixerupper --version
