/** A team's own devices, as the worker serves them: an admin adds one,
 * lists them and removes one under `/team/{org}/devices`, and the device
 * itself enrolls and fetches tokens through the public `/runner/*` routes
 * every machine uses, told apart by its `tdev-` id. The records are the
 * team's registry room's (`registry-team-devices.ts`). */
import { randomCode, sha256B64url } from "./cloud/crypto";
import { AUTH_USER_HEADER, MEMBER_HEADER, type Env } from "./env";
import { json, jsonError, readJsonBody } from "./http";
import { memberKeeps, type MemberKeeps } from "./member-access";
import { TEAM_DEVICE_ID_RE, teamOwner } from "./team";
import { DEVICE_ASK_PATH, MAX_ASK_BODY_BYTES, isAskRefusal, parseAsk } from "./team-device-ask";

type TeamDeviceEnv = Pick<Env, "REGISTRY_ROOMS" | "RUNNER_JWT_PRIVATE_KEY" | "AUTH_MODE">;

const MAX_BODY = 4096;
const REVOKE_TRIES = 3;

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** Asks `owner`'s registry room about the devices it lets in by their own
 * key: a team's devices, or a person's servers (`server-routes.ts`). */
export const askDevices = async (
  env: Pick<Env, "REGISTRY_ROOMS">,
  orgId: string,
  owner: string,
  path: string,
  body?: Record<string, unknown>
): Promise<Response> => {
  const room = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${orgId}/${owner}`));
  try {
    return await room.fetch(
      new Request(`https://registry${path}`, {
        method: body === undefined ? "GET" : "POST",
        headers: { [AUTH_USER_HEADER]: owner, "content-type": "application/json" },
        ...(body === undefined ? {} : { body: JSON.stringify({ ...body, org: orgId }) })
      })
    );
  } catch (e) {
    console.warn("enrolled devices: registry unavailable", String(e));
    return jsonError(503, "unavailable", "These devices are temporarily unavailable; try again.");
  }
};

const ask = (env: TeamDeviceEnv, orgId: string, path: string, body?: Record<string, unknown>): Promise<Response> =>
  askDevices(env, orgId, teamOwner(orgId), path, body);

/** `/runner/enroll` and `/runner/token` for a team's device. The ids come
 * checked from the caller; `body` is the rest of what the device sent. */
export const teamDeviceRunnerRoute = (
  env: TeamDeviceEnv,
  kind: "enroll" | "token",
  ids: { readonly orgId: string; readonly deviceId: string },
  body: Record<string, unknown>
): Promise<Response> =>
  kind === "enroll"
    ? ask(env, ids.orgId, "/team-device-enroll", { device: ids.deviceId, code: body.code, publicKey: body.publicKey })
    : ask(env, ids.orgId, "/team-device-token", { device: ids.deviceId, ts: body.ts, sig: body.sig });

/** `POST /team/{org}/devices/{device}/rpc`: what one of the team's devices
 * offers, asked by who sets an agent up on it (team-device-ask.ts). An
 * admin asks any device of the team's, and who keeps an agent asks the
 * device it lives or runs on: the same devices whose rows they read in the
 * team's registry. Both are asked for each call: what a person is in the
 * team by the caller (team-role.ts), what they keep here. One who may not
 * ask is told the same whether the device is there or not. */
export const askTeamDevice = async (
  request: Request,
  env: Pick<Env, "REGISTRY_ROOMS" | "DEVICE_ROOMS">,
  orgId: string,
  asker: string,
  admin: boolean,
  deviceId: string
): Promise<Response> => {
  let device: MemberKeeps["device"];
  if (TEAM_DEVICE_ID_RE.test(deviceId)) {
    try {
      const access = await memberKeeps(env, orgId, asker, deviceId);
      if (access.left) return jsonError(403, "left_team", "You are no longer in this team.");
      device = access.device;
    } catch (e) {
      console.warn("team device: registry unavailable", String(e));
      return jsonError(503, "unavailable", "Couldn't check what you reach in this team; retry.");
    }
  }
  if (!admin && device?.keeps !== true) {
    return jsonError(403, "forbidden", "Only an admin, or who keeps an agent on this device, asks what it offers.");
  }
  if (device?.known !== true) return jsonError(404, "not_found", "No such device in this team.");
  const ask = parseAsk(await readJsonBody(request, MAX_ASK_BODY_BYTES));
  if (isAskRefusal(ask)) return jsonError(ask.status, ask.error, ask.message);
  // The device's room is the team's. It is told who asks by the worker
  // alone: nothing the asker sent goes there but the one call.
  const room = env.DEVICE_ROOMS.get(env.DEVICE_ROOMS.idFromName(`d2/${deviceId}`));
  try {
    return await room.fetch(
      new Request(`https://device${DEVICE_ASK_PATH}`, {
        method: "POST",
        headers: { [AUTH_USER_HEADER]: teamOwner(orgId), [MEMBER_HEADER]: asker, "content-type": "application/json" },
        body: JSON.stringify({ method: ask.method, params: ask.params })
      })
    );
  } catch (e) {
    console.warn("team device: room unavailable", String(e));
    return jsonError(503, "unavailable", "Couldn't reach this device's room; retry.");
  }
};

/** `/team/{org}/devices…` for an admin of the team; `rest` is the path
 * after `devices`. The caller has checked who asks. */
export const handleTeamDevices = async (
  request: Request,
  env: TeamDeviceEnv,
  orgId: string,
  admin: string,
  rest: readonly string[]
): Promise<Response> => {
  // A different worker may have heard about a departure first.
  try {
    if ((await memberKeeps(env, orgId, admin)).left) return jsonError(403, "left_team", "You are no longer in this team.");
  } catch {
    return jsonError(503, "unavailable", "Couldn't check what you reach in this team; retry.");
  }
  if (rest.length === 0 && request.method === "GET") return ask(env, orgId, "/team-device-list");

  if (rest.length === 0 && request.method === "POST") {
    if (!env.RUNNER_JWT_PRIVATE_KEY && env.AUTH_MODE !== "dev") {
      return jsonError(503, "unavailable", "Team devices are not available on this server.");
    }
    const body = await readJsonBody(request, MAX_BODY);
    if (!isObject(body)) return jsonError(400, "bad_request", "Body must be a JSON object.");
    const { deviceId, name } = body;
    if (typeof deviceId !== "string" || !TEAM_DEVICE_ID_RE.test(deviceId)) return jsonError(400, "bad_request", "Bad deviceId.");
    if (name !== undefined && (typeof name !== "string" || name.length > 128)) return jsonError(400, "bad_request", "Bad name.");
    const code = randomCode();
    const reply = await ask(env, orgId, "/team-device-issue", {
      device: deviceId,
      ...(name !== undefined ? { name } : {}),
      by: admin,
      hash: await sha256B64url(code)
    });
    if (!reply.ok) return reply;
    const { device, expiresAt } = (await reply.json()) as { device: Record<string, unknown>; expiresAt: number };
    // The form the device reads from WAVEX_RUNNER_ENROLL.
    return json({ ...device, enroll: `${orgId}.${teamOwner(orgId)}.${deviceId}.${code}`, expiresAt });
  }

  if (rest.length === 1 && request.method === "DELETE") {
    const deviceId = rest[0]!;
    if (!TEAM_DEVICE_ID_RE.test(deviceId)) return jsonError(400, "bad_request", "Bad deviceId.");
    let reply = await ask(env, orgId, "/team-device-revoke", { device: deviceId });
    for (let attempt = 1; attempt < REVOKE_TRIES && reply.ok; attempt++) {
      const { pending } = (await reply.clone().json()) as { pending?: number };
      if (!pending) break;
      reply = await ask(env, orgId, "/team-device-revoke", { device: deviceId });
    }
    return reply;
  }

  return jsonError(404, "not_found", "Not found.");
};
