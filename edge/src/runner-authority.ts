/** Sandbox machines: a microVM one of the person's computers runs for an
 * agent. Unlike a Cloud machine nothing here starts or bills one: the edge
 * only knows that a computer asked for it, lets it enroll once with a key
 * of its own, and hands that key runner tokens until it is revoked.
 *
 * Pure rules; `registry-sandboxes.ts` keeps the records. */
import { tokenTimestampCheck } from "./cloud/policy";
import type { Op } from "./registry-core";

export const SANDBOX_DEVICE_PREFIX = "sbx-";
export const SANDBOX_ID_RE = /^sbx-[A-Za-z0-9-]{1,100}$/;

export const isSandboxDevice = (deviceId: string): boolean => deviceId.startsWith(SANDBOX_DEVICE_PREFIX);

/** The most sandboxes one person keeps. */
export const MAX_SANDBOXES = 64;

/** How long a code waits for its machine to start and enroll. */
export const ENROLL_CODE_TTL_MS = 15 * 60_000;

/** What a machine that enrolls with a code and a key of its own has on
 * record: a sandbox here, or a team's device (`team-devices.ts`). */
export interface EnrolledRecord {
  enrollHash?: string;
  codeExpiresAt?: number;
  runnerKey?: string;
  lastTokenTs?: number;
  enrolledAt?: number;
}

export interface SandboxRunner extends EnrolledRecord {
  deviceId: string;
  /** The computer that runs the machine. */
  parentDeviceId: string;
  agentId?: string;
  createdAt: number;
}

export interface SandboxView {
  readonly deviceId: string;
  readonly parentDeviceId: string;
  readonly agentId?: string;
  readonly enrolled: boolean;
  readonly createdAt: number;
  readonly enrolledAt?: number;
}

export const sandboxView = (record: SandboxRunner): SandboxView => ({
  deviceId: record.deviceId,
  parentDeviceId: record.parentDeviceId,
  ...(record.agentId !== undefined ? { agentId: record.agentId } : {}),
  enrolled: record.runnerKey !== undefined,
  createdAt: record.createdAt,
  ...(record.enrolledAt !== undefined ? { enrolledAt: record.enrolledAt } : {})
});

export interface Refusal {
  readonly ok: false;
  readonly status: number;
  readonly error: string;
  readonly message: string;
}

export type Verdict<T> = { readonly ok: true; readonly value: T } | Refusal;

const refuse = (status: number, error: string, message: string): Refusal => ({ ok: false, status, error, message });

export interface SandboxAsk {
  readonly deviceId: string;
  readonly parentDeviceId: string;
  readonly agentId?: string;
}

/** The record once a code is out for the machine. Asking again for a
 * machine that exists gives it a new code and leaves its key working, so a
 * machine rebuilt from nothing can enroll again; it stays on the computer
 * it was made on. */
export const issued = (
  before: SandboxRunner | undefined,
  count: number,
  ask: SandboxAsk,
  enrollHash: string,
  now: number
): Verdict<SandboxRunner> => {
  if (!SANDBOX_ID_RE.test(ask.deviceId)) return refuse(400, "bad_request", "Bad deviceId.");
  if (isSandboxDevice(ask.parentDeviceId) || ask.parentDeviceId.startsWith("cloud-")) {
    return refuse(400, "bad_parent", "A sandbox runs on one of your computers.");
  }
  if (before !== undefined && before.parentDeviceId !== ask.parentDeviceId) {
    return refuse(409, "other_parent", "That sandbox runs on another computer.");
  }
  if (before === undefined && count >= MAX_SANDBOXES) {
    return refuse(409, "too_many", `You can keep ${MAX_SANDBOXES} sandboxes; delete one first.`);
  }
  return {
    ok: true,
    value: {
      ...(before ?? { deviceId: ask.deviceId, parentDeviceId: ask.parentDeviceId, createdAt: now }),
      ...(ask.agentId !== undefined ? { agentId: ask.agentId } : {}),
      enrollHash,
      codeExpiresAt: now + ENROLL_CODE_TTL_MS
    }
  };
};

/** What an enrollment with `codeHash` and `publicKey` does: `enroll` takes
 * the key, `already` is the same machine asking twice. A code is good
 * once. */
export const enrollStep = (
  record: EnrolledRecord | undefined,
  codeHash: string,
  publicKey: string,
  sameHash: (a: string, b: string) => boolean,
  now: number,
  what = "sandbox"
): Verdict<"enroll" | "already"> => {
  if (record === undefined) return refuse(404, "unknown_device", `Unknown ${what}.`);
  const again = record.runnerKey === publicKey;
  if (record.enrollHash === undefined) {
    return again ? { ok: true, value: "already" } : refuse(409, "code_used", "Enrollment code already used.");
  }
  if (!sameHash(codeHash, record.enrollHash)) {
    return again ? { ok: true, value: "already" } : refuse(403, "bad_code", "Invalid enrollment code.");
  }
  if (record.codeExpiresAt !== undefined && now > record.codeExpiresAt) {
    return again ? { ok: true, value: "already" } : refuse(403, "code_expired", "Enrollment code expired.");
  }
  return { ok: true, value: "enroll" };
};

export const enrolled = <T extends EnrolledRecord>(record: T, publicKey: string, now: number): T => {
  const { enrollHash: _hash, codeExpiresAt: _expires, lastTokenTs: _ts, ...kept } = record;
  // Token claims and room admissions share this epoch. Even two key
  // changes in the same millisecond must have distinct epochs.
  const enrolledAt = Math.max(now, (record.enrolledAt ?? -1) + 1);
  return { ...kept, runnerKey: publicKey, enrolledAt } as unknown as T;
};

/** Whether a token request stamped `ts` may be answered, before its
 * signature is checked. */
export const tokenStep = (record: EnrolledRecord | undefined, ts: number, now: number, what = "sandbox"): Verdict<string> => {
  if (record?.runnerKey === undefined) return refuse(403, "revoked", `This ${what} is not enrolled.`);
  const check = tokenTimestampCheck(ts, record.lastTokenTs, now);
  if (check !== "ok") return refuse(401, check, check === "stale" ? "Timestamp outside ±120 s." : "Timestamp replayed.");
  return { ok: true, value: record.runnerKey };
};

/** What a sandbox may not write to its own `devices` row: where it runs
 * and what it is are set by the edge's record, not by the machine. */
export const sandboxRowRefusal = (record: SandboxRunner | undefined, op: Op): string | null => {
  if (op.kind !== "devices" || op.id !== record?.deviceId) return null;
  const set = op.set ?? {};
  if ("parentDeviceId" in set && set.parentDeviceId !== record.parentDeviceId) {
    return "a sandbox stays on the computer that made it";
  }
  if ("kind" in set && set.kind !== "sandbox") return "a sandbox's device row says it is one";
  return null;
};
