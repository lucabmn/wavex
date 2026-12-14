import { applyOp, encodeHlc, type FieldValue, type Op, type Row } from "./registry-core";
import type { RunnerReach } from "./registry-runner";
import { EVERYONE, isMemberId } from "./team";

/** What a member of a team reads and writes in the team's registry. The
 * team's devices keep the whole of it; a member is a guest who reads the
 * agents they were granted and their own chats with them, and writes those
 * chats alone. An admin also keeps the agents and who may use them. Nobody
 * reads a colleague's chats here, an admin included. */

export type GrantLevel = "see" | "use" | "manage";

const RANK: Record<GrantLevel, number> = { see: 1, use: 2, manage: 3 };

export const isGrantLevel = (value: unknown): value is GrantLevel =>
  value === "see" || value === "use" || value === "manage";

export const atLeast = (level: GrantLevel | undefined, need: GrantLevel): boolean =>
  level !== undefined && RANK[level] >= RANK[need];

/** A grant is one row for an agent and a member (or everyone), and its id
 * says which: the room reads those from the id and the level from the row,
 * so a row can't grant in one name and read as another. */
export const grantId = (agentId: string, memberId: string): string => `${agentId}.${memberId}`;

export const parseGrantId = (id: string): { agentId: string; memberId: string } | undefined => {
  const dot = id.lastIndexOf(".");
  if (dot <= 0) return undefined;
  const memberId = id.slice(dot + 1);
  if (memberId !== EVERYONE && !isMemberId(memberId)) return undefined;
  return { agentId: id.slice(0, dot), memberId };
};

const MAX_PARENTS = 16;

const text = (value: unknown): string | undefined => (typeof value === "string" && value !== "" ? value : undefined);

/** The chat a chat started from: its own row if a member opened it, or
 * the parent one did, however far up. A chat started from a member's says
 * whose it is itself (`stampHosted`), so the walk goes on up through that
 * member's chats to the one they opened, and stops where a parent is
 * someone else's or no one's. A chat the team's device made for itself
 * has none and is no member's. */
export const memberChat = (row: Row | undefined, load: (id: string) => Row | undefined): Row | undefined => {
  let at = row;
  let found: Row | undefined;
  for (let i = 0; at !== undefined && !at.deleted && i <= MAX_PARENTS; i++) {
    const whose = text(at.fields.memberId);
    if (found !== undefined && whose !== found.fields.memberId) break;
    if (whose !== undefined) found = at;
    const parent = text(at.fields.parentChatId);
    if (parent === undefined) break;
    at = load(parent);
  }
  return found;
};

const liveAgent = (row: Row | undefined): row is Row => row !== undefined && !row.deleted && row.fields.archived !== true;

/** The most `member` was granted on an agent by the grants given, in their
 * own name or everyone's, whatever became of the agent since. */
export const grantedLevel = (member: string, grants: readonly (Row | undefined)[]): GrantLevel | undefined => {
  let most: GrantLevel | undefined;
  for (const row of grants) {
    if (row === undefined || row.deleted || row.kind !== "agentGrants") continue;
    const grant = parseGrantId(row.id);
    const level = row.fields.level;
    if (!grant || !isGrantLevel(level)) continue;
    if (grant.memberId !== member && grant.memberId !== EVERYONE) continue;
    if (most === undefined || RANK[level] > RANK[most]) most = level;
  }
  return most;
};

/** Where an agent's chats run: the machine its turns run on, or its home. */
export const agentHost = (agent: Row): string | undefined => text(agent.fields.runDeviceId) ?? text(agent.fields.homeDeviceId);

export interface MemberView {
  readonly member: string;
  readonly admin: boolean;
  /** The most the member was granted on each agent they still reach: one
   * that is there and not put away, or one put away that they keep. */
  readonly levels: ReadonlyMap<string, GrantLevel>;
  /** Of those, the agents that are put away (`archived`). Who keeps one
   * reads it, changes it and brings it back; nobody uses it (`memberUses`),
   * and who was given less than its keeping reads nothing of it. */
  readonly shelved: ReadonlySet<string>;
  readonly groups: ReadonlySet<string>;
  readonly devices: ReadonlySet<string>;
  /** The member's chats and the chats started from them. */
  readonly chats: ReadonlySet<string>;
  /** The agents a grant names for the member, in their own name or
   * everyone's, whatever became of the agent: who read of one is told that
   * it is gone, and nobody else that it ever was. */
  readonly granted: ReadonlySet<string>;
  /** Every chat that was ever the member's, by the room's own record
   * (`TeamFacts.firstMember`): one that was deleted is told as gone to
   * them, and its id to no colleague. */
  readonly had: ReadonlySet<string>;
}

const NO_CHATS: ReadonlySet<string> = new Set();

export const memberView = (member: string, admin: boolean, rows: readonly Row[], had: ReadonlySet<string> = NO_CHATS): MemberView => {
  const agents = new Map<string, Row>();
  const chats = new Map<string, Row>();
  for (const row of rows) {
    if (row.deleted) continue;
    if (row.kind === "agents") agents.set(row.id, row);
    else if (row.kind === "chats") chats.set(row.id, row);
  }
  const levels = new Map<string, GrantLevel>();
  const granted = new Set<string>();
  for (const row of rows) {
    if (row.deleted || row.kind !== "agentGrants") continue;
    const grant = parseGrantId(row.id);
    const level = row.fields.level;
    if (!grant || !isGrantLevel(level)) continue;
    if (grant.memberId !== member && grant.memberId !== EVERYONE) continue;
    granted.add(grant.agentId);
    if (!agents.has(grant.agentId)) continue;
    const before = levels.get(grant.agentId);
    if (before === undefined || RANK[level] > RANK[before]) levels.set(grant.agentId, level);
  }
  // An agent that was put away stays with who keeps it, so that they can
  // bring it back, and is gone for everyone who was given less.
  const shelved = new Set<string>();
  for (const [id, level] of [...levels]) {
    if (liveAgent(agents.get(id))) continue;
    if (level === "manage") shelved.add(id);
    else levels.delete(id);
  }
  const groups = new Set<string>();
  const devices = new Set<string>();
  for (const [id, agent] of agents) {
    if (!admin && !levels.has(id)) continue;
    const group = text(agent.fields.groupId);
    if (group !== undefined) groups.add(group);
    for (const device of [text(agent.fields.homeDeviceId), text(agent.fields.runDeviceId)]) {
      if (device !== undefined) devices.add(device);
    }
  }
  const own = new Set<string>();
  const load = (id: string) => chats.get(id);
  for (const [id, chat] of chats) {
    if (memberChat(chat, load)?.fields.memberId === member) own.add(id);
  }
  return { member, admin, levels, shelved, groups, devices, chats: own, granted, had };
};

/** Whether the member may use the agent: start a chat with it, write in
 * one, and let it read their connected accounts. Never one that is put
 * away, whoever keeps it. */
export const memberUses = (view: MemberView, agentId: string): boolean =>
  atLeast(view.levels.get(agentId), "use") && !view.shelved.has(agentId);

/** Whether a member is told that one of the team's machines is there: one
 * an agent they were given is on (its home, or where its turns run), and
 * no other. An admin keeps the devices and hears of each. All they are told
 * is the machine's id, which the agent's row names anyway, and when it last
 * said it was there. */
export const memberHears = (view: MemberView, device: string): boolean => view.admin || view.devices.has(device);

/** What an agent's row holds that only someone who keeps the agent reads:
 * how it is told to work, and which servers it may reach. Which apps it may
 * read of a member's connected accounts (`allowedIntegrations`) is read by
 * everyone who sees it: that is what a member is asked to say yes to. */
const KEPT_FIELDS = ["instructions", "config", "allowedServers"];

const without = <T>(record: Record<string, T>, keys: readonly string[]): Record<string, T> => {
  const out = { ...record };
  for (const key of keys) delete out[key];
  return out;
};

/** All a member is sent of a chat's row, their own or one started from it:
 * what a list of chats shows of one, whose it is, with which agent, and
 * where it hangs. The rest of the row is for the machine that runs the chat
 * and no one else: the folder it works in there (`cwd`), how it is
 * configured (`config`), its project, branch and checkout (`spaceId`,
 * `branch`, `checkoutId`, `sourceContext`), the harness's session, whose
 * task it is on the team's board, and whatever a newer build adds. A field
 * is sent only once it is named here, so one a member's clients are to read
 * needs naming here first. */
export const MEMBER_SEEN_CHAT_FIELDS: ReadonlySet<string> = new Set([
  "id",
  "title",
  "archived",
  "createdAt",
  "agentId",
  "deviceId",
  "parentChatId",
  "childKind",
  "memberId",
  "memberName",
  "roomGen",
  "lastMessageAt",
  "lastMessagePreview",
  "lastSeenAt",
  "sleepUntil",
  "sleptAt",
  "sleepWokeAt",
  "taskNeeds"
]);

/** All a member is sent of what a chat of theirs is doing (its `sessions`
 * row): whether it works, waits or is done, and since when. The commands a
 * run left going on the team's device (`backgroundTasks`) stay with the
 * device, and so does what a terminal there calls itself and reports
 * (`terminalActivity`: the program, its window's title, its own line), as
 * does any field not named here. `waiting` is sent whole: it says what the
 * chat waits on, which is the member's to read and to answer, and a client
 * reads it whole or not at all. */
export const MEMBER_SEEN_SESSION_FIELDS: ReadonlySet<string> = new Set([
  "chatId",
  "deviceId",
  "status",
  "updatedAt",
  "startedAt",
  "lastTurnOutcome",
  "lastCompletedTurn",
  "runningSubagents",
  "blockedOnWait",
  "waiting"
]);

const only = <T>(record: Record<string, T>, fields: ReadonlySet<string>): Record<string, T> =>
  Object.fromEntries(Object.entries(record).filter(([key]) => fields.has(key)));

const seenOf = (row: Row, fields: ReadonlySet<string>): Row => ({ ...row, fields: only(row.fields, fields), clocks: only(row.clocks, fields) });

/** `row` as the member may read it, or nothing where they may not. A
 * deleted row carries its id and no more, and is told only to who read of
 * what it was: that a colleague had a chat, and when it went, is theirs
 * alone, and an id that is told is one someone may try to take. */
export const memberRow = (view: MemberView, row: Row): Row | undefined => {
  switch (row.kind) {
    case "agents":
      if (row.deleted) return view.admin || view.granted.has(row.id) ? row : undefined;
      if (view.admin || atLeast(view.levels.get(row.id), "manage")) return row;
      if (!view.levels.has(row.id)) return undefined;
      return { ...row, fields: without(row.fields, KEPT_FIELDS), clocks: without(row.clocks, KEPT_FIELDS) };
    case "agentGroups":
      return view.admin || view.groups.has(row.id) ? row : undefined;
    case "devices":
      // A device that was removed is said as gone to who read of it: an
      // agent of theirs still names it. Its id is told to no one else,
      // and who reads of it no more was sent all they read again.
      return view.admin || view.devices.has(row.id) ? row : undefined;
    case "agentGrants": {
      if (view.admin) return row;
      const grant = parseGrantId(row.id);
      if (!grant) return undefined;
      if (grant.memberId === view.member || grant.memberId === EVERYONE) return row;
      return atLeast(view.levels.get(grant.agentId), "manage") ? row : undefined;
    }
    case "chats":
      if (row.deleted) return view.had.has(row.id) ? row : undefined;
      if (!view.chats.has(row.id)) return undefined;
      return seenOf(row, MEMBER_SEEN_CHAT_FIELDS);
    case "sessions":
      if (row.deleted) return view.had.has(row.id) ? row : undefined;
      return view.chats.has(row.id) ? seenOf(row, MEMBER_SEEN_SESSION_FIELDS) : undefined;
    default:
      return undefined;
  }
};

export const memberRows = (view: MemberView, rows: readonly Row[]): Row[] =>
  rows.flatMap((row) => memberRow(view, row) ?? []);

/** What says whose a chat is: the member's id and what they are called.
 * Only the room writes these, from a member's login on a chat they start
 * (`stampMember`) and from that chat on the ones started from it
 * (`stampHosted`). Nobody sends them, a team's device no more than a
 * member. */
const STAMPED_CHAT_FIELDS = ["memberId", "memberName"];

/** The generation of the room a member's chat is kept in: the chat room
 * under `/team/{org}/chat2/…`, the only one a member reaches. A chat's row
 * says which room is its own (`roomGen`), and one that says nothing reads
 * as the room before it, so the room says it on a member's new chat as it
 * says whose the chat is: a member sets no `roomGen`, and the device that
 * hosts the chat finds it in the room the member already wrote to. From
 * then on it is the host's to say, like the rest of how a chat runs. */
export const MEMBER_CHAT_ROOM_GEN = 2;

/** The clock of what the room says for a chat's host: older than any word
 * of a device's. */
const ROOM_SAID = encodeHlc(0, 0, "room");

/** What a chat keeps for good once it is made: whose it is, which agent
 * it is with, and where it runs. */
const FIXED_CHAT_FIELDS = [...STAMPED_CHAT_FIELDS, "agentId", "deviceId", "parentChatId"];

type ChatFieldCheck = (value: FieldValue) => boolean;

const moment: ChatFieldCheck = (value) => typeof value === "number" && Number.isSafeInteger(value) && value >= 0;

/** All a member says about a chat of theirs: what it is called, whether it
 * is put away, how far they have read, and when to show it again. The rest
 * of the row is the agent's and the team's device's to say: the folder it
 * works in, how it is configured, its project, its harness session, whose
 * task it is. A field not named here is not a member's to set, so a newer
 * client's field needs naming here first. */
const MEMBER_CHAT_FIELDS: Record<string, ChatFieldCheck> = {
  title: (value) => typeof value === "string",
  archived: (value) => typeof value === "boolean",
  lastSeenAt: moment,
  sleepUntil: moment,
  sleptAt: moment,
  sleepWokeAt: moment
};

/** All a member says about a chat started from theirs: how far they have
 * read it. What it is called and whether it is put away are its host's. */
const STARTED_CHAT_FIELDS: Record<string, ChatFieldCheck> = { lastSeenAt: moment };

const STARTED_CHAT_REFUSAL = "a chat started inside another is its host's";

/** A chat of a member's whose agent is there and theirs to use no more:
 * given less than that since, or an admin who keeps the agent and was not
 * given it to use. The chat is closed to them (`memberChatGate`), and stays
 * in their list to tidy away: put away, brought back, or deleted, and
 * nothing else said of it. A chat whose agent was put away or removed is
 * not one: what they read there is theirs as before. One started from
 * theirs is its host's (`STARTED_CHAT_FIELDS`) and is weighed by the chat
 * it hangs under, which the room reads (`memberChatGate`): marking it as
 * read says nothing of it. */
const NO_RIGHT_CHAT_REFUSAL = "this member may no longer use this chat's agent: the chat is theirs to put away or delete, and no more";

/** Whether `chat`, a member's, is with an agent that is there and that they
 * may no longer use. */
const usedNoMore = (view: MemberView, chat: Row, agent: (id: string) => Row | undefined): boolean => {
  const agentId = text(chat.fields.agentId);
  return agentId !== undefined && liveAgent(agent(agentId)) && !memberUses(view, agentId);
};

/** A chat that is there and no member's never comes to be one's by where
 * it hangs: not hung under a member's chat or one started from it, not
 * brought back there once deleted, and not by a chat it already names as
 * the one it was started from being made a member's. */
const MOVED_CHAT_REFUSAL = "a chat is not moved into a member's thread";

/** A chat's id is one member's for good. A chat's room is named by the id
 * alone and outlives the row, so an id that came to be a colleague's, once
 * its deletion was forgotten, would open what its first member wrote. */
const USED_CHAT_REFUSAL = "a chat's id is its first member's for good";

// The worker routes tool rooms through the parent chat's admission.
const TOOL_ROOM_REFUSAL = "a tool room cannot be a separate team chat";

/** A chat is answered by the device its agent lives on. Where that is no
 * device of the team's, never added or removed since, nothing would ever
 * answer it. */
const HOMELESS_AGENT_REFUSAL = "this agent's home is no device of the team's";

/** Where an agent lives and where its turns run. Who reads an agent reads
 * of the devices it names: their rows, that they are there, and, where they
 * keep the agent, what such a device offers (team-device-ask.ts). So a
 * device is named only where it is one of the team's own, and by who keeps
 * the agent without being an admin only where they read of it already: no
 * id that someone learnt makes a device theirs to read. */
const AGENT_DEVICE_FIELDS = ["homeDeviceId", "runDeviceId"];

const UNKEPT_DEVICE_REFUSAL = "an agent lives and runs on a device of the team's";

const UNSEEN_DEVICE_REFUSAL = "who keeps an agent moves it only to a device they are told of";

// Old grants, chats and folders on offline devices still name this id.
// Only an archived agent can be brought back.
const DELETED_AGENT_REFUSAL = "this team agent was deleted";

/** Why this write may not put an agent where it does, or null where it
 * may. What it leaves as it is says nothing, also where the device is gone
 * since; nor does clearing where its turns run, which leaves its home. */
const agentDeviceRefusal = (view: MemberView, live: Row | undefined, op: Op, facts?: TeamFacts): string | null => {
  if (op.op === "delete" || op.set === undefined) return null;
  for (const key of AGENT_DEVICE_FIELDS) {
    const device = Object.hasOwn(op.set, key) ? op.set[key] : undefined;
    if (typeof device !== "string" || device === "" || same(device, live?.fields[key])) continue;
    if (facts?.keptDevice && !facts.keptDevice(device)) return UNKEPT_DEVICE_REFUSAL;
    if (!view.admin && !view.devices.has(device)) return UNSEEN_DEVICE_REFUSAL;
  }
  return null;
};

/** What the room knows beside its rows, asked by the rules here. */
export interface TeamFacts {
  /** The member a chat's id was first a chat of, however long ago: kept
   * apart from the rows, which forget a deletion after a while. */
  readonly firstMember?: (chatId: string) => string | undefined;
  /** Whether a device is one of the team's own: added by an admin and not
   * removed, whether or not it has come yet. */
  readonly keptDevice?: (deviceId: string) => boolean;
}

/** The chat a chat that names no member says it was started from. Were
 * that one made a member's, this one would be theirs to read as well
 * (`memberChat`), so the room asks who waits for a chat before it makes one
 * a member's. */
export const awaitedParent = (fields: Row["fields"]): string | undefined =>
  text(fields.memberId) === undefined ? text(fields.parentChatId) : undefined;

/** What a new chat says besides, once: which it is, with which agent, and
 * where that agent runs. Whose it is the room writes (`stampMember`). */
const NEW_CHAT_FIELDS: Record<string, ChatFieldCheck> = {
  id: (value) => typeof value === "string",
  agentId: (value) => typeof value === "string",
  deviceId: (value) => typeof value === "string",
  memberId: (value) => typeof value === "string",
  createdAt: moment
};

const named = (fields: Record<string, ChatFieldCheck>, key: string): ChatFieldCheck | undefined =>
  Object.hasOwn(fields, key) ? fields[key] : undefined;

const same = (a: unknown, b: unknown): boolean => {
  const [x, y] = [a ?? null, b ?? null];
  return x === y || (typeof x === "object" && typeof y === "object" && JSON.stringify(x) === JSON.stringify(y));
};

/** Why a member may not set `key` to `value` on a chat of theirs, or null
 * where they may. */
const memberFieldRefusal = (fields: Record<string, ChatFieldCheck>, key: string, value: FieldValue | null): string | null => {
  const check = named(fields, key);
  if (check === undefined) return `a member does not set a chat's ${key}`;
  return value === null || check(value) ? null : `invalid chat field: ${key}`;
};

/** Why the member may not make this change, or null where they may.
 * `agent` loads an agent as the batch has left it; `awaited` says whether
 * a chat that is no member's already names this id as the chat it was
 * started from (`awaitedParent`); `facts` is what the room knows beside
 * its rows. */
export const memberOpRefusal = (
  view: MemberView,
  before: Row | undefined,
  op: Op,
  agent: (id: string) => Row | undefined,
  awaited?: (id: string) => boolean,
  facts?: TeamFacts
): string | null => {
  const live = before !== undefined && !before.deleted ? before : undefined;
  if (op.kind === "chats") {
    if (live) {
      if (live.fields.memberId !== view.member) return "another member's chat";
      // What the team's device started from theirs is theirs to read, and
      // to mark as read.
      const started = text(live.fields.parentChatId) !== undefined;
      if (op.op === "delete") return started ? STARTED_CHAT_REFUSAL : null;
      const says = started ? STARTED_CHAT_FIELDS : MEMBER_CHAT_FIELDS;
      const unused = !started && usedNoMore(view, live, agent);
      for (const [key, value] of Object.entries(op.set ?? {})) {
        // A client that sends a row whole says nothing new of the rest.
        if (same(value, live.fields[key])) continue;
        if (!started && FIXED_CHAT_FIELDS.includes(key)) return `a chat keeps its ${key}`;
        // Nor of what it was never shown (`memberRow`), which it sends empty.
        if (value === null && !MEMBER_SEEN_CHAT_FIELDS.has(key)) continue;
        if (unused && key !== "archived") return NO_RIGHT_CHAT_REFUSAL;
        if (started && named(says, key) === undefined) return STARTED_CHAT_REFUSAL;
        const refusal = memberFieldRefusal(says, key, value);
        if (refusal !== null) return refusal;
      }
      return null;
    }
    if (op.op === "delete") return "no chat of this member's to delete";
    if (before?.deleted) return "a member cannot revive a deleted chat";
    if (op.op === "update") return null;
    if (op.id.includes("--sub--")) return TOOL_ROOM_REFUSAL;
    const set = op.set ?? {};
    if (set.memberId !== undefined && set.memberId !== view.member) return "a chat is its member's own: the room says whose";
    if (set.parentChatId !== undefined && set.parentChatId !== null) return "a member starts no chat inside another";
    const agentId = text(set.agentId);
    const with_ = agentId === undefined ? undefined : agent(agentId);
    if (agentId === undefined || !liveAgent(with_)) return "a team chat is with one of the team's agents";
    if (!memberUses(view, agentId)) return "this member was not given that agent to use";
    const host = agentHost(with_);
    if (!host || set.deviceId !== host) return "a team chat runs where its agent does";
    if (facts?.keptDevice) {
      const home = text(with_.fields.homeDeviceId) ?? "";
      if (!facts.keptDevice(home)) return HOMELESS_AGENT_REFUSAL;
      if (host !== home && !facts.keptDevice(host)) return UNKEPT_DEVICE_REFUSAL;
    }
    if (set.id !== undefined && set.id !== null && set.id !== op.id) return "a chat's id is its row's";
    if ((facts?.firstMember?.(op.id) ?? view.member) !== view.member) return USED_CHAT_REFUSAL;
    // What already hangs on this id would be theirs to read with it.
    if (awaited?.(op.id)) return MOVED_CHAT_REFUSAL;
    for (const [key, value] of Object.entries(set)) {
      // Clearing what a new row doesn't hold says nothing.
      if (value === null) continue;
      const refusal = memberFieldRefusal(named(NEW_CHAT_FIELDS, key) ? NEW_CHAT_FIELDS : MEMBER_CHAT_FIELDS, key, value);
      if (refusal !== null) return refusal;
    }
    return null;
  }
  if (op.kind === "agentGrants") {
    const grant = parseGrantId(op.id);
    if (!grant) return "a grant is named for its agent and its member";
    if (!view.admin && !atLeast(view.levels.get(grant.agentId), "manage")) return "only an admin, or who keeps the agent, says who may use it";
    const set = op.set ?? {};
    if (set.agentId !== undefined && set.agentId !== grant.agentId) return "a grant is for the agent it is named for";
    if (set.memberId !== undefined && set.memberId !== grant.memberId) return "a grant is for the member it is named for";
    // A grant can be revoked or replayed unchanged after its agent is gone.
    if (op.op !== "delete" && agent(grant.agentId)?.deleted && applyOp(before, op).changed) return DELETED_AGENT_REFUSAL;
    return null;
  }
  if (op.kind === "agents") {
    if (!view.admin) {
      if (!live || op.op === "delete" || !atLeast(view.levels.get(op.id), "manage")) return "only an admin adds or removes the team's agents";
      if (op.set && Object.hasOwn(op.set, "chief") && !same(op.set.chief, live.fields.chief)) return "only an admin names the team's chief";
    }
    if (before?.deleted && op.op === "upsert") return DELETED_AGENT_REFUSAL;
    // A device reads the agent's id from its fields when choosing its folder.
    if (op.set?.id !== undefined && op.set.id !== op.id) return "an agent's id is its row's";
    return agentDeviceRefusal(view, live, op, facts);
  }
  if (op.kind === "agentGroups") return view.admin ? null : "only an admin arranges the team's groups";
  if (op.kind === "devices") {
    return view.admin && op.op === "delete" ? null : "a team's device writes its own row; an admin may remove one";
  }
  return `kind ${op.kind} is not writable by a member`;
};

/** Whether a member's write to a chat that is not there is one the room
 * holds already: a client sends a batch until it hears it was taken, so
 * after a dropped connection the same batch comes twice. It is taken as
 * done, and changes nothing. That is deleting a chat that was theirs
 * (`MemberView.had`) and is gone, by their word or its host's, also once
 * the room forgot the deletion; saying again what a chat of theirs said
 * before it was deleted (no newer than the deletion); and changing what
 * isn't there, which is nothing whosever it was, as it is for an id that
 * never was a chat. Of a colleague's chat, there or gone, nothing reads as
 * done: they are refused as before (`memberOpRefusal`), and alike. */
export const memberSettled = (view: MemberView, before: Row | undefined, op: Op): boolean => {
  // An admin may resend a delete or the batch that created the agent,
  // even after its home device was removed. Neither changes the tombstone.
  if (op.kind === "agents" && view.admin && before?.deleted) return op.op === "delete" || !applyOp(before, op).changed;
  if (op.kind !== "chats" || (before !== undefined && !before.deleted)) return false;
  if (op.op === "update") return true;
  if (!view.had.has(op.id)) return false;
  if (op.op === "delete") return true;
  return before !== undefined && !applyOp(before, op).changed;
};

/** A member's write to a chat as the room applies it, once it was not
 * refused: only what a member says of a chat, so a field they sent along
 * unchanged doesn't take their clock and outlast its keeper's next word;
 * and a new chat saying whose it is and which room is its own
 * (`MEMBER_CHAT_ROOM_GEN`), which the room writes whatever the member
 * sent. Of a chat started from theirs that is how far they have
 * read it and nothing else. `name` is what the worker read of them at their
 * login (member-name.ts): where it knows none, the row says none. */
export const stampMember = (op: Op, before: Row | undefined, member: string, name?: string): Op => {
  if (op.kind !== "chats" || op.set === undefined) return op;
  const fresh = op.op === "upsert" && before === undefined;
  const started = before !== undefined && !before.deleted && text(before.fields.parentChatId) !== undefined;
  const theirs = started ? STARTED_CHAT_FIELDS : MEMBER_CHAT_FIELDS;
  const says = (key: string): boolean => Object.hasOwn(theirs, key) || (fresh && Object.hasOwn(NEW_CHAT_FIELDS, key));
  const set = Object.fromEntries(Object.entries(op.set).filter(([key]) => says(key)));
  if (!fresh) return { ...op, set };
  return {
    ...op,
    set: { ...set, memberId: member, ...(name === undefined ? {} : { memberName: name }), roomGen: MEMBER_CHAT_ROOM_GEN },
    // Which room it is, is said under no clock of the member's: its host's next word on it stands, whatever clock they sent.
    clocks: { ...op.clocks, roomGen: ROOM_SAID }
  };
};

/** The member's chat a new chat is started from, by the parent it names. */
const startedFrom = (op: Op, load: (id: string) => Row | undefined): Row | undefined => {
  const parent = text(op.set?.parentChatId);
  return parent === undefined ? undefined : memberChat(load(parent), load);
};

/** What a member's chat, and one started from it, keeps for good by a
 * team's machine's word too: which agent it is with, where it runs, and
 * which chat it was started from. What that agent may reach of the
 * member's, and which device may ask for it, is read from the first two
 * (`memberTurn` in registry-room.ts), so a device that was taken over names
 * no other agent there and hands the chat nowhere. Whose thread a chat is
 * in, and whether it is the chat the member opened, is read from the third
 * (`memberChat`), so no machine takes a chat from its member, hands it to a
 * colleague, or has a chat it started pass for the one they opened. */
const HOSTED_CHAT_FIELDS = ["agentId", "deviceId", "parentChatId"];

const ANOTHERS_CHAT_REFUSAL = "a chat in a member's thread is started by its parent's host";

const ELSEWHERE_CHAT_REFUSAL = "a chat started in a member's thread runs where its parent does";

const liveRow = (row: Row | undefined): Row | undefined => (row !== undefined && !row.deleted ? row : undefined);

/** Why one of the team's own machines may not make this change, or null
 * where it may: whose a chat is never changes by its word. A chat that is
 * there keeps what it says of that, or keeps saying nothing; a new one
 * started from no member's chat says nothing. One started from a member's
 * is that member's whatever was sent (`stampHosted`). A member's chat that
 * is there, and one started from it, keeps its agent and its device as well:
 * a new one names them once. And what a chat is doing (its `sessions` row)
 * is its host's to say where the chat is a member's.
 *
 * Where a chat hangs decides whose thread it is in, so that is held as
 * well. A chat in a member's thread keeps the chat it was started from, or
 * keeps having none. A chat that is there and in no member's thread is hung
 * into none, and neither is one that was deleted, nor one that waits for a
 * chat that isn't there yet (`awaited`, as for `memberOpRefusal`). And a
 * new chat is started in a member's thread only by the machine that hosts
 * the chat it is started from, to run on that same machine: a thread stays
 * on the one machine its member's chat is on, and no other puts a chat
 * before the member. Nor under an id that was another member's chat once
 * (`TeamFacts.firstMember`). `load` loads a chat as the batch has left it;
 * `machine` is the device writing. */
export const hostedOpRefusal = (
  before: Row | undefined,
  op: Op,
  load: (id: string) => Row | undefined,
  machine?: string,
  awaited?: (id: string) => boolean,
  facts?: TeamFacts
): string | null => {
  const set = op.set;
  if (set === undefined) return null;
  const live = liveRow(before);
  if (op.kind === "sessions") {
    const chat = liveRow(load(op.id));
    const elsewhere = machine !== undefined && chat !== undefined && chat.fields.deviceId !== machine && memberChat(chat, load) !== undefined;
    return elsewhere && live === undefined ? "a member's chat is its host's to report on" : null;
  }
  if (op.kind !== "chats") return null;
  const sent = STAMPED_CHAT_FIELDS.filter((key) => Object.hasOwn(set, key));
  if (live) {
    const threaded = memberChat(live, load) !== undefined;
    const kept = threaded ? [...sent, ...HOSTED_CHAT_FIELDS.filter((key) => Object.hasOwn(set, key))] : sent;
    const changed = kept.flatMap((key) => (same(set[key], live.fields[key]) ? [] : [`a chat keeps its ${key}`]))[0];
    if (changed !== undefined) return changed;
    const moved = !threaded && !same(set.parentChatId, live.fields.parentChatId) && startedFrom(op, load) !== undefined;
    return moved ? MOVED_CHAT_REFUSAL : null;
  }
  if (op.op !== "upsert") return null;
  if (op.id.includes("--sub--")) return TOOL_ROOM_REFUSAL;
  const from = startedFrom(op, load);
  if (from === undefined) {
    if (!before && facts?.firstMember?.(op.id) !== undefined) return USED_CHAT_REFUSAL;
    return sent.flatMap((key) => (set[key] === null ? [] : [`a chat started from no member's has no ${key}`]))[0] ?? null;
  }
  if (before?.deleted || awaited?.(op.id)) return MOVED_CHAT_REFUSAL;
  if ((facts?.firstMember?.(op.id) ?? from.fields.memberId) !== from.fields.memberId) return USED_CHAT_REFUSAL;
  if (machine === undefined) return null;
  if (liveRow(load(text(set.parentChatId) ?? ""))?.fields.deviceId !== machine) return ANOTHERS_CHAT_REFUSAL;
  return set.deviceId === machine ? null : ELSEWHERE_CHAT_REFUSAL;
};

/** What a team's device is told that writes where another of the team's
 * hosts (registry-runner.ts says the same of a machine kept to itself). */
const ANOTHER_DEVICES_REFUSAL = "hosted by another device";

const UNDER_ANOTHERS_REFUSAL = "a team's device starts a chat only under one it hosts";

/** Why a team's own device may not make this change, or null where it may,
 * besides what holds for every machine of the team's (`hostedOpRefusal`).
 * The team's devices are closed to each other in what they write as in the
 * rooms they reach: a device that was taken over changes nothing another
 * hosts. A chat that is there is its host's alone to write, a member's or
 * the team's own: no other names it, puts it away, moves it, deletes it or
 * says how it runs. What a chat is doing (its `sessions` row) is said, and
 * taken back, only by the device that hosts the chat. And a chat hangs only
 * under one its own device hosts: a device starts none under another's
 * chat and moves none of its own there, so none of another's is ever its
 * child to rename or delete. A parent that isn't there says nothing. Where a
 * new chat runs, and every other row, is held by the rules a machine kept
 * to itself writes under (`teamDeviceReach`). */
export const teamDeviceOpRefusal = (device: string, before: Row | undefined, op: Op, load: (id: string) => Row | undefined): string | null => {
  if (op.kind === "sessions") {
    const chat = liveRow(load(op.id));
    return chat !== undefined && chat.fields.deviceId !== device ? ANOTHER_DEVICES_REFUSAL : null;
  }
  if (op.kind !== "chats") return null;
  const live = liveRow(before);
  if (live !== undefined && live.fields.deviceId !== device) return ANOTHER_DEVICES_REFUSAL;
  const parent = text(op.set?.parentChatId);
  if (parent === undefined || same(parent, live?.fields.parentChatId)) return null;
  const under = liveRow(load(parent));
  return under !== undefined && under.fields.deviceId !== device ? UNDER_ANOTHERS_REFUSAL : null;
};

/** How far a team's own device reaches for a write: itself. It hosts what
 * it writes and starts chats nowhere else, whatever a machine that reaches
 * a person's devices may. */
export const teamDeviceReach: RunnerReach = "isolated";

/** How far one of the team's machines reaches for this write. A member's
 * chat, and one started from it, is its host's to write: a machine that
 * reaches the team's other devices reaches such a chat on another of them
 * as a sandbox would, to rename, put away or delete one started from a chat
 * it hosts, and for nothing else. */
export const hostedReach = (reach: RunnerReach, before: Row | undefined, op: Op, load: (id: string) => Row | undefined): RunnerReach =>
  op.kind === "chats" && memberChat(before, load) !== undefined ? "isolated" : reach;

/** A write to a chat by one of the team's own machines as the room applies
 * it, once it was not refused: never with a word on whose the chat is, so
 * what was sent along unchanged takes no clock of the machine's; and a new
 * chat started from a member's saying it is that member's, as its parent
 * does. */
export const stampHosted = (op: Op, before: Row | undefined, load: (id: string) => Row | undefined): Op => {
  if (op.kind !== "chats" || op.set === undefined) return op;
  const hosted: Op = { ...op, set: without(op.set, STAMPED_CHAT_FIELDS), ...(op.clocks ? { clocks: without(op.clocks, STAMPED_CHAT_FIELDS) } : {}) };
  const live = before !== undefined && !before.deleted;
  const from = live || op.op !== "upsert" ? undefined : startedFrom(op, load);
  const whose = text(from?.fields.memberId);
  if (whose === undefined) return hosted;
  const name = text(from?.fields.memberName);
  return { ...hosted, set: { ...hosted.set, memberId: whose, ...(name === undefined ? {} : { memberName: name }) } };
};
