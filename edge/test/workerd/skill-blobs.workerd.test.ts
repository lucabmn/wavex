import { SELF, env, runInDurableObject, runDurableObjectAlarm } from "cloudflare:test";
import { expect, it } from "vitest";
import { collectSkills, KEEP, skillBlob } from "../../src/skill-blobs";
import { call, newUser, userBearer } from "./cloud-helpers";

const hash = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
const path = "/skills/blobs/" + hash;
const put = (authorization: string, body = "abc") => SELF.fetch("https://edge.test" + path, { method: "PUT", headers: { authorization }, body });
it("authenticates, checks the digest and isolates users and machines", async () => {
  const u = newUser(), auth = userBearer(u);
  expect((await call("GET", path)).status).toBe(401);
  expect([401, 403]).toContain((await put("Bearer team-org1@org1")).status);
  expect((await put("Bearer runner:" + u.userId + "@org1:cloud-test")).status).toBe(403);
  expect((await call("GET", path, auth, undefined, { "x-wavex-skill-owner": "another" })).status).toBe(403);
  expect((await put(auth, "bad")).status).toBe(400);
  expect((await call("GET", path, auth)).status).toBe(404);
  const response = await put(auth);
  expect(response.status, await response.text()).toBe(200);
  expect(new TextDecoder().decode(await (await call("GET", path, auth)).arrayBuffer())).toBe("abc");
  expect((await call("GET", path, userBearer(newUser()))).status).toBe(404);
});

it("stores a pack larger than the previous 10 MiB cap", async () => {
  const authorization = userBearer(newUser());
  const body = new Uint8Array(11 << 20);
  const digest = [...new Uint8Array(await crypto.subtle.digest("SHA-256", body))]
    .map(b => b.toString(16).padStart(2, "0")).join("");
  const response = await SELF.fetch("https://edge.test/skills/blobs/" + digest, {
    method: "PUT", headers: { authorization }, body
  });
  expect(response.status, await response.text()).toBe(200);
});

it("serializes concurrent uploads for the same person in separate registries", async () => {
  const u = newUser();
  const a = userBearer(u), b = userBearer({ ...u, orgId: "org2" });
  expect((await Promise.all([put(a), put(b)])).map(r => r.status)).toEqual([200, 200]);
  expect((await env.BLOBS.list({ prefix: "skills/" + u.userId + "/" })).objects).toHaveLength(2);
});

it("schedules collection and protects a pointer after an orphan scan", async () => {
  const u = newUser(), auth = userBearer(u);
  const room = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName("reg1/org1/" + u.userId));
  expect((await put(auth)).status).toBe(200);
  const scan = async () => {
    await runInDurableObject(room, async (_, state) => {
      expect(await state.storage.getAlarm()).not.toBeNull();
      state.storage.sql.exec("UPDATE meta SET value = '0' WHERE key = 'skillsDue'");
    });
    await runDurableObjectAlarm(room);
    return runInDurableObject(room, (_, state) => {
      const row = [...state.storage.sql.exec("SELECT value FROM meta WHERE key = 'skillsOrphans'")][0];
      return JSON.parse(row.value as string);
    });
  };
  expect(Object.keys(await scan())).toEqual([hash]);
  const now = Date.now();
  const current = { id: hash, savedAt: now, device: "a", size: 3, files: 1, retired: null };
  const entry = { current, changedAt: now, changedOn: "a", versions: [], key: "agents:sample" };
  const op = { kind: "skills", id: entry.key, op: "upsert", hlc: now + "-000000-a", set: { entry } };
  const pushed = await call("POST", "/registry/org1/push?device=a", auth, { batch: "b", ops: [op] });
  expect(pushed.status, await pushed.text()).toBe(200);
  expect(await scan()).toEqual({});
  expect((await call("GET", path, auth)).status).toBe(200);
});

it("accounts for quota across rooms, allows retries and sweeps only long-unreferenced blobs", async () => {
  const user = newUser().userId;
  const prefix = "skills/" + user + "/r/";
  const upload = (room: string, bytes: number) => skillBlob(new Request("https://edge.test", { method: "PUT", headers: { "content-length": "3" }, body: "abc" }),
    env.BLOBS, user, room, hash, { objects: 1, bytes });
  expect((await upload("r", 2)).status).toBe(507);
  expect((await upload("r", 3)).status).toBe(200);
  expect((await upload("r", 3)).status).toBe(200);
  expect((await upload("other", 100)).status).toBe(507);
  const now = Date.now() + 1000;
  const sweep = (marks: Record<string, number>, ids: string[], t: number) =>
    collectSkills(env.BLOBS, prefix, marks, () => new Set(ids), now + t);
  const first = await sweep({}, [], 0);
  expect((await sweep(first.marks, [], KEEP - 1)).remaining).toBe(1);
  const live = await sweep(first.marks, [hash], KEEP);
  expect(live.marks).toEqual({});
  const again = await sweep(live.marks, [], KEEP + 1);
  expect((await sweep(again.marks, [], KEEP * 2 + 1)).remaining).toBe(0);
  expect(await env.BLOBS.head(prefix + hash)).toBeNull();
});
