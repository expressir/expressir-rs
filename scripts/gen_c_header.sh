#!/usr/bin/env bash
# Regenerate include/expressir.h from src/ffi/c_express.rs (expressir-rs#314).
#
# cbindgen 0.29.0 produced the committed header; the drift gate in
# tests/c_abi_header.rs runs in CI without cbindgen and fails when the
# header no longer matches the exported expr_* C ABI. This script
# regenerates the header with cbindgen and then runs that gate, so an
# outdated cbindgen or a missed regeneration fails immediately.
set -euo pipefail

cd "$(dirname "$0")/.."

if ! command -v cbindgen >/dev/null 2>&1; then
    echo "error: cbindgen not found; install it with:" >&2
    echo "  cargo install cbindgen --version 0.29.0 --locked" >&2
    exit 1
fi

mkdir -p include
cbindgen --config cbindgen.toml --crate expressir --output include/expressir.h
echo "wrote include/expressir.h"

cargo test --test c_abi_header
