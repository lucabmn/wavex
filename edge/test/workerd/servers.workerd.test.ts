import { env } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { sha256B64url } from "../../src/cloud/crypto";
import type { Env } from "../../src/env";
import { encodeHlc, type Op } from "../../src/registry-core";
import { normalServerCode } from "../../src/servers";
import { SERVER_CODE_MISSES_PER_MINUTE, userDirectoryStub } from "../../src/user-directory";
import { call, enroll, requestToken, runnerKey } from "./cloud-helpers";

// A person's own server, added by a short code: what the person does from a
// device that is signed in, what the server does with the code, and what it
// reaches afterwards.

const rand = () => crypto.randomUUID().slice(0, 8);
const newId = (prefix: string) => `${prefix}_${crypto.randomUUID().replaceAll("-", "").slice(0, 16)}`;
let clock = 0;
const hlc = (device: string) => encodeHlc(Date.now(), clock++, device);
const upsert = (kind: string, id: string, set: Op["set"], device: string): Op => ({ kind, id, op: "upsert", set, hlc: hlc(device) });

const bearer = (userId: string, orgId = "org1") => `Bearer ${userId}@${orgId}`;
const ws = { upgrade: "websocket" };

type Added = { deviceId: string; name?: string; addedBy: string; enrolled: boolean; code: string; expiresAt: number };
type Listed = Omit<Added, "code" | "expiresAt">;
type WireRow = { kind: string; id: string; deleted: boolean; fields: Record<string, unknown> };
type Pushed = { applied: number; rejected?: { kind: string; id: string; error: string }[] };

const servers = async (userId: string) =>
  ((await (await call("GET", "/servers/org1", bearer(userId))).json()) as { devices: Listed[] }).devices;

const add = async (userId: string, name?: string): Promise<Added> => {
  const made = await call("POST", "/servers/org1", bearer(userId), name === undefined ? {} : { name });
  expect(made.status, await made.clone().text()).toBe(200);
  return made.json();
};

/** What the server sends with the code it was given; each test asks from an
 * address of its own, so one test's wrong codes don't slow another's. */
const claim = (code: unknown, from: string) => call("POST", "/runner/claim", undefined, { code }, { "cf-connecting-ip": from });

const rows = async (auth: string): Promise<WireRow[]> => {
  const reply = await call("GET", "/registry/org1/rows", auth);
  expect(reply.status, await reply.clone().text()).toBe(200);
  return ((await reply.json()) as { rows: WireRow[] }).rows;
};

const push = async (auth: string, device: string, ops: Op[]): Promise<Pushed> => {
  const reply = await call("POST", `/registry/org1/push?device=${device}`, auth, { batch: `b-${rand()}`, ops });
  expect(reply.status, await reply.clone().text()).toBe(200);
  return reply.json();
};

const open = async (path: string, auth: string) => {
  const reply = await call("GET", path, auth, undefined, ws);
  expect(reply.status, path).toBe(101);
  const socket = reply.webSocket!;
  const closed: number[] = [];
  socket.addEventListener("close", (e) => closed.push(e.code));
  socket.accept();
  return { socket, closed };
};

/** A server the person added, enrolled and holding a token in their name. */
const server = async (userId = newId("user")) => {
  const me = { userId, orgId: "org1" };
  const added = await add(userId, "Build box");
  const claimed = await claim(added.code, `addr-${rand()}`);
  expect(claimed.status, await claimed.clone().text()).toBe(200);
  const { enroll: line } = (await claimed.json()) as { enroll: string };
  const key = await runnerKey();
  expect((await enroll(me, added.deviceId, line.split(".").at(-1)!, key.publicKey)).status).toBe(200);
  const granted = await requestToken(me, added.deviceId, key);
  expect(granted.status, await granted.clone().text()).toBe(200);
  const runner = `Bearer ${((await granted.json()) as { accessToken: string }).accessToken}`;
  expect(await push(runner, added.deviceId, [upsert("devices", added.deviceId, { name: "Build box", platform: "linux" }, added.deviceId)])).toMatchObject({
    applied: 1
  });
  return { userId, me, device: added.deviceId, key, runner };
};

describe("a person's own server", () => {
  it("is added from a signed-in device and enrolls with a short code, once", async () => {
    const alice = newId("user");
    const me = { userId: alice, orgId: "org1" };
    const from = `addr-${rand()}`;

    // Only the person, signed in, and only to what is theirs.
    expect((await call("POST", "/servers/org1", undefined, {})).status).toBe(401);
    expect((await call("POST", "/servers/org2", bearer(alice), {})).status).toBe(403);
    expect((await call("POST", "/servers/org1", `Bearer runner:${alice}@org1:cloud-${rand()}`, {})).status).toBe(403);
    expect((await call("POST", "/servers/org1", bearer(alice), { name: "x".repeat(200) })).status).toBe(400);

    const added = await add(alice, "Build box");
    expect(added).toMatchObject({ name: "Build box", addedBy: alice, enrolled: false });
    expect(added.deviceId).toMatch(/^srv-[A-Za-z0-9-]+$/);
    expect(added.code).toMatch(/^[A-HJ-NP-Z2-9]{4}-[A-HJ-NP-Z2-9]{4}$/);
    expect(added.expiresAt).toBeGreaterThan(Date.now());
    expect(await servers(alice)).toEqual([{ deviceId: added.deviceId, name: "Build box", addedBy: alice, enrolled: false, createdAt: expect.any(Number) }]);
    // Until it enrolls, a token naming it is let into nothing.
    expect((await call("GET", "/registry/org1/rows", `Bearer runner:${alice}@org1:${added.deviceId}`)).status).toBe(403);

    // What isn't a code is said to be none; a wrong one is unknown.
    expect((await claim("not a code", from)).status).toBe(400);
    expect((await claim(undefined, from)).status).toBe(400);
    const wrong = await claim("ABCD-EFGH", from);
    expect(wrong.status).toBe(404);
    expect(await wrong.json()).toMatchObject({ error: "unknown_code" });

    // The server types it as it likes, and is told what to enroll as.
    const claimed = await claim(` ${added.code.toLowerCase().replace("-", " ")} `, from);
    expect(claimed.status, await claimed.clone().text()).toBe(200);
    const told = (await claimed.json()) as { enroll: string; deviceId: string; name?: string };
    expect(told).toMatchObject({ deviceId: added.deviceId, name: "Build box" });
    const [orgId, owner, deviceId, code] = told.enroll.split(".");
    expect([orgId, owner, deviceId]).toEqual(["org1", alice, added.deviceId]);
    // The code is spent with that.
    expect((await claim(added.code, from)).status).toBe(404);

    const key = await runnerKey();
    // It enrolls as the person's and as no one else's, and never as a team's.
    expect((await enroll({ userId: newId("user"), orgId: "org1" }, added.deviceId, code!, key.publicKey)).status).toBe(404);
    expect((await enroll({ userId: "team-org1", orgId: "org1" }, added.deviceId, code!, key.publicKey)).status).toBe(400);
    expect((await enroll(me, added.deviceId, "not-the-code", key.publicKey)).status).toBe(403);
    expect((await requestToken(me, added.deviceId, key)).status).toBe(403);
    expect((await enroll(me, added.deviceId, code!, key.publicKey)).status).toBe(200);
    const taken = await enroll(me, added.deviceId, code!, (await runnerKey()).publicKey);
    expect(taken.status).toBe(409);
    expect((await requestToken(me, added.deviceId, await runnerKey())).status, "another key").toBe(401);
    expect((await requestToken(me, added.deviceId, key)).status).toBe(200);
    expect((await servers(alice))[0]).toMatchObject({ deviceId: added.deviceId, enrolled: true });
    // Another person's list has nothing of it, and a team's room keeps no person's server.
    expect(await servers(newId("user"))).toEqual([]);
  });

  it("reads and writes the person's registry as one of their computers, and manages nothing of the account", async () => {
    const { userId, device, runner } = await server();
    const laptop = `laptop-${rand()}`;
    const chat = `c-${rand()}`;
    const agent = `ag-${rand()}`;
    expect(
      await push(bearer(userId), laptop, [
        upsert("devices", laptop, { name: "MacBook" }, laptop),
        upsert("chats", chat, { deviceId: laptop, title: "On the laptop" }, laptop),
        upsert("agents", agent, { name: "Chief", homeDeviceId: device, chief: true, instructions: "Keep things moving." }, laptop),
        upsert("sidebarSections", `sec-${rand()}`, { name: "Work" }, laptop)
      ])
    ).toMatchObject({ applied: 4 });

    // Everything the person's computers read.
    const kept = await rows(runner);
    expect(kept.find((r) => r.kind === "chats" && r.id === chat)?.fields.title).toBe("On the laptop");
    expect(kept.find((r) => r.kind === "agents" && r.id === agent)?.fields.instructions).toBe("Keep things moving.");
    expect(kept.some((r) => r.kind === "sidebarSections")).toBe(true);

    // And everything they write: its own chats, and the agents that live on it.
    const mine = `c-${rand()}`;
    const group = `g-${rand()}`;
    const wrote = await push(runner, device, [
      upsert("chats", mine, { deviceId: device, agentId: agent, title: "Chief" }, device),
      upsert("agents", agent, { mainChatId: mine, role: "Chief of staff" }, device),
      upsert("agents", `ag-${rand()}`, { name: "Research", homeDeviceId: laptop }, device),
      upsert("agentGroups", group, { name: "Core" }, device)
    ]);
    expect(wrote).toMatchObject({ applied: 4 });
    expect(wrote.rejected ?? []).toEqual([]);
    const seen = await rows(bearer(userId));
    expect(seen.find((r) => r.kind === "agents" && r.id === agent)?.fields).toMatchObject({ mainChatId: mine, role: "Chief of staff" });

    // It hosts its own chats and device room, and reaches the others as a client does.
    expect((await call("GET", `/chat2/${mine}/stats`, runner)).status).toBe(200);
    expect((await call("GET", `/chat2/${chat}/stats`, runner)).status).toBe(200);
    expect((await call("GET", `/device/${device}/ws?role=host`, runner, undefined, ws)).status).toBe(101);
    expect((await call("GET", `/device/${laptop}/ws?role=host`, runner, undefined, ws)).status).toBe(403);

    // The account is the person's: a server adds no server and manages nothing.
    for (const [method, path] of [
      ["POST", "/servers/org1"],
      ["GET", "/servers/org1"],
      ["DELETE", `/servers/org1/${device}`],
      ["GET", "/integrations/org1"]
    ] as const) {
      expect((await call(method, path, runner, method === "POST" ? {} : undefined)).status, `${method} ${path}`).toBe(403);
    }
    // What a Cloud machine reports is taken and dropped: nobody runs or bills a server.
    expect((await call("POST", "/runner/heartbeat", runner, { activeRuns: 0, clients: 0 })).status).toBe(200);
    // Another person's registry is not its to read.
    expect((await call("GET", "/registry/org2/rows", runner)).status).not.toBe(200);
  });

  it("is out of all of it once the person removes it", async () => {
    const { userId, me, device, key, runner } = await server();
    const chat = `c-${rand()}`;
    expect(await push(runner, device, [upsert("chats", chat, { deviceId: device, title: "On the server" }, device)])).toMatchObject({ applied: 1 });
    const thread = await open(`/chat2/${chat}/ws?device=${device}`, runner);
    const own = await open(`/device/${device}/ws?role=host`, runner);
    const registry = await open("/registry/org1/ws", runner);
    const person = await open(`/chat2/${chat}/ws?device=phone`, bearer(userId));

    // Not another person's to remove.
    const other = await call("DELETE", `/servers/org1/${device}`, bearer(newId("user")));
    expect(other.status).toBe(200);
    expect((await call("GET", "/registry/org1/rows", runner)).status, "still in").toBe(200);

    const removed = await call("DELETE", `/servers/org1/${device}`, bearer(userId));
    expect(removed.status).toBe(200);
    expect(await removed.json()).toEqual({ ok: true, pending: 0 });
    await expect.poll(() => thread.closed).toEqual([4403]);
    await expect.poll(() => own.closed).toEqual([4403]);
    await expect.poll(() => registry.closed).toEqual([4403]);
    expect(person.closed, "the person stays in their chat").toEqual([]);
    for (const path of ["/registry/org1/rows", `/chat2/${chat}/stats`]) {
      expect((await call("GET", path, runner)).status, path).toBe(403);
    }
    expect((await call("GET", `/device/${device}/ws?role=host`, runner, undefined, ws)).status).toBe(403);
    expect((await requestToken(me, device, key)).status).toBe(403);
    expect(await servers(userId)).toEqual([]);
    person.socket.close();
  });

  it("gives a code a few minutes and one use, and slows whoever guesses", async () => {
    const alice = newId("user");
    const directory = userDirectoryStub(env as unknown as Env)!;
    const hashed = (code: string) => sha256B64url(`wavex-server-code\n${normalServerCode(code)}`);

    // A code that ran out stands for nothing.
    const late = await add(alice);
    await directory.keepServerCode(await hashed(late.code), { orgId: "org1", userId: alice, deviceId: late.deviceId }, Date.now() - 1);
    expect((await claim(late.code, `addr-${rand()}`)).status).toBe(404);

    // Nor does one whose server was removed before it was used.
    const gone = await add(alice);
    expect((await call("DELETE", `/servers/org1/${gone.deviceId}`, bearer(alice))).status).toBe(200);
    expect((await claim(gone.code, `addr-${rand()}`)).status).toBe(404);

    // Wrong codes from one place are counted; past the bound even the right one waits.
    const real = await add(alice);
    const guesser = `addr-${rand()}`;
    for (let i = 0; i < SERVER_CODE_MISSES_PER_MINUTE; i++) {
      expect((await claim("ZZZZ-ZZZZ", guesser)).status, `guess ${i}`).toBe(404);
    }
    expect((await claim("ZZZZ-ZZZZ", guesser)).status).toBe(429);
    expect((await claim(real.code, guesser)).status).toBe(429);
    // From elsewhere it is still good.
    expect((await claim(real.code, `addr-${rand()}`)).status).toBe(200);
  });
});
