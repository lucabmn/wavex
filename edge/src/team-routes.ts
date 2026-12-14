import type { Verified } from "./auth";
import { handleAttachmentBlob, handleToolSidecarBlob } from "./attachment-blobs";
import { chatRoute } from "./chat-route";
import {
  AUTH_USER_HEADER,
  CALLER_DEVICE_HEADER,
  MEMBER_HEADER,
  MEMBER_NAME_HEADER,
  MEMBER_ROLE_HEADER,
  ROOM_KIND_HEADER,
  RUNNER_ACCOUNT_HEADER,
  RUNNER_DEVICE_HEADER,
  RUNNER_EPOCH_HEADER,
  type Env
} from "./env";
import { json } from "./http";
import { memberChatGate, type MemberDoes } from "./member-access";
import { memberName } from "./member-name";
import { isMemberId, teamOwner, type TeamRole } from "./team";
import { askTeamDevice, handleTeamDevices } from "./team-devices";
import { teamRole } from "./team-role";

/** The routes a member reaches their team by, all under `/team/{org}`:
 * the team's registry as they may read it, their own chats with its
 * agents, and those chats' blobs. A team's rooms belong to the team
 * (team.ts), so each request goes on in the team's name with the member's
 * beside it, and the room decides what a member may do there. An admin
 * also adds and removes the team's own devices here (team-devices.ts), and
 * asks one what it offers, as does who keeps an agent on it
 * (team-device-ask.ts). Nothing else of the team's is under here: not its
 * devices' rooms, its vault, its Cloud machines or its integrations. */

const ID_RE = /^[A-Za-z0-9_-]{1,128}$/;
const PART_RE = /^[A-Za-z0-9._:#~-]{1,200}$/;
const MAX_TOOL_BLOB_BYTES = 1024 * 1024;

/** What a member does in a chat of theirs: read it, and write to it. The
 * rest of a chat's room is its host's to keep. */
const CHAT_ROUTES: Record<string, readonly string[]> = {
  checkpoint: ["GET"],
  rows: ["GET", "POST"],
  tail: ["GET"],
  diff: ["GET"],
  stats: ["GET"]
};

const safeDecode = (segment: string): string | undefined => {
  try {
    return decodeURIComponent(segment);
  } catch {
    return undefined;
  }
};

const notFound = (): Response => json({ error: "not_found" }, 404);

/** Whether a request only reads: all that is left of a chat whose agent
 * was put away, and all a member does in a chat started from theirs
 * (member-access.ts). */
const reads = (request: Request): boolean => request.method === "GET" || request.method === "HEAD";

const does = (request: Request): MemberDoes => (reads(request) ? "reads" : "writes");

const forbidden = (message: string): Response => json({ error: "forbidden", message }, 403);

const toRegistry = async (
  env: Pick<Env, "REGISTRY_ROOMS" | "USER_DIRECTORY">,
  request: Request,
  orgId: string,
  member: string,
  path: string,
  search: string,
  role: TeamRole
): Promise<Response> => {
  const owner = teamOwner(orgId);
  const url = new URL(request.url);
  url.pathname = path;
  url.search = search;
  const headers = new Headers(request.headers);
  for (const name of [
    ROOM_KIND_HEADER,
    RUNNER_DEVICE_HEADER,
    RUNNER_ACCOUNT_HEADER,
    RUNNER_EPOCH_HEADER,
    CALLER_DEVICE_HEADER,
    MEMBER_ROLE_HEADER,
    MEMBER_NAME_HEADER
  ]) {
    headers.delete(name);
  }
  headers.set(AUTH_USER_HEADER, owner);
  headers.set(MEMBER_HEADER, member);
  headers.set(MEMBER_ROLE_HEADER, role);
  // The room writes what a member is called on a chat they start, so only
  // where they may write is it looked up: the edge's word, never theirs.
  const called = path === "/rows" ? undefined : await memberName(env, member);
  if (called !== undefined) headers.set(MEMBER_NAME_HEADER, encodeURIComponent(called));
  const room = env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${orgId}/${owner}`));
  return room.fetch(new Request(url.toString(), { method: request.method, body: request.body, headers }));
};

export const handleTeamRoute = async (request: Request, env: Env, auth: Verified, url: URL): Promise<Response | undefined> => {
  const parts = url.pathname.split("/").filter(Boolean);
  if (parts[0] !== "team") return undefined;
  const orgId = parts[1] ?? "";
  if (!ID_RE.test(orgId)) return notFound();
  if (auth.kind !== "user") return forbidden("Only a person reaches a team as its member.");
  if (auth.orgId !== orgId) return forbidden("You aren't signed in to this team.");
  // A member a chat room couldn't name could never be closed out of one.
  if (!isMemberId(auth.userId)) return forbidden("This account can't be a team's member.");
  const member = auth.userId;
  // A token says its holder was in the team when it was made; WorkOS says
  // whether they still are, and what they are there.
  const role = await teamRole(env, orgId, member);
  if (role === "none") return forbidden("You are no longer in this team.");
  const rest = parts.slice(2);
  const device = ID_RE.test(url.searchParams.get("device") ?? "") ? `?device=${url.searchParams.get("device")}` : "";

  if (rest[0] === "devices") {
    if (rest.length === 3 && rest[2] === "rpc" && request.method === "POST") {
      return askTeamDevice(request, env, orgId, member, role === "admin", rest[1]!);
    }
    if (role !== "admin") return forbidden("Only an admin adds or removes the team's devices.");
    return handleTeamDevices(request, env, orgId, member, rest.slice(1));
  }

  if (rest[0] === "registry" && rest.length === 2) {
    if (rest[1] === "ws") {
      if (request.headers.get("upgrade")?.toLowerCase() !== "websocket") return json({ error: "expected websocket" }, 426);
      return toRegistry(env, request, orgId, member, "/ws", device, role);
    }
    if (rest[1] === "rows" && request.method === "GET") return toRegistry(env, request, orgId, member, "/rows", device, role);
    if (rest[1] === "push" && request.method === "POST") return toRegistry(env, request, orgId, member, "/push", device, role);
    return notFound();
  }

  if (rest[0] === "chat2" && rest.length === 3 && ID_RE.test(rest[1]!)) {
    const [, chat, route] = rest as [string, string, string];
    if (route !== "ws" && !CHAT_ROUTES[route]?.includes(request.method)) return notFound();
    // A socket writes as well as reads, so opening one is no reading.
    const admission = await memberChatGate(env, orgId, member, chat, route === "ws" ? "listens" : does(request));
    if (admission.refused) return admission.refused;
    const inner = new URL(url);
    inner.pathname = `/chat2/${chat}/${route}`;
    const guest = { member, reads: admission.reads, host: admission.host };
    return chatRoute(new Request(inner, request), env, teamOwner(orgId), orgId, admission.drop, guest) ?? notFound();
  }

  if (rest[0] === "blob" && rest.length >= 3 && ID_RE.test(rest[1]!)) {
    const chat = rest[1]!;
    // A blob is kept under its chat's owner: the team.
    const owner: Verified = { userId: teamOwner(orgId), orgId, kind: "user" };
    if (rest.length === 4 && rest[2] === "attachments" && ID_RE.test(rest[3]!)) {
      const admission = await memberChatGate(env, orgId, member, chat, does(request));
      if (admission.refused) return admission.refused;
      return handleAttachmentBlob(request, env, owner, chat, rest[3]!, member);
    }
    if (rest.length === 3) {
      // What a tool put out is the host's to write; a member reads it.
      if (request.method !== "GET" && request.method !== "HEAD") return notFound();
      const partId = safeDecode(rest[2]!);
      if (partId === undefined || !PART_RE.test(partId)) return json({ error: "bad part id" }, 400);
      const admission = await memberChatGate(env, orgId, member, chat, "reads");
      if (admission.refused) return admission.refused;
      return handleToolSidecarBlob(request, env, owner, chat, partId, MAX_TOOL_BLOB_BYTES);
    }
  }

  return notFound();
};
