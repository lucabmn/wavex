#!/usr/bin/env bash
set -euo pipefail
umask 077

die() { echo "cloud-dev: $*" >&2; exit 1; }
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
MODE="${MODE:-local}"
EDGE_PORT="${EDGE_PORT:-27699}"
GUI_PORT="${GUI_PORT:-27861}"
CALLBACK_PORT="${CALLBACK_PORT:-27862}"
SESSION_PORT_BASE="${SESSION_PORT_BASE:-27900}"
case "$MODE" in local | boat) ;; *) die "MODE must be local or boat" ;; esac
case "$(uname -s)" in Linux | Darwin) ;; *) die "requires Unix process groups, POSIX paths and lsof (Linux or macOS)" ;; esac
for tool in node cargo curl openssl lsof; do
  command -v "$tool" >/dev/null || die "missing $tool"
done
WRANGLER="$ROOT/edge/node_modules/.bin/wrangler"
[[ -x "$WRANGLER" ]] || die "missing local Wrangler in edge/node_modules/.bin"

# Never let a malformed override fall back to a real IPC or sign-in port.
test_port() {
  [[ "$1" =~ ^[1-9][0-9]{3,4}$ ]] && (( $1 >= 1024 && $1 <= 65535 )) || return 1
  case "$1" in 27642|27654|27741|27754|27755|27871) return 1 ;; esac
}
in_use() { lsof -nP -iTCP:"$1" -sTCP:LISTEN >/dev/null 2>&1; }
for port in "$EDGE_PORT" "$GUI_PORT" "$CALLBACK_PORT" "$SESSION_PORT_BASE"; do
  test_port "$port" || die "invalid or reserved port: $port"
done
[[ "$EDGE_PORT" != "$GUI_PORT" && "$EDGE_PORT" != "$CALLBACK_PORT" && "$GUI_PORT" != "$CALLBACK_PORT" ]] ||
  die "Edge, engine and callback need distinct ports"

for port in "$EDGE_PORT" "$GUI_PORT" "$CALLBACK_PORT"; do
  if in_use "$port"; then die "port $port is in use"; fi
done

RUN="$(date +%s)"
ORG_ID="org_clouddev"
USER_ID="${USER_ID:-user_cdboat}"
[[ "$MODE" == boat ]] || USER_ID="user_cd$RUN"
[[ "$USER_ID" =~ ^[A-Za-z0-9_-]+$ ]] || die "invalid test user"
BEARER="$USER_ID@$ORG_ID"
EDGE="http://127.0.0.1:$EDGE_PORT"
grep -Eq '^VAULT_KEK=.+' "$ROOT/edge/vault/.dev.vars" 2>/dev/null || {
  echo "edge/vault/.dev.vars needs VAULT_KEK (see edge/vault/README.md)" >&2
  exit 1
}
if [[ "$MODE" == boat ]]; then
  grep -Eq '^BOAT_API_KEY=.+' "$ROOT/edge/.dev.vars" 2>/dev/null || {
    echo "MODE=boat needs BOAT_API_KEY in edge/.dev.vars" >&2
    exit 1
  }
  VERSION="$(cat "$ROOT/target/package-dev/latest.txt" 2>/dev/null || true)"
  TARBALL="$ROOT/target/package-dev/wavex-$VERSION-linux-x86_64.tar.gz"
  [[ -n "$VERSION" && -f "$TARBALL" ]] || {
    echo "MODE=boat needs a Linux build: run scripts/build-linux-dev.sh" >&2
    exit 1
  }
  command -v cloudflared >/dev/null || { echo "MODE=boat needs cloudflared" >&2; exit 1; }
  # The account and Wrangler bucket persist. Don't reuse engine identities.
  base="${STATE:-/tmp/wavex-cloud-dev/boat}"
  [[ "$base" == /* ]] || die "STATE must be absolute"
  mkdir -p "$base"
  STATE="$(mktemp -d "$base/run.XXXXXXXX")"
elif [[ -n "${STATE:-}" ]]; then
  [[ "$STATE" =~ ^/[A-Za-z0-9._/-]+$ && "/$STATE/" != */../* ]] || die "use an absolute STATE suitable for Cloud checkout paths"
  mkdir -m 700 "$STATE" || die "STATE must be a new directory"
else
  STATE="$(mktemp -d /tmp/wavex-cloud-dev.XXXXXXXX)"
fi
mkdir -p "$STATE/gui/home" "$STATE/gui/data" "$STATE/projects" "$STATE/sessions" "$STATE/bin"

# Keep the CLI and the UI out of the user's shell, config directories and
# login environment. Only the window needs access to the display.
cat > "$STATE/bin/security" <<'SECURITY'
#!/bin/sh
case "$1" in find-generic-password | find-internet-password | delete-generic-password) exit 44 ;; esac
exit 1
SECURITY
chmod +x "$STATE/bin/security"
profile() {
  local home="$1/home" data="$1/data" port="$2"
  shift 2
  cd "$home/.."
  exec env -i PATH="$STATE/bin:$PATH" HOME="$home" USER=clouddev GIT_CONFIG_NOSYSTEM=1 \
    CLAUDE_CONFIG_DIR="$home/.claude" CODEX_HOME="$home/.codex" \
    WAVEX_NO_LOGIN_SHELL=1 WAVEX_DISABLE_ERROR_REPORTING=1 WAVEX_AUTO_UPDATE=0 WAVEX_RELEASES_URL="$EDGE/releases" \
    WAVEX_HARNESS=mock WAVEX_WORKOS_CLIENT_ID= WAVEX_WORKOS_API_BASE="$EDGE" WAVEX_CALLBACK_PORT="$CALLBACK_PORT" \
    WAVEX_EDGE_URL="$EDGE" WAVEX_DATA_DIR="$data" WAVEX_IPC_PORT="$port" "$@"
}

log() { printf '[cloud-dev %s] %s\n' "$(date +%H:%M:%S)" "$*"; }
# The persistent Boat account can be shared across runs. Neither creation time
# nor a new device in a list identifies the process that requested it.
boat_inventory() {
  local kind="$1" rows
  if rows="$(curl -q --noproxy '*' -fsS --max-time 10 "$EDGE/cloud/$ORG_ID/$kind" -H "Authorization: Bearer $BEARER" |
    node -e '
      const { sessions } = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
      if (!Array.isArray(sessions)) process.exit(1);
      const field = process.argv[1] === "agent-sessions" ? "agentId" : "chatId";
      const rows = sessions.map(s => {
        const values = [s[field], s.deviceId, s.state];
        if (!values.every(v => typeof v === "string" && /^[A-Za-z0-9_-]+$/.test(v))) process.exit(1);
        return "  " + values.join(" ") + (s.error ? " " + JSON.stringify(s.error) : "");
      });
      console.log([sessions.length, ...rows].join("\n"));
    ' "$kind" 2>/dev/null)"; then
    printf '%s: %s\n' "$kind" "$rows"
  else
    printf '%s: unknown (could not read the full list)\n' "$kind"
  fi
}
boat_report() {
  boat_inventory sessions
  boat_inventory agent-sessions
}
GUI_PID=""
ENGINE_PID=""
EDGE_PID=""
TUNNEL_PID=""
BOAT_READY=false
# With monitor mode each background command leads its own process group,
# including Wrangler's subprocesses. Never use PIDs from the filesystem.
set -m
alive() {
  [[ -n "$1" ]] && jobs -pr | grep -Fxq "$1"
}
stop_job() {
  local pid="$1"
  alive "$pid" || return 0
  kill -TERM -- "-$pid" 2>/dev/null || true
  for _ in 1 2 3 4 5; do
    alive "$pid" || break
    sleep 1
  done
  if alive "$pid"; then kill -KILL -- "-$pid" 2>/dev/null || true; fi
  wait "$pid" 2>/dev/null || true
}
guest_ids=()
guest_pids=()
cleanup() {
  trap '' INT TERM
  log "stopping"
  local i
  for ((i=0; i<${#guest_pids[@]}; i++)); do stop_job "${guest_pids[i]}"; done
  stop_job "$GUI_PID"
  stop_job "$ENGINE_PID"
  if [[ "$BOAT_READY" == true ]]; then
    log "WARNING: Boat machines may still incur charges. This run cannot verify ownership, so no machines were deleted."
    log "Remaining Boat machines (chat or agent ID, device ID, state). Review and remove your test machines in Wavex."
    boat_report
  fi
  stop_job "$TUNNEL_PID"
  stop_job "$EDGE_PID"
}
trap cleanup EXIT
trap 'exit 0' INT TERM

log "building wavex and wavex-zgx without beta"
TARGET="$ROOT/target/cloud-dev"
CLI="$TARGET/debug/wavex"
ZGX="$TARGET/debug/wavex-zgx"
unset WAVEX_BETA_VERSION WAVEX_ENGINE_VERSION CARGO_BUILD_TARGET RUSTFLAGS CARGO_ENCODED_RUSTFLAGS
(
  cd "$ROOT" && cargo build --locked --offline --target-dir "$TARGET" -q -p wavex --bin wavex &&
  cd "$ROOT/apps/zgx" && cargo build --locked --offline --target-dir "$TARGET" -q --no-default-features --bin wavex-zgx
) > "$STATE/build.log" 2>&1 || {
  tail -40 "$STATE/build.log"
  die "build failed; prepare both workspaces offline first"
}
[[ -x "$CLI" && -x "$ZGX" ]] || die "missing cloud-dev executable after build"
# The build may have taken minutes. Never reuse an Edge that appeared meanwhile.
if in_use "$EDGE_PORT"; then die "port $EDGE_PORT is in use"; fi

PROVIDER=fake
SANDBOX_EDGE="$EDGE"
if [[ "$MODE" == boat ]]; then
  log "WARNING: Boat exposes the dev Edge through a tunnel and machines may incur charges. No automatic deletion."
  PROVIDER=boat
  log "release $VERSION into the local edge's release bucket"
  for file in "$ROOT/target/package-dev/latest.txt" "$TARBALL"; do
    (cd "$ROOT/edge" && "$WRANGLER" r2 object put "wavex-releases/$(basename "$file")" \
      --file "$file" --local -c wrangler.jsonc) >> "$STATE/r2.log" 2>&1 || { tail -20 "$STATE/r2.log"; exit 1; }
  done
  log "tunnel to :$EDGE_PORT"
  cloudflared tunnel --no-autoupdate --url "$EDGE" > "$STATE/tunnel.log" 2>&1 &
  TUNNEL_PID=$!
  for _ in $(seq 1 60); do
    SANDBOX_EDGE="$(grep -oE 'https://[a-z0-9-]+\.trycloudflare\.com' "$STATE/tunnel.log" | head -1 || true)"
    [[ -n "$SANDBOX_EDGE" ]] && break
    sleep 1
  done
  [[ -n "$SANDBOX_EDGE" ]] || { tail -20 "$STATE/tunnel.log"; exit 1; }
  log "sandboxes reach the edge at $SANDBOX_EDGE"
fi

edge_command=("$WRANGLER")
local_vars=()
if [[ "$MODE" == local ]]; then
  # An explicit env file keeps the primary Worker out of edge/.dev.vars and
  # .env. The auxiliary Vault still reads its own .dev.vars.
  mkdir "$STATE/edge-home"
  : > "$STATE/edge.env"
  edge_command=(env -i PATH="$PATH" HOME="$STATE/edge-home" WRANGLER_SEND_METRICS=false "$WRANGLER")
  local_vars=(--env-file "$STATE/edge.env" --persist-to "$STATE/edge" --var "BOAT_API_KEY:" --var "CLOUD_PROJECTS_ROOT:$STATE/projects")
fi
openssl rand -hex 24 > "$STATE/admin-token"
local_vars+=(--var "ADMIN_TOKEN:$(cat "$STATE/admin-token")" --var "CLOUD_STARTING_CREDITS:600")
log "edge + vault on :$EDGE_PORT ($PROVIDER sandboxes)"
(cd "$ROOT/edge" && exec "${edge_command[@]}" dev -c wrangler.jsonc -c vault/wrangler.jsonc --port "$EDGE_PORT" \
  --ip 127.0.0.1 --local-upstream "127.0.0.1:$EDGE_PORT" --var AUTH_MODE:dev --var "SANDBOX_PROVIDER:$PROVIDER" \
  --var "CLOUD_EDGE_URL:$SANDBOX_EDGE" "${local_vars[@]}") </dev/null > "$STATE/wrangler.log" 2>&1 &
EDGE_PID=$!
edge_get() { curl -q --noproxy '*' -fsS --max-time 5 "$EDGE/$1" -H "Authorization: Bearer $BEARER"; }
health=""
for _ in $(seq 1 90); do
  alive "$EDGE_PID" || die "Wrangler stopped; see $STATE/wrangler.log"
  if health="$(curl -q --noproxy '*' -sf --max-time 3 "$EDGE/health")"; then break; fi
  sleep 2
done
node -e 'const r = JSON.parse(require("node:fs").readFileSync(0, "utf8")); if (r.ok !== true || r.auth !== "dev") process.exit(1)' \
  <<< "$health" 2>/dev/null || die "expected a local dev Edge; see $STATE/wrangler.log"
if [[ "$MODE" == local ]]; then
  edge_get dev/cloud/fake-sandboxes | node -e '
    if (!Array.isArray(JSON.parse(require("node:fs").readFileSync(0, "utf8")).sandboxes)) process.exit(1);
  ' 2>/dev/null || die "local Edge does not expose the fake provider"
fi
if [[ "$MODE" == boat ]]; then
  for _ in $(seq 1 90); do
    served="$(curl -sf "$SANDBOX_EDGE/releases/latest.txt" || true)"
    [[ "$served" == "$VERSION" ]] && break
    sleep 2
  done
  [[ "$served" == "$VERSION" ]] || { echo "the tunnel doesn't serve release $VERSION (got '$served')" >&2; exit 1; }
  log "the tunnel serves release $VERSION"
  BOAT_READY=true
fi

# ZGX's managed launcher removes WAVEX_EDGE_TOKEN. Start the engine
# ourselves and let the development window read its private ipc-token.
log "test engine as $USER_ID (data: $STATE/gui/data)"
profile "$STATE/gui" "$GUI_PORT" WAVEX_EDGE_TOKEN="$BEARER" WAVEX_ORG_ID="$ORG_ID" \
  WAVEX_DEVICE_NAME="Cloud dev" RUST_LOG="${GUI_RUST_LOG:-warn}" "$CLI" headless \
  </dev/null > "$STATE/gui/engine.log" 2>&1 &
ENGINE_PID=$!
engine_ready() {
  alive "$ENGINE_PID" && [[ -s "$STATE/gui/data/ipc-token" ]] &&
    lsof -nP -a -p "$ENGINE_PID" -iTCP:"$GUI_PORT" -sTCP:LISTEN >/dev/null 2>&1
}
for _ in $(seq 1 60); do
  alive "$ENGINE_PID" || break
  engine_ready && break
  sleep 1
done
engine_ready || die "test engine did not open its IPC port; see $STATE/gui/engine.log"
check_services() {
  alive "$EDGE_PID" || die "Wrangler stopped; see $STATE/wrangler.log"
  alive "$ENGINE_PID" || die "test engine stopped; see $STATE/gui/engine.log"
}
check_services
log "opening wavex-zgx main"
profile "$STATE/gui" "$GUI_PORT" DISPLAY="${DISPLAY:-}" WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-}" \
  XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-}" XAUTHORITY="${XAUTHORITY:-$HOME/.Xauthority}" \
  WAVEX_ZGX_ENGINE_SPAWN=0 WAVEX_ZGX_ENGINE_PORT="$GUI_PORT" WAVEX_ZGX_ENGINE_DATA="$STATE/gui/data" \
  WAVEX_ZGX_ENGINE_HOME="$STATE/gui/home" WAVEX_ZGX_EDGE="$EDGE" WAVEX_ZGX_WORKOS_CLIENT=cloud-dev \
  WAVEX_ZGX_CALLBACK_PORT="$CALLBACK_PORT" WAVEX_ZGX_NO_BROWSER=1 WAVEX_ZGX_UI="$ROOT/apps/zgx/ui" \
  "$ZGX" main </dev/null > "$STATE/gui/ui.log" 2>&1 &
GUI_PID=$!

if [[ "$MODE" == boat ]]; then
  log "ready — Boat machines may incur charges. Remove your test machines in Wavex before stopping. Ctrl-C only reports remaining machines."
  last=""
  while alive "$GUI_PID"; do
    check_services
    now="$(boat_report)"
    [[ "$now" != "$last" ]] && log "$now"
    last="$now"
    sleep 5
  done
  wait "$GUI_PID" || die "wavex-zgx failed; see $STATE/gui/ui.log"
  log "the Wavex window closed"
  exit 0
fi

# The snapshot is global. Accept only the current test account and a
# loopback enrollment, and never pass through arbitrary WAVEX_* overrides.
snapshot() {
  edge_get dev/cloud/fake-sandboxes | node -e '
    const [edge, owner, projects] = process.argv.slice(1);
    const { sandboxes } = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
    if (!Array.isArray(sandboxes)) process.exit(1);
    const seen = new Set();
    for (const { id, state, env: e } of sandboxes) {
      if (!["provisioning", "ready"].includes(state)) continue;
      const enroll = e.WAVEX_RUNNER_ENROLL;
      if (typeof enroll !== "string" || !enroll) process.exit(1);
      if (!enroll.startsWith(owner)) continue;
      const agent = e.WAVEX_CLOUD_AGENT;
      const chat = e.WAVEX_CLOUD_CHAT;
      const account = e.WAVEX_CLOUD_ACCOUNT;
      const valid = v => typeof v === "string" && /^[A-Za-z0-9_-]+$/.test(v);
      const [device, code, extra] = enroll.slice(owner.length).split(".");
      if (!valid(id) || seen.has(id) || !valid(device) || !device.startsWith("cloud-") ||
          !valid(code) || extra !== undefined || !valid(account) || e.WAVEX_EDGE_URL !== edge ||
          e.WAVEX_DEVICE_PLATFORM !== "cloud" || !valid(agent ?? chat) ||
          (agent !== undefined) === (chat !== undefined) ||
          device.startsWith("cloud-agent-") !== (agent !== undefined)) process.exit(1);
      seen.add(id);
      const fields = [id, "WAVEX_RUNNER_ENROLL=" + enroll, "WAVEX_CLOUD_ACCOUNT=" + account];
      if (agent) fields.push("WAVEX_CLOUD_AGENT=" + agent);
      else {
        const path = e.WAVEX_CLOUD_PATH;
        const repo = e.WAVEX_CLOUD_REPO;
        const branch = e.WAVEX_CLOUD_BRANCH;
        if (typeof path !== "string" || !path.startsWith(projects + "/") ||
            !/^(?!\.{1,2}$)[A-Za-z0-9_.-]+$/.test(path.slice(projects.length + 1)) ||
            typeof repo !== "string" || !/^https:\/\/[A-Za-z0-9.-]+(\/[A-Za-z0-9._-]+)+$/.test(repo) ||
            typeof branch !== "string" || !/^[A-Za-z0-9._/-]+$/.test(branch) || branch.includes("..")) process.exit(1);
        fields.push("WAVEX_CLOUD_CHAT=" + chat, "WAVEX_CLOUD_PATH=" + path,
          "WAVEX_CLOUD_REPO=" + repo, "WAVEX_CLOUD_BRANCH=" + branch);
      }
      console.log(fields.join("\t"));
    }
  ' "$EDGE" "$ORG_ID.$USER_ID." "$STATE/projects" 2>/dev/null
}

next_port="$SESSION_PORT_BASE"
start_session() {
  local index="$1" id="$2" dir="$STATE/sessions/$2"
  shift 2
  mkdir -p "$dir/home" "$dir/data"
  while (( next_port <= 65535 )); do
    if test_port "$next_port" && [[ "$next_port" != "$GUI_PORT" && "$next_port" != "$EDGE_PORT" &&
      "$next_port" != "$CALLBACK_PORT" ]] && ! in_use "$next_port"; then break; fi
    next_port=$((next_port + 1))
  done
  (( next_port <= 65535 )) || die "no free test IPC port for $id"
  profile "$dir" "$next_port" WAVEX_DEVICE_PLATFORM=cloud WAVEX_DEVICE_NAME="Cloud session" \
    RUST_LOG=info "$@" "$CLI" headless </dev/null >> "$dir/engine.log" 2>&1 &
  guest_pids[index]=$!
  guest_ids[index]="$id"
  log "starting session $id (:$next_port, log $dir/engine.log)"
  next_port=$((next_port + 1))
}

log "local processes only; Ctrl-C to stop"
while alive "$GUI_PID"; do
  check_services
  sandboxes="$(snapshot)" || die "cannot verify the local fake sandbox list"
  for ((i=0; i<${#guest_ids[@]}; i++)); do
    id="${guest_ids[i]}"
    if [[ -n "$id" ]] && ! grep -q "^$id"$'\t' <<< "$sandboxes"; then
      stop_job "${guest_pids[i]}"
      guest_ids[i]=""
      guest_pids[i]=""
      log "session stopped: $id"
    fi
  done
  while IFS=$'\t' read -r -a fields; do
    [[ -n "${fields[0]:-}" ]] || continue
    for ((i=0; i<${#guest_ids[@]}; i++)); do
      [[ "${guest_ids[i]}" == "${fields[0]}" ]] && break
    done
    if (( i == ${#guest_ids[@]} )); then
      start_session "$i" "${fields[@]}"
    elif ! alive "${guest_pids[i]}"; then
      die "guest ${fields[0]} stopped unexpectedly; see $STATE/sessions/${fields[0]}/engine.log"
    fi
  done <<< "$sandboxes"
  sleep 2
done
wait "$GUI_PID" || die "wavex-zgx failed; see $STATE/gui/ui.log"
log "the Wavex window closed"
