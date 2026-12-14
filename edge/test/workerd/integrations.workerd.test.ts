import { describe, expect, it } from "vitest";
import { call, newUser, userBearer, type TestUser } from "./cloud-helpers";

type App = { id: string; name: string; connection?: { id: string; state: string } };
type FakeAccount = { id: string; user_id: string; toolkit: string; status: string; callback_url?: string };
type FakeState = {
  accounts: FakeAccount[];
  authConfigs: { id: string; toolkit: string }[];
  calls: { method: string; path: string; key: string; body?: Record<string, unknown> }[];
  revoked: string[];
};
type ToolRow = { name: string; title: string; description: string; input: Record<string, unknown>; writes: boolean };

const state = async (): Promise<FakeState> => (await fetch("https://composio.test/__state")).json();
const control = (path: "__activate" | "__fail" | "__include", body: unknown) =>
  fetch(`https://composio.test/${path}`, { method: "POST", body: JSON.stringify(body) });

const apps = async (u: TestUser) => {
  const reply = await call("GET", "/integrations/org1", userBearer(u));
  expect(reply.status, await reply.clone().text()).toBe(200);
  return (await reply.json()) as { available: boolean; apps: App[] };
};
const app = async (u: TestUser, id: string) => (await apps(u)).apps.find((a) => a.id === id)!;

/** Starts connecting `id` and, unless told not to, finishes signing in. */
const connect = async (u: TestUser, id: string, finish = true) => {
  const reply = await call("POST", "/integrations/org1/connect", userBearer(u), { app: id });
  expect(reply.status, await reply.clone().text()).toBe(200);
  const started = (await reply.json()) as { url: string; expiresAt?: number };
  const connection = (await app(u, id)).connection!;
  if (finish) await control("__activate", { id: connection.id });
  return { ...started, id: connection.id };
};

const run = (u: TestUser, body: Record<string, unknown>) => call("POST", "/integrations/org1/call", userBearer(u), body);
const tools = async (u: TestUser, query: string) => {
  const reply = await call("GET", `/integrations/org1/tools?${query}`, userBearer(u));
  expect(reply.status, await reply.clone().text()).toBe(200);
  return ((await reply.json()) as { tools: ToolRow[] }).tools;
};

describe("connecting an app", () => {
  it("lists what can be connected, and nothing as connected for someone new", async () => {
    const listed = await apps(newUser("in"));
    expect(listed.available).toBe(true);
    expect(listed.apps).toEqual([
      { id: "sharepoint", name: "SharePoint" },
      { id: "onedrive", name: "OneDrive" },
      { id: "outlook", name: "Outlook" },
      { id: "teams", name: "Microsoft Teams" }
    ]);
  });

  it("hands back a page to sign in on, and reads as connected once the person has", async () => {
    const u = newUser("in");
    const started = await connect(u, "outlook", false);
    expect(started.url).toMatch(/^https:\/\/connect\.composio\.test\/link\//);
    expect(started.expiresAt).toBe(Date.parse("2030-01-01T00:00:00Z"));
    expect((await app(u, "outlook")).connection).toEqual({ id: started.id, state: "pending" });

    await control("__activate", { id: started.id });
    expect((await app(u, "outlook")).connection).toEqual({ id: started.id, state: "connected" });
    expect((await app(u, "sharepoint")).connection).toBeUndefined();

    // Signing in ends on the edge's own page.
    const account = (await state()).accounts.find((a) => a.id === started.id)!;
    expect(account.callback_url).toBe("https://edge.test/integrations/connected");
    expect(account.toolkit).toBe("outlook");
  });

  it("names the person to the backend by something that isn't their Wavex id", async () => {
    const u = newUser("in");
    const { id } = await connect(u, "sharepoint");
    const account = (await state()).accounts.find((a) => a.id === id)!;
    expect(account.user_id).toMatch(/^wx_[A-Za-z0-9_-]{43}$/);
    expect(account.user_id).not.toContain(u.userId);
    expect(account.toolkit).toBe("share_point");
  });

  it("makes an app's auth config once and signs everyone in through it", async () => {
    await connect(newUser("in"), "teams");
    await connect(newUser("in"), "teams");
    expect((await state()).authConfigs.filter((c) => c.toolkit === "microsoft_teams")).toHaveLength(1);
  });

  it("reads a connection the service no longer honours as broken, and uses a working one before it", async () => {
    const u = newUser("in");
    const old = await connect(u, "onedrive");
    await control("__activate", { id: old.id, status: "EXPIRED" });
    expect((await app(u, "onedrive")).connection).toEqual({ id: old.id, state: "broken" });
    const again = await connect(u, "onedrive");
    expect((await app(u, "onedrive")).connection).toEqual({ id: again.id, state: "connected" });
  });

  it("removes a connection and revokes what it held", async () => {
    const u = newUser("in");
    const { id } = await connect(u, "outlook");
    const gone = await call("DELETE", `/integrations/org1/connections/${id}`, userBearer(u));
    expect(gone.status, await gone.clone().text()).toBe(200);
    expect((await app(u, "outlook")).connection).toBeUndefined();
    expect((await state()).revoked).toContain(id);
    expect((await run(u, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" })).status).toBe(409);
  });

  it("refuses an app it doesn't know", async () => {
    const u = newUser("in");
    expect((await call("POST", "/integrations/org1/connect", userBearer(u), { app: "gmail" })).status).toBe(400);
    expect((await call("GET", "/integrations/org1/tools?app=gmail", userBearer(u))).status).toBe(400);
    expect((await run(u, { app: "gmail", tool: "GMAIL_SEND_EMAIL" })).status).toBe(400);
  });
});

describe("an app's tools", () => {
  it("lists only those that read, unless asked for the ones that change things too", async () => {
    const u = newUser("in");
    const reading = await tools(u, "app=outlook");
    expect(reading.map((t) => t.name).sort()).toEqual(["OUTLOOK_FAILS", "OUTLOOK_GET_MESSAGE", "OUTLOOK_LIST_EVENTS", "OUTLOOK_LIST_MESSAGES"]);
    expect(reading.every((t) => !t.writes)).toBe(true);
    expect(reading.find((t) => t.name === "OUTLOOK_LIST_MESSAGES")).toMatchObject({
      title: "List messages",
      description: "List messages in outlook.",
      input: { type: "object" }
    });

    const all = await tools(u, "app=outlook&writes=1");
    // A tool the backend marks as nothing counts as one that changes things; a retired one isn't listed.
    expect(all.filter((t) => t.writes).map((t) => t.name).sort()).toEqual([
      "OUTLOOK_CREATE_EVENT", "OUTLOOK_DELETE_MESSAGE", "OUTLOOK_SEND_EMAIL", "OUTLOOK_UNMARKED"
    ]);
    expect(all.map((t) => t.name)).not.toContain("OUTLOOK_OLD");
  });
});

describe("running a tool", () => {
  it("reads the simulated Outlook calendar and requires approval to create an event", async () => {
    const u = newUser("in");
    const { id } = await connect(u, "outlook");
    const list = await run(u, { app: "outlook", tool: "OUTLOOK_LIST_EVENTS", arguments: { query: "today" } });
    expect(list.status).toBe(200);
    expect(await list.json()).toEqual({ ok: true, result: { tool: "OUTLOOK_LIST_EVENTS", account: id, arguments: { query: "today" } } });

    const event = { app: "outlook", tool: "OUTLOOK_CREATE_EVENT", arguments: { subject: "Test event" } };
    const creates = async () => (await state()).calls.filter(
      (c) => c.path === "/api/v3.1/tools/execute/OUTLOOK_CREATE_EVENT" && c.body?.connected_account_id === id
    );
    for (const body of [event, { ...event, write: "true" }]) {
      const denied = await run(u, body);
      expect(denied.status).toBe(403);
      expect(await denied.json()).toMatchObject({ error: "write_not_allowed" });
    }
    expect(await creates()).toHaveLength(0);
    const approved = await run(u, { ...event, write: true });
    expect(approved.status).toBe(200);
    expect(await approved.json()).toEqual({ ok: true, result: { tool: event.tool, account: id, arguments: event.arguments } });
    expect(await creates()).toHaveLength(1);
  });

  it("runs on the caller's own connection", async () => {
    const u = newUser("in");
    const { id } = await connect(u, "outlook");
    const reply = await run(u, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES", arguments: { query: "invoice" } });
    expect(reply.status, await reply.clone().text()).toBe(200);
    expect(await reply.json()).toEqual({
      ok: true,
      result: { tool: "OUTLOOK_LIST_MESSAGES", account: id, arguments: { query: "invoice" } }
    });
  });

  it("says so when the app isn't connected, or not yet", async () => {
    const u = newUser("in");
    const none = await run(u, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" });
    expect(none.status).toBe(409);
    expect(((await none.json()) as { error: string }).error).toBe("not_connected");
    await connect(u, "outlook", false);
    expect((await run(u, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" })).status).toBe(409);
  });

  it("never reaches another person's connection", async () => {
    const alice = newUser("alice");
    const bob = newUser("bob");
    const hers = await connect(alice, "sharepoint");

    expect((await app(bob, "sharepoint")).connection).toBeUndefined();
    expect((await run(bob, { app: "sharepoint", tool: "SHARE_POINT_SEARCH", arguments: { query: "salaries" } })).status).toBe(409);
    // Naming hers gets him nowhere: a call takes no connection, and removing one that isn't his finds nothing.
    const named = await run(bob, { app: "sharepoint", tool: "SHARE_POINT_SEARCH", connection: hers.id, connectionId: hers.id });
    expect(named.status).toBe(409);
    expect((await call("DELETE", `/integrations/org1/connections/${hers.id}`, userBearer(bob))).status).toBe(404);
    expect((await app(alice, "sharepoint")).connection).toEqual({ id: hers.id, state: "connected" });

    // With one of his own, his calls run on his.
    const his = await connect(bob, "sharepoint");
    const reply = await run(bob, { app: "sharepoint", tool: "SHARE_POINT_SEARCH" });
    expect(((await reply.json()) as { result: { account: string } }).result.account).toBe(his.id);
  });

  it("rejects a mixed listing before showing, using or revoking any account", async () => {
    const u = newUser("in");
    const own = await connect(u, "outlook");
    const other = await connect(newUser("in"), "outlook");
    expect((await control("__include", { for: own.id, id: other.id })).status).toBe(200);
    const before = (await state()).calls.length;
    const list = await call("GET", "/integrations/org1", userBearer(u));
    const read = await run(u, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" });
    const remove = await call("DELETE", `/integrations/org1/connections/${other.id}`, userBearer(u));
    const after = await state();
    expect.soft((await list.clone().text()).includes(other.id)).toBe(false);
    expect.soft(after.calls.slice(before).filter((c) => c.method !== "GET").map((c) => c.method)).toEqual([]);
    expect.soft(after.revoked.includes(other.id)).toBe(false);
    for (const reply of [list, read, remove]) {
      expect.soft(reply.status).toBe(502);
      expect.soft(await reply.json()).toEqual({ error: "provider_failed", message: "The integrations service sent something unreadable." });
    }
  });

  it("keeps a person's connections in one organization out of another", async () => {
    const u = newUser("in");
    await connect(u, "outlook");
    const elsewhere = `Bearer ${u.userId}@org2`;
    const listed = (await (await call("GET", "/integrations/org2", elsewhere)).json()) as { apps: App[] };
    expect(listed.apps.find((a) => a.id === "outlook")!.connection).toBeUndefined();
    expect((await call("POST", "/integrations/org2/call", elsewhere, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" })).status).toBe(409);
  });

  it("runs a tool that changes something only when the caller says the person agreed", async () => {
    const u = newUser("in");
    await connect(u, "outlook");
    for (const tool of ["OUTLOOK_SEND_EMAIL", "OUTLOOK_DELETE_MESSAGE", "OUTLOOK_UNMARKED"]) {
      const plain = await run(u, { app: "outlook", tool });
      expect(plain.status, tool).toBe(403);
      expect(((await plain.json()) as { error: string }).error).toBe("write_not_allowed");
      // Only `true` is a yes.
      expect((await run(u, { app: "outlook", tool, write: "true" })).status, tool).toBe(403);
    }
    const before = (await state()).calls.filter((c) => c.path.startsWith("/api/v3.1/tools/execute/OUTLOOK_SEND_EMAIL")).length;
    expect(before).toBe(0);
    const agreed = await run(u, { app: "outlook", tool: "OUTLOOK_SEND_EMAIL", arguments: { to: "a@example.com" }, write: true });
    expect(agreed.status, await agreed.clone().text()).toBe(200);
    expect(((await agreed.json()) as { ok: boolean }).ok).toBe(true);
  });

  it("runs no tool of another app, or one that doesn't exist", async () => {
    const u = newUser("in");
    await connect(u, "outlook");
    const foreign = await run(u, { app: "outlook", tool: "SHARE_POINT_SEARCH" });
    expect(foreign.status).toBe(404);
    expect(((await foreign.json()) as { error: string }).error).toBe("unknown_tool");
    expect((await run(u, { app: "outlook", tool: "OUTLOOK_OLD" })).status).toBe(404);
    expect((await run(u, { app: "outlook", tool: "../connected_accounts" })).status).toBe(400);
    expect((await run(u, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES", arguments: ["a"] })).status).toBe(400);
  });

  it("hands a tool's own failure back as its answer", async () => {
    const u = newUser("in");
    await connect(u, "outlook");
    const reply = await run(u, { app: "outlook", tool: "OUTLOOK_FAILS" });
    expect(reply.status).toBe(200);
    expect(await reply.json()).toEqual({ ok: false, error: "The mailbox was not found.", result: {} });
  });

  it("refuses an answer too large to hand on", async () => {
    const u = newUser("in");
    await connect(u, "onedrive");
    expect((await run(u, { app: "onedrive", tool: "ONE_DRIVE_DOWNLOAD_FILE", arguments: { size: 1000 } })).status).toBe(200);
    const big = await run(u, { app: "onedrive", tool: "ONE_DRIVE_DOWNLOAD_FILE", arguments: { size: 2 * 1024 * 1024 } });
    expect(big.status).toBe(413);
    expect(((await big.json()) as { error: string }).error).toBe("too_large");
  });

  it("says the backend failed without passing on what isn't the caller's to read", async () => {
    const u = newUser("in");
    await connect(u, "teams");
    await control("__fail", { path: "/tools/execute/MICROSOFT_TEAMS_LIST_CHATS", status: 401 });
    const refused = await run(u, { app: "teams", tool: "MICROSOFT_TEAMS_LIST_CHATS" });
    expect(refused.status).toBe(502);
    const said = await refused.text();
    expect(said).not.toContain("test-composio-key");
    expect(said).not.toContain("secret-internal-detail");

    await control("__fail", { path: "/tools/execute/MICROSOFT_TEAMS_LIST_CHATS", status: 429 });
    expect((await run(u, { app: "teams", tool: "MICROSOFT_TEAMS_LIST_CHATS" })).status).toBe(429);
    expect((await run(u, { app: "teams", tool: "MICROSOFT_TEAMS_LIST_CHATS" })).status).toBe(200);
  });
});

describe("who may use integrations", () => {
  it("is the person's own devices, in their own organization", async () => {
    const u = newUser("in");
    expect((await call("GET", "/integrations/org1")).status).toBe(401);
    expect((await call("GET", "/integrations/org2", userBearer(u))).status).toBe(403);
    // A machine's token is no person's: it neither lists nor runs.
    const machine = `Bearer runner:${u.userId}@org1:cloud-x`;
    expect((await call("GET", "/integrations/org1", machine)).status).toBe(403);
    expect((await call("POST", "/integrations/org1/call", machine, { app: "outlook", tool: "OUTLOOK_LIST_MESSAGES" })).status).toBe(403);
    expect((await call("POST", "/integrations/org1/connect", machine, { app: "outlook" })).status).toBe(403);
  });

  it("shows the page signing in ends on to a browser with no login", async () => {
    const done = await call("GET", "/integrations/connected?status=success&connected_account_id=ca_1");
    expect(done.status).toBe(200);
    expect(done.headers.get("content-type")).toContain("text/html");
    expect(await done.text()).toContain("Connected");
    expect(await (await call("GET", "/integrations/connected?status=failed")).text()).toContain("Couldn't connect");
  });
});
