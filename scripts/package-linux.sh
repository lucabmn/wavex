#!/usr/bin/env bash

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
command -v cargo >/dev/null 2>&1 || PATH="$HOME/.cargo/bin:$PATH"
PROFILE="${PROFILE:-release}"
ARCH="$(uname -m)"
VERSION="$(grep -m1 '^version' "$ROOT/Cargo.toml" | sed 's/.*"\(.*\)".*/\1/')"
ZGX_VERSION="${ZGX_VERSION:-}"
if [[ -n "$ZGX_VERSION" ]]; then
  [[ "$ZGX_VERSION" == "$VERSION" || "$ZGX_VERSION" =~ ^"$VERSION"-(beta|dev)\.[0-9]+$ ]] ||
    { echo "ZGX_VERSION $ZGX_VERSION isn't the workspace's $VERSION, a beta of it or a staging build of it" >&2; exit 1; }
  [[ -f "${ZGX_ENGINE:-}" ]] || { echo "ZGX_ENGINE: a wavex-engine binary, or a release's linux tarball" >&2; exit 1; }
  VERSION="$ZGX_VERSION"
fi
OUT_DIR="$ROOT/target/package"
STAGE="$OUT_DIR/wavex-$VERSION-linux-$ARCH"
TARBALL="$STAGE.tar.gz"

cd "$ROOT"
if [[ -n "$ZGX_VERSION" ]]; then
  if [[ "$ZGX_ENGINE" == *.tar.gz ]]; then
    UNPACK="$OUT_DIR/.stable"
    rm -rf "$UNPACK" && mkdir -p "$UNPACK"
    tar -xzf "$ZGX_ENGINE" -C "$UNPACK" --strip-components=1
    ENGINE_BIN="$UNPACK/wavex-engine"
  else
    ENGINE_BIN="$ZGX_ENGINE"
  fi
  [[ -x "$ENGINE_BIN" ]] || { echo "no wavex-engine in $ZGX_ENGINE" >&2; exit 1; }
  LC_ALL=C grep -aq "Multi-device controller for coding agents" "$ENGINE_BIN" ||
    { echo "the engine predates the shared command line" >&2; exit 1; }
  (cd "$ROOT/apps/zgx" && WAVEX_BETA_VERSION="$ZGX_VERSION" cargo build --release --locked --features beta \
    --manifest-path "$ROOT/apps/zgx/Cargo.toml" --target-dir "$ROOT/apps/zgx/target")
  BIN="$ROOT/apps/zgx/target/release/wavex-zgx"
  [[ "$("$BIN" --version)" == "wavex $ZGX_VERSION" ]] ||
    { echo "$BIN isn't the $ZGX_VERSION app (it says '$("$BIN" --version)')" >&2; exit 1; }
  if LC_ALL=C grep -aq "Luau was built with its asserts" "$BIN"; then
    echo "$BIN was built with Luau's asserts: LUAU_CXXFLAGS=-DNDEBUG (apps/zgx/.cargo/config.toml) didn't reach it" >&2
    exit 1
  fi
  STAGING_MARKS='staging\.wavex\.sh|wavex-edge-staging|client_01M98DYBK2Z1JT0M79PYMM7EM1'
  for bin in "$BIN" "$ENGINE_BIN"; do
    if LC_ALL=C grep -aqE "$STAGING_MARKS" "$bin"; then
      echo "$bin carries staging's edge or sign-in client:" >&2
      LC_ALL=C grep -aoE "$STAGING_MARKS" "$bin" | sort -u >&2
      exit 1
    fi
  done
elif [[ "$PROFILE" == "release" ]]; then
  CARGO_PROFILE_RELEASE_LTO=fat CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 LUAU_CXXFLAGS=-DNDEBUG \
    cargo build --release -p wavex
  BIN="$ROOT/target/release/wavex"
else
  cargo build -p wavex
  BIN="$ROOT/target/debug/wavex"
fi
ENGINE_BIN="${ENGINE_BIN:-$(dirname "$BIN")/wavex-engine}"
if [[ "$PROFILE" == "release" ]] && LC_ALL=C grep -aqE 'VM[\\/]src[\\/]l[a-z]+\.cpp' "$ENGINE_BIN"; then
  echo "$ENGINE_BIN was built with Luau's asserts: build it with LUAU_CXXFLAGS=-DNDEBUG" >&2
  exit 1
fi

rm -rf "$STAGE" "$TARBALL"
mkdir -p "$STAGE"
install -m 755 "$BIN" "$STAGE/wavex"
install -m 755 "$ENGINE_BIN" "$STAGE/wavex-engine"
install -m 644 "$ROOT/dist/wavex.desktop" "$STAGE/wavex.desktop"
install -m 644 "$ROOT/dist/wavex.png" "$STAGE/wavex.png"
install -m 644 "$ROOT/LICENSE" "$ROOT/THIRD_PARTY_NOTICES.md" "$STAGE/"
mkdir -p "$STAGE/licenses/fonts"
cp "$ROOT/assets/fonts/licenses/"* "$STAGE/licenses/fonts/"
cp "$ROOT/crates/voice/NOTICE.md" "$STAGE/licenses/speech-models.txt"
if [[ -n "$ZGX_VERSION" ]]; then
  rsync -a --exclude '.zgx/' --exclude '/tests/' --exclude '.lock' --exclude '.DS_Store' \
    "$ROOT/apps/zgx/ui/" "$STAGE/ui/"
  rsync -a --exclude '.zgx/' --exclude '.DS_Store' \
    "$ROOT/apps/zgx/plugins-builtin/" "$STAGE/plugins-builtin/"
  for dir in "$STAGE/plugins-builtin/"*/; do
    cp "$ROOT/apps/zgx/plugins-sdk/wavex.luau" "$dir/wavex.luau"
  done
  cp "$ROOT/apps/zgx/fonts/"*-OFL.txt "$STAGE/licenses/fonts/"
  rm -rf "$OUT_DIR/.stable"
fi

cat >"$STAGE/install.sh" <<'INSTALL'
#!/usr/bin/env bash
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
VERSION="__VERSION__"
# Advisory only. Desktop and headless use do not require a local VM.
kvm_notice() {
  case "$1" in
    missing) echo "note: /dev/kvm is missing. Local VMs need KVM. Wavex still runs without it." >&2 ;;
    denied) echo "note: Local VMs need read and write access to /dev/kvm. Wavex still runs without it." >&2 ;;
  esac
}
kvm=accessible
if [ ! -c /dev/kvm ]; then
  kvm=missing
elif [ ! -r /dev/kvm ] || [ ! -w /dev/kvm ]; then
  kvm=denied
fi
kvm_notice "$kvm"

APP_ROOT="$HOME/.wavex/app"
case "$VERSION" in
  *-beta.*) DEST="$APP_ROOT/beta-$VERSION" ;;
  *) DEST="$APP_ROOT/$VERSION" ;;
esac
mkdir -p "$APP_ROOT"
if [ ! -x "$DEST/wavex" ]; then
  STAGE="$(mktemp -d "$APP_ROOT/.install-$VERSION-XXXXXX")"
  cp -R "$HERE/." "$STAGE/"
  rm -rf "$DEST"
  mv "$STAGE" "$DEST"
fi
if ! "$DEST/wavex" --version >/dev/null; then
  echo "Wavex could not start; see the loader error above. Install the missing runtime libraries (including ALSA, libasound.so.2), then retry." >&2
  exit 1
fi
ln -sfn "$DEST" "$APP_ROOT/current"
mkdir -p "$HOME/.local/bin"
ln -sfn "$APP_ROOT/current/wavex" "$HOME/.local/bin/wavex"

install_desktop_entry() {
  src="$1"
  app="$2"
  [ -f "$src/wavex.desktop" ] && [ -f "$src/wavex.png" ] || return 1
  case "${XDG_DATA_HOME:-}" in
    /*) data_home="$XDG_DATA_HOME" ;;
    *) data_home="$HOME/.local/share" ;;
  esac
  apps_dir="$data_home/applications"
  icon_dir="$data_home/icons/hicolor/1024x1024/apps"
  bin="$app/current/wavex"
  icon="$app/current/wavex.png"
  case "$bin" in
    *[!A-Za-z0-9_./-]*)
      exec_bin="\"$(printf '%s' "$bin" | sed -e 's/\\/\\\\\\\\/g' -e 's/["`$]/\\\\&/g' -e 's/%/%%/g')\""
      ;;
    *) exec_bin="$bin" ;;
  esac
  try_bin="$(printf '%s' "$bin" | sed 's/\\/\\\\/g')"
  icon_val="$(printf '%s' "$icon" | sed 's/\\/\\\\/g')"

  mkdir -p "$apps_dir" "$icon_dir" || return 1
  entry_tmp="$apps_dir/.wavex.desktop.$$"
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in
      Exec=*) printf 'Exec=%s %%u\n' "$exec_bin" ;;
      TryExec=*) printf 'TryExec=%s\n' "$try_bin" ;;
      Icon=*) printf 'Icon=%s\n' "$icon_val" ;;
      *) printf '%s\n' "$line" ;;
    esac
  done <"$src/wavex.desktop" >"$entry_tmp" || { rm -f "$entry_tmp"; return 1; }
  mv -f "$entry_tmp" "$apps_dir/wavex.desktop" || { rm -f "$entry_tmp"; return 1; }
  cp "$src/wavex.png" "$icon_dir/.wavex.png.$$" \
    && mv -f "$icon_dir/.wavex.png.$$" "$icon_dir/wavex.png" || return 1

  command -v update-desktop-database >/dev/null 2>&1 \
    && update-desktop-database "$apps_dir" >/dev/null 2>&1 || true
  [ -f "$data_home/icons/hicolor/icon-theme.cache" ] \
    && command -v gtk-update-icon-cache >/dev/null 2>&1 \
    && gtk-update-icon-cache -q -t -f "$data_home/icons/hicolor" >/dev/null 2>&1 || true
  return 0
}
install_desktop_entry "$HERE" "$APP_ROOT" \
  || echo "warn: could not install the desktop entry — Wavex won't appear in application launchers"

echo "Installed Wavex $VERSION. It updates itself from now on."
case ":$PATH:" in
  *":$HOME/.local/bin:"*) ;;
  *) echo "Add ~/.local/bin to your PATH to run \`wavex\` from a terminal." ;;
esac
INSTALL
sed -i "s/__VERSION__/$VERSION/" "$STAGE/install.sh"
chmod 755 "$STAGE/install.sh"

tar -czf "$TARBALL" -C "$OUT_DIR" "$(basename "$STAGE")"
rm -rf "$STAGE"
echo "packaged: $TARBALL"
tar -tzf "$TARBALL"
