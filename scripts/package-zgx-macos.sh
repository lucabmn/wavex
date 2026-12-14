#!/usr/bin/env bash

set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
command -v cargo >/dev/null 2>&1 || PATH="$HOME/.cargo/bin:$PATH"
die() { echo "$*" >&2; exit 1; }

WORKSPACE="$(grep -m1 '^version' "$ROOT/Cargo.toml" | sed 's/.*"\(.*\)".*/\1/')"
VERSION="${ZGX_VERSION:-}"
[[ "$VERSION" =~ ^([0-9]+\.[0-9]+\.[0-9]+)(-beta\.([0-9]+))?$ ]] ||
  die "ZGX_VERSION must be <x.y.z> or <x.y.z>-beta.<n>, not '$VERSION'"
CORE="${BASH_REMATCH[1]}"
NUMBER="${BASH_REMATCH[3]}"
[[ "$CORE" == "$WORKSPACE" ]] || die "ZGX_VERSION $VERSION isn't the workspace's $WORKSPACE or a beta of it"
ARCH="$(uname -m)"
OUT_DIR="$ROOT/target/package-zgx"
APP="$OUT_DIR/Wavex.app"
DMG="$OUT_DIR/wavex-$VERSION-macos-$ARCH.dmg"
APP_TARBALL="$OUT_DIR/wavex-$VERSION-macos-$ARCH-app.tar.gz"
ENTITLEMENTS="$ROOT/dist/macos/Wavex.entitlements"
engine_entitlements() {
  case "$1" in
    0) echo Wavex.entitlements ;;
    1)
      if [[ -z "$2" || "$2" == "-" ]]; then
        echo "WAVEX_SIGN_HYPERVISOR=1 requires an authorized signing identity" >&2
        return 1
      fi
      echo Wavex-Hypervisor.entitlements ;;
    *) echo "WAVEX_SIGN_HYPERVISOR must be 0 or 1" >&2; return 1 ;;
  esac
}
ENGINE_ENTITLEMENTS="$ROOT/dist/macos/$(engine_entitlements "${WAVEX_SIGN_HYPERVISOR:-0}" "${CODESIGN_IDENTITY:-}")"
read -r -a CARGO_EXTRA <<<"${CARGO_FLAGS:-}"
mkdir -p "$OUT_DIR"

ENGINE_SRC="${ZGX_ENGINE:-}"
[[ -n "$ENGINE_SRC" ]] || die "ZGX_ENGINE: a built engine, a Wavex.app, its app tarball or its Wavex Engine"
ENGINE_BIN="$ENGINE_SRC"
if [[ "$ENGINE_SRC" == *.tar.gz ]]; then
  UNPACK="$OUT_DIR/.stable"
  rm -rf "$UNPACK" && mkdir -p "$UNPACK"
  tar -xzf "$ENGINE_SRC" -C "$UNPACK"
  ENGINE_SRC="$UNPACK/Wavex.app"
fi
[[ -d "$ENGINE_SRC" ]] && ENGINE_BIN="$ENGINE_SRC/Contents/MacOS/Wavex Engine"
[[ -x "$ENGINE_BIN" ]] || die "no engine at $ENGINE_BIN"
ENGINE_VERSION="$("$ENGINE_BIN" --version | sed -n 's/^wavex-engine //p')"
[[ "$ENGINE_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-beta\.[0-9]+)?$ ]] || die "$ENGINE_BIN didn't say its version"
LC_ALL=C grep -aq "Multi-device controller for coding agents" "$ENGINE_BIN" ||
  die "the $ENGINE_VERSION engine predates the shared command line"
! LC_ALL=C grep -aqE 'VM[\\/]src[\\/]l[a-z]+\.cpp' "$ENGINE_BIN" ||
  die "$ENGINE_BIN was built with Luau's asserts: build it with LUAU_CXXFLAGS=-DNDEBUG"

ZGX_BIN="${ZGX_BIN:-}"
if [[ -z "$ZGX_BIN" ]]; then
  target_dir="${ZGX_TARGET_DIR:-$ROOT/apps/zgx/target}"
  [[ "$target_dir" == /* ]] || target_dir="$PWD/$target_dir"
  (cd "$ROOT/apps/zgx" && WAVEX_BETA_VERSION="$VERSION" cargo build --release ${CARGO_EXTRA[@]+"${CARGO_EXTRA[@]}"} \
    --features beta --target-dir "$target_dir")
  ZGX_BIN="$target_dir/release/wavex-zgx"
fi
[[ "$("$ZGX_BIN" --version)" == "wavex $VERSION" ]] ||
  die "$ZGX_BIN isn't the $VERSION app (it says '$("$ZGX_BIN" --version)')"
! LC_ALL=C grep -aq "Luau was built with its asserts" "$ZGX_BIN" ||
  die "$ZGX_BIN was built with Luau's asserts: LUAU_CXXFLAGS=-DNDEBUG (apps/zgx/.cargo/config.toml) didn't reach it"
STAGING_MARKS='staging\.wavex\.sh|wavex-edge-staging|client_01M98DYBK2Z1JT0M79PYMM7EM1'
for bin in "$ZGX_BIN" "$ENGINE_BIN"; do
  if LC_ALL=C grep -aqE "$STAGING_MARKS" "$bin"; then
    echo "$bin carries staging's edge or sign-in client:" >&2
    LC_ALL=C grep -aoE "$STAGING_MARKS" "$bin" | sort -u >&2
    exit 1
  fi
done

rm -rf "$APP" "$DMG" "$APP_TARBALL"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
install -m 755 "$ZGX_BIN" "$APP/Contents/MacOS/wavex"
install -m 755 "$ENGINE_BIN" "$APP/Contents/MacOS/Wavex Engine"
STABLE_BUILD=9999
if [[ -n "$NUMBER" ]]; then
  (( 10#$NUMBER < STABLE_BUILD )) || die "beta number $NUMBER must stay below $STABLE_BUILD, the release's build"
fi
PLIST="$APP/Contents/Info.plist"
sed "s/__VERSION__/$CORE/" "$ROOT/dist/macos/Info.plist" >"$PLIST"
plutil -replace CFBundleVersion -string "$CORE.${NUMBER:-$STABLE_BUILD}" "$PLIST"
plutil -replace WavexEngineVersion -string "$ENGINE_VERSION" "$PLIST"
plutil -replace WavexVersion -string "$VERSION" "$PLIST"
plutil -replace LSMinimumSystemVersion -string "13.0" "$PLIST"
plutil -convert xml1 "$PLIST"
plutil -lint "$PLIST" >/dev/null

rsync -a --exclude '.zgx/' --exclude '/tests/' --exclude '.lock' --exclude '.DS_Store' \
  "$ROOT/apps/zgx/ui/" "$APP/Contents/Resources/ui/"
rsync -a --exclude '.zgx/' --exclude '.DS_Store' \
  "$ROOT/apps/zgx/plugins-builtin/" "$APP/Contents/Resources/plugins-builtin/"
for dir in "$APP/Contents/Resources/plugins-builtin/"*/; do
  cp "$ROOT/apps/zgx/plugins-sdk/wavex.luau" "$dir/wavex.luau"
done

mkdir -p "$APP/Contents/Resources/licenses/fonts"
cp "$ROOT/assets/fonts/licenses/"* "$ROOT/apps/zgx/fonts/"*-OFL.txt "$APP/Contents/Resources/licenses/fonts/"
cp "$ROOT/THIRD_PARTY_NOTICES.md" "$ROOT/LICENSE" "$APP/Contents/Resources/licenses/"
cp "$ROOT/crates/voice/NOTICE.md" "$APP/Contents/Resources/licenses/speech-models.txt"

"$ROOT/scripts/macos-app-icon.sh" "$APP/Contents/Resources"

# A separate login item can pass --background to the main bundle without
# treating normal Finder launches or URL opens as sign-ins.
LOGIN="$APP/Contents/Library/LoginItems/Wavex Login.app"
mkdir -p "$LOGIN/Contents/MacOS"
clang -fobjc-arc -mmacosx-version-min=13.0 -framework AppKit "$ROOT/apps/zgx/native/login_item.m" \
  -o "$LOGIN/Contents/MacOS/Wavex Login"
cat >"$LOGIN/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>Wavex Login</string>
  <key>CFBundleIdentifier</key><string>codes.wavex.app.login</string>
  <key>CFBundleName</key><string>Wavex Login</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$CORE</string>
  <key>CFBundleVersion</key><string>$CORE.${NUMBER:-$STABLE_BUILD}</string>
  <key>LSBackgroundOnly</key><true/>
</dict>
</plist>
EOF
plutil -lint "$LOGIN/Contents/Info.plist" >/dev/null

if [[ -n "${CODESIGN_IDENTITY:-}" ]]; then
  codesign --force --options runtime --timestamp --sign "$CODESIGN_IDENTITY" "$LOGIN"
  codesign --entitlements "$ENGINE_ENTITLEMENTS" --force --options runtime --timestamp --sign "$CODESIGN_IDENTITY" --identifier codes.wavex.app.engine "$APP/Contents/MacOS/Wavex Engine"
  codesign --entitlements "$ENTITLEMENTS" --force --options runtime --timestamp --sign "$CODESIGN_IDENTITY" "$APP"
else
  codesign --force --sign - "$LOGIN"
  codesign --force --entitlements "$ENTITLEMENTS" --sign - --identifier codes.wavex.app.engine "$APP/Contents/MacOS/Wavex Engine"
  codesign --force --entitlements "$ENTITLEMENTS" --sign - "$APP"
fi
codesign --verify --strict --verbose=2 "$APP"

NOTARIZE=false
NOTARY_AUTH=()
if [[ -n "${NOTARY_KEY_PATH:-}" && -n "${NOTARY_KEY_ID:-}" && -n "${NOTARY_ISSUER_ID:-}" ]]; then
  NOTARY_AUTH=(--key "$NOTARY_KEY_PATH" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER_ID")
  NOTARIZE=true
elif [[ -n "${NOTARY_APPLE_ID:-}" && -n "${NOTARY_APPLE_PASSWORD:-}" && -n "${NOTARY_APPLE_TEAM_ID:-}" ]]; then
  NOTARY_AUTH=(--apple-id "$NOTARY_APPLE_ID" --password "$NOTARY_APPLE_PASSWORD" --team-id "$NOTARY_APPLE_TEAM_ID")
  NOTARIZE=true
fi
notarize() {
  xcrun notarytool submit "$1" "${NOTARY_AUTH[@]}" --wait
}

if $NOTARIZE; then
  ZIP="$OUT_DIR/wavex-notarize.zip"
  ditto -c -k --keepParent "$APP" "$ZIP"
  notarize "$ZIP"
  rm -f "$ZIP"
  xcrun stapler staple "$APP"
fi

tar -czf "$APP_TARBALL" -C "$OUT_DIR" Wavex.app
echo "packaged: $APP_TARBALL"
echo "size: $(du -sh "$APP" | cut -f1) ($(du -sk "$APP" | cut -f1) KB) · interface $(du -h "$APP/Contents/MacOS/wavex" | cut -f1) · engine $(du -h "$APP/Contents/MacOS/Wavex Engine" | cut -f1)"

if [[ "${ZGX_DMG:-1}" == "0" ]]; then
  exit 0
fi

python3 -c 'import dmgbuild' 2>/dev/null ||
  python3 -m pip install --quiet --user dmgbuild 2>/dev/null ||
  python3 -m pip install --quiet --user --break-system-packages dmgbuild

BG_TIFF="$OUT_DIR/dmg-background.tiff"
tiffutil -cathidpicheck "$ROOT/dist/macos/dmg-background.png" \
  "$ROOT/dist/macos/dmg-background@2x.png" -out "$BG_TIFF" >/dev/null 2>&1

VOLUME="Wavex${NUMBER:+ Beta}" APP="$APP" DMG="$DMG" BG_TIFF="$BG_TIFF" python3 - <<'PY'
import os
import dmgbuild

app = os.environ["APP"]
dmgbuild.build_dmg(
    filename=os.environ["DMG"],
    volume_name=os.environ["VOLUME"],
    settings={
        "format": "UDZO",
        "files": [app],
        "symlinks": {"Applications": "/Applications"},
        "icon": os.path.join(app, "Contents/Resources/wavex.icns"),
        "background": os.environ["BG_TIFF"],
        "show_status_bar": False,
        "show_tab_view": False,
        "show_toolbar": False,
        "show_pathbar": False,
        "show_sidebar": False,
        "default_view": "icon-view",
        # Window and icon geometry must match scripts/dmg-background.py.
        "window_rect": ((200, 120), (660, 400)),
        "icon_size": 104,
        "text_size": 12,
        "icon_locations": {"Wavex.app": (165, 195), "Applications": (495, 195)},
    },
)
PY
rm -f "$BG_TIFF"
if $NOTARIZE; then
  notarize "$DMG"
  xcrun stapler staple "$DMG"
fi
echo "packaged: $DMG"
