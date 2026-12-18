import type { Env } from "./env";
import type { Verified } from "./auth";
import { forward } from "./forward";
import { isTeamOwner, isMemberId } from "./team";
import { json } from "./http";
import type { FieldValue, Op, Row } from "./registry-core";

export function skillRoute(request: Request, env: Env, auth: Verified, hash: string) {
  if (auth.kind !== "user" || !auth.orgId || !/^[a-zA-Z0-9_-]{1,128}$/.test(auth.orgId)
    || isTeamOwner(auth.userId) || !isMemberId(auth.userId)) return json({ error: "forbidden" }, 403);
  const owner = request.headers.get("x-wavex-skill-owner");
  if (owner !== null && owner !== auth.userId) return json({ error: "forbidden" }, 403);
  if (!HASH.test(hash)) return json({ error: "bad_checksum" }, 400);
  // A single writer per user across organizations, then the ordinary registry
  // room which serializes storage with its own collection pass.
  if (request.method === "PUT") {
    return forward(env.REGISTRY_ROOMS, "skill-writes/" + auth.userId, request, auth, "/skill-put/" + hash, "?org=" + auth.orgId);
  }
  return forward(env.REGISTRY_ROOMS, `reg1/${auth.orgId}/${auth.userId}`, request, auth, "/skill-blob/" + hash, "");
}

export const KEEP = 30 * 86400_000;
const HASH = /^[a-f0-9]{64}$/;
export const MAX_PACK = 20 * 1024 * 1024;
const MAX_FILES = 2000;
const MAX_BYTES = 16 * 1024 * 1024;
const QUOTA = { bytes: 512 * 1024 * 1024, objects: 5000 };

type Version = { id: string; savedAt: number; device: string; size: number; files: number; retired: number | null };
type Entry = { key: string; current: Version | null; changedAt: number; changedOn: string; versions: Version[] };

const validVersion = (v: Version) => v && typeof v.id === "string" && HASH.test(v.id)
  && Number.isSafeInteger(v.savedAt) && typeof v.device === "string" && v.device.length <= 128
  && Number.isSafeInteger(v.size) && v.size >= 0 && v.size <= MAX_BYTES
  && Number.isSafeInteger(v.files) && v.files >= 0 && v.files <= MAX_FILES && (v.retired === null || Number.isSafeInteger(v.retired));

function entry(value: FieldValue | undefined): Entry | undefined {
  const e = value as Entry;
  if (!e || typeof e.key !== "string" || e.key.toLowerCase() === "claude:synced" || e.key.length > 1024 || !Number.isSafeInteger(e.changedAt)
    || typeof e.changedOn !== "string" || e.changedOn.length > 128 || (e.current !== null && !validVersion(e.current))
    || !Array.isArray(e.versions) || e.versions.length > 40 || !e.versions.every(validVersion)) return;
  return e;
}

// The room sees concurrent writes which neither device had yet observed.
// Compare file times, not arrival order or the time the offline op was sent.
export function mergeSkill(before: Row | undefined, op: Op, now = Date.now()): Row | undefined {
  const a = entry(before?.fields.entry);
  const b = entry(op.set?.entry);
  if (!b || op.op !== "upsert" || (a && a.key !== b.key)) return;
  const [head, other] = a && (a.changedAt > b.changedAt || (a.changedAt === b.changedAt && a.changedOn > b.changedOn))
    ? [a, b] : [b, a];
  const versions = new Map<string, Version>();
  for (const v of [...head.versions, ...(other?.versions ?? [])]) {
    if (v.retired && v.retired >= now - KEEP && !versions.has(v.id)) versions.set(v.id, v);
  }
  if (other?.current && !versions.has(other.current.id)) versions.set(other.current.id, { ...other.current, retired: now });
  if (head.current) versions.delete(head.current.id);
  const merged = { ...head, versions: [...versions.values()].sort((x, y) => y.retired! - x.retired!).slice(0, 40) };
  while (merged.versions.length && JSON.stringify(merged).length > 14500) merged.versions.pop();
  return { kind: "skills", id: op.id, seq: 0, deleted: false, fields: { entry: merged },
    clocks: { entry: before?.clocks.entry && before.clocks.entry > op.hlc ? before.clocks.entry : op.hlc } };
}

export function references(values: Iterable<FieldValue>, now: number): Set<string> {
  const refs = new Set<string>();
  for (const value of values) {
    const e = entry(value);
    if (e?.current) refs.add(e.current.id);
    for (const v of e?.versions ?? []) if (v.retired && v.retired >= now - KEEP) refs.add(v.id);
  }
  return refs;
}

// Scope collection to the registry which owns the pointers. A user can have
// more than one organization. Count the entire user's prefix for quota.
export async function skillBlob(request: Request, bucket: R2Bucket, user: string, room: string, hash: string, quota = QUOTA) {
  if (!HASH.test(hash)) return json({ error: "bad_checksum" }, 400);
  const prefix = "skills/" + user + "/";
  const key = prefix + room + "/" + hash;
  if (request.method === "GET") {
    const object = await bucket.get(key);
    return object ? new Response(object.body, { headers: { "content-type": "application/octet-stream", "cache-control": "private, no-store" } })
      : json({ error: "not_found" }, 404);
  }
  if (request.method !== "PUT") return json({ error: "method_not_allowed" }, 405);
  const length = request.headers.get("content-length");
  if (length === null) return json({ error: "length_required" }, 411);
  if (!Number.isSafeInteger(+length) || +length < 0 || +length > MAX_PACK) return json({ error: "too_large" }, 413);
  const body = await request.arrayBuffer();
  if (body.byteLength !== +length) return json({ error: "bad_length" }, 400);
  const actual = [...new Uint8Array(await crypto.subtle.digest("SHA-256", body))].map(b => b.toString(16).padStart(2, "0")).join("");
  if (actual !== hash) return json({ error: "bad_checksum" }, 400);
  let bytes = body.byteLength, objects = 1;
  let cursor: string | undefined;
  do {
    const page = await bucket.list({ prefix, cursor });
    for (const obj of page.objects) {
      if (obj.key === key) continue;
      bytes += obj.size;
      objects++;
    }
    if (bytes > quota.bytes || objects > quota.objects) return json({ error: "quota_exceeded" }, 507);
    cursor = page.truncated ? page.cursor : undefined;
  } while (cursor);
  await bucket.put(key, body, { sha256: hash });
  return json({ ok: true });
}

// A mark is the first daily scan that saw an orphan, never its creation date.
// Re-check references after the asynchronous listing, immediately before delete.
export async function collectSkills(bucket: R2Bucket, prefix: string, marks: Record<string, number>, live: () => Set<string>, now: number) {
  const objects: R2Object[] = [];
  let cursor: string | undefined;
  do {
    const page = await bucket.list({ prefix, cursor });
    objects.push(...page.objects);
    cursor = page.truncated ? page.cursor : undefined;
  } while (cursor);
  const refs = live();
  const next: Record<string, number> = {};
  const expired: string[] = [];
  for (const obj of objects) {
    const id = obj.key.slice(prefix.length);
    if (refs.has(id)) continue;
    const since = Math.max(marks[id] ?? now, obj.uploaded.getTime());
    if (since <= now - KEEP) expired.push(obj.key);
    else next[id] = since;
  }
  for (let i = 0; i < expired.length; i += 1000) await bucket.delete(expired.slice(i, i + 1000));
  return { marks: next, remaining: objects.length - expired.length };
}
