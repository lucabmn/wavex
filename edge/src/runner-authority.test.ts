import { describe, expect, it } from "vitest";
import type { Op } from "./registry-core";
import {
  ENROLL_CODE_TTL_MS,
  MAX_SANDBOXES,
  enrollStep,
  enrolled,
  isSandboxDevice,
  issued,
  sandboxRowRefusal,
  sandboxView,
  tokenStep,
  type SandboxRunner
} from "./runner-authority";

const NOW = 1_800_000_000_000;
const same = (a: string, b: string) => a === b;
const ask = { deviceId: "sbx-1", parentDeviceId: "desk", agentId: "research" };

const fresh = (): SandboxRunner => {
  const made = issued(undefined, 0, ask, "hash-1", NOW);
  if (!made.ok) throw new Error(made.message);
  return made.value;
};

describe("asking for a sandbox", () => {
  it("makes a record that waits for its machine, on the computer that asked", () => {
    const record = fresh();
    expect(record).toEqual({
      deviceId: "sbx-1",
      parentDeviceId: "desk",
      agentId: "research",
      createdAt: NOW,
      enrollHash: "hash-1",
      codeExpiresAt: NOW + ENROLL_CODE_TTL_MS
    });
    expect(sandboxView(record)).toEqual({ deviceId: "sbx-1", parentDeviceId: "desk", agentId: "research", enrolled: false, createdAt: NOW });
  });

  it("is only for a sandbox id, on a computer", () => {
    expect(isSandboxDevice("sbx-1") && !isSandboxDevice("cloud-1") && !isSandboxDevice("desk")).toBe(true);
    for (const deviceId of ["desk", "cloud-1", "sbx-", "sbx-a_b", `sbx-${"a".repeat(101)}`]) {
      expect(issued(undefined, 0, { ...ask, deviceId }, "h", NOW), deviceId).toMatchObject({ ok: false, status: 400 });
    }
    for (const parentDeviceId of ["sbx-2", "cloud-1"]) {
      expect(issued(undefined, 0, { ...ask, parentDeviceId }, "h", NOW), parentDeviceId).toMatchObject({ ok: false, error: "bad_parent" });
    }
  });

  it("gives a machine that exists a new code, keeps its key, and never moves it", () => {
    const running = enrolled(fresh(), "key-1", NOW + 10);
    const again = issued(running, MAX_SANDBOXES, { deviceId: "sbx-1", parentDeviceId: "desk" }, "hash-2", NOW + 20);
    expect(again).toEqual({
      ok: true,
      value: { ...running, enrollHash: "hash-2", codeExpiresAt: NOW + 20 + ENROLL_CODE_TTL_MS }
    });
    expect(issued(running, 1, { ...ask, parentDeviceId: "other" }, "h", NOW)).toMatchObject({ ok: false, status: 409, error: "other_parent" });
  });

  it("stops at so many", () => {
    expect(issued(undefined, MAX_SANDBOXES - 1, ask, "h", NOW).ok).toBe(true);
    expect(issued(undefined, MAX_SANDBOXES, ask, "h", NOW)).toMatchObject({ ok: false, status: 409, error: "too_many" });
  });
});

describe("enrolling", () => {
  it("takes a key for the right code, once, in time", () => {
    const record = fresh();
    expect(enrollStep(undefined, "hash-1", "key-1", same, NOW)).toMatchObject({ ok: false, status: 404 });
    expect(enrollStep(record, "wrong", "key-1", same, NOW)).toMatchObject({ ok: false, status: 403, error: "bad_code" });
    expect(enrollStep(record, "hash-1", "key-1", same, NOW + ENROLL_CODE_TTL_MS + 1)).toMatchObject({ ok: false, error: "code_expired" });
    expect(enrollStep(record, "hash-1", "key-1", same, NOW + ENROLL_CODE_TTL_MS)).toEqual({ ok: true, value: "enroll" });

    const running = enrolled(record, "key-1", NOW + 5);
    expect(running).toEqual({ deviceId: "sbx-1", parentDeviceId: "desk", agentId: "research", createdAt: NOW, runnerKey: "key-1", enrolledAt: NOW + 5 });
    expect(sandboxView(running)).toMatchObject({ enrolled: true, enrolledAt: NOW + 5 });
    expect(enrollStep(running, "hash-1", "key-1", same, NOW + 6)).toEqual({ ok: true, value: "already" });
    expect(enrollStep(running, "hash-1", "key-2", same, NOW + 6)).toMatchObject({ ok: false, status: 409, error: "code_used" });
  });

  it("lets the same machine ask again whatever code it sends, and no other", () => {
    const running = enrolled(fresh(), "key-1", NOW);
    const reissued = issued(running, 1, ask, "hash-2", NOW + 1);
    if (!reissued.ok) throw new Error(reissued.message);
    expect(enrollStep(reissued.value, "stale", "key-1", same, NOW + 2)).toEqual({ ok: true, value: "already" });
    expect(enrollStep(reissued.value, "stale", "key-2", same, NOW + 2)).toMatchObject({ ok: false, error: "bad_code" });
    expect(enrollStep(reissued.value, "hash-2", "key-2", same, NOW + 2)).toEqual({ ok: true, value: "enroll" });
    expect(enrolled({ ...reissued.value, lastTokenTs: 5 }, "key-2", NOW + 3)).not.toHaveProperty("lastTokenTs");
  });
});

describe("a token request", () => {
  it("is answered for an enrolled machine, with a fresh time, once", () => {
    expect(tokenStep(undefined, NOW, NOW)).toMatchObject({ ok: false, status: 403, error: "revoked" });
    expect(tokenStep(fresh(), NOW, NOW)).toMatchObject({ ok: false, status: 403, error: "revoked" });
    const running = enrolled(fresh(), "key-1", NOW);
    expect(tokenStep(running, NOW, NOW)).toEqual({ ok: true, value: "key-1" });
    expect(tokenStep(running, NOW - 121_000, NOW)).toMatchObject({ ok: false, status: 401, error: "stale" });
    expect(tokenStep({ ...running, lastTokenTs: NOW }, NOW, NOW)).toMatchObject({ ok: false, status: 401, error: "replay" });
    expect(tokenStep({ ...running, lastTokenTs: NOW }, NOW + 1, NOW)).toEqual({ ok: true, value: "key-1" });
  });
});

describe("a sandbox's own device row", () => {
  const op = (set: Op["set"], id = "sbx-1", kind = "devices"): Op => ({ kind, id, op: "upsert", set, hlc: "0000000000001-000000-sbx-1" });

  it("says where it runs and what it is as its record does", () => {
    const record = fresh();
    expect(sandboxRowRefusal(record, op({ name: "Research", platform: "linux" }))).toBeNull();
    expect(sandboxRowRefusal(record, op({ parentDeviceId: "desk", kind: "sandbox" }))).toBeNull();
    expect(sandboxRowRefusal(record, op({ parentDeviceId: "other" }))).toBe("a sandbox stays on the computer that made it");
    expect(sandboxRowRefusal(record, op({ parentDeviceId: null }))).toBe("a sandbox stays on the computer that made it");
    expect(sandboxRowRefusal(record, op({ kind: "laptop" }))).toBe("a sandbox's device row says it is one");
  });

  it("is the only row it judges", () => {
    const record = fresh();
    expect(sandboxRowRefusal(record, op({ parentDeviceId: "other" }, "desk"))).toBeNull();
    expect(sandboxRowRefusal(record, op({ kind: "laptop" }, "sbx-1", "chats"))).toBeNull();
    expect(sandboxRowRefusal(undefined, op({ parentDeviceId: "other" }))).toBeNull();
  });
});
