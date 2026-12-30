#!/usr/bin/env bash
# Run from the repository root. No network, repository mutations or dispatches.
set -euo pipefail

grep -Eq 'apt-packages:.*libasound2-dev' .github/workflows/release-profile-tests.yml
step=$(tr -d '\r' < .github/workflows/cursor-sdk-update.yml |
  sed -n '/^          if \[ -z .*gh pr list/,$p' | sed 's/^          //')
test -n "$step"
export RUNNER_TEMP
RUNNER_TEMP=$(mktemp -d)
trap 'rm -f "$RUNNER_TEMP/cursor-sdk-pr.md"; rmdir "$RUNNER_TEMP"' EXIT
export GITHUB_SERVER_URL=https://example.test GITHUB_REPOSITORY=team/project
branch=automation/cursor-sdk-update
gh() {
  case "$1 $2" in
    "pr list") return 0 ;;
    "pr create") echo "$reply" >&2; return "$status" ;;
    "workflow run") echo dispatched ;;
    *) exit 2 ;;
  esac
}

reply="GraphQL: GitHub Actions is not permitted to create or approve pull requests (createPullRequest)"
status=1
out=$(eval "$step")
[[ "$out" == *'::notice::'*"https://example.test/team/project/compare/main...$branch"* ]]
reply="transport failure"
if (eval "$step") >/dev/null 2>&1; then exit 1; fi
status=0
reply="opened"
out=$(eval "$step")
[[ "$out" == *opened*dispatched* ]]
