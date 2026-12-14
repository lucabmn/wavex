/** The devices a registry room lets in by a key of their own: in a team's
 * room a server an admin added (`tdev-`), in a person's a server they
 * added themselves (`srv-`, `servers.ts`). One enrolls once and is handed
 * runner tokens in its owner's name until it is removed. It works as a
 * sandbox's record does (`registry-sandboxes.ts`), with two differences:
 * no computer runs it, and it reads the whole of its owner's registry,
 * because their agents and chats live on it. A room keeps only its own
 * kind: the id says which. */
import { constantTimeEqual, parseEd25519PublicKey, runnerTokenMessage, sha256B64url, verifyEd25519 } from "./cloud/crypto";
import type { Env } from "./env";
import { ENROLL_CODE_TTL_MS, enrollStep, enrolled, tokenStep, type EnrolledRecord, type Refusal } from "./runner-authority";
import { mintRunnerToken } from "./runner-token";
import { MAX_SERVERS, SERVER_DEVICE_ID_RE } from "./servers";
import { MAX_TEAM_DEVICES, TEAM_DEVICE_ID_RE, isTeamOwner } from "./team";
import type { WriteMeter } from "./write-meter";

const ID_RE = /^[A-Za-z0-9_-]{1,128}$/;
const B64URL_RE = /^[A-Za-z0-9_-]{1,256}$/;

/** What a room of this owner keeps: its ids, how many, and what to call one. */
const kept = (owner: string): { readonly id: RegExp; readonly most: number; readonly what: string; readonly full: string } =>
  isTeamOwner(owner)
    ? { id: TEAM_DEVICE_ID_RE, most: MAX_TEAM_DEVICES, what: "team device", full: `A team keeps ${MAX_TEAM_DEVICES} devices; remove one first.` }
    : { id: SERVER_DEVICE_ID_RE, most: MAX_SERVERS, what: "server", full: `You can keep ${MAX_SERVERS} servers; remove one first.` };

export interface TeamDevice extends EnrolledRecord {
  deviceId: string;
  name?: string;
  /** Who added it: a team's admin, or the person whose server it is. */
  addedBy: string;
  createdAt: number;
}

export interface TeamDeviceView {
  readonly deviceId: string;
  readonly name?: string;
  readonly addedBy: string;
  readonly enrolled: boolean;
  readonly createdAt: number;
  readonly enrolledAt?: number;
}

const view = (record: TeamDevice): TeamDeviceView => ({
  deviceId: record.deviceId,
  ...(record.name !== undefined ? { name: record.name } : {}),
  addedBy: record.addedBy,
  enrolled: record.runnerKey !== undefined,
  createdAt: record.createdAt,
  ...(record.enrolledAt !== undefined ? { enrolledAt: record.enrolledAt } : {})
});

export interface TeamDeviceHost {
  readonly sql: WriteMeter;
  readonly env: Pick<Env, "RUNNER_JWT_PRIVATE_KEY" | "AUTH_MODE">;
  /** Makes the device's own room its owner's; `false` where that room is
   * another's already. */
  claim(owner: string, deviceId: string): Promise<boolean>;
  /** Closes the device out of the registry and of every room it was let
   * into before `epoch`; how many rooms are still to close. */
  drop(owner: string, deviceId: string, epoch: number): Promise<number>;
  /** Takes what the registry still says of a device that was removed: its
   * own row, and that it was there. */
  forget(owner: string, deviceId: string): void;
}

const json = (value: unknown, status = 200): Response =>
  new Response(JSON.stringify(value), { status, headers: { "content-type": "application/json" } });

const refused = (refusal: Refusal): Response => json({ error: refusal.error, message: refusal.message }, refusal.status);

const bad = (message: string): Response => json({ error: "bad_request", message }, 400);

const text = (value: unknown, pattern: RegExp): string | undefined =>
  typeof value === "string" && pattern.test(value) ? value : undefined;

export class TeamDevices {
  constructor(private readonly host: TeamDeviceHost) {
    host.sql.exec("CREATE TABLE IF NOT EXISTS team_devices (device TEXT PRIMARY KEY, record TEXT NOT NULL)");
  }

  get(deviceId: string): TeamDevice | undefined {
    const raw = [...this.host.sql.exec<{ record: string }>("SELECT record FROM team_devices WHERE device = ?", deviceId)][0];
    return raw === undefined ? undefined : (JSON.parse(raw.record) as TeamDevice);
  }

  /** The device's record while it holds a key: one that never enrolled,
   * or was removed, is let into nothing. */
  enrolled(deviceId: string): TeamDevice | undefined {
    const record = this.get(deviceId);
    return record?.runnerKey === undefined ? undefined : record;
  }

  private list(): TeamDeviceView[] {
    return [...this.host.sql.exec<{ record: string }>("SELECT record FROM team_devices ORDER BY device")].map((raw) =>
      view(JSON.parse(raw.record) as TeamDevice)
    );
  }

  private put(record: TeamDevice): void {
    this.host.sql.exec(
      "INSERT INTO team_devices (device, record) VALUES (?, ?) ON CONFLICT(device) DO UPDATE SET record = excluded.record",
      record.deviceId,
      JSON.stringify(record)
    );
  }

  /** Answers the room's team-device calls; `undefined` for any other path. */
  async handle(request: Request, url: URL, owner: string): Promise<Response | undefined> {
    if (!url.pathname.startsWith("/team-device-")) return undefined;
    const kind = kept(owner);
    if (url.pathname === "/team-device-list" && request.method === "GET") return json({ devices: this.list() });
    if (request.method !== "POST") return json({ error: "not found" }, 404);
    const body = (await request.json().catch(() => null)) as Record<string, unknown> | null;
    const deviceId = text(body?.device, kind.id);
    const orgId = text(body?.org, ID_RE);
    if (!body || !deviceId || !orgId) return bad("Bad device.");
    switch (url.pathname) {
      case "/team-device-issue":
        return this.issue(owner, deviceId, body, kind);
      case "/team-device-enroll":
        return this.enroll(owner, deviceId, body, kind.what);
      case "/team-device-token":
        return this.token(owner, orgId, deviceId, body);
      case "/team-device-revoke":
        return this.revoke(owner, deviceId);
      default:
        return json({ error: "not found" }, 404);
    }
  }

  /** A code for the device to enroll with. Asking again for a device that
   * exists gives it a new code and leaves its key working, so a server set
   * up again from nothing can enroll again. */
  private async issue(owner: string, deviceId: string, body: Record<string, unknown>, kind: ReturnType<typeof kept>): Promise<Response> {
    const hash = text(body.hash, B64URL_RE);
    const addedBy = text(body.by, ID_RE);
    if (!hash || !addedBy) return bad("Expected {hash, by}.");
    if (body.name !== undefined && (typeof body.name !== "string" || body.name.length > 128)) return bad("Bad name.");
    const full = (): boolean =>
      this.get(deviceId) === undefined && ([...this.host.sql.exec<{ n: number }>("SELECT COUNT(*) AS n FROM team_devices")][0]?.n ?? 0) >= kind.most;
    if (full()) return json({ error: "too_many", message: kind.full }, 409);
    // Its room is its owner's from here on, before the device comes: a room
    // nobody owns is whoever's hosts it first.
    if (!(await this.host.claim(owner, deviceId))) {
      return json({ error: "device_taken", message: `That id names a device kept elsewhere; add this ${kind.what} under another.` }, 409);
    }
    // Claiming let other requests in: the record is read after it.
    if (full()) return json({ error: "too_many", message: kind.full }, 409);
    const before = this.get(deviceId);
    const now = Date.now();
    const record: TeamDevice = {
      ...(before ?? { deviceId, addedBy, createdAt: now }),
      ...(typeof body.name === "string" && body.name.trim() !== "" ? { name: body.name.trim() } : {}),
      enrollHash: hash,
      codeExpiresAt: now + ENROLL_CODE_TTL_MS
    };
    this.put(record);
    return json({ device: view(record), expiresAt: record.codeExpiresAt });
  }

  private async enroll(owner: string, deviceId: string, body: Record<string, unknown>, what: string): Promise<Response> {
    const code = text(body.code, B64URL_RE);
    const publicKey = text(body.publicKey, B64URL_RE);
    if (!code || !publicKey) return bad("Expected {code, publicKey}.");
    if (!parseEd25519PublicKey(publicKey)) return bad("publicKey must be a raw 32-byte Ed25519 key, base64url.");
    const hash = await sha256B64url(code);
    // Hashing let other requests in: the record is read after it.
    const now = Date.now();
    const step = enrollStep(this.get(deviceId), hash, publicKey, constantTimeEqual, now, what);
    if (!step.ok) return refused(step);
    if (step.value === "enroll") {
      const before = this.get(deviceId)!;
      const next = enrolled(before, publicKey, now);
      this.put(next);
      if (before.runnerKey !== undefined) await this.host.drop(owner, deviceId, next.enrolledAt!);
    }
    return json({ ok: true });
  }

  private async token(owner: string, orgId: string, deviceId: string, body: Record<string, unknown>): Promise<Response> {
    const ts = typeof body.ts === "number" && Number.isSafeInteger(body.ts) ? body.ts : undefined;
    const sig = text(body.sig, B64URL_RE);
    if (ts === undefined || !sig) return bad("Expected {ts, sig}.");
    const now = Date.now();
    const what = kept(owner).what;
    const first = tokenStep(this.get(deviceId), ts, now, what);
    if (!first.ok) return refused(first);
    if (!(await verifyEd25519(first.value, runnerTokenMessage(orgId, owner, deviceId, ts), sig))) {
      return json({ error: "bad_signature", message: "Bad signature." }, 401);
    }
    const record = this.get(deviceId);
    const again = tokenStep(record, ts, now, what);
    if (!again.ok || again.value !== first.value) {
      return again.ok ? json({ error: "revoked", message: `This ${what} is not enrolled.` }, 403) : refused(again);
    }
    this.put({ ...record!, lastTokenTs: ts });
    const token = await mintRunnerToken(this.host.env, { userId: owner, orgId, deviceId, enrolledAt: record!.enrolledAt }, now);
    return token ? json(token) : json({ error: "unavailable", message: "Runner tokens are not configured." }, 503);
  }

  private async revoke(owner: string, deviceId: string): Promise<Response> {
    const record = this.get(deviceId);
    this.host.sql.exec("DELETE FROM team_devices WHERE device = ?", deviceId);
    // Its sockets here are closed before anything is waited for, so what
    // the registry forgets of it next is told to everyone but the device.
    const dropping = this.host.drop(owner, deviceId, Math.max(Date.now(), (record?.enrolledAt ?? record?.createdAt ?? 0) + 1));
    this.host.forget(owner, deviceId);
    return json({ ok: true, pending: await dropping });
  }
}
