import { MEMBER_ASKED_PATH } from "./chat-authors";
import { AUTH_USER_HEADER, type Env } from "./env";
import { json } from "./http";
import { MEMBER_CONSENT_PATH } from "./registry-consents";
import { gatedChat } from "./runner-access";
import type { RunnerDrop } from "./runner-revocation";
import { isMemberId, memberKey, teamOwner } from "./team";
import { forgetTeamRole } from "./team-role";

/** A member's way into a chat of their team's. The chat's room belongs to
 * the team; the team's registry says whether this chat is this member's
 * and whether they may still use its agent, and remembers the room so that
 * taking the agent from them closes them out of it. The answer is asked
 * for every time: what a member was given may be taken back at any moment,
 * and the room refuses an admission older than that. */
export type MemberAdmission =
  | { readonly refused: Response }
  | {
      readonly refused?: undefined;
      readonly drop: RunnerDrop;
      /** Whether they are let in to read and no more: the room takes
       * nothing from them (`MEMBER_READS_HEADER`). */
      readonly reads?: true;
      /** The device that hosts the chat, where the registry said. */
      readonly host?: string;
    };

/** What a member's request does in a chat's room: read it once, hold a
 * socket there, or write to it. */
export type MemberDoes = "reads" | "listens" | "writes";

export const MEMBER_ADMIT_PATH = "/member-admit";

/** What the team's registry answers of a member and a chat: let in
 * (`ok`), or not, and then whether the chat is theirs to read still
 * (`reads`): one whose agent was put away. Where they are let in it says
 * whether the room is one they only read (`started`): a chat the agent
 * started from theirs, or what a tool started in any chat of the thread,
 * which is its host's alone to write. And which device hosts the chat
 * (`host`), for the worker alone: a member is told nothing by it. */
export interface MemberAdmitted {
  readonly ok: boolean;
  readonly epoch?: number;
  readonly reads?: true;
  readonly started?: true;
  readonly host?: string;
  /** Where they are not let in: the chat is theirs, with an agent that is
   * there and that they may no longer use. */
  readonly noRight?: true;
}

/** What a member is told who may no longer use their chat's agent: the
 * chat is not read or written by them, and stays theirs to tidy away. A
 * client takes it as final, like `agent_archived` and `read_only_chat`. */
export const NO_RIGHT = {
  code: "no_right",
  message: "You may no longer use this chat's agent: the chat can be put away or deleted, and is neither read nor written."
} as const;

/** Asks what a member keeps in the team. */
export const MEMBER_KEEPS_PATH = "/member-keeps";

/** Whether a member keeps (manages) any of the team's agents, and, asked of
 * a device, whether it is one of the team's own (`known`) and whether an
 * agent they keep lives or runs on it (`keeps`). */
export interface MemberKeeps {
  readonly manages: boolean;
  readonly left?: true;
  readonly device?: { readonly known: boolean; readonly keeps: boolean };
}

/** Closes one member out of every room of the team's they are in: for a
 * person who has left the team, whose word on what its agents may read of
 * theirs goes with them, or (`left=0`) one whose place in it changed. Says
 * how many rooms couldn't be reached. */
export const MEMBER_DROP_PATH = "/member-drop";

const teamRegistry = (env: Pick<Env, "REGISTRY_ROOMS">, orgId: string): DurableObjectStub =>
  env.REGISTRY_ROOMS.get(env.REGISTRY_ROOMS.idFromName(`reg1/${orgId}/${teamOwner(orgId)}`));

/** `does` says what the request does there. A chat whose agent was put
 * away is let in for a reading request and nothing else: what was said
 * there is still its member's to read, and nothing more is written to it. A
 * chat started from theirs is read by a request and by a socket, which
 * hears what its host writes next, and written to by nothing of theirs:
 * a write is refused here, and the room takes none from the socket. */
export const memberChatGate = async (
  env: Pick<Env, "REGISTRY_ROOMS">,
  orgId: string,
  member: string,
  chatId: string,
  does: MemberDoes = "writes"
): Promise<MemberAdmission> => {
  let answer: { ok?: unknown; epoch?: unknown; reads?: unknown; started?: unknown; host?: unknown; noRight?: unknown };
  try {
    const query = `member=${encodeURIComponent(member)}&chat=${encodeURIComponent(gatedChat(chatId))}&room=${encodeURIComponent(chatId)}`;
    const reply = await teamRegistry(env, orgId).fetch(`https://registry${MEMBER_ADMIT_PATH}?${query}`, {
      headers: { [AUTH_USER_HEADER]: teamOwner(orgId) }
    });
    if (!reply.ok) throw new Error(`registry ${reply.status}`);
    answer = (await reply.json()) as typeof answer;
  } catch (e) {
    console.warn("member gate: registry unavailable", String(e));
    return { refused: json({ error: "unavailable", message: "Couldn't check what you reach in this team; retry." }, 503) };
  }
  if (typeof answer.epoch === "number" && answer.ok !== true && answer.reads === true) {
    if (does === "reads") return { drop: { device: memberKey(member), epoch: answer.epoch }, reads: true };
    return {
      refused: json({ error: "agent_archived", message: "This chat's agent was put away: the chat can be read, and nothing is written to it." }, 403)
    };
  }
  if (answer.ok !== true && answer.noRight === true) return { refused: json({ error: NO_RIGHT.code, message: NO_RIGHT.message }, 403) };
  if (answer.ok !== true || typeof answer.epoch !== "number") {
    return { refused: json({ error: "forbidden", message: "This chat isn't yours in this team." }, 403) };
  }
  const host = typeof answer.host === "string" && answer.host !== "" ? { host: answer.host } : {};
  if (answer.started === true) {
    if (does === "writes") {
      return {
        refused: json({ error: "read_only_chat", message: "This chat was started by the agent: you can read it, and nothing of yours is written to it." }, 403)
      };
    }
    return { drop: { device: memberKey(member), epoch: answer.epoch }, reads: true, ...host };
  }
  return { drop: { device: memberKey(member), epoch: answer.epoch }, ...host };
};

/** Asks the team's registry what `member` keeps there, and of `device`
 * where one is named. Throws where the registry couldn't be asked. */
export const memberKeeps = async (env: Pick<Env, "REGISTRY_ROOMS">, orgId: string, member: string, device?: string): Promise<MemberKeeps> => {
  const query = `member=${encodeURIComponent(member)}${device === undefined ? "" : `&device=${encodeURIComponent(device)}`}`;
  const reply = await teamRegistry(env, orgId).fetch(`https://registry${MEMBER_KEEPS_PATH}?${query}`, {
    headers: { [AUTH_USER_HEADER]: teamOwner(orgId) }
  });
  if (!reply.ok) throw new Error(`registry ${reply.status}`);
  return (await reply.json()) as MemberKeeps;
};

/** Asks whose turn a team's device runs in a chat. */
export const MEMBER_TURN_PATH = "/member-turn";

/** What the team's registry says of a chat a team's device asks about: not
 * its to ask (`ok: false`, whatever the reason), or whose it is by the row
 * the room stamped, with which agent, whether that member may still use the
 * agent, whether they let it read their connected accounts, which
 * integrations the agent may reach at all, and for which apps the member's
 * yes was given (`consented`): one the agent was given since is not among
 * them until they say yes again. */
export type MemberTurn =
  | { readonly ok: false }
  | {
      readonly ok: true;
      readonly member: string;
      readonly agentId: string;
      readonly uses: boolean;
      readonly consents: boolean;
      readonly integrations: readonly string[];
      readonly consented: readonly string[];
    };

/** Asks the team's registry for the member behind `chatId`, for the team's
 * device that says it hosts it. Throws where the registry couldn't be asked. */
export const memberTurn = async (env: Pick<Env, "REGISTRY_ROOMS">, orgId: string, device: string, chatId: string): Promise<MemberTurn> => {
  const query = `device=${encodeURIComponent(device)}&chat=${encodeURIComponent(chatId)}`;
  const reply = await teamRegistry(env, orgId).fetch(`https://registry${MEMBER_TURN_PATH}?${query}`, {
    headers: { [AUTH_USER_HEADER]: teamOwner(orgId) }
  });
  if (!reply.ok) throw new Error(`registry ${reply.status}`);
  return (await reply.json()) as MemberTurn;
};

/** A member's consents in the team's registry (registry-consents.ts), asked
 * in the team's name for the member the worker knows by their login. `apps`
 * are the ones their client named in a yes, where it named any. */
export const memberConsents = (
  env: Pick<Env, "REGISTRY_ROOMS">,
  orgId: string,
  member: string,
  method: "GET" | "PUT" | "DELETE",
  agentId?: string,
  apps?: readonly string[]
): Promise<Response> => {
  const agent = agentId === undefined ? "" : `&agent=${encodeURIComponent(agentId)}`;
  const named = apps === undefined ? "" : `&apps=${encodeURIComponent(JSON.stringify(apps))}`;
  return teamRegistry(env, orgId).fetch(`https://registry${MEMBER_CONSENT_PATH}?member=${encodeURIComponent(member)}${agent}${named}`, {
    method,
    headers: { [AUTH_USER_HEADER]: teamOwner(orgId) }
  });
};

/** When `member` last sent a message in a team's chat, by the room's own
 * note of it (chat-authors.ts): a row their client said is one, and nothing
 * else they wrote there. Throws where the room couldn't be asked. */
export const memberLastAskedIn = async (env: Pick<Env, "CHAT_ROOMS">, orgId: string, chatId: string, member: string): Promise<number | undefined> => {
  const room = env.CHAT_ROOMS.get(env.CHAT_ROOMS.idFromName(`chat2/${chatId}`));
  const reply = await room.fetch(`https://room${MEMBER_ASKED_PATH}?member=${encodeURIComponent(member)}`, {
    headers: { [AUTH_USER_HEADER]: teamOwner(orgId) }
  });
  if (!reply.ok) throw new Error(`chat room ${reply.status}`);
  const { at } = (await reply.json()) as { at?: unknown };
  return typeof at === "number" ? at : undefined;
};

export const dropTeamMember = async (env: Pick<Env, "REGISTRY_ROOMS">, orgId: string, member: string, left = true): Promise<number> => {
  const query = `member=${encodeURIComponent(member)}&left=${left ? "1" : "0"}`;
  const reply = await teamRegistry(env, orgId).fetch(`https://registry${MEMBER_DROP_PATH}?${query}`, {
    method: "POST",
    headers: { [AUTH_USER_HEADER]: teamOwner(orgId) }
  });
  if (!reply.ok) throw new Error(`registry ${reply.status}`);
  return ((await reply.json()) as { pending?: number }).pending ?? 0;
};

/** A person left the team, heard of where it wasn't decided: a webhook, or
 * their account going. The leaving is done by then, so a room that can't be
 * reached is said and no more: what they hold is refused at its next use
 * (team-role.ts), and a token lives minutes. */
export const closeOutOfTeam = async (env: Pick<Env, "REGISTRY_ROOMS">, orgId: string, member: string, where: string): Promise<void> => {
  forgetTeamRole(orgId, member);
  // Who could never have come in as a member holds nothing to close.
  if (!isMemberId(member)) return;
  try {
    const pending = await dropTeamMember(env, orgId, member);
    if (pending > 0) console.warn(`${where}: ${pending} of the team's rooms still hold a member who left`);
  } catch (e) {
    console.warn(`${where}: couldn't close a member out of the team's rooms`, String(e));
  }
};
