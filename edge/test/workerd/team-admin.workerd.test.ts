import { env } from "cloudflare:test";
import { describe, expect, it, onTestFinished } from "vitest";
import type { Verified } from "../../src/auth";
import { handleAuthRoute } from "../../src/auth-routes";
import { decodeDeviceFrame, encodeDeviceFrame, type DeviceFrameHeader } from "../../src/device-room";
import type { Env } from "../../src/env";
import { encodeHlc, type Op } from "../../src/registry-core";
import { ASKED_METHODS, ASKS_PER_MINUTE } from "../../src/team-device-ask";
import { handleTeamRoute } from "../../src/team-routes";
import { call, enroll, runnerKey } from "./cloud-helpers";

// What a team's admin, and who keeps one of its agents, needs to run the
// team from their own Wavex: whom a grant may name, a device that is gone
// once it was removed, an agent that can be brought back, and what a
// device of the team's offers.

const edgeEnv = { ...(env as unknown as Env), WORKOS_API_KEY: "sk_test" };

const rand = () => crypto.randomUUID().slice(0, 8);
const newId = (prefix: string) => `${prefix}_${crypto.randomUUID().replaceAll("-", "").slice(0, 16)}`;
let clock = 0;
const hlc = (device: string) => encodeHlc(Date.now(), clock++, device);
const upsert = (kind: string, id: string, set: Op["set"], device = "phone"): Op => ({ kind, id, op: "upsert", set, hlc: hlc(device) });
const remove = (kind: string, id: string, device = "phone"): Op => ({ kind, id, op: "delete", hlc: hlc(device) });

const ws = { upgrade: "websocket" };

type Pushed = { applied: number; rejected?: { kind: string; id: string; error: string }[] };
type WireRow = { kind: string; id: string; deleted: boolean; fields: Record<string, unknown> };
type State = { rows: WireRow[]; presence: Record<string, number> };
const find = (list: WireRow[], kind: string, id: string) => list.find((r) => r.kind === kind && r.id === id);

const joined = async (role: "admin" | "member", org: string) => {
  const userId = newId("user");
  const email = `${newId("person")}@example.net`;
  await fetch("https://api.workos.com/__users", { method: "POST", body: JSON.stringify({ id: userId, email }) });
  const made = await fetch("https://api.workos.com/__memberships", {
    method: "POST",
    body: JSON.stringify({ user_id: userId, organization_id: org, role, email })
  });
  return { userId, email, membershipId: ((await made.json()) as { id: string }).id };
};

/** One team, with what every test here does in it. */
const teamOf = (org: string) => {
  const bearer = (userId: string) => `Bearer ${userId}@${org}`;

  /** A request as the edge answers it with WorkOS to ask. */
  const asked = (userId: string, method: string, path: string, body?: unknown, raw?: string) => {
    const url = new URL(`https://edge.test${path}`);
    const auth: Verified = { userId, orgId: org, kind: "user" };
    const request = new Request(url, {
      method,
      headers: body === undefined && raw === undefined ? {} : { "content-type": "application/json" },
      body: raw ?? (body === undefined ? undefined : JSON.stringify(body))
    });
    return handleTeamRoute(request, edgeEnv, auth, url) as Promise<Response>;
  };

  /** A push as an admin sends one, where WorkOS says they are one. */
  const pushAsked = async (userId: string, ops: Op[]): Promise<Pushed> => {
    const reply = await asked(userId, "POST", `/team/${org}/registry/push?device=desk`, { batch: `b-${rand()}`, ops });
    expect(reply.status, await reply.clone().text()).toBe(200);
    return reply.json();
  };

  /** A push as a member sends one: to the team's registry, in their name. */
  const push = async (userId: string, ops: Op[]): Promise<Pushed> => {
    const reply = await call("POST", `/team/${org}/registry/push?device=phone`, bearer(userId), { batch: `b-${rand()}`, ops });
    expect(reply.status, await reply.clone().text()).toBe(200);
    return reply.json();
  };

  const state = async (userId: string): Promise<State> => {
    const reply = await call("GET", `/team/${org}/registry/rows`, bearer(userId));
    expect(reply.status).toBe(200);
    return reply.json();
  };

  /** What an admin reads of the team's registry. */
  const adminState = async (userId: string): Promise<State> => {
    const reply = await asked(userId, "GET", `/team/${org}/registry/rows`);
    expect(reply.status).toBe(200);
    return reply.json();
  };

  /** A device an admin added to the team, enrolled with a key of its own.
   * Here its token is its name. */
  const box = async (admin: string, id = `tdev-${rand()}`) => {
    const made = await asked(admin, "POST", `/team/${org}/devices`, { deviceId: id });
    expect(made.status, await made.clone().text()).toBe(200);
    const code = ((await made.json()) as { enroll: string }).enroll.split(".").at(-1)!;
    expect((await enroll({ userId: `team-${org}`, orgId: org }, id, code, (await runnerKey()).publicKey)).status).toBe(200);
    const runner = `Bearer runner:team-${org}@${org}:${id}`;
    const row = await call("POST", `/registry/${org}/push?device=${id}`, runner, {
      batch: `b-${rand()}`,
      ops: [upsert("devices", id, { name: "Team server" }, id)]
    });
    expect(row.status, await row.clone().text()).toBe(200);
    onTestFinished(async () => {
      await asked(admin, "DELETE", `/team/${org}/devices/${id}`);
    });
    return { id, runner };
  };

  /** A member's socket on the team's registry, and every frame it was sent. */
  const listen = async (userId: string) => {
    const reply = await call("GET", `/team/${org}/registry/ws?device=phone`, bearer(userId), undefined, ws);
    expect(reply.status).toBe(101);
    const socket = reply.webSocket!;
    socket.accept();
    const frames: Record<string, unknown>[] = [];
    socket.addEventListener("message", (event) => {
      frames.push(JSON.parse(event.data as string));
    });
    socket.send(JSON.stringify({ t: "hello", cursor: null, device: "phone" }));
    await expect.poll(() => frames.filter((f) => f.t === "state").length).toBe(1);
    onTestFinished(() => socket.close());
    return frames;
  };

  return { org, bearer, asked, pushAsked, push, state, adminState, box, listen };
};

describe("the people of a team, as who gives its agents out reads them", () => {
  const members = async (org: string, userId: string) => {
    const url = new URL(`https://edge.test/auth/orgs/${org}/members`);
    const reply = (await handleAuthRoute(new Request(url, { headers: { authorization: `Bearer ${userId}` } }), edgeEnv, url))!;
    expect(reply.status, await reply.clone().text()).toBe(200);
    return ((await reply.json()) as { members: Record<string, unknown>[] }).members;
  };

  it("names each by the id a grant names them by, for an admin and for who keeps an agent, and for no one else", async () => {
    const team = teamOf(newId("org"));
    const admin = await joined("admin", team.org);
    const keeper = await joined("member", team.org);
    const user = await joined("member", team.org);
    const viewer = await joined("member", team.org);
    const { id: device } = await team.box(admin.userId);
    const agent = `ag-${rand()}`;
    await team.pushAsked(admin.userId, [
      upsert("agents", agent, { name: "Research", homeDeviceId: device, place: "host" }),
      upsert("agentGrants", `${agent}.${keeper.userId}`, { agentId: agent, memberId: keeper.userId, level: "manage" }),
      upsert("agentGrants", `${agent}.${user.userId}`, { agentId: agent, memberId: user.userId, level: "use" })
    ]);
    const everyone = [admin, keeper, user, viewer];

    for (const who of [admin, keeper]) {
      const listed = await members(team.org, who.userId);
      expect(listed.map((m) => m.memberId), who === admin ? "admin" : "keeper").toEqual(everyone.map((m) => m.userId));
      expect(listed.map((m) => m.id)).toEqual(everyone.map((m) => m.membershipId));
      expect(listed.find((m) => m.you === true)?.memberId).toBe(who.userId);
    }
    // Who only uses an agent, or was given none, reads the list as before:
    // no one's account id, their own included.
    for (const who of [user, viewer]) {
      const listed = await members(team.org, who.userId);
      expect(listed.map((m) => m.id)).toEqual(everyone.map((m) => m.membershipId));
      expect(listed.every((m) => !Object.hasOwn(m, "memberId"))).toBe(true);
      for (const other of everyone) expect(JSON.stringify(listed)).not.toContain(other.userId);
    }

    // The id is the one a grant is given under: the keeper names a
    // colleague by it, and the colleague then sees the agent.
    const named = (await members(team.org, keeper.userId)).find((m) => m.id === viewer.membershipId)!.memberId as string;
    expect(find((await team.state(viewer.userId)).rows, "agents", agent)).toBeUndefined();
    expect(await team.push(keeper.userId, [upsert("agentGrants", `${agent}.${named}`, { agentId: agent, memberId: named, level: "see" })])).toMatchObject({
      applied: 1
    });
    expect(find((await team.state(viewer.userId)).rows, "agents", agent)?.fields.name).toBe("Research");

    // Keeping an agent that was put away is keeping one still.
    await team.push(keeper.userId, [upsert("agents", agent, { archived: true })]);
    expect((await members(team.org, keeper.userId)).every((m) => typeof m.memberId === "string")).toBe(true);
    // And who keeps none any more reads no ids.
    await team.pushAsked(admin.userId, [remove("agentGrants", `${agent}.${keeper.userId}`)]);
    expect((await members(team.org, keeper.userId)).every((m) => !Object.hasOwn(m, "memberId"))).toBe(true);
  });
});

describe("a team's device that an admin removed", () => {
  it("is gone from the registry for everyone who read of it, and its agents stay", async () => {
    const team = teamOf(newId("org"));
    const admin = (await joined("admin", team.org)).userId;
    const [alice, carol] = [newId("user"), newId("user")];
    const { id: device, runner } = await team.box(admin);
    const agent = `ag-${rand()}`;
    await team.pushAsked(admin, [
      upsert("agents", agent, { name: "Research", homeDeviceId: device, place: "host" }),
      upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "use" })
    ]);
    const stranger = await team.listen(carol);
    const hers = `tc-${rand()}`;
    expect(await team.push(alice, [upsert("chats", hers, { agentId: agent, deviceId: device, title: "Alice's question" })])).toMatchObject({ applied: 1 });
    // The device says it is there, and the member hears it.
    expect((await call("GET", `/registry/${team.org}/rows?beat=1`, runner)).status).toBe(200);
    const before = await team.state(alice);
    expect(find(before.rows, "devices", device)).toMatchObject({ deleted: false, fields: { name: "Team server" } });
    expect(before.presence[device]).toEqual(expect.any(Number));
    const frames = await team.listen(alice);

    const removed = await team.asked(admin, "DELETE", `/team/${team.org}/devices/${device}`);
    expect(await removed.json()).toEqual({ ok: true, pending: 0 });

    // Whoever has the registry open is told at once.
    await expect
      .poll(() => frames.flatMap((f) => (f.t === "rows" ? (f.rows as WireRow[]) : [])).find((r) => r.kind === "devices" && r.id === device))
      .toMatchObject({ deleted: true, fields: {} });
    for (const read of [await team.state(alice), await team.adminState(admin)]) {
      expect(find(read.rows, "devices", device)).toMatchObject({ deleted: true, fields: {} });
      expect(read.presence[device]).toBeUndefined();
      // Its agents are not removed with it: they name a device that is gone.
      expect(find(read.rows, "agents", agent)).toMatchObject({ deleted: false, fields: { name: "Research", homeDeviceId: device } });
    }
    // Who was given no agent on it never read of it, and is not told it went.
    expect(JSON.stringify((await team.state(carol)).rows)).not.toContain(device);
    expect(JSON.stringify(stranger)).not.toContain(device);
    // The member's chat with one stays theirs, in the registry and in its room.
    expect(find((await team.state(alice)).rows, "chats", hers)).toMatchObject({ deleted: false, fields: { deviceId: device, memberId: alice } });
    expect((await call("GET", `/team/${team.org}/chat2/${hers}/stats`, team.bearer(alice))).status).toBe(200);

    // Removing it again, or one that never was, changes nothing.
    const again = await team.asked(admin, "DELETE", `/team/${team.org}/devices/${device}`);
    expect(await again.json()).toEqual({ ok: true, pending: 0 });
    expect(find((await team.adminState(admin)).rows, "devices", device)).toMatchObject({ deleted: true });

    // Added again under the same id, it writes its row again.
    const back = await team.box(admin, device);
    expect(find((await team.adminState(admin)).rows, "devices", back.id)).toMatchObject({ deleted: false, fields: { name: "Team server" } });
  });

  it("leaves the row of a device whose clock ran ahead deleted too", async () => {
    const team = teamOf(newId("org"));
    const admin = (await joined("admin", team.org)).userId;
    const { id: device, runner } = await team.box(admin);
    const ahead = encodeHlc(Date.now() + 3 * 60_000, 0, device);
    const said = await call("POST", `/registry/${team.org}/push?device=${device}`, runner, {
      batch: `b-${rand()}`,
      ops: [{ kind: "devices", id: device, op: "upsert", set: { name: "Ahead of its time" }, hlc: ahead }]
    });
    expect(await said.json()).toMatchObject({ applied: 1 });
    expect((await team.asked(admin, "DELETE", `/team/${team.org}/devices/${device}`)).status).toBe(200);
    expect(find((await team.adminState(admin)).rows, "devices", device)).toMatchObject({ deleted: true, fields: {} });
  });
});

describe("an agent that was put away", () => {
  /** A team with one agent, an admin, and one member of each kind. */
  const world = async () => {
    const team = teamOf(newId("org"));
    const admin = (await joined("admin", team.org)).userId;
    const [keeper, alice, carol] = [newId("user"), newId("user"), newId("user")];
    const { id: device, runner } = await team.box(admin);
    const agent = `ag-${rand()}`;
    await team.pushAsked(admin, [
      upsert("agents", agent, { name: "Research", homeDeviceId: device, place: "host", instructions: "Keep to the brief.", allowedIntegrations: ["outlook"] }),
      upsert("agentGrants", `${agent}.${keeper}`, { agentId: agent, memberId: keeper, level: "manage" }),
      upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "use" }),
      upsert("agentGrants", `${agent}.${carol}`, { agentId: agent, memberId: carol, level: "see" })
    ]);
    const chat = async (member: string) => {
      const id = `tc-${rand()}`;
      expect(await team.push(member, [upsert("chats", id, { agentId: agent, deviceId: device, title: "a question" })])).toMatchObject({ applied: 1 });
      return id;
    };
    return { ...team, admin, keeper, alice, carol, device, runner, agent, chat };
  };

  it("stays with who keeps it, who brings it back, and is gone for who only saw or used it", async () => {
    const { push, pushAsked, state, adminState, listen, admin, keeper, alice, carol, agent, device } = await world();
    const frames = await listen(keeper);

    // Who keeps the agent, and is no admin, puts it away.
    expect(await push(keeper, [upsert("agents", agent, { archived: true })])).toMatchObject({ applied: 1 });

    const kept = await state(keeper);
    expect(find(kept.rows, "agents", agent)?.fields).toMatchObject({ name: "Research", archived: true, instructions: "Keep to the brief.", homeDeviceId: device });
    expect(find(kept.rows, "devices", device)).toBeDefined();
    expect(find(kept.rows, "agentGrants", `${agent}.${alice}`)).toBeDefined();
    // Their open socket is told the same.
    await expect.poll(() => frames.filter((f) => f.t === "state").length).toBe(2);
    expect(find((frames.filter((f) => f.t === "state")[1] as unknown as State).rows, "agents", agent)?.fields.archived).toBe(true);
    expect(find((await adminState(admin)).rows, "agents", agent)?.fields.archived).toBe(true);
    for (const member of [alice, carol]) {
      const read = await state(member);
      expect(find(read.rows, "agents", agent), member === alice ? "who used it" : "who saw it").toBeUndefined();
      expect(JSON.stringify(read.rows)).not.toContain("Research");
    }

    // It is still theirs to change, and to say who gets it once it is back.
    expect(await push(keeper, [upsert("agents", agent, { name: "Research, retired" })])).toMatchObject({ applied: 1 });
    expect(await push(keeper, [upsert("agentGrants", `${agent}.${carol}`, { agentId: agent, memberId: carol, level: "use" })])).toMatchObject({ applied: 1 });
    // Removing an agent stays an admin's, put away or not.
    expect((await push(keeper, [remove("agents", agent)])).rejected?.[0]?.error).toBe("only an admin adds or removes the team's agents");

    // And they bring it back: everyone reads it as they were given it.
    expect(await push(keeper, [upsert("agents", agent, { archived: false })])).toMatchObject({ applied: 1 });
    expect(find((await state(alice)).rows, "agents", agent)?.fields).toMatchObject({ name: "Research, retired", archived: false });
    expect(find((await state(alice)).rows, "agents", agent)?.fields.instructions).toBeUndefined();
    expect(find((await state(carol)).rows, "agents", agent)).toBeDefined();

    // An admin removes one that is put away.
    await push(keeper, [upsert("agents", agent, { archived: true })]);
    expect(await pushAsked(admin, [remove("agents", agent)])).toMatchObject({ applied: 1 });
    expect(find((await state(keeper)).rows, "agents", agent)).toMatchObject({ deleted: true });
  });

  it("starts no chat with anyone, and reads no member's accounts", async () => {
    const { org, bearer, push, pushAsked, admin, keeper, alice, agent, device, runner, chat } = await world();
    const hers = await chat(alice);
    const theirs = await chat(keeper);
    const turn = (id: string) => call("GET", `/integrations/${org}/chat/${id}`, runner);
    // In use, all that stands between the agent and their accounts is their own yes.
    for (const id of [hers, theirs]) expect(((await (await turn(id)).json()) as { error: string }).error).toBe("no_consent");
    for (const member of [alice, keeper]) {
      expect((await call("PUT", `/integrations/${org}/consents/${agent}`, bearer(member))).status).toBe(200);
    }

    await push(keeper, [upsert("agents", agent, { archived: true })]);

    const start = (member: string) => push(member, [upsert("chats", `tc-${rand()}`, { agentId: agent, deviceId: device, title: "one more" })]);
    for (const member of [alice, keeper]) {
      expect((await start(member)).rejected?.[0]?.error, member === alice ? "who used it" : "who keeps it").toBe("a team chat is with one of the team's agents");
    }
    expect((await pushAsked(admin, [upsert("chats", `tc-${rand()}`, { agentId: agent, deviceId: device, title: "an admin's" })])).rejected?.[0]?.error).toBe(
      "a team chat is with one of the team's agents"
    );
    for (const id of [hers, theirs]) {
      const refused = await turn(id);
      expect([refused.status, ((await refused.json()) as { error: string }).error]).toEqual([403, "no_right"]);
    }
    // No one says yes to it, and the yes they gave went with its use.
    expect((await call("PUT", `/integrations/${org}/consents/${agent}`, bearer(alice))).status).toBe(404);
    const keepers = await call("PUT", `/integrations/${org}/consents/${agent}`, bearer(keeper));
    expect([keepers.status, ((await keepers.json()) as { error: string }).error]).toEqual([403, "no_right"]);
    for (const member of [alice, keeper]) {
      expect(await (await call("GET", `/integrations/${org}/consents`, bearer(member))).json()).toEqual({ consents: [] });
    }

    // Brought back, it is used again, and asks for their yes again.
    await push(keeper, [upsert("agents", agent, { archived: false })]);
    expect(await start(alice)).toMatchObject({ applied: 1 });
    expect(((await (await turn(hers)).json()) as { error: string }).error).toBe("no_consent");
  });

  it("leaves a member's chats with it to be read, and written to by no one", async () => {
    const { org, bearer, push, state, keeper, alice, carol, agent, runner, chat } = await world();
    const hers = await chat(alice);
    const written = await call("POST", `/team/${org}/chat2/${hers}/rows?device=phone&batchId=b-${rand()}`, bearer(alice), "what is in the report?");
    expect(written.status, await written.clone().text()).toBe(200);
    expect((await call("PUT", `/blob/${hers}/p1`, runner, "tool output")).status).toBe(200);
    const opened = await call("GET", `/team/${org}/chat2/${hers}/ws?device=phone`, bearer(alice), undefined, ws);
    expect(opened.status).toBe(101);
    const closed: number[] = [];
    opened.webSocket!.addEventListener("close", (e) => {
      closed.push(e.code);
    });
    opened.webSocket!.accept();

    await push(keeper, [upsert("agents", agent, { archived: true })]);

    // What they hold open is closed, and the chat is still theirs to read.
    await expect.poll(() => closed).toEqual([4403]);
    expect(find((await state(alice)).rows, "chats", hers)).toMatchObject({ deleted: false, fields: { memberId: alice, agentId: agent } });
    for (const route of ["rows", "stats", "checkpoint", "tail", "diff"]) {
      const read = await call("GET", `/team/${org}/chat2/${hers}/${route}`, bearer(alice));
      expect([200, 404], route).toContain(read.status);
      await read.arrayBuffer();
    }
    expect((await call("GET", `/team/${org}/chat2/${hers}/rows`, bearer(alice))).status).toBe(200);
    const blob = await call("GET", `/team/${org}/blob/${hers}/p1`, bearer(alice));
    expect(blob.status).toBe(200);
    await blob.arrayBuffer();

    // Nothing is written there, by any way in.
    const archived = { error: "agent_archived", message: "This chat's agent was put away: the chat can be read, and nothing is written to it." };
    const refused: [string, Response][] = [
      ["a row", await call("POST", `/team/${org}/chat2/${hers}/rows?device=phone&batchId=b-${rand()}`, bearer(alice), "and now?")],
      ["a socket", await call("GET", `/team/${org}/chat2/${hers}/ws?device=phone`, bearer(alice), undefined, ws)],
      ["a sub-chat's socket", await call("GET", `/team/${org}/chat2/${hers}--sub--toolu_01/ws?device=phone`, bearer(alice), undefined, ws)],
      ["an attachment", await call("PUT", `/team/${org}/blob/${hers}/attachments/att-${rand()}`, bearer(alice), "a file")]
    ];
    for (const [what, reply] of refused) expect([reply.status, await reply.json()], what).toEqual([403, archived]);

    // A colleague reads nothing of it, as before; nor does who only saw the agent.
    for (const other of [keeper, carol]) {
      const reply = await call("GET", `/team/${org}/chat2/${hers}/rows`, bearer(other));
      expect([reply.status, ((await reply.json()) as { error: string }).error]).toEqual([403, "forbidden"]);
    }

    // Once the agent is taken from them, the chat is closed to them too.
    await push(keeper, [remove("agentGrants", `${agent}.${alice}`)]);
    const gone = await call("GET", `/team/${org}/chat2/${hers}/rows`, bearer(alice));
    expect([gone.status, ((await gone.json()) as { error: string }).error]).toEqual([403, "forbidden"]);

    // Given it again and the agent brought back, they write there again.
    await push(keeper, [upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "use" }), upsert("agents", agent, { archived: false })]);
    const again = await call("POST", `/team/${org}/chat2/${hers}/rows?device=phone&batchId=b-${rand()}`, bearer(alice), "and now?");
    expect(again.status, await again.clone().text()).toBe(200);
  });
});

describe("what a team's device offers, asked by who sets its agents up", () => {
  type Asked = { header: DeviceFrameHeader; text: string };

  /** The device in its own room, answering each call with what `answer` gives. */
  const host = async (device: string, runner: string, answer: (call: { id: number; method: string; params?: unknown }) => unknown[]) => {
    const reply = await call("GET", `/device/${device}/ws?role=host`, runner, undefined, ws);
    expect(reply.status).toBe(101);
    const socket = reply.webSocket!;
    socket.accept();
    socket.binaryType = "arraybuffer";
    const seen: Asked[] = [];
    socket.addEventListener("message", (event) => {
      const { header, payload } = decodeDeviceFrame(new Uint8Array(event.data as ArrayBuffer));
      const text = new TextDecoder().decode(payload);
      seen.push({ header, text });
      if (header.k !== "rpc" || header.from === undefined) return;
      for (const frame of answer(JSON.parse(text))) {
        socket.send(encodeDeviceFrame({ s: "rpc", k: "rpc", to: header.from }, new TextEncoder().encode(JSON.stringify(frame))));
      }
    });
    onTestFinished(() => socket.close());
    return { socket, seen, calls: () => seen.filter((s) => s.header.k === "rpc") };
  };

  const world = async () => {
    const team = teamOf(newId("org"));
    const admin = (await joined("admin", team.org)).userId;
    const keeper = (await joined("member", team.org)).userId;
    const user = (await joined("member", team.org)).userId;
    const { id: device, runner } = await team.box(admin);
    const agent = `ag-${rand()}`;
    await team.pushAsked(admin, [
      upsert("agents", agent, { name: "Research", homeDeviceId: device, place: "host" }),
      upsert("agentGrants", `${agent}.${keeper}`, { agentId: agent, memberId: keeper, level: "manage" }),
      upsert("agentGrants", `${agent}.${user}`, { agentId: agent, memberId: user, level: "use" })
    ]);
    const ask = (who: string, body: unknown, on = device) => team.asked(who, "POST", `/team/${team.org}/devices/${on}/rpc`, body);
    return { ...team, admin, keeper, user, device, runner, agent, ask };
  };

  const said = async (reply: Response) => [reply.status, await reply.json()] as [number, { error?: string; message?: string; result?: unknown }];

  it("is its harnesses, its models, how it is doing and which Wavex it runs, asked in the asker's own name", async () => {
    const { admin, keeper, device, runner, ask } = await world();
    const box = await host(device, runner, (call) =>
      call.method === "UpdateStatus"
        ? [{ id: call.id, item: { current: "3.0.0" } }, { id: call.id, item: { current: "3.0.1" } }]
        : call.method === "DeviceStats"
          ? [{ id: call.id, ok: null }]
          : [{ id: call.id, ok: [{ method: call.method, params: call.params ?? null }] }]
    );

    expect(await said(await ask(admin, { method: "ListHarnesses" }))).toEqual([200, { result: [{ method: "ListHarnesses", params: {} }] }]);
    expect(await said(await ask(keeper, { method: "ListModels", params: { harness: "codex" } }))).toEqual([
      200,
      { result: [{ method: "ListModels", params: { harness: "codex" } }] }
    ]);
    // A watch answers with what it says first.
    expect(await said(await ask(admin, { method: "UpdateStatus", params: {} }))).toEqual([200, { result: { current: "3.0.0" } }]);
    expect(await said(await ask(admin, { method: "DeviceStats" }))).toEqual([200, { result: null }]);

    // The device is told who asks by their login, as a person and no machine,
    // and of no device of theirs: none proved itself.
    const calls = box.calls();
    expect(calls.map((c) => JSON.parse(c.text))).toEqual([
      { id: 1, method: "ListHarnesses", params: {} },
      { id: 1, method: "ListModels", params: { harness: "codex" } },
      { id: 1, method: "UpdateStatus", params: {} },
      { id: 1, method: "DeviceStats", params: {} }
    ]);
    expect(calls.map((c) => c.header.fromUser)).toEqual([admin, keeper, admin, admin]);
    for (const { header } of calls) {
      expect(Object.keys(header).sort()).toEqual(["from", "fromUser", "k", "s"]);
      expect([header.s, header.k]).toEqual(["rpc", "rpc"]);
    }
    expect(new Set(calls.map((c) => c.header.from)).size).toBe(4);
    // Each call is its own and is closed once answered, a watch with it.
    await expect.poll(() => box.seen.filter((s) => s.header.k === " relay" && s.header.from !== undefined).map((s) => [s.header.from, s.text])).toEqual(
      calls.map((c) => [c.header.from, JSON.stringify({ error: "client_closed" })])
    );
    expect(ASKED_METHODS).toEqual(["ListHarnesses", "ListModels", "DeviceStats", "UpdateStatus"]);
  });

  it("is nothing else of the device, whatever is asked and however", async () => {
    const { org, asked, admin, device, runner, ask } = await world();
    const box = await host(device, runner, (call) => [{ id: call.id, ok: "answered" }]);
    const notAsked = {
      error: "method_not_asked",
      message: "A team's device is asked only ListHarnesses, ListModels, DeviceStats and UpdateStatus this way."
    };
    for (const method of ["RunCommand", "ReadWorkspaceFile", "WatchChats", "Mutate", "EngineInfo", "InstallHarness", "listharnesses", "ListHarnesses ", "", "__proto__", "constructor"]) {
      expect(await said(await ask(admin, { method, params: {} })), method).toEqual([403, notAsked]);
    }
    const onward = { error: "target_not_asked", message: "A call to a team's device names no device to pass it on to." };
    for (const target of [device, "tdev-other", "", null, 3]) {
      expect(await said(await ask(admin, { method: "ListHarnesses", params: { targetDeviceId: target } })), String(target)).toEqual([403, onward]);
    }
    const bad = (message: string) => ({ error: "bad_request", message });
    expect(await said(await ask(admin, ["ListHarnesses"]))).toEqual([400, bad("Body must be a JSON object.")]);
    expect(await said(await ask(admin, { params: {} }))).toEqual([400, bad("Expected {method, params}.")]);
    expect(await said(await ask(admin, { method: 3 }))).toEqual([400, bad("Expected {method, params}.")]);
    for (const params of ["codex", ["codex"], 3]) {
      expect(await said(await ask(admin, { method: "ListModels", params }))).toEqual([400, bad("params must be a JSON object.")]);
    }
    expect(await said(await asked(admin, "POST", `/team/${org}/devices/${device}/rpc`, undefined, "{not json"))).toEqual([400, bad("Body must be a JSON object.")]);
    const large = await ask(admin, { method: "ListModels", params: { harness: "x".repeat(5000) } });
    expect(await said(large)).toEqual([400, bad("Body must be a JSON object.")]);
    // Asked only by POST, and of the device's own path.
    for (const [method, path] of [
      ["GET", `/team/${org}/devices/${device}/rpc`],
      ["PUT", `/team/${org}/devices/${device}/rpc`],
      ["POST", `/team/${org}/devices/${device}/rpc/more`],
      ["POST", `/team/${org}/devices/${device}/ws`]
    ] as const) {
      expect((await asked(admin, method, path, method === "GET" ? undefined : { method: "ListHarnesses" })).status, `${method} ${path}`).toBe(404);
    }
    expect(box.seen).toEqual([]);
  });

  it("is asked by an admin of the team, and by who keeps an agent on that device, and by no one else", async () => {
    const { org, asked, pushAsked, push, admin, keeper, user, device, runner, agent, ask, box: addBox } = await world();
    const stranger = (await joined("member", org)).userId;
    const other = await addBox(admin);
    const elsewhere = `ag-${rand()}`;
    await pushAsked(admin, [
      upsert("agents", elsewhere, { name: "Finance", homeDeviceId: other.id, place: "host" }),
      upsert("agentGrants", `${elsewhere}.everyone`, { agentId: elsewhere, memberId: "everyone", level: "use" })
    ]);
    const first = await host(device, runner, (call) => [{ id: call.id, ok: "first" }]);
    const second = await host(other.id, other.runner, (call) => [{ id: call.id, ok: "second" }]);
    const harnesses = { method: "ListHarnesses" };

    expect(await said(await ask(admin, harnesses))).toEqual([200, { result: "first" }]);
    expect(await said(await ask(admin, harnesses, other.id))).toEqual([200, { result: "second" }]);
    expect(await said(await ask(keeper, harnesses))).toEqual([200, { result: "first" }]);
    const notTheirs = { error: "forbidden", message: "Only an admin, or who keeps an agent on this device, asks what it offers." };
    // Keeping an agent on one device says nothing of another.
    expect(await said(await ask(keeper, harnesses, other.id))).toEqual([403, notTheirs]);
    for (const who of [user, stranger]) {
      expect(await said(await ask(who, harnesses)), who === user ? "who uses an agent" : "who was given none").toEqual([403, notTheirs]);
      // Nor does a refusal say whether a device is there.
      expect(await said(await ask(who, harnesses, "tdev-nowhere"))).toEqual([403, notTheirs]);
    }
    // Where the agent runs counts as where it lives.
    await pushAsked(admin, [upsert("agents", agent, { runDeviceId: other.id })]);
    expect(await said(await ask(keeper, harnesses, other.id))).toEqual([200, { result: "second" }]);
    // One who keeps an agent that was put away sets it up still.
    await push(keeper, [upsert("agents", agent, { archived: true })]);
    expect(await said(await ask(keeper, harnesses))).toEqual([200, { result: "first" }]);

    // Taking the agent from them holds at the next call.
    await pushAsked(admin, [remove("agentGrants", `${agent}.${keeper}`)]);
    expect(await said(await ask(keeper, harnesses))).toEqual([403, notTheirs]);

    // No one of another team, no machine, and no one who left.
    const outside = teamOf(newId("org"));
    const theirAdmin = (await joined("admin", outside.org)).userId;
    const none = { error: "not_found", message: "No such device in this team." };
    expect(await said(await outside.asked(theirAdmin, "POST", `/team/${outside.org}/devices/${device}/rpc`, harnesses))).toEqual([404, none]);
    expect((await asked(theirAdmin, "POST", `/team/${org}/devices/${device}/rpc`, harnesses)).status).toBe(403);
    const url = new URL(`https://edge.test/team/${org}/devices/${device}/rpc`);
    const machine: Verified = { userId: `team-${org}`, orgId: org, kind: "runner", deviceId: other.id };
    const asMachine = await handleTeamRoute(new Request(url, { method: "POST", body: JSON.stringify(harnesses) }), edgeEnv, machine, url);
    expect(asMachine!.status).toBe(403);
    // Through the worker's door a person's token is no admin's without WorkOS to say so.
    expect((await call("POST", `/team/${org}/devices/${device}/rpc`, `Bearer ${stranger}@${org}`, harnesses)).status).toBe(403);
    // The room itself is closed to them all, as it was.
    for (const who of [admin, keeper]) {
      expect((await call("GET", `/device/${device}/ws?role=client&connId=c-${rand()}`, `Bearer ${who}@${org}`, undefined, ws)).status).toBe(403);
      expect((await call("POST", `/device/${device}/ask`, `Bearer ${who}@${org}`, harnesses)).status).toBe(404);
    }
    expect(first.calls().map((c) => c.header.fromUser)).toEqual([admin, keeper, keeper]);
    expect(second.calls().map((c) => c.header.fromUser)).toEqual([admin, keeper]);

    // A device of the team's that is no more is asked nothing.
    expect(await said(await ask(admin, harnesses, "tdev-nowhere"))).toEqual([404, none]);
    expect((await asked(admin, "DELETE", `/team/${org}/devices/${other.id}`)).status).toBe(200);
    expect(await said(await ask(admin, harnesses, other.id))).toEqual([404, none]);
  });

  it("says so when the device is not there, refuses, or says too much", async () => {
    const { org, asked, admin, device, runner, ask } = await world();
    const offline = { error: "device_offline", message: "This device isn't connected right now." };
    // Enrolled and never connected.
    expect(await said(await ask(admin, { method: "ListHarnesses" }))).toEqual([503, offline]);

    const closing: { socket?: WebSocket } = {};
    const box = await host(device, runner, (call) => {
      const { harness } = (call.params ?? {}) as { harness?: string };
      if (harness === "refused") return [{ id: call.id, err: "ListModels: no such harness" }];
      if (harness === "large") return [{ id: call.id, ok: "x".repeat(600 * 1024) }];
      if (harness === "empty") return [{ id: call.id, done: true }];
      if (harness === "noise") return [{ id: 7, ok: "another call's" }, "not a frame", { id: call.id, ok: "the answer" }];
      if (harness === "gone") {
        queueMicrotask(() => closing.socket?.close());
        return [];
      }
      return [{ id: call.id, ok: "fine" }];
    });
    closing.socket = box.socket;
    expect(await said(await ask(admin, { method: "ListModels", params: { harness: "refused" } }))).toEqual([
      502,
      { error: "device_refused", message: "ListModels: no such harness" }
    ]);
    expect(await said(await ask(admin, { method: "ListModels", params: { harness: "large" } }))).toEqual([
      502,
      { error: "reply_too_large", message: "The device's answer is too large to pass on." }
    ]);
    expect(await said(await ask(admin, { method: "ListModels", params: { harness: "empty" } }))).toEqual([200, { result: null }]);
    expect(await said(await ask(admin, { method: "ListModels", params: { harness: "noise" } }))).toEqual([200, { result: "the answer" }]);
    // It goes while it is asked.
    expect(await said(await ask(admin, { method: "ListModels", params: { harness: "gone" } }))).toEqual([503, offline]);
    expect(await said(await ask(admin, { method: "ListHarnesses" }))).toEqual([503, offline]);

    // Added and never enrolled: no one is there to ask.
    const waiting = `tdev-${rand()}`;
    expect((await asked(admin, "POST", `/team/${org}/devices`, { deviceId: waiting })).status).toBe(200);
    onTestFinished(async () => {
      await asked(admin, "DELETE", `/team/${org}/devices/${waiting}`);
    });
    expect(await said(await ask(admin, { method: "ListHarnesses" }, waiting))).toEqual([503, offline]);
  });

  it("gives up on a device that does not answer, and tells it so", async () => {
    const { admin, device, runner, ask } = await world();
    const box = await host(device, runner, () => []);
    const started = Date.now();
    expect(await said(await ask(admin, { method: "ListModels", params: { harness: "codex" } }))).toEqual([
      504,
      { error: "device_timeout", message: "The device didn't answer in time." }
    ]);
    expect(Date.now() - started).toBeLessThan(20_000);
    await expect.poll(() => box.seen.filter((s) => s.header.k === " relay").map((s) => s.text)).toEqual([JSON.stringify({ error: "client_closed" })]);
  });

  it("is asked only so often by one person", async () => {
    const { admin, keeper, device, runner, ask } = await world();
    const box = await host(device, runner, (call) => [{ id: call.id, ok: "fine" }]);
    for (let i = 0; i < ASKS_PER_MINUTE; i++) expect((await ask(admin, { method: "DeviceStats" })).status, `call ${i}`).toBe(200);
    expect(await said(await ask(admin, { method: "DeviceStats" }))).toEqual([
      429,
      { error: "too_many", message: "This device was asked too often. Wait a minute, then try again." }
    ]);
    // A colleague's calls are counted apart.
    expect((await ask(keeper, { method: "DeviceStats" })).status).toBe(200);
    expect(box.calls()).toHaveLength(ASKS_PER_MINUTE + 1);
  });
});
