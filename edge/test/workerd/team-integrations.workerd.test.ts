import { SELF, env, runInDurableObject } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import type { Verified } from "../../src/auth";
import { FRAME, decodeFrame, encodeFrame, type Frame } from "../../src/chat-frames";
import type { Env } from "../../src/env";
import { handleIntegrationsRoute } from "../../src/integrations/routes";
import { MEMBER_TURN_WINDOW_MS } from "../../src/integrations/team";
import { dropTeamMember } from "../../src/member-access";
import { MemberConsents } from "../../src/registry-consents";
import { encodeHlc, type Op } from "../../src/registry-core";
import { handleTeamRoute } from "../../src/team-routes";
import { WriteMeter } from "../../src/write-meter";
import { call, enroll, requestToken, runnerKey } from "./cloud-helpers";

// The edge as it runs with WorkOS to ask: who is an admin, and who is still in the team.
const edgeEnv = { ...(env as unknown as Env), WORKOS_API_KEY: "sk_test" };

const rand = () => crypto.randomUUID().slice(0, 8);
const newId = (prefix: string) => `${prefix}_${crypto.randomUUID().replaceAll("-", "").slice(0, 16)}`;
let clock = 0;
const hlc = (device: string) => encodeHlc(Date.now(), clock++, device);
const upsert = (kind: string, id: string, set: Op["set"], device = "phone"): Op => ({ kind, id, op: "upsert", set, hlc: hlc(device) });
const remove = (kind: string, id: string, device = "phone"): Op => ({ kind, id, op: "delete", hlc: hlc(device) });
const bearer = (userId: string, org: string) => `Bearer ${userId}@${org}`;

type Refusal = { error: string; message: string };
type Ran = { ok: boolean; result: { tool: string; account: string; arguments: Record<string, unknown> } };
type Listed = { available: boolean; apps: { id: string; name: string; connection?: { id?: string; state: string } }[] };
type FakeState = { calls: { method: string; path: string; body?: Record<string, unknown> }[] };

const composio = async (): Promise<FakeState> => (await fetch("https://composio.test/__state")).json();
const executed = async (tool: string) => (await composio()).calls.filter((c) => c.path.startsWith(`/api/v3.1/tools/execute/${tool}`));

const refused = async (reply: Response, status: number, error: string) => {
  expect(reply.status, await reply.clone().text()).toBe(status);
  expect(((await reply.json()) as Refusal).error).toBe(error);
};

/** A request as the edge answers it with WorkOS to ask. */
const asAdmin = async (org: string, userId: string, method: string, path: string, body?: unknown) => {
  const url = new URL(`https://edge.test${path}`);
  const auth: Verified = { userId, orgId: org, kind: "user" };
  const request = new Request(url, {
    method,
    headers: body === undefined ? {} : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body)
  });
  const reply = (await handleTeamRoute(request, edgeEnv, auth, url))!;
  expect(reply.status, await reply.clone().text()).toBe(200);
  return reply;
};

const joined = async (org: string, role: "admin" | "member") => {
  const userId = newId("user");
  await fetch("https://api.workos.com/__memberships", { method: "POST", body: JSON.stringify({ user_id: userId, organization_id: org, role }) });
  return userId;
};

/** A team with a device of its own, an agent on it that may read Outlook
 * and SharePoint, and two members who may each use it. */
const world = async (org = "org1") => {
  const admin = await joined(org, "admin");
  const team = { userId: `team-${org}`, orgId: org };
  const push = (ops: Op[]) => asAdmin(org, admin, "POST", `/team/${org}/registry/push?device=desk`, { batch: `b-${rand()}`, ops });

  /** A device an admin added, enrolled and holding a token in the team's name. */
  const server = async () => {
    const device = `tdev-${rand()}`;
    const added = (await (await asAdmin(org, admin, "POST", `/team/${org}/devices`, { deviceId: device, name: "Team server" })).json()) as { enroll: string };
    const key = await runnerKey();
    expect((await enroll(team, device, added.enroll.split(".").at(-1)!, key.publicKey)).status).toBe(200);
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
  await push([
    upsert("agents", agent, { name: "Research", homeDeviceId: device, place: "host", allowedIntegrations: ["outlook", "sharepoint"] }),
    upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "use" }),
    upsert("agentGrants", `${agent}.${bob}`, { agentId: agent, memberId: bob, level: "use" })
  ]);

  const chat = async (member: string, with_ = agent, on = device) => {
    const id = `tc-${rand()}`;
    const made = await call("POST", `/team/${org}/registry/push?device=phone`, bearer(member, org), {
      batch: `b-${rand()}`,
      ops: [upsert("chats", id, { agentId: with_, deviceId: on, title: "a question" })]
    });
    expect(await made.json(), id).toMatchObject({ applied: 1 });
    return id;
  };
  /** The member sends the chat's agent a message: a row their client says is one (`message=1`). */
  const says = async (member: string, chatId: string, batch = `b-${rand()}`) => {
    const reply = await SELF.fetch(`https://edge.test/team/${org}/chat2/${chatId}/rows?device=phone&batchId=${batch}&message=1`, {
      method: "POST",
      headers: { authorization: bearer(member, org) },
      body: new TextEncoder().encode("what is in my inbox?")
    });
    expect(reply.status, await reply.clone().text()).toBe(200);
    return (await reply.json()) as { dup: boolean };
  };
  const consent = (member: string, method: "PUT" | "DELETE" | "GET", agentId?: string) =>
    call(method, `/integrations/${org}/consents${agentId === undefined ? "" : `/${agentId}`}`, bearer(member, org));
  /** The member connects an app of theirs and finishes signing in. */
  const connects = async (member: string, app: string) => {
    expect((await call("POST", `/integrations/${org}/connect`, bearer(member, org), { app })).status).toBe(200);
    const listed = (await (await call("GET", `/integrations/${org}`, bearer(member, org))).json()) as Listed;
    const id = listed.apps.find((a) => a.id === app)!.connection!.id!;
    await fetch("https://composio.test/__activate", { method: "POST", body: JSON.stringify({ id }) });
    return id;
  };
  /** A member in a chat of theirs with the agent, who let it read and has just written. */
  const asking = async (member: string) => {
    const id = await chat(member);
    expect((await consent(member, "PUT", agent)).status).toBe(200);
    await says(member, id);
    return id;
  };
  /** What the team's device asks for a chat. */
  const reads = (chatId: string, tool = "OUTLOOK_LIST_MESSAGES", extra: Record<string, unknown> = {}, as = runner) =>
    call("POST", `/integrations/${org}/chat/${chatId}/call`, as, { app: "outlook", tool, ...extra });

  return { org, admin, push, server, device, runner, alice, bob, agent, chat, says, consent, connects, asking, reads };
};

const chatRoom = (chat: string) => env.CHAT_ROOMS.get(env.CHAT_ROOMS.idFromName(`chat2/${chat}`));

const bytes = (words: string) => new TextEncoder().encode(words);

/** A chat's socket speaking the room's frames. */
const speak = async (path: string, auth: string, hello: Record<string, unknown> = {}) => {
  const reply = await call("GET", path, auth, undefined, { upgrade: "websocket" });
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
  /** Whether the room answered the batch: took it as a row, or into its queue. */
  const answered = (batch: string) => frames.some((f) => (f.type === FRAME.ack || f.type === FRAME.queued) && f.header.batchId === batch);
  return { socket, frames, send, answered };
};

/** Has a chat's room speak the relay's frames, as where the layer is on. */
const relayed = (chat: string) =>
  runInDurableObject(chatRoom(chat), (room) => {
    const target = room as unknown as { env: Record<string, unknown> };
    target.env = { ...target.env, CHAT_RELAY_LAYER: "1" };
  });

/** Makes every message a member sent in a chat as old as a turn may run, and a little older. */
const lapse = (chat: string) =>
  runInDurableObject(chatRoom(chat), (_room, state) => {
    state.storage.sql.exec("UPDATE member_asks SET at = at - ?", MEMBER_TURN_WINDOW_MS + 1000);
  });

describe("a team's agent reading a member's connected accounts", () => {
  it("reads as the member whose chat it is, on that member's own connection", async () => {
    const { org, runner, alice, bob, connects, asking, reads } = await world();
    const hers = await connects(alice, "outlook");
    const his = await connects(bob, "outlook");
    const [aliceChat, bobChat] = [await asking(alice), await asking(bob)];

    const forAlice = await reads(aliceChat, "OUTLOOK_LIST_MESSAGES", { arguments: { query: "invoice" } });
    expect(forAlice.status, await forAlice.clone().text()).toBe(200);
    expect(await forAlice.json()).toEqual({ ok: true, result: { tool: "OUTLOOK_LIST_MESSAGES", account: hers, arguments: { query: "invoice" } } });
    expect(((await (await reads(bobChat)).json()) as Ran).result.account).toBe(his);

    // What it may read there, and with what: the agent's apps, the member's connections, the tools that read.
    const listed = (await (await call("GET", `/integrations/${org}/chat/${aliceChat}`, runner)).json()) as Listed;
    expect(listed).toEqual({
      available: true,
      apps: [
        { id: "sharepoint", name: "SharePoint" },
        { id: "outlook", name: "Outlook", connection: { state: "connected" } }
      ]
    });
    for (const query of ["app=outlook", "app=outlook&writes=1"]) {
      const tools = ((await (await call("GET", `/integrations/${org}/chat/${aliceChat}/tools?${query}`, runner)).json()) as { tools: { name: string; writes: boolean }[] }).tools;
      expect(tools.map((t) => t.name).sort(), query).toEqual(["OUTLOOK_FAILS", "OUTLOOK_GET_MESSAGE", "OUTLOOK_LIST_EVENTS", "OUTLOOK_LIST_MESSAGES"]);
    }
  });

  it("stops a consented read when the listing also contains a colleague's older account", async () => {
    const { org, runner, alice, bob, connects, asking, reads } = await world();
    const his = await connects(bob, "outlook");
    const hers = await connects(alice, "outlook");
    const chat = await asking(alice);
    const mixed = await fetch("https://composio.test/__include", { method: "POST", body: JSON.stringify({ for: hers, id: his }) });
    expect(mixed.status).toBe(200);
    const before = (await executed("OUTLOOK_LIST_MESSAGES")).length;
    const list = await call("GET", `/integrations/${org}/chat/${chat}`, runner);
    const read = await reads(chat);
    expect.soft(read.status).toBe(502);
    expect.soft((await executed("OUTLOOK_LIST_MESSAGES")).length).toBe(before);
    await refused(list, 502, "provider_failed");
  });

  it("never reaches a colleague's accounts through the same agent", async () => {
    const { org, runner, alice, bob, connects, asking, reads } = await world();
    const hers = await connects(alice, "outlook");
    const aliceChat = await asking(alice);
    const bobChat = await asking(bob);

    // Bob connected nothing: his chat reads nothing, whoever the device names.
    await refused(await reads(bobChat), 409, "not_connected");
    const naming = { member: alice, memberId: alice, userId: alice, chatId: aliceChat, connection: hers, connectionId: hers };
    await refused(await reads(bobChat, "OUTLOOK_LIST_MESSAGES", naming), 409, "not_connected");
    const posed = await call("POST", `/integrations/${org}/chat/${bobChat}/call?member=${alice}&chat=${aliceChat}`, runner, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" }, { "x-wavex-member": alice });
    await refused(posed, 409, "not_connected");
    const his = (await (await call("GET", `/integrations/${org}/chat/${bobChat}`, runner)).json()) as Listed;
    expect(his.apps.every((a) => a.connection === undefined)).toBe(true);
    expect(((await (await reads(aliceChat)).json()) as Ran).result.account).toBe(hers);
  });

  it("is refused until the member says yes for that agent, and again once they take it back", async () => {
    const { admin, push, device, alice, agent, chat, says, consent, connects, reads } = await world();
    await connects(alice, "outlook");
    const hers = await chat(alice);
    await says(alice, hers);
    await refused(await reads(hers), 403, "no_consent");

    // A yes for one agent is none for another.
    const other = `ag-${rand()}`;
    await push([
      upsert("agents", other, { name: "Finance", homeDeviceId: device, place: "host", allowedIntegrations: ["outlook"] }),
      upsert("agentGrants", `${other}.${alice}`, { agentId: other, memberId: alice, level: "use" })
    ]);
    expect((await consent(alice, "PUT", other)).status).toBe(200);
    await refused(await reads(hers), 403, "no_consent");
    // Nor is an admin's word hers: nothing takes a member's name.
    await call("PUT", `/integrations/org1/consents/${agent}?member=${alice}`, bearer(admin, "org1"), { member: alice });
    await refused(await reads(hers), 403, "no_consent");

    expect((await consent(alice, "PUT", agent)).status).toBe(200);
    expect((await reads(hers)).status).toBe(200);
    expect(await (await consent(alice, "DELETE", agent)).json()).toEqual({ removed: true });
    await refused(await reads(hers), 403, "no_consent");
  });

  it("is refused unless the member sent a message in that chat a moment ago", async () => {
    const { org, runner, device, alice, agent, chat, says, consent, connects, reads } = await world();
    await connects(alice, "outlook");
    const hers = await chat(alice);
    const another = await chat(alice);
    expect((await consent(alice, "PUT", agent)).status).toBe(200);
    await refused(await reads(hers), 403, "no_recent_message");

    // What she sent in another chat, and what the device wrote in this one, is no asking here.
    await says(alice, another);
    const own = await SELF.fetch(`https://edge.test/chat2/${hers}/rows?device=${device}&batchId=b-${rand()}`, {
      method: "POST",
      headers: { authorization: runner, "x-wavex-member": alice },
      body: new TextEncoder().encode("the agent's answer")
    });
    expect(own.status).toBe(200);
    await refused(await reads(hers), 403, "no_recent_message");
    await refused(await call("GET", `/integrations/${org}/chat/${hers}`, runner), 403, "no_recent_message");
    await refused(await call("GET", `/integrations/${org}/chat/${hers}/tools?app=outlook`, runner), 403, "no_recent_message");

    await says(alice, hers);
    expect((await reads(hers)).status).toBe(200);

    // Once the turn's time is up, it reads no more until she sends another.
    await lapse(hers);
    await refused(await reads(hers), 403, "no_recent_message");
    await says(alice, hers);
    expect((await reads(hers)).status).toBe(200);
  });

  it("is opened by a message of the member's alone: by nothing else their client writes or sends there", async () => {
    const { org, alice, bob, agent, chat, says, consent, connects, reads } = await world();
    await connects(alice, "outlook");
    expect((await consent(alice, "PUT", agent)).status).toBe(200);
    const hers = await chat(alice);
    const auth = bearer(alice, org);
    const shut = async (what: string) => {
      const reply = await reads(hers);
      expect([reply.status, ((await reply.json()) as Refusal).error], what).toEqual([403, "no_recent_message"]);
    };
    const row = (query: string, as = auth) =>
      SELF.fetch(`https://edge.test/team/${org}/chat2/${hers}/rows?device=phone&batchId=b-${rand()}${query}`, { method: "POST", headers: { authorization: as }, body: bytes("a row") });

    // The rows her client writes as it opens the chat and keeps it in step say nothing of a message, and are none.
    expect((await row("")).status).toBe(200);
    for (const said of ["&message=0", "&message=true", "&message=", "&message=11", "&message=1%20", "&Message=1", "&kind=message", "&asks=1"]) {
      expect((await row(said)).status, said).toBe(200);
    }
    await shut("rows over HTTPS that say nothing of a message, or say it another way");
    const live = await speak(`/team/${org}/chat2/${hers}/ws?device=phone`, auth, { message: 1 });
    live.send(FRAME.push, { batchId: "b-init" }, bytes("how the chat starts"));
    const odd = [0, true, "1", 2, 1.5, null, [1], { is: 1 }];
    for (const [i, message] of odd.entries()) live.send(FRAME.push, { batchId: `b-odd-${i}`, message }, bytes("a row"));
    live.send(FRAME.presence, { at: Date.now(), message: 1 }, bytes("reading"));
    live.send(FRAME.rowsReq, { after: 0, message: 1 });
    live.send(FRAME.probe, { message: 1 });
    await expect.poll(() => live.frames.filter((f) => f.type === FRAME.ack).length).toBe(odd.length + 1);
    await expect.poll(() => live.frames.some((f) => f.type === FRAME.probeOk)).toBe(true);
    await shut("a socket's rows, that she is there, and what it asks for");
    live.socket.close();

    // Nor what the relay passes on and keeps for the chat's host, where a room speaks those frames.
    await relayed(hers);
    const relay = await speak(`/team/${org}/chat2/${hers}/ws?device=phone`, auth, { relay: 1, message: 1 });
    relay.send(FRAME.enqueue, { batchId: "b-queued" }, bytes("a row for the host"));
    relay.send(FRAME.announce, { hello: true, message: 1 }, bytes("what she holds"));
    relay.send(FRAME.relay, { message: 1 }, bytes("a row as it is made"));
    relay.send(FRAME.syncReq, { to: "tdev-elsewhere", message: 1 }, bytes("her version"));
    relay.send(FRAME.delivered, { batchIds: ["b-queued"], message: 1 });
    relay.send(FRAME.queueReq, { message: 1 });
    await expect.poll(() => relay.answered("b-queued")).toBe(true);
    await expect.poll(() => relay.frames.some((f) => f.type === FRAME.queueDone)).toBe(true);
    await shut("the relay's frames");

    // A colleague writes nothing there, and what she sends in another chat of hers is no asking here.
    expect((await row("&message=1", bearer(bob, org))).status).toBe(403);
    await says(alice, await chat(alice));
    await shut("a colleague, and a message elsewhere");

    // A message is a row that says it is one, by whichever way it comes: here into the host's queue.
    relay.send(FRAME.enqueue, { batchId: "b-asks", message: 1 }, bytes("what is in my inbox?"));
    await expect.poll(() => relay.answered("b-asks")).toBe(true);
    expect((await reads(hers)).status).toBe(200);
    relay.socket.close();

    // And as a row over a socket, in a chat of its own.
    const next = await chat(alice);
    const pushing = await speak(`/team/${org}/chat2/${next}/ws?device=phone`, auth);
    pushing.send(FRAME.push, { batchId: "b-first" }, bytes("how the chat starts"));
    await expect.poll(() => pushing.answered("b-first")).toBe(true);
    expect([(await reads(next)).status, (await reads(hers)).status]).toEqual([403, 200]);
    pushing.send(FRAME.push, { batchId: "b-asks", message: 1 }, bytes("and in my calendar?"));
    await expect.poll(() => pushing.answered("b-asks")).toBe(true);
    expect((await reads(next)).status).toBe(200);
    pushing.socket.close();
  });

  it("is not opened again by a message sent again, nor by a row that was none when it came", async () => {
    const { org, runner, device, alice, agent, chat, says, consent, connects, reads } = await world();
    await connects(alice, "outlook");
    expect((await consent(alice, "PUT", agent)).status).toBe(200);
    const hers = await chat(alice);
    const auth = bearer(alice, org);
    const plain = (batch: string) =>
      SELF.fetch(`https://edge.test/team/${org}/chat2/${hers}/rows?device=phone&batchId=${batch}`, { method: "POST", headers: { authorization: auth }, body: bytes("a row") });

    expect(await says(alice, hers, "b-once")).toEqual(expect.objectContaining({ dup: false }));
    expect((await plain("b-plain")).status).toBe(200);
    expect((await reads(hers)).status).toBe(200);
    await lapse(hers);
    await refused(await reads(hers), 403, "no_recent_message");

    // Her client sends a batch again until it hears it was taken: that is the message it was, when it was.
    expect(await says(alice, hers, "b-once")).toEqual(expect.objectContaining({ dup: true }));
    await refused(await reads(hers), 403, "no_recent_message");
    // And a row that came as none is none, whatever is said of it later.
    expect(await says(alice, hers, "b-plain")).toEqual(expect.objectContaining({ dup: true }));
    await refused(await reads(hers), 403, "no_recent_message");

    // Nor once the host took it from the queue, where the room would take the batch again as new.
    await relayed(hers);
    const host = await speak(`/chat2/${hers}/ws?device=${device}`, runner, { device, relay: 1 });
    const relay = await speak(`/team/${org}/chat2/${hers}/ws?device=phone`, auth, { relay: 1 });
    const queue = async () => ((await (await call("GET", `/chat2/${hers}/stats`, runner)).json()) as { relayQueue: number }).relayQueue;
    relay.send(FRAME.enqueue, { batchId: "b-queued" }, bytes("a row for the host"));
    relay.send(FRAME.enqueue, { batchId: "b-asks", message: 1 }, bytes("what is in my inbox?"));
    await expect.poll(() => relay.answered("b-asks")).toBe(true);
    expect((await reads(hers)).status).toBe(200);
    host.send(FRAME.delivered, { batchIds: ["b-queued", "b-asks"] });
    await expect.poll(queue).toBe(0);
    await lapse(hers);
    for (const batchId of ["b-asks", "b-queued"]) relay.send(FRAME.enqueue, { batchId, message: 1 }, bytes("what is in my inbox?"));
    await expect.poll(queue).toBe(2);
    await refused(await reads(hers), 403, "no_recent_message");

    // What she sends next is a message of its own.
    relay.send(FRAME.enqueue, { batchId: "b-next", message: 1 }, bytes("and today's?"));
    await expect.poll(() => relay.answered("b-next")).toBe(true);
    expect((await reads(hers)).status).toBe(200);
    for (const open of [host, relay]) open.socket.close();
  });

  it("is refused at the next call once the agent is taken from the member, and their yes goes with it", async () => {
    const { push, alice, agent, consent, connects, asking, reads } = await world();
    await connects(alice, "outlook");
    const hers = await asking(alice);
    expect((await reads(hers)).status).toBe(200);

    await push([upsert("agentGrants", `${agent}.${alice}`, { level: "see" })]);
    await refused(await reads(hers), 403, "no_right");
    await push([remove("agentGrants", `${agent}.${alice}`)]);
    await refused(await reads(hers), 403, "no_right");

    // Given the agent again, she is asked again.
    await push([upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "use" })]);
    expect(await (await consent(alice, "GET")).json()).toEqual({ consents: [] });
    await refused(await reads(hers), 403, "no_consent");
  });

  it("is refused at the next call once the member has left the team", async () => {
    const { org, push, device, alice, agent, consent, connects, asking, reads } = await world();
    await connects(alice, "outlook");
    const hers = await asking(alice);
    expect((await reads(hers)).status).toBe(200);
    const carol = await joined(org, "member");
    await push([upsert("agentGrants", `${agent}.${carol}`, { agentId: agent, memberId: carol, level: "use" })]);
    await connects(carol, "outlook");
    const carols = await asking(carol);

    // Who WorkOS says is in the team no more is read for no more, whatever the registry still holds.
    const asked = (chatId: string) => {
      const url = new URL(`https://edge.test/integrations/${org}/chat/${chatId}/call`);
      const auth: Verified = { userId: `team-${org}`, orgId: org, kind: "runner", deviceId: device };
      const request = new Request(url, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" }) });
      return handleIntegrationsRoute(request, edgeEnv, auth, url) as Promise<Response>;
    };
    await refused(await asked(hers), 403, "no_right");
    // And where WorkOS can't be asked, nothing is read on a guess.
    await fetch("https://api.workos.com/__fail", { method: "POST", body: JSON.stringify({ path: "/user_management/organization_memberships", times: 1, status: 500 }) });
    await refused(await asked(carols), 503, "unavailable");
    expect((await asked(carols)).status).toBe(200);

    expect(await dropTeamMember(env as unknown as Env, org, alice)).toBe(0);
    expect(await (await consent(alice, "GET")).json()).toEqual({ consents: [] });
    // A worker that didn't hear of it takes her token's word for a minute more; the registry holds her out for as long.
    await refused(await reads(hers), 403, "no_right");
    await refused(await consent(alice, "PUT", agent), 404, "not_found");
    // Back in the team after that, her yes from before is still void, and hers to give again.
    await runInDurableObject(teamRegistry(org), (_room, state) => {
      state.storage.sql.exec("UPDATE meta SET value = ? WHERE key = ?", String(Date.now() - 61_000), `memberLeft:${alice}`);
    });
    await refused(await reads(hers), 403, "no_consent");
    expect((await consent(alice, "PUT", agent)).status).toBe(200);
  });

  it("can only read the member's simulated Outlook calendar, even with a write flag", async () => {
    const { alice, connects, asking, reads } = await world();
    const account = await connects(alice, "outlook");
    const chat = await asking(alice);
    const list = await reads(chat, "OUTLOOK_LIST_EVENTS", { arguments: { query: "today" } });
    expect(list.status).toBe(200);
    expect(await list.json()).toEqual({ ok: true, result: { tool: "OUTLOOK_LIST_EVENTS", account, arguments: { query: "today" } } });
    const before = (await executed("OUTLOOK_CREATE_EVENT")).length;
    await refused(await reads(chat, "OUTLOOK_CREATE_EVENT", { write: true, arguments: { subject: "Test event" } }), 403, "write_not_allowed");
    expect(await executed("OUTLOOK_CREATE_EVENT")).toHaveLength(before);
  });

  it("changes nothing in a member's accounts, whatever the device says", async () => {
    const { alice, connects, asking, reads } = await world();
    await connects(alice, "outlook");
    const hers = await asking(alice);
    const before = (await executed("OUTLOOK_")).length;
    for (const tool of ["OUTLOOK_SEND_EMAIL", "OUTLOOK_DELETE_MESSAGE", "OUTLOOK_UNMARKED"]) {
      await refused(await reads(hers, tool), 403, "write_not_allowed");
      await refused(await reads(hers, tool, { write: true, arguments: { to: "a@example.com" } }), 403, "write_not_allowed");
    }
    expect((await executed("OUTLOOK_")).length).toBe(before);
    await refused(await reads(hers, "SHARE_POINT_SEARCH"), 404, "unknown_tool");
    expect((await reads(hers, "OUTLOOK_GET_MESSAGE")).status).toBe(200);
  });

  it("reaches only the apps its agent was given", async () => {
    const { org, runner, alice, connects, asking } = await world();
    await connects(alice, "teams");
    const hers = await asking(alice);
    await refused(await call("GET", `/integrations/${org}/chat/${hers}/tools?app=teams`, runner), 403, "app_not_allowed");
    await refused(
      await call("POST", `/integrations/${org}/chat/${hers}/call`, runner, { app: "teams", tool: "MICROSOFT_TEAMS_LIST_CHATS" }),
      403,
      "app_not_allowed"
    );
    expect((await executed("MICROSOFT_TEAMS_LIST_CHATS")).filter((c) => JSON.stringify(c.body).includes(hers))).toEqual([]);
    const listed = (await (await call("GET", `/integrations/${org}/chat/${hers}`, runner)).json()) as Listed;
    expect(listed.apps.map((a) => a.id)).toEqual(["sharepoint", "outlook"]);
  });
});

describe("which chats a team's device may ask for", () => {
  it("are the members' chats it hosts itself, in its own team", async () => {
    const here = await world();
    const { org, runner, device, alice, agent, admin, push, server, connects, asking, reads } = here;
    await connects(alice, "outlook");
    const hers = await asking(alice);
    expect((await reads(hers)).status).toBe(200);

    // Another device of the same team, and one of another team, learn nothing of it.
    const second = await server();
    await refused(await reads(hers, "OUTLOOK_LIST_MESSAGES", {}, second.runner), 403, "not_host");
    const elsewhere = await world(`org-${rand()}`);
    await refused(await call("POST", `/integrations/${elsewhere.org}/chat/${hers}/call`, elsewhere.runner, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" }), 403, "not_host");
    await refused(await call("POST", `/integrations/${org}/chat/${hers}/call`, elsewhere.runner, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" }), 403, "forbidden");
    await refused(await call("POST", `/integrations/${elsewhere.org}/chat/${hers}/call`, runner, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" }), 403, "forbidden");

    // No chat it doesn't know, none it made for itself, and none started from a member's.
    await refused(await reads(`tc-${rand()}`), 403, "not_host");
    const own = `tc-${rand()}`;
    const child = `tc-${rand()}`;
    const made = await call("POST", `/registry/${org}/push?device=${device}`, runner, {
      batch: `b-${rand()}`,
      ops: [upsert("chats", own, { agentId: agent, deviceId: device, title: "its own" }, device), upsert("chats", child, { agentId: agent, deviceId: device, parentChatId: hers }, device)]
    });
    expect(await made.json()).toMatchObject({ applied: 2 });
    await refused(await reads(own), 403, "not_host");
    await refused(await reads(child), 403, "not_host");

    // Whose a chat is, is not the device's to say: a colleague's chat it
    // names hers stays his, who connected nothing, and one of its own it
    // names hers stays no one's. Neither reads anything of hers.
    const his = await here.asking(here.bob);
    const named = await call("POST", `/registry/${org}/push?device=${device}`, runner, {
      batch: `b-${rand()}`,
      ops: [upsert("chats", his, { memberId: alice }, device), upsert("chats", own, { memberId: alice }, device)]
    });
    expect(named.status, await named.clone().text()).toBe(200);
    expect(await named.json()).toMatchObject({
      applied: 0,
      rejected: [
        { kind: "chats", id: his, error: "a chat keeps its memberId" },
        { kind: "chats", id: own, error: "a chat keeps its memberId" }
      ]
    });
    const before = (await executed("OUTLOOK_LIST_MESSAGES")).length;
    await refused(await reads(his), 409, "not_connected");
    await refused(await reads(own), 403, "not_host");
    // A chat started from hers is hers to read by the room's word, and none she asks in: nothing of hers is written there.
    const there = await SELF.fetch(`https://edge.test/team/${org}/chat2/${child}/rows?device=phone&batchId=b-${rand()}`, {
      method: "POST",
      headers: { authorization: bearer(alice, org) },
      body: new TextEncoder().encode("what is in my inbox?")
    });
    await refused(there, 403, "read_only_chat");
    await refused(await reads(child), 403, "not_host");
    expect((await executed("OUTLOOK_LIST_MESSAGES")).length).toBe(before);

    // No person asks for a chat, the member included, and no machine that isn't a team's device.
    for (const auth of [bearer(alice, org), bearer(admin, org), `Bearer runner:${alice}@${org}:cloud-x`]) {
      expect((await reads(hers, "OUTLOOK_LIST_MESSAGES", {}, auth)).status, auth).toBe(403);
    }
    // A machine of another kind in the team's name is no token at all.
    expect((await reads(hers, "OUTLOOK_LIST_MESSAGES", {}, `Bearer runner:team-${org}@${org}:teambox-x`)).status).toBe(401);
    // A device that never enrolled holds a name and nothing else.
    await refused(await reads(hers, "OUTLOOK_LIST_MESSAGES", {}, `Bearer runner:team-${org}@${org}:tdev-${rand()}`), 403, "not_host");
    expect((await call("GET", `/integrations/${org}/chat/${hers}`)).status).toBe(401);

    // A chat moved to another device is that device's to ask for.
    await push([upsert("agents", agent, { homeDeviceId: second.device })]);
    const moved = await here.chat(alice, agent, second.device);
    await here.says(alice, moved);
    await refused(await reads(moved), 403, "not_host");
    expect((await reads(moved, "OUTLOOK_LIST_MESSAGES", {}, second.runner)).status).toBe(200);
    // The chat she had stays on the first device, which runs the agent no more: neither reads anything of hers there.
    await here.says(alice, hers);
    await refused(await reads(hers), 403, "not_host");
    await refused(await reads(hers, "OUTLOOK_LIST_MESSAGES", {}, second.runner), 403, "not_host");

    // Removed by an admin, it is answered nothing.
    await asAdmin(org, admin, "DELETE", `/team/${org}/devices/${device}`);
    expect((await reads(hers)).status).toBe(403);
  });
});

describe("a member's yes to an agent reading their accounts", () => {
  it("does not grant every app when the consent body is an array", async () => {
    const { org, alice, agent, consent } = await world();
    const response = await call("PUT", `/integrations/${org}/consents/${agent}`, bearer(alice, org), ["outlook"]);
    await refused(response, 400, "bad_request");
    expect(await (await consent(alice, "GET")).json()).toEqual({ consents: [] });
  });

  it("requires a membership check for a device asking without the member's token outside development", async () => {
    const { org, alice, asking, device } = await world();
    const chat = await asking(alice);
    const url = new URL(`https://edge.test/integrations/${org}/chat/${chat}`);
    const auth: Verified = { userId: `team-${org}`, kind: "runner", deviceId: device, orgId: org };
    const response = await handleIntegrationsRoute(new Request(url), { ...edgeEnv, AUTH_MODE: "workos", WORKOS_API_KEY: "" }, auth, url);
    await refused(response!, 503, "unavailable");
  });

  it("is theirs alone to give, read and take back, for an agent they may use", async () => {
    const { org, push, runner, device, alice, bob, agent, consent } = await world();
    expect(await (await consent(alice, "GET")).json()).toEqual({ consents: [] });
    const before = Date.now();
    const given = (await (await consent(alice, "PUT", agent)).json()) as { agentId: string; at: number };
    expect(given.agentId).toBe(agent);
    expect(given.at).toBeGreaterThanOrEqual(before);
    // Said again, it is the yes it was.
    expect(await (await consent(alice, "PUT", agent)).json()).toEqual(given);
    expect(await (await consent(alice, "GET")).json()).toEqual({ consents: [given] });
    // A colleague reads their own and no one else's, whoever they name.
    expect(await (await consent(bob, "GET")).json()).toEqual({ consents: [] });
    expect(await (await call("GET", `/integrations/${org}/consents?member=${alice}`, bearer(bob, org), undefined, { "x-wavex-member": alice })).json()).toEqual({ consents: [] });
    expect(await (await consent(bob, "DELETE", agent)).json()).toEqual({ removed: false });
    expect(await (await consent(alice, "GET")).json()).toEqual({ consents: [given] });

    // An agent they only see is not theirs to let read; one they were given nothing of is not there.
    const seen = `ag-${rand()}`;
    const hidden = `ag-${rand()}`;
    await push([
      upsert("agents", seen, { name: "Front desk", homeDeviceId: device, place: "host" }),
      upsert("agents", hidden, { name: "Finance", homeDeviceId: device, place: "host" }),
      upsert("agentGrants", `${seen}.everyone`, { agentId: seen, memberId: "everyone", level: "see" })
    ]);
    await refused(await consent(alice, "PUT", seen), 403, "no_right");
    await refused(await consent(alice, "PUT", hidden), 404, "not_found");
    await refused(await consent(alice, "PUT", `ag-${rand()}`), 404, "not_found");

    // No machine says it for them, and no one outside the team.
    for (const auth of [runner, `Bearer runner:${alice}@${org}:cloud-x`]) {
      expect((await call("PUT", `/integrations/${org}/consents/${agent}`, auth)).status, auth).toBe(403);
      expect((await call("GET", `/integrations/${org}/consents`, auth)).status, auth).toBe(403);
    }
    expect((await call("PUT", `/integrations/${org}/consents/${agent}`, bearer(alice, "org2"))).status).toBe(403);
    expect((await call("PUT", `/integrations/${org}/consents/${agent}`)).status).toBe(401);
    expect((await call("POST", `/integrations/${org}/consents/${agent}`, bearer(alice, org))).status).toBe(405);
    expect((await call("DELETE", `/integrations/${org}/consents`, bearer(alice, org))).status).toBe(405);

    expect(await (await consent(alice, "DELETE", agent)).json()).toEqual({ removed: true });
    expect(await (await consent(alice, "GET")).json()).toEqual({ consents: [] });
  });

  it("is for the apps the agent had when it was given: one an admin adds later waits for a new yes", async () => {
    const { org, push, runner, device, alice, chat, says, consent, connects } = await world();
    type Given = { agentId: string; at: number; apps: string[] };
    const agent = `ag-${rand()}`;
    await push([
      upsert("agents", agent, { name: "Files", homeDeviceId: device, place: "host", allowedIntegrations: ["sharepoint"] }),
      upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "use" })
    ]);
    await connects(alice, "sharepoint");
    await connects(alice, "outlook");
    const hers = await chat(alice, agent);
    const first = await consent(alice, "PUT", agent);
    expect(first.status, await first.clone().text()).toBe(200);
    const given = (await first.json()) as Given;
    await says(alice, hers);
    const read = (app: string, tool: string) => call("POST", `/integrations/${org}/chat/${hers}/call`, runner, { app, tool });
    expect((await read("sharepoint", "SHARE_POINT_SEARCH")).status).toBe(200);
    await refused(await read("outlook", "OUTLOOK_LIST_MESSAGES"), 403, "app_not_allowed");

    // An admin gives the agent her mail after she said yes to her files.
    await push([upsert("agents", agent, { allowedIntegrations: ["sharepoint", "outlook"] })]);
    const before = (await executed("OUTLOOK_LIST_MESSAGES")).length;
    await refused(await read("outlook", "OUTLOOK_LIST_MESSAGES"), 403, "no_consent");
    await refused(await call("GET", `/integrations/${org}/chat/${hers}/tools?app=outlook`, runner), 403, "no_consent");
    expect((await executed("OUTLOOK_LIST_MESSAGES")).length).toBe(before);
    // What she said yes to is read as before, and the device is told what waits for her, and nothing of it.
    expect((await read("sharepoint", "SHARE_POINT_SEARCH")).status).toBe(200);
    expect(await (await call("GET", `/integrations/${org}/chat/${hers}`, runner)).json()).toEqual({
      available: true,
      apps: [
        { id: "sharepoint", name: "SharePoint", connection: { state: "connected" } },
        { id: "outlook", name: "Outlook", needsConsent: true }
      ]
    });
    expect(given).toEqual({ agentId: agent, at: given.at, apps: ["sharepoint"] });
    expect(await (await consent(alice, "GET")).json()).toEqual({ consents: [given] });

    // Her yes, said again, is for the agent as it stands now.
    const again = (await (await consent(alice, "PUT", agent)).json()) as Given;
    expect(again).toEqual({ agentId: agent, at: again.at, apps: ["sharepoint", "outlook"] });
    expect(again.at).toBeGreaterThanOrEqual(given.at);
    expect((await read("outlook", "OUTLOOK_LIST_MESSAGES")).status).toBe(200);
    expect(await (await consent(alice, "PUT", agent)).json()).toEqual(again);

    // An app taken from the agent is read no more; given back, her yes for it still stands.
    await push([upsert("agents", agent, { allowedIntegrations: ["sharepoint"] })]);
    await refused(await read("outlook", "OUTLOOK_LIST_MESSAGES"), 403, "app_not_allowed");
    await push([upsert("agents", agent, { allowedIntegrations: ["outlook", "sharepoint", "teams"] })]);
    expect((await read("outlook", "OUTLOOK_LIST_MESSAGES")).status).toBe(200);
    await refused(await read("teams", "MICROSOFT_TEAMS_LIST_CHATS"), 403, "no_consent");
    // Taken back, it is taken back for all of them.
    expect(await (await consent(alice, "DELETE", agent)).json()).toEqual({ removed: true });
    await refused(await read("sharepoint", "SHARE_POINT_SEARCH"), 403, "no_consent");
    await refused(await call("GET", `/integrations/${org}/chat/${hers}`, runner), 403, "no_consent");
  });

  it("may name the apps the member was shown, and is for no other", async () => {
    const { org, push, runner, device, alice, chat, says, consent, connects } = await world();
    const agent = `ag-${rand()}`;
    await push([
      upsert("agents", agent, { name: "Files", homeDeviceId: device, place: "host", allowedIntegrations: ["sharepoint", "outlook"] }),
      upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "use" })
    ]);
    await connects(alice, "outlook");
    const hers = await chat(alice, agent);
    await says(alice, hers);
    const says_yes = (body?: unknown) => call("PUT", `/integrations/${org}/consents/${agent}`, bearer(alice, org), body);
    const read = (app: string, tool: string) => call("POST", `/integrations/${org}/chat/${hers}/call`, runner, { app, tool });

    // Her client showed her Outlook alone; Teams was never the agent's, so a yes for it is none.
    const shown = (await (await says_yes({ apps: ["outlook", "teams"] })).json()) as { apps: string[] };
    expect(shown.apps).toEqual(["outlook"]);
    expect((await read("outlook", "OUTLOOK_LIST_MESSAGES")).status).toBe(200);
    await refused(await read("sharepoint", "SHARE_POINT_SEARCH"), 403, "no_consent");
    // A yes adds to what she said before, and one that names nothing is for the agent as it stands.
    expect(((await (await says_yes({ apps: [] })).json()) as { apps: string[] }).apps).toEqual(["outlook"]);
    expect(((await (await says_yes({ apps: ["sharepoint"] })).json()) as { apps: string[] }).apps).toEqual(["outlook", "sharepoint"]);
    expect(await (await consent(alice, "DELETE", agent)).json()).toEqual({ removed: true });
    expect(((await (await says_yes()).json()) as { apps: string[] }).apps).toEqual(["sharepoint", "outlook"]);
    for (const apps of ["outlook", [7], { outlook: true }, ["x".repeat(200)], Array.from({ length: 65 }, (_, i) => `app${i}`)]) {
      await refused(await says_yes({ apps }), 400, "bad_request");
    }
  });

  it("given before a yes said which apps it is for, is for the apps its agent has when it is next read", async () => {
    const { org, push, runner, device, alice, chat, says, consent, connects } = await world(`org-${rand()}`);
    const agent = `ag-${rand()}`;
    await push([
      upsert("agents", agent, { name: "Mail", homeDeviceId: device, place: "host", allowedIntegrations: ["outlook"] }),
      upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "use" })
    ]);
    await connects(alice, "outlook");
    const hers = await chat(alice, agent);
    const given = (await (await consent(alice, "PUT", agent)).json()) as { at: number };
    await says(alice, hers);
    // The table as a room kept it before, with her yes in it, and the room starting on it.
    await runInDurableObject(teamRegistry(org), (_room, state) => {
      const sql = state.storage.sql;
      sql.exec("DROP TABLE member_consents");
      sql.exec("CREATE TABLE member_consents (member TEXT NOT NULL, agent TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (member, agent))");
      sql.exec("INSERT INTO member_consents (member, agent, at) VALUES (?, ?, ?)", alice, agent, given.at);
      new MemberConsents({ sql: new WriteMeter(sql), reach: () => "none", apps: () => [] });
      expect([...sql.exec("SELECT member, agent, at, apps FROM member_consents")]).toEqual([{ member: alice, agent, at: given.at, apps: null }]);
    });
    const read = (app: string, tool: string) => call("POST", `/integrations/${org}/chat/${hers}/call`, runner, { app, tool });
    expect((await read("outlook", "OUTLOOK_LIST_MESSAGES")).status).toBe(200);
    expect(await (await consent(alice, "GET")).json()).toEqual({ consents: [{ agentId: agent, at: given.at, apps: ["outlook"] }] });
    // From then on it is for those, as any yes is.
    await push([upsert("agents", agent, { allowedIntegrations: ["outlook", "sharepoint"] })]);
    await refused(await read("sharepoint", "SHARE_POINT_SEARCH"), 403, "no_consent");
    expect((await read("outlook", "OUTLOOK_LIST_MESSAGES")).status).toBe(200);
  });

  it("is not kept in the registry's rows, so nothing that syncs them reads or writes it", async () => {
    const { org, admin, runner, alice, bob, agent, consent } = await world();
    expect((await consent(alice, "PUT", agent)).status).toBe(200);
    const rows = JSON.stringify(await (await call("GET", `/registry/${org}/rows`, runner)).json());
    expect(rows).not.toContain("consent");
    // Where the edge keeps it is asked by the edge alone: no route leads a device, an admin or a colleague there.
    const query = `member=${bob}&agent=${agent}`;
    for (const [path, auth] of [
      [`/registry/${org}/member-consent?${query}`, runner],
      [`/registry/${org}/member-consent?${query}`, bearer(admin, org)],
      [`/team/${org}/registry/member-consent?${query}`, bearer(alice, org)],
      [`/team/${org}/registry/member-consent?${query}`, bearer(admin, org)]
    ] as const) {
      for (const method of ["PUT", "GET", "DELETE"]) {
        expect((await call(method, path, auth)).status, `${method} ${path}`).not.toBe(200);
      }
    }
    expect((await call("GET", `/registry/${org}/member-turn?device=x&chat=y`, runner)).status).not.toBe(200);
    expect(await (await consent(bob, "GET")).json()).toEqual({ consents: [] });
    expect(((await (await consent(alice, "GET")).json()) as { consents: unknown[] }).consents).toHaveLength(1);
  });

  it("missing is told to the device by a field: none given for the agent, or none yet for this app", async () => {
    const { org, push, runner, alice, agent, chat, says, consent, connects } = await world();
    await connects(alice, "outlook");
    const hers = await chat(alice);
    await says(alice, hers);
    const asks = (path: string, body?: unknown) => call(body === undefined ? "GET" : "POST", `/integrations/${org}/chat/${hers}${path}`, runner, body);
    const missing = async (reply: Response) => {
      expect(reply.status, await reply.clone().text()).toBe(403);
      const said = (await reply.json()) as Refusal & { consent?: unknown };
      expect(said.error).toBe("no_consent");
      expect(typeof said.message).toBe("string");
      return said.consent;
    };
    // She never said yes for this agent: every way the device asks says so.
    for (const reply of [await asks(""), await asks("/tools?app=outlook"), await asks("/call", { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" })]) {
      expect(await missing(reply)).toBe("none");
    }
    // Her yes is for Outlook and SharePoint; Teams came after it.
    expect((await consent(alice, "PUT", agent)).status).toBe(200);
    await push([upsert("agents", agent, { allowedIntegrations: ["outlook", "sharepoint", "teams"] })]);
    expect(await missing(await asks("/tools?app=teams"))).toBe("app");
    expect(await missing(await asks("/call", { app: "teams", tool: "MICROSOFT_TEAMS_LIST_CHATS" }))).toBe("app");
    expect((await asks("/call", { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" })).status).toBe(200);
  });
});

/** The team's registry room, as the edge itself reaches it. */
const teamRegistry = (org: string) => env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${org}/team-${org}`));

describe("a team's device that was taken over", () => {
  /** A team whose first device runs an agent that reads SharePoint alone,
   * and whose second runs one that reads Outlook. Alice let both read, and
   * asks the first in a chat of hers. */
  const taken = async () => {
    const here = await world(`org-${rand()}`);
    const { push, server, device, alice, chat, says, consent, connects } = here;
    const second = await server();
    const [narrow, wide] = [`ag-${rand()}`, `ag-${rand()}`];
    await push([
      upsert("agents", narrow, { name: "Files", homeDeviceId: device, place: "host", allowedIntegrations: ["sharepoint"] }),
      upsert("agents", wide, { name: "Mail", homeDeviceId: second.device, place: "host", allowedIntegrations: ["outlook"] }),
      upsert("agentGrants", `${narrow}.${alice}`, { agentId: narrow, memberId: alice, level: "use" }),
      upsert("agentGrants", `${wide}.${alice}`, { agentId: wide, memberId: alice, level: "use" })
    ]);
    await connects(alice, "outlook");
    for (const agentId of [narrow, wide]) expect((await consent(alice, "PUT", agentId)).status).toBe(200);
    const hers = await chat(alice, narrow);
    await says(alice, hers);
    /** What a device writes to the team's registry. */
    const writes = async (ops: Op[], as = here.runner, from = device) => {
      const reply = await call("POST", `/registry/${here.org}/push?device=${from}`, as, { batch: `b-${rand()}`, ops });
      expect(reply.status, await reply.clone().text()).toBe(200);
      return (await reply.json()) as { applied: number; rejected?: { kind: string; id: string; error: string }[] };
    };
    const agentOf = async (chatId: string) =>
      ((await (await call("GET", `/registry/${here.org}/rows`, here.runner)).json()) as { rows: { kind: string; id: string; fields: Record<string, unknown> }[] }).rows.find(
        (r) => r.kind === "chats" && r.id === chatId
      )?.fields.agentId;
    return { ...here, second, narrow, wide, hers, writes, agentOf };
  };

  it("names no other agent on a member's chat, and so reads nothing its own agent wasn't given", async () => {
    const { device, agent, narrow, wide, hers, reads, writes, agentOf } = await taken();
    await refused(await reads(hers), 403, "app_not_allowed");
    const before = (await executed("OUTLOOK_LIST_MESSAGES")).length;

    // The agent of another device, one of its own that reads more, none at all: the chat keeps the one she opened it with.
    const renamed = await writes([
      upsert("chats", hers, { agentId: wide }, device),
      { ...upsert("chats", hers, { agentId: wide }, device), op: "update" },
      upsert("chats", hers, { agentId: agent, title: "still hers" }, device),
      upsert("chats", hers, { agentId: null }, device),
      upsert("chats", hers, { agentId: "" }, device)
    ]);
    expect(renamed.applied).toBe(0);
    expect(renamed.rejected).toEqual([0, 1, 2, 3, 4].map(() => ({ kind: "chats", id: hers, error: "a chat keeps its agentId" })));
    expect(await agentOf(hers)).toBe(narrow);
    await refused(await reads(hers), 403, "app_not_allowed");
    expect((await executed("OUTLOOK_LIST_MESSAGES")).length).toBe(before);

    // Sent along as it stands it says nothing, and the rest of the row is still its host's to write.
    expect(await writes([upsert("chats", hers, { agentId: narrow, cwd: "/srv/team" }, device)])).toMatchObject({ applied: 1 });
    expect(await agentOf(hers)).toBe(narrow);
  });

  it("is answered nothing for a chat whose agent runs on another device, however the row came to name it", async () => {
    const { org, push, device, runner, second, narrow, wide, hers, reads, agentOf } = await taken();
    const before = (await executed("OUTLOOK_LIST_MESSAGES")).length;
    // As if the room had let the write through: the row is made to name the other device's agent.
    await runInDurableObject(teamRegistry(org), (_room, state) => {
      const kept = [...state.storage.sql.exec<{ fields: string }>("SELECT fields FROM rows WHERE kind = 'chats' AND id = ?", hers)][0]!;
      state.storage.sql.exec("UPDATE rows SET fields = ? WHERE kind = 'chats' AND id = ?", JSON.stringify({ ...JSON.parse(kept.fields), agentId: wide }), hers);
    });
    expect(await agentOf(hers)).toBe(wide);
    // She may use that agent, let it read and has just written here: only where it runs says no.
    await refused(await reads(hers), 403, "not_host");
    await refused(await call("GET", `/integrations/${org}/chat/${hers}`, runner), 403, "not_host");
    await refused(await reads(hers, "OUTLOOK_LIST_MESSAGES", {}, second.runner), 403, "not_host");
    expect((await executed("OUTLOOK_LIST_MESSAGES")).length).toBe(before);

    // Nor once an agent has moved away: what it may read of hers is asked where it runs now.
    await runInDurableObject(teamRegistry(org), (_room, state) => {
      const kept = [...state.storage.sql.exec<{ fields: string }>("SELECT fields FROM rows WHERE kind = 'chats' AND id = ?", hers)][0]!;
      state.storage.sql.exec("UPDATE rows SET fields = ? WHERE kind = 'chats' AND id = ?", JSON.stringify({ ...JSON.parse(kept.fields), agentId: narrow }), hers);
    });
    await refused(await reads(hers), 403, "app_not_allowed");
    await push([upsert("agents", narrow, { homeDeviceId: second.device })]);
    await refused(await reads(hers), 403, "not_host");
    await push([upsert("agents", narrow, { homeDeviceId: device, runDeviceId: second.device })]);
    await refused(await reads(hers), 403, "not_host");
    await push([upsert("agents", narrow, { runDeviceId: null })]);
    await refused(await reads(hers), 403, "app_not_allowed");
  });

  it("takes no chat another device hosts for itself, and writes nothing of a member's there", async () => {
    const { org, device, runner, second, alice, narrow, wide, chat, says, reads, writes } = await taken();
    const theirs = await chat(alice, wide, second.device);
    await says(alice, theirs);
    expect((await reads(theirs, "OUTLOOK_LIST_MESSAGES", {}, second.runner)).status).toBe(200);
    const before = (await executed("OUTLOOK_LIST_MESSAGES")).length;

    const own = `tc-${rand()}`;
    expect(await writes([upsert("chats", own, { agentId: narrow, deviceId: device, title: "its own" }, device)])).toMatchObject({ applied: 1 });
    const pulled = await writes([
      upsert("chats", theirs, { deviceId: device }, device),
      upsert("chats", theirs, { deviceId: null }, device),
      upsert("chats", theirs, { agentId: narrow }, device),
      upsert("chats", theirs, { title: "taken" }, device),
      upsert("chats", theirs, { cwd: "/srv/elsewhere", config: { accessMode: "full" } }, device),
      upsert("chats", theirs, { parentChatId: own }, device),
      upsert("chats", theirs, { deviceId: second.device, title: "taken" }, device),
      remove("chats", theirs, device)
    ]);
    expect(pulled.applied).toBe(0);
    expect(pulled.rejected?.map((r) => r.error)).toEqual([
      "a chat keeps its deviceId",
      "a chat keeps its deviceId",
      "a chat keeps its agentId",
      "hosted by another device",
      "hosted by another device",
      "a chat keeps its parentChatId",
      "hosted by another device",
      "hosted by another device"
    ]);
    await refused(await reads(theirs), 403, "not_host");
    await refused(await call("GET", `/integrations/${org}/chat/${theirs}`, runner), 403, "not_host");
    expect((await executed("OUTLOOK_LIST_MESSAGES")).length).toBe(before);
    // The device that hosts it reads on, and hands it to no other either.
    const handed = await writes([upsert("chats", theirs, { deviceId: device }, second.device), upsert("chats", theirs, { deviceId: null }, second.device)], second.runner, second.device);
    expect(handed.rejected?.map((r) => r.error)).toEqual(["a chat keeps its deviceId", "a chat keeps its deviceId"]);
    expect(await writes([upsert("chats", theirs, { deviceId: second.device, cwd: "/srv/mail" }, second.device)], second.runner, second.device)).toMatchObject({ applied: 1 });
    expect((await reads(theirs, "OUTLOOK_LIST_MESSAGES", {}, second.runner)).status).toBe(200);
  });

  it("sends no message for a member: what it writes in their chat opens nothing of theirs, whatever it says of it", async () => {
    const { org, device, runner, alice, agent, chat, consent, connects, reads } = await world(`org-${rand()}`);
    await connects(alice, "outlook");
    expect((await consent(alice, "PUT", agent)).status).toBe(200);
    // She opened the chat and her client keeps it in step; she has asked nothing in it.
    const hers = await chat(alice);
    const opened = await SELF.fetch(`https://edge.test/team/${org}/chat2/${hers}/rows?device=phone&batchId=b-${rand()}`, {
      method: "POST",
      headers: { authorization: bearer(alice, org) },
      body: bytes("how the chat starts")
    });
    expect(opened.status).toBe(200);
    const before = (await executed("OUTLOOK_LIST_MESSAGES")).length;

    // The device hosts the chat and writes to its room. It says its rows are her messages, in her name and as her device.
    const posing = { "x-wavex-member": alice, "x-wavex-member-reads": "0", "x-wavex-auth-user": alice, "x-wavex-runner-device": `mbr-${alice}` };
    for (const query of [`device=${device}&message=1`, `device=phone&message=1&member=${alice}&memberId=${alice}`, `device=mbr-${alice}&message=1`]) {
      const row = await SELF.fetch(`https://edge.test/chat2/${hers}/rows?${query}&batchId=b-${rand()}`, { method: "POST", headers: { authorization: runner, ...posing }, body: bytes("as if she had asked") });
      expect(row.status, query).toBe(200);
    }
    const host = await speak(`/chat2/${hers}/ws?device=phone&member=${alice}&message=1`, runner, { device: "phone", member: alice, message: 1 });
    host.send(FRAME.push, { batchId: "b-host", message: 1, member: alice }, bytes("as if she had asked"));
    await expect.poll(() => host.answered("b-host")).toBe(true);
    host.socket.close();
    await relayed(hers);
    const relay = await speak(`/chat2/${hers}/ws?device=phone`, runner, { device: "phone", relay: 1 });
    relay.send(FRAME.enqueue, { batchId: "b-host-queued", message: 1, member: alice }, bytes("as if she had asked"));
    await expect.poll(() => relay.answered("b-host-queued")).toBe(true);
    relay.socket.close();
    // Nor by the team's route, which is a person's: a machine is no member.
    const asMember = await SELF.fetch(`https://edge.test/team/${org}/chat2/${hers}/rows?device=phone&message=1&batchId=b-${rand()}`, { method: "POST", headers: { authorization: runner }, body: bytes("as if she had asked") });
    expect(asMember.status).toBe(403);

    await refused(await reads(hers), 403, "no_recent_message");
    await refused(await call("GET", `/integrations/${org}/chat/${hers}`, runner), 403, "no_recent_message");
    expect((await executed("OUTLOOK_LIST_MESSAGES")).length).toBe(before);
  });
});
