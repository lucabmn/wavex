#!/bin/bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PLATFORM="${1:-${PLATFORM_NAME:-iphonesimulator}}"
case "$PLATFORM" in
  iphonesimulator) TARGET=aarch64-apple-ios-sim ;;
  iphoneos) TARGET=aarch64-apple-ios ;;
  *) echo "error: unsupported platform $PLATFORM" >&2; exit 1 ;;
esac
PROFILE=mobile
if [[ "${CONFIGURATION:-Debug}" == "Release" ]]; then PROFILE=mobile-dist; fi
LUAU_ENV=""
if [[ "$PROFILE" == "mobile-dist" ]]; then LUAU_ENV="LUAU_CXXFLAGS=-DNDEBUG"; fi

OUT="$ROOT/target/ios-core/$PLATFORM"
mkdir -p "$OUT/include"

if [[ "${WAVEX_SKIP_CORE:-}" == "1" && -f "$OUT/libwavex_mobile.a" ]]; then
  echo "note: WAVEX_SKIP_CORE=1 — reusing $OUT/libwavex_mobile.a"
  exit 0
fi

CARGO_DIRS="${CARGO_HOME:-$HOME/.cargo}/bin:$HOME/.cargo/bin"
if FOUND="$(command -v cargo)"; then CARGO_DIRS="$(dirname "$FOUND"):$CARGO_DIRS"; fi
CARGO_PATH="$CARGO_DIRS:/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin"
if ! PATH="$CARGO_PATH" command -v cargo >/dev/null 2>&1; then
  echo "error: Cargo missing for $TARGET. Check the Xcode Cloud ci_post_clone.sh log or install Rust and run rustup target add $TARGET." >&2
  exit 127
fi
KEEP=()
for name in CARGO_HOME RUSTUP_HOME DEVELOPER_DIR; do
  if [[ -n "${!name:-}" ]]; then KEEP+=("$name=${!name}"); fi
done
# UniFFI also launches cargo metadata. Both tools need the same clean PATH.
run_rust() {
  env -i HOME="$HOME" USER="${USER:-}" TERM="${TERM:-dumb}" \
    ${KEEP[@]+"${KEEP[@]}"} \
    PATH="$CARGO_PATH" \
    IPHONEOS_DEPLOYMENT_TARGET=26.0 \
    CARGO_TARGET_DIR="$ROOT/target" \
    ${CORE_ENV:-} \
    "$@"
}

cd "$ROOT"
CORE_ENV="$LUAU_ENV" run_rust cargo build --locked -p wavex-mobile --lib --profile "$PROFILE" --target "$TARGET"
run_rust cargo build --locked -p wavex-mobile --bin uniffi-bindgen --features bindgen --profile mobile

LIB="$ROOT/target/$TARGET/$PROFILE/libwavex_mobile.a"
if [[ "$PROFILE" == "mobile-dist" ]] && LC_ALL=C grep -aqE 'VM[\\/]src[\\/]l[a-z]+\.cpp' "$LIB"; then
  echo "error: $LIB was built with Luau's asserts: build it with LUAU_CXXFLAGS=-DNDEBUG" >&2
  exit 1
fi

# A partial generation must never pick up a file from a previous build.
GEN="$(mktemp -d "$OUT/gen.XXXXXX")"
trap 'rm -rf "$GEN"' EXIT
run_rust "$ROOT/target/mobile/uniffi-bindgen" generate --library "$LIB" --language swift --out-dir "$GEN" --no-format >/dev/null
for file in wavex_core.swift wavex_coreFFI.h wavex_coreFFI.modulemap; do
  if [[ ! -s "$GEN/$file" ]]; then
    echo "error: UniFFI did not generate a non-empty $file" >&2
    exit 1
  fi
done
cp "$GEN/wavex_coreFFI.h" "$OUT/include/wavex_coreFFI.h"
cp "$GEN/wavex_coreFFI.modulemap" "$OUT/include/module.modulemap"
refresh() { mkdir -p "$(dirname "$2")"; cmp -s "$1" "$2" || cp "$1" "$2"; }
refresh "$GEN/wavex_core.swift" "$ROOT/apps/ios/Wavex/Core/Generated/wavex_core.swift"
refresh "$GEN/wavex_coreFFI.h" "$ROOT/apps/ios/CoreFFI/wavex_coreFFI.h"
refresh "$GEN/wavex_coreFFI.modulemap" "$ROOT/apps/ios/CoreFFI/module.modulemap"
cp -p "$LIB" "$OUT/libwavex_mobile.a"
