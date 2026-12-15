#!/bin/sh
set -eu

BASE="${WAVEX_BASE_URL:-https://wavex.codes}"
pair=0
case "$#:${1:-}" in
  0:) ;;
  1:--pair) pair=1 ;;
  *) echo "usage: install.sh [--pair]" >&2; exit 2 ;;
esac

os="$(uname -s)"
arch="$(uname -m)"
case "$os" in
  Linux) plat=linux ;;
  Darwin)
    echo "wavex install: on macOS, download the desktop app instead:" >&2
    echo "  $BASE/releases/latest.txt → $BASE/releases/wavex-<version>-macos-arm64.dmg" >&2
    exit 1
    ;;
  *)
    echo "wavex install: unsupported OS '$os' — only Linux for now." >&2
    exit 1
    ;;
esac
case "$arch" in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *)
    echo "wavex install: unsupported architecture '$arch'." >&2
    exit 1
    ;;
esac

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

# Read the restricted JSON written by release.yml using only sh builtins.
# Keys, versions and hashes are unescaped ASCII tokens. Reject ambiguous
# objects instead of searching for a nearby hash or treating names as regexes.
manifest_sha256() {
  json=$1
  whitespace="$(printf ' \t\r\n_')"
  whitespace=${whitespace%_}
  take() {
    json=${json#"${json%%[!"$whitespace"]*}"}
    case "$json" in
      "$1"*) json=${json#"$1"} ;;
      *) return 1 ;;
    esac
  }
  read_string() {
    take '"' || return 1
    value=${json%%\"*}
    case "$value" in ''|*[!A-Za-z0-9._+-]*) return 1 ;; esac
    json=${json#"$value"}
    take '"'
  }

  fields=' '
  names=' '
  digest=''
  release=''
  take '{' || return 1
  while :; do
    read_string && take ':' || return 1
    case "$fields" in *" $value "*) return 1 ;; esac
    fields="$fields$value "
    case "$value" in
      version) read_string || return 1; release=$value ;;
      files)
        take '{' || return 1
        while :; do
          read_string && take ':' && take '{' || return 1
          name=$value
          case "$names" in *" $name "*) return 1 ;; esac
          names="$names$name "
          read_string && [ "$value" = sha256 ] && take ':' && read_string && take '}' || return 1
          case "$value" in *[!0-9a-f]*) return 1 ;; esac
          [ "${#value}" = 64 ] || return 1
          if [ "$name" = "$3" ]; then digest=$value; fi
          take '}' && break
          take ',' || return 1
        done
        ;;
      *) read_string || return 1 ;;
    esac
    take '}' && break
    take ',' || return 1
  done
  take '' && [ -z "$json" ] && [ "$release" = "$2" ] && [ -n "$digest" ] || return 1
  printf '%s\n' "$digest"
}

ver="$(curl -fsSL "$BASE/releases/latest.txt")"
case "$ver" in
  ''|[!0-9]*|*[!A-Za-z0-9._+-]*|*..*) echo "wavex install: could not resolve latest version" >&2; exit 1 ;;
esac
file="wavex-$ver-$plat-$arch.tar.gz"
data_root="$HOME/.wavex"
app_root="$data_root/app"
dest="$app_root/$ver"
upgrading=0
if [ -e "$app_root/current" ] || [ -L "$app_root/current" ]; then
  upgrading=1
fi

if [ -x "$dest/wavex" ]; then
  echo "wavex $ver already downloaded — relinking."
else
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  echo "downloading wavex $ver ($plat-$arch)…"
  expected=''
  if manifest="$(curl -fsSL "$BASE/releases/manifest-$ver.json")"; then
    expected="$(LC_ALL=C manifest_sha256 "$manifest" "$ver" "$file")" || {
      echo "wavex install: invalid release manifest for $file" >&2
      exit 1
    }
  else
    # Older local mirrors may contain just latest.txt and the tarball.
    case "$?:$BASE" in
      37:file://*) echo "warn: no local release manifest for $file, skipping checksum verification" >&2 ;;
      *) echo "wavex install: could not fetch the release manifest for $ver" >&2; exit 1 ;;
    esac
  fi
  curl -fSL --progress-bar "$BASE/releases/$file" -o "$tmp/$file"
  if [ -n "$expected" ]; then
    if command -v sha256sum >/dev/null 2>&1; then
      actual="$(sha256sum "$tmp/$file")" || actual=''
    elif command -v shasum >/dev/null 2>&1; then
      actual="$(shasum -a 256 "$tmp/$file")" || actual=''
    else
      echo "wavex install: checksum verification requires sha256sum or shasum" >&2
      exit 1
    fi
    if [ "${actual%% *}" != "$expected" ]; then
      echo "wavex install: checksum verification failed for $file" >&2
      exit 1
    fi
  fi
  mkdir -p "$dest"
  tar -xzf "$tmp/$file" -C "$dest" --strip-components=1
fi

if ! "$dest/wavex" --version >/dev/null; then
  echo "wavex install: the downloaded executable could not start; see the loader error above." >&2
  echo "Install the missing runtime libraries (including ALSA, libasound.so.2), then rerun this installer." >&2
  exit 1
fi

# The shell may be reading this installer from a pipe. Never consume a
# line of script as a code. Claim before switching versions or starting
# a service, so an invalid code or an active engine leaves both alone.
if [ "$pair" = 1 ]; then
  "$dest/wavex" pair </dev/tty || {
    echo "wavex install: pairing failed. Use an interactive terminal, stop any running engine and retry with a valid code." >&2
    exit 1
  }
fi

ln -sfn "$dest" "$app_root/current"
mkdir -p "$HOME/.local/bin"
ln -sf "$app_root/current/wavex" "$HOME/.local/bin/wavex"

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
install_desktop_entry "$dest" "$app_root" \
  || echo "warn: could not install the desktop entry — Wavex won't appear in application launchers"

service=manual
if command -v systemctl >/dev/null 2>&1 && [ -n "${XDG_RUNTIME_DIR:-}" ]; then
  case "${XDG_CONFIG_HOME:-}" in
    /*) unit_dir="$XDG_CONFIG_HOME/systemd/user" ;;
    *) unit_dir="$HOME/.config/systemd/user" ;;
  esac
  mkdir -p "$unit_dir"
  unit="$unit_dir/wavex.service"
  candidate="$(mktemp "$unit_dir/.wavex.service.XXXXXX")"
  cat >"$candidate" <<'UNIT'
[Unit]
Description=Wavex native headless engine
After=network-online.target
StartLimitIntervalSec=60
StartLimitBurst=5

[Service]
ExecStart=%h/.wavex/app/current/wavex headless
Restart=on-failure
RestartSec=5
EnvironmentFile=-%h/.wavex/env

[Install]
WantedBy=default.target
UNIT
  # A unit may be masked, provided elsewhere or customized by the user.
  # Create it without replacing anything, including a dangling symlink.
  service=preserved
  load_state="$(systemctl --user show --property=LoadState --value wavex.service 2>/dev/null)" || {
    # Accept an explicit unknown-unit result, never a failed manager query.
    [ "$?:$load_state" = 4:not-found ] || load_state=''
  }
  if [ "$upgrading" = 0 ] && [ "$load_state" = not-found ] && ln -T "$candidate" "$unit" 2>/dev/null; then
    rm -f "$candidate"
    systemctl --user daemon-reload
    systemctl --user enable --now wavex.service
    service=running
    loginctl enable-linger "$USER" 2>/dev/null \
      || sudo -n loginctl enable-linger "$USER" 2>/dev/null \
      || echo "warn: could not enable linger — the engine stops when you log out (run: sudo loginctl enable-linger $USER)"
  # A drop-in can override even a byte-identical unit. is-enabled also
  # succeeds for static units, so check the reported state explicitly.
  elif [ "$upgrading" = 1 ] && [ "$load_state" = loaded ] && [ -f "$unit" ] && [ ! -L "$unit" ] \
    && cmp -s "$candidate" "$unit" \
    && fragment="$(systemctl --user show --property=FragmentPath --value wavex.service)" && [ "$fragment" = "$unit" ] \
    && dropins="$(systemctl --user show --property=DropInPaths --value wavex.service)" && [ -z "$dropins" ] \
    && enabled="$(systemctl --user is-enabled wavex.service)" && [ "$enabled" = enabled ] \
    && systemctl --user is-active --quiet wavex.service; then
    rm -f "$candidate"
    systemctl --user try-restart wavex.service
    service=running
  else
    rm -f "$candidate"
  fi
else
  echo "warn: systemd user session not available — run the engine manually with: wavex headless"
fi

command -v claude >/dev/null 2>&1 || \
  echo "note: Claude Code CLI not found — install it with: curl -fsSL https://claude.ai/install.sh | bash"

case ":$PATH:" in
  *":$HOME/.local/bin:"*) path_hint="" ;;
  *) path_hint=' (add ~/.local/bin to your PATH)' ;;
esac

echo ""
echo "✓ wavex $ver installed$path_hint"
echo ""
if [ "$pair" = 1 ]; then
  case "$service" in
    running) echo "Paired. Open Settings > Devices on your main computer to manage providers." ;;
    manual)
      echo "Paired. Running in the foreground. Keep this terminal open."
      "$dest/wavex" headless </dev/null
      ;;
    preserved) echo "Paired. Kept your service settings. Start your engine to connect (wavex headless)." ;;
  esac
  exit 0
fi
case "$service" in
  running)
    echo "the engine is running with the new version (local-only unless sync is enabled)."
    echo "  systemctl --user status wavex    check the service"
    echo ""
    echo "optional sync (local sessions stay local):"
    echo "  systemctl --user stop wavex"
    echo "  wavex login"
    echo "  systemctl --user restart wavex"
    ;;
  manual)
    echo "next: run the local-only engine with \`wavex headless\`."
    echo "optional sync: run \`wavex login\` before starting the engine."
    ;;
  preserved)
    echo "Kept your service settings. Check the engine with: systemctl --user status wavex.service"
    ;;
esac
