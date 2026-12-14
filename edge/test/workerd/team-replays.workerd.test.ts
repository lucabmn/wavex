import { env, runInDurableObject } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import type { Verified } from "../../src/auth";
import type { Env } from "../../src/env";
import { encodeHlc, type Op } from "../../src/registry-core";
import { handleTeamRoute } from "../../src/team-routes";
import { call, enroll, requestToken, runnerKey } from "./cloud-helpers";

// A client sends a batch until it hears it was taken. After a dropped
// connection, or falling back to HTTPS, the same batch comes a second time:
// what it wrote is there already. That is answered as done, never as a
// refusal, and the room is as it was after the first. What was never the
// sender's is refused as before, and alike whatever became of it.

const edgeEnv = { ...(env as unknown as Env), WORKOS_API_KEY: "sk_test" };

const rand = () => crypto.randomUUID().slice(0, 8);
const newId = (prefix: string) => `${prefix}_${crypto.randomUUID().replaceAll("-", "").slice(0, 16)}`;
let clock = 0;
const hlc = (device: string, at = Date.now()) => encodeHlc(at, clock++, device);
const upsert = (kind: string, id: string, set: Op["set"], device = "phone", at?: number): Op => ({ kind, id, op: "upsert", set, hlc: hlc(device, at) });
const update = (kind: string, id: string, set: Op["set"], device = "phone", at?: number): Op => ({ kind, id, op: "update", set, hlc: hlc(device, at) });
const remove = (kind: string, id: string, device = "phone", at?: number): Op => ({ kind, id, op: "delete", hlc: hlc(device, at) });
const bearer = (userId: string, org: string) => `Bearer ${userId}@${org}`;

type Pushed = { batch: string; applied: number; rejected?: { kind: string; id: string; error: string }[] };
type WireRow = { kind: string; id: string; deleted: boolean; fields: Record<string, unknown> };
type Stored = { seq: number; deleted: number; del_hlc: string | null; fields: string; clocks: string };

const teamRegistry = (org: string) => env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${org}/team-${org}`));

/** A team with two devices of its own, an agent on the first, and two
 * members who may each use that agent. */
const world = async () => {
  const org = newId("org");
  const admin = newId("user");
  await fetch("https://api.workos.com/__memberships", { method: "POST", body: JSON.stringify({ user_id: admin, organization_id: org, role: "admin" }) });
  const team = { userId: `team-${org}`, orgId: org };
  const asked = (userId: string, method: string, path: string, body?: unknown) => {
    const url = new URL(`https://edge.test${path}`);
    const auth: Verified = { userId, orgId: org, kind: "user" };
    const request = new Request(url, {
      method,
      headers: body === undefined ? {} : { "content-type": "application/json" },
      body: body === undefined ? undefined : JSON.stringify(body)
    });
    return handleTeamRoute(request, edgeEnv, auth, url) as Promise<Response>;
  };
  const keeps = async (ops: Op[]): Promise<Pushed> => {
    const reply = await asked(admin, "POST", `/team/${org}/registry/push?device=desk`, { batch: `b-${rand()}`, ops });
    expect(reply.status, await reply.clone().text()).toBe(200);
    return reply.json();
  };
  const server = async () => {
    const device = `tdev-${rand()}`;
    const made = await asked(admin, "POST", `/team/${org}/devices`, { deviceId: device, name: "Team server" });
    expect(made.status, await made.clone().text()).toBe(200);
    const key = await runnerKey();
    expect((await enroll(team, device, ((await made.json()) as { enroll: string }).enroll.split(".").at(-1)!, key.publicKey)).status).toBe(200);
    const granted = await requestToken(team, device, key);
    expect(granted.status, await granted.clone().text()).toBe(200);
    const runner = `Bearer ${((await granted.json()) as { accessToken: string }).accessToken}`;
    const row = await call("POST", `/registry/${org}/push?device=${device}`, runner, {
      batch: `b-${rand()}`,
      ops: [upsert("devices", device, { name: "Team server" }, device)]
    });
    expect(row.status, await row.clone().text()).toBe(200);
    return { device, runner };
  };
  const first = await server();
  const second = await server();
  const alice = newId("user");
  const bob = newId("user");
  const agent = `ag-${rand()}`;
  await keeps([
    upsert("agents", agent, { name: "Research", homeDeviceId: first.device, place: "host" }),
    upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "use" }),
    upsert("agentGrants", `${agent}.${bob}`, { agentId: agent, memberId: bob, level: "use" })
  ]);

  /** A member's batch, under the batch id given: sent again, it is the same. */
  const push = async (member: string, batch: string, ops: Op[]): Promise<Pushed> => {
    const reply = await call("POST", `/team/${org}/registry/push?device=phone`, bearer(member, org), { batch, ops });
    expect(reply.status, await reply.clone().text()).toBe(200);
    return reply.json();
  };
  /** A team device's batch, likewise. */
  const hosted = async (from: { device: string; runner: string }, batch: string, ops: Op[]): Promise<Pushed> => {
    const reply = await call("POST", `/registry/${org}/push?device=${from.device}`, from.runner, { batch, ops });
    expect(reply.status, await reply.clone().text()).toBe(200);
    return reply.json();
  };
  const rows = async (member: string): Promise<WireRow[]> => {
    const reply = await call("GET", `/team/${org}/registry/rows`, bearer(member, org));
    expect(reply.status, await reply.clone().text()).toBe(200);
    return ((await reply.json()) as { rows: WireRow[] }).rows;
  };
  /** The row as the room keeps it, its seq included. */
  const stored = (kind: string, id: string) =>
    runInDurableObject(teamRegistry(org), (_room, state) => [...state.storage.sql.exec<Stored>("SELECT seq, deleted, del_hlc, fields, clocks FROM rows WHERE kind = ? AND id = ?", kind, id)][0]);
  /** The registry forgets what was deleted long ago. */
  const forget = async () => {
    await runInDurableObject(teamRegistry(org), async (room) => {
      await (room as unknown as { backup(): Promise<void> }).backup();
    });
  };
  return { org, first, second, alice, bob, agent, push, hosted, rows, stored, forget };
};

/** Sends a batch twice and says what each answer was. */
const twice = async (send: () => Promise<Pushed>): Promise<[Pushed, Pushed]> => [await send(), await send()];

describe("a member's batch sent twice", () => {
  it("deleting their own chat: taken both times, and the chat is as deleted once", async () => {
    const { first, alice, agent, push, stored, rows } = await world();
    const hers = `tc-${rand()}`;
    expect(await push(alice, `b-${rand()}`, [upsert("chats", hers, { agentId: agent, deviceId: first.device, title: "a question" })])).toMatchObject({ applied: 1 });
    const batch = `b-${rand()}`;
    const del = remove("chats", hers);
    const once = await push(alice, batch, [del]);
    expect(once).toEqual({ batch, seq: expect.any(Number), applied: 1 });
    const after = await stored("chats", hers);
    const seen = await rows(alice);
    const again = await push(alice, batch, [del]);
    expect(again).toEqual({ batch, seq: expect.any(Number), applied: 0 });
    expect(await stored("chats", hers)).toEqual(after);
    expect(await rows(alice)).toEqual(seen);
  });

  it("creating, renaming and deleting a chat in one batch: taken both times, and the chat stays deleted", async () => {
    const { first, alice, agent, push, stored } = await world();
    const hers = `tc-${rand()}`;
    const batch = `b-${rand()}`;
    const ops = [
      upsert("chats", hers, { agentId: agent, deviceId: first.device, title: "a question" }),
      update("chats", hers, { title: "renamed" }),
      remove("chats", hers)
    ];
    const [once, again] = await twice(() => push(alice, batch, ops));
    expect(once).toEqual({ batch, seq: expect.any(Number), applied: 3 });
    const after = await stored("chats", hers);
    expect(after?.deleted).toBe(1);
    expect(again).toEqual({ batch, seq: expect.any(Number), applied: 0 });
    expect(await stored("chats", hers)).toEqual(after);
  });

  it("creating a chat, sent again once she deleted it: taken, and it is not brought back", async () => {
    const { first, alice, agent, push, stored } = await world();
    const hers = `tc-${rand()}`;
    const batch = `b-${rand()}`;
    const made = [upsert("chats", hers, { agentId: agent, deviceId: first.device, title: "a question" })];
    expect(await push(alice, batch, made)).toMatchObject({ applied: 1 });
    expect(await push(alice, `b-${rand()}`, [remove("chats", hers)])).toMatchObject({ applied: 1 });
    const after = await stored("chats", hers);
    expect(await push(alice, batch, made)).toEqual({ batch, seq: expect.any(Number), applied: 0 });
    expect(await stored("chats", hers)).toEqual(after);
    // What is newer than the deletion still brings back nothing.
    expect(await push(alice, `b-${rand()}`, [upsert("chats", hers, { title: "back" })])).toMatchObject({
      applied: 0,
      rejected: [{ kind: "chats", id: hers, error: "a member cannot revive a deleted chat" }]
    });
  });

  it("creating a chat that is there as it was sent: taken both times, one chat", async () => {
    const { first, alice, agent, push, stored } = await world();
    const hers = `tc-${rand()}`;
    const batch = `b-${rand()}`;
    const made = [upsert("chats", hers, { agentId: agent, deviceId: first.device, title: "a question", createdAt: 1_000 })];
    const once = await push(alice, batch, made);
    expect(once).toEqual({ batch, seq: expect.any(Number), applied: 1 });
    const after = await stored("chats", hers);
    expect(await push(alice, batch, made)).toEqual({ batch, seq: expect.any(Number), applied: 0 });
    expect(await stored("chats", hers)).toEqual(after);
  });

  it("deleting their own chat once the room forgot the deletion: taken, and nothing is written", async () => {
    const { first, alice, agent, push, stored, forget } = await world();
    const hers = `tc-${rand()}`;
    expect(await push(alice, `b-${rand()}`, [upsert("chats", hers, { agentId: agent, deviceId: first.device, title: "a question" }, "phone", 1_000)])).toMatchObject({ applied: 1 });
    const batch = `b-${rand()}`;
    const del = remove("chats", hers, "phone", 2_000);
    expect(await push(alice, batch, [del])).toMatchObject({ applied: 1 });
    await forget();
    expect(await stored("chats", hers)).toBeUndefined();
    expect(await push(alice, batch, [del])).toEqual({ batch, seq: expect.any(Number), applied: 0 });
    expect(await stored("chats", hers)).toBeUndefined();
  });
});

describe("what was never a member's is refused as before, and alike", () => {
  it("deleting a chat that never was, a colleague's that is gone, and one the room forgot: one answer", async () => {
    const { first, alice, bob, agent, push, stored, rows, forget } = await world();
    const gone = `tc-${rand()}`;
    const forgotten = `tc-${rand()}`;
    const never = `tc-${rand()}`;
    for (const [id, at] of [[gone, Date.now()], [forgotten, 1_000]] as const) {
      expect(await push(alice, `b-${rand()}`, [upsert("chats", id, { agentId: agent, deviceId: first.device, title: "hers" }, "phone", at)])).toMatchObject({ applied: 1 });
      expect(await push(alice, `b-${rand()}`, [remove("chats", id, "phone", at + 1)])).toMatchObject({ applied: 1 });
    }
    await forget();
    expect(await stored("chats", forgotten)).toBeUndefined();
    expect((await stored("chats", gone))?.deleted).toBe(1);
    const before = { gone: await stored("chats", gone), his: await rows(bob) };

    const answers: Pushed[] = [];
    for (const id of [never, gone, forgotten]) {
      const batch = "b-same";
      for (const answer of await twice(() => push(bob, batch, [remove("chats", id)]))) answers.push(answer);
    }
    const said = answers.map((a) => ({ applied: a.applied, errors: a.rejected?.map((r) => r.error) }));
    expect(said).toEqual(Array(6).fill({ applied: 0, errors: ["no chat of this member's to delete"] }));
    expect(await stored("chats", gone)).toEqual(before.gone);
    expect(await stored("chats", never)).toBeUndefined();
    expect(await stored("chats", forgotten)).toBeUndefined();
    expect(await rows(bob)).toEqual(before.his);

    // Saying again what her chat said is no word of his: refused, the chat stays hers and gone.
    const stale = await push(bob, `b-${rand()}`, [upsert("chats", gone, { title: "hers" }, "phone", 1)]);
    expect(stale).toMatchObject({ applied: 0, rejected: [{ kind: "chats", id: gone, error: "a member cannot revive a deleted chat" }] });
    // Changing what isn't there is nothing, whosever it was, as for an id that never was a chat.
    const changes = [await push(bob, `b-${rand()}`, [update("chats", gone, { title: "his" })]), await push(bob, `b-${rand()}`, [update("chats", never, { title: "his" })])];
    expect(changes.map((a) => ({ applied: a.applied, rejected: a.rejected }))).toEqual([
      { applied: 0, rejected: undefined },
      { applied: 0, rejected: undefined }
    ]);
    expect(await stored("chats", gone)).toEqual(before.gone);
    expect(await stored("chats", never)).toBeUndefined();
    expect(await rows(bob)).toEqual(before.his);
  });

  it("a colleague's chat that is there stays refused, sent once or twice", async () => {
    const { first, alice, bob, agent, push, stored } = await world();
    const hers = `tc-${rand()}`;
    expect(await push(alice, `b-${rand()}`, [upsert("chats", hers, { agentId: agent, deviceId: first.device, title: "hers" })])).toMatchObject({ applied: 1 });
    const before = await stored("chats", hers);
    const [once, again] = await twice(() => push(bob, "b-his", [remove("chats", hers)]));
    expect(once.rejected?.[0]?.error).toBe("another member's chat");
    expect(again.rejected?.[0]?.error).toBe("another member's chat");
    expect(await stored("chats", hers)).toEqual(before);
  });
});

describe("a team device's batch sent twice", () => {
  it("deleting a chat and its session it hosts: taken both times, and both are as deleted once", async () => {
    const { first, hosted, stored } = await world();
    const own = `tc-${rand()}`;
    expect(
      await hosted(first, `b-${rand()}`, [
        upsert("chats", own, { deviceId: first.device, title: "its own" }, first.device),
        upsert("sessions", own, { chatId: own, deviceId: first.device, status: "idle" }, first.device)
      ])
    ).toMatchObject({ applied: 2 });
    const batch = `b-${rand()}`;
    const ops = [remove("sessions", own, first.device), remove("chats", own, first.device)];
    const once = await hosted(first, batch, ops);
    expect(once).toEqual({ batch, seq: expect.any(Number), applied: 2 });
    const after = [await stored("chats", own), await stored("sessions", own)];
    const again = await hosted(first, batch, ops);
    expect(again).toEqual({ batch, seq: expect.any(Number), applied: 0 });
    expect([await stored("chats", own), await stored("sessions", own)]).toEqual(after);
  });

  it("making a chat and its session, sent again once it deleted them: taken, and neither comes back", async () => {
    const { first, hosted, stored } = await world();
    const own = `tc-${rand()}`;
    const batch = `b-${rand()}`;
    const made = [
      upsert("chats", own, { deviceId: first.device, title: "its own" }, first.device),
      upsert("sessions", own, { chatId: own, deviceId: first.device, status: "working" }, first.device)
    ];
    expect(await hosted(first, batch, made)).toMatchObject({ applied: 2 });
    expect(await hosted(first, `b-${rand()}`, [remove("sessions", own, first.device), remove("chats", own, first.device)])).toMatchObject({ applied: 2 });
    const after = [await stored("chats", own), await stored("sessions", own)];
    expect(await hosted(first, batch, made)).toEqual({ batch, seq: expect.any(Number), applied: 0 });
    expect([await stored("chats", own), await stored("sessions", own)]).toEqual(after);
    // What is newer than the deletion brings nothing back.
    expect(await hosted(first, `b-${rand()}`, [upsert("chats", own, { deviceId: first.device, title: "back" }, first.device)])).toMatchObject({
      applied: 0,
      rejected: [{ kind: "chats", id: own, error: "a runner cannot revive a deleted row" }]
    });
  });

  it("deleting a member's chat it hosts, once she deleted it: taken, as it could have deleted it", async () => {
    const { first, alice, agent, push, hosted, stored } = await world();
    const hers = `tc-${rand()}`;
    expect(await push(alice, `b-${rand()}`, [upsert("chats", hers, { agentId: agent, deviceId: first.device, title: "a question" })])).toMatchObject({ applied: 1 });
    expect(await push(alice, `b-${rand()}`, [remove("chats", hers)])).toMatchObject({ applied: 1 });
    const after = await stored("chats", hers);
    const batch = `b-${rand()}`;
    const [once, again] = await twice(() => hosted(first, batch, [remove("chats", hers, first.device)]));
    expect(once).toEqual({ batch, seq: expect.any(Number), applied: 0 });
    expect(again).toEqual({ batch, seq: expect.any(Number), applied: 0 });
    expect(await stored("chats", hers)).toEqual(after);
  });

  it("another device deletes nothing it did not host: refused alike, gone, never there, or forgotten", async () => {
    const { first, second, alice, agent, push, hosted, stored, forget } = await world();
    const own = `tc-${rand()}`;
    const old = `tc-${rand()}`;
    const hers = `tc-${rand()}`;
    const never = `tc-${rand()}`;
    expect(
      await hosted(first, `b-${rand()}`, [
        upsert("chats", own, { deviceId: first.device, title: "its own" }, first.device),
        upsert("chats", old, { deviceId: first.device, title: "long ago" }, first.device, 1_000)
      ])
    ).toMatchObject({ applied: 2 });
    expect(await hosted(first, `b-${rand()}`, [remove("chats", own, first.device), remove("chats", old, first.device, 2_000)])).toMatchObject({ applied: 2 });
    expect(await push(alice, `b-${rand()}`, [upsert("chats", hers, { agentId: agent, deviceId: first.device, title: "a question" })])).toMatchObject({ applied: 1 });
    expect(await push(alice, `b-${rand()}`, [remove("chats", hers)])).toMatchObject({ applied: 1 });
    await forget();
    expect(await stored("chats", old)).toBeUndefined();
    const before = [await stored("chats", own), await stored("chats", hers)];

    const answers: Pushed[] = [];
    for (const id of [own, hers, never, old]) {
      for (const answer of await twice(() => hosted(second, "b-same", [remove("chats", id, second.device)]))) answers.push(answer);
    }
    expect(answers.map((a) => ({ applied: a.applied, errors: a.rejected?.map((r) => r.error) }))).toEqual(
      Array(8).fill({ applied: 0, errors: ["no row of this runner's to delete"] })
    );
    // Nor is what the first device said of its chat the second's to say again.
    const stale = await hosted(second, `b-${rand()}`, [upsert("chats", own, { deviceId: first.device, title: "its own" }, second.device, 1)]);
    expect(stale).toMatchObject({ applied: 0, rejected: [{ kind: "chats", id: own, error: "a runner cannot revive a deleted row" }] });
    expect([await stored("chats", own), await stored("chats", hers)]).toEqual(before);
    expect(await stored("chats", never)).toBeUndefined();
    expect(await stored("chats", old)).toBeUndefined();
    // The first device, once the room forgot the deletion, is refused as well: nothing says it was its row.
    expect((await hosted(first, `b-${rand()}`, [remove("chats", old, first.device)])).rejected?.[0]?.error).toBe("no row of this runner's to delete");
  });
});
