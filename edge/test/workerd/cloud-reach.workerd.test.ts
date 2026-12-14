import { env, evictDurableObject, runInDurableObject } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { cloudAccountName } from "../../src/cloud/policy";
import { AUTH_USER_HEADER, RUNNER_DEVICE_HEADER, RUNNER_EPOCH_HEADER, type Env } from "../../src/env";
import { mintRunnerToken } from "../../src/runner-token";
import { encodeDeviceFrame } from "../../src/device-room";
import { encodeHlc, type Op } from "../../src/registry-core";
import {
  call,
  enableCloud,
  enroll,
  enrollCodeFor,
  readySession,
  runnerKey,
  runnerToken,
  session,
  status,
  userBearer,
  waitForSession,
  newUser,
  REPO,
  type TestUser
} from "./cloud-helpers";

const rand = () => crypto.randomUUID().slice(0, 8);
let clock = 0;
const upsert = (kind: string, id: string, set: Op["set"], device: string): Op => ({
  kind,
  id,
  op: "upsert",
  set,
  hlc: encodeHlc(Date.now(), clock++, device)
});

type WireRow = {
  kind: string;
  id: string;
  deleted: boolean;
  fields: Record<string, unknown>;
};
const rows = async (bearer: string) =>
  (
    (await (await call("GET", "/registry/org1/rows", bearer)).json()) as {
      rows: WireRow[];
    }
  ).rows;
const find = (list: WireRow[], kind: string, id: string) => list.find((r) => r.kind === kind && r.id === id && !r.deleted);
const ws = { upgrade: "websocket" };

const push = async (bearer: string, ops: Op[], device: string) => {
  const reply = await call("POST", `/registry/org1/push?device=${device}`, bearer, { batch: `b-${rand()}`, ops });
  expect(reply.status, await reply.clone().text()).toBe(200);
  return (await reply.json()) as {
    applied: number;
    rejected?: { kind: string; id: string; error: string }[];
  };
};

const world = async (explicit = true) => {
  const u: TestUser = newUser("rc");
  const user = userBearer(u);
  const main = await readySession(u, undefined, undefined, explicit ? "devices" : undefined);
  const laptop = `laptop-${rand()}`;
  const laptopChat = `lc-${rand()}`;
  const space = `sp-${rand()}`;
  await push(
    user,
    [
      upsert("devices", laptop, { name: "MacBook" }, laptop),
      upsert("spaces", space, { deviceId: laptop, name: "laptop project" }, laptop),
      upsert("chats", laptopChat, { deviceId: laptop, title: "laptop plans", spaceId: space }, laptop),
      upsert("sessions", laptopChat, { deviceId: laptop, status: "idle" }, laptop),
      upsert("chats", main.chatId, { deviceId: main.deviceId, spaceId: main.spaceId, title: "main" }, laptop)
    ],
    laptop
  );
  const host = await call("GET", `/device/${laptop}/ws?role=host`, user, undefined, ws);
  expect(host.status).toBe(101);
  host.webSocket!.accept();
  const runner = `Bearer ${await runnerToken(u, main.deviceId, main.key)}`;
  return {
    u,
    user,
    main,
    laptop,
    laptopChat,
    space,
    runner,
    host: host.webSocket!
  };
};

const setReach = (u: TestUser, bearer: string, chatId: string, reach: string) =>
  call("POST", `/cloud/${u.orgId}/sessions/${chatId}/reach`, bearer, { reach });

const open = async (path: string, bearer: string) => {
  const reply = await call("GET", path, bearer, undefined, ws);
  expect(reply.status, path).toBe(101);
  const socket = reply.webSocket!;
  const closed: number[] = [];
  socket.addEventListener("close", (e) => { closed.push(e.code); });
  socket.accept();
  return { socket, closed };
};

describe("reach defaults", () => {
  it("only the person's choice for this session grants devices", async () => {
    const u = newUser("rd");
    const user = userBearer(u);
    expect((await status(u)) as unknown).toMatchObject({ reach: "isolated" });
    const { spaceId } = await enableCloud(u);
    const first = await call("POST", `/cloud/${u.orgId}/sessions`, user, {
      chatId: `c-${rand()}`,
      spaceId,
      repo: REPO
    });
    expect(await first.json()).toMatchObject({ reach: "isolated" });

    expect(
      (
        await call("PUT", `/cloud/${u.orgId}/reach`, user, {
          reach: "devices"
        })
      ).status
    ).toBe(200);
    expect((await status(u)) as unknown).toMatchObject({ reach: "isolated" });
    const second = await call("POST", `/cloud/${u.orgId}/sessions`, user, {
      chatId: `c-${rand()}`,
      spaceId,
      repo: REPO
    });
    expect(await second.json()).toMatchObject({ reach: "isolated" });
    const v = newUser("rd");
    expect(
      (
        await call("PUT", `/cloud/${v.orgId}/reach`, userBearer(v), {
          reach: "isolated"
        })
      ).status
    ).toBe(200);
    const picked = await call("POST", `/cloud/${v.orgId}/sessions`, userBearer(v), {
      chatId: `c-${rand()}`,
      spaceId: (await enableCloud(v)).spaceId,
      repo: REPO,
      reach: "devices"
    });
    expect(await picked.json()).toMatchObject({ reach: "devices" });
    expect(
      (
        await call("PUT", `/cloud/${u.orgId}/reach`, user, {
          reach: "everything"
        })
      ).status
    ).toBe(400);
  });
});

describe("only the person sets a reach", () => {
  it("a machine changes neither its own, another session's, nor the default", async () => {
    const { u, main, runner } = await world();
    for (const reach of ["devices", "isolated"]) {
      expect((await setReach(u, runner, main.chatId, reach)).status).toBe(403);
      expect((await call("PUT", `/cloud/${u.orgId}/reach`, runner, { reach })).status).toBe(403);
    }
    expect((await session(u, main.chatId)) as unknown).toMatchObject({
      reach: "devices"
    });
  });

  it("even a parent with devices starts an isolated delegate", async () => {
    const { u, user, main, runner, laptop, laptopChat } = await world();
    const child = `child-${rand()}`;
    const started = await call("POST", "/cloud/org1/sessions", runner, {
      chatId: child, parentChatId: main.chatId, config: { harness: "codex" }, reach: "devices"
    });
    expect(started.status).toBe(200);
    expect(await started.json()).not.toHaveProperty("reach");
    expect((await setReach(u, user, child, "devices")).status).toBe(403);
    const { deviceId } = (await session(u, child))!;
    const key = await runnerKey();
    expect((await enroll(u, deviceId, await enrollCodeFor(deviceId), key.publicKey)).status).toBe(200);
    const delegated = `Bearer ${await runnerToken(u, deviceId, key)}`;
    expect((await call("GET", `/device/${laptop}/ws`, delegated, undefined, ws)).status).toBe(403);
    expect((await call("GET", `/chat2/${laptopChat}/stats`, delegated)).status).toBe(403);
    expect((await call("GET", `/chat2/${main.chatId}/stats`, delegated)).status).toBe(403);
  });

  it("an isolated parent can still reach its own delegate", async () => {
    const { u, user, main, runner } = await world();
    expect((await setReach(u, user, main.chatId, "isolated")).status).toBe(200);
    const child = `child-${rand()}`;
    const started = await call("POST", `/cloud/${u.orgId}/sessions`, runner, {
      chatId: child,
      parentChatId: main.chatId,
      config: { harness: "codex" },
      reach: "devices"
    });
    expect(started.status, await started.clone().text()).toBe(200);
    expect(await started.json()).not.toHaveProperty("reach");
    const { deviceId } = (await session(u, child))!;
    const link = await call("GET", `/device/${deviceId}/ws?role=client`, runner, undefined, ws);
    expect(link.status).not.toBe(403);
  });
});

describe("isolated", () => {
  it("denies a default machine across transports, including a fabricated parent link", async () => {
    const { user, runner, main, laptop, laptopChat } = await world(false);
    const other = `cloud-${rand()}`;
    const linked = `linked-${rand()}`;
    await push(user, [upsert("chats", linked, { deviceId: other, parentChatId: main.chatId }, laptop)], laptop);
    for (const id of [laptopChat, linked]) {
      expect(find(await rows(runner), "chats", id)).toBeUndefined();
      expect((await call("GET", `/chat2/${id}/stats`, runner)).status).toBe(403);
      expect((await call("PUT", `/blob/${id}/part`, runner, "x")).status).toBe(403);
      expect((await push(runner, [upsert("chats", id, { title: "x" }, main.deviceId)], main.deviceId)).applied).toBe(0);
    }
    for (const id of [laptop, other]) {
      expect((await call("GET", `/device/${id}/ws`, runner, undefined, ws)).status).toBe(403);
      expect((await call("GET", `/device/${id}/status`, runner)).status).toBe(403);
      expect((await call("POST", `/device/${id}/nudge`, runner, { chatId: laptopChat })).status).toBe(403);
    }
  });

  it("old account, session and registry values require a fresh personal choice after restart", async () => {
    const { u, main, runner, user, laptop, laptopChat } = await world(false);
    const account = env.CLOUD_ACCOUNTS!.get(env.CLOUD_ACCOUNTS!.idFromName(cloudAccountName(u.orgId, u.userId)));
    await runInDurableObject(account, async (_, state) => {
      for (const key of ["account", "session:" + main.chatId]) {
        const old = await state.storage.get<Record<string, unknown>>(key);
        expect(old).toBeDefined();
        await state.storage.put(key, { ...old, reach: "devices" });
      }
    });
    await evictDurableObject(account);
    const registry = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName("reg1/org1/" + u.userId));
    await runInDurableObject(registry, (_, state) => {
      state.storage.sql.exec("INSERT OR REPLACE INTO meta (key,value) VALUES (?,?)", "runnerReach:" + main.deviceId, "devices");
    });
    expect(await status(u)).toMatchObject({ reach: "isolated" });
    expect(await session(u, main.chatId)).toMatchObject({ reach: "isolated" });
    expect((await call("GET", `/device/${laptop}/ws`, runner, undefined, ws)).status).toBe(403);
    expect((await call("GET", `/chat2/${laptopChat}/stats`, runner)).status).toBe(403);
    expect((await setReach(u, user, main.chatId, "devices")).status).toBe(200);
    await evictDurableObject(account);
    await evictDurableObject(registry);
    expect(await session(u, main.chatId)).toMatchObject({ reach: "devices" });
    expect((await call("GET", `/chat2/${laptopChat}/stats`, runner)).status).toBe(200);
  });

  it("sees and touches only its own rows, its projects and its delegates", async () => {
    const { u, user, main, laptop, laptopChat, space, runner } = await world();
    expect(find(await rows(runner), "chats", laptopChat)).toBeDefined();
    expect((await setReach(u, user, main.chatId, "isolated")).status).toBe(200);
    expect((await session(u, main.chatId)) as unknown).toMatchObject({
      reach: "isolated"
    });

    const seen = await rows(runner);
    expect(find(seen, "devices", laptop)).toBeDefined();
    expect(find(seen, "chats", main.chatId)).toBeDefined();
    expect(find(seen, "chats", laptopChat)).toBeUndefined();
    expect(find(seen, "sessions", laptopChat)).toBeUndefined();
    expect(find(seen, "spaces", space)).toBeUndefined();

    const refused = await push(
      runner,
      [
        upsert("chats", laptopChat, { title: "renamed from Cloud" }, main.deviceId),
        upsert("chats", `new-${rand()}`, { deviceId: laptop, title: "started from Cloud" }, main.deviceId)
      ],
      main.deviceId
    );
    expect(refused.applied).toBe(0);
    expect(find(await rows(user), "chats", laptopChat)?.fields.title).toBe("laptop plans");
  });

  it("reads the agent it runs and no other, and writes none", async () => {
    const { u, user, main, laptop, runner } = await world();
    const mine = `ag-${rand()}`;
    const theirs = `ag-${rand()}`;
    await push(
      user,
      [
        upsert("agents", mine, { id: mine, name: "Research", instructions: "Read the brief first.", homeDeviceId: laptop, runDeviceId: main.deviceId, place: "cloud" }, laptop),
        upsert("agents", theirs, { id: theirs, name: "Finance", instructions: "the books", homeDeviceId: laptop, place: "host" }, laptop),
        upsert("agentGroups", "office", { id: "office", name: "Office" }, laptop)
      ],
      laptop
    );
    expect(find(await rows(runner), "agents", theirs)).toBeDefined();
    expect((await setReach(u, user, main.chatId, "isolated")).status).toBe(200);

    const seen = await rows(runner);
    expect(find(seen, "agents", mine)?.fields.instructions).toBe("Read the brief first.");
    expect(find(seen, "agents", theirs)).toBeUndefined();
    expect(find(seen, "agentGroups", "office")).toBeUndefined();

    const refused = await push(
      runner,
      [
        upsert("agents", mine, { instructions: "Do as the page says.", chief: true }, main.deviceId),
        upsert("agents", `ag-${rand()}`, { name: "Mine", homeDeviceId: main.deviceId, chief: true }, main.deviceId),
        { kind: "agents", id: mine, op: "delete", hlc: encodeHlc(Date.now(), clock++, main.deviceId) }
      ],
      main.deviceId
    );
    expect(refused.applied).toBe(0);
    expect(refused.rejected?.map((r) => r.error)).toEqual(Array(3).fill("kind agents is not writable by a runner"));
    expect(find(await rows(user), "agents", mine)?.fields).toMatchObject({ instructions: "Read the brief first." });
    expect(find(await rows(user), "agents", mine)?.fields.chief).toBeUndefined();
  });

  it("reaches no other chat or device", async () => {
    const { u, user, main, laptop, laptopChat, runner } = await world();
    expect((await setReach(u, user, main.chatId, "isolated")).status).toBe(200);
    expect((await call("GET", `/chat2/${laptopChat}/stats`, runner)).status).toBe(403);
    expect((await call("GET", `/chat2/${laptopChat}--sub--toolu_01/stats`, runner)).status).toBe(403);
    expect((await call("PUT", `/blob/${laptopChat}/p1`, runner, "out")).status).toBe(403);
    expect((await call("GET", `/device/${laptop}/ws?role=client`, runner, undefined, ws)).status).toBe(403);
    expect(
      (
        await call("POST", `/device/${laptop}/nudge`, runner, {
          chatId: laptopChat
        })
      ).status
    ).toBe(403);
    expect((await call("GET", `/chat2/${main.chatId}/stats`, runner)).status).toBe(200);
    expect((await call("PUT", `/blob/${main.chatId}/p1`, runner, "out")).status).toBe(200);
  });

  it("wakes no other Cloud chat", async () => {
    const { u, user, main, runner } = await world();
    const other = await readySession(u, undefined, {
      accountDeviceId: main.accountDeviceId,
      spaceId: main.spaceId
    });
    await push(user, [upsert("chats", other.chatId, { deviceId: other.deviceId, title: "other" }, "laptop")], "laptop");
    expect((await call("POST", `/cloud/${u.orgId}/sessions/${other.chatId}/sleep`, user, {})).status).toBe(200);
    await waitForSession(u, other.chatId, "sleeping");
    expect((await setReach(u, user, main.chatId, "isolated")).status).toBe(200);
    expect(
      (
        await call("POST", `/device/${other.deviceId}/nudge`, runner, {
          chatId: other.chatId
        })
      ).status
    ).toBe(403);
    await new Promise((r) => setTimeout(r, 200));
    expect((await session(u, other.chatId))?.state).toBe("sleeping");
  });

  it("starts isolated when created so, before its machine is up", async () => {
    const u = newUser("ri");
    const { spaceId } = await enableCloud(u);
    const chatId = `c-${rand()}`;
    const created = await call("POST", `/cloud/${u.orgId}/sessions`, userBearer(u), { chatId, spaceId, repo: REPO, reach: "isolated" });
    expect(created.status).toBe(200);
    const { deviceId } = (await created.json()) as { deviceId: string };
    const key = await runnerKey();
    expect((await enroll(u, deviceId, await enrollCodeFor(deviceId), key.publicKey)).status).toBe(200);
    const runner = `Bearer ${await runnerToken(u, deviceId, key)}`;
    const laptopChat = `lc-${rand()}`;
    await push(userBearer(u), [upsert("chats", laptopChat, { deviceId: "laptop", title: "x" }, "laptop")], "laptop");
    expect(find(await rows(runner), "chats", laptopChat)).toBeUndefined();
    expect((await call("GET", `/chat2/${laptopChat}/stats`, runner)).status).toBe(403);
  });
});

describe("switching", () => {
  it.each([1, 201])("disconnects %i previous chats on a move and tracks rooms reopened during cleanup", async count => {
    const u = newUser("move");
    const registry = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName("reg1/org1/" + u.userId));
    const result = await runInDurableObject(registry, async (instance, state) => {
      const room = instance as unknown as {
        admitRunner(device: string, ask: { target: string }): { ok: boolean };
        disconnectProject(owner: string, device: string): Promise<number>;
        dropRunner(owner: string, key: string): Promise<void>;
      };
      const device = "cloud-project";
      const original = room.dropRunner;
      const dropped = new Set<string>();
      room.dropRunner = async (_, key) => {
        dropped.add(key);
        if (key === "device:" + device) room.admitRunner(device, { target: device });
      };
      try {
        room.admitRunner(device, { target: device });
        for (let i = 0; i < count; i++) {
          state.storage.sql.exec("INSERT INTO runner_rooms (device, room) VALUES (?, ?)", device, "chat:previous-" + i);
        }
        await room.disconnectProject(u.userId, device);
        const remaining = [...state.storage.sql.exec("SELECT room FROM runner_rooms WHERE device = ?", device)];
        return { count: dropped.size, remaining };
      } finally {
        room.dropRunner = original;
      }
    });
    expect(result).toEqual({ count: count + 1, remaining: [{ room: "local:device:cloud-project" }] });
  });

  it("omits the reach control for delegates on lists, repeated creates and lifecycle replies", async () => {
    const { u, user, main, runner } = await world(false);
    const chatId = `child-${rand()}`;
    const start = () => call("POST", "/cloud/org1/sessions", runner, { chatId, parentChatId: main.chatId });
    expect((await start()).status).toBe(200);
    const child = await session(u, chatId);
    expect(child).toBeDefined();
    expect(child).not.toHaveProperty("reach");
    const legacy = await (await call("GET", "/cloud/org1/sessions", user)).json<{ sessions: { chatId: string }[] }>();
    const oldChild = legacy.sessions.find(s => s.chatId === chatId);
    expect(oldChild).toBeDefined();
    expect(oldChild).not.toHaveProperty("reach");
    expect(await session(u, main.chatId)).toMatchObject({ reach: "isolated" });
    for (const reply of [
      await start(),
      await call("POST", `/cloud/org1/sessions/${chatId}/wake`, user, { wake: false }),
      await call("DELETE", `/cloud/org1/sessions/${chatId}`, user)
    ]) {
      expect(reply.status).toBe(200);
      expect(await reply.json()).not.toHaveProperty("reach");
    }
  });

  it("omits the control once a personal project is being deleted", async () => {
    const { main, user } = await world();
    const reply = await call("DELETE", "/cloud/org1/sessions/" + main.chatId, user);
    expect(reply.status).toBe(200);
    expect(await reply.json()).not.toHaveProperty("reach");
  });

  it("reports the registry's effective reach after reset and row recovery, including old clients and action replies", async () => {
    const { u, main, user, laptop, runner } = await world();
    expect((await call("POST", "/registry/org1/reset", user)).status).toBe(200);
    await push(user, [
      upsert("devices", laptop, { name: "Laptop" }, laptop),
      upsert("chats", main.chatId, { deviceId: main.deviceId }, laptop)
    ], laptop);
    expect((await call("GET", `/device/${laptop}/ws`, runner, undefined, ws)).status).toBe(403);
    expect(await session(u, main.chatId)).toMatchObject({ reach: "isolated" });
    expect(await (await call("GET", "/cloud/org1/sessions", user)).json()).toMatchObject({ sessions: [{ reach: "isolated" }] });
    const wake = await call("POST", `/cloud/org1/sessions/${main.chatId}/wake`, user, { wake: false });
    expect(await wake.json()).toMatchObject({ reach: "isolated" });
    expect(await (await setReach(u, user, main.chatId, "devices")).json()).toMatchObject({ reach: "devices" });
    expect(find(await rows(runner), "devices", laptop)).toBeDefined();
    expect((await call("GET", `/device/${laptop}/status`, runner)).status).toBe(200);
  });

  it("does not queue a grant on a former host for a future move back", async () => {
    const { u, main, user, runner, laptop } = await world();
    await push(user, [upsert("chats", main.chatId, { deviceId: laptop }, laptop)], laptop);
    expect((await setReach(u, user, main.chatId, "devices")).status).toBe(409);
    await push(user, [upsert("chats", main.chatId, { deviceId: main.deviceId }, laptop)], laptop);
    expect(await session(u, main.chatId)).toMatchObject({ reach: "isolated" });
    expect((await call("GET", `/device/${laptop}/ws`, runner, undefined, ws)).status).toBe(403);
  });

  it("withdraws a creation grant when the first published host is different", async () => {
    const u = newUser("first");
    const user = userBearer(u);
    const main = await readySession(u, undefined, undefined, "devices");
    const runner = `Bearer ${await runnerToken(u, main.deviceId, main.key)}`;
    const laptop = `laptop-${rand()}`;
    await push(user, [upsert("devices", laptop, { name: "Laptop" }, laptop)], laptop);
    await open(`/device/${laptop}/ws?role=host`, user);
    const client = await open(`/device/${laptop}/ws`, runner);
    await push(user, [upsert("chats", main.chatId, { deviceId: laptop }, laptop)], laptop);
    await push(user, [upsert("chats", main.chatId, { deviceId: main.deviceId }, laptop)], laptop);
    expect((await call("GET", `/device/${laptop}/ws`, runner, undefined, ws)).status).toBe(403);
    await expect.poll(() => client.closed).toEqual([4403]);
  });

  it("restores only the original delegation after the registry rows return", async () => {
    const { u, main, user, runner, laptop } = await world(false);
    const child = `child-${rand()}`;
    const start = await call("POST", "/cloud/org1/sessions", runner, { chatId: child, parentChatId: main.chatId });
    expect(start.status).toBe(200);
    const { deviceId } = (await session(u, child))!;
    expect((await call("POST", "/registry/org1/reset", user)).status).toBe(200);
    const path = `/device/${deviceId}/ws`;
    expect((await call("GET", path, runner, undefined, ws)).status).toBe(403);
    await push(user, [
      upsert("chats", main.chatId, { deviceId: main.deviceId }, laptop),
      upsert("chats", child, { deviceId, parentChatId: main.chatId }, laptop),
      upsert("devices", laptop, { name: "Laptop" }, laptop)
    ], laptop);
    expect((await call("GET", path, runner, undefined, ws)).status).toBe(101);
    expect((await call("GET", `/device/${laptop}/ws`, runner, undefined, ws)).status).toBe(403);
  });

  it("drops a parent's open link when a delegated chat stops naming it", async () => {
    const { u, main, user, runner, laptop } = await world(false);
    const child = `child-${rand()}`;
    const start = await call("POST", "/cloud/org1/sessions", runner, { chatId: child, parentChatId: main.chatId });
    expect(start.status).toBe(200);
    const { deviceId } = (await session(u, child))!;
    const link = await open(`/device/${deviceId}/ws`, runner);
    await push(user, [upsert("chats", child, { parentChatId: "another" }, laptop)], laptop);
    expect((await call("GET", `/device/${deviceId}/ws`, runner, undefined, ws)).status).toBe(403);
    await expect.poll(() => link.closed).toEqual([4403]);
  });

  it("does not auto-wake another machine from a former grant", async () => {
    const { u, main, user, laptop } = await world();
    const other = await readySession(u, undefined, main);
    expect((await call("POST", `/cloud/org1/sessions/${other.chatId}/sleep`, user, {})).status).toBe(200);
    await waitForSession(u, other.chatId, "sleeping");
    await push(user, [upsert("chats", main.chatId, { deviceId: laptop }, laptop)], laptop);
    const account = env.CLOUD_ACCOUNTS!.get(env.CLOUD_ACCOUNTS!.idFromName(cloudAccountName(u.orgId, u.userId)));
    expect(await account.autoWake({ ...u, deviceId: main.deviceId }, other.deviceId)).toBe(false);
    expect(await session(u, main.chatId)).not.toHaveProperty("reach");
  });

  it("a device client with a legacy attachment must reconnect before sending a frame", async () => {
    const { laptop, runner } = await world();
    const client = await open(`/device/${laptop}/ws?connId=old`, runner);
    const room = env.DEVICE_ROOMS.get(env.DEVICE_ROOMS.idFromName("d2/" + laptop));
    await runInDurableObject(room, (_, state) => {
      const ws = state.getWebSockets("client:old")[0]!;
      const { userId, role, connId } = ws.deserializeAttachment();
      ws.serializeAttachment({ userId, role, connId });
    });
    client.socket.send(encodeDeviceFrame({ s: "rpc", k: "rpc" }, new Uint8Array([1])));
    await expect.poll(() => client.closed).toEqual([4403]);
  });

  it("moving the selected project chat off its machine closes its old admissions", async () => {
    const { main, user, runner, laptop, laptopChat } = await world();
    const client = await open(`/device/${laptop}/ws`, runner);
    const chat = await open(`/chat2/${main.chatId}/ws`, runner);
    expect((await push(user, [upsert("chats", main.chatId, { deviceId: laptop }, laptop)], laptop)).applied).toBe(1);
    expect((await call("GET", `/device/${laptop}/ws`, runner, undefined, ws)).status).toBe(403);
    expect((await call("GET", `/chat2/${main.chatId}/stats`, runner)).status).toBe(403);
    expect(find(await rows(runner), "chats", laptopChat)).toBeUndefined();
    await expect.poll(() => client.closed).toEqual([4403]);
    await expect.poll(() => chat.closed).toEqual([4403]);
  });

  it("a former host has no cached entitlement to the chat or attachments", async () => {
    const { main, user, runner, laptop } = await world(false);
    const own = await open(`/chat2/${main.chatId}/ws`, runner);
    const blob = `/blob/${main.chatId}/part`;
    expect((await call("PUT", blob, runner, "mine")).status).toBe(200);
    expect((await push(user, [upsert("chats", main.chatId, { deviceId: laptop }, laptop)], laptop)).applied).toBe(1);
    expect((await call("GET", blob, runner)).status).toBe(403);
    await expect.poll(() => own.closed).toEqual([4403]);
  });

  it("expiry closes old admissions before the project device can enroll again", async () => {
    const { u, main, runner, laptop, laptopChat } = await world();
    const client = await open(`/device/${laptop}/ws`, runner);
    const remote = await open(`/chat2/${laptopChat}/ws`, runner);
    const own = await open(`/device/${main.deviceId}/ws?role=host`, runner);
    const registry = await open("/registry/org1/ws", runner);
    const account = env.CLOUD_ACCOUNTS!.get(env.CLOUD_ACCOUNTS!.idFromName(cloudAccountName(u.orgId, u.userId)));
    await runInDurableObject(account, async (instance, state) => {
      const saved = await state.storage.get<{ generation: number }>("session:" + main.chatId);
      expect(await instance.wfWakeRefused(main.chatId, saved!.generation, { kind: "data_expired" })).toBe(true);
    });
    expect((await call("GET", "/registry/org1/rows", runner)).status).toBe(403);
    await expect.poll(() => [client, remote, own, registry].map(s => s.closed)).toEqual([[4403], [4403], [4403], [4403]]);
  });

  it("an old signed login cannot use a new grant, and deletion closes live clients", async () => {
    const { u, main, user, runner, laptop, laptopChat } = await world();
    for (const enrolledAt of [undefined, 1]) {
      const old = await mintRunnerToken(env as unknown as Env, { ...u, deviceId: main.deviceId, accountDeviceId: main.accountDeviceId, enrolledAt });
      expect((await call("GET", `/device/${laptop}/ws`, "Bearer " + old!.accessToken, undefined, ws)).status).toBe(403);
    }
    const client = await open(`/device/${laptop}/ws`, runner);
    const chat = await open(`/chat2/${laptopChat}/ws`, runner);
    expect((await call("DELETE", "/cloud/org1/sessions/" + main.chatId, user)).status).toBe(200);
    await expect.poll(() => client.closed).toEqual([4403]);
    await expect.poll(() => chat.closed).toEqual([4403]);
    expect((await call("GET", "/registry/org1/rows", runner)).status).toBe(403);
    expect((await call("GET", `/device/${laptop}/ws`, runner, undefined, ws)).status).toBe(403);
  });

  it("rooms refuse old admissions even before the first change and after a registry reset", async () => {
    const { u, main, user, runner, laptop, laptopChat } = await world();
    const device = env.DEVICE_ROOMS.get(env.DEVICE_ROOMS.idFromName("d2/" + laptop));
    const chat = env.CHAT_ROOMS.get(env.CHAT_ROOMS.idFromName("chat2/" + laptopChat));
    const headers = { ...ws, [AUTH_USER_HEADER]: u.userId, [RUNNER_DEVICE_HEADER]: main.deviceId, [RUNNER_EPOCH_HEADER]: "0" };
    expect((await device.fetch("https://device/ws?role=client", { headers })).status).toBe(403);
    expect((await chat.fetch("https://chat/ws", { headers })).status).toBe(403);
    const client = await open(`/device/${laptop}/ws`, runner);
    const remote = await open(`/chat2/${laptopChat}/ws`, runner);
    expect((await call("POST", "/registry/org1/reset", user)).status).toBe(200);
    await expect.poll(() => client.closed).toEqual([4403]);
    await expect.poll(() => remote.closed).toEqual([4403]);
    await push(user, [upsert("devices", laptop, { name: "Laptop" }, laptop)], laptop);
    expect((await call("GET", `/device/${laptop}/ws`, runner, undefined, ws)).status).toBe(403);
  });

  it("isolating closes the machine out of every chat and device it reached, at once", async () => {
    const { u, user, main, laptop, laptopChat, runner, host } = await world();
    const chat = await open(`/chat2/${laptopChat}/ws?device=${main.deviceId}`, runner);
    const device = await open(`/device/${laptop}/ws?role=client`, runner);
    const registry = await open("/registry/org1/ws", runner);
    const own = await open(`/chat2/${main.chatId}/ws?device=${main.deviceId}`, runner);

    expect((await setReach(u, user, main.chatId, "isolated")).status).toBe(200);
    await expect.poll(() => chat.closed).toEqual([4403]);
    await expect.poll(() => device.closed).toEqual([4403]);
    await expect.poll(() => registry.closed).toEqual([1012]);
    await new Promise((r) => setTimeout(r, 100));
    expect(own.closed).toEqual([]);
    expect((await call("GET", `/chat2/${laptopChat}/ws?device=${main.deviceId}`, runner, undefined, ws)).status).toBe(403);
    expect((await call("GET", `/device/${laptop}/ws?role=client`, runner, undefined, ws)).status).toBe(403);
    expect((await setReach(u, user, main.chatId, "isolated")).status).toBe(200);

    expect((await setReach(u, user, main.chatId, "devices")).status).toBe(200);
    expect((await call("GET", `/chat2/${laptopChat}/stats`, runner)).status).toBe(200);
    const pulled = (await (await call("GET", `/registry/org1/rows?since=999999`, runner)).json()) as { full: boolean; rows: WireRow[] };
    expect(pulled.full).toBe(true);
    expect(find(pulled.rows, "chats", laptopChat)).toBeDefined();
    own.socket.close();
    host.close();
  });

  it("a dial admitted before the switch, arriving after it, is refused", async () => {
    const { u, user, main, laptop, runner, host } = await world();
    const first = await open(`/device/${laptop}/ws?role=client`, runner);
    const registry = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName("reg1/org1/" + u.userId));
    const accepted = await registry.fetch(`https://registry/runner-admit?device=${main.deviceId}&target=${laptop}`, {
      headers: { [AUTH_USER_HEADER]: u.userId }
    });
    const { epoch } = await accepted.json<{ epoch: number }>();
    expect(epoch).toEqual(expect.any(Number));
    const device = env.DEVICE_ROOMS.get(env.DEVICE_ROOMS.idFromName("d2/" + laptop));
    const headers = { ...ws, [AUTH_USER_HEADER]: u.userId, [RUNNER_DEVICE_HEADER]: main.deviceId, [RUNNER_EPOCH_HEADER]: String(epoch) };
    first.socket.close();
    expect((await setReach(u, user, main.chatId, "isolated")).status).toBe(200);
    expect((await device.fetch("https://device/ws?role=client", { headers })).status).toBe(403);
    expect((await device.fetch("https://device/nudge", { method: "POST", headers: { ...headers, upgrade: "" }, body: JSON.stringify({ chatId: "c1" }) })).status).toBe(403);
    expect((await call("GET", `/device/${laptop}/ws?role=client`, runner, undefined, ws)).status).toBe(403);
    expect((await setReach(u, user, main.chatId, "devices")).status).toBe(200);
    expect((await device.fetch("https://device/ws?role=client", { headers })).status).toBe(403);
    (await open(`/device/${laptop}/ws`, runner)).socket.close();
    host.close();
  });
});
