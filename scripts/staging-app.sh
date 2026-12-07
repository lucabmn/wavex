#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
unset WAVEX_APP WAVEX_ORIGIN WAVEX_MANAGED_ENGINE WAVEX_DATA_DIR WAVEX_IPC_PORT \
  WAVEX_EDGE_URL WAVEX_WORKOS_CLIENT_ID WAVEX_CALLBACK_PORT WAVEX_IPC_TOKEN WAVEX_IPC_TOKEN_FILE

(cd "$ROOT" && LUAU_CXXFLAGS=-DNDEBUG cargo build --release -p wavex --bin wavex-engine)
cd "$ROOT/apps/zgx"
WAVEX_ZGX_ENGINE_BIN="$ROOT/target/release/wavex-engine" exec cargo run --release -- "${@:-main}"
