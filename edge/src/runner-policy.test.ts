import { describe, expect, it } from "vitest";
import type { Verified } from "./auth";
import { runnerRefusal } from "./runner-policy";

const runner: Verified = { userId: "u", orgId: "o", kind: "runner", deviceId: "cloud-1" };
const user: Verified = { userId: "u", orgId: "o", kind: "user" };
const refused = (auth: Verified, method: string, path: string) =>
  runnerRefusal(auth, method, new URL(`https://edge.test${path}`)) !== undefined;

const REFUSED: [string, string][] = [
  ["GET", "/auth/orgs"],
  ["POST", "/auth/orgs"],
  ["POST", "/auth/orgs/org_1/invitations"],
  ["GET", "/onboarding"],
  ["POST", "/onboarding"],
  ["GET", "/sandboxes/o"],
  ["POST", "/sandboxes/o"],
  ["DELETE", "/sandboxes/o/sbx-1"],
  ["GET", "/cloud/o"],
  ["POST", "/cloud/o/enable"],
  ["DELETE", "/cloud/o"],
  ["GET", "/cloud/o/usage"],
  ["GET", "/cloud/o/sessions"],
  ["POST", "/cloud/o/sessions/c1/retry"],
  ["GET", "/cloud/o/projects"],
  ["POST", "/cloud/o/billing/checkout"],
  ["GET", "/vault/o"],
  ["PUT", "/vault/o/credentials/codex"],
  ["POST", "/vault/o/devices/cloud-1/revoke"],
  ["POST", "/vault/o/disable"],
  ["POST", "/vault/o/github/device"],
  ["GET", "/vault/o/grant"],
  ["GET", "/vault/o/accounts/claude"],
  ["POST", "/vault/o/accounts/claude/active"],
  ["DELETE", "/vault/o/accounts/codex/a1"],
  ["GET", "/vault/o/accounts/codex/a1/usage"],
  ["PUT", "/vault/o/connections/mcp:linear"],
  ["PATCH", "/vault/o/connections/mcp:linear"],
  ["DELETE", "/vault/o/connections/mcp:linear"],
  ["POST", "/vault/o/connections/mcp:linear/disconnect"],
  ["GET", "/vault/o/connections/mcp:linear"],
  ["POST", "/vault/o/connections"],
  ["GET", "/device/laptop-1/ws?role=host"],
  ["GET", "/device/laptop-1/ws?role=HOST"],
  ["GET", "/device/laptop-1/sidecar/repos"],
  ["POST", "/device/laptop-1/sidecar/repos"],
  ["POST", "/device/laptop-1/status"],
  ["GET", "/preview/o/other"],
  ["GET", "/something-new/o"],
  ["GET", "/session/c1/ws"],
  ["GET", "/tail/c1"],
  ["GET", "/stats/c1"],
  ["GET", "/diff/c1"],
  ["POST", "/diff/c1"],
  ["GET", "/snapshot/c1"],
  ["POST", "/append/c1"],
  ["GET", "/workspace/o/ws"],
  ["GET", "/workspace/o/tail"],
  ["GET", "/registry/o/stats"],
  ["POST", "/registry/o/reset"],
  ["POST", "/registry/o/push-target"],
  ["DELETE", "/registry/o/push-target"]
];

describe("runner policy", () => {
  it("sandboxes and private agent machines may only address their own device", () => {
    for (const deviceId of ["sbx-1", "cloud-agent-1"]) {
      const machine = { ...runner, deviceId };
      expect(refused(machine, "GET", `/device/${deviceId}/ws?role=host`)).toBe(false);
      expect(refused(machine, "GET", "/device/cloud-2/ws?role=client")).toBe(true);
      expect(refused(machine, "GET", "/device/laptop/status")).toBe(true);
      expect(refused(machine, "POST", "/device/laptop/nudge")).toBe(true);
      expect(refused(machine, "POST", "/cloud/o/sessions")).toBe(true);
    }
  });
  it("refuses account, vault admin, other devices, legacy rooms and registry internals — for runners only", () => {
    for (const [method, path] of REFUSED) {
      expect(refused(runner, method, path), `${method} ${path}`).toBe(true);
      expect(refused(user, method, path), `${method} ${path} (user)`).toBe(false);
    }
  });

  it("allows grants, its own device room, other devices as a client, chats, and row sync", () => {
    for (const [method, path] of [
      ["POST", "/vault/o/grant"],
      ["POST", "/vault/o/grants"],
      ["GET", "/vault/o/connections"],
      ["GET", "/vault/o/connections?kind=mcp"],
      ["POST", "/vault/o/connections/grant"],
      ["POST", "/vault/o/connections/grants"],
      ["GET", "/device/cloud-1/ws?role=host"],
      ["GET", "/device/cloud-1/ws?role=client"],
      ["POST", "/device/cloud-1/nudge"],
      ["POST", "/device/cloud-1/sidecar/repos"],
      ["GET", "/device/laptop-1/status"],
      ["GET", "/device/laptop-1/ws?role=client"],
      ["GET", "/device/laptop-1/ws"],
      ["POST", "/device/laptop-1/nudge"],
      ["GET", "/device/cloud-2/ws?role=client"],
      ["GET", "/device/cloud-2/ws"],
      ["POST", "/device/cloud-2/nudge"],
      ["POST", "/cloud/o/sessions"],
      ["DELETE", "/cloud/o/sessions/c2"],
      ["POST", "/cloud/o/sessions/c2/wake"],
      ["POST", "/cloud/o/sessions/c2/sleep"],
      ["GET", "/registry/o/ws"],
      ["GET", "/registry/o/rows"],
      ["POST", "/registry/o/push"],
      ["GET", "/chat2/c1/ws"],
      ["PUT", "/blob/c1/p1"],
      ["POST", "/runner/heartbeat"],
      ["PUT", "/attachments/a1"],
      ["GET", "/preview/o/ws"]
    ]) {
      expect(refused(runner, method!, path!), `${method} ${path}`).toBe(false);
    }
  });

  it("lets only a team's device ask for a member's chat, and no machine near a person's integrations or their yes", () => {
    const teamDevice: Verified = { userId: "team-o", orgId: "o", kind: "runner", deviceId: "tdev-1" };
    for (const [method, path] of [
      ["GET", "/integrations/o/chat/c1"],
      ["GET", "/integrations/o/chat/c1/tools?app=outlook"],
      ["POST", "/integrations/o/chat/c1/call"]
    ]) {
      expect(refused(teamDevice, method!, path!), `${method} ${path}`).toBe(false);
      expect(refused(runner, method!, path!), `${method} ${path} (another machine)`).toBe(true);
    }
    for (const [method, path] of [
      ["GET", "/integrations/o"],
      ["POST", "/integrations/o/connect"],
      ["DELETE", "/integrations/o/connections/ca_1"],
      ["GET", "/integrations/o/tools?app=outlook"],
      ["POST", "/integrations/o/call"],
      ["GET", "/integrations/o/consents"],
      ["PUT", "/integrations/o/consents/ag-1"],
      ["DELETE", "/integrations/o/consents/ag-1"],
      ["PUT", "/integrations/o/chat/c1"],
      ["DELETE", "/integrations/o/chat/c1"]
    ]) {
      expect(refused(teamDevice, method!, path!), `${method} ${path}`).toBe(true);
      expect(refused(runner, method!, path!), `${method} ${path} (another machine)`).toBe(true);
      expect(refused(user, method!, path!), `${method} ${path} (user)`).toBe(false);
    }
  });
});
