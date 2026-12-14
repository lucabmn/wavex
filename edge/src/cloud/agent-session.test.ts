import { describe, expect, it } from "vitest";
import { CLOUD_INSTALL_SCRIPT, installCommand } from "./install-script";
import * as policy from "./policy";

const base = {
  WAVEX_RUNNER_ENROLL: "org.owner.cloud-agent-device.code",
  WAVEX_EDGE_URL: "https://edge.test",
  WAVEX_DEVICE_NAME: "Cloud session",
  WAVEX_DEVICE_PLATFORM: "cloud",
  WAVEX_CLOUD_ACCOUNT: "cloud-account"
};

describe("private Cloud agents", () => {
  it("only accepts device ids issued for Cloud agents", () => {
    const id = "cloud-agent-" + crypto.randomUUID();
    expect(policy.validAgentDeviceId(id)).toBe(true);
    for (const bad of ["", "home", "cloud-" + crypto.randomUUID(), "cloud-agent-", "cloud-agent-bad",
      id + " ", id + "/x", id.toUpperCase(), "cloud-agent-392bae47-6207-5e31-885c-8c37d718b985",
      "cloud-agent-392bae47-6207-4e31-785c-8c37d718b985", [id], null]) {
      expect(policy.validAgentDeviceId(bad)).toBe(false);
    }
  });

  it("uses the same ASCII ids as valid_agent_id", () => {
    for (const id of ["_", "A-z_0", "7".repeat(64)]) expect(policy.validAgentId(id)).toBe(true);
    for (const id of ["", "-a", "a.b", "a:b", "a/b", "a\n", "\u00e4", "a".repeat(65), null, 2]) {
      expect(policy.validAgentId(id)).toBe(false);
    }
  });

  it("keeps the agent id in the service environment without a project", () => {
    const command = installCommand({ ...base, WAVEX_CLOUD_AGENT: "_writer-2" });
    expect(command).toContain("WAVEX_CLOUD_AGENT='_writer-2'");
    expect(command).not.toMatch(/WAVEX_CLOUD_(CHAT|REPO|PATH|BRANCH)=/);
    expect(CLOUD_INSTALL_SCRIPT).toContain("put WAVEX_CLOUD_AGENT ");
    expect(() => installCommand({ ...base, WAVEX_CLOUD_AGENT: "a' b" })).toThrow(/AGENT/);
  });

  it("only treats an explicit registry result as proof of an orphan", () => {
    for (const reply of [undefined, null, {}, { deviceId: false }, { deviceId: "" }, { deviceId: "cloud-agent-live" },
      { deviceId: "cloud-agent-" }, { deviceId: "cloud-agent-truncated" }, { error: "partial", deviceId: null },
      { deviceId: null, ok: false }, { deviceId: null, partial: true }]) {
      expect(policy.agentOrphaned(reply, "cloud-agent-live")).toBe(false);
    }
    expect(policy.agentOrphaned({ deviceId: null }, "cloud-agent-live")).toBe(true);
    expect(policy.agentOrphaned({ deviceId: "other" }, "cloud-agent-live")).toBe(true);
  });
});
