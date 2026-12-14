import { SELF, env, runInDurableObject } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import type { Verified } from "../../src/auth";
import { FRAME, decodeFrame, encodeFrame, type Frame } from "../../src/chat-frames";
import { pendingChatWake } from "../../src/chat-wakes";
import { pendingNudges } from "../../src/device-nudges";
import type { Env } from "../../src/env";
import { dropTeamMember } from "../../src/member-access";
import { encodeHlc, type Op } from "../../src/registry-core";
import { handleTeamRoute } from "../../src/team-routes";
import { call, enroll, requestToken, runnerKey } from "./cloud-helpers";

// The team's boundary as someone who wants across it tries it: a colleague
// with a client of their own, a device of the team's that was taken over, a
// person who just left. Each team here is its own organization.

// The edge as it runs with WorkOS to ask: who is an admin of the team.
const edgeEnv = { ...(env as unknown as Env), WORKOS_API_KEY: "sk_test" };

const rand = () => crypto.randomUUID().slice(0, 8);
const newId = (prefix: string) => `${prefix}_${crypto.randomUUID().replaceAll("-", "").slice(0, 16)}`;
let clock = 0;
const hlc = (device: string, at = Date.now()) => encodeHlc(at, clock++, device);
const upsert = (kind: string, id: string, set: Op["set"], device = "phone", at?: number): Op => ({ kind, id, op: "upsert", set, hlc: hlc(device, at) });
const remove = (kind: string, id: string, device = "phone", at?: number): Op => ({ kind, id, op: "delete", hlc: hlc(device, at) });
const bearer = (userId: string, org: string) => `Bearer ${userId}@${org}`;
const ws = { upgrade: "websocket" };

type Pushed = { applied: number; rejected?: { kind: string; id: string; error: string }[] };
type WireRow = { kind: string; id: string; deleted: boolean; fields: Record<string, unknown> };
type Refusal = { error: string; message: string };

const refused = async (reply: Response, status: number, error: string) => {
  expect(reply.status, await reply.clone().text()).toBe(status);
  expect(((await reply.json()) as Refusal).error).toBe(error);
};

/** The most devices of one member a room keeps notes on (push-outcomes.ts). */
const MAX_MEMBER_DEVICES = 16;

const teamRegistry = (org: string) => env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${org}/team-${org}`));

/** A team with a device of its own, an agent on it, and two members who may
 * each use that agent. */
const world = async () => {
  const org = newId("org");
  const admin = newId("user");
  await fetch("https://api.workos.com/__memberships", { method: "POST", body: JSON.stringify({ user_id: admin, organization_id: org, role: "admin" }) });
  const team = { userId: `team-${org}`, orgId: org };

  /** A request as the edge answers it with WorkOS to ask. */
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
  /** What an admin writes to the team's registry. */
  const keeps = async (ops: Op[]): Promise<Pushed> => {
    const reply = await asked(admin, "POST", `/team/${org}/registry/push?device=desk`, { batch: `b-${rand()}`, ops });
    expect(reply.status, await reply.clone().text()).toBe(200);
    return reply.json();
  };

  /** A device an admin added: enrolled and holding a token in the team's
   * name, or only added (`enrolls: false`). */
  const server = async (enrolls = true) => {
    const device = `tdev-${rand()}`;
    const made = await asked(admin, "POST", `/team/${org}/devices`, { deviceId: device, name: "Team server" });
    expect(made.status, await made.clone().text()).toBe(200);
    if (!enrolls) return { device, runner: "" };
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

  const { device, runner } = await server();
  const alice = newId("user");
  const bob = newId("user");
  const agent = `ag-${rand()}`;
  await keeps([
    upsert("agents", agent, { name: "Research", homeDeviceId: device, place: "host" }),
    upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "use" }),
    upsert("agentGrants", `${agent}.${bob}`, { agentId: agent, memberId: bob, level: "use" })
  ]);

  /** A push as a member sends one: to the team's registry, in their name. */
  const push = async (member: string, ops: Op[]): Promise<Pushed> => {
    const reply = await call("POST", `/team/${org}/registry/push?device=phone`, bearer(member, org), { batch: `b-${rand()}`, ops });
    expect(reply.status, await reply.clone().text()).toBe(200);
    return reply.json();
  };
  const rows = async (member: string): Promise<WireRow[]> => {
    const reply = await call("GET", `/team/${org}/registry/rows`, bearer(member, org));
    expect(reply.status, await reply.clone().text()).toBe(200);
    return ((await reply.json()) as { rows: WireRow[] }).rows;
  };
  const chat = async (member: string, with_ = agent, on = device) => {
    const id = `tc-${rand()}`;
    expect(await push(member, [upsert("chats", id, { agentId: with_, deviceId: on, title: "a question" })]), id).toMatchObject({ applied: 1 });
    return id;
  };
  /** The member writes in their chat. */
  const says = async (member: string, chatId: string, words = "what is in the report?") => {
    const reply = await SELF.fetch(`https://edge.test/team/${org}/chat2/${chatId}/rows?device=phone&batchId=b-${rand()}`, {
      method: "POST",
      headers: { authorization: bearer(member, org) },
      body: new TextEncoder().encode(words)
    });
    expect(reply.status, await reply.clone().text()).toBe(200);
  };
  /** What a device of the team's writes to its registry. */
  const hosted = async (ops: Op[], as = runner, from = device): Promise<Pushed> => {
    const reply = await call("POST", `/registry/${org}/push?device=${from}`, as, { batch: `b-${rand()}`, ops });
    expect(reply.status, await reply.clone().text()).toBe(200);
    return reply.json();
  };
  return { org, admin, asked, keeps, server, device, runner, alice, bob, agent, push, rows, chat, says, hosted };
};

describe("a team's device that was taken over, and the chats on another of the team's devices", () => {
  it("is let into no member's chat there: not its room, what it started, nor its blobs", async () => {
    const { org, server, device, runner, alice, chat, says, hosted } = await world();
    const second = await server();
    const hers = await chat(alice);
    await says(alice, hers, "for the first device alone");
    const kid = `tc-${rand()}`;
    expect(await hosted([upsert("chats", kid, { deviceId: device, parentChatId: hers, title: "a part of it" }, device)])).toMatchObject({ applied: 1 });
    expect((await call("PUT", `/blob/${hers}/p1`, runner, "tool output")).status).toBe(200);
    const upload = await SELF.fetch(`https://edge.test/team/${org}/blob/${hers}/attachments/up1`, {
      method: "PUT",
      headers: { authorization: bearer(alice, org), "content-type": "text/plain" },
      body: new TextEncoder().encode("the report")
    });
    expect(upload.status, await upload.clone().text()).toBe(200);

    for (const [method, path] of [
      ["GET", `/chat2/${hers}/rows`],
      ["GET", `/chat2/${hers}/checkpoint`],
      ["GET", `/chat2/${hers}/tail`],
      ["GET", `/chat2/${hers}/stats`],
      ["POST", `/chat2/${hers}/rows?device=${second.device}&batchId=b-${rand()}`],
      ["PUT", `/chat2/${hers}/tail`],
      ["GET", `/chat2/${hers}--sub--toolu_01/rows`],
      ["GET", `/chat2/${kid}/rows`],
      ["GET", `/blob/${hers}/p1`],
      ["PUT", `/blob/${hers}/p2`],
      ["GET", `/blob/${hers}/attachments/up1`],
      ["DELETE", `/blob/${hers}/attachments/up1`]
    ] as const) {
      const reply = await call(method, path, second.runner, method === "GET" || method === "DELETE" ? undefined : "x");
      expect(reply.status, `${method} ${path}: ${await reply.text()}`).toBe(403);
    }
    expect((await call("GET", `/chat2/${hers}/ws?device=${second.device}`, second.runner, undefined, ws)).status).toBe(403);

    // The device that hosts it reads on, and what the member sent is whole.
    expect((await call("GET", `/chat2/${hers}/rows`, runner)).status).toBe(200);
    expect(await (await call("GET", `/blob/${hers}/attachments/up1`, runner)).text()).toBe("the report");
    // A chat that is no member's is its device's own as well: another of the team's is let into none on it.
    const own = `tc-${rand()}`;
    expect(await hosted([upsert("chats", own, { deviceId: device, title: "the device's own" }, device)])).toMatchObject({ applied: 1 });
    expect((await call("GET", `/chat2/${own}/stats`, runner)).status).toBe(200);
    expect((await call("GET", `/chat2/${own}/stats`, second.runner)).status).toBe(403);
  });

  it("reads and writes no blob of a chat it hosted once an admin removed it", async () => {
    const { org, admin, asked, device, runner, alice, chat } = await world();
    const hers = await chat(alice);
    expect((await call("PUT", `/blob/${hers}/p1`, runner, "tool output")).status).toBe(200);
    expect((await call("GET", `/blob/${hers}/p1`, runner)).status).toBe(200);
    expect((await call("GET", `/chat2/${hers}/stats`, runner)).status).toBe(200);

    expect((await asked(admin, "DELETE", `/team/${org}/devices/${device}`)).status).toBe(200);
    for (const [method, path] of [
      ["GET", `/blob/${hers}/p1`],
      ["PUT", `/blob/${hers}/p1`],
      ["GET", `/blob/${hers}/attachments/up1`],
      ["PUT", `/blob/${hers}/attachments/up2`],
      ["GET", `/chat2/${hers}/stats`]
    ] as const) {
      const reply = await call(method, path, runner, method === "GET" ? undefined : "x");
      expect(reply.status, `${method} ${path}: ${await reply.text()}`).toBe(403);
    }
  });
});

describe("a chat that was deleted from a team's registry", () => {
  it("is told to the member whose it was, and to no colleague or admin", async () => {
    const { org, admin, asked, alice, bob, device, chat, push, rows, hosted } = await world();
    const hers = await chat(alice);
    const kid = `tc-${rand()}`;
    expect(await hosted([upsert("chats", kid, { deviceId: device, parentChatId: hers, title: "a part of it" }, device)])).toMatchObject({ applied: 1 });
    expect(await hosted([upsert("sessions", kid, { deviceId: device, status: "idle" }, device)])).toMatchObject({ applied: 1 });

    const listening = async (member: string) => {
      const reply = await call("GET", `/team/${org}/registry/ws?device=phone`, bearer(member, org), undefined, ws);
      expect(reply.status).toBe(101);
      const socket = reply.webSocket!;
      socket.accept();
      const frames: { t: string; rows?: WireRow[] }[] = [];
      socket.addEventListener("message", (event) => frames.push(JSON.parse(event.data as string)));
      socket.send(JSON.stringify({ t: "hello", cursor: null, device: "phone" }));
      await expect.poll(() => frames.some((f) => f.t === "state")).toBe(true);
      return { socket, frames };
    };
    const [hersToo, his] = [await listening(alice), await listening(bob)];

    expect(await hosted([remove("sessions", kid, device), remove("chats", kid, device)])).toMatchObject({ applied: 2 });
    expect(await push(alice, [remove("chats", hers)])).toMatchObject({ applied: 1 });

    // Her other device is told that they are gone.
    await expect.poll(() => hersToo.frames.flatMap((f) => f.rows ?? []).filter((r) => r.deleted).map((r) => `${r.kind} ${r.id}`).sort()).toEqual(
      [`chats ${hers}`, `chats ${kid}`, `sessions ${kid}`].sort()
    );
    expect((await rows(alice)).filter((r) => r.deleted).map((r) => r.id).sort()).toEqual([hers, kid, kid].sort());
    // Nobody else is told that they ever were.
    const said = [JSON.stringify(his.frames), JSON.stringify(await rows(bob)), await (await asked(admin, "GET", `/team/${org}/registry/rows`)).text()].join("\n");
    expect(said).not.toContain(hers);
    expect(said).not.toContain(kid);
    hersToo.socket.close();
    his.socket.close();
  });

  it("leaves an id that is never a colleague's, also once the registry forgot the deletion", async () => {
    const { org, alice, bob, agent, device, chat, push, says, hosted } = await world();
    // A chat of hers from long ago, with what she wrote in it.
    const hers = `tc-${rand()}`;
    expect(await push(alice, [upsert("chats", hers, { agentId: agent, deviceId: device, title: "hers alone" }, "phone", 1_000)])).toMatchObject({ applied: 1 });
    await says(alice, hers, "for her eyes only");
    expect(await push(alice, [remove("chats", hers, "phone", 2_000)])).toMatchObject({ applied: 1 });
    // The registry forgets what was deleted long ago.
    await runInDurableObject(teamRegistry(org), async (room) => {
      await (room as unknown as { backup(): Promise<void> }).backup();
    });
    const kept = await runInDurableObject(teamRegistry(org), (_room, state) => [...state.storage.sql.exec("SELECT 1 FROM rows WHERE kind = 'chats' AND id = ?", hers)].length);
    expect(kept, "the deletion is forgotten").toBe(0);

    // A colleague makes no chat of that id theirs, and so reads nothing of its room.
    const taken = await push(bob, [upsert("chats", hers, { agentId: agent, deviceId: device, title: "his now" })]);
    expect(taken).toMatchObject({ applied: 0, rejected: [{ kind: "chats", id: hers, error: "a chat's id is its first member's for good" }] });
    await refused(await call("GET", `/team/${org}/chat2/${hers}/rows`, bearer(bob, org)), 403, "forbidden");
    // Nor does a device of the team's hang it into a colleague's thread.
    const his = await chat(bob);
    const hung = await hosted([upsert("chats", hers, { deviceId: device, parentChatId: his, title: "a part of his" }, device)]);
    expect(hung).toMatchObject({ applied: 0, rejected: [{ kind: "chats", id: hers, error: "a chat's id is its first member's for good" }] });
    await refused(await call("GET", `/team/${org}/chat2/${hers}/rows`, bearer(bob, org)), 403, "forbidden");

    // She makes it hers again, and reads what she wrote.
    expect(await push(alice, [upsert("chats", hers, { agentId: agent, deviceId: device, title: "hers again" })])).toMatchObject({ applied: 1 });
    expect(new TextDecoder().decode(await (await call("GET", `/team/${org}/chat2/${hers}/rows`, bearer(alice, org))).arrayBuffer())).toContain("for her eyes only");
  });
});

describe("a new chat with a team's agent", () => {
  it("is refused where the agent's home is no device of the team's, and one that is there stays", async () => {
    const { org, admin, asked, keeps, server, device, alice, agent, chat, push, rows } = await world();
    const before = await chat(alice);
    const waiting = await server(false);
    const leaving = await server();
    const [nowhere, soon] = [`ag-${rand()}`, `ag-${rand()}`];
    // An agent is given a home on a device of the team's and nowhere else, so one is left without where its device goes.
    expect(
      await keeps([
        upsert("agents", nowhere, { name: "Lost", homeDeviceId: leaving.device, place: "host" }),
        upsert("agents", soon, { name: "Expected", homeDeviceId: waiting.device, place: "host" }),
        upsert("agentGrants", `${nowhere}.${alice}`, { agentId: nowhere, memberId: alice, level: "use" }),
        upsert("agentGrants", `${soon}.${alice}`, { agentId: soon, memberId: alice, level: "use" })
      ])
    ).toMatchObject({ applied: 4 });
    expect((await asked(admin, "DELETE", `/team/${org}/devices/${leaving.device}`)).status).toBe(200);
    const lost = (await rows(alice)).find((r) => r.kind === "agents" && r.id === nowhere)!.fields.homeDeviceId as string;
    expect(lost).toBe(leaving.device);
    const homeless = "this agent's home is no device of the team's";
    const refusedAt = await push(alice, [upsert("chats", `tc-${rand()}`, { agentId: nowhere, deviceId: lost, title: "to no one" })]);
    expect(refusedAt).toMatchObject({ applied: 0, rejected: [{ kind: "chats", error: homeless }] });
    // A device an admin added that hasn't come yet is one of the team's.
    expect(await push(alice, [upsert("chats", `tc-${rand()}`, { agentId: soon, deviceId: waiting.device, title: "for when it comes" })])).toMatchObject({ applied: 1 });

    // Once its device is removed, the agent starts no chat; the one that is there is hers as it was.
    expect((await asked(admin, "DELETE", `/team/${org}/devices/${device}`)).status).toBe(200);
    const gone = await push(alice, [upsert("chats", `tc-${rand()}`, { agentId: agent, deviceId: device, title: "too late" })]);
    expect(gone).toMatchObject({ applied: 0, rejected: [{ kind: "chats", error: homeless }] });
    expect(await push(alice, [upsert("chats", before, { title: "renamed" })])).toMatchObject({ applied: 1 });
    expect((await rows(alice)).find((r) => r.kind === "chats" && r.id === before)?.fields).toMatchObject({ title: "renamed", memberId: alice });
    expect((await call("GET", `/team/${org}/chat2/${before}/stats`, bearer(alice, org))).status).toBe(200);
  });
});

describe("changes to team access", () => {
  it("reserves tool room ids for their parent instead of accepting them as member threads", async () => {
    const { alice, bob, agent, device, chat, push } = await world();
    const parent = await chat(alice);
    const child = parent + "--sub--tool";
    expect(await push(bob, [upsert("chats", child, { agentId: agent, deviceId: device })]))
      .toMatchObject({ applied: 0, rejected: [{ kind: "chats" }] });
  });

  it("keeps a collected member thread out of a different device's own chats", async () => {
    const { org, alice, agent, device, server, hosted, push } = await world();
    const other = await server();
    const id = `tc-${rand()}`;
    expect((await push(alice, [upsert("chats", id, { agentId: agent, deviceId: device }, "phone", 1000)])).applied).toBe(1);
    expect((await push(alice, [remove("chats", id, "phone", 2000)])).applied).toBe(1);
    await runInDurableObject(teamRegistry(org), room => (room as unknown as { backup(): Promise<void> }).backup());
    const own = upsert("chats", id, { deviceId: other.device }, other.device);
    expect(await hosted([own], other.runner, other.device)).toMatchObject({ applied: 0, rejected: [{ kind: "chats" }] });
    expect((await call("GET", `/chat2/${id}/stats`, other.runner)).status).toBe(403);
  });

  it("refuses a new thread on a removed run device even when the home remains", async () => {
    const { org, admin, asked, server, keeps, agent, alice, push } = await world();
    const other = await server();
    expect((await keeps([upsert("agents", agent, { runDeviceId: other.device })])).applied).toBe(1);
    expect((await asked(admin, "DELETE", `/team/${org}/devices/${other.device}`)).status).toBe(200);
    expect(await push(alice, [upsert("chats", `tc-${rand()}`, { agentId: agent, deviceId: other.device })]))
      .toMatchObject({ applied: 0, rejected: [{ kind: "chats" }] });
  });

  it("honors a departure on device requests while a worker still remembers the admin", async () => {
    const { org, admin, asked, device } = await world();
    const path = `/team/${org}/devices`;
    expect((await asked(admin, "GET", path)).status).toBe(200);
    expect(await dropTeamMember(env as unknown as Env, org, admin)).toBe(0);
    expect((await asked(admin, "GET", path)).status).toBe(403);
    expect((await asked(admin, "POST", path + "/" + device + "/rpc", { method: "DeviceStats" })).status).toBe(403);
    expect((await asked(admin, "POST", path, { deviceId: `tdev-${rand()}` })).status).toBe(403);
    expect((await asked(admin, "DELETE", path + "/" + device)).status).toBe(403);
  });

  it("closes the member's socket when their thread is deleted", async () => {
    const { org, alice, chat, push } = await world();
    const id = await chat(alice);
    const reply = await call("GET", `/team/${org}/chat2/${id}/ws`, bearer(alice, org), undefined, ws);
    expect(reply.status).toBe(101);
    const socket = reply.webSocket!;
    socket.accept();
    let code = 0;
    socket.addEventListener("close", event => { code = event.code; });
    try {
      expect((await push(alice, [remove("chats", id)])).applied).toBe(1);
      await expect.poll(() => code).toBe(4403);
    } finally {
      socket.close();
    }
  });
});

describe("a person who left a team", () => {
  it("is let into nothing of it for the minute a worker may still take them for a member", async () => {
    const { org, bob, chat } = await world();
    const his = await chat(bob);
    const auth = bearer(bob, org);
    // Told by a worker that heard of the leaving; this one still takes the token's word.
    expect(await dropTeamMember(env as unknown as Env, org, bob)).toBe(0);
    await refused(await call("GET", `/team/${org}/registry/rows`, auth), 403, "left_team");
    await refused(await call("POST", `/team/${org}/registry/push?device=phone`, auth, { batch: "b1", ops: [upsert("chats", his, { title: "still here" })] }), 403, "left_team");
    await refused(await call("GET", `/team/${org}/registry/ws?device=phone`, auth, undefined, ws), 403, "left_team");
    for (const path of [`/team/${org}/chat2/${his}/rows`, `/team/${org}/chat2/${his}/stats`, `/team/${org}/blob/${his}/p1`]) {
      expect((await call("GET", path, auth)).status, path).toBe(403);
    }
    expect((await call("GET", `/team/${org}/chat2/${his}/ws?device=phone`, auth, undefined, ws)).status).toBe(403);

    // After that minute every worker asks again, and one who is in the team again is let in.
    await runInDurableObject(teamRegistry(org), (_room, state) => {
      state.storage.sql.exec("UPDATE meta SET value = ? WHERE key = ?", String(Date.now() - 61_000), `memberLeft:${bob}`);
    });
    expect((await call("GET", `/team/${org}/registry/rows`, auth)).status).toBe(200);
    expect((await call("GET", `/team/${org}/chat2/${his}/stats`, auth)).status).toBe(200);
  });
});

describe("an admin who was made a member", () => {
  it("holds no socket that reads the team as its admin once every worker has asked again", async () => {
    const { org, admin } = await world();
    /** A socket on the team's registry as a worker opens one that still takes them for its admin. */
    const opens = async () => {
      const reply = await teamRegistry(org).fetch("https://registry/ws?device=desk", {
        headers: { upgrade: "websocket", "x-wavex-auth-user": `team-${org}`, "x-wavex-member": admin, "x-wavex-member-role": "admin" }
      });
      expect(reply.status).toBe(101);
      const socket = reply.webSocket!;
      socket.accept();
      const closed = new Promise<number>((resolve) => socket.addEventListener("close", (event) => resolve(event.code)));
      return { socket, closed };
    };
    const within = (closed: Promise<number>) => Promise.race([closed, new Promise<number>((resolve) => setTimeout(() => resolve(0), 1_000))]);

    const before = await opens();
    expect(await dropTeamMember(env as unknown as Env, org, admin, false)).toBe(0);
    expect(await within(before.closed)).toBe(4403);
    // A worker that didn't hear of it lets them in as the admin they were, for a minute at most.
    const late = await opens();
    await runInDurableObject(teamRegistry(org), async (room, state) => {
      state.storage.sql.exec("UPDATE meta SET value = ? WHERE key = ?", String(Date.now() - 1), `memberAsk:${admin}`);
      await (room as unknown as { alarm(): Promise<void> }).alarm();
    });
    expect(await within(late.closed)).toBe(4403);
    // What they open after that stays: every worker asks who they are by then.
    const after = await opens();
    await runInDurableObject(teamRegistry(org), (room) => (room as unknown as { alarm(): Promise<void> }).alarm());
    expect(await within(after.closed)).toBe(0);
    after.socket.close();
  });
});

describe("a push whose ops are not what an op is", () => {
  it("is refused as that, to a member and to a team's device, and changes nothing", async () => {
    const { org, alice, bob, chat, runner, device, rows } = await world();
    const hers = await chat(alice);
    const odd: unknown[] = [
      null,
      "chats",
      { ...upsert("chats", hers, { title: "taken" }), id: [hers] },
      { ...upsert("chats", hers, { title: "taken" }), kind: ["chats"] },
      { ...upsert("chats", hers, { title: "taken" }), hlc: [hlc("phone")] },
      { ...upsert("chats", hers, { title: "taken" }), clocks: { title: [hlc("phone")] } },
      { ...upsert("chats", "123", { title: "taken" }), id: 123 }
    ];
    for (const op of odd) {
      const body = { batch: `b-${rand()}`, ops: [op] };
      await refused(await call("POST", `/team/${org}/registry/push?device=phone`, bearer(bob, org), body), 400, "invalid_op");
      await refused(await call("POST", `/registry/${org}/push?device=${device}`, runner, body), 400, "invalid_op");
    }
    expect((await rows(alice)).find((row) => row.kind === "chats" && row.id === hers)?.fields.title).toBe("a question");
  });
});

/** A chat's socket speaking the room's frames. */
const speak = async (path: string, auth: string, hello: Record<string, unknown> = {}) => {
  const reply = await call("GET", path, auth, undefined, ws);
  expect(reply.status, path).toBe(101);
  const socket = reply.webSocket!;
  socket.accept();
  socket.binaryType = "arraybuffer";
  const frames: Frame[] = [];
  socket.addEventListener("message", (event) => {
    const frame = decodeFrame(new Uint8Array(event.data as ArrayBuffer));
    if (frame) frames.push(frame);
  });
  const send = (type: Frame["type"], header: Record<string, unknown>, payload?: Uint8Array) => {
    const frame = encodeFrame(type, header, payload);
    socket.send(frame.buffer.slice(frame.byteOffset, frame.byteOffset + frame.byteLength) as ArrayBuffer);
  };
  send(FRAME.hello, { device: "phone", ...hello });
  await expect.poll(() => frames.some((f) => f.type === FRAME.state)).toBe(true);
  return { socket, frames, send };
};

const bytes = (words: string) => new TextEncoder().encode(words);
const said = (frame: Frame) => new TextDecoder().decode(frame.payload);
const chatRoom = (chat: string) => env.CHAT_ROOMS.get(env.CHAT_ROOMS.idFromName(`chat2/${chat}`));
const deviceRoom = (device: string) => env.DEVICE_ROOMS.get(env.DEVICE_ROOMS.idFromName(`d2/${device}`));
/** A file sent as a chat's attachment. */
const upload = (path: string, auth: string, words = "the report") =>
  SELF.fetch(`https://edge.test${path}`, { method: "PUT", headers: { authorization: auth, "content-type": "text/plain" }, body: bytes(words) });
/** The whole of a chat's log, as one text. */
const log = async (path: string, auth: string) => new TextDecoder().decode(await (await call("GET", path, auth)).arrayBuffer());

describe("a chat a team's agent started from a member's", () => {
  const READ_ONLY = "read_only_chat";

  it("is the member's to read, live as well, and nothing of theirs is written to it", async () => {
    const { org, device, runner, alice, bob, chat, says, hosted, push } = await world();
    const hers = await chat(alice);
    const kid = `tc-${rand()}`;
    expect(await hosted([upsert("chats", kid, { deviceId: device, parentChatId: hers, title: "a part of it" }, device)])).toMatchObject({ applied: 1 });
    const host = (batch: string, words: string) =>
      SELF.fetch(`https://edge.test/chat2/${kid}/rows?device=${device}&batchId=${batch}`, { method: "POST", headers: { authorization: runner }, body: bytes(words) });
    expect((await host("b-host-1", "what the agent found")).status).toBe(200);
    expect((await upload(`/blob/${kid}/attachments/up1`, runner, "the agent's file")).status).toBe(200);
    const auth = bearer(alice, org);

    // She reads it by every way a chat is read.
    expect(await log(`/team/${org}/chat2/${kid}/rows`, auth)).toContain("what the agent found");
    expect((await call("GET", `/team/${org}/chat2/${kid}/stats`, auth)).status).toBe(200);
    expect(await (await call("GET", `/team/${org}/blob/${kid}/attachments/up1`, auth)).text()).toBe("the agent's file");

    // Nothing of hers is written to it over HTTPS: no row, no file, and none is taken away.
    const row = await SELF.fetch(`https://edge.test/team/${org}/chat2/${kid}/rows?device=phone&batchId=b-hers`, { method: "POST", headers: { authorization: auth }, body: bytes("her own words") });
    await refused(row, 403, READ_ONLY);
    await refused(await upload(`/team/${org}/blob/${kid}/attachments/up2`, auth), 403, READ_ONLY);
    await refused(await call("DELETE", `/team/${org}/blob/${kid}/attachments/up1`, auth), 403, READ_ONLY);
    await refused(await upload(`/team/${org}/blob/${kid}/attachments/up1`, auth, "hers instead"), 403, READ_ONLY);
    // Nor to what a tool of the agent's started there.
    await refused(
      await SELF.fetch(`https://edge.test/team/${org}/chat2/${kid}--sub--toolu_01/rows?device=phone&batchId=b-sub`, { method: "POST", headers: { authorization: auth }, body: bytes("her own words") }),
      403,
      READ_ONLY
    );

    // Her socket there reads, and hears what the agent writes next.
    const live = await speak(`/team/${org}/chat2/${kid}/ws?device=phone`, auth);
    live.send(FRAME.rowsReq, { after: 0 });
    await expect.poll(() => live.frames.some((f) => f.type === FRAME.rowsDone)).toBe(true);
    expect(live.frames.filter((f) => f.type === FRAME.row).map(said)).toEqual(["what the agent found"]);
    expect((await host("b-host-2", "and what it found next")).status).toBe(200);
    await expect.poll(() => live.frames.filter((f) => f.type === FRAME.row).map(said)).toEqual(["what the agent found", "and what it found next"]);
    live.send(FRAME.probe, {});
    await expect.poll(() => live.frames.some((f) => f.type === FRAME.probeOk)).toBe(true);
    // And writes nothing: a row she pushes is refused by name, and no one is told she is there.
    const watching = await speak(`/chat2/${kid}/ws?device=${device}`, runner, { device });
    live.send(FRAME.push, { batchId: "b-socket" }, bytes("her own words"));
    await expect.poll(() => live.frames.find((f) => f.type === FRAME.error)?.header).toMatchObject({ code: READ_ONLY, batchId: "b-socket" });
    live.send(FRAME.presence, { at: Date.now() }, bytes("typing"));
    live.send(FRAME.probe, {});
    await expect.poll(() => live.frames.filter((f) => f.type === FRAME.probeOk).length).toBe(2);
    expect(watching.frames.filter((f) => f.type === FRAME.row || f.type === FRAME.presence)).toEqual([]);

    // Nor by the frames of the relay, where a room speaks those.
    await runInDurableObject(chatRoom(kid), (room) => {
      const target = room as unknown as { env: Record<string, unknown> };
      target.env = { ...target.env, CHAT_RELAY_LAYER: "1" };
    });
    const peer = await speak(`/chat2/${kid}/ws?device=${device}`, runner, { device, relay: 1 });
    const relay = await speak(`/team/${org}/chat2/${kid}/ws?device=phone`, auth, { relay: 1, relaying: 1 });
    relay.send(FRAME.enqueue, { batchId: "b-queued" }, bytes("her own words"));
    await expect.poll(() => relay.frames.find((f) => f.type === FRAME.error)?.header).toMatchObject({ code: READ_ONLY, batchId: "b-queued" });
    relay.send(FRAME.relay, {}, bytes("her own words"));
    relay.send(FRAME.syncData, { to: device, xfer: "", offset: 0, total: 13 }, bytes("her own words"));
    relay.send(FRAME.delivered, { batchIds: ["b-host-1"] });
    // What she holds and what she asks the host for is passed on: that is how a chat is read there.
    relay.send(FRAME.announce, { hello: true }, bytes("what she holds"));
    relay.send(FRAME.syncReq, { to: device }, bytes("her version"));
    await expect.poll(() => peer.frames.filter((f) => f.type === FRAME.syncReq).map(said)).toEqual(["her version"]);
    expect(peer.frames.filter((f) => f.type === FRAME.announce).map(said)).toEqual(["what she holds"]);
    relay.send(FRAME.queueReq, {});
    await expect.poll(() => relay.frames.some((f) => f.type === FRAME.queueDone)).toBe(true);
    // Nothing of hers reaches the host as the chat's: asked for what she holds, she has nothing to give.
    expect(peer.frames.filter((f) => f.type === FRAME.relay)).toEqual([]);
    const given = peer.frames.filter((f) => f.type === FRAME.syncData);
    expect(given.map((f) => f.header)).toEqual([{ xfer: "", offset: 0, total: 0, gone: true, noDoc: true, device: "phone" }]);
    expect(given.map((f) => f.payload.byteLength)).toEqual([0]);
    const stats = (await (await call("GET", `/chat2/${kid}/stats`, runner)).json()) as { relayQueue: number; relayDirty: boolean };
    expect(stats).toMatchObject({ relayQueue: 0, relayDirty: false });
    for (const open of [live, watching, peer, relay]) open.socket.close();

    // What is there is what its host wrote, and the file is the agent's still.
    const kept = await log(`/chat2/${kid}/rows`, runner);
    expect(kept).toContain("and what it found next");
    expect(kept).not.toContain("her own words");
    expect(await (await call("GET", `/blob/${kid}/attachments/up1`, runner)).text()).toBe("the agent's file");
    expect((await call("GET", `/blob/${kid}/attachments/up2`, runner)).status).toBe(404);

    // How far she has read it is hers to say, and the chat she opened is hers to write as before.
    expect(await push(alice, [upsert("chats", kid, { lastSeenAt: Date.now() })])).toMatchObject({ applied: 1 });
    await says(alice, hers, "her next question");
    expect((await upload(`/team/${org}/blob/${hers}/attachments/up1`, auth)).status).toBe(200);
    expect((await call("DELETE", `/team/${org}/blob/${hers}/attachments/up1`, auth)).status).toBe(200);
    const own = await speak(`/team/${org}/chat2/${hers}/ws?device=phone`, auth);
    own.send(FRAME.push, { batchId: "b-own" }, bytes("and one more"));
    await expect.poll(() => own.frames.some((f) => f.type === FRAME.ack && f.header.batchId === "b-own")).toBe(true);
    own.socket.close();
    // No colleague reads it, as before.
    await refused(await call("GET", `/team/${org}/chat2/${kid}/rows`, bearer(bob, org)), 403, "forbidden");
  });
});

describe("a team's device, and the team's other devices", () => {
  it("reaches no room of another's: not the device's own, nor a chat's that is no member's", async () => {
    const { org, admin, asked, server, device, runner, hosted, alice, chat } = await world();
    const second = await server();
    const [own, kid] = [`tc-${rand()}`, `tc-${rand()}`];
    expect(
      await hosted([upsert("chats", own, { deviceId: device, title: "the device's own" }, device), upsert("chats", kid, { deviceId: device, parentChatId: own, title: "a part of it" }, device)])
    ).toMatchObject({ applied: 2 });
    expect((await call("PUT", `/blob/${own}/p1`, runner, "tool output")).status).toBe(200);
    expect((await upload(`/blob/${own}/attachments/up1`, runner)).status).toBe(200);
    const host = await call("GET", `/device/${device}/ws?role=host`, runner, undefined, ws);
    expect(host.status).toBe(101);
    host.webSocket!.accept();

    for (const [method, path] of [
      ["GET", `/chat2/${own}/rows`],
      ["GET", `/chat2/${own}/stats`],
      ["GET", `/chat2/${own}/checkpoint`],
      ["POST", `/chat2/${own}/rows?device=${second.device}&batchId=b-${rand()}`],
      ["PUT", `/chat2/${own}/tail`],
      ["GET", `/chat2/${kid}/rows`],
      ["GET", `/chat2/${own}--sub--toolu_01/rows`],
      ["GET", `/blob/${own}/p1`],
      ["PUT", `/blob/${own}/p2`],
      ["GET", `/blob/${own}/attachments/up1`],
      ["DELETE", `/blob/${own}/attachments/up1`],
      ["POST", `/device/${device}/nudge`]
    ] as const) {
      const reply = await call(method, path, second.runner, method === "GET" || method === "DELETE" ? undefined : method === "POST" && path.endsWith("/nudge") ? { chatId: own } : "x");
      expect(reply.status, `${method} ${path}: ${await reply.text()}`).toBe(403);
    }
    for (const path of [`/chat2/${own}/ws?device=${second.device}`, `/device/${device}/ws?role=client`, `/device/${device}/ws?role=host`]) {
      expect((await call("GET", path, second.runner, undefined, ws)).status, path).toBe(403);
    }

    // Each keeps its own: its room, the chats it hosts and what was started from them.
    expect((await call("GET", `/chat2/${own}/stats`, runner)).status).toBe(200);
    expect((await call("GET", `/chat2/${kid}/stats`, runner)).status).toBe(200);
    expect(await (await call("GET", `/blob/${own}/attachments/up1`, runner)).text()).toBe("the report");
    const secondHost = await call("GET", `/device/${second.device}/ws?role=host`, second.runner, undefined, ws);
    expect(secondHost.status).toBe(101);
    secondHost.webSocket!.accept();
    const theirs = `tc-${rand()}`;
    expect(await hosted([upsert("chats", theirs, { deviceId: second.device, title: "the second's own" }, second.device)], second.runner, second.device)).toMatchObject({ applied: 1 });
    expect((await call("GET", `/chat2/${theirs}/stats`, second.runner)).status).toBe(200);
    expect((await call("GET", `/chat2/${theirs}/stats`, runner)).status).toBe(403);
    // The team's registry is read by both as it was.
    const read = ((await (await call("GET", `/registry/${org}/rows`, second.runner)).json()) as { rows: WireRow[] }).rows;
    expect(read.filter((r) => r.kind === "chats").map((r) => r.id)).toEqual(expect.arrayContaining([own, kid, theirs]));
    // And who sets an agent up still asks either what it offers, through the team's own route.
    for (const asks of [device, second.device]) {
      const reply = await asked(admin, "POST", `/team/${org}/devices/${asks}/rpc`, { method: "NotAsked" });
      await refused(reply, 403, "method_not_asked");
    }
    // A member's chat is let to its host as before.
    const hers = await chat(alice);
    expect((await call("GET", `/chat2/${hers}/stats`, runner)).status).toBe(200);
    expect((await call("GET", `/chat2/${hers}/stats`, second.runner)).status).toBe(403);
    host.webSocket!.close();
    secondHost.webSocket!.close();
  });

  it("writes nothing of a chat another of them hosts: not its row, where it hangs, nor what it is doing", async () => {
    const { org, server, device, hosted } = await world();
    const second = await server();
    const others = (ops: Op[]) => hosted(ops, second.runner, second.device);
    const [theirs, reported, mine, kid] = [`tc-${rand()}`, `tc-${rand()}`, `tc-${rand()}`, `tc-${rand()}`];
    expect(
      await others([
        upsert("chats", theirs, { deviceId: second.device, title: "the second's own", cwd: "/srv/second" }, second.device),
        upsert("chats", reported, { deviceId: second.device, title: "the second's other" }, second.device),
        upsert("sessions", reported, { chatId: reported, deviceId: second.device, status: "working" }, second.device)
      ])
    ).toMatchObject({ applied: 3 });
    expect(await hosted([upsert("chats", mine, { deviceId: device, title: "the first's own" }, device)])).toMatchObject({ applied: 1 });

    const another = "hosted by another device";
    const under = "a team's device starts a chat only under one it hosts";
    const errors = (pushed: Pushed) => [pushed.applied, pushed.rejected?.map((r) => r.error)];
    expect(
      errors(
        await hosted([
          upsert("chats", theirs, { title: "renamed" }, device),
          upsert("chats", theirs, { archived: true }, device),
          upsert("chats", theirs, { cwd: "/srv/first", config: { accessMode: "full" } }, device),
          { ...upsert("chats", theirs, { title: "renamed" }, device), op: "update" },
          upsert("chats", theirs, { parentChatId: mine }, device),
          upsert("chats", theirs, { deviceId: device }, device),
          remove("chats", theirs, device),
          // What it is doing, where its host has said nothing of that yet and where it has.
          upsert("sessions", theirs, { chatId: theirs, deviceId: device, status: "working" }, device),
          upsert("sessions", theirs, { chatId: theirs, deviceId: second.device, status: "working" }, device),
          upsert("sessions", reported, { status: "idle" }, device),
          remove("sessions", reported, device)
        ])
      )
    ).toEqual([0, Array.from({ length: 11 }, () => another)]);

    // It starts no chat on another device, and hangs none of its own under a chat another hosts.
    expect(
      errors(
        await hosted([
          upsert("chats", `tc-${rand()}`, { deviceId: second.device, title: "planted" }, device),
          upsert("chats", kid, { deviceId: device, parentChatId: theirs, title: "hung there" }, device),
          upsert("chats", mine, { parentChatId: theirs }, device),
          upsert("devices", second.device, { name: "renamed" }, device)
        ])
      )
    ).toEqual([0, ["the row would not be hosted by this runner", under, under, "not this runner's device row"]]);
    // So none there is its child to put away.
    expect(errors(await hosted([remove("chats", theirs, device), remove("chats", reported, device), remove("sessions", reported, device)]))).toEqual([0, [another, another, another]]);

    // Each is as its host left it, and its host's to write still.
    const kept = async () => ((await (await call("GET", `/registry/${org}/rows`, second.runner)).json()) as { rows: WireRow[] }).rows;
    const row = async (kind: string, id: string) => (await kept()).find((r) => r.kind === kind && r.id === id);
    expect(await row("chats", theirs)).toMatchObject({ deleted: false, fields: { deviceId: second.device, title: "the second's own", cwd: "/srv/second" } });
    expect(Object.keys((await row("chats", theirs))!.fields)).not.toEqual(expect.arrayContaining(["archived", "parentChatId", "config"]));
    expect(await row("sessions", reported)).toMatchObject({ deleted: false, fields: { deviceId: second.device, status: "working" } });
    expect(await row("sessions", theirs)).toBeUndefined();
    expect(
      await others([
        upsert("chats", theirs, { title: "its host's word", archived: true }, second.device),
        upsert("sessions", theirs, { chatId: theirs, deviceId: second.device, status: "idle" }, second.device),
        remove("sessions", reported, second.device),
        remove("chats", reported, second.device)
      ])
    ).toMatchObject({ applied: 4 });

    // Its own it writes as before: its row, a chat under it, what each is doing, their going, and its own device's row.
    expect(
      errors(
        await hosted([
          upsert("chats", mine, { title: "renamed", archived: true, cwd: "/srv/first" }, device),
          upsert("chats", kid, { deviceId: device, parentChatId: mine, title: "a part of it" }, device),
          upsert("sessions", mine, { chatId: mine, deviceId: device, status: "working" }, device),
          upsert("sessions", kid, { chatId: kid, deviceId: device, status: "working" }, device),
          upsert("devices", device, { name: "Team server, renamed" }, device)
        ])
      )
    ).toEqual([5, undefined]);
    expect(errors(await hosted([remove("sessions", kid, device), remove("chats", kid, device)]))).toEqual([2, undefined]);
  });
});

describe("where a team's agent lives and runs", () => {
  const UNSEEN = "who keeps an agent moves it only to a device they are told of";
  const UNKEPT = "an agent lives and runs on a device of the team's";

  it("is changed by who keeps it only to a device they already read of, and by an admin to any device the team keeps", async () => {
    const { org, asked, keeps, server, device, alice, agent, push, rows } = await world();
    const second = await server();
    const waiting = await server(false);
    await keeps([upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "manage" })]);
    const hers = async () => (await rows(alice)).find((r) => r.kind === "agents" && r.id === agent)!.fields;
    const told = async () => (await rows(alice)).filter((r) => r.kind === "devices").map((r) => r.id);
    expect(await told()).toEqual([device]);

    // She names a device she learnt the id of: its row, its presence and what it offers would be hers.
    const moved = await push(alice, [
      upsert("agents", agent, { homeDeviceId: second.device }),
      upsert("agents", agent, { runDeviceId: second.device }),
      upsert("agents", agent, { name: "Moved", homeDeviceId: device, runDeviceId: second.device }),
      upsert("agents", agent, { runDeviceId: waiting.device }),
      upsert("agents", agent, { runDeviceId: `tdev-${rand()}` }),
      upsert("agents", agent, { homeDeviceId: "laptop-of-hers" })
    ]);
    expect(moved.applied).toBe(0);
    expect(moved.rejected?.map((r) => r.error)).toEqual([UNSEEN, UNSEEN, UNSEEN, UNSEEN, UNKEPT, UNKEPT]);
    expect(await hers()).toMatchObject({ name: "Research", homeDeviceId: device });
    expect((await hers()).runDeviceId).toBeUndefined();
    expect(await told()).toEqual([device]);
    await refused(await asked(alice, "POST", `/team/${org}/devices/${second.device}/rpc`, { method: "ListModels" }), 403, "forbidden");

    // What she leaves as it is says nothing, and a device she reads of already is hers to name.
    expect(await push(alice, [upsert("agents", agent, { ...(await hers()), name: "Renamed" } as Op["set"])])).toMatchObject({ applied: 1 });
    expect(await push(alice, [upsert("agents", agent, { runDeviceId: device })])).toMatchObject({ applied: 1 });
    expect(await push(alice, [upsert("agents", agent, { runDeviceId: null })])).toMatchObject({ applied: 1 });
    // An agent she was given on the second device makes it one she reads of.
    const other = `ag-${rand()}`;
    await keeps([
      upsert("agents", other, { name: "Finance", homeDeviceId: second.device, place: "host" }),
      upsert("agentGrants", `${other}.${alice}`, { agentId: other, memberId: alice, level: "see" })
    ]);
    expect((await told()).sort()).toEqual([device, second.device].sort());
    expect(await push(alice, [upsert("agents", agent, { runDeviceId: second.device })])).toMatchObject({ applied: 1 });
    expect(await hers()).toMatchObject({ name: "Renamed", homeDeviceId: device, runDeviceId: second.device });

    // An admin moves it to any device the team keeps, one that hasn't come yet included, and to none it doesn't.
    const lost = await keeps([
      upsert("agents", agent, { homeDeviceId: `tdev-${rand()}` }),
      upsert("agents", agent, { runDeviceId: "laptop-of-hers" }),
      upsert("agents", `ag-${rand()}`, { name: "Nowhere", homeDeviceId: `tdev-${rand()}`, place: "host" })
    ]);
    expect(lost.applied).toBe(0);
    expect(lost.rejected?.map((r) => r.error)).toEqual([UNKEPT, UNKEPT, UNKEPT]);
    expect(await keeps([upsert("agents", agent, { homeDeviceId: waiting.device, runDeviceId: null })])).toMatchObject({ applied: 1 });
    expect(await hers()).toMatchObject({ homeDeviceId: waiting.device });
  });

  it("stays what it was when its device is removed, and is then moved to one that is there", async () => {
    const { org, admin, asked, keeps, server, device, alice, agent, push, rows } = await world();
    const second = await server();
    await keeps([upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "manage" })]);
    expect((await asked(admin, "DELETE", `/team/${org}/devices/${device}`)).status).toBe(200);
    const whole = (await rows(alice)).find((r) => r.kind === "agents" && r.id === agent)!.fields;
    expect(whole.homeDeviceId).toBe(device);
    // Sent whole with the home it has, by who keeps it and by an admin: a rename and no more.
    expect(await push(alice, [upsert("agents", agent, { ...whole, name: "Renamed" } as Op["set"])])).toMatchObject({ applied: 1 });
    expect(await keeps([upsert("agents", agent, { ...whole, name: "Renamed again" } as Op["set"])])).toMatchObject({ applied: 1 });
    expect(await keeps([upsert("agents", agent, { homeDeviceId: second.device })])).toMatchObject({ applied: 1 });
  });
});

describe("a device a member names without having to prove it", () => {
  it("is nudged for their chat only where it is the chat's host", async () => {
    const { org, server, device, alice, chat } = await world();
    const second = await server();
    const hers = await chat(alice);
    const auth = bearer(alice, org);
    const nudged = (which: string) => runInDurableObject(deviceRoom(which), (_room, state) => pendingNudges(state.storage.sql).map((n) => n.chat_id));
    const waking = () => runInDurableObject(chatRoom(hers), (_room, state) => pendingChatWake(state.storage.sql)?.host_device ?? null);
    const post = (hint: string) =>
      SELF.fetch(`https://edge.test/team/${org}/chat2/${hers}/rows?device=phone&batchId=b-${rand()}&hostDevice=${hint}`, { method: "POST", headers: { authorization: auth }, body: bytes("a row") });

    // Another of the team's devices, by an id she learnt: by a row, and by a socket.
    expect((await post(second.device)).status).toBe(200);
    expect(await waking()).toBeNull();
    const live = await speak(`/team/${org}/chat2/${hers}/ws?device=phone&hostDevice=${second.device}`, auth);
    live.send(FRAME.push, { batchId: "b-socket" }, bytes("a row"));
    await expect.poll(() => live.frames.some((f) => f.type === FRAME.ack)).toBe(true);
    live.socket.close();
    expect(await waking()).toBeNull();
    expect(await nudged(second.device)).toEqual([]);

    // The device that hosts her chat is woken for it.
    expect((await post(device)).status).toBe(200);
    await expect.poll(() => nudged(device)).toEqual([hers]);
    expect(await nudged(second.device)).toEqual([]);
  });

  it("is nudged by no other device of the team's through a chat's room", async () => {
    const { server, device, runner, hosted } = await world();
    const second = await server();
    const own = `tc-${rand()}`;
    expect(await hosted([upsert("chats", own, { deviceId: device, title: "the device's own" }, device)])).toMatchObject({ applied: 1 });
    const reply = await SELF.fetch(`https://edge.test/chat2/${own}/rows?device=${device}&batchId=b-${rand()}&hostDevice=${second.device}`, { method: "POST", headers: { authorization: runner }, body: bytes("a row") });
    expect(reply.status, await reply.clone().text()).toBe(200);
    expect(await runInDurableObject(chatRoom(own), (_room, state) => pendingChatWake(state.storage.sql) ?? null)).toBeNull();
    expect(await runInDurableObject(deviceRoom(second.device), (_room, state) => pendingNudges(state.storage.sql))).toEqual([]);
  });

  it("fills no room's notes on who pushed, however many they name and whatever they call them", async () => {
    const { org, alice, bob, chat, push } = await world();
    const hers = await chat(alice);
    const auth = bearer(alice, org);
    const outcomes = (room: DurableObjectStub) =>
      runInDurableObject(room, (held) => (held as unknown as { mergedOutcomes(): Record<string, { ok: number }> }).mergedOutcomes());
    const named = (kept: Record<string, unknown>) => Object.keys(kept).filter((key) => key.includes(alice));

    // The team's registry: forty devices over HTTPS, and names that are none over a socket.
    for (let i = 0; i < 40; i++) {
      const reply = await call("POST", `/team/${org}/registry/push?device=phone-${i}`, auth, { batch: `b-${rand()}`, ops: [upsert("chats", hers, { title: `renamed ${i}` })] });
      expect(reply.status, await reply.clone().text()).toBe(200);
    }
    const reply = await call("GET", `/team/${org}/registry/ws?device=phone`, auth, undefined, ws);
    const socket = reply.webSocket!;
    socket.accept();
    const frames: { t: string; batch?: string }[] = [];
    socket.addEventListener("message", (event) => frames.push(JSON.parse(event.data as string)));
    const odd = ["x".repeat(4000), "a device/with a path", "<script>", " "];
    for (const [i, device] of odd.entries()) {
      socket.send(JSON.stringify({ t: "hello", cursor: null, device }));
      socket.send(JSON.stringify({ t: "push", batch: `ws-${i}`, ops: [upsert("chats", hers, { title: `again ${i}` })] }));
      await expect.poll(() => frames.some((f) => f.t === "ack" && f.batch === `ws-${i}`)).toBe(true);
    }
    socket.close();
    const kept = await outcomes(teamRegistry(org));
    expect(named(kept).length).toBeGreaterThan(0);
    expect(named(kept).length).toBeLessThanOrEqual(MAX_MEMBER_DEVICES);
    for (const device of odd) expect(JSON.stringify(Object.keys(kept))).not.toContain(device.trim() === "" ? `${alice}/ ` : device);
    // The newest are the ones kept, and a colleague's are counted apart.
    expect(named(kept).some((key) => key.endsWith("/phone-39"))).toBe(true);
    expect(named(kept).some((key) => key.endsWith("/phone-0"))).toBe(false);
    await push(bob, [upsert("chats", `tc-${rand()}`, { title: "no agent named" })]);
    expect(Object.keys(await outcomes(teamRegistry(org))).filter((key) => key.includes(bob)).length).toBe(1);

    // Her chat's room: the same, by a row and by a socket.
    for (let i = 0; i < 40; i++) {
      const row = await SELF.fetch(`https://edge.test/team/${org}/chat2/${hers}/rows?device=phone-${i}&batchId=b-${rand()}`, { method: "POST", headers: { authorization: auth }, body: bytes("a row") });
      expect(row.status, await row.clone().text()).toBe(200);
    }
    for (const [i, device] of odd.entries()) {
      const live = await speak(`/team/${org}/chat2/${hers}/ws?device=phone`, auth, { device });
      live.send(FRAME.push, { batchId: `b-odd-${i}` }, bytes("a row"));
      await expect.poll(() => live.frames.some((f) => f.type === FRAME.ack)).toBe(true);
      live.socket.close();
    }
    const inChat = await outcomes(chatRoom(hers));
    expect(named(inChat).length).toBeGreaterThan(0);
    expect(named(inChat).length).toBeLessThanOrEqual(MAX_MEMBER_DEVICES);
    expect(Object.keys(inChat).filter((key) => !key.includes(alice))).toEqual([]);
    expect(named(inChat).some((key) => key.endsWith("/phone-39"))).toBe(true);
  });
});

describe("the files waiting in a team's chats", () => {
  /** The edge with room for `objects` files in all. */
  const limited = (org: string, objects: number) => {
    const quotaEnv = { ...(env as unknown as Env), ATTACHMENT_QUOTA_OBJECTS: String(objects) };
    return async (member: string, chat: string, id: string, method = "PUT") => {
      const url = new URL(`https://edge.test/team/${org}/blob/${chat}/attachments/${id}`);
      const body = method === "PUT" ? bytes("the report") : undefined;
      const request = new Request(url, { method, body, headers: body ? { "content-length": String(body.length) } : {} });
      const reply = (await handleTeamRoute(request, quotaEnv, { userId: member, orgId: org, kind: "user" }, url)) as Response;
      return { status: reply.status, body: (await reply.json().catch(() => ({}))) as Record<string, unknown> };
    };
  };

  it("are counted for the team, and a member is told that there is no room and not how much the team holds", async () => {
    const { org, runner, alice, bob, chat } = await world();
    const [hers, his] = [await chat(alice), await chat(bob)];
    const sends = limited(org, 2);
    expect((await upload(`/blob/${his}/attachments/d1`, runner)).status).toBe(200);
    expect((await upload(`/blob/${his}/attachments/d2`, runner)).status).toBe(200);

    const over = await sends(alice, hers, "up1");
    expect(over.status).toBe(507);
    expect(over.body.error).toBe("quota_exceeded");
    expect(Object.keys(over.body).sort()).toEqual(["error", "message"]);
    expect(JSON.stringify(over.body)).not.toMatch(/used/i);
  });

  it("leave one member a part of the team's room and no more", async () => {
    const { org, runner, alice, bob, chat } = await world();
    const [hers, more, his] = [await chat(alice), await chat(alice), await chat(bob)];
    const sends = limited(org, 8);
    // A quarter of eight is hers, across her chats.
    expect((await sends(alice, hers, "up1")).status).toBe(200);
    expect((await sends(alice, more, "up2")).status).toBe(200);
    const over = await sends(alice, hers, "up3");
    expect(over.status).toBe(507);
    expect(over.body.error).toBe("member_quota_exceeded");
    expect(Object.keys(over.body).sort()).toEqual(["error", "message"]);
    // Sent again under a name she holds it is the same file, and one collected frees its place.
    expect((await sends(alice, hers, "up1")).status).toBe(200);
    expect((await call("DELETE", `/blob/${more}/attachments/up2`, runner)).status).toBe(200);
    expect((await sends(alice, hers, "up3")).status).toBe(200);
    // A colleague has a part of his own, and the team's device is held to the team's alone.
    expect((await sends(bob, his, "up1")).status).toBe(200);
    for (const id of ["d1", "d2", "d3"]) expect((await upload(`/blob/${his}/attachments/${id}`, runner)).status, id).toBe(200);
  });
});

describe("a chat's row, as its member reads it", () => {
  // What a list of chats shows of one, and what says whose it is and where it hangs.
  const SHOWN = [
    "agentId", "archived", "childKind", "createdAt", "deviceId", "id", "lastMessageAt", "lastMessagePreview", "lastSeenAt",
    "memberId", "memberName", "parentChatId", "roomGen", "sleepUntil", "sleepWokeAt", "sleptAt", "taskNeeds", "title"
  ];
  const DOING = ["blockedOnWait", "chatId", "deviceId", "lastCompletedTurn", "lastTurnOutcome", "runningSubagents", "startedAt", "status", "updatedAt", "waiting"];
  const list = { lastMessagePreview: "the last line", lastMessageAt: 5, lastSeenAt: 4, sleepUntil: 9, sleptAt: 8, sleepWokeAt: 7, taskNeeds: "your say on the budget", archived: false, createdAt: 3 };
  const machine = {
    cwd: "/srv/team/research",
    harnessSessionId: "sess-team",
    config: { harness: "codex", access: "full" },
    spaceId: "sp-books",
    branch: "feature/secret",
    checkoutId: "co-1",
    sourceContext: { checkoutId: "co-1", repoRoot: "/srv/team/repo", cwd: "/srv/team/repo/sub", branch: "feature/secret", observedAt: 1 },
    assignedBy: "tc-other",
    taskLane: "doing",
    taskRank: "a0",
    somethingLater: "of a newer build"
  };
  const OF_THE_MACHINE = /srv\/team|sess-|codex|sp-books|feature\/secret|co-1|tc-other|newer build|secrets\.env/;
  type Clocked = WireRow & { clocks: Record<string, string> };

  it("holds what a list of chats shows, and nothing of the machine it runs on or of how it runs there", async () => {
    const { org, device, runner, alice, agent, chat, hosted, push, rows } = await world();
    const hers = await chat(alice);
    const kid = `tc-${rand()}`;
    const auth = bearer(alice, org);
    const reply = await call("GET", `/team/${org}/registry/ws?device=phone`, auth, undefined, ws);
    const socket = reply.webSocket!;
    socket.accept();
    const frames: { t: string; rows?: Clocked[] }[] = [];
    socket.addEventListener("message", (event) => frames.push(JSON.parse(event.data as string)));
    socket.send(JSON.stringify({ t: "hello", cursor: null, device: "phone" }));
    await expect.poll(() => frames.filter((f) => f.t === "state").length).toBe(1);

    const doing = {
      chatId: hers, deviceId: device, status: "working", updatedAt: 5, startedAt: 4, blockedOnWait: true, runningSubagents: 2, lastCompletedTurn: "t-1",
      lastTurnOutcome: { status: "completed", finishedAt: 5 },
      waiting: { since: 1, on: [] },
      // What a terminal on the device calls itself and reports: the device's own, like the commands beside it.
      terminalActivity: { terminalId: "term-1", app: "vim", title: "vim /srv/team/secrets.env", updatedAt: 5, report: { state: "blocked", message: "unsaved: /srv/team/secrets.env" } },
      backgroundTasks: [{ id: "bg-1", command: "cat /srv/team/secrets.env", startedAt: 1 }],
      somethingLater: "of a newer build"
    };
    expect(
      await hosted([
        upsert("chats", hers, { ...list, ...machine, id: hers }, device),
        upsert("chats", kid, { deviceId: device, parentChatId: hers, childKind: "side", title: "a part of it", ...machine }, device),
        upsert("sessions", hers, doing, device)
      ])
    ).toMatchObject({ applied: 3 });

    const read = (from: Clocked[] | WireRow[], what: string) => {
      const [own, started, session] = [find(from, "chats", hers), find(from, "chats", kid), find(from, "sessions", hers)];
      expect(Object.keys(own.fields).sort(), what).toEqual(SHOWN.filter((key) => !["childKind", "memberName", "parentChatId"].includes(key)));
      expect(own.fields, what).toMatchObject({ ...list, id: hers, agentId: agent, deviceId: device, memberId: alice, roomGen: 2, title: "a question" });
      expect(Object.keys(started.fields).sort(), what).toEqual(["childKind", "deviceId", "memberId", "parentChatId", "title"]);
      expect(Object.keys(session.fields).sort(), what).toEqual(DOING);
      // What it waits on is hers to read whole, and to answer.
      expect(session.fields.waiting, what).toEqual({ since: 1, on: [] });
      for (const row of [own, started, session]) {
        expect(JSON.stringify(row), what).not.toMatch(OF_THE_MACHINE);
        for (const key of Object.keys((row as Clocked).clocks ?? {})) expect([...SHOWN, ...DOING], `${what}: the clock of ${key}`).toContain(key);
      }
      return own.fields;
    };
    const find = (from: WireRow[], kind: string, id: string) => {
      const row = from.find((r) => r.kind === kind && r.id === id);
      expect(row, `${kind} ${id}`).toBeDefined();
      return row!;
    };
    // The change as it reaches her socket, the whole when she asks again, and over HTTPS.
    await expect.poll(() => frames.filter((f) => f.t === "rows").length).toBe(1);
    read(frames.find((f) => f.t === "rows")!.rows!, "the change");
    socket.send(JSON.stringify({ t: "hello", cursor: 0, device: "phone" }));
    await expect.poll(() => frames.filter((f) => f.t === "state").length).toBe(2);
    read(frames.filter((f) => f.t === "state")[1]!.rows!, "the state");
    socket.close();
    const shown = read(await rows(alice), "over HTTPS");

    // The device that runs it reads it whole.
    const kept = async () => ((await (await call("GET", `/registry/${org}/rows`, runner)).json()) as { rows: WireRow[] }).rows;
    expect(find(await kept(), "chats", hers).fields).toMatchObject(machine);
    expect(find(await kept(), "sessions", hers).fields).toMatchObject(doing);

    // She sends back what she was shown, with what she wasn't sent empty: a rename, and nothing goes.
    const empty = Object.fromEntries(Object.keys(machine).map((key) => [key, null]));
    const whole = await push(alice, [upsert("chats", hers, { ...shown, ...empty, title: "renamed" } as Op["set"])]);
    expect(whole).toMatchObject({ applied: 1 });
    expect(whole.rejected).toBeUndefined();
    expect(find(await kept(), "chats", hers).fields).toMatchObject({ ...machine, title: "renamed" });
    // Her clock is on none of it, and none of it is hers to set.
    expect(await hosted([upsert("chats", hers, { config: { harness: "codex", access: "ask" }, branch: "feature/next" }, device)])).toMatchObject({ applied: 1 });
    expect(find(await kept(), "chats", hers).fields).toMatchObject({ config: { harness: "codex", access: "ask" }, branch: "feature/next" });
    const set = await push(alice, [upsert("chats", hers, { config: { access: "full" } }), upsert("chats", hers, { spaceId: "sp-hers" }), upsert("chats", hers, { branch: "main" })]);
    expect(set.rejected?.map((r) => r.error)).toEqual(["a member does not set a chat's config", "a member does not set a chat's spaceId", "a member does not set a chat's branch"]);
  });

  it("is the same to an admin of the team, of a chat of their own", async () => {
    const { org, admin, asked, keeps, device, agent, hosted } = await world();
    await keeps([upsert("agentGrants", `${agent}.${admin}`, { agentId: agent, memberId: admin, level: "use" })]);
    const theirs = `tc-${rand()}`;
    expect(await keeps([upsert("chats", theirs, { agentId: agent, deviceId: device, title: "an admin's question" })])).toMatchObject({ applied: 1 });
    expect(await hosted([upsert("chats", theirs, machine, device)])).toMatchObject({ applied: 1 });
    const seen = ((await (await asked(admin, "GET", `/team/${org}/registry/rows`)).json()) as { rows: WireRow[] }).rows.find((r) => r.kind === "chats" && r.id === theirs)!;
    for (const key of Object.keys(seen.fields)) expect(SHOWN, key).toContain(key);
    expect(JSON.stringify(seen)).not.toMatch(OF_THE_MACHINE);
  });
});

/** What a member does to a chat of theirs in a list of chats: marks it as
 * read, puts it away, brings it back, renames it, and deletes it. */
const tidies = async (push: (member: string, ops: Op[]) => Promise<Pushed>, member: string, chatId: string, rows: (member: string) => Promise<WireRow[]>) => {
  for (const set of [{ lastSeenAt: Date.now() }, { archived: true }, { archived: false }, { title: "tidied" }]) {
    expect(await push(member, [upsert("chats", chatId, set)]), JSON.stringify(set)).toMatchObject({ applied: 1 });
  }
  expect((await rows(member)).find((r) => r.kind === "chats" && r.id === chatId)?.fields).toMatchObject({ archived: false, title: "tidied", memberId: member });
  expect(await push(member, [remove("chats", chatId)])).toMatchObject({ applied: 1 });
  expect((await rows(member)).find((r) => r.kind === "chats" && r.id === chatId)).toMatchObject({ deleted: true });
};

describe("a team's agent moved to another of the team's devices", () => {
  it("leaves a member's chats that are there where they run, and starts a new one where it runs now", async () => {
    const { keeps, server, device, runner, alice, agent, push, rows, chat, says, hosted } = await world();
    const second = await server();
    // Its row says where it runs as well as where it lives.
    expect(await keeps([upsert("agents", agent, { runDeviceId: device })])).toMatchObject({ applied: 1 });
    const before = await chat(alice);
    const ofAgent = async () => (await rows(alice)).find((r) => r.kind === "agents" && r.id === agent)!.fields;

    // Moved home alone, its turns still run where they did: a new chat goes there.
    expect(await keeps([upsert("agents", agent, { homeDeviceId: second.device })])).toMatchObject({ applied: 1 });
    const elsewhere = await push(alice, [upsert("chats", `tc-${rand()}`, { agentId: agent, deviceId: second.device, title: "too soon" })]);
    expect(elsewhere).toMatchObject({ applied: 0, rejected: [{ kind: "chats", error: "a team chat runs where its agent does" }] });
    expect(await keeps([upsert("agents", agent, { runDeviceId: second.device })])).toMatchObject({ applied: 1 });
    expect(await ofAgent()).toMatchObject({ homeDeviceId: second.device, runDeviceId: second.device });

    // A new chat runs on the new device, and on the old one not at all.
    const left = await push(alice, [upsert("chats", `tc-${rand()}`, { agentId: agent, deviceId: device, title: "the old way" })]);
    expect(left).toMatchObject({ applied: 0, rejected: [{ kind: "chats", error: "a team chat runs where its agent does" }] });
    const after = await chat(alice, agent, second.device);
    await says(alice, after);
    expect((await call("GET", `/chat2/${after}/stats`, second.runner)).status).toBe(200);
    expect((await call("GET", `/chat2/${after}/stats`, runner)).status).toBe(403);

    // The chat that was there keeps its device, by no one's word: its member's, an admin's or the new device's.
    expect((await rows(alice)).find((r) => r.kind === "chats" && r.id === before)?.fields).toMatchObject({ agentId: agent, deviceId: device });
    expect((await push(alice, [upsert("chats", before, { deviceId: second.device })])).rejected?.[0]?.error).toBe("a chat keeps its deviceId");
    expect((await keeps([upsert("chats", before, { deviceId: second.device })])).rejected?.[0]?.error).toBe("another member's chat");
    expect((await hosted([upsert("chats", before, { deviceId: second.device }, second.device)], second.runner, second.device)).applied).toBe(0);
    // Its member writes there as before, and the old device hosts it on.
    await says(alice, before, "and one more about the old one");
    expect((await call("GET", `/chat2/${before}/stats`, runner)).status).toBe(200);
    expect((await call("GET", `/chat2/${before}/stats`, second.runner)).status).toBe(403);
    expect(await hosted([upsert("sessions", before, { chatId: before, deviceId: device, status: "idle" }, device)])).toMatchObject({ applied: 1 });
    expect((await rows(alice)).find((r) => r.kind === "chats" && r.id === before)?.fields.deviceId).toBe(device);
  });
});

describe("a member's own chat with an agent that was put away", () => {
  it("is still theirs to mark as read, put away, bring back, rename and delete, and to read; nothing is written to it, and no chat is started there", async () => {
    const { org, keeps, device, alice, bob, agent, push, rows, chat, says } = await world();
    const hers = await chat(alice);
    const his = await chat(bob);
    await says(alice, hers, "what she asked before");
    // Bob may only see it by the time it is put away.
    expect(
      await keeps([upsert("agentGrants", `${agent}.${bob}`, { agentId: agent, memberId: bob, level: "see" }), upsert("agents", agent, { archived: true })])
    ).toMatchObject({ applied: 2 });

    for (const [member, id] of [
      [alice, hers],
      [bob, his]
    ] as const) {
      const seen = await rows(member);
      // The agent is gone for them, and so is the device it is on: the chat names the agent's id and no more of it.
      expect(seen.find((r) => r.kind === "agents"), member).toBeUndefined();
      expect(seen.filter((r) => r.kind === "devices"), member).toEqual([]);
      expect(seen.filter((r) => r.kind === "chats").map((r) => r.id)).toEqual([id]);
      expect(seen.find((r) => r.kind === "chats" && r.id === id)?.fields).toMatchObject({ agentId: agent, deviceId: device, memberId: member });
      expect(JSON.stringify(seen)).not.toContain("Research");
    }

    // She reads what was said there, and writes nothing to it; Bob, who may only see the agent, is not let in.
    const auth = bearer(alice, org);
    expect(await log(`/team/${org}/chat2/${hers}/rows`, auth)).toContain("what she asked before");
    const written = await SELF.fetch(`https://edge.test/team/${org}/chat2/${hers}/rows?device=phone&batchId=b-${rand()}`, { method: "POST", headers: { authorization: auth }, body: bytes("more") });
    await refused(written, 403, "agent_archived");
    await refused(await call("GET", `/team/${org}/chat2/${his}/rows`, bearer(bob, org)), 403, "forbidden");

    // No one starts a chat with it.
    for (const member of [alice, bob]) {
      const started = await push(member, [upsert("chats", `tc-${rand()}`, { agentId: agent, deviceId: device, title: "again" })]);
      expect(started).toMatchObject({ applied: 0, rejected: [{ kind: "chats", error: "a team chat is with one of the team's agents" }] });
    }

    // Each tidies their own chat in their list, and no colleague's.
    expect((await push(bob, [upsert("chats", hers, { archived: true })])).rejected?.[0]?.error).toBe("another member's chat");
    expect((await push(bob, [remove("chats", hers)])).rejected?.[0]?.error).toBe("another member's chat");
    await tidies(push, alice, hers, rows);
    await tidies(push, bob, his, rows);
  });
});

describe("a member's own chat with an agent whose device was removed", () => {
  it("is still theirs to mark as read, put away, bring back, rename and delete, and no new chat is started there", async () => {
    const { org, admin, asked, device, alice, agent, push, rows, chat } = await world();
    const hers = await chat(alice);
    expect((await asked(admin, "DELETE", `/team/${org}/devices/${device}`)).status).toBe(200);
    const seen = await rows(alice);
    expect(seen.find((r) => r.kind === "agents" && r.id === agent)?.fields.homeDeviceId).toBe(device);
    expect(seen.find((r) => r.kind === "devices" && r.id === device)).toMatchObject({ deleted: true });

    const started = await push(alice, [upsert("chats", `tc-${rand()}`, { agentId: agent, deviceId: device, title: "to no one" })]);
    expect(started).toMatchObject({ applied: 0, rejected: [{ kind: "chats", error: "this agent's home is no device of the team's" }] });
    await tidies(push, alice, hers, rows);
  });
});

describe("a chat a team's agent started from a member's, once the member deleted theirs", () => {
  it("is still the member's to read, and nothing of theirs is written to it", async () => {
    const { org, device, runner, alice, agent, push, rows, chat, hosted } = await world();
    const hers = await chat(alice);
    const kid = `tc-${rand()}`;
    // The device names the agent on what it starts, as on any chat.
    expect(await hosted([upsert("chats", kid, { agentId: agent, deviceId: device, parentChatId: hers, title: "a part of it" }, device)])).toMatchObject({ applied: 1 });
    expect((await SELF.fetch(`https://edge.test/chat2/${kid}/rows?device=${device}&batchId=b-${rand()}`, { method: "POST", headers: { authorization: runner }, body: bytes("what the agent found") })).status).toBe(200);
    expect(await push(alice, [remove("chats", hers)])).toMatchObject({ applied: 1 });

    const auth = bearer(alice, org);
    expect((await rows(alice)).find((r) => r.kind === "chats" && r.id === kid)?.fields).toMatchObject({ parentChatId: hers, memberId: alice });
    expect(await log(`/team/${org}/chat2/${kid}/rows`, auth)).toContain("what the agent found");
    const row = await SELF.fetch(`https://edge.test/team/${org}/chat2/${kid}/rows?device=phone&batchId=b-${rand()}`, { method: "POST", headers: { authorization: auth }, body: bytes("her own words") });
    await refused(row, 403, "read_only_chat");
    await refused(await upload(`/team/${org}/blob/${kid}/attachments/up1`, auth), 403, "read_only_chat");
    expect(await log(`/chat2/${kid}/rows`, runner)).not.toContain("her own words");
    // And it stays its host's: she marks it as read and no more.
    expect(await push(alice, [upsert("chats", kid, { lastSeenAt: Date.now() })])).toMatchObject({ applied: 1 });
    expect((await push(alice, [remove("chats", kid)])).rejected?.[0]?.error).toBe("a chat started inside another is its host's");
    expect((await push(alice, [upsert("chats", kid, { title: "hers now" })])).rejected?.[0]?.error).toBe("a chat started inside another is its host's");
  });
});
