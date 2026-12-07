#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

skip=" codex_availability windows_native managed_install muse_account_live pi_live real_acp_lifecycle real_quiet_survey coordinator "
tests=()
for f in crates/harness/tests/*.rs crates/preview/tests/*.rs crates/doc/tests/*.rs; do
  name="$(basename "$f" .rs)"
  [[ "$skip" == *" $name "* ]] || tests+=(--test "$name")
done
for t in misc geometry session_publication restart_resume side_chats message_queue voice_runtime device_routing device_room plugin_services restart_hook; do
  tests+=(--test "$t")
done

exec cargo nextest run --config-file scripts/ci/nextest.toml --locked --no-fail-fast \
  -p wavex-harness -p wavex-engine -p wavex-sync -p wavex-update -p wavex-doc -p wavex-preview \
  -p wavex-mcp -p wavex-proto -p wavex-rpc -p wavex-orb -p wavex-voice-session -p wavex-voice-media \
  -p wavex-cli -p wavex-launch -p wavex-notify -p wavex-voice \
  --features wavex-harness/native-fixture \
  --lib --bins "${tests[@]}" \
  -E 'not ((package(wavex-proto) & not test(voice)) | (package(wavex-rpc) & kind(lib)))' "$@"
