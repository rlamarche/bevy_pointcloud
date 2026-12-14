#!/bin/sh
#
# Usage: ./build_wasm.sh <example>
#
# Set FAST=1 for a quicker development build: no LTO, parallel codegen and no wasm-opt
# (bigger and slower wasm, much shorter build). Deploy builds should not use it.

set -ex

# A couple of steps are necessary to get this build working which makes it slightly
# nonstandard compared to most other builds.
#
# * First, the Rust standard library needs to be recompiled with atomics
#   enabled. to do that we use Cargo's unstable `-Zbuild-std` feature.
#
# * Next we need to compile everything with the `atomics` and `bulk-memory`
#   features enabled, ensuring that LLVM will generate atomic instructions,
#   shared memory, passive segments, etc.

if [ -n "$FAST" ]; then
  export CARGO_PROFILE_WASM_RELEASE_LTO=false
  export CARGO_PROFILE_WASM_RELEASE_CODEGEN_UNITS=16
fi

RUSTFLAGS="-C target-feature=+atomics,+bulk-memory,+mutable-globals \
  -C link-arg=--shared-memory \
  -C link-arg=--max-memory=1073741824 \
  -C link-arg=--import-memory \
  -C link-arg=--export=__wasm_init_tls \
  -C link-arg=--export=__tls_size \
  -C link-arg=--export=__tls_align \
  -C link-arg=--export=__tls_base \
  --cfg getrandom_backend=\"wasm_js\"" \
  cargo +nightly build --features "webgpu potree copc" --example $1 --target wasm32-unknown-unknown -Z build-std=std,panic_abort --profile wasm-release


wasm-bindgen --target web  --out-dir ./wasm --out-name "bevy_pointcloud"  ./target/wasm32-unknown-unknown/wasm-release/examples/$1.wasm

if [ -z "$FAST" ]; then
  wasm-opt -O -ol 100 -s 100 -o wasm/bevy_pointcloud_bg.wasm wasm/bevy_pointcloud_bg.wasm
fi
