import { env, evictDurableObject, runDurableObjectAlarm, runInDurableObject } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import { AUTH_USER_HEADER, MEMBER_HEADER, MEMBER_ROLE_HEADER, type Env } from "../../src/env";
import { memberChatGate, memberKeeps, memberTurn } from "../../src/member-access";
import { encodeHlc, type Op, type Row } from "../../src/registry-core";
import { teamOwner } from "../../src/team";
import { handleTeamDevices } from "../../src/team-devices";
import { call, enroll, requestToken, runnerKey } from "./cloud-helpers";

const edge = env as unknown as Env;
const old = Date.now() - 40 * 86_400_000;
let counter = 0;
const write = (kind: string, id: string, set?: Op["set"], at = old): Op => ({
  kind, id, op: set ? "upsert" : "delete", set, hlc: encodeHlc(at, counter++, "desk")
});
const make = (name: string, at = old) => write("agents", "research", { id: "research", name }, at);
type State = { full: boolean; seq: number; gcFloor: number; rows: Row[] };
type Result = { seq: number; applied: number; rejected?: { kind: string; id: string; error: string }[] };

const registry = (personal = false) => {
  const org = `org_${crypto.randomUUID().slice(0, 8)}`;
  const owner = personal ? "user" : teamOwner(org);
  const room = () => env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${org}/${owner}`));
  const headers: Record<string, string> = { [AUTH_USER_HEADER]: owner };
  if (!personal) {
    headers[MEMBER_HEADER] = "admin";
    headers[MEMBER_ROLE_HEADER] = "admin";
  }
  const push = async (ops: Op[], batch = crypto.randomUUID()): Promise<Result> => {
    const response = await room().fetch("https://registry/push?device=desk", { method: "POST", headers, body: JSON.stringify({ batch, ops }) });
    expect(response.status, await response.clone().text()).toBe(200);
    return response.json();
  };
  const read = () => room().fetch("https://registry/rows", { headers }).then((reply) => reply.json<State>());
  // The wire clocks place the deletes forty days ago. Run the normal backup and GC after eviction.
  const collect = async () => {
    await runInDurableObject(room(), (_instance, state) => {
      state.storage.sql.exec("UPDATE meta SET value = '1' WHERE key = 'backupDue'");
    });
    await evictDurableObject(room());
    expect(await runDurableObjectAlarm(room())).toBe(true);
    await evictDurableObject(room());
  };
  return { org, owner, room, push, read, collect };
};

describe("a team agent's identity", () => {
  it("does not restore a revoked grant on an offline replay after collection", async () => {
    const { push, collect, org } = registry();
    const grant = write("agentGrants", "research.alice", { level: "manage" });
    expect((await push([make("Research"), grant])).applied).toBe(2);
    expect((await memberKeeps(edge, org, "alice")).manages).toBe(true);
    expect((await push([write("agentGrants", grant.id)])).applied).toBe(1);
    await collect();
    expect((await memberKeeps(edge, org, "alice")).manages).toBe(false);
    expect((await push([grant])).applied).toBe(0);
    expect((await memberKeeps(edge, org, "alice")).manages).toBe(false);
    expect((await push([write("agentGrants", grant.id, { level: "manage" }, Date.now())])).applied).toBe(1);
    expect((await memberKeeps(edge, org, "alice")).manages).toBe(true);
  });

  it("keeps a second backup due when a grant changes during upload", async () => {
    const { room, push, owner } = registry();
    await push([make("Research")]);
    await runInDurableObject(room(), async (instance, state) => {
      const sql = state.storage.sql;
      sql.exec("UPDATE meta SET value = '1' WHERE key = 'backupDue'");
      const target = instance as unknown as {
        env: { BLOBS: { put: (...args: unknown[]) => Promise<unknown> } };
        fetch(request: Request): Promise<Response>;
        alarm(): Promise<void>;
      };
      const original = target.env;
      target.env = { ...original, BLOBS: { put: async (...args) => {
        const response = await target.fetch(new Request("https://registry/push?device=desk", {
          method: "POST",
          headers: { [AUTH_USER_HEADER]: owner, [MEMBER_HEADER]: "admin", [MEMBER_ROLE_HEADER]: "admin" },
          body: JSON.stringify({ batch: "during", ops: [write("agentGrants", "research.alice", { level: "use" })] })
        }));
        expect(await response.json()).toMatchObject({ applied: 1 });
        return original.BLOBS.put(...args);
      } } };
      try {
        await target.alarm();
      } finally {
        target.env = original;
      }
      const meta = (key: string) => [...sql.exec("SELECT value FROM meta WHERE key = ?", key)][0]?.value;
      expect(meta("backupSeq")).toBe("1");
      expect(meta("backupDirty")).toBe("1");
      expect(Number(meta("backupDue"))).toBeGreaterThan(Date.now());
    });
  });

  it("keeps a delete final within a batch, without losing unrelated writes or accepting a stale delete", async () => {
    const { push, read } = registry();
    const create = make("Original");
    const stale = write("agents", "research", undefined, old - 1);
    expect(await push([create, stale, make("Renamed")])).toMatchObject({ applied: 2 });
    expect((await read()).rows[0].fields.name).toBe("Renamed");
    const remove = write("agents", "research");
    const ops = [remove, make("Replacement"), write("agentGrants", "research.everyone", { level: "use" }), write("agents", "other", { name: "Other" })];
    expect(await push(ops)).toMatchObject({ applied: 2, rejected: [{ kind: "agents" }, { kind: "agentGrants" }] });
    expect((await read()).rows.find((r) => r.id === "research")).toMatchObject({ deleted: true, delHlc: remove.hlc, fields: {} });
    expect(await push([create, remove])).toEqual({ seq: 2, applied: 0, batch: expect.any(String) });
  });

  it("tells a returning device about the deletion after GC and keeps old chats and grants from a replacement", async () => {
    const { org, owner, room, push, read, collect } = registry();
    const device = `tdev-${crypto.randomUUID()}`;
    const login = async () => {
      const request = new Request("https://edge.test/devices", { method: "POST", body: JSON.stringify({ deviceId: device }) });
      const made = await handleTeamDevices(request, edge, org, "admin", []);
      expect(made.status).toBe(200);
      const code = (await made.json<{ enroll: string }>()).enroll.split(".").at(-1)!;
      const team = { userId: owner, orgId: org };
      const key = await runnerKey();
      const enrolled = await enroll(team, device, code, key.publicKey);
      expect(enrolled.status, await enrolled.text()).toBe(200);
      const granted = await requestToken(team, device, key);
      expect(granted.status).toBe(200);
      return `Bearer ${(await granted.json<{ accessToken: string }>()).accessToken}`;
    };
    const first = await login();
    const batch = crypto.randomUUID();
    const initial = [
      write("agents", "research", { id: "research", name: "Original", homeDeviceId: device }),
      write("agentGrants", "research.alice", { level: "manage" }),
      write("agentGrants", "research.everyone", { level: "use" })
    ];
    expect(await push(initial, batch)).toMatchObject({ applied: 3 });
    const member = `Bearer alice@${org}`;
    const chat = write("chats", "question", { agentId: "research", deviceId: device });
    const started = await call("POST", `/team/${org}/registry/push`, member, { batch: "chat", ops: [chat] });
    expect(await started.json()).toMatchObject({ applied: 1 });
    const rows = `/registry/${org}/rows`;
    const before = await (await call("GET", rows, first)).json<State>();
    expect(await memberTurn(edge, org, device, "question")).toMatchObject({ uses: true });
    await push([write("agents", "research", { archived: true })]);
    expect(await memberChatGate(edge, org, "alice", "question", "reads")).toMatchObject({ reads: true });
    await push([write("agents", "research", { archived: false })]);
    expect(await memberTurn(edge, org, device, "question")).toMatchObject({ uses: true });

    const logout = new Request("https://edge.test/devices", { method: "DELETE" });
    expect(await (await handleTeamDevices(logout, edge, org, "admin", [device])).json()).toEqual({ ok: true, pending: 0 });
    const refused = await call("GET", rows, first);
    expect(refused.status, await refused.text()).toBe(403);
    expect((await read()).rows.find((r) => r.id === "research")?.deleted).toBe(false);
    const remove = write("agents", "research");
    const deleted = await push([remove, write("agentGroups", "old-group")]);
    await collect();
    const back = await login();
    const after = await (await call("GET", `${rows}?since=${before.seq}`, back)).json<State>();
    expect(after).toMatchObject({ full: true, gcFloor: deleted.seq });
    expect((await read()).rows.some((r) => r.id === "old-group")).toBe(false);
    expect(after.rows.find((r) => r.kind === "agents" && r.id === "research")).toMatchObject({
      deleted: true, fields: {}, clocks: {}, delHlc: remove.hlc
    });
    expect(await push(initial, batch)).toEqual({ batch, seq: deleted.seq, applied: 0 });
    expect(await push([remove])).toMatchObject({ seq: deleted.seq, applied: 0 });
    const replace = write("agents", "research", { id: "research", name: "Replacement", homeDeviceId: device }, Date.now());
    expect(await push([replace])).toMatchObject({ applied: 0, rejected: [{ kind: "agents", id: "research" }] });
    expect(await memberKeeps(edge, org, "alice")).toEqual({ manages: false });
    expect(await memberTurn(edge, org, device, "question")).toEqual({ ok: false });
    expect((await memberChatGate(edge, org, "alice", "question", "reads")).refused?.status).toBe(403);
    expect(await push([write("agentGrants", "research.alice"), write("agentGrants", "research.everyone")])).toMatchObject({ applied: 2 });
    await evictDurableObject(room());
    expect(await push([replace])).toMatchObject({ applied: 0, rejected: [{ kind: "agents" }] });
    expect(await registry().push([make("Another team")])).toMatchObject({ applied: 1 });
  });

  it("protects a pre-upgrade tombstone even if the alarm runs before the first request", async () => {
    const { room, collect, push } = registry();
    await runInDurableObject(room(), async (_instance, state) => {
      state.storage.sql.exec("INSERT INTO rows VALUES ('agents', 'research', 1, 1, ?, '{}', '{}')", encodeHlc(old, 0, "desk"));
      state.storage.sql.exec("INSERT INTO meta VALUES ('backupDirty', '1'), ('backupDue', '1')");
      await state.storage.setAlarm(Date.now() + 60_000);
    });
    await collect();
    expect(await push([make("Replacement", Date.now())])).toMatchObject({ applied: 0, rejected: [{ kind: "agents" }] });
  });

  it.each([false, true])("preserves personal agent recreation and GC with a pre-upgrade backup pending (%s)", async (pending) => {
    const { room, push, read, collect } = registry(true);
    if (pending) {
      await runInDurableObject(room(), (_instance, state) => {
        state.storage.sql.exec("INSERT INTO meta VALUES ('backupDirty', '1')");
      });
    }
    expect(await push([make("Original"), write("agents", "research"), make("Restored")])).toMatchObject({ applied: 3 });
    await push([write("agents", "research")]);
    await collect();
    expect((await read()).rows).toEqual([]);
    expect(await push([make("Again")])).toMatchObject({ applied: 1 });
  });

  it("reports an unavailable registry as retryable when checking a member's chat", async () => {
    const unavailable = {
      REGISTRY_ROOMS: { idFromName: () => "offline", get: () => ({ fetch: async () => new Response(null, { status: 503 }) }) }
    } as unknown as Pick<Env, "REGISTRY_ROOMS">;
    const admission = await memberChatGate(unavailable, "org", "alice", "question", "reads");
    expect(admission.refused?.status).toBe(503);
    expect(await admission.refused?.json()).toMatchObject({ error: "unavailable" });
    await expect(memberTurn(unavailable, "org", "tdev-box", "question")).rejects.toThrow("registry 503");
  });
});

it("offers no team push target to a member or to a team device", async () => {
  const { org, owner } = registry();
  const target = { token: "a".repeat(64), environment: "sandbox" };
  const member = await call("POST", `/team/${org}/registry/push-target?device=phone`, `Bearer alice@${org}`, target);
  expect(member.status).toBe(404);
  const device = await call("POST", `/registry/${org}/push-target?device=phone`, `Bearer runner:${owner}@${org}:tdev-box`, target);
  expect(device.status).toBe(403);
});
