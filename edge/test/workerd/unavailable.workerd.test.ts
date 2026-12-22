import { createExecutionContext, env, waitOnExecutionContext } from "cloudflare:test";
import { expect, it, vi } from "vitest";
import { mintRunnerToken } from "../../src/runner-token";
import worker from "../../src/index";
import { runnerEnrollmentGate } from "../../src/runner-access";
import type { Env } from "../../src/env";

vi.mock("../../src/session-room", () => ({ SessionRoom: class {} }));
vi.mock("../../src/install.sh", () => ({ default: "" }));
vi.mock("../../src/pair.ps1", () => ({ default: "" }));

const request = async (path: string, error: Error) => {
  const fail = async () => { throw error; };
  const binding = { idFromName: () => "id", get: () => ({ fetch: fail, pluginKeys: fail, onboarding: fail, username: fail }) };
  const ctx = createExecutionContext();
  const response = await worker.fetch(new Request(`https://edge.test${path}`, {
    headers: { authorization: "Bearer tester@org" }
  }), { ...env, ERRORS_DB: undefined, USER_DIRECTORY: binding, REGISTRY_ROOMS: binding } as unknown as Env, ctx);
  await waitOnExecutionContext(ctx);
  return response;
};

it("returns a retryable outage for DO fetch and directory RPC failures and keeps local bugs visible", async () => {
  for (const [path, error] of [
    ["/registry/org/rows", Object.assign(new Error("busy"), { overloaded: true })],
    ["/plugin-keys", new Error("Durable Object exceeded its daily limit")],
    ["/onboarding", new Error("Durable Object reset because its code was updated")],
    ["/username", Object.assign(new Error("disconnected"), { remote: true })]
  ] as const) {
    const reply = await request(path, error);
    expect(reply.status, path).toBe(503);
    expect(reply.headers.get("Retry-After")).toBe("30");
    expect(await reply.json()).toEqual({ error: "unavailable" });
  }
  expect((await request("/plugin-keys", new TypeError("bug"))).status).toBe(500);
  expect((await request("/plugin-keys", Object.assign(new TypeError("x is undefined"), { remote: true }))).status).toBe(500);
});

it("only caches positive checks for one exact runner enrollment for 60 seconds", async () => {
  let status = 204;
  const fetch = vi.fn(async () => new Response(null, { status }));
  const bindings = { REGISTRY_ROOMS: { idFromName: () => "id", get: () => ({ fetch }) } } as unknown as Env;
  const check = (at = 1, user = "test", org = "org") => runnerEnrollmentGate(bindings, {
    kind: "runner", deviceId: "sbx-example", orgId: org, userId: user, enrolledAt: at
  });
  const now = vi.spyOn(Date, "now").mockReturnValue(1000);
  try {
    expect(await check()).toBeUndefined();
    status = 403;
    now.mockReturnValue(60_999);
    expect(await check()).toBeUndefined();
    expect(fetch).toHaveBeenCalledTimes(1);
    expect((await check(2))?.status).toBe(403);
    expect((await check(1, "other"))?.status).toBe(403);
    expect((await check(1, "test", "other"))?.status).toBe(403);
    now.mockReturnValue(61_000);
    expect((await check())?.status).toBe(403);
    expect((await check())?.status).toBe(403);
    expect(fetch).toHaveBeenCalledTimes(6);
  } finally { now.mockRestore(); }
});

it("acknowledges only authenticated sandbox heartbeats without reading the registry", async () => {
  const token = await mintRunnerToken(env, { userId: "tester", orgId: "org", deviceId: "sbx-example", enrolledAt: 1 });
  const get = vi.fn(() => { throw new Error("registry unavailable"); });
  const bindings = { ...env, REGISTRY_ROOMS: { idFromName: () => "id", get } } as unknown as Env;
  const post = (authorization: string) => worker.fetch(new Request("https://edge.test/runner/heartbeat", {
    method: "POST", headers: { authorization }
  }), bindings, createExecutionContext());
  expect((await post("")).status).toBe(401);
  expect((await post(`Bearer ${token!.accessToken}`)).status).toBe(200);
  expect(get).not.toHaveBeenCalled();
});
