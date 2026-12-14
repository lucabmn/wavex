import { validAgentId } from "./policy";

export const CLOUD_UNIT_NAME = "wavex-cloud.service";

export const CLOUD_BOOT_UNIT_NAME = "wavex-cloud-boot.service";
export const CLOUD_BOOT_UNIT = `[Unit]
Description=Start the Wavex Cloud engine when the machine comes back

[Service]
Type=oneshot
RemainAfterExit=yes
ExecStart=/bin/systemctl start --no-block ${CLOUD_UNIT_NAME}

[Install]
WantedBy=multi-user.target
`;

export const REPAIR_ENGINE_SCRIPT = `#!/bin/sh
# Wavex Cloud: put back a missing wavex-engine (edge/src/cloud/install-script.ts).
home="\${WAVEX_CLOUD_HOME:-$HOME}"
cur="$home/.wavex/app/current"
# A \`current\` naming no installed version (a machine restored from a snapshot
# got back the link from before an update that had removed its version):
# pointed at the newest version installed, or the unit can't start at all.
if [ ! -x "$cur/wavex" ]; then
  best="$(ls -1 "$home/.wavex/app" 2>/dev/null | grep -E '^[0-9]+[.][0-9]+[.][0-9]+' | sort -V |
    while read -r v; do [ -x "$home/.wavex/app/$v/wavex" ] && echo "$v"; done | tail -n 1)"
  [ -n "$best" ] && ln -sfn "$home/.wavex/app/$best" "$cur" &&
    echo "wavex cloud: current named a missing version; now $best"
fi
[ -x "$cur/wavex" ] || exit 0
[ -f "$cur/wavex-engine" ] && exit 0
dest="$(readlink -f "$cur")" || exit 0
ver="$(basename "$dest")"
case "$ver" in
  "" | *[!A-Za-z0-9._+-]*) exit 0 ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *) exit 0 ;;
esac
[ -n "\${WAVEX_EDGE_URL:-}" ] || exit 0
tmp="$(mktemp -d "$home/.wavex/.repair.XXXXXX")" || exit 0
trap 'rm -rf "$tmp"' EXIT
curl -fsSL --retry 3 --connect-timeout 15 --speed-limit 1048576 --speed-time 15 \\
  -o "$tmp/wavex.tar.gz" "$WAVEX_EDGE_URL/releases/wavex-$ver-linux-$arch.tar.gz" || exit 0
tar -xzf "$tmp/wavex.tar.gz" -C "$tmp" "wavex-$ver-linux-$arch/wavex-engine" || exit 0
chmod 755 "$tmp/wavex-$ver-linux-$arch/wavex-engine"
mv -f "$tmp/wavex-$ver-linux-$arch/wavex-engine" "$dest/wavex-engine"
echo "wavex cloud: put back wavex-engine for $ver"
`;

export const ENSURE_REPAIR =
  `{ h="\${WAVEX_CLOUD_HOME:-$HOME}"; r="$h/.wavex/repair-engine"; ` +
  `dd="\${WAVEX_CLOUD_UNIT_DIR:-/etc/systemd/system}/${CLOUD_UNIT_NAME}.d"; c=0; ` +
  `t="$(mktemp)" && printf %s '${btoa(REPAIR_ENGINE_SCRIPT)}' | base64 -d >"$t" && ` +
  `{ cmp -s "$t" "$r" || install -m 0700 "$t" "$r"; } && ` +
  `printf '[Service]\\nExecStartPre=-%s\\n' "$r" >"$t" && ` +
  `{ cmp -s "$t" "$dd/repair-engine.conf" || { sudo mkdir -p "$dd" && sudo install -m 0644 "$t" "$dd/repair-engine.conf" && c=1; }; } && ` +
  `printf '[Service]\\nOOMPolicy=continue\\n' >"$t" && ` +
  `{ cmp -s "$t" "$dd/oom-policy.conf" || { sudo mkdir -p "$dd" && sudo install -m 0644 "$t" "$dd/oom-policy.conf" && c=1; }; } && ` +
  `{ [ "$c" = 0 ] || sudo systemctl daemon-reload; }; ` +
  `rm -f "$t"; } >/dev/null 2>&1 || true`;

export const CLOUD_INSTALL_SCRIPT = `#!/bin/sh
# Wavex Cloud engine installer (edge/src/cloud/install-script.ts).
# POSIX sh, idempotent, provider-neutral.
set -eu

: "\${WAVEX_RUNNER_ENROLL:?WAVEX_RUNNER_ENROLL is required}"
: "\${WAVEX_EDGE_URL:?WAVEX_EDGE_URL is required}"

run_user="$(id -un)"
home="\${WAVEX_CLOUD_HOME:-$HOME}"
unit_dir="\${WAVEX_CLOUD_UNIT_DIR:-/etc/systemd/system}"
data="$home/.wavex"
app="$data/app"
unit="$unit_dir/${CLOUD_UNIT_NAME}"

# Everything this script writes is private to the sandbox user.
umask 077
mkdir -p "$app"

# One installer at a time: a retried step may overlap a still-running one.
exec 9>"$data/.cloud-install.lock"
flock 9

case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *) echo "wavex cloud install: unsupported architecture $(uname -m)" >&2; exit 1 ;;
esac

# (No pipefail in POSIX sh: a failed fetch yields an empty version, refused below.)
ver="$(curl -fsSL --retry 3 --max-time 30 "$WAVEX_EDGE_URL/releases/latest.txt" | tr -d '[:space:]')"
case "$ver" in
  "" | *[!A-Za-z0-9._+-]*) echo "wavex cloud install: bad release version '$ver'" >&2; exit 1 ;;
esac

restart=0
dest="$app/$ver"
# (Whole, its wavex-engine too: \`wavex headless\` runs it, and installs
# made before 2026-11-15 left it out.)
if [ -x "$dest/wavex" ] && [ -f "$dest/wavex-engine" ]; then
  echo "wavex $ver already installed"
else
  tmp="$(mktemp -d "$data/.download.XXXXXX")"
  trap 'rm -rf "$tmp"' EXIT
  # A stalled connection is dropped and redialed (curl retries the timeout):
  # without a floor one bad connection trickled for good, holding the lock
  # every retried install then queued behind.
  curl -fsSL --retry 3 --connect-timeout 15 --speed-limit 1048576 --speed-time 15 \\
    -o "$tmp/wavex.tar.gz" "$WAVEX_EDGE_URL/releases/wavex-$ver-linux-$arch.tar.gz"
  mkdir "$tmp/unpacked"
  tar -xzf "$tmp/wavex.tar.gz" -C "$tmp/unpacked" --strip-components=1
  # Probe before switching: a binary that cannot start must not replace one that can.
  "$tmp/unpacked/wavex" --version >/dev/null
  # (wavex-engine stays: \`wavex headless\` runs it. Without it the unit
  # exits at once and the machine never enrolls.)
  rm -rf "$dest"
  mv "$tmp/unpacked" "$dest"
fi
if [ "$(readlink "$app/current" 2>/dev/null || true)" != "$dest" ]; then
  ln -sfn "$dest" "$app/current"
  restart=1
fi

# EnvironmentFile for the unit (0600: it holds the one-time enrollment
# code): the session's identity and project, exactly as provisioned.
put() { if [ -n "$2" ]; then printf '%s=%s\\n' "$1" "$2"; fi; }
env_new="$(mktemp "$data/.env.XXXXXX")"
{
  put WAVEX_RUNNER_ENROLL "$WAVEX_RUNNER_ENROLL"
  put WAVEX_EDGE_URL "$WAVEX_EDGE_URL"
  printf 'WAVEX_DEVICE_NAME="%s"\\n' "\${WAVEX_DEVICE_NAME:-Cloud session}"
  put WAVEX_DEVICE_PLATFORM "\${WAVEX_DEVICE_PLATFORM:-cloud}"
  put WAVEX_CLOUD_ACCOUNT "\${WAVEX_CLOUD_ACCOUNT:-}"
  if [ -n "\${WAVEX_CLOUD_AGENT:-}" ]; then
    put WAVEX_CLOUD_AGENT "$WAVEX_CLOUD_AGENT"
  else
    put WAVEX_CLOUD_CHAT "\${WAVEX_CLOUD_CHAT:-}"
    put WAVEX_CLOUD_REPO "\${WAVEX_CLOUD_REPO:-}"
    put WAVEX_CLOUD_PATH "\${WAVEX_CLOUD_PATH:-}"
    put WAVEX_CLOUD_BRANCH "\${WAVEX_CLOUD_BRANCH:-}"
  fi
  put WAVEX_AUTO_UPDATE 1
  put HOME "$home"
} >"$env_new"
chmod 600 "$env_new"
if cmp -s "$env_new" "$data/env"; then
  rm -f "$env_new"
else
  mv -f "$env_new" "$data/env"
  restart=1
fi

unit_new="$(mktemp "$data/.unit.XXXXXX")"
cat >"$unit_new" <<UNIT
[Unit]
Description=Wavex Cloud engine
StartLimitIntervalSec=0

[Service]
User=$run_user
WorkingDirectory=$home
Environment=HOME=$home
EnvironmentFile=$data/env
ExecStart=$app/current/wavex headless
Restart=always
RestartSec=1
# A program an agent runs that the kernel kills for memory dies alone: the
# engine (and every chat on the machine) carries on. systemd's default stops
# the whole unit, so one runaway build or test restarted the engine.
OOMPolicy=continue

[Install]
WantedBy=multi-user.target
UNIT
if sudo cmp -s "$unit_new" "$unit"; then
  rm -f "$unit_new"
else
  sudo install -m 0644 "$unit_new" "$unit"
  rm -f "$unit_new"
  restart=1
fi

boot_new="$(mktemp "$data/.unit.XXXXXX")"
cat >"$boot_new" <<UNIT
${CLOUD_BOOT_UNIT}UNIT
if sudo cmp -s "$boot_new" "$unit_dir/${CLOUD_BOOT_UNIT_NAME}"; then
  rm -f "$boot_new"
else
  sudo install -m 0644 "$boot_new" "$unit_dir/${CLOUD_BOOT_UNIT_NAME}"
  rm -f "$boot_new"
fi

# A wavex-engine an update leaves out is put back before each start.
${ENSURE_REPAIR}
sudo systemctl daemon-reload
sudo systemctl enable ${CLOUD_UNIT_NAME} ${CLOUD_BOOT_UNIT_NAME} >/dev/null
sudo systemctl start ${CLOUD_BOOT_UNIT_NAME}
if [ "$restart" = 1 ]; then
  sudo systemctl restart ${CLOUD_UNIT_NAME}
else
  sudo systemctl start ${CLOUD_UNIT_NAME}
fi
echo "wavex cloud: $ver ready"
`;

const ENROLL_RE = /^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$/;
const ORIGIN_RE = /^https?:\/\/[A-Za-z0-9.-]+(:\d{1,5})?$/;
const ID_RE = /^[A-Za-z0-9_-]{1,128}$/;
const REPO_RE = /^https:\/\/[A-Za-z0-9.-]+(\/[A-Za-z0-9._-]+)+$/;
const PATH_RE = /^\/[A-Za-z0-9._\/-]{1,255}$/;
const BRANCH_RE = /^[A-Za-z0-9._\/-]{1,200}$/;

export const isEdgeOrigin = (value: string): boolean => ORIGIN_RE.test(value);
export const isRepoUrl = (value: string): boolean => REPO_RE.test(value) && !value.includes("..");
export const isCheckoutPath = (value: string): boolean => PATH_RE.test(value) && !value.split("/").includes("..");
export const isBranch = (value: string): boolean => BRANCH_RE.test(value) && !value.includes("..");

interface BaseEnv {
  readonly WAVEX_RUNNER_ENROLL: string;
  readonly WAVEX_EDGE_URL: string;
  readonly WAVEX_DEVICE_NAME: string;
  readonly WAVEX_DEVICE_PLATFORM: string;
  readonly WAVEX_CLOUD_ACCOUNT: string;
}

export interface SessionEnv extends BaseEnv {
  readonly WAVEX_CLOUD_CHAT: string;
  readonly WAVEX_CLOUD_REPO: string;
  readonly WAVEX_CLOUD_PATH: string;
  readonly WAVEX_CLOUD_BRANCH: string;
}

export interface AgentEnv extends BaseEnv {
  readonly WAVEX_CLOUD_AGENT: string;
}

const BASE_CHECKS: Record<keyof BaseEnv, (v: string) => boolean> = {
  WAVEX_RUNNER_ENROLL: (v) => ENROLL_RE.test(v),
  WAVEX_EDGE_URL: isEdgeOrigin,
  WAVEX_DEVICE_NAME: (v) => /^[A-Za-z0-9 ._-]{1,64}$/.test(v),
  WAVEX_DEVICE_PLATFORM: (v) => ID_RE.test(v),
  WAVEX_CLOUD_ACCOUNT: (v) => ID_RE.test(v)
};

const PROJECT_CHECKS: Record<keyof SessionEnv, (v: string) => boolean> = {
  ...BASE_CHECKS,
  WAVEX_CLOUD_CHAT: (v) => ID_RE.test(v),
  WAVEX_CLOUD_REPO: isRepoUrl,
  WAVEX_CLOUD_PATH: isCheckoutPath,
  WAVEX_CLOUD_BRANCH: isBranch
};

const checked = <T extends Record<keyof T, string>>(env: T, checks: Record<keyof T, (v: string) => boolean>) =>
  (Object.keys(checks) as (keyof T & string)[]).map((name) => {
    const value = env[name];
    if (typeof value !== "string" || !checks[name](value)) throw new Error(`bad ${name}`);
    return `${name}='${value}'`;
  });

export const installCommand = (env: SessionEnv | AgentEnv): string => {
  const assignments = "WAVEX_CLOUD_AGENT" in env
    ? checked(env, { ...BASE_CHECKS, WAVEX_CLOUD_AGENT: validAgentId })
    : checked(env, PROJECT_CHECKS);
  const script = btoa(CLOUD_INSTALL_SCRIPT);
  return (
    `f="$(mktemp)" && printf %s '${script}' | base64 -d >"$f" && ` +
    `{ ${assignments.join(" ")} sh "$f"; rc=$?; rm -f "$f"; exit $rc; }`
  );
};

export const RESTART_ENGINE_COMMAND = `sudo systemctl restart ${CLOUD_UNIT_NAME}`;

export const START_ENGINE_COMMAND =
  `${ENSURE_REPAIR}; ` +
  `sudo systemctl start --no-block ${CLOUD_UNIT_NAME} || ` +
  `{ sudo systemctl daemon-reload; sudo systemctl start --no-block ${CLOUD_UNIT_NAME}; }`;

export const QUIESCE_ENGINE_COMMAND = `"$HOME/.wavex/app/current/wavex" quiesce`;
export const QUIESCE_BUSY_EXIT = 75;

export const STOP_ENGINE_COMMAND = [
  `d="\${WAVEX_CLOUD_UNIT_DIR:-/etc/systemd/system}"`,
  `if [ -f "$d/${CLOUD_UNIT_NAME}" ] && t="$(mktemp)"; then`,
  `  if awk '/^After=network-online.target$/||/^Wants=network-online.target$/||/^StartLimitIntervalSec=/{next} ` +
    `/^RestartSec=5$/{print "RestartSec=1";next} {print} /^Description=Wavex Cloud engine$/{print "StartLimitIntervalSec=0"}' ` +
    `"$d/${CLOUD_UNIT_NAME}" >"$t" && grep -q '^ExecStart=' "$t"; then`,
  `    cmp -s "$t" "$d/${CLOUD_UNIT_NAME}" || sudo install -m 0644 "$t" "$d/${CLOUD_UNIT_NAME}"`,
  `  fi`,
  `  printf '%s' '${CLOUD_BOOT_UNIT}' >"$t"`,
  `  cmp -s "$t" "$d/${CLOUD_BOOT_UNIT_NAME}" || sudo install -m 0644 "$t" "$d/${CLOUD_BOOT_UNIT_NAME}"`,
  `  rm -f "$t"`,
  `  sudo systemctl daemon-reload`,
  `  sudo systemctl enable ${CLOUD_BOOT_UNIT_NAME} >/dev/null 2>&1`,
  `  sudo systemctl start ${CLOUD_BOOT_UNIT_NAME}`,
  `fi`,
  `sudo systemctl stop ${CLOUD_UNIT_NAME}`,
  `s=$?`,
  `sync`,
  `exit $s`
].join("\n");
