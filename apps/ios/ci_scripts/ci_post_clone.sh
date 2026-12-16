#!/bin/sh
# Xcode Cloud starts a new shell for the Rust core phase. Install where
# scripts/ios/build-core.sh looks even when PATH has been reset.
set -eu
cd "$(dirname "$0")/../../.."
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"

if ! command -v rustup >/dev/null 2>&1; then
  installer="$(mktemp "${TMPDIR:-/tmp}/wavex-rustup.XXXXXX")"
  trap 'rm -f "$installer"' EXIT
  curl --proto '=https' --tlsv1.2 --fail --silent --show-error --retry 3 \
    https://sh.rustup.rs --output "$installer"
  sh "$installer" -y --no-modify-path --default-toolchain none
fi

# Match rust-toolchain.toml and prepare both Xcode Cloud destinations.
rustup toolchain install stable --profile minimal --component rustfmt,clippy \
  --target aarch64-apple-ios,aarch64-apple-ios-sim --no-self-update
cargo --version
rustup target list --installed
