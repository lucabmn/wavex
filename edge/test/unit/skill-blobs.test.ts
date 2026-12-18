import { expect, it } from "vitest";
import { KEEP, MAX_PACK, mergeSkill, references, skillBlob } from "../../src/skill-blobs";
import type { Op } from "../../src/registry-core";

const version = (id: string, savedAt: number) => ({ id: id.repeat(64), savedAt, size: 12, files: 1, device: "a", retired: null });
const write = (id: string, changedAt: number, hlc: string): Op => ({
  kind: "skills", id: "agents:demo", hlc, op: "upsert",
  set: { entry: { key: "agents:demo", current: version(id, changedAt), changedAt, changedOn: "a", versions: [] } }
});

it("concurrent changes converge by edit time, retaining the losing head from retirement for 30 days", () => {
  const a = write("a", 9, "2"), b = write("b", 10, "1");
  const x = mergeSkill(mergeSkill(undefined, a), b, 100)!;
  const y = mergeSkill(mergeSkill(undefined, b), a, 100)!;
  expect(x).toEqual(y);
  expect(x.fields.entry).toMatchObject({ current: version("b", 10), versions: [{ ...version("a", 9), retired: 100 }] });
  expect(references([x.fields.entry], KEEP + 100).size).toBe(2);
  expect(references([x.fields.entry], KEEP + 101)).toEqual(new Set(["b".repeat(64)]));
});

it("accepts the larger skill limits and excludes Claude-managed rows", () => {
  const skill = (files: number, size: number, key = "agents:demo") => {
    const current = { ...version("a", 9), files, size };
    return mergeSkill(undefined, { ...write("a", 9, "1"), set: { entry: {
      key, current, changedAt: 9, changedOn: "a", versions: []
    } } });
  };
  expect(skill(2000, 16 << 20)).toBeDefined();
  expect(skill(2001, 0)).toBeUndefined();
  expect(skill(1, (16 << 20) + 1)).toBeUndefined();
  expect(skill(1, 1, "claude:synced")).toBeUndefined();
  expect(MAX_PACK).toBe(20 << 20);
});

it("rejects malformed or oversized packs before writing", async () => {
  const bucket = {} as R2Bucket;
  const req = new Request("https://test", { method: "PUT", headers: { "content-length": String(MAX_PACK + 1) } });
  expect((await skillBlob(req, bucket, "u", "r", "../x")).status).toBe(400);
  expect((await skillBlob(req, bucket, "u", "r", "0".repeat(64))).status).toBe(413);
});
