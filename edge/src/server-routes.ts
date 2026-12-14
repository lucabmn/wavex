/** A person's own servers, as the worker serves them. From a device that
 * is signed in the person adds one under `/servers/{org}` and is shown a
 * short code; on the server `wavex login --code` trades that code, once and
 * within minutes, for the line the server enrolls with (`/runner/claim`).
 * From then on it is a runner like any other, told apart by its `srv-` id:
 * it enrolls and fetches tokens through `/runner/*`, and its record is the
 * person's registry room's (`registry-team-devices.ts`). The code is kept
 * by the one place every server can ask without saying whose it is, the
 * user directory, and only as a hash beside the ids it stands for. */
import type { Verified } from "./auth";
import { b64urlEncode, randomCode, sha256B64url } from "./cloud/crypto";
import type { Env } from "./env";
import { json, jsonError, readJsonBody } from "./http";
import { SERVER_CODE_TTL_MS, SERVER_DEVICE_ID_RE, SERVER_DEVICE_PREFIX, newServerCode, normalServerCode } from "./servers";
import { isTeamOwner } from "./team";
import { askDevices } from "./team-devices";

type ServerEnv = Pick<Env, "REGISTRY_ROOMS" | "RUNNER_JWT_PRIVATE_KEY" | "AUTH_MODE" | "USER_DIRECTORY">;

// The directory's one object, named here as `user-directory.ts` names it:
// importing that file would pull the worker's runtime into what only routes.
const USER_DIRECTORY_DO_NAME = "users1";
const userDirectoryStub = (env: Pick<Env, "USER_DIRECTORY">) =>
  env.USER_DIRECTORY ? env.USER_DIRECTORY.get(env.USER_DIRECTORY.idFromName(USER_DIRECTORY_DO_NAME)) : undefined;

const ID_RE = /^[A-Za-z0-9_-]{1,128}$/;
const MAX_BODY = 4096;
const REVOKE_TRIES = 3;

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** What the directory keeps a code under: never the code itself. */
const codeHash = (code: string): Promise<string> => sha256B64url(`wavex-server-code\n${code}`);

const unavailable = (): Response => jsonError(503, "unavailable", "Adding a server is not available on this server.");

/** `/runner/enroll` and `/runner/token` for a person's server. The ids come
 * checked from the caller; `body` is the rest of what the server sent. */
export const serverRunnerRoute = (
  env: Pick<Env, "REGISTRY_ROOMS">,
  kind: "enroll" | "token",
  ids: { readonly orgId: string; readonly userId: string; readonly deviceId: string },
  body: Record<string, unknown>
): Promise<Response> =>
  kind === "enroll"
    ? askDevices(env, ids.orgId, ids.userId, "/team-device-enroll", { device: ids.deviceId, code: body.code, publicKey: body.publicKey })
    : askDevices(env, ids.orgId, ids.userId, "/team-device-token", { device: ids.deviceId, ts: body.ts, sig: body.sig });

/** `POST /runner/claim {code}`: the server trades the short code for its
 * enrollment. Nobody is signed in here; the code is all it has. */
export const handleServerClaim = async (request: Request, env: ServerEnv): Promise<Response> => {
  if (request.method !== "POST") return jsonError(405, "method_not_allowed", "POST only.");
  const body = await readJsonBody(request, MAX_BODY);
  const code = isObject(body) ? normalServerCode(body.code) : undefined;
  if (code === undefined) return jsonError(400, "bad_request", "A code is eight letters and digits, like ABCD-EFGH.");
  const directory = userDirectoryStub(env);
  if (!directory) return unavailable();
  const from = request.headers.get("cf-connecting-ip") ?? "unknown";
  const claimed = await directory.claimServerCode(await codeHash(code), from);
  if (claimed.limited) {
    return jsonError(429, "too_many", "Too many codes were tried from here. Wait a minute, then try again.");
  }
  const entry = claimed.entry;
  if (!entry) {
    return jsonError(404, "unknown_code", "That code isn't known, or it has run out. Ask for a new one in Wavex, under Agents, Devices.");
  }
  // The code is spent. What the server enrolls with is made now, and the
  // room keeps only its hash.
  const enroll = randomCode();
  const reply = await askDevices(env, entry.orgId, entry.userId, "/team-device-issue", {
    device: entry.deviceId,
    by: entry.userId,
    hash: await sha256B64url(enroll)
  });
  if (!reply.ok) return reply;
  const { device } = (await reply.json()) as { device: { name?: string } };
  return json({
    // The form the server reads as WAVEX_RUNNER_ENROLL.
    enroll: `${entry.orgId}.${entry.userId}.${entry.deviceId}.${enroll}`,
    deviceId: entry.deviceId,
    ...(device.name !== undefined ? { name: device.name } : {})
  });
};

/** `/servers/{org}…` for the person signed in. */
export const handleServerRoute = async (
  request: Request,
  env: ServerEnv,
  auth: Verified,
  url: URL
): Promise<Response | undefined> => {
  const parts = url.pathname.split("/").filter(Boolean);
  if (parts[0] !== "servers") return undefined;
  const orgId = parts[1];
  if (!orgId || !ID_RE.test(orgId) || parts.length > 3) return jsonError(404, "not_found", "Not found.");
  // A machine adds no machine: only the person, signed in, and to what is theirs.
  if (auth.kind !== "user" || isTeamOwner(auth.userId)) return jsonError(403, "forbidden", "Only you add and remove your servers.");
  if (auth.orgId !== orgId) return jsonError(403, "forbidden", "Wrong organization.");
  const owner = auth.userId;

  if (parts.length === 2 && request.method === "GET") return askDevices(env, orgId, owner, "/team-device-list");

  if (parts.length === 2 && request.method === "POST") {
    if (!env.RUNNER_JWT_PRIVATE_KEY && env.AUTH_MODE !== "dev") return unavailable();
    const directory = userDirectoryStub(env);
    if (!directory) return unavailable();
    const body = await readJsonBody(request, MAX_BODY);
    if (!isObject(body)) return jsonError(400, "bad_request", "Body must be a JSON object.");
    const { name } = body;
    if (name !== undefined && (typeof name !== "string" || name.length > 128)) return jsonError(400, "bad_request", "Bad name.");
    const deviceId = `${SERVER_DEVICE_PREFIX}${b64urlEncode(crypto.getRandomValues(new Uint8Array(12))).replace(/_/g, "-")}`;
    // The record is made now, so the person sees the server waiting; the
    // hash it is made with is of a code nobody holds, and the server's own
    // comes when it claims.
    const reply = await askDevices(env, orgId, owner, "/team-device-issue", {
      device: deviceId,
      ...(name !== undefined ? { name } : {}),
      by: owner,
      hash: await sha256B64url(randomCode())
    });
    if (!reply.ok) return reply;
    const { device } = (await reply.json()) as { device: Record<string, unknown> };
    const code = newServerCode();
    const expiresAt = Date.now() + SERVER_CODE_TTL_MS;
    await directory.keepServerCode(await codeHash(normalServerCode(code)!), { orgId, userId: owner, deviceId }, expiresAt);
    return json({ ...device, code, expiresAt });
  }

  if (parts.length === 3 && request.method === "DELETE") {
    const deviceId = parts[2]!;
    if (!SERVER_DEVICE_ID_RE.test(deviceId)) return jsonError(400, "bad_request", "Bad deviceId.");
    // A code still out for it stands for nothing once its record is gone.
    await userDirectoryStub(env)?.dropServerCodes(owner, deviceId);
    let reply = await askDevices(env, orgId, owner, "/team-device-revoke", { device: deviceId });
    for (let attempt = 1; attempt < REVOKE_TRIES && reply.ok; attempt++) {
      const { pending } = (await reply.clone().json()) as { pending?: number };
      if (!pending) break;
      reply = await askDevices(env, orgId, owner, "/team-device-revoke", { device: deviceId });
    }
    return reply;
  }

  return jsonError(405, "method_not_allowed", "Method not allowed.");
};
