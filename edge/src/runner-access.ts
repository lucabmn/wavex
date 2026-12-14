import type { Verified } from "./auth";
import { AUTH_USER_HEADER, type Env } from "./env";
import { json } from "./http";
import { cloudAccountName, isCloudAgentDevice, isProjectDevice } from "./cloud/policy";
import { isSandboxDevice } from "./runner-authority";
import { isEnrolledDevice } from "./servers";

// Device ids survive an explicit fresh start. Bind each signed token to
// its enrollment, including routes that never enter a chat or device room.
export const runnerEnrollmentGate = async (
  env: Pick<Env, "CLOUD_ACCOUNTS" | "REGISTRY_ROOMS" | "AUTH_MODE">, auth: Verified
): Promise<Response | undefined> => {
  const { deviceId, orgId, userId } = auth;
  if (auth.kind !== "runner" || !deviceId) return;
  if (isSandboxDevice(deviceId) || isEnrolledDevice(deviceId)) {
    // Name-only development tokens have no enrollment claim.
    if (auth.enrolledAt === undefined && env.AUTH_MODE === "dev") return;
    if (!orgId || auth.enrolledAt === undefined) return json({ error: "revoked" }, 403);
    try {
      const room = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${orgId}/${userId}`));
      const reply = await room.fetch(`https://registry/runner-active?device=${encodeURIComponent(deviceId)}&at=${auth.enrolledAt}`, {
        headers: { [AUTH_USER_HEADER]: userId }
      });
      if (reply.status === 204) return;
      if (reply.status === 403) return json({ error: "revoked" }, 403);
    } catch {
      // Retry an unavailable registry without accepting the token.
    }
    return json({ error: "unavailable" }, 503);
  }
  if (!isCloudAgentDevice(deviceId) && !isProjectDevice(deviceId)) return json({ error: "revoked" }, 403);
  if (isProjectDevice(deviceId) && env.AUTH_MODE === "dev" && !auth.accountDeviceId && auth.enrolledAt === undefined) return;
  const ns = env.CLOUD_ACCOUNTS;
  try {
    if (orgId && ns) {
      const account = ns.get(ns.idFromName(cloudAccountName(orgId, userId)));
      if (await account.cloudRunnerActive({ orgId, userId }, deviceId, auth.enrolledAt)) return;
    }
  } catch {
    return json({ error: "unavailable" }, 503);
  }
  return json({ error: "revoked", message: "This Cloud device is not enrolled." }, 403);
};

export const gatedChat = (chatId: string): string => chatId.split("--sub--", 1)[0] || chatId;

export type RunnerAdmission = { readonly refused: Response } | { readonly refused?: undefined; readonly epoch?: number };

const ADMITTED: RunnerAdmission = {};

const admit = async (
  env: Pick<Env, "REGISTRY_ROOMS">,
  auth: Verified,
  ask: { chat: string } | { target: string },
  refusal: () => Response
): Promise<RunnerAdmission> => {
  if (!auth.orgId || !auth.deviceId) return { refused: refusal() };
  const [param, value] = "chat" in ask ? ["chat", ask.chat] : ["target", ask.target];

  const room = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${auth.orgId}/${auth.userId}`));
  let answer: { ok?: unknown; epoch?: unknown };
  try {
    const query = `device=${encodeURIComponent(auth.deviceId)}&${param}=${encodeURIComponent(value)}`;
    const reply = await room.fetch(`https://registry/runner-admit?${query}`, {
      headers: { [AUTH_USER_HEADER]: auth.userId }
    });
    if (!reply.ok) throw new Error(`registry ${reply.status}`);
    answer = (await reply.json()) as typeof answer;
  } catch (e) {
    console.warn("runner gate: registry unavailable", String(e));
    return {
      refused: json(
        {
          error: "unavailable",
          message: "Couldn't check what this Cloud chat reaches; retry."
        },
        503
      )
    };
  }
  if (answer.ok !== true) return { refused: refusal() };
  // Never reuse an earlier admission. A host or its delegation can change,
  // and a blob has no room in which to reject a stale epoch.
  return typeof answer.epoch === "number" && Number.isSafeInteger(answer.epoch) && answer.epoch >= 0
    ? { epoch: answer.epoch } : { refused: refusal() };
};

export const runnerChatGate = (
  env: Pick<Env, "REGISTRY_ROOMS">,
  auth: Verified,
  chatId: string
): Promise<RunnerAdmission> | RunnerAdmission => {
  if (auth.kind !== "runner") return ADMITTED;
  const refusal = () =>
    json(
      {
        error: "not_host",
        message: "This Cloud chat doesn't reach that chat."
      },
      403
    );
  // Track the actual sub-room for revocation. The registry checks its parent.
  return admit(env, auth, { chat: chatId }, refusal);
};

export const runnerDeviceGate = (
  env: Pick<Env, "REGISTRY_ROOMS">,
  auth: Verified,
  deviceId: string
): Promise<RunnerAdmission> | RunnerAdmission => {
  if (auth.kind !== "runner") return ADMITTED;
  const refusal = () =>
    json(
      {
        error: "forbidden",
        message: "This Cloud chat doesn't reach that device."
      },
      403
    );
  return admit(env, auth, { target: deviceId }, refusal);
};
