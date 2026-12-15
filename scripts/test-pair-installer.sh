#!/bin/sh
# Exercise the Linux installer without a network, live engine or user service.
set -eu
root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT
export HOME="$root/home" WAVEX_BASE_URL=https://invalid.example
export PATH="$root/bin:$PATH"
unset XDG_RUNTIME_DIR
mkdir -p "$HOME/.wavex/app/1.2.3" "$root/bin"
# Stand in for a controlling terminal even in CI.
sed "s|</dev/tty|<\"\$HOME/input\"|" "$(dirname "$0")/../edge/src/install.sh" >"$root/install.sh"
cat >"$root/bin/uname" <<'STUB'
#!/bin/sh
case "$1" in -s) echo Linux ;; -m) echo x86_64 ;; *) exit 1 ;; esac
STUB
cat >"$root/bin/curl" <<'STUB'
#!/bin/sh
[ "$2" = https://invalid.example/releases/latest.txt ] || exit 1
echo 1.2.3
STUB
cat >"$HOME/.wavex/app/1.2.3/wavex" <<'STUB'
#!/bin/sh
[ "$#" = 1 ] || exit 1
echo "$1" >>"$HOME/calls"
case "$1" in
  --version) ;;
  pair) read -r code && [ "$code" = ABCD-EFGH ] || exit 1 ;;
  headless) [ -e "$HOME/.wavex/app/current/wavex" ] ;;
  *) exit 1 ;;
esac
STUB
chmod +x "$root/bin/"* "$HOME/.wavex/app/1.2.3/wavex"
run() {
  sh "$root/install.sh" "$@" >"$root/out" 2>&1
}
if run --pair 'ABCD-EFGH'; then exit 1; fi
[ ! -e "$HOME/calls" ]
echo 'ABCD-EFGH;exit' >"$HOME/input"
if run --pair; then exit 1; fi
[ ! -e "$HOME/.wavex/app/current" ]
[ "$(cat "$HOME/calls")" = "$(printf '%s\n' --version pair)" ]
: >"$HOME/calls"
echo ABCD-EFGH >"$HOME/input"
run --pair || { cat "$root/out"; exit 1; }
[ "$(cat "$HOME/calls")" = "$(printf '%s\n' --version pair headless)" ]
if grep -q ABCD-EFGH "$root/out"; then exit 1; fi
: >"$HOME/calls"
run
[ "$(cat "$HOME/calls")" = --version ]
echo 'Pair installer checks passed.'
