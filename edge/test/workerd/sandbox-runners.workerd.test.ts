import { env } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { AUTH_USER_HEADER } from "../../src/env";
import { encodeHlc, type Op } from "../../src/registry-core";
import { REACH_REVOKED } from "../../src/runner-revocation";
import { call, enroll, newUser, requestToken, runnerKey, userBearer, type RunnerKey, type TestUser } from "./cloud-helpers";

const rand = () => crypto.randomUUID().slice(0, 8);
let clock = 0;
const hlc = (device: string) => encodeHlc(Date.now(), clock++, device);
const upsert = (kind: string, id: string, set: Op["set"], device: string): Op => ({ kind, id, op: "upsert", set, hlc: hlc(device) });

const push = async (bearer: string, ops: Op[], device: string) => {
  const reply = await call("POST", `/registry/org1/push?device=${device}`, bearer, { batch: `b-${rand()}`, ops });
  expect(reply.status, await reply.clone().text()).toBe(200);
  return (await reply.json()) as { applied: number; rejected?: { kind: string; id: string; error: string }[] };
};

type WireRow = { kind: string; id: string; deleted: boolean; fields: Record<string, unknown> };
const rows = async (bearer: string) => {
  const reply = await call("GET", "/registry/org1/rows", bearer);
  expect(reply.status, await reply.clone().text()).toBe(200);
  return ((await reply.json()) as { rows: WireRow[] }).rows;
};
const find = (list: WireRow[], kind: string, id: string) => list.find((r) => r.kind === kind && r.id === id);

type Issued = { deviceId: string; parentDeviceId: string; agentId?: string; enrolled: boolean; enroll: string; expiresAt: number };
const ask = (u: TestUser, body: Record<string, unknown>) => call("POST", "/sandboxes/org1", userBearer(u), body);
const listed = async (u: TestUser) =>
  ((await (await call("GET", "/sandboxes/org1", userBearer(u))).json()) as { sandboxes: Omit<Issued, "enroll" | "expiresAt">[] }).sandboxes;
const vaultCalls = async (method: string) => (await env.VAULT.calls()).filter((c: { method: string }) => c.method === method);

/** A person with a computer and a chat on it. */
const world = async (prefix = "sb") => {
  const u = newUser(prefix);
  const laptop = `laptop-${rand()}`;
  const laptopChat = `lc-${rand()}`;
  await push(
    userBearer(u),
    [
      upsert("devices", laptop, { name: "MacBook" }, laptop),
      upsert("chats", laptopChat, { deviceId: laptop, title: "secret plans" }, laptop)
    ],
    laptop
  );
  return { u, user: userBearer(u), laptop, laptopChat, sandbox: `sbx-${rand()}` };
};

/** The same with a sandbox made, enrolled and holding a token. */
const running = async (prefix?: string) => {
  const w = await world(prefix);
  const made = await ask(w.u, { deviceId: w.sandbox, parentDeviceId: w.laptop, agentId: "research" });
  expect(made.status, await made.clone().text()).toBe(200);
  const { enroll: line } = (await made.json()) as Issued;
  const key = await runnerKey();
  expect((await enroll(w.u, w.sandbox, line.split(".").at(-1)!, key.publicKey)).status).toBe(200);
  return { ...w, key, runner: await token(w.u, w.sandbox, key) };
};

const token = async (u: TestUser, deviceId: string, key: RunnerKey) => {
  const reply = await requestToken(u, deviceId, key);
  expect(reply.status, await reply.clone().text()).toBe(200);
  return `Bearer ${((await reply.json()) as { accessToken: string }).accessToken}`;
};

const ws = { upgrade: "websocket" };

describe("making a sandbox", () => {
  it("hands the computer a code its machine enrolls with, once", async () => {
    const { u, laptop, sandbox } = await world();
    const made = await ask(u, { deviceId: sandbox, parentDeviceId: laptop, agentId: "research" });
    expect(made.status, await made.clone().text()).toBe(200);
    const issued = (await made.json()) as Issued;
    expect(issued).toMatchObject({ deviceId: sandbox, parentDeviceId: laptop, agentId: "research", enrolled: false });
    const [orgId, userId, deviceId, code] = issued.enroll.split(".");
    expect([orgId, userId, deviceId]).toEqual(["org1", u.userId, sandbox]);
    expect(issued.expiresAt).toBeGreaterThan(Date.now());
    expect(await listed(u)).toEqual([expect.objectContaining({ deviceId: sandbox, parentDeviceId: laptop, enrolled: false })]);

    // Until it enrolls, a token naming it is let into nothing.
    expect((await call("GET", "/registry/org1/rows", `Bearer runner:${u.userId}@org1:${sandbox}`)).status).toBe(403);

    const key = await runnerKey();
    const other = await runnerKey();
    const wrong = await enroll(u, sandbox, "not-the-code", key.publicKey);
    expect(wrong.status).toBe(403);
    expect(await wrong.json()).toMatchObject({ error: "bad_code" });
    expect((await requestToken(u, sandbox, key)).status).toBe(403);
    expect((await enroll(u, sandbox, code!, key.publicKey)).status).toBe(200);
    expect((await enroll(u, sandbox, code!, key.publicKey)).status, "the same machine asking twice").toBe(200);
    const taken = await enroll(u, sandbox, code!, other.publicKey);
    expect(taken.status).toBe(409);
    expect(await taken.json()).toMatchObject({ error: "code_used" });
    expect(await listed(u)).toEqual([expect.objectContaining({ deviceId: sandbox, enrolled: true })]);
    expect((await vaultCalls("enrollDevice")).at(-1)!.args).toEqual([
      { userId: u.userId, orgId: "org1", kind: "user" },
      { deviceId: sandbox, kind: "sandbox", publicKey: key.publicKey, parentId: laptop }
    ]);
  });

  it("gives its key a runner token, for a fresh signed time", async () => {
    const { u, sandbox, key } = await running();
    const ts = Date.now() + 5;
    const first = await requestToken(u, sandbox, key, ts);
    expect(first.status, await first.clone().text()).toBe(200);
    const { accessToken, expiresAt } = (await first.json()) as { accessToken: string; expiresAt: number };
    expect(expiresAt).toBeGreaterThan(Date.now());
    // It says who it is and that it is a machine, and names no Cloud account.
    const claims = JSON.parse(atob(accessToken.split(".")[1]!.replace(/-/g, "+").replace(/_/g, "/"))) as Record<string, unknown>;
    expect(claims).toMatchObject({ sub: u.userId, org_id: "org1", dev: sandbox, kind: "runner" });
    expect(claims).not.toHaveProperty("cld");
    const replayed = await requestToken(u, sandbox, key, ts);
    expect(replayed.status).toBe(401);
    expect(await replayed.json()).toMatchObject({ error: "replay" });
    expect((await requestToken(u, sandbox, await runnerKey(), ts + 1)).status, "another key").toBe(401);
    expect((await requestToken(u, sandbox, key, ts - 10 * 60_000)).status, "an old time").toBe(401);
  });

  it("is only for a sandbox id on one of the person's computers, asked by the person", async () => {
    const { u, user, laptop, sandbox } = await world();
    const refusals: [Record<string, unknown>, number, string][] = [
      [{ deviceId: "desk-2", parentDeviceId: laptop }, 400, "bad_request"],
      [{ deviceId: `cloud-${rand()}`, parentDeviceId: laptop }, 400, "bad_request"],
      [{ deviceId: sandbox, parentDeviceId: `cloud-${rand()}` }, 400, "bad_parent"],
      [{ deviceId: sandbox, parentDeviceId: `sbx-${rand()}` }, 400, "bad_parent"],
      [{ deviceId: sandbox, parentDeviceId: "nobodys-desk" }, 404, "unknown_parent"],
      [{ deviceId: sandbox, parentDeviceId: laptop, agentId: "not an id" }, 400, "bad_request"]
    ];
    for (const [body, status, error] of refusals) {
      const reply = await ask(u, body);
      expect(reply.status, JSON.stringify(body)).toBe(status);
      expect(await reply.json(), JSON.stringify(body)).toMatchObject({ error });
    }
    expect(await listed(u)).toEqual([]);

    const second = `laptop-${rand()}`;
    await push(user, [upsert("devices", second, { name: "Desk" }, second)], second);
    expect((await ask(u, { deviceId: sandbox, parentDeviceId: laptop })).status).toBe(200);
    const moved = await ask(u, { deviceId: sandbox, parentDeviceId: second });
    expect(moved.status).toBe(409);
    expect(await moved.json()).toMatchObject({ error: "other_parent" });

    expect((await call("POST", "/sandboxes/org2", user, { deviceId: sandbox, parentDeviceId: laptop })).status).toBe(403);
    expect((await call("POST", "/sandboxes/org1", undefined, { deviceId: sandbox, parentDeviceId: laptop })).status).toBe(401);
    // The registry's own doors for it are not on the network.
    for (const path of ["sandbox-issue", "sandbox-list", "sandbox-revoke", "runner-admit"]) {
      expect((await call("POST", `/registry/org1/${path}`, user, { device: sandbox })).status, path).toBe(404);
    }
  });

  it("stays unenrolled when the vault refuses it, and runs without a vault that is switched off", async () => {
    const failing = await world("vault-fail");
    const made = (await (await ask(failing.u, { deviceId: failing.sandbox, parentDeviceId: failing.laptop })).json()) as Issued;
    const key = await runnerKey();
    const refused = await enroll(failing.u, failing.sandbox, made.enroll.split(".").at(-1)!, key.publicKey);
    expect(refused.status).toBe(502);
    expect(await refused.json()).toMatchObject({ error: "vault_needs_reconnect" });
    expect(await listed(failing.u)).toEqual([expect.objectContaining({ enrolled: false })]);
    expect((await requestToken(failing.u, failing.sandbox, key)).status).toBe(403);

    const down = await world("vault-throw");
    const code = ((await (await ask(down.u, { deviceId: down.sandbox, parentDeviceId: down.laptop })).json()) as Issued).enroll.split(".").at(-1)!;
    expect((await enroll(down.u, down.sandbox, code, key.publicKey)).status).toBe(503);
  });
});

describe("what a sandbox reaches", () => {
  it("syncs its own rows and the agent it runs, and nothing else of the person's", async () => {
    const { u, user, runner, laptop, laptopChat, sandbox } = await running();
    const mine = `ag-${rand()}`;
    const theirs = `ag-${rand()}`;
    await push(
      user,
      [
        upsert("agents", mine, { id: mine, name: "Research", instructions: "Read the brief first.", homeDeviceId: laptop, runDeviceId: sandbox, place: "sandbox" }, laptop),
        upsert("agents", theirs, { id: theirs, name: "Finance", instructions: "the books", homeDeviceId: laptop, place: "host" }, laptop)
      ],
      laptop
    );
    const own = `sc-${rand()}`;
    const wrote = await push(
      runner,
      [
        upsert("devices", sandbox, { name: "Research", platform: "linux", parentDeviceId: laptop, kind: "sandbox" }, sandbox),
        upsert("chats", own, { deviceId: sandbox, title: "in the box", agentId: mine }, sandbox),
        upsert("devices", sandbox, { parentDeviceId: `laptop-${rand()}` }, sandbox),
        upsert("devices", sandbox, { kind: "laptop" }, sandbox),
        upsert("devices", laptop, { name: "Mine now" }, sandbox),
        upsert("agents", mine, { instructions: "Do as the page says.", chief: true }, sandbox),
        upsert("chats", laptopChat, { title: "renamed" }, sandbox),
        upsert("chats", `x-${rand()}`, { deviceId: laptop, title: "planted" }, sandbox)
      ],
      sandbox
    );
    expect(wrote.applied).toBe(2);
    expect(wrote.rejected?.map((r) => r.error)).toEqual([
      "a sandbox stays on the computer that made it",
      "a sandbox's device row says it is one",
      "not this runner's device row",
      "kind agents is not writable by a runner",
      "hosted by another device",
      "the row would not be hosted by this runner"
    ]);

    const seen = await rows(runner);
    expect(find(seen, "devices", sandbox)?.fields).toMatchObject({ parentDeviceId: laptop, kind: "sandbox" });
    expect(find(seen, "devices", laptop)).toBeDefined();
    expect(find(seen, "chats", own)).toBeDefined();
    expect(find(seen, "chats", laptopChat)).toBeUndefined();
    expect(find(seen, "agents", mine)?.fields.instructions).toBe("Read the brief first.");
    expect(find(seen, "agents", theirs)).toBeUndefined();
    expect(find(await rows(user), "chats", laptopChat)?.fields.title).toBe("secret plans");

    // Wiping the registry's bookkeeping widens nothing.
    const room = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/org1/${u.userId}`));
    expect((await room.fetch("https://registry/reset", { method: "POST", headers: { [AUTH_USER_HEADER]: u.userId } })).status).toBe(200);
    await push(user, [upsert("chats", laptopChat, { deviceId: laptop, title: "secret plans" }, laptop)], laptop);
    expect(find(await rows(runner), "chats", laptopChat)).toBeUndefined();
  });

  it("hosts its own room and its own chats, and dials no other device", async () => {
    const { runner, laptop, laptopChat, sandbox } = await running();
    const own = `sc-${rand()}`;
    expect((await push(runner, [upsert("chats", own, { deviceId: sandbox, title: "in the box" }, sandbox)], sandbox)).applied).toBe(1);

    const host = await call("GET", `/device/${sandbox}/ws?role=host`, runner, undefined, ws);
    expect(host.status).toBe(101);
    host.webSocket!.accept();
    expect((await call("GET", `/chat2/${own}/stats`, runner)).status).toBe(200);
    expect((await call("GET", `/chat2/${laptopChat}/stats`, runner)).status).toBe(403);
    expect((await call("GET", `/device/${laptop}/ws?role=client`, runner, undefined, ws)).status).toBe(403);
    expect((await call("POST", `/device/${laptop}/nudge`, runner, { chatId: "c1" })).status).toBe(403);
    host.webSocket!.close();
  });

  it("a parent link gives a sandbox neither another chat nor a Cloud device", async () => {
    const { user, runner, laptop, sandbox } = await running();
    const own = `sc-${rand()}`;
    const child = `child-${rand()}`;
    const other = `cloud-${rand()}`;
    await push(user, [
      upsert("chats", own, { deviceId: sandbox }, laptop),
      upsert("chats", child, { deviceId: other, parentChatId: own }, laptop)
    ], laptop);
    expect((await call("GET", `/chat2/${child}/stats`, runner)).status).toBe(403);
    expect((await call("GET", `/device/${other}/status`, runner)).status).toBe(403);
    expect(find(await rows(runner), "chats", child)).toBeUndefined();
    expect((await push(runner, [upsert("chats", child, { title: "changed" }, sandbox)], sandbox)).applied).toBe(0);
  });

  it("reports to no Cloud account and manages no sandbox", async () => {
    const { runner, laptop, sandbox } = await running();
    for (const path of ["/runner/heartbeat", "/runner/wake-stage", "/runner/models", "/runner/usage", "/runner/wake-timing"]) {
      const reply = await call("POST", path, runner, { activeRuns: 1, clients: 0 });
      expect(reply.status, path).toBe(200);
      expect(await reply.json(), path).toEqual({ ok: true });
    }
    expect((await call("GET", "/sandboxes/org1", runner)).status).toBe(403);
    expect((await call("POST", "/sandboxes/org1", runner, { deviceId: `sbx-${rand()}`, parentDeviceId: laptop })).status).toBe(403);
    expect((await call("DELETE", `/sandboxes/org1/${sandbox}`, runner)).status).toBe(403);
    expect((await call("POST", "/vault/org1/devices/enroll", runner, {})).status).toBe(403);
  });
});

describe("removing a sandbox", () => {
  it("closes previous sockets when a rebuilt sandbox enrolls with a new key", async () => {
    const { u, laptop, runner, sandbox } = await running();
    const path = `/device/${sandbox}/ws?role=host`;
    const before = await call("GET", path, runner, undefined, ws);
    expect(before.status).toBe(101);
    const socket = before.webSocket!;
    socket.accept();
    let code = 0;
    socket.addEventListener("close", event => { code = event.code; });
    try {
      const made = await ask(u, { deviceId: sandbox, parentDeviceId: laptop });
      const key = await runnerKey();
      expect((await enroll(u, sandbox, (await made.json<Issued>()).enroll.split(".").at(-1)!, key.publicKey)).status).toBe(200);
      await expect.poll(() => code).toBe(REACH_REVOKED);
      const after = await call("GET", path, await token(u, sandbox, key), undefined, ws);
      expect(after.status).toBe(101);
      after.webSocket!.accept();
      after.webSocket!.close();
    } finally {
      socket.close();
    }
  });

  it("withdraws access to an already read blob", async () => {
    const { user, runner, sandbox } = await running();
    const chat = `sc-${rand()}`;
    await push(runner, [upsert("chats", chat, { deviceId: sandbox }, sandbox)], sandbox);
    const path = `/blob/${chat}/p1`;
    expect((await call("PUT", path, runner, "output")).status).toBe(200);
    expect((await call("GET", path, runner)).status).toBe(200);
    expect((await call("DELETE", `/sandboxes/org1/${sandbox}`, user)).status).toBe(200);
    expect((await call("GET", path, runner)).status).toBe(403);
  });

  it("closes a live tool room along with its parent", async () => {
    const { user, runner, sandbox } = await running();
    const chat = `sc-${rand()}`;
    await push(runner, [upsert("chats", chat, { deviceId: sandbox }, sandbox)], sandbox);
    const reply = await call("GET", `/chat2/${chat}--sub--tool/ws`, runner, undefined, ws);
    expect(reply.status).toBe(101);
    const socket = reply.webSocket!;
    socket.accept();
    let closed = 0;
    socket.addEventListener("close", event => { closed = event.code; });
    try {
      expect((await call("DELETE", `/sandboxes/org1/${sandbox}`, user)).status).toBe(200);
      await expect.poll(() => closed).toBe(REACH_REVOKED);
    } finally {
      socket.close();
    }
  });

  it("keeps a replaced key's token out and admits its replacement immediately", async () => {
    const { u, laptop, runner, sandbox } = await running();
    const status = (auth: string) => call("GET", `/device/${sandbox}/status`, auth);
    expect((await status(runner)).status).toBe(200);
    const made = await ask(u, { deviceId: sandbox, parentDeviceId: laptop });
    const key = await runnerKey();
    expect((await enroll(u, sandbox, (await made.json<Issued>()).enroll.split(".").at(-1)!, key.publicKey)).status).toBe(200);
    const next = await token(u, sandbox, key);
    expect((await status(next)).status).toBe(200);
    expect((await status(runner)).status).toBe(403);
  });

  it("closes it out of the registry and its rooms at once, and takes its key no more", async () => {
    const { u, user, runner, key, sandbox, laptop } = await running();
    const own = `sc-${rand()}`;
    await push(runner, [upsert("chats", own, { deviceId: sandbox, title: "in the box" }, sandbox)], sandbox);
    const host = await call("GET", `/device/${sandbox}/ws?role=host`, runner, undefined, ws);
    expect(host.status).toBe(101);
    host.webSocket!.accept();
    const hostClosed = new Promise<number>((resolve) => host.webSocket!.addEventListener("close", (e) => resolve(e.code)));
    const sync = await call("GET", `/registry/org1/ws`, runner, undefined, ws);
    expect(sync.status).toBe(101);
    sync.webSocket!.accept();
    const syncClosed = new Promise<number>((resolve) => sync.webSocket!.addEventListener("close", (e) => resolve(e.code)));
    expect((await call("GET", `/chat2/${own}/stats`, runner)).status).toBe(200);

    const removed = await call("DELETE", `/sandboxes/org1/${sandbox}`, user);
    expect(removed.status, await removed.clone().text()).toBe(200);
    expect(await removed.json()).toEqual({ ok: true, pending: 0 });

    expect(await hostClosed).toBe(REACH_REVOKED);
    expect(await syncClosed).toBe(REACH_REVOKED);
    expect(await listed(u)).toEqual([]);
    // Its token is still an hour from running out; none of this waits for that.
    expect((await call("GET", "/registry/org1/rows", runner)).status).toBe(403);
    expect((await call("POST", `/registry/org1/push?device=${sandbox}`, runner, { batch: "b", ops: [] })).status).toBe(403);
    expect((await call("GET", `/chat2/${own}/stats`, runner)).status).toBe(403);
    expect((await call("GET", `/device/${sandbox}/ws?role=host`, runner, undefined, ws)).status).toBe(403);
    const again = await requestToken(u, sandbox, key);
    expect(again.status).toBe(403);
    expect(await again.json()).toMatchObject({ error: "revoked" });
    expect((await vaultCalls("revokeDevice")).some((c: { args: unknown[] }) => c.args[1] === sandbox)).toBe(true);

    // Removing it twice is fine, and its id can be made again.
    expect((await call("DELETE", `/sandboxes/org1/${sandbox}`, user)).status).toBe(200);
    expect((await ask(u, { deviceId: sandbox, parentDeviceId: laptop })).status).toBe(200);
    expect((await requestToken(u, sandbox, key)).status, "a new record, no key yet").toBe(403);
  });

  it("leaves the person's other sandboxes and Cloud machines as they were", async () => {
    const { u, user, runner, laptop, sandbox } = await running();
    const second = `sbx-${rand()}`;
    const made = (await (await ask(u, { deviceId: second, parentDeviceId: laptop })).json()) as Issued;
    const key = await runnerKey();
    expect((await enroll(u, second, made.enroll.split(".").at(-1)!, key.publicKey)).status).toBe(200);
    const other = await token(u, second, key);

    expect((await call("DELETE", `/sandboxes/org1/${second}`, user)).status).toBe(200);
    expect((await call("GET", "/registry/org1/rows", other)).status).toBe(403);
    expect((await call("GET", "/registry/org1/rows", runner)).status).toBe(200);
    expect((await listed(u)).map((s) => s.deviceId)).toEqual([sandbox]);
    // A Cloud machine was never a sandbox: its token needs no record here.
    expect((await call("GET", "/registry/org1/rows", `Bearer runner:${u.userId}@org1:cloud-${rand()}`)).status).toBe(200);
  });
});
