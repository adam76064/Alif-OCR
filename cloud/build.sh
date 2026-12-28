#!/bin/sh
# Builds room.wasm, which is kept in the repository so that building the app needs no second compiler target.
# To be run after every change in crates/alif-team or here; a test in crates/alif-share tells when it was forgotten.
set -e
cd "$(dirname "$0")"
cargo build --release --target wasm32-unknown-unknown --target-dir "${CARGO_TARGET_DIR:-target}"
cp "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/alif_cloud.wasm" room.wasm
cat ../crates/alif-team/src/lib.rs ../crates/alif-team/src/room.rs ../crates/alif-team/src/words.rs src/lib.rs | tr -d '\r' | sha256sum | cut -d ' ' -f 1 > room.from
