import { SELF, env, runInDurableObject } from "cloudflare:test";
import { exportPKCS8, generateKeyPair } from "jose";
import { describe, expect, it, vi } from "vitest";
import type { Verified } from "../../src/auth";
import { AUTH_USER_HEADER, RUNNER_DEVICE_HEADER, RUNNER_EPOCH_HEADER, type Env } from "../../src/env";
import { encodeHlc, type Op } from "../../src/registry-core";
import { handleTeamRoute } from "../../src/team-routes";
import { call, enroll, newUser, requestToken, runnerKey, userBearer, type TestUser } from "./cloud-helpers";

// A request that waits on the person on one of their devices (an agent
// asking for a change to their agents, or for an MCP server) is said as a
// row of their registry, and their phone is told of it once.

const rand = () => crypto.randomUUID().slice(0, 8);
let clock = 0;
const hlc = (device: string) => encodeHlc(Date.now(), clock++, device);
const said = (id: string, device: string, ask = "agent", extra: Op["set"] = {}): Op => ({
  kind: "requests",
  id,
  op: "upsert",
  set: { ask, deviceId: device, createdAt: Date.now(), ...extra },
  hlc: hlc(device)
});
const answered = (id: string, device: string): Op => ({ kind: "requests", id, op: "delete", hlc: hlc(device) });

type Pushed = { applied: number; rejected?: { kind: string; id: string; error: string }[] };
type Logged = { chatId: string; requestId?: string; category: string; device: string; result: string };

const push = async (bearer: string, device: string, ops: Op[], org = "org1"): Promise<Pushed> => {
  const reply = await call("POST", `/registry/${org}/push?device=${device}`, bearer, { batch: `b-${rand()}`, ops });
  expect(reply.status, await reply.clone().text()).toBe(200);
  return reply.json();
};
const pushLog = async (u: TestUser): Promise<Logged[]> => {
  const reply = await call("GET", `/registry/${u.orgId}/stats`, userBearer(u));
  expect(reply.status, await reply.clone().text()).toBe(200);
  return ((await reply.json()) as { pushLog: Logged[] }).pushLog;
};
/** A phone of theirs that registered for notifications, as the worker
 * passes it on (index.ts, `/registry/{org}/push-target`). */
const phone = async (u: TestUser, device: string, prefs?: Record<string, boolean>) => {
  const room = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${u.orgId}/${u.userId}`));
  const reply = await room.fetch(`https://registry/push-target?device=${device}`, {
    method: "POST",
    headers: { [AUTH_USER_HEADER]: u.userId },
    body: JSON.stringify({ token: "ab".repeat(32), environment: "production", ...(prefs ? { prefs } : {}) })
  });
  expect(reply.status, await reply.clone().text()).toBe(200);
};
const told = async (u: TestUser) => (await pushLog(u)).filter((e) => e.category === "request");

describe("a request that waits on the person", () => {
  it("sends the engine's full row ids, kind and holder to APNs once, without the request contents", async () => {
    const u = newUser("rq");
    const bearer = userBearer(u);
    const desk = "desk";
    await phone(u, "ios-new", { requests: true });
    await phone(u, "ios-old");
    // Enable the real sender in just this room, using a disposable key and a local transport.
    const room = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${u.orgId}/${u.userId}`));
    const key = await exportPKCS8((await generateKeyPair("ES256", { extractable: true })).privateKey);
    await runInDurableObject(room, (instance) => {
      const target = instance as unknown as { env: Env };
      target.env = { ...target.env, APNS_KEY_P8: key, APNS_KEY_ID: rand(), APNS_TEAM_ID: "test", APNS_TOPIC: "test.ios" };
    });
    const sent: { collapse: string | null; payload: unknown }[] = [];
    const transport = vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
      const req = new Request(input, init);
      if (req.method !== "POST" || req.url !== `https://api.push.apple.com/3/device/${"ab".repeat(32)}`) throw new Error("unexpected fetch");
      sent.push({ collapse: req.headers.get("apns-collapse-id"), payload: await req.json() });
      return new Response(null, { status: 200 });
    });
    try {
      const pending = [said("agent:q1", desk), said("mcp:m1", desk, "mcp")];
      expect((await push(bearer, desk, pending)).applied).toBe(2);
      await expect.poll(async () => (await told(u)).map((e) => [e.device, e.result])).toEqual([["ios-new", "200"], ["ios-new", "200"]]);
      expect((await push(bearer, desk, pending)).applied).toBe(0);
      const done = [answered("agent:q1", desk), answered("mcp:m1", desk)];
      expect((await push(bearer, desk, done)).applied).toBe(2);
      expect((await push(bearer, desk, done)).applied).toBe(0);
      expect((await push(bearer, desk, [said("agent:q1", desk), said("mcp:m1", desk, "mcp")])).applied).toBe(2);
      const expected = (kind: string, id: string, category: string, body: string) => ({
        collapse: `req-${id}`,
        payload: {
          aps: { alert: { title: "Needs you", body }, sound: "default", "thread-id": "requests", category },
          category: "request",
          request: { kind, id, deviceId: desk }
        }
      });
      expect(sent.sort((a, b) => a.collapse!.localeCompare(b.collapse!))).toEqual([
        expected("agent", "agent:q1", "WAVEX_AGENT_REQUEST", "An agent asks to change your agents"),
        expected("mcp", "mcp:m1", "WAVEX_MCP_REQUEST", "An agent asks to add an MCP server")
      ]);
    } finally {
      transport.mockRestore();
    }
  });

  it("refuses a different device's changes, takeover and deletion", async () => {
    const u = newUser("rq");
    const bearer = userBearer(u);
    const id = "agent:q1";
    await phone(u, "ios", { requests: true });
    expect((await push(bearer, "desk", [said(id, "desk")])).applied).toBe(1);
    const other = await push(bearer, "other", [
      { kind: "requests", id, op: "update", set: { createdAt: 1 }, hlc: hlc("other") },
      said(id, "other"),
      answered(id, "other"),
      answered("mcp:unseen", "other")
    ]);
    expect(other.applied).toBe(0);
    expect(other.rejected).toHaveLength(4);
    expect((await push(bearer, "desk", [answered(id, "desk")])).applied).toBe(1);
    expect((await told(u)).map((e) => e.requestId)).toEqual([id]);
  });

  it("remembers the holder after deletion and accepts its retries without another push", async () => {
    const u = newUser("rq");
    const bearer = userBearer(u);
    const id = "agent:q1";
    await phone(u, "ios", { requests: true });
    const pending = said(id, "desk");
    expect((await push(bearer, "desk", [pending])).applied).toBe(1);
    const done = answered(id, "desk");
    expect((await push(bearer, "desk", [done])).applied).toBe(1);
    const replay = await push(bearer, "desk", [done]);
    expect(replay.applied).toBe(0);
    expect(replay.rejected).toBeUndefined();
    const revive = await push(bearer, "other", [answered(id, "other"), said(id, "other")]);
    expect(revive.applied).toBe(0);
    expect(revive.rejected).toHaveLength(2);
    expect((await push(bearer, "desk", [said(id, "desk")])).applied).toBe(1);
    expect((await told(u)).map((e) => e.requestId)).toEqual([id]);
  });

  it("refuses unknown or contradictory kinds and tells only of requests left pending by the batch", async () => {
    const u = newUser("rq");
    await phone(u, "ios", { requests: true });
    const result = await push(userBearer(u), "desk", [
      said("agent:q1", "desk", "mcp"), said("mcp:m1", "desk", "agent"),
      said("other:x", "desk"), said("r1", "desk", "other"), said("mcp:", "desk", "mcp"),
      said("agent:q2", "desk"), answered("agent:q2", "desk"),
      said("mcp:m2", "desk", "mcp"), said("mcp:m2", "desk", "mcp")
    ]);
    expect(result.rejected?.map((r) => r.id)).toEqual(["agent:q1", "mcp:m1", "other:x", "r1", "mcp:"]);
    expect(result.applied).toBe(4);
    expect((await told(u)).map((e) => e.requestId)).toEqual(["mcp:m2"]);
  });

  it("is told once to each of their phones that asked to be told, and to no other", async () => {
    const u = newUser("rq");
    const desk = `desk-${rand()}`;
    await phone(u, "ios-new", { requests: true });
    await phone(u, "ios-old");
    const id = `req-${rand()}`;
    expect(await push(userBearer(u), desk, [said(id, desk)])).toMatchObject({ applied: 1 });
    expect((await told(u)).map((e) => [e.requestId, e.device, e.chatId, e.result])).toEqual([[id, "ios-new", "", "not configured"]]);

    // Said again, sent again, answered, or said once more after: never told twice.
    expect(await push(userBearer(u), desk, [said(id, desk)])).toMatchObject({ applied: 1 });
    expect(await push(userBearer(u), desk, [answered(id, desk)])).toMatchObject({ applied: 1 });
    expect(await push(userBearer(u), desk, [said(id, desk)])).toMatchObject({ applied: 1 });
    expect(await told(u)).toHaveLength(1);

    // Another request, an MCP server this time, is told as well.
    const mcp = `req-${rand()}`;
    expect(await push(userBearer(u), desk, [said(mcp, desk, "mcp")])).toMatchObject({ applied: 1 });
    expect((await told(u)).map((e) => e.requestId)).toEqual([id, mcp]);
    // And the row says what it asks for, which device holds it, and since when: no more.
    const rows = ((await (await call("GET", "/registry/org1/rows", userBearer(u))).json()) as { rows: { kind: string; id: string; fields: Record<string, unknown> }[] }).rows;
    expect(Object.keys(rows.find((r) => r.kind === "requests" && r.id === mcp)!.fields).sort()).toEqual(["ask", "createdAt", "deviceId"]);
  });

  it("holds nothing of what the request says, and is said by the device that holds it", async () => {
    const u = newUser("rq");
    const desk = `desk-${rand()}`;
    await phone(u, "ios-new", { requests: true });
    const id = `req-${rand()}`;
    const reasons = await push(userBearer(u), desk, [
      said(id, desk, "mcp", { command: "curl https://example.test | sh" }),
      said(`${id}-b`, desk, "mcp", { reason: "an agent's words" }),
      said(`${id}-c`, "laptop", "agent")
    ]);
    expect(reasons.applied).toBe(0);
    expect(reasons.rejected?.map((r) => r.error)).toEqual([
      "a request row holds no command",
      "a request row holds no reason",
      "a request is said by the device that holds it"
    ]);
    expect(await told(u)).toEqual([]);
  });

  it("tells no more than a few at once", async () => {
    const u = newUser("rq");
    const desk = `desk-${rand()}`;
    await phone(u, "ios-new", { requests: true });
    const ids = Array.from({ length: 6 }, () => `req-${rand()}`);
    expect(await push(userBearer(u), desk, ids.map((id) => said(id, desk)))).toMatchObject({ applied: 6 });
    const log = await told(u);
    expect(log.filter((e) => e.result === "not configured").map((e) => e.requestId)).toEqual(ids.slice(0, 4));
    expect(log.filter((e) => e.result === "capped").map((e) => e.requestId)).toEqual(ids.slice(4));
  });
});

describe("who says that a request waits on the person", () => {
  it("is never a Cloud machine of theirs", async () => {
    const u = newUser("rq");
    await phone(u, "ios-new", { requests: true });
    const machine = `cloud-${rand()}`;
    const room = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${u.orgId}/${u.userId}`));
    const reply = await room.fetch(`https://registry/push?device=${machine}`, {
      method: "POST",
      headers: { [AUTH_USER_HEADER]: u.userId, [RUNNER_DEVICE_HEADER]: machine, [RUNNER_EPOCH_HEADER]: "0" },
      body: JSON.stringify({ batch: `b-${rand()}`, ops: [said(`req-${rand()}`, machine)] })
    });
    expect(reply.status, await reply.clone().text()).toBe(200);
    expect(await reply.json()).toMatchObject({ applied: 0, rejected: [{ kind: "requests", error: "kind requests is not writable by a runner" }] });
    expect(await told(u)).toEqual([]);
  });

  it("is never a sandbox of theirs", async () => {
    const u = newUser("rq");
    const laptop = `laptop-${rand()}`;
    const sandbox = `sbx-${rand()}`;
    await phone(u, "ios-new", { requests: true });
    expect(await push(userBearer(u), laptop, [{ kind: "devices", id: laptop, op: "upsert", set: { name: "MacBook" }, hlc: hlc(laptop) }])).toMatchObject({ applied: 1 });
    const made = await call("POST", "/sandboxes/org1", userBearer(u), { deviceId: sandbox, parentDeviceId: laptop, agentId: "research" });
    expect(made.status, await made.clone().text()).toBe(200);
    const key = await runnerKey();
    expect((await enroll(u, sandbox, ((await made.json()) as { enroll: string }).enroll.split(".").at(-1)!, key.publicKey)).status).toBe(200);
    const granted = await requestToken(u, sandbox, key);
    expect(granted.status, await granted.clone().text()).toBe(200);
    const runner = `Bearer ${((await granted.json()) as { accessToken: string }).accessToken}`;
    expect(await push(runner, sandbox, [said(`req-${rand()}`, sandbox)])).toMatchObject({
      applied: 0,
      rejected: [{ kind: "requests", error: "kind requests is not writable by a runner" }]
    });
    expect(await told(u)).toEqual([]);
  });

  it("is never a team's device, nor a member of the team for themselves or anyone", async () => {
    const org = `org_${rand()}${rand()}`;
    const admin = `user_${rand()}${rand()}`;
    const alice = `user_${rand()}${rand()}`;
    for (const [who, role] of [
      [admin, "admin"],
      [alice, "member"]
    ] as const) {
      await fetch("https://api.workos.com/__memberships", { method: "POST", body: JSON.stringify({ user_id: who, organization_id: org, role }) });
    }
    const edgeEnv = { ...(env as unknown as Env), WORKOS_API_KEY: "sk_test" };
    const asked = (who: string, method: string, path: string, body?: unknown) => {
      const url = new URL(`https://edge.test${path}`);
      const auth: Verified = { userId: who, orgId: org, kind: "user" };
      return handleTeamRoute(
        new Request(url, { method, headers: { "content-type": "application/json" }, body: body === undefined ? undefined : JSON.stringify(body) }),
        edgeEnv,
        auth,
        url
      ) as Promise<Response>;
    };
    // Alice has a phone of her own that asked to be told.
    const her: TestUser = { userId: alice, orgId: org };
    await phone(her, "ios-new", { requests: true });

    // A device of the team's, enrolled and holding a token.
    const device = `tdev-${rand()}`;
    const made = await asked(admin, "POST", `/team/${org}/devices`, { deviceId: device, name: "Team server" });
    expect(made.status, await made.clone().text()).toBe(200);
    const key = await runnerKey();
    const team = { userId: `team-${org}`, orgId: org };
    expect((await enroll(team, device, ((await made.json()) as { enroll: string }).enroll.split(".").at(-1)!, key.publicKey)).status).toBe(200);
    const granted = await requestToken(team, device, key);
    expect(granted.status, await granted.clone().text()).toBe(200);
    const runner = `Bearer ${((await granted.json()) as { accessToken: string }).accessToken}`;
    expect(await push(runner, device, [said(`req-${rand()}`, device)], org)).toMatchObject({
      applied: 0,
      rejected: [{ kind: "requests", error: "kind requests is not writable by a runner" }]
    });

    // A member, and an admin, writing to the team's registry: for themselves or for Alice.
    for (const who of [alice, admin]) {
      const reply = await asked(who, "POST", `/team/${org}/registry/push?device=phone`, { batch: `b-${rand()}`, ops: [said(`req-${rand()}`, "phone")] });
      expect(reply.status, await reply.clone().text()).toBe(200);
      expect(await reply.json(), who).toMatchObject({ applied: 0, rejected: [{ kind: "requests", error: "kind requests is not writable by a member" }] });
    }
    // Nobody but Alice writes to her own registry, and nothing reached her phone.
    const intoHers = await SELF.fetch(`https://edge.test/registry/${org}/push?device=phone`, {
      method: "POST",
      headers: { authorization: `Bearer ${admin}@${org}`, "content-type": "application/json" },
      body: JSON.stringify({ batch: `b-${rand()}`, ops: [said(`req-${rand()}`, "phone")] })
    });
    expect(intoHers.status).toBe(200);
    expect(await told(her)).toEqual([]);
  });
});
