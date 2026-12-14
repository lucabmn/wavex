import type { Env } from "./env";
import { TEAM_ROLE_KEPT_MS, type TeamRole } from "./team";
import { listOrgs } from "./workos";

const ROLE_TTL_MS = TEAM_ROLE_KEPT_MS;
const MAX_ROLES = 10_000;
const roles = new Map<string, { readonly until: number; readonly role: TeamRole }>();

type RoleEnv = Pick<Env, "WORKOS_API_KEY" | "AUTH_MODE" | "TEAM_DEV_ADMINS">;

/** What the caller is in the team, asked of WorkOS: a token says which
 * organization it is for, never what its holder is there. Kept a minute. A
 * failure reads as a plain member, which grants no more than the token
 * already did. */
export const teamRole = async (env: RoleEnv, orgId: string, userId: string, now = Date.now()): Promise<TeamRole> =>
  (await askedRole(env, orgId, userId, now)) ?? "member";

/** What a person is in the team where no token of theirs is at hand to
 * vouch for them: a team's device asking in a member's name. A failure is
 * said as one (`undefined`), never read as their still being there. */
export const teamRoleUnvouched = (env: RoleEnv, orgId: string, userId: string, now = Date.now()): Promise<TeamRole | undefined> =>
  askedRole(env, orgId, userId, now);

const askedRole = async (env: RoleEnv, orgId: string, userId: string, now: number): Promise<TeamRole | undefined> => {
  if (!env.WORKOS_API_KEY) {
    if (env.AUTH_MODE !== "dev") return undefined;
    const admins = (env.TEAM_DEV_ADMINS ?? "").split(",").map((id) => id.trim());
    return admins.includes(userId) ? "admin" : "member";
  }
  const key = `${orgId}/${userId}`;
  const kept = roles.get(key);
  if (kept !== undefined && kept.until > now) return kept.role;
  let role: TeamRole;
  try {
    const membership = (await listOrgs(env.WORKOS_API_KEY, userId)).find((m) => m.organizationId === orgId);
    role = membership === undefined ? "none" : membership.role === "admin" ? "admin" : "member";
  } catch (e) {
    console.warn("team: couldn't ask what the caller is in the team", String(e));
    return undefined;
  }
  if (roles.size >= MAX_ROLES) roles.clear();
  roles.set(key, { until: now + ROLE_TTL_MS, role });
  return role;
};

/** Has the next request ask again: for a person whose place in the team
 * was just changed here. Another isolate keeps what it heard for its
 * minute. */
export const forgetTeamRole = (orgId: string, userId: string): void => {
  roles.delete(`${orgId}/${userId}`);
};
