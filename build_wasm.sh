#!/bin/sh
#
# Usage: ./build_wasm.sh <example>
#
# Environment variables:
# - BACKEND=webgpu (default) or webgl2: rendering backend of the build;
# - OUT_DIR=wasm (default): where the JS glue and the wasm are written;
# - FAST=1: quicker development build, without LTO, with parallel codegen and no wasm-opt
#   (bigger and slower wasm, much shorter build). Deploy builds should not use it.
#
# Example: BACKEND=webgl2 OUT_DIR=wasm/webgl2 ./build_wasm.sh viewer  (served at /webgl2/ by
#          wasm/serve.js once wasm/index.html is copied there)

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

BACKEND="${BACKEND:-webgpu}"
OUT_DIR="${OUT_DIR:-wasm}"
case "$BACKEND" in
  webgpu|webgl2) ;;
  *) echo "BACKEND must be webgpu or webgl2, got '$BACKEND'" >&2; exit 1 ;;
esac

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
  cargo +nightly build --features "$BACKEND potree copc" --example $1 --target wasm32-unknown-unknown -Z build-std=std,panic_abort --profile wasm-release


wasm-bindgen --target web --out-dir "$OUT_DIR" --out-name "bevy_pointcloud"  ./target/wasm32-unknown-unknown/wasm-release/examples/$1.wasm

if [ -z "$FAST" ]; then
  wasm-opt -O -ol 100 -s 100 -o "$OUT_DIR/bevy_pointcloud_bg.wasm" "$OUT_DIR/bevy_pointcloud_bg.wasm"
fi
