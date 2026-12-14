/** The sandbox machines a person's registry room knows: who may enroll,
 * whose key gets runner tokens, and who is out. The rules are in
 * `runner-authority.ts`; this keeps the records beside the rows the
 * machines sync, so letting one in and reading what it may see is one
 * place. */
import { constantTimeEqual, parseEd25519PublicKey, runnerTokenMessage, sha256B64url, verifyEd25519 } from "./cloud/crypto";
import type { Env } from "./env";
import { mintRunnerToken } from "./runner-token";
import {
  SANDBOX_ID_RE,
  enrollStep,
  enrolled,
  issued,
  sandboxView,
  tokenStep,
  type Refusal,
  type SandboxRunner,
  type SandboxView
} from "./runner-authority";
import type { WriteMeter } from "./write-meter";

const ID_RE = /^[A-Za-z0-9_-]{1,128}$/;
const B64URL_RE = /^[A-Za-z0-9_-]{1,256}$/;

export interface SandboxHost {
  readonly sql: WriteMeter;
  readonly env: Pick<Env, "VAULT" | "RUNNER_JWT_PRIVATE_KEY" | "AUTH_MODE">;
  /** Whether `deviceId` is one of the person's computers, by its row. */
  computer(deviceId: string): boolean;
  /** Makes the machine's own room the person's; `false` where that room is
   * another's already. */
  claim(userId: string, deviceId: string): Promise<boolean>;
  /** Closes the machine out of the registry and of every room it was let
   * into before `epoch`; how many rooms are still to close. */
  drop(userId: string, deviceId: string, epoch: number): Promise<number>;
}

const json = (value: unknown, status = 200): Response =>
  new Response(JSON.stringify(value), { status, headers: { "content-type": "application/json" } });

const refused = (refusal: Refusal): Response => json({ error: refusal.error, message: refusal.message }, refusal.status);

const bad = (message: string): Response => json({ error: "bad_request", message }, 400);

const text = (value: unknown, pattern: RegExp): string | undefined =>
  typeof value === "string" && pattern.test(value) ? value : undefined;

export class SandboxRunners {
  constructor(private readonly host: SandboxHost) {
    host.sql.exec("CREATE TABLE IF NOT EXISTS sandbox_runners (device TEXT PRIMARY KEY, record TEXT NOT NULL)");
  }

  get(deviceId: string): SandboxRunner | undefined {
    const raw = [...this.host.sql.exec<{ record: string }>("SELECT record FROM sandbox_runners WHERE device = ?", deviceId)][0];
    return raw === undefined ? undefined : (JSON.parse(raw.record) as SandboxRunner);
  }

  /** The machine's record while it holds a key: one that never enrolled,
   * or was revoked, is let into nothing. */
  enrolled(deviceId: string): SandboxRunner | undefined {
    const record = this.get(deviceId);
    return record?.runnerKey === undefined ? undefined : record;
  }

  list(): SandboxView[] {
    return [...this.host.sql.exec<{ record: string }>("SELECT record FROM sandbox_runners ORDER BY device")].map((raw) =>
      sandboxView(JSON.parse(raw.record) as SandboxRunner)
    );
  }

  private put(record: SandboxRunner): void {
    this.host.sql.exec(
      "INSERT INTO sandbox_runners (device, record) VALUES (?, ?) ON CONFLICT(device) DO UPDATE SET record = excluded.record",
      record.deviceId,
      JSON.stringify(record)
    );
  }

  private count(): number {
    return [...this.host.sql.exec<{ n: number }>("SELECT COUNT(*) AS n FROM sandbox_runners")][0]?.n ?? 0;
  }

  /** Answers the room's sandbox calls; `undefined` for any other path. */
  async handle(request: Request, url: URL, userId: string): Promise<Response | undefined> {
    if (!url.pathname.startsWith("/sandbox-")) return undefined;
    if (url.pathname === "/sandbox-list" && request.method === "GET") return json({ sandboxes: this.list() });
    if (request.method !== "POST") return json({ error: "not found" }, 404);
    const body = (await request.json().catch(() => null)) as Record<string, unknown> | null;
    const deviceId = text(body?.device, SANDBOX_ID_RE);
    const orgId = text(body?.org, ID_RE);
    if (!body || !deviceId || !orgId) return bad("Bad device.");
    switch (url.pathname) {
      case "/sandbox-issue":
        return this.issue(userId, deviceId, body);
      case "/sandbox-enroll":
        return this.enroll(userId, orgId, deviceId, body);
      case "/sandbox-token":
        return this.token(userId, orgId, deviceId, body);
      case "/sandbox-revoke":
        return this.revoke(userId, orgId, deviceId);
      default:
        return json({ error: "not found" }, 404);
    }
  }

  private async issue(userId: string, deviceId: string, body: Record<string, unknown>): Promise<Response> {
    const parentDeviceId = text(body.parent, ID_RE);
    const hash = text(body.hash, B64URL_RE);
    if (!parentDeviceId || !hash) return bad("Expected {parent, hash}.");
    if (body.agent !== undefined && !text(body.agent, ID_RE)) return bad("Bad agent.");
    const agentId = text(body.agent, ID_RE);
    const step = () => issued(this.get(deviceId), this.count(), { deviceId, parentDeviceId, ...(agentId ? { agentId } : {}) }, hash, Date.now());
    const first = step();
    if (!first.ok) return refused(first);
    if (!this.host.computer(parentDeviceId)) {
      return json({ error: "unknown_parent", message: "That computer isn't one of yours." }, 404);
    }
    // Its room is the person's from here on, before the machine comes: a
    // room nobody owns is whoever's hosts it first.
    if (!(await this.host.claim(userId, deviceId))) {
      return json({ error: "device_taken", message: "That id names a device kept elsewhere; make this sandbox under another." }, 409);
    }
    // Claiming let other requests in: the record is read after it.
    const verdict = step();
    if (!verdict.ok) return refused(verdict);
    this.put(verdict.value);
    return json({ sandbox: sandboxView(verdict.value), expiresAt: verdict.value.codeExpiresAt });
  }

  private async enroll(userId: string, orgId: string, deviceId: string, body: Record<string, unknown>): Promise<Response> {
    const code = text(body.code, B64URL_RE);
    const publicKey = text(body.publicKey, B64URL_RE);
    if (!code || !publicKey) return bad("Expected {code, publicKey}.");
    if (!parseEd25519PublicKey(publicKey)) return bad("publicKey must be a raw 32-byte Ed25519 key, base64url.");
    const hash = await sha256B64url(code);
    const step = (now: number) => enrollStep(this.get(deviceId), hash, publicKey, constantTimeEqual, now);
    const first = step(Date.now());
    if (!first.ok) return refused(first);
    if (first.value === "already") return json({ ok: true });
    const record = this.get(deviceId)!;
    const vault = await this.vaultEnroll(userId, orgId, record, publicKey);
    if (vault) return refused(vault);
    // The vault call let other requests in: the code may be spent by now.
    const now = Date.now();
    const again = step(now);
    if (!again.ok) return refused(again);
    if (again.value === "enroll") {
      const before = this.get(deviceId)!;
      const next = enrolled(before, publicKey, now);
      this.put(next);
      if (before.runnerKey !== undefined) await this.host.drop(userId, deviceId, next.enrolledAt!);
    }
    return json({ ok: true });
  }

  private async vaultEnroll(userId: string, orgId: string, record: SandboxRunner, publicKey: string): Promise<Refusal | undefined> {
    const vault = this.host.env.VAULT;
    if (!vault) return undefined;
    try {
      const res = await vault.enrollDevice(
        { userId, orgId, kind: "user" },
        { deviceId: record.deviceId, kind: "sandbox", publicKey, parentId: record.parentDeviceId }
      );
      // A person who switched the vault off still runs sandboxes; theirs
      // get no credentials from it.
      if (res.ok || res.error === "disabled") return undefined;
      return {
        ok: false,
        status: res.status >= 500 ? 503 : 502,
        error: `vault_${res.error}`,
        message: `Vault enrollment failed: ${res.message}`
      };
    } catch (e) {
      console.warn("sandbox enroll: vault unreachable", String(e));
      return { ok: false, status: 503, error: "vault_unavailable", message: "The credential vault is unavailable; retry." };
    }
  }

  private async token(userId: string, orgId: string, deviceId: string, body: Record<string, unknown>): Promise<Response> {
    const ts = typeof body.ts === "number" && Number.isSafeInteger(body.ts) ? body.ts : undefined;
    const sig = text(body.sig, B64URL_RE);
    if (ts === undefined || !sig) return bad("Expected {ts, sig}.");
    const now = Date.now();
    const first = tokenStep(this.get(deviceId), ts, now);
    if (!first.ok) return refused(first);
    if (!(await verifyEd25519(first.value, runnerTokenMessage(orgId, userId, deviceId, ts), sig))) {
      return json({ error: "bad_signature", message: "Bad signature." }, 401);
    }
    const record = this.get(deviceId);
    const again = tokenStep(record, ts, now);
    if (!again.ok || again.value !== first.value) {
      return again.ok ? json({ error: "revoked", message: "This sandbox is not enrolled." }, 403) : refused(again);
    }
    this.put({ ...record!, lastTokenTs: ts });
    const token = await mintRunnerToken(this.host.env, { userId, orgId, deviceId, enrolledAt: record!.enrolledAt }, now);
    return token ? json(token) : json({ error: "unavailable", message: "Runner tokens are not configured." }, 503);
  }

  private async revoke(userId: string, orgId: string, deviceId: string): Promise<Response> {
    const record = this.get(deviceId);
    this.host.sql.exec("DELETE FROM sandbox_runners WHERE device = ?", deviceId);
    const pending = await this.host.drop(userId, deviceId, Math.max(Date.now(), (record?.enrolledAt ?? record?.createdAt ?? 0) + 1));
    const vault = this.host.env.VAULT;
    if (vault) {
      try {
        const res = await vault.revokeDevice({ userId, orgId, kind: "user" }, deviceId);
        if (!res.ok && res.status >= 500) throw new Error(res.message);
      } catch (e) {
        console.warn("sandbox revoke: vault unreachable", String(e));
        return json({ error: "vault_unavailable", message: "The sandbox is out, but the credential vault didn't hear of it; retry." }, 503);
      }
    }
    return json({ ok: true, pending });
  }
}
