import { createRemoteJWKSet, jwtVerify } from "jose";
import type { Env } from "./env";
import { claimsRunnerIssuer, parseDevRunnerBearer, verifyRunnerJwt, type RunnerIdentity } from "./runner-token";
import { TEAM_DEVICE_ID_RE, isTeamOwner, teamOwner } from "./team";

export interface Verified {
  readonly userId: string;
  readonly sessionId?: string;
  readonly orgId?: string;
  readonly kind: "user" | "runner";
  readonly deviceId?: string;
  readonly accountDeviceId?: string;
  readonly enrolledAt?: number;
}

const jwksCache = new Map<string, ReturnType<typeof createRemoteJWKSet>>();

const getJwks = (url: string) => {
  let jwks = jwksCache.get(url);
  if (!jwks) {
    jwks = createRemoteJWKSet(new URL(url));
    jwksCache.set(url, jwks);
  }
  return jwks;
};

export const bearerFromRequest = (request: Request): string | undefined => {
  const header = request.headers.get("authorization");
  if (header?.toLowerCase().startsWith("bearer ")) return header.slice(7).trim();
  const url = new URL(request.url);
  return url.searchParams.get("token") ?? undefined;
};

/** A machine signs in as a team only as one of that team's own devices,
 * which its registry room keeps (`registry-team-devices.ts`): the one kind
 * of token the edge signs in a team's name. A token that is only a name
 * (`AUTH_MODE=dev`) is held to the same, or it would name a machine in a
 * team that no enrollment made and no admin can remove. */
const runnerOf = (runner: RunnerIdentity | undefined): Verified | undefined => {
  if (runner === undefined) return undefined;
  if (isTeamOwner(runner.userId) && (runner.userId !== teamOwner(runner.orgId) || !TEAM_DEVICE_ID_RE.test(runner.deviceId))) {
    return undefined;
  }
  return { ...runner, kind: "runner" };
};

export const verifyToken = async (env: Env, token: string): Promise<Verified | undefined> => {
  if (!token) return undefined;
  if (env.RUNNER_JWT_PUBLIC_KEY && claimsRunnerIssuer(token)) {
    return runnerOf(await verifyRunnerJwt(env.RUNNER_JWT_PUBLIC_KEY, token));
  }
  if (env.AUTH_MODE === "dev") {
    if (token.startsWith("runner:")) return runnerOf(parseDevRunnerBearer(token));
    const at = token.indexOf("@");
    const userId = at > 0 ? token.slice(0, at) : token;
    // A team's id is its rooms' owner: no person signs in as one.
    if (isTeamOwner(userId)) return undefined;
    if (at > 0) return { userId, orgId: token.slice(at + 1), kind: "user" };
    return { userId, kind: "user" };
  }
  const issuer =
    env.WORKOS_ISSUER ?? `https://api.workos.com/user_management/${env.WORKOS_CLIENT_ID}`;
  const jwksUrl = env.WORKOS_JWKS_URL ?? `https://api.workos.com/sso/jwks/${env.WORKOS_CLIENT_ID}`;
  try {
    const { payload } = await jwtVerify(token, getJwks(jwksUrl), { issuer });
    if (typeof payload.sub !== "string" || payload.sub.length === 0 || isTeamOwner(payload.sub)) return undefined;
    return {
      userId: payload.sub,
      sessionId: typeof payload.sid === "string" ? payload.sid : undefined,
      orgId: typeof payload.org_id === "string" ? payload.org_id : undefined,
      kind: "user"
    };
  } catch {
    return undefined;
  }
};

export const authenticate = async (env: Env, request: Request): Promise<Verified | undefined> => {
  const token = bearerFromRequest(request);
  if (!token) return undefined;
  return verifyToken(env, token);
};
