/** Routes for sandbox machines (`runner-authority.ts`): a person's device
 * asks for one, lists them and removes them; the machine itself enrolls
 * and fetches tokens through the public `/runner/*` routes a Cloud machine
 * uses, told apart by its `sbx-` id. */
import type { Verified } from "./auth";
import { randomCode, sha256B64url } from "./cloud/crypto";
import { AUTH_USER_HEADER, type Env } from "./env";
import { json, jsonError, readJsonBody } from "./http";
import { SANDBOX_ID_RE, isSandboxDevice } from "./runner-authority";
import { isEnrolledDevice } from "./servers";

type SandboxEnv = Pick<Env, "REGISTRY_ROOMS" | "RUNNER_JWT_PRIVATE_KEY" | "AUTH_MODE">;

const ID_RE = /^[A-Za-z0-9_-]{1,128}$/;
const MAX_BODY = 4096;
const REVOKE_TRIES = 3;

/** What a machine reports to the Cloud account that runs it. A sandbox has
 * none: its computer keeps it, so these are taken and dropped. Nor has a
 * team's own device, which nobody starts, stops or bills. */
const CLOUD_REPORTS = new Set(["/runner/heartbeat", "/runner/wake-stage", "/runner/models", "/runner/usage", "/runner/wake-timing"]);

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const ask = async (env: SandboxEnv, orgId: string, userId: string, path: string, body?: Record<string, unknown>): Promise<Response> => {
  const room = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${orgId}/${userId}`));
  try {
    return await room.fetch(
      new Request(`https://registry${path}`, {
        method: body === undefined ? "GET" : "POST",
        headers: { [AUTH_USER_HEADER]: userId, "content-type": "application/json" },
        ...(body === undefined ? {} : { body: JSON.stringify({ ...body, org: orgId }) })
      })
    );
  } catch (e) {
    console.warn("sandbox: registry unavailable", String(e));
    return jsonError(503, "unavailable", "Sandboxes are temporarily unavailable; try again.");
  }
};

/** `/runner/enroll` and `/runner/token` for a sandbox. The ids come checked
 * from the caller; `body` is the rest of what the machine sent. */
export const sandboxRunnerRoute = (
  env: SandboxEnv,
  kind: "enroll" | "token",
  ids: { readonly orgId: string; readonly userId: string; readonly deviceId: string },
  body: Record<string, unknown>
): Promise<Response> => {
  const { orgId, userId, deviceId } = ids;
  return kind === "enroll"
    ? ask(env, orgId, userId, "/sandbox-enroll", { device: deviceId, code: body.code, publicKey: body.publicKey })
    : ask(env, orgId, userId, "/sandbox-token", { device: deviceId, ts: body.ts, sig: body.sig });
};

export const handleSandboxRoute = async (
  request: Request,
  env: SandboxEnv,
  auth: Verified,
  url: URL
): Promise<Response | undefined> => {
  if (
    auth.kind === "runner" &&
    auth.deviceId &&
    (isSandboxDevice(auth.deviceId) || isEnrolledDevice(auth.deviceId)) &&
    url.pathname.startsWith("/runner/")
  ) {
    if (!CLOUD_REPORTS.has(url.pathname)) return jsonError(404, "not_found", "Not found.");
    if (request.method !== "POST") return jsonError(405, "method_not_allowed", "POST only.");
    return json({ ok: true });
  }

  const parts = url.pathname.split("/").filter(Boolean);
  if (parts[0] !== "sandboxes") return undefined;
  const orgId = parts[1];
  if (!orgId || !ID_RE.test(orgId) || parts.length > 3) return jsonError(404, "not_found", "Not found.");
  if (auth.kind !== "user") return jsonError(403, "forbidden", "Only you make and remove sandboxes.");
  if (auth.orgId !== orgId) return jsonError(403, "forbidden", "Wrong organization.");

  if (parts.length === 2 && request.method === "GET") return ask(env, orgId, auth.userId, "/sandbox-list");

  if (parts.length === 2 && request.method === "POST") {
    if (!env.RUNNER_JWT_PRIVATE_KEY && env.AUTH_MODE !== "dev") {
      return jsonError(503, "unavailable", "Sandboxes are not available on this server.");
    }
    const body = await readJsonBody(request, MAX_BODY);
    if (!isObject(body)) return jsonError(400, "bad_request", "Body must be a JSON object.");
    const { deviceId, parentDeviceId, agentId } = body;
    if (typeof deviceId !== "string" || !SANDBOX_ID_RE.test(deviceId)) return jsonError(400, "bad_request", "Bad deviceId.");
    if (typeof parentDeviceId !== "string" || !ID_RE.test(parentDeviceId)) {
      return jsonError(400, "bad_request", "Bad parentDeviceId.");
    }
    if (agentId !== undefined && (typeof agentId !== "string" || !ID_RE.test(agentId))) {
      return jsonError(400, "bad_request", "Bad agentId.");
    }
    const code = randomCode();
    const reply = await ask(env, orgId, auth.userId, "/sandbox-issue", {
      device: deviceId,
      parent: parentDeviceId,
      ...(agentId !== undefined ? { agent: agentId } : {}),
      hash: await sha256B64url(code)
    });
    if (!reply.ok) return reply;
    const { sandbox, expiresAt } = (await reply.json()) as { sandbox: Record<string, unknown>; expiresAt: number };
    // The form the machine reads from WAVEX_RUNNER_ENROLL.
    return json({ ...sandbox, enroll: `${orgId}.${auth.userId}.${deviceId}.${code}`, expiresAt });
  }

  if (parts.length === 3 && request.method === "DELETE") {
    const deviceId = parts[2]!;
    if (!SANDBOX_ID_RE.test(deviceId)) return jsonError(400, "bad_request", "Bad deviceId.");
    let reply = await ask(env, orgId, auth.userId, "/sandbox-revoke", { device: deviceId });
    for (let attempt = 1; attempt < REVOKE_TRIES && reply.ok; attempt++) {
      const { pending } = (await reply.clone().json()) as { pending?: number };
      if (!pending) break;
      reply = await ask(env, orgId, auth.userId, "/sandbox-revoke", { device: deviceId });
    }
    return reply;
  }

  return jsonError(405, "method_not_allowed", "Method not allowed.");
};
