#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
known="$root/scripts/ci/zgx-known-failures.txt"

listed() { sed -n "s/^$1: //p" "$known"; }

case "${1:-}" in
  rust)
    skips=()
    while IFS= read -r name; do skips+=(--skip "$name"); done < <(listed rust)
    cd "$root/apps/zgx"
    exec cargo test --locked --bin wavex-zgx -- --exact ${skips[@]+"${skips[@]}"}
    ;;
  tests)
    skips=()
    while IFS= read -r name; do skips+=(--skip "$name"); done < <(listed tests)
    cd "$root/apps/zgx"
    exec cargo test --locked --no-fail-fast --test '*' -- --exact ${skips[@]+"${skips[@]}"}
    ;;
  ui)
    zgx="${2:-zgx}"
    scratch=
    case "$(uname -s)" in
      MINGW*|MSYS*|CYGWIN*)
        # Resolve explicit paths before changing directory. Bare names use PATH.
        case "$zgx" in
          */*|*\\*)
            if [[ ! -f "$zgx" ]]; then cd "$root/apps/zgx"; fi
            zgx="$(realpath "$zgx")"
            ;;
        esac
        cd "$root/apps/zgx"
        parent="$(cd "${TMPDIR:-/tmp}" && pwd -P)"
        scratch="$(mktemp -d "$parent/wavex-zgx.XXXXXXXXXX")"
        identity="$(stat -c '%d:%i' -- "$scratch")"
        cleanup_ui() {
          cd "$root/apps/zgx" || return 1
          if [[ -d "$scratch" && ! -L "$scratch" &&
                "${scratch%/*}" == "$parent" && "${scratch##*/}" == wavex-zgx.?????????? &&
                "$(realpath -e -- "$scratch")" == "$scratch" &&
                "$(stat -c '%d:%i' -- "$scratch")" == "$identity" ]]; then
            rm -rf -- "$scratch"
          else
            echo "::error::refusing to remove changed zgx test directory" >&2
            return 1
          fi
        }
        trap cleanup_ui EXIT
        node "$root/scripts/ci/zgx-windows-ui.mjs" "$scratch"
        cd "$scratch"
        log=results.log
        ;;
      *)
        cd "$root/apps/zgx"
        log="$(mktemp)"
        trap 'rm -f -- "$log"' EXIT
        ;;
    esac
    status=0
    "$zgx" test ui 2>&1 | tee "$log" | grep -vE '^warning: Luau was built with its asserts' || status=$?
    failed="$(awk '/^FAIL / {
      sub(/\r$/, "")
      if ($0 !~ /^FAIL .+ \([^()]*\)$/) exit 1
      sub(/^FAIL /, "")
      sub(/ \([^()]*\)$/, "")
      print
    }' "$log" | sort -u)" || {
      echo "::error::could not read all zgx UI failures"
      exit 1
    }
    expected="$(listed luau | sort -u)"
    new="$(comm -23 <(printf '%s\n' "$failed") <(printf '%s\n' "$expected") | sed '/^$/d')"
    fixed="$(comm -13 <(printf '%s\n' "$failed") <(printf '%s\n' "$expected") | sed '/^$/d')"
    ran="$(grep -cE '^(ok|FAIL) ' "$log" || true)"
    echo "zgx test ui: $ran tests, $(printf '%s' "$failed" | grep -c . || true) failed"
    if [ -n "$fixed" ]; then
      echo "::notice::known zgx UI failures that passed (delete them from scripts/ci/zgx-known-failures.txt):"
      printf '  %s\n' "$fixed"
    fi
    if [ -n "$new" ]; then
      echo "::error::zgx UI tests that failed and aren't known failures:"
      printf '  %s\n' "$new"
      exit 1
    fi
    if [[ "$status" -gt 1 ]]; then
      echo "::error::zgx test ui exited $status"
      exit 1
    fi
    if [ "$ran" -eq 0 ] || { [ "$status" -ne 0 ] && [ -z "$failed" ]; }; then
      echo "::error::zgx test ui exited $status with no test failures to show for it"
      exit 1
    fi
    ;;
  *)
    echo "usage: $0 rust | tests | ui [zgx]" >&2
    exit 2
    ;;
esac
