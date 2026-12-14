/** Integrations in a team: an agent of the team's reads a member's connected
 * accounts in that member's own chat with it, as that member, and changes
 * nothing there.
 *
 *   GET    /integrations/{org}/consents              the agents the member lets read
 *   PUT    /integrations/{org}/consents/{agent}      the member says yes for one
 *   DELETE /integrations/{org}/consents/{agent}      and takes it back
 *
 * A yes is for the apps the agent may reach when it is said, and is answered
 * with them (`apps`); a body of `{apps: [...]}` holds it to the ones the
 * member was shown. An app the agent is given later waits for a new yes:
 * until then the device is refused that app alone (`no_consent` with
 * `consent: "app"`; with no yes for the agent at all, `consent: "none"`).
 *
 * The team's device runs the agent and asks for a chat (`routes.ts`,
 * `/integrations/{org}/chat/{chat}`). It says which chat and nothing else:
 * who the member is, and whether they may be read, the edge finds out
 * itself, every time, so what a member took back holds at the next call. */
import type { Verified } from "../auth";
import type { Env } from "../env";
import { json, jsonError } from "../http";
import { memberConsents, memberLastAskedIn, memberTurn } from "../member-access";
import { AGENT_ID_RE, namedApps } from "../registry-consents";
import { isMemberId, isTeamDevice, teamOwner } from "../team";
import { teamRole, teamRoleUnvouched } from "../team-role";

export type TeamEnv = Pick<Env, "REGISTRY_ROOMS" | "CHAT_ROOMS" | "WORKOS_API_KEY" | "AUTH_MODE" | "TEAM_DEV_ADMINS">;

/** How long after a member's last message in a chat the team's agent may
 * read their accounts there: the length a turn that message started may
 * run to. A turn that outlasts it reads again once the member writes. A
 * message is a row the member's own client marked as one when it sent it
 * (chat-authors.ts), in the chat they opened: not what their client writes
 * as it opens a chat or keeps it in step, not that they are there or how
 * far they have read, not stopping a turn or answering what the agent
 * asked, and nothing the team's device writes. */
export const MEMBER_TURN_WINDOW_MS = 30 * 60_000;

const unavailable = (): Response => jsonError(503, "unavailable", "Couldn't check whose chat this is; try again.");

/** Which yes a `no_consent` refusal waits for, as the device reads it
 * (`consent`): one for the agent, which the member never gave or took back
 * (`none`), or one for this app, which the agent was given after their yes
 * (`app`). The message says the same for a person. */
export type MissingConsent = "none" | "app";

export const noConsent = (consent: MissingConsent, message: string): Response =>
  json({ error: "no_consent", message, consent }, 403);

/** The member a team's device may read for in `chatId`, the integrations
 * the chat's agent may reach, and of those the ones the member's yes was
 * not given for (`asks`); or why not. */
export type TeamTurn =
  | { readonly refused: Response }
  | { readonly refused?: undefined; readonly member: string; readonly integrations: readonly string[]; readonly asks: readonly string[] };

const MAX_CONSENT_BODY = 16 * 1024;

/** The apps a yes names in its body: none where it has no body or names
 * none, and `null` where what it sent is no list of apps. */
const namedInYes = async (request: Request): Promise<string[] | undefined | null> => {
  let sent: string;
  try {
    sent = await request.text();
  } catch {
    return null;
  }
  if (sent.trim() === "") return undefined;
  if (sent.length > MAX_CONSENT_BODY) return null;
  let body: unknown;
  try {
    body = JSON.parse(sent);
  } catch {
    return null;
  }
  if (typeof body !== "object" || body === null || Array.isArray(body)) return null;
  if (!Object.hasOwn(body, "apps")) return Object.keys(body).length === 0 ? undefined : null;
  return namedApps((body as { apps: unknown }).apps) ?? null;
};

export const teamTurnGate = async (env: TeamEnv, auth: Verified, orgId: string, chatId: string, now = Date.now()): Promise<TeamTurn> => {
  const device = auth.deviceId ?? "";
  if (auth.kind !== "runner" || auth.orgId !== orgId || auth.userId !== teamOwner(orgId) || !isTeamDevice(device)) {
    return { refused: jsonError(403, "forbidden", "Only a team's own device asks for a member's chat.") };
  }
  let turn: Awaited<ReturnType<typeof memberTurn>>;
  try {
    turn = await memberTurn(env, orgId, device, chatId);
  } catch (e) {
    console.warn("integrations: team registry unavailable", String(e));
    return { refused: unavailable() };
  }
  // One answer for every chat that isn't a member's on this device, so a
  // device learns nothing of another's chats or another team's.
  if (!turn.ok) return { refused: jsonError(403, "not_host", "This device doesn't host that chat for a member of the team.") };
  const role = await teamRoleUnvouched(env, orgId, turn.member, now);
  if (role === undefined) return { refused: unavailable() };
  if (role === "none" || !turn.uses) {
    return { refused: jsonError(403, "no_right", "The chat's member may no longer use this agent.") };
  }
  if (!turn.consents) {
    return { refused: noConsent("none", "The chat's member hasn't let this agent read their connected accounts.") };
  }
  let asked: number | undefined;
  try {
    asked = await memberLastAskedIn(env, orgId, chatId, turn.member);
  } catch (e) {
    console.warn("integrations: chat room unavailable", String(e));
    return { refused: unavailable() };
  }
  if (asked === undefined || now - asked > MEMBER_TURN_WINDOW_MS) {
    return { refused: jsonError(403, "no_recent_message", "The chat's member hasn't sent a message here recently; their accounts are read only while they are asking.") };
  }
  // Their yes is for the apps it was given for: one the agent got since waits.
  const consented = Array.isArray(turn.consented) ? turn.consented : [];
  return { member: turn.member, integrations: turn.integrations, asks: turn.integrations.filter((app) => !consented.includes(app)) };
};

/** A member's own word on which of the team's agents may read their
 * connected accounts. `rest` is the path after `consents`. */
export const handleConsents = async (request: Request, env: TeamEnv, auth: Verified, orgId: string, rest: readonly string[]): Promise<Response> => {
  if (auth.kind !== "user") return jsonError(403, "forbidden", "Only the member themselves says what an agent may read of theirs.");
  if (auth.orgId !== orgId) return jsonError(403, "forbidden", "Wrong organization.");
  if (!isMemberId(auth.userId)) return jsonError(403, "forbidden", "This account can't be a team's member.");
  if ((await teamRole(env, orgId, auth.userId)) === "none") return jsonError(403, "forbidden", "You are no longer in this team.");
  const agentId = rest[0];
  if (rest.length > 1 || (agentId !== undefined && !AGENT_ID_RE.test(agentId))) return jsonError(404, "not_found", "Not found.");
  const method = agentId === undefined ? (request.method === "GET" ? "GET" : undefined) : request.method === "PUT" || request.method === "DELETE" ? request.method : undefined;
  if (method === undefined) return jsonError(405, "method_not_allowed", agentId === undefined ? "GET only." : "PUT or DELETE only.");
  const named = method === "PUT" ? await namedInYes(request) : undefined;
  if (named === null) return jsonError(400, "bad_request", "apps must be a list of app ids.");
  let reply: Response;
  try {
    reply = await memberConsents(env, orgId, auth.userId, method, agentId, named);
    if (!reply.ok) throw new Error(`registry ${reply.status}`);
  } catch (e) {
    console.warn("integrations: team registry unavailable", String(e));
    return jsonError(503, "unavailable", "Couldn't reach the team's registry; try again.");
  }
  if (method !== "PUT") return reply;
  const given = (await reply.json()) as { ok: boolean; why?: string; agentId?: string; at?: number; apps?: string[] };
  if (given.ok) return json({ agentId: given.agentId, at: given.at, apps: given.apps ?? [] });
  return given.why === "no_right"
    ? jsonError(403, "no_right", "You may see this agent, not use it.")
    : jsonError(404, "not_found", "No such agent in this team.");
};
