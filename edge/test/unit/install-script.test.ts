import { execFileSync } from "node:child_process";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, readlinkSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir, userInfo } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  CLOUD_BOOT_UNIT,
  CLOUD_INSTALL_SCRIPT,
  REPAIR_ENGINE_SCRIPT,
  START_ENGINE_COMMAND,
  STOP_ENGINE_COMMAND,
  installCommand,
  type SessionEnv
} from "../../src/cloud/install-script";

const session = (enroll: string, edge = "https://edge.test", overrides: Partial<SessionEnv> = {}): SessionEnv => ({
  WAVEX_RUNNER_ENROLL: enroll,
  WAVEX_EDGE_URL: edge,
  WAVEX_DEVICE_NAME: "Cloud session",
  WAVEX_DEVICE_PLATFORM: "cloud",
  WAVEX_CLOUD_ACCOUNT: "cloud-account-1",
  WAVEX_CLOUD_CHAT: "chat-1",
  WAVEX_CLOUD_REPO: "https://github.com/acme/app.git",
  WAVEX_CLOUD_PATH: "/home/user/app",
  WAVEX_CLOUD_BRANCH: "main",
  ...overrides
});

let root: string;

const stub = (bin: string, name: string, body: string) => {
  const path = join(bin, name);
  writeFileSync(path, `#!/bin/sh\n${body}\n`);
  chmodSync(path, 0o755);
};

const setup = () => {
  root = mkdtempSync(join(tmpdir(), "wavex-cloud-install-"));
  const bin = join(root, "bin");
  const home = join(root, "home");
  const units = join(root, "units");
  const release = join(root, "release");
  for (const dir of [bin, home, units, join(release, "wavex-1.2.3-linux-x86_64")]) mkdirSync(dir, { recursive: true });
  const fakeWavex = join(release, "wavex-1.2.3-linux-x86_64", "wavex");
  writeFileSync(fakeWavex, "#!/bin/sh\necho wavex 1.2.3\n");
  chmodSync(fakeWavex, 0o755);
  writeFileSync(join(release, "wavex-1.2.3-linux-x86_64", "wavex-engine"), "#!/bin/sh\nexit 1\n");
  execFileSync("tar", ["-czf", join(release, "wavex.tar.gz"), "-C", release, "wavex-1.2.3-linux-x86_64"]);
  const log = join(root, "calls.log");
  writeFileSync(log, "");
  stub(bin, "curl", `echo "curl $*" >> "${log}"
out=""; url=""
while [ $# -gt 0 ]; do case "$1" in -o) out="$2"; shift 2;; -*) shift;; *) url="$1"; shift;; esac; done
case "$url" in
  */releases/latest.txt) echo "1.2.3" ;;
  */releases/wavex-1.2.3-linux-x86_64.tar.gz) cp "${join(release, "wavex.tar.gz")}" "$out" ;;
  *) exit 22 ;;
esac`);
  stub(bin, "sudo", `"$@"`);
  stub(bin, "systemctl", `echo "systemctl $*" >> "${log}"`);
  stub(bin, "sync", `echo "sync" >> "${log}"`);
  stub(bin, "flock", "exit 0");
  stub(bin, "uname", `[ "$1" = "-m" ] && echo x86_64 || /usr/bin/uname "$@"`);
  const script = join(root, "install.sh");
  writeFileSync(script, CLOUD_INSTALL_SCRIPT);
  const run = (enroll: string) =>
    execFileSync("sh", [script], {
      env: {
        PATH: `${bin}:/usr/bin:/bin`,
        ...session(enroll),
        WAVEX_CLOUD_HOME: home,
        WAVEX_CLOUD_UNIT_DIR: units
      },
      encoding: "utf8"
    });
  const calls = () => readFileSync(log, "utf8").trim().split("\n").filter(Boolean);
  const clearCalls = () => writeFileSync(log, "");
  return { home, units, run, calls, clearCalls };
};

beforeEach(() => {
  root = "";
});
afterEach(() => {
  if (root) rmSync(root, { recursive: true, force: true });
});

describe("cloud install script", { timeout: 60_000 }, () => {
  it("is ASCII (it travels base64-encoded via btoa) and carries its idempotency guards", () => {
    expect(/^[\x00-\x7f]*$/.test(CLOUD_INSTALL_SCRIPT)).toBe(true);
    for (const marker of ["#!/bin/sh", "set -eu", "umask 077", "flock 9", 'if [ -x "$dest/wavex" ]', "ln -sfn", "chmod 600", "cmp -s", "systemctl enable", "EnvironmentFile="]) {
      expect(CLOUD_INSTALL_SCRIPT).toContain(marker);
    }
  });

  it("installs once, converges on re-run, and restarts only on change", () => {
    const { home, units, run, calls, clearCalls } = setup();
    run("org.user.cloud-1.codeA");

    const data = join(home, ".wavex");
    expect(readlinkSync(join(data, "app", "current"))).toBe(join(data, "app", "1.2.3"));
    expect(existsSync(join(data, "app", "1.2.3", "wavex"))).toBe(true);
    expect(existsSync(join(data, "app", "1.2.3", "wavex-engine"))).toBe(true);
    expect(statSync(join(data, "repair-engine")).mode & 0o777).toBe(0o700);
    expect(readFileSync(join(data, "repair-engine"), "utf8")).toBe(REPAIR_ENGINE_SCRIPT);
    expect(readFileSync(join(units, "wavex-cloud.service.d", "repair-engine.conf"), "utf8")).toBe(
      `[Service]\nExecStartPre=-${join(data, "repair-engine")}\n`
    );
    expect(readFileSync(join(units, "wavex-cloud.service"), "utf8")).toContain("\nOOMPolicy=continue\n");
    const envFile = join(data, "env");
    expect(statSync(envFile).mode & 0o777).toBe(0o600);
    expect(readFileSync(envFile, "utf8")).toBe(
      [
        "WAVEX_RUNNER_ENROLL=org.user.cloud-1.codeA",
        "WAVEX_EDGE_URL=https://edge.test",
        'WAVEX_DEVICE_NAME="Cloud session"',
        "WAVEX_DEVICE_PLATFORM=cloud",
        "WAVEX_CLOUD_ACCOUNT=cloud-account-1",
        "WAVEX_CLOUD_CHAT=chat-1",
        "WAVEX_CLOUD_REPO=https://github.com/acme/app.git",
        "WAVEX_CLOUD_PATH=/home/user/app",
        "WAVEX_CLOUD_BRANCH=main",
        "WAVEX_AUTO_UPDATE=1",
        `HOME=${home}`,
        ""
      ].join("\n")
    );
    const unit = readFileSync(join(units, "wavex-cloud.service"), "utf8");
    expect(statSync(join(units, "wavex-cloud.service")).mode & 0o777).toBe(0o644);
    expect(unit).toContain(`User=${userInfo().username}`);
    expect(unit).toContain(`WorkingDirectory=${home}`);
    expect(unit).toContain(`EnvironmentFile=${envFile}`);
    expect(unit).toContain(`ExecStart=${join(data, "app", "current", "wavex")} headless`);
    expect(unit).toContain("Restart=always");
    expect(calls().filter((c) => c.startsWith("curl"))).toHaveLength(2);
    expect(calls().find((c) => c.includes(".tar.gz"))).toMatch(/--retry 3 .*--speed-limit \d+ --speed-time \d+/);
    expect(calls()).toContain("systemctl restart wavex-cloud.service");

    clearCalls();
    run("org.user.cloud-1.codeA");
    expect(calls().filter((c) => c.startsWith("curl"))).toHaveLength(1);
    expect(calls()).toContain("systemctl start wavex-cloud.service");
    expect(calls()).not.toContain("systemctl restart wavex-cloud.service");
    expect(calls()).toContain("systemctl enable wavex-cloud.service wavex-cloud-boot.service");
    expect(calls()).toContain("systemctl start wavex-cloud-boot.service");

    clearCalls();
    run("org.user.cloud-1.codeB");
    expect(readFileSync(envFile, "utf8")).toContain("WAVEX_RUNNER_ENROLL=org.user.cloud-1.codeB\n");
    expect(statSync(envFile).mode & 0o777).toBe(0o600);
    expect(calls()).toContain("systemctl restart wavex-cloud.service");
  });

  it("downloads again a version installed without its wavex-engine", () => {
    const { home, run, calls, clearCalls } = setup();
    run("org.user.cloud-1.codeA");
    const engine = join(home, ".wavex", "app", "1.2.3", "wavex-engine");
    rmSync(engine);
    clearCalls();
    run("org.user.cloud-1.codeA");
    expect(existsSync(engine)).toBe(true);
    expect(calls().filter((c) => c.includes(".tar.gz"))).toHaveLength(1);
  });

  it("puts back a wavex-engine an update left out, and does nothing once it's there", () => {
    const { home, run, calls, clearCalls } = setup();
    run("org.user.cloud-1.codeA");
    const data = join(home, ".wavex");
    const engine = join(data, "app", "1.2.3", "wavex-engine");
    const repair = () =>
      execFileSync("sh", [join(data, "repair-engine")], {
        env: { PATH: `${join(root, "bin")}:/usr/bin:/bin`, WAVEX_CLOUD_HOME: home, WAVEX_EDGE_URL: "https://edge.test" },
        encoding: "utf8"
      });
    rmSync(engine);
    clearCalls();
    expect(repair()).toContain("put back wavex-engine for 1.2.3");
    expect(existsSync(engine)).toBe(true);
    expect(statSync(engine).mode & 0o111).not.toBe(0);
    expect(calls().filter((c) => c.includes("/releases/wavex-1.2.3-linux-x86_64.tar.gz"))).toHaveLength(1);
    clearCalls();
    repair();
    expect(calls().filter((c) => c.startsWith("curl"))).toHaveLength(0);
    rmSync(engine);
    writeFileSync(join(root, "bin", "curl"), "#!/bin/sh\nexit 22\n");
    chmodSync(join(root, "bin", "curl"), 0o755);
    expect(() => repair()).not.toThrow();
    expect(existsSync(engine)).toBe(false);
  });

  it("doesn't wait for the network to start the engine, and starts it on boot without being asked", () => {
    const { units, run } = setup();
    run("org.user.cloud-1.codeA");
    const unit = readFileSync(join(units, "wavex-cloud.service"), "utf8");
    expect(unit).not.toContain("network-online");
    expect(unit).toContain("RestartSec=1\n");
    expect(unit).toContain("StartLimitIntervalSec=0\n");
    const boot = readFileSync(join(units, "wavex-cloud-boot.service"), "utf8");
    expect(boot).toBe(CLOUD_BOOT_UNIT);
    expect(boot).toContain("RemainAfterExit=yes\n");
    expect(boot).toContain("ExecStart=/bin/systemctl start --no-block wavex-cloud.service\n");
    expect(boot).toContain("WantedBy=multi-user.target\n");
  });

  describe("the sleep's stop command", () => {
    const OLD_UNIT = (fresh: string) =>
      fresh
        .replace("StartLimitIntervalSec=0\n", "After=network-online.target\nWants=network-online.target\n")
        .replace("RestartSec=1\n", "RestartSec=5\n");
    const stop = (env: Record<string, string>) =>
      execFileSync("sh", ["-c", STOP_ENGINE_COMMAND], {
        env: { PATH: `${join(root, "bin")}:/usr/bin:/bin`, ...env },
        encoding: "utf8"
      });

    it("brings an older machine's units up to date before the snapshot, then stops the engine", () => {
      const { units, run, calls, clearCalls } = setup();
      run("org.user.cloud-1.codeA");
      const path = join(units, "wavex-cloud.service");
      const fresh = readFileSync(path, "utf8");
      writeFileSync(path, OLD_UNIT(fresh));
      rmSync(join(units, "wavex-cloud-boot.service"));
      clearCalls();

      stop({ WAVEX_CLOUD_UNIT_DIR: units });

      expect(readFileSync(path, "utf8")).toBe(fresh);
      expect(readFileSync(join(units, "wavex-cloud-boot.service"), "utf8")).toBe(CLOUD_BOOT_UNIT);
      expect(calls()).toEqual([
        "systemctl daemon-reload",
        "systemctl enable wavex-cloud-boot.service",
        "systemctl start wavex-cloud-boot.service",
        "systemctl stop wavex-cloud.service",
        "sync"
      ]);
      stop({ WAVEX_CLOUD_UNIT_DIR: units });
      expect(readFileSync(path, "utf8")).toBe(fresh);
      expect(calls().slice(-2)).toEqual(["systemctl stop wavex-cloud.service", "sync"]);
    });

    it("still stops the engine when nothing can be upgraded, and answers with the stop's status", () => {
      const { units, calls, clearCalls } = setup();
      clearCalls();
      stop({ WAVEX_CLOUD_UNIT_DIR: units });
      expect(calls()).toEqual(["systemctl stop wavex-cloud.service", "sync"]);

      const path = join(units, "wavex-cloud.service");
      writeFileSync(path, "[Unit]\nDescription=Wavex Cloud engine\n");
      clearCalls();
      stop({ WAVEX_CLOUD_UNIT_DIR: units });
      expect(readFileSync(path, "utf8")).toBe("[Unit]\nDescription=Wavex Cloud engine\n");
      expect(calls().slice(-2)).toEqual(["systemctl stop wavex-cloud.service", "sync"]);

      writeFileSync(join(root, "bin", "systemctl"), `#!/bin/sh\ncase "$1" in stop) exit 3;; *) exit 0;; esac\n`);
      clearCalls();
      expect(() => stop({ WAVEX_CLOUD_UNIT_DIR: units })).toThrow();
      expect(calls().at(-1)).toBe("sync");
    });
  });

  it("starts the engine without waiting on it, and reloads once for a unit systemd hasn't read", () => {
    const { home, units, calls, clearCalls } = setup();
    mkdirSync(join(home, ".wavex"), { recursive: true });
    const start = () =>
      execFileSync("sh", ["-c", START_ENGINE_COMMAND], {
        env: { PATH: `${join(root, "bin")}:/usr/bin:/bin`, WAVEX_CLOUD_HOME: home, WAVEX_CLOUD_UNIT_DIR: units },
        encoding: "utf8"
      });
    clearCalls();
    start();
    expect(calls()).toEqual(["systemctl daemon-reload", "systemctl start --no-block wavex-cloud.service"]);
    expect(readFileSync(join(home, ".wavex", "repair-engine"), "utf8")).toBe(REPAIR_ENGINE_SCRIPT);
    expect(readFileSync(join(units, "wavex-cloud.service.d", "repair-engine.conf"), "utf8")).toContain("ExecStartPre=-");
    expect(readFileSync(join(units, "wavex-cloud.service.d", "oom-policy.conf"), "utf8")).toBe(
      "[Service]\nOOMPolicy=continue\n"
    );
    clearCalls();
    start();
    expect(calls()).toEqual(["systemctl start --no-block wavex-cloud.service"]);

    writeFileSync(
      join(root, "bin", "systemctl"),
      `#!/bin/sh\necho "systemctl $*" >> "${join(root, "calls.log")}"\ncase "$1" in\n  daemon-reload) touch "${join(root, "reloaded")}";;\n  start) [ -f "${join(root, "reloaded")}" ] || exit 5;;\nesac\n`
    );
    clearCalls();
    start();
    expect(calls()).toEqual([
      "systemctl start --no-block wavex-cloud.service",
      "systemctl daemon-reload",
      "systemctl start --no-block wavex-cloud.service"
    ]);
  });

  it("builds a quote-safe command and refuses values that could break out", () => {
    const command = installCommand(session("org_1.user_1.cloud-abc.Zm9v-_x", "https://edge.wavex.codes"));
    expect(command).toContain("WAVEX_RUNNER_ENROLL='org_1.user_1.cloud-abc.Zm9v-_x'");
    expect(command).toContain("WAVEX_EDGE_URL='https://edge.wavex.codes'");
    expect(command).toContain("WAVEX_CLOUD_REPO='https://github.com/acme/app.git'");
    expect(() => installCommand(session("org.user.dev.co'de", "https://edge.wavex.codes"))).toThrow();
    expect(() => installCommand(session("org.user.dev.code", "https://edge.wavex.codes/x'; rm -rf /"))).toThrow();
    expect(() => installCommand(session("org.user.dev.code", "https://edge.test", { WAVEX_CLOUD_REPO: "https://github.com/a/b'; id" }))).toThrow();
    expect(() => installCommand(session("org.user.dev.code", "https://edge.test", { WAVEX_CLOUD_PATH: "/home/user/../../etc" }))).toThrow();
    expect(() => installCommand(session("org.user.dev.code", "https://edge.test", { WAVEX_CLOUD_BRANCH: "main; reboot" }))).toThrow();
  });

  it("runs end to end through the command wrapper", () => {
    const { home, units } = setup();
    const command = installCommand(session("org.user.cloud-1.codeC"));
    execFileSync("sh", ["-c", command], {
      env: {
        PATH: `${join(root, "bin")}:/usr/bin:/bin`,
        WAVEX_CLOUD_HOME: home,
        WAVEX_CLOUD_UNIT_DIR: units
      },
      encoding: "utf8"
    });
    expect(readFileSync(join(home, ".wavex", "env"), "utf8")).toContain("WAVEX_RUNNER_ENROLL=org.user.cloud-1.codeC\n");
  });
});
