import { env, evictDurableObject, runInDurableObject } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { agentSessionKey, cloudAccountName } from "../../src/cloud/policy";
import { handleCloudRoute } from "../../src/cloud/routes";
import { encodeHlc, type Op } from "../../src/registry-core";
import {
  boatControl, boatState, call, createSession, enableCloud, enroll, newUser, requestToken, runnerKey, runnerToken,
  sandboxFor, sessions, status, userBearer, type TestUser
} from "./cloud-helpers";

const path = "/cloud/org1/agent-sessions";
const agentId = "_writer-2";
const account = (u: TestUser) => env.CLOUD_ACCOUNTS!.get(env.CLOUD_ACCOUNTS!.idFromName(cloudAccountName(u.orgId, u.userId)));
const create = (u: TestUser, id = agentId) => call("POST", path, userBearer(u), { agentId: id });
type View = { agentId: string; deviceId: string; state: string; expiresAt?: number };
const list = async (u: TestUser) => ((await (await call("GET", path, userBearer(u))).json()) as { sessions: View[] }).sessions;
const wait = (u: TestUser, state?: string) =>
  expect.poll(async () => (await list(u))[0]?.state, { timeout: 12_000, interval: 50 }).toBe(state);
const sweep = (u: TestUser, minutes = 20) =>
  runInDurableObject(account(u), async (instance) => {
    await (instance as unknown as { sweepOrphans(now: number): Promise<void> }).sweepOrphans(Date.now() + minutes * 60_000);
  });

let tick = 0;
const push = async (u: TestUser, ...changes: [string, string, Op["set"]?][]) => {
  const ops = changes.map(([kind, id, set]) => ({
    kind, id, op: set ? "upsert" : "delete", set, hlc: encodeHlc(Date.now(), tick++, "home")
  }));
  const reply = await call("POST", "/registry/org1/push?device=home", userBearer(u), { batch: crypto.randomUUID(), ops });
  expect(await reply.json()).toMatchObject({ applied: ops.length });
};

const ready = async () => {
  const u = newUser();
  const { accountDeviceId } = await enableCloud(u);
  const started = await create(u);
  expect(started.status).toBe(200);
  const { deviceId } = (await started.json()) as View;
  const sandbox = await sandboxFor(deviceId);
  const key = await runnerKey();
  const code = sandbox.env.WAVEX_RUNNER_ENROLL!.split(".").at(-1)!;
  expect((await enroll(u, deviceId, code, key.publicKey)).status).toBe(200);
  await wait(u, "ready");
  const runner = "Bearer " + await runnerToken(u, deviceId, key);
  return { u, user: userBearer(u), deviceId, accountDeviceId, sandbox, runner, key };
};

describe("private Cloud agent machines", () => {
  it("pins manual actions to the expected machine and rejects malformed or repeated ids", async () => {
    const { u, user, deviceId, sandbox, runner } = await ready();
    const base = path + "/" + agentId;
    const stale = "cloud-agent-" + crypto.randomUUID();
    const actions = ["/sleep", "/wake", "/retry", "/fresh", ""];
    const act = (suffix: string, query: string) =>
      call(suffix ? "POST" : "DELETE", base + suffix + "?expectedDeviceId=" + query, user);
    const saved = () => runInDurableObject(account(u), (_, state) => state.storage.get("session:" + agentSessionKey(agentId)));
    const before = await saved();
    for (const suffix of actions) {
      for (const bad of ["", "home", "cloud-agent-", "cloud-agent-invalid", deviceId + "%20", deviceId + "&expectedDeviceId=" + deviceId]) {
        expect((await act(suffix, bad)).status).toBe(400);
      }
      const result = await act(suffix, stale);
      expect(result.status).toBe(409);
      expect(await result.json()).toMatchObject({ error: "machine_changed" });
    }
    expect((await call("POST", base + "/fresh", user)).status).toBe(400);
    expect((await call("POST", base + "/setup", user)).status).toBe(404);
    for (const suffix of ["/retry", "/fresh"]) {
      expect((await act(suffix, deviceId)).status).toBe(409);
    }
    expect(await saved()).toEqual(before);
    expect((await act("/sleep", deviceId)).status).toBe(200);
    await wait(u, "sleeping");
    for (const suffix of ["/wake", "/retry"]) {
      const asleep = await saved();
      expect((await act(suffix, stale)).status).toBe(409);
      expect(await saved()).toEqual(asleep);
      if (suffix === "/retry") {
        // Retry used to double as wake. It now needs an ordinary failure.
        expect((await act(suffix, deviceId)).status).toBe(409);
        expect(await saved()).toEqual(asleep);
        await runInDurableObject(account(u), (instance) => {
          const target = instance as unknown as { sessions: Map<string, View> };
          target.sessions.get(agentSessionKey(agentId))!.state = "error";
        });
        expect((await act("/fresh", deviceId)).status).toBe(409);
      }
      expect((await act(suffix, deviceId)).status).toBe(200);
      expect((await call("POST", "/runner/heartbeat", runner, { activeRuns: 0, clients: 0 })).status).toBe(200);
      await wait(u, "ready");
      expect((await act("/sleep", deviceId)).status).toBe(200);
      await wait(u, "sleeping");
    }
    expect((await boatState()).sandboxes.find(s => s.id === sandbox.id)?.deleted).toBe(false);
    expect((await act("", deviceId)).status).toBe(200);
    await wait(u);
    for (const suffix of actions) {
      const result = await act(suffix, deviceId);
      expect(result.status).toBe(404);
      expect(await result.json()).toMatchObject({ error: "unknown_session" });
    }
  });

  it("does not overwrite a replacement or start a workflow after waiting for capacity", async () => {
    const { u, user, deviceId } = await ready();
    const base = path + "/" + agentId;
    await call("POST", base + "/sleep", user);
    await wait(u, "sleeping");
    const replacement = "cloud-agent-" + crypto.randomUUID();
    await runInDurableObject(account(u), (instance, state) => {
      const target = instance as unknown as {
        sessions: Map<string, View>;
        makeRoomFor(key: string): Promise<boolean>;
      };
      target.makeRoomFor = async (key) => {
        const next = { ...target.sessions.get(key)!, deviceId: replacement };
        target.sessions.set(key, next);
        await state.storage.put("session:" + key, next);
        return true;
      };
    });
    const response = await call("POST", base + "/wake?expectedDeviceId=" + deviceId, user);
    expect(response.status).toBe(409);
    expect(await response.json()).toMatchObject({ error: "machine_changed" });
    await evictDurableObject(account(u));
    expect(await list(u)).toMatchObject([{ deviceId: replacement, state: "sleeping" }]);
  });

  it.each(["wake", "delete"])("refuses a stale %s completion when a new machine takes the key", async (action) => {
    const u = newUser();
    await enableCloud(u);
    const replacement = "cloud-agent-" + crypto.randomUUID();
    const result = await runInDurableObject(account(u), async (instance) => {
      const target = instance as unknown as {
        env: Record<string, unknown>;
        sessions: Map<string, View>;
        saveSession(): Promise<void>;
        finishSessionDelete(): Promise<void>;
      };
      target.env = { ...target.env, CLOUD_PROVISION: { create: async () => {} } };
      await instance.createAgentSession(u, agentId, "https://edge.test");
      const key = agentSessionKey(agentId);
      const session = target.sessions.get(key)!;
      const replace = async () => {
        target.sessions.set(key, { ...session, deviceId: replacement, state: "ready" });
      };
      if (action === "delete") {
        target.finishSessionDelete = replace;
        return instance.deleteSession(u, key, session.deviceId);
      }
      session.state = "stopping";
      target.saveSession = replace;
      return instance.wakeSession(u, key, {}, undefined, session.deviceId);
    });
    expect(result).toMatchObject({ ok: false, status: 409, error: "machine_changed" });
    expect(await list(u)).toMatchObject([{ deviceId: replacement, state: "ready" }]);
  });

  it.each(["claim failure", "delete", "success"])("shares an unconfirmed reservation across creates during %s", async (scenario) => {
    const u = newUser();
    await enableCloud(u);
    const key = agentSessionKey(agentId);
    const result = await runInDurableObject(account(u), async (instance) => {
      let claimed!: () => void;
      const claiming = new Promise<void>(resolve => { claimed = resolve; });
      let resume!: () => void;
      const gate = new Promise<void>(resolve => { resume = resolve; });
      let claims = 0;
      let starts = 0;
      const target = instance as unknown as { claimDeviceRoom(): Promise<boolean>; env: Record<string, unknown> };
      target.claimDeviceRoom = async () => {
        claims++;
        claimed();
        await gate;
        return scenario !== "claim failure";
      };
      target.env = { ...target.env, CLOUD_PROVISION: { create: async () => { starts++; } } };
      const start = () => instance.createAgentSession(u, agentId, "https://edge.test");
      const first = start();
      await claiming;
      const second = start();
      const visible = await instance.listSessions(u, true);
      if (scenario === "delete") await instance.deleteSession(u, key);
      resume();
      const results = await Promise.all([first, second]);
      return { results, visible, starts, claims };
    });
    expect(result.visible).toMatchObject({ value: { sessions: [] } });
    expect(result.claims).toBe(1);
    if (scenario === "success") {
      expect(result.starts).toBe(1);
      expect(result.results[0]).toMatchObject({ ok: true, value: { agentId } });
      expect(result.results[1]).toEqual(result.results[0]);
    } else {
      expect(result.starts).toBe(0);
      for (const reply of result.results) expect(reply).toMatchObject({ ok: false });
      await evictDurableObject(account(u));
      expect(await list(u)).toEqual([]);
    }
  });

  it("does not confirm a start deleted between room claim and the first durable workflow", async () => {
    const u = newUser();
    await enableCloud(u);
    const result = await runInDurableObject(account(u), async (instance) => {
      const target = instance as unknown as {
        beginProvision(...args: unknown[]): Promise<unknown>;
        forgetReach(): Promise<boolean>;
        env: Record<string, unknown>;
      };
      let resume!: () => void;
      const gate = new Promise<boolean>(resolve => { resume = () => resolve(true); });
      target.forgetReach = () => gate;
      let starts = 0;
      target.env = { ...target.env, CLOUD_PROVISION: { create: async () => { starts++; } } };
      const provision = target.beginProvision.bind(target);
      let deletion: Promise<unknown> | undefined;
      target.beginProvision = (...args) => {
        const pending = provision(...args);
        deletion = instance.deleteSession(u, agentSessionKey(agentId));
        return pending;
      };
      const created = await instance.createAgentSession(u, agentId, "https://edge.test");
      resume();
      await deletion;
      return { created, starts };
    });
    expect(result).toMatchObject({ created: { ok: false }, starts: 0 });
    expect(await list(u)).toEqual([]);
  });

  it("starts just one paid workflow for simultaneous retries of a failed provision", async () => {
    const u = newUser();
    await enableCloud(u);
    const starts = await runInDurableObject(account(u), async (instance) => {
      const target = instance as unknown as {
        env: Record<string, unknown>;
        sessions: Map<string, View>;
      };
      let count = 0;
      target.env = { ...target.env, CLOUD_PROVISION: { create: async () => { count++; } } };
      const edge = "https://edge.test";
      await instance.createAgentSession(u, agentId, edge);
      const key = agentSessionKey(agentId);
      const session = target.sessions.get(key)!;
      session.state = "error";
      count = 0;
      const retry = () => instance.retrySession(u, key, edge, undefined, session.deviceId);
      const results = await Promise.all([retry(), retry()]);
      return { count, results, deviceId: session.deviceId };
    });
    expect(starts.count).toBe(1);
    expect(starts.results).toContainEqual(expect.objectContaining({
      ok: true, value: expect.objectContaining({ state: "provisioning", deviceId: starts.deviceId })
    }));
  });

  it("checks consent inside the account before eviction, isolation or provisioning", async () => {
    const { u, deviceId } = await ready();
    const result = await runInDurableObject(account(u), async (instance) => {
      const key = agentSessionKey(agentId);
      const target = instance as unknown as {
        sessions: Map<string, View & { pendingDelete?: boolean }>;
        makeRoomFor(): Promise<boolean>;
        pushReach(): Promise<string>;
        env: Record<string, unknown>;
      };
      const session = target.sessions.get(key)!;
      const effects: string[] = [];
      target.makeRoomFor = async () => { effects.push("capacity"); return true; };
      target.pushReach = async () => { effects.push("isolation"); return "applied"; };
      target.env = { ...target.env, CLOUD_PROVISION: { create: async () => { effects.push("provision"); } } };
      const edge = "https://edge.test";
      const fresh = () => instance.freshAgentSession(u, key, edge, session.deviceId);
      const refused = [await fresh()];
      session.state = "error";
      refused.push(await fresh(), await instance.retrySession(u, key, edge));
      session.state = "data_expired";
      refused.push(await instance.retrySession(u, key, edge, undefined, deviceId));
      refused.push(await instance.freshAgentSession({ ...u, deviceId }, key, edge, deviceId));
      session.deviceId = "cloud-agent-invalid";
      refused.push(await fresh());
      session.deviceId = deviceId;
      session.pendingDelete = true;
      refused.push(await fresh());
      session.pendingDelete = false;
      const before = [...effects];
      const both = await Promise.all([fresh(), fresh()]);
      return { refused, before, effects, both };
    });
    expect(result.refused.map(r => r.ok ? 200 : r.status)).toEqual([409, 409, 409, 409, 403, 400, 409]);
    expect(result.before).toEqual([]);
    expect(result.both.map(r => r.ok ? 200 : r.status).sort()).toEqual([200, 409]);
    expect(result.effects).toEqual(["capacity", "isolation", "provision"]);
  });

  it.each(["state", "device", "mapping", "replacement", "credits"])("rechecks %s after waiting for isolation before replacing a disk", async (change) => {
    const { u, user, deviceId, sandbox } = await ready();
    const key = agentSessionKey(agentId);
    await runInDurableObject(account(u), (instance) => {
      const target = instance as unknown as {
        sessions: Map<string, View>;
        byDevice: Map<string, string>;
        pushReach(): Promise<string>;
        balance(): number;
      };
      const session = target.sessions.get(key)!;
      session.state = "data_expired";
      target.pushReach = async () => {
        if (change === "state") session.state = "error";
        if (change === "device") session.deviceId = "cloud-agent-" + crypto.randomUUID();
        if (change === "mapping") target.byDevice.delete(deviceId);
        if (change === "replacement") target.sessions.set(key, { ...session, deviceId: "cloud-agent-" + crypto.randomUUID() });
        if (change === "credits") target.balance = () => 0;
        return "applied";
      };
    });
    const result = await call("POST", path + "/" + agentId + "/fresh?expectedDeviceId=" + deviceId, user);
    expect(result.status).toBe(change === "credits" ? 402 : 409);
    expect((await list(u))[0]?.state).toBe(change === "state" ? "error" : "data_expired");
    expect((await boatState()).sandboxes.find(s => s.id === sandbox.id)?.deleted).toBe(false);
  });

  it("does not wake a failed machine that expires while retry waits for capacity", async () => {
    const { u, user, deviceId } = await ready();
    await runInDurableObject(account(u), (instance) => {
      const target = instance as unknown as { sessions: Map<string, View>; makeRoomFor(): Promise<boolean> };
      const session = target.sessions.get(agentSessionKey(agentId))!;
      session.state = "error";
      target.makeRoomFor = async () => {
        session.state = "data_expired";
        return true;
      };
    });
    const result = await call("POST", path + "/" + agentId + "/retry?expectedDeviceId=" + deviceId, user);
    expect(result.status).toBe(409);
    expect(await list(u)).toMatchObject([{ state: "data_expired", deviceId }]);
  });

  it("sweeps an old machine if the client stopped before publishing the agent mapping", async () => {
    const { u, deviceId } = await ready();
    await sweep(u, 5);
    expect(await list(u)).toMatchObject([{ deviceId }]);
    await sweep(u);
    await wait(u);
  });

  it("advertises support, validates ids and shares project quotas without sharing session keys", async () => {
    const u = newUser();
    expect(await status(u)).toMatchObject({ agentSessions: true });
    expect((await create(u)).status).toBe(409);
    const { spaceId } = await enableCloud(u);
    for (const id of ["", "-bad", "a.b", "a:b", "a/b", "x".repeat(65)]) expect((await create(u, id)).status).toBe(400);
    expect((await call("GET", path)).status).toBe(401);
    expect((await call("POST", path + "/-invalid/wake", userBearer(u))).status).toBe(404);
    expect((await call("POST", path + "/" + agentId + "/reach", userBearer(u), { reach: "devices" })).status).toBe(404);
    expect((await call("GET", path, "Bearer other@org2")).status).toBe(403);
    expect((await call("GET", path, "Bearer team-org1@org1")).status).toBe(401);
    await account(u).setLimits({ maxSessions: 1 });
    const [first, second] = await Promise.all([create(u), create(u)]);
    const view = await first.json() as View;
    expect(view).toMatchObject({ agentId, deviceId: expect.stringMatching(/^cloud-agent-[0-9a-f-]{36}$/), reach: "isolated" });
    for (const field of ["chatId", "repo", "spaceId", "path"]) expect(view).not.toHaveProperty(field);
    expect(await second.json()).toMatchObject({ deviceId: view.deviceId });
    expect(await sessions(u)).toEqual([]);
    expect(await list(newUser())).toEqual([]);
    expect((await createSession(u, agentId, spaceId)).status).toBe(429);
    expect((await create(u, "second")).status).toBe(429);
    expect((await status(u)).awakeSessions).toBe(1);
    await account(u).setLimits({ maxSessions: 3, maxAwake: 1 });
    expect(await (await createSession(u, agentId, spaceId)).json()).toMatchObject({ error: "too_many_awake" });
    await account(u).setLimits({ maxAwake: 2 });
    expect((await createSession(u, agentId, spaceId)).status).toBe(200);
    expect(await sessions(u)).toMatchObject([{ chatId: agentId, reach: "isolated" }]);
    expect((await call("DELETE", "/cloud/org1/sessions/" + agentId, userBearer(u))).status).toBe(200);
    expect(await list(u)).toMatchObject([{ agentId, deviceId: view.deviceId }]);
    await call("DELETE", "/cloud/org1", userBearer(u));
    await wait(u);
  });

  it("does not provision when the device room cannot be reserved", async () => {
    const u = newUser();
    await enableCloud(u);
    await runInDurableObject(account(u), (instance) => {
      const target = instance as unknown as { env: Record<string, unknown> };
      target.env = { ...target.env, DEVICE_ROOMS: {
        idFromName: () => "fake",
        get: () => ({ fetch: async () => new Response(null, { status: 403 }) })
      } };
    });
    expect((await create(u)).status).toBe(503);
    expect(await list(u)).toEqual([]);
  });

  it("accepts deletion of its own chat followed by its session, including retries", async () => {
    const { u, runner, deviceId } = await ready();
    const id = crypto.randomUUID();
    await push(u, ["agents", agentId, { runDeviceId: deviceId }],
      ["chats", id, { deviceId, agentId }], ["sessions", id, { deviceId, status: "idle" }]);
    const batch = {
      batch: crypto.randomUUID(),
      ops: ["chats", "sessions"].map(kind => ({ kind, id, op: "delete", hlc: encodeHlc(Date.now(), tick++, deviceId) }))
    };
    for (const applied of [2, 0]) {
      const reply = await call("POST", "/registry/org1/push", runner, batch);
      const result = await reply.json<{ applied: number; rejected?: unknown }>();
      expect(result.applied).toBe(applied);
      expect(result.rejected).toBeUndefined();
    }
  });

  it("hides another agent's session and refuses updates to it on the same machine", async () => {
    const { u, runner, deviceId } = await ready();
    await push(u, ["agents", agentId, { runDeviceId: deviceId }],
      ["chats", "other-chat", { deviceId, agentId: "other" }], ["sessions", "other-chat", { deviceId, status: "idle" }],
      ["chats", "mine", { deviceId, agentId }], ["sessions", "mine", { deviceId, status: "idle" }]);
    const rows = await (await call("GET", "/registry/org1/rows", runner)).json<{ rows: { id: string; kind: string }[] }>();
    expect(rows.rows.filter(r => r.kind === "sessions").map(r => r.id)).toEqual(["mine"]);
    const reply = await call("POST", "/registry/org1/push", runner, {
      batch: crypto.randomUUID(),
      ops: [{ kind: "sessions", id: "other-chat", op: "update", set: { status: "running" }, hlc: encodeHlc(Date.now(), tick++, deviceId) }]
    });
    expect(await reply.json()).toMatchObject({ applied: 0, rejected: [{ kind: "sessions" }] });
  });

  it("closes a live chat and stops syncing it once the agent no longer runs here", async () => {
    const { u, runner, deviceId } = await ready();
    const id = crypto.randomUUID();
    await push(u, ["agents", agentId, { runDeviceId: deviceId }], ["chats", id, { deviceId, agentId }]);
    const reply = await call("GET", `/chat2/${id}/ws`, runner, undefined, { upgrade: "websocket" });
    expect(reply.status).toBe(101);
    const socket = reply.webSocket!;
    socket.accept();
    let closed = 0;
    socket.addEventListener("close", event => { closed = event.code; });
    try {
      await push(u, ["agents", agentId]);
      expect((await call("GET", `/chat2/${id}/rows`, runner)).status).toBe(403);
      const rows = await (await call("GET", "/registry/org1/rows", runner)).json<{ rows: { id: string }[] }>();
      expect.soft(rows.rows.some(row => row.id === id)).toBe(false);
      await expect.poll(() => closed).toBe(4403);
    } finally {
      socket.close();
    }
  });

  it("refuses writes to a chat outside the enrolled agent even on the same machine", async () => {
    const { u, runner, deviceId } = await ready();
    await push(u, ["agents", agentId, { runDeviceId: deviceId }], ["chats", "wrong", { deviceId, agentId: "other" }]);
    expect((await call("GET", "/chat2/wrong/rows", runner)).status).toBe(403);
    const reply = await call("POST", "/registry/org1/push", runner, {
      batch: crypto.randomUUID(),
      ops: [{ kind: "chats", id: "wrong", op: "delete", hlc: encodeHlc(Date.now(), tick++, deviceId) }]
    });
    expect(await reply.json()).toMatchObject({ applied: 0, rejected: [{ kind: "chats" }] });
  });

  it("provisions without a checkout and closes access even for a still-signed token", async () => {
    const { u, user, deviceId, accountDeviceId, sandbox, runner, key } = await ready();
    expect(sandbox.env).toMatchObject({ WAVEX_CLOUD_ACCOUNT: accountDeviceId, WAVEX_CLOUD_AGENT: agentId });
    for (const name of ["CHAT", "PATH", "REPO", "BRANCH"]) expect(sandbox.env).not.toHaveProperty("WAVEX_CLOUD_" + name);
    expect(await account(u).repoOfDevice(u, deviceId)).toBeUndefined();
    await push(u, ["devices", deviceId, { name: "Machine" }], ["agents", agentId, { runDeviceId: deviceId, homeDeviceId: "home" }],
      ["agents", "other", { homeDeviceId: "home" }], ["chats", "owned", { deviceId, agentId }],
      ["chats", "foreign", { deviceId: "home", parentChatId: "owned" }], ["devices", "home", { name: "Home" }]);
    for (const [method, suffix] of [["GET", ""], ["POST", ""], ["POST", "/" + agentId + "/wake"], ["DELETE", "/" + agentId]] as const) {
      expect((await call(method, path + suffix, runner)).status).toBe(403);
    }
    await call("GET", "/registry/org1/rows?device=home&beat=1", user);
    const rows = await (await call("GET", "/registry/org1/rows", runner)).json() as { rows: { id: string }[]; presence: object };
    expect(rows.presence).not.toHaveProperty("home");
    expect(rows.rows.map(r => r.id)).toContain(agentId);
    expect(rows.rows.map(r => r.id)).not.toContain("other");
    expect(rows.rows.map(r => r.id)).not.toContain("foreign");
    expect((await call("GET", "/chat2/foreign/rows", runner)).status).toBe(403);
    expect((await call("GET", "/chat2/owned/rows", runner)).status).toBe(200);
    await push(u, ["agents", agentId, { runDeviceId: "home" }]);
    expect((await call("GET", "/chat2/owned/rows", runner)).status).toBe(403);
    expect((await call("POST", "/device/home/nudge", runner, { chatId: "owned" })).status).toBe(403);
    expect((await call("GET", "/device/home/status", runner)).status).toBe(403);
    expect((await call("POST", "/cloud/org1/sessions", runner, { chatId: "child", parentChatId: "owned" })).status).toBe(403);
    expect((await call("POST", "/registry/org1/push", runner, {
      batch: crypto.randomUUID(),
      ops: [{ kind: "chats", id: "foreign", op: "delete", hlc: encodeHlc(Date.now(), tick++, deviceId) }]
    })).status).toBe(200);
    const home = await (await call("GET", "/registry/org1/rows", user)).json() as { rows: { id: string; deleted: boolean }[] };
    expect(home.rows.find(r => r.id === "foreign")?.deleted).toBe(false);
    expect((await call("POST", "/vault/org1/grant", runner, { deviceId, provider: "github", repo: "org/repo", ts: 1, sig: "abc" })).status).toBe(403);
    const open = await call("GET", "/device/" + deviceId + "/ws?role=host", runner, undefined, { upgrade: "websocket" });
    expect(open.status).toBe(101);
    open.webSocket!.accept();
    let closed = false;
    open.webSocket!.addEventListener("close", () => { closed = true; });
    expect((await call("DELETE", path + "/" + agentId, user)).status).toBe(200);
    await wait(u);
    await expect.poll(() => closed).toBe(true);
    expect((await requestToken(u, deviceId, key)).status).toBe(403);
    const after = await (await call("GET", "/registry/org1/rows", user)).json() as { rows: { id: string; deleted: boolean }[] };
    expect(after.rows.find(r => r.id === deviceId)?.deleted).toBe(true);
    for (const url of ["/registry/org1/rows", "/chat2/owned/rows", "/device/" + deviceId + "/ws"]) {
      expect((await call("GET", url, runner)).status).toBe(403);
    }
  });

  it("uses the agent for retention and the real chat for wake, across tasks and main chat changes", async () => {
    const { u, user, deviceId, runner } = await ready();
    await sweep(u, 5);
    await wait(u, "ready");
    const saved = await runInDurableObject(account(u), async (_, state) => state.storage.get("session:agent:" + agentId));
    expect(saved).toMatchObject({ deviceId, agentId, reach: "isolated" });
    await evictDurableObject(account(u));
    expect(await (await create(u)).json()).toMatchObject({ deviceId, state: "ready" });
    expect((await call("GET", "/registry/org1/rows", runner)).status).toBe(200);
    const chat = { deviceId, agentId, spaceId: "private" };
    await push(u, ["agents", agentId, { runDeviceId: deviceId, mainChatId: "main" }],
      ["chats", "main", chat], ["chats", "task", chat], ["chats", "wrong", { ...chat, agentId: "other" }]);
    for (const id of ["main", "task"]) {
      expect((await call("POST", path + "/" + agentId + "/sleep", user)).status).toBe(200);
      await wait(u, "sleeping");
      expect((await call("POST", "/cloud/org1/sessions/wrong/wake", user)).status).toBe(404);
      expect((await call("POST", "/cloud/org1/sessions/" + id + "/wake", runner)).status).toBeGreaterThanOrEqual(400);
      expect((await call("DELETE", "/cloud/org1/sessions/" + id, user)).status).toBe(404);
      const wake = await call("POST", "/cloud/org1/sessions/" + id + "/wake", user, {});
      expect(await wake.json()).toMatchObject({ chatId: id, deviceId, spaceId: "private", state: "starting" });
      expect((await call("POST", "/runner/heartbeat", runner, { activeRuns: 0, clients: 0 })).status).toBe(200);
      await wait(u, "ready");
    }
    await push(u, ["chats", "main"], ["chats", "task"], ["agents", agentId, { archived: true, mainChatId: "next" }]);
    await sweep(u);
    expect(await list(u)).toMatchObject([{ deviceId, state: "ready" }]);
    await push(u, ["agents", agentId]);
    await sweep(u);
    await wait(u);
  });

  it("retains the disk on incomplete reads and retries unfinished room revocation after restart", async () => {
    const { u, user, runner } = await ready();
    await runInDurableObject(account(u), async (instance) => {
      const target = instance as unknown as { env: Record<string, unknown> };
      let reads = 0;
      const registry = {
        idFromName: () => "fake",
        get: () => ({
          fetch: async (req: Request) => {
            if (new URL(req.url).pathname === "/runner-forget") return Response.json({ pending: 1 });
            return ++reads === 1 ? Response.json({}) : new Response(null, { status: 503 });
          }
        })
      };
      target.env = { ...target.env, REGISTRY_ROOMS: registry };
    });
    await sweep(u);
    await sweep(u);
    expect(await list(u)).toMatchObject([{ state: "ready" }]);
    await call("DELETE", path + "/" + agentId, user);
    await expect.poll(async () => (await list(u))[0]?.state, { timeout: 5000 }).not.toBe("deleting");
    expect(await list(u)).toMatchObject([{ state: "error", failedAction: "delete" }]);
    expect((await call("GET", "/registry/org1/rows", runner)).status).toBe(403);
    await evictDurableObject(account(u));
    await runInDurableObject(account(u), async (instance) => {
      await (instance as unknown as { retryDeletes(now: number): Promise<void> }).retryDeletes(Date.now() + 120_000);
    });
    await wait(u);
  });

  it("sweeps a reassigned agent even if a chat is still there", async () => {
    const { u, deviceId } = await ready();
    await push(u, ["agents", agentId, { runDeviceId: "elsewhere" }], ["chats", agentId, { deviceId }]);
    await sweep(u);
    await wait(u);
  });

  it("refuses a confirmed retry if the displayed error expired before execution", async () => {
    const { u, user, deviceId, sandbox } = await ready();
    const key = agentSessionKey(agentId);
    const base = path + "/" + agentId;
    const setState = (next: string) => runInDurableObject(account(u), async (instance, state) => {
      const target = instance as unknown as { sessions: Map<string, View> };
      const session = target.sessions.get(key)!;
      session.state = next;
      await state.storage.put("session:" + key, session);
    });
    await setState("error");
    const [shown] = await list(u);
    expect(shown).toMatchObject({ state: "error", deviceId });
    await setState("data_expired");
    const saved = () => runInDurableObject(account(u), (_, state) => state.storage.get("session:" + key));
    const before = await saved();
    const result = await call("POST", base + "/retry?expectedDeviceId=" + shown!.deviceId, user, { machine: "large" });
    expect(result.status).toBe(409);
    expect(await result.json()).toMatchObject({ error: "data_expired" });
    expect(await saved()).toEqual(before);
    expect((await boatState()).sandboxes.find(s => s.id === sandbox.id)?.deleted).toBe(false);
  });

  it("only starts fresh with explicit consent for the expired device", async () => {
    const { u, user, deviceId, sandbox, runner } = await ready();
    const base = path + "/" + agentId;
    await call("POST", base + "/sleep", user);
    await wait(u, "sleeping");
    expect((await list(u))[0]?.expiresAt).toBeGreaterThan(Date.now());
    await boatControl("__set", { sandboxId: sandbox.id, dataExpiredAt: new Date().toISOString() });
    await call("POST", base + "/wake", user);
    await wait(u, "data_expired");
    expect(await (await create(u)).json()).toMatchObject({ state: "data_expired", deviceId });
    expect((await list(u))[0]).toMatchObject({ error: expect.stringContaining("agent") });
    expect((await call("POST", base + "/wake", user)).status).toBe(409);
    expect(await account(u).autoWake(u, deviceId)).toBe(false);
    const machines = async () => (await boatState()).sandboxes.filter(s => s.env.WAVEX_RUNNER_ENROLL?.includes(deviceId));
    expect(await machines()).toHaveLength(1);
    const pinned = "?expectedDeviceId=" + deviceId;
    const saved = () => runInDurableObject(account(u), (_, state) => state.storage.get("session:" + agentSessionKey(agentId)));
    const before = await saved();
    expect((await call("POST", base + "/retry", user)).status).toBe(409);
    expect((await call("POST", base + "/fresh", user)).status).toBe(400);
    expect((await call("POST", base + "/fresh?expectedDeviceId=cloud-agent-" + crypto.randomUUID(), user)).status).toBe(409);
    expect((await call("POST", base + "/fresh" + pinned, runner)).status).toBe(403);
    expect(await saved()).toEqual(before);
    expect(await machines()).toHaveLength(1);
    expect((await machines())[0]?.deleted).toBe(false);
    const fresh = () => call("POST", base + "/fresh" + pinned, user);
    const results = await Promise.all([fresh(), fresh()]);
    expect(results.map(r => r.status).sort()).toEqual([200, 409]);
    expect(await results.find(r => r.ok)!.json()).toMatchObject({ state: "provisioning", deviceId });
    await expect.poll(async () => (await machines()).some(s => s.id !== sandbox.id)).toBe(true);
    expect((await fresh()).status).toBe(409);
    expect(await machines()).toHaveLength(2);
    const next = (await machines()).find(s => s.id !== sandbox.id)!;
    const key = await runnerKey();
    expect((await enroll(u, deviceId, next.env.WAVEX_RUNNER_ENROLL!.split(".").at(-1)!, key.publicKey)).status).toBe(200);
    await wait(u, "ready");
    expect((await call("GET", "/registry/org1/rows", runner)).status).toBe(403);
    expect((await call("GET", "/registry/org1/rows", "Bearer " + await runnerToken(u, deviceId, key))).status).toBe(200);
    await call("DELETE", base, user);
    await wait(u);
  });

  it("charges the same balance and keeps a sleeping machine when credits run out", async () => {
    const { u, user, deviceId } = await ready();
    await account(u).grantCredits(-2000, "test");
    await account(u).reconcile(Date.now(), true);
    await wait(u, "sleeping");
    expect((await create(u, "next")).status).toBe(402);
    expect((await call("POST", path + "/" + agentId + "/wake", user)).status).toBe(402);
    expect(await (await create(u)).json()).toMatchObject({ deviceId, state: "sleeping" });
    await call("DELETE", path + "/" + agentId, user);
    await wait(u);
  });

  it("keeps cleanup available after the offer is withdrawn", async () => {
    const { u, deviceId } = await ready();
    const withdrawn = async (method: string, route: string) => {
      const url = new URL("https://edge.test" + route);
      return handleCloudRoute(new Request(url, { method }), { ...env, CLOUD_ACCESS: "nobody" }, { ...u, kind: "user" }, url);
    };
    expect(await (await withdrawn("GET", "/cloud/org1"))!.json()).not.toHaveProperty("agentSessions");
    expect((await withdrawn("POST", path))?.status).toBe(404);
    const base = path + "/" + agentId + "?expectedDeviceId=";
    expect((await withdrawn("DELETE", base + "cloud-agent-" + crypto.randomUUID()))?.status).toBe(409);
    expect((await withdrawn("DELETE", base + deviceId))?.status).toBe(200);
    await wait(u);
  });
});
