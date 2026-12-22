import { env, runInDurableObject, runDurableObjectAlarm, SELF } from "cloudflare:test";
import { expect, it } from "vitest";
import { encodeHlc } from "../../src/registry-core";

const registry = (user: string) => env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/org/${user}`));
const auth = (user: string) => ({ authorization: `Bearer ${user}@org` });

it("expires registry beats after 150 seconds and limits cloud sweeps to live device rows", async () => {
  const user = crypto.randomUUID();
  const headers = auth(user);
  const push = await SELF.fetch("https://edge/registry/org/push?device=host", {
    method: "POST", headers, body: JSON.stringify({ batch: "batch", ops: ["chats", "devices"].map(kind => ({
      kind, id: "host", op: "upsert", set: { deviceId: "host" }, hlc: encodeHlc(Date.now(), 0, "host")
    })) })
  });
  expect(push.status, await push.text()).toBe(200);
  await runInDurableObject(registry(user), async (instance, state) => {
    const { presence } = instance as unknown as { presence: Map<string, number> };
    presence.set("fresh", Date.now() - 149_000);
    presence.set("old", Date.now() - 151_000);
    expect(await state.storage.getAlarm()).not.toBeNull();
  });
  const reply = await SELF.fetch("https://edge/registry/org/rows?since=0&devicesOnly=1", { headers });
  const data = await reply.json<{ rows: { kind: string }[]; presence: object }>();
  expect(Object.keys(data.presence)).toEqual(["fresh"]);
  expect(data.rows.map(row => row.kind)).toEqual(["devices"]);
  const all = await SELF.fetch("https://edge/registry/org/rows", { headers });
  expect((await all.json<{ rows: unknown[] }>()).rows).toHaveLength(2);
});

it("clears orphaned skill work and backs off failed backups even with malformed deadlines", async () => {
  const room = registry(crypto.randomUUID());
  await runInDurableObject(room, async (instance, state) => {
    const sql = state.storage.sql;
    sql.exec("INSERT OR REPLACE INTO meta(key,value) VALUES ('skillsDue','0'),('backupDirty','1'),('backupDue','bad')");
    const target = instance as unknown as { backup(): Promise<void> };
    target.backup = async () => { throw new Error("storage unavailable"); };
    await state.storage.setAlarm(Date.now() + 60_000);
  });
  await runDurableObjectAlarm(room);
  await runInDurableObject(room, async (instance, state) => {
    const sql = state.storage.sql;
    expect([...sql.exec("SELECT value FROM meta WHERE key='skillsDue'")]).toHaveLength(0);
    const due = Number([...sql.exec("SELECT value FROM meta WHERE key='backupDue'")][0].value);
    expect(due - Date.now()).toBeGreaterThan(3500_000);
    expect(await state.storage.getAlarm()).toBe(due);
    await state.storage.deleteAlarm();
    sql.exec("INSERT INTO meta(key,value) VALUES ('skillsDue','invalid')");
    await (instance as unknown as { scheduleAlarm(): Promise<void> }).scheduleAlarm();
    expect(await state.storage.getAlarm()).toBe(due);
  });
});

it("reuses a positive chat host until expiry or a registry host move", async () => {
  const user = crypto.randomUUID();
  const chatId = crypto.randomUUID();
  const room = env.CHAT_ROOMS.get(env.CHAT_ROOMS.idFromName(`chat2/${chatId}`));
  const move = async (deviceId: string, clock: number) => {
    const reply = await SELF.fetch("https://edge/registry/org/push?device=host", {
      method: "POST", headers: auth(user), body: JSON.stringify({ batch: deviceId, ops: [{
        kind: "chats", id: chatId, op: "upsert", set: { deviceId }, hlc: encodeHlc(Date.now(), clock, "host")
      }] })
    });
    expect(await reply.json()).toMatchObject({ applied: 1 });
  };
  await move("first", 1);
  await room.fetch("https://chat/stats", { headers: { "x-wavex-auth-user": user } });
  const state = { userId: user, orgId: "org", chatId };
  type Room = { chatHost(s: typeof state): Promise<string>; hostCache: { expires: number } };
  await runInDurableObject(room, async instance => {
    const target = instance as unknown as Room;
    expect(await target.chatHost(state)).toBe("first");
    const cached = target.hostCache;
    expect(cached.expires - Date.now()).toBeGreaterThan(59_000);
    expect(await target.chatHost(state)).toBe("first");
    expect(target.hostCache).toBe(cached);
    cached.expires = 0;
    expect(await target.chatHost(state)).toBe("first");
    expect(target.hostCache).not.toBe(cached);
  });
  await move("second", 2);
  await expect.poll(() => runInDurableObject(room, instance =>
    (instance as unknown as Room).chatHost(state))).toBe("second");
});
