import { describe, expect, it } from "vitest";
import type { Verified } from "../auth";
import type { IntegrationProvider } from "./provider";
import { handleIntegrationsPublicRoute, handleIntegrationsRoute, providerUser } from "./routes";

const person: Verified = { userId: "user_1", orgId: "org1", kind: "user" };

const ask = (method: string, path: string, body?: unknown, provide?: () => IntegrationProvider | undefined) => {
  const url = new URL(`https://edge.test${path}`);
  const request = new Request(url, {
    method,
    ...(body === undefined ? {} : { body: JSON.stringify(body), headers: { "content-type": "application/json" } })
  });
  return handleIntegrationsRoute(request, {}, person, url, provide);
};

describe("a server with no integrations backend", () => {
  it("says so in the listing, so the app can leave integrations out", async () => {
    const reply = (await ask("GET", "/integrations/org1"))!;
    expect(reply.status).toBe(200);
    expect(await reply.json()).toEqual({ available: false, apps: [] });
  });

  it("refuses the rest", async () => {
    for (const [method, path, body] of [
      ["POST", "/integrations/org1/connect", { app: "outlook" }],
      ["GET", "/integrations/org1/tools?app=outlook", undefined],
      ["POST", "/integrations/org1/call", { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" }],
      ["DELETE", "/integrations/org1/connections/ca_1", undefined]
    ] as const) {
      const reply = (await ask(method, path, body))!;
      expect(reply.status, path).toBe(503);
      expect(((await reply.json()) as { error: string }).error).toBe("unavailable");
    }
  });
});

describe("the integrations routes", () => {
  it("leave other paths to the rest of the edge", async () => {
    expect(await ask("GET", "/registry/org1/rows")).toBeUndefined();
    expect(handleIntegrationsPublicRoute(new Request("https://edge.test/integrations/org1"), new URL("https://edge.test/integrations/org1"))).toBeUndefined();
  });

  it("name a person to the backend the same way every time, apart per organization", async () => {
    const a = await providerUser("org1", "user_1");
    expect(a).toBe(await providerUser("org1", "user_1"));
    expect(a).not.toBe(await providerUser("org2", "user_1"));
    expect(a).not.toBe(await providerUser("org1", "user_2"));
    expect(a).not.toContain("user_1");
  });

  it("leave a fault that isn't the backend's answer to the edge's own error handling", async () => {
    const broken = (): IntegrationProvider => ({
      connections: () => Promise.reject(new TypeError("boom")),
      connect: () => Promise.reject(new TypeError("boom")),
      disconnect: () => Promise.reject(new TypeError("boom")),
      tools: () => Promise.reject(new TypeError("boom")),
      call: () => Promise.reject(new TypeError("boom"))
    });
    await expect(ask("GET", "/integrations/org1", undefined, broken)).rejects.toThrow("boom");
  });
});
