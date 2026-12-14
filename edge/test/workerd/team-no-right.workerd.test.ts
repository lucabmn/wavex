import { SELF, env } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import type { Verified } from "../../src/auth";
import type { Env } from "../../src/env";
import { encodeHlc, type Op } from "../../src/registry-core";
import { handleTeamRoute } from "../../src/team-routes";
import { call, enroll, requestToken, runnerKey } from "./cloud-helpers";

// A member's own chat with one of the team's agents that is still there,
// once they may no longer use it: given less than that, or an admin who
// keeps every agent and was never given this one to use. The chat stays in
// their list for them to tidy away, and is closed to them otherwise.

const edgeEnv = { ...(env as unknown as Env), WORKOS_API_KEY: "sk_test" };

const rand = () => crypto.randomUUID().slice(0, 8);
const newId = (prefix: string) => `${prefix}_${crypto.randomUUID().replaceAll("-", "").slice(0, 16)}`;
let clock = 0;
const hlc = (device: string) => encodeHlc(Date.now(), clock++, device);
const upsert = (kind: string, id: string, set: Op["set"], device = "phone"): Op => ({ kind, id, op: "upsert", set, hlc: hlc(device) });
const remove = (kind: string, id: string, device = "phone"): Op => ({ kind, id, op: "delete", hlc: hlc(device) });
const bearer = (userId: string, org: string) => `Bearer ${userId}@${org}`;
const bytes = (words: string) => new TextEncoder().encode(words);
const ws = { upgrade: "websocket" };

type Pushed = { applied: number; rejected?: { kind: string; id: string; error: string }[] };
type WireRow = { kind: string; id: string; deleted: boolean; fields: Record<string, unknown> };

const NO_RIGHT = "this member may no longer use this chat's agent: the chat is theirs to put away or delete, and no more";

const refused = async (reply: Response, status: number, error: string) => {
  expect(reply.status, await reply.clone().text()).toBe(status);
  expect(((await reply.json()) as { error: string }).error).toBe(error);
};

/** A team with a device of its own, an agent on it, an admin and two
 * members who may each use that agent. */
const world = async () => {
  const org = newId("org");
  const admin = newId("user");
  await fetch("https://api.workos.com/__memberships", { method: "POST", body: JSON.stringify({ user_id: admin, organization_id: org, role: "admin" }) });
  const team = { userId: `team-${org}`, orgId: org };
  /** A request as the edge answers it with WorkOS to ask. */
  const asked = (userId: string, method: string, path: string, body?: unknown, headers: Record<string, string> = {}) => {
    const url = new URL(`https://edge.test${path}`);
    const auth: Verified = { userId, orgId: org, kind: "user" };
    const request = new Request(url, {
      method,
      headers: body === undefined ? headers : { "content-type": "application/json", ...headers },
      body: body === undefined ? undefined : typeof body === "string" ? body : JSON.stringify(body)
    });
    return handleTeamRoute(request, edgeEnv, auth, url) as Promise<Response>;
  };
  /** A push to the team's registry in someone's name, an admin's counted as one. */
  const pushAs = async (who: string, ops: Op[]): Promise<Pushed> => {
    const reply = await asked(who, "POST", `/team/${org}/registry/push?device=phone`, { batch: `b-${rand()}`, ops });
    expect(reply.status, await reply.clone().text()).toBe(200);
    return reply.json();
  };
  const keeps = (ops: Op[]) => pushAs(admin, ops);
  const rowsOf = async (who: string): Promise<WireRow[]> => {
    const reply = await asked(who, "GET", `/team/${org}/registry/rows`);
    expect(reply.status, await reply.clone().text()).toBe(200);
    return ((await reply.json()) as { rows: WireRow[] }).rows;
  };

  const device = `tdev-${rand()}`;
  const made = await asked(admin, "POST", `/team/${org}/devices`, { deviceId: device, name: "Team server" });
  expect(made.status, await made.clone().text()).toBe(200);
  const key = await runnerKey();
  expect((await enroll(team, device, ((await made.json()) as { enroll: string }).enroll.split(".").at(-1)!, key.publicKey)).status).toBe(200);
  const granted = await requestToken(team, device, key);
  expect(granted.status, await granted.clone().text()).toBe(200);
  const runner = `Bearer ${((await granted.json()) as { accessToken: string }).accessToken}`;
  const hosted = async (ops: Op[]): Promise<Pushed> => {
    const reply = await call("POST", `/registry/${org}/push?device=${device}`, runner, { batch: `b-${rand()}`, ops });
    expect(reply.status, await reply.clone().text()).toBe(200);
    return reply.json();
  };
  expect(await hosted([upsert("devices", device, { name: "Team server" }, device)])).toMatchObject({ applied: 1 });

  const alice = newId("user");
  const bob = newId("user");
  for (const member of [alice, bob]) {
    await fetch("https://api.workos.com/__memberships", { method: "POST", body: JSON.stringify({ user_id: member, organization_id: org, role: "member" }) });
  }
  const agent = `ag-${rand()}`;
  expect(
    await keeps([
      upsert("agents", agent, { name: "Research", homeDeviceId: device, place: "host" }),
      upsert("agentGrants", `${agent}.${alice}`, { agentId: agent, memberId: alice, level: "use" }),
      upsert("agentGrants", `${agent}.${bob}`, { agentId: agent, memberId: bob, level: "use" })
    ])
  ).toMatchObject({ applied: 3 });

  const chat = async (who: string) => {
    const id = `tc-${rand()}`;
    expect(await pushAs(who, [upsert("chats", id, { agentId: agent, deviceId: device, title: "a question" })]), id).toMatchObject({ applied: 1 });
    return id;
  };
  const says = async (who: string, chatId: string, words: string) => {
    const reply = await SELF.fetch(`https://edge.test/team/${org}/chat2/${chatId}/rows?device=phone&batchId=b-${rand()}`, {
      method: "POST",
      headers: { authorization: bearer(who, org) },
      body: bytes(words)
    });
    expect(reply.status, await reply.clone().text()).toBe(200);
  };
  return { org, admin, asked, pushAs, keeps, rowsOf, device, runner, hosted, alice, bob, agent, chat, says };
};

type World = Awaited<ReturnType<typeof world>>;

/** Whoever may no longer use the agent: their chat is closed to them, and
 * theirs to put away, bring back and delete, and nothing else. */
const tidiesAndNoMore = async ({ org, asked, pushAs, rowsOf }: World, who: string, chatId: string, theirs: string) => {
  // Not read, not listened to, not written to: by every way into its room.
  for (const [method, path] of [
    ["GET", `/team/${org}/chat2/${chatId}/rows`],
    ["GET", `/team/${org}/chat2/${chatId}/stats`],
    ["GET", `/team/${org}/chat2/${chatId}/checkpoint`],
    ["POST", `/team/${org}/chat2/${chatId}/rows?device=phone&batchId=b-${rand()}`]
  ] as const) {
    await refused(await asked(who, method, path, method === "POST" ? "more" : undefined), 403, "no_right");
  }
  await refused(await asked(who, "GET", `/team/${org}/chat2/${chatId}/ws?device=phone`, undefined, ws), 403, "no_right");

  // Still in their list, as before.
  expect((await rowsOf(who)).find((r) => r.kind === "chats" && r.id === chatId)?.fields).toMatchObject({ memberId: who, title: "a question" });

  // Nothing else of it is changed by them: not its name, how far they read, or when it wakes.
  const others: NonNullable<Op["set"]>[] = [{ title: "renamed" }, { lastSeenAt: Date.now() }, { sleepUntil: Date.now() + 60_000 }, { archived: true, title: "and renamed" }];
  for (const set of others) {
    expect(await pushAs(who, [upsert("chats", chatId, set)]), JSON.stringify(set)).toMatchObject({ applied: 0, rejected: [{ kind: "chats", id: chatId, error: NO_RIGHT }] });
  }
  // Nor a colleague's chat, put away or deleted.
  expect((await pushAs(who, [upsert("chats", theirs, { archived: true })])).rejected?.[0]?.error).toBe("another member's chat");
  expect((await pushAs(who, [remove("chats", theirs)])).rejected?.[0]?.error).toBe("another member's chat");

  // Put away, brought back, and put away again; sent whole, what it leaves as it was says nothing.
  for (const archived of [true, false, true]) {
    expect(await pushAs(who, [upsert("chats", chatId, { archived })]), String(archived)).toMatchObject({ applied: 1 });
  }
  const shown = (await rowsOf(who)).find((r) => r.kind === "chats" && r.id === chatId)!;
  expect(shown.fields).toMatchObject({ archived: true, title: "a question" });
  expect(await pushAs(who, [upsert("chats", chatId, { ...shown.fields, archived: false } as Op["set"])])).toMatchObject({ applied: 1 });
  // And deleted.
  expect(await pushAs(who, [remove("chats", chatId)])).toMatchObject({ applied: 1 });
  expect((await rowsOf(who)).find((r) => r.kind === "chats" && r.id === chatId)).toMatchObject({ deleted: true });
};

describe("a member's own chat with an agent they may no longer use", () => {
  it("is theirs to put away and delete once they may only see the agent, and nothing else; the colleague's chat is as it was", async () => {
    const w = await world();
    const { keeps, alice, bob, agent, chat, says, rowsOf, pushAs } = w;
    const hers = await chat(alice);
    const his = await chat(bob);
    await says(alice, hers, "what she asked before");
    expect(await keeps([upsert("agentGrants", `${agent}.${alice}`, { level: "see" })])).toMatchObject({ applied: 1 });

    // She still sees the agent, and starts no chat with it.
    expect((await rowsOf(alice)).find((r) => r.kind === "agents" && r.id === agent)).toBeDefined();
    await tidiesAndNoMore(w, alice, hers, his);

    // Bob, who uses it still, neither puts hers away nor deletes it, and writes on in his.
    const gone = `tc-${rand()}`;
    expect(await pushAs(alice, [upsert("chats", gone, { agentId: agent, deviceId: w.device, title: "again" })])).toMatchObject({
      applied: 0,
      rejected: [{ error: "this member was not given that agent to use" }]
    });
    await says(bob, his, "and his goes on");
  });

  it("is the same for an admin who keeps the agent and was never given it to use", async () => {
    const w = await world();
    const { keeps, admin, alice, agent, chat, rowsOf } = w;
    expect(await keeps([upsert("agentGrants", `${agent}.${admin}`, { agentId: agent, memberId: admin, level: "use" })])).toMatchObject({ applied: 1 });
    const theirs = await chat(admin);
    const hers = await chat(alice);
    expect(await keeps([remove("agentGrants", `${agent}.${admin}`)])).toMatchObject({ applied: 1 });

    // An admin keeps the agent and reads all of it, as before.
    expect((await rowsOf(admin)).find((r) => r.kind === "agents" && r.id === agent)).toBeDefined();
    await tidiesAndNoMore(w, admin, theirs, hers);
  });

  it("closes a chat the agent started from theirs to them as well, which stays its host's", async () => {
    const w = await world();
    const { keeps, alice, bob, agent, device, chat, hosted, pushAs, asked, org } = w;
    const hers = await chat(alice);
    const kid = `tc-${rand()}`;
    expect(await hosted([upsert("chats", kid, { agentId: agent, deviceId: device, parentChatId: hers, title: "a part of it" }, device)])).toMatchObject({ applied: 1 });
    expect(await keeps([remove("agentGrants", `${agent}.${alice}`), upsert("agentGrants", `${agent}.everyone`, { agentId: agent, memberId: "everyone", level: "see" })])).toMatchObject({ applied: 2 });

    await refused(await asked(alice, "GET", `/team/${org}/chat2/${kid}/rows`), 403, "no_right");
    await refused(await asked(alice, "GET", `/team/${org}/chat2/${kid}/ws?device=phone`, undefined, ws), 403, "no_right");
    // In her list it is what it was: hers to mark as read, and its host's otherwise.
    expect(await pushAs(alice, [upsert("chats", kid, { lastSeenAt: Date.now() })])).toMatchObject({ applied: 1 });
    expect((await pushAs(alice, [upsert("chats", kid, { title: "hers now" })])).rejected?.[0]?.error).toBe("a chat started inside another is its host's");
    expect((await pushAs(alice, [remove("chats", kid)])).rejected?.[0]?.error).toBe("a chat started inside another is its host's");
    // A colleague is told what he was told before of a chat that isn't his.
    await refused(await asked(bob, "GET", `/team/${org}/chat2/${kid}/rows`), 403, "forbidden");
    await refused(await asked(bob, "GET", `/team/${org}/chat2/${hers}/rows`), 403, "forbidden");
  });
});
