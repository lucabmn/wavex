import {
  AUTH_ORG_HEADER,
  AUTH_USER_HEADER,
  MEMBER_HEADER,
  MEMBER_NAME_HEADER,
  MEMBER_READS_HEADER,
  MEMBER_ROLE_HEADER,
  ROOM_KIND_HEADER,
  RUNNER_ACCOUNT_HEADER,
  RUNNER_DEVICE_HEADER,
  RUNNER_EPOCH_HEADER,
  type Env
} from "./env";
import type { RunnerDrop } from "./runner-revocation";
import { isServerDevice } from "./servers";

/** What the worker knows of a team's member it sends into a chat's room. */
export interface MemberGuest {
  /** Who they are by their login, never by what they sent. */
  readonly member: string;
  /** Whether they only read there (member-access.ts). */
  readonly reads?: boolean;
  /** The device that hosts the chat, by the team's registry: the only one
   * a `hostDevice` hint of theirs may name. */
  readonly host?: string;
}

export function chatRoute(
  request: Request,
  env: Pick<Env, "CHAT_ROOMS">,
  userId: string,
  orgId?: string,
  runner?: RunnerDrop,
  /** The team's member the request is from, where it came by the team's
   * routes. */
  guest?: MemberGuest
): Promise<Response> | Response | undefined {
  const url = new URL(request.url);
  const parts = url.pathname.split("/").filter(Boolean);
  const id = /^[A-Za-z0-9_-]{1,128}$/;
  if (parts[0] !== "chat2" || !parts[1] || !id.test(parts[1]) || !parts[2]) return;
  const chat = parts[1];
  const route = parts[2];
  if (parts.length !== 3) return new Response("not found", { status: 404 });
  if (route === "ws") {
    if (request.headers.get("upgrade")?.toLowerCase() !== "websocket") {
      return new Response("expected websocket", { status: 426 });
    }
    const device = url.searchParams.get("device") ?? "";
    const host = url.searchParams.get("hostDevice");
    url.search = "";
    if (id.test(device)) url.searchParams.set("device", device);
    if (host !== null) url.searchParams.set("hostDevice", host);
  } else {
    const routes: Record<string, string[]> = {
      checkpoint: ["GET", "POST"], "checkpoint-part": ["POST"], rows: ["GET", "POST"],
      tail: ["GET", "PUT"], diff: ["GET", "PUT"], stats: ["GET"], reset: ["POST"]
    };
    if (!routes[route]?.includes(request.method)) return new Response("not found", { status: 404 });
  }
  // A `hostDevice` hint has the room wake that device for the chat, in the
  // name of the room's owner. A person names their own devices. A team's
  // member names any id they learnt, so theirs is passed on only where it
  // is the chat's host by the team's registry. A runner cannot use its own
  // chat to wake an arbitrary device. A person's server keeps its rights.
  const only = guest !== undefined ? (guest.host ?? "") : runner !== undefined && !isServerDevice(runner.device) ? "" : undefined;
  if (only !== undefined && url.searchParams.get("hostDevice") !== only) url.searchParams.delete("hostDevice");
  url.searchParams.set("chatId", chat);
  url.pathname = `/${route}`;
  const headers = new Headers(request.headers);
  headers.delete(ROOM_KIND_HEADER);
  headers.delete(RUNNER_DEVICE_HEADER);
  headers.delete(RUNNER_ACCOUNT_HEADER);
  headers.delete(RUNNER_EPOCH_HEADER);
  headers.delete(MEMBER_HEADER);
  headers.delete(MEMBER_ROLE_HEADER);
  headers.delete(MEMBER_NAME_HEADER);
  headers.delete(MEMBER_READS_HEADER);
  if (guest) headers.set(MEMBER_HEADER, guest.member);
  if (guest?.reads) headers.set(MEMBER_READS_HEADER, "1");
  if (runner) {
    headers.set(RUNNER_DEVICE_HEADER, runner.device);
    headers.set(RUNNER_EPOCH_HEADER, String(runner.epoch));
  }
  headers.set(AUTH_USER_HEADER, userId);
  headers.delete(AUTH_ORG_HEADER);
  if (orgId) headers.set(AUTH_ORG_HEADER, orgId);
  const room = env.CHAT_ROOMS.get(env.CHAT_ROOMS.idFromName(`chat2/${chat}`));
  return room.fetch(new Request(url, { method: request.method, body: request.body, headers }));
}
