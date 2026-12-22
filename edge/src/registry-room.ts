import { forward } from "./forward";
import { collectSkills, mergeSkill, references, skillBlob } from "./skill-blobs";
import { applyOp, encodeHlc, maxClock, validateKindFields, validateShape, type Op, type Row } from "./registry-core";
import {
  NO_SCOPE,
  chatHost,
  hostedBy,
  isRunnerReach,
  parentOf,
  runnerCanSee,
  runnerOpRefusal,
  runnerSettled,
  type RunnerReach,
  type RunnerScope
} from "./registry-runner";
import {
  agentHost,
  atLeast,
  awaitedParent,
  grantId,
  grantedLevel,
  hostedOpRefusal,
  hostedReach,
  memberChat,
  memberHears,
  memberOpRefusal,
  memberRows,
  memberSettled,
  memberUses,
  memberView,
  stampHosted,
  teamDeviceOpRefusal,
  teamDeviceReach,
  stampMember,
  type MemberView,
  type TeamFacts
} from "./registry-member";
import {
  MEMBER_ADMIT_PATH,
  MEMBER_DROP_PATH,
  MEMBER_KEEPS_PATH,
  MEMBER_TURN_PATH,
  type MemberAdmitted,
  type MemberKeeps,
  type MemberTurn
} from "./member-access";
import { MemberConsents } from "./registry-consents";
import { gatedChat } from "./runner-access";
import { isEnrolledDevice, isServerDevice } from "./servers";
import { EVERYONE, TEAM_ROLE_KEPT_MS, isMemberId, isTeamDevice, isTeamOwner, memberKey, memberNameOf } from "./team";
import { isProjectDevice, isCloudAgentDevice, validAgentId } from "./cloud/policy";
import { PROJECT_EPOCH, REACH_REVOKED, RUNNER_DROP_PATH, type RunnerDrop } from "./runner-revocation";
import { isSandboxDevice, sandboxRowRefusal, type SandboxRunner } from "./runner-authority";
import { SandboxRunners } from "./registry-sandboxes";
import { TeamDevices } from "./registry-team-devices";
import {
  AUTH_USER_HEADER,
  MEMBER_HEADER,
  MEMBER_NAME_HEADER,
  MEMBER_ROLE_HEADER,
  RUNNER_ACCOUNT_HEADER,
  RUNNER_DEVICE_HEADER,
  apnsConfig,
  type Env
} from "./env";
import { isDeadToken, sendApns, type ApnsEnvironment } from "./apns";
import { WriteMeter } from "./write-meter";
import { MAX_UNFLUSHED_OUTCOMES, capMemberOutcomes, memberDevice, outcomeKey, type PushOutcome } from "./push-outcomes";
import {
  apnsPayload,
  chatForNotification,
  notificationFor,
  parsePrefs,
  type Category,
  type PushPrefs
} from "./push-notify";
import { requestCollapseId, requestNoteFor, requestPayload, requestRowRefusal, takeRequestNotes, type RequestNote } from "./request-pushes";

const RUNNER_FULL_TRIES = 3;
const cloudAgentKey = (device: string): string => `cloudAgent:${device}`;
const runnerSentKey = (device: string): string => `runnerSentAll:${device}`;
// Legacy runnerReach entries cannot distinguish a default from a choice.
const projectChoiceKey = (device: string): string => `projectChoice:${device}`;
const projectChildKey = (device: string): string => `projectChild:${device}`;
const runnerEpochKey = (device: string): string => `runnerEpoch:${device}`;
const memberEpochKey = (member: string): string => `memberEpoch:${member}`;
const memberLeftKey = (member: string): string => `memberLeft:${member}`;
/** When a member whose place in the team changed is asked again who they
 * are: every socket of theirs is closed once more then. */
const memberAskKey = (member: string): string => `memberAsk:${member}`;
/** The kinds whose change may change what a member reads or reaches. */
const MEMBER_REACH_KINDS = new Set(["agentGrants", "agents"]);
const MAX_DROPS_PER_CALL = 200;
const REACH_CHANGED = 1012;

const DAY_MS = 24 * 60 * 60 * 1000;
const TOMBSTONE_RETAIN_MS = 30 * DAY_MS;
const MAX_BATCH_OPS = 500;
const MAX_FRAME_BYTES = 1_000_000;
const BOOKKEEPING_FLUSH_MS = 5 * 60_000;

interface SocketState {
  userId: string;
  device: string;
  ready?: boolean;
  runner?: string;
  projectEpoch?: number;
  runnerAccount?: string;
  /** The member of the team whose registry this is, for a socket that is
   * one's and not a device of the team's. */
  member?: string;
  /** Whether that member read as an admin when the socket opened: what it
   * is sent, never what it may write. */
  memberAdmin?: true;
  /** What that member was called when the socket opened, by the worker's
   * reading of their login: what a chat they start here says of them. */
  memberName?: string;
}

/** Who a push is from where it is a team's member: an admin only where
 * the worker asked just now, so never on a socket, which outlives that. */
interface PushingMember {
  member: string;
  admin: boolean;
  name?: string;
}

/** What the worker said a member is called, as a chat's row may hold it. */
const sentMemberName = (request: Request): string | undefined => {
  try {
    return memberNameOf(decodeURIComponent(request.headers.get(MEMBER_NAME_HEADER) ?? ""));
  } catch {
    return undefined;
  }
};

interface RejectedOp {
  kind: string;
  id: string;
  error: string;
}

interface WireOp extends Op {}

interface PushRefusal {
  ok: false;
  code: string;
  message: string;
  batch?: string;
  permanent?: true;
}

const refusedBatch = (refusal: PushRefusal): { batch?: string; permanent?: true } =>
  refusal.permanent ? { batch: refusal.batch, permanent: true } : {};

interface RunnerView {
  reach: RunnerReach;
  scope: RunnerScope;
}

interface PushTarget {
  device: string;
  token: string;
  environment: ApnsEnvironment;
  prefs: PushPrefs;
}

interface Notification {
  chatId: string;
  title: string;
  category: Category;
}

interface PushLogEntry {
  at: number;
  /** The chat it was for; empty for a request's. */
  chatId: string;
  /** The request it was for (request-pushes.ts). */
  requestId?: string;
  category: Category | "request";
  device: string;
  result: string;
}

const TOKEN_RE = /^[0-9a-fA-F]{32,512}$/;
const ID_RE = /^[A-Za-z0-9_-]{1,128}$/;
const PUSH_LOG_MAX = 30;

export class RegistryRoom implements DurableObject {
  private readonly ctx: DurableObjectState;
  private readonly env: Env;
  private readonly presence = new Map<string, number>();

  private freshPresence(): Map<string, number> {
    const cutoff = Date.now() - 150_000;
    for (const [device, at] of this.presence) {
      if (at < cutoff) this.presence.delete(device);
    }
    return this.presence;
  }
  private readonly reopenedRooms = new Map<string, Set<string>>();
  private readonly sql: WriteMeter;
  private readonly unflushedOutcomes = new Map<string, PushOutcome>();
  private readonly sandboxes: SandboxRunners;
  private readonly teamDevices: TeamDevices;
  private readonly consents: MemberConsents;
  /** When the room last told the person's phones of requests
   * (`takeRequestNotes`). */
  private readonly requestNotesSent: number[] = [];
  private flushAt?: number;

  constructor(ctx: DurableObjectState, env: Env) {
    this.ctx = ctx;
    this.env = env;
    this.sql = new WriteMeter(ctx.storage.sql);
    this.sql.exec(
      "CREATE TABLE IF NOT EXISTS rows (kind TEXT NOT NULL, id TEXT NOT NULL, seq INTEGER NOT NULL, deleted INTEGER NOT NULL, del_hlc TEXT, fields TEXT NOT NULL, clocks TEXT NOT NULL, PRIMARY KEY (kind, id))"
    );
    this.sql.exec("CREATE INDEX IF NOT EXISTS rows_seq ON rows (seq)");
    this.sql.exec(
      "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)"
    );
    this.sql.exec(
      "CREATE TABLE IF NOT EXISTS push_targets (device TEXT PRIMARY KEY, token TEXT NOT NULL, environment TEXT NOT NULL, prefs TEXT NOT NULL, updated_at INTEGER NOT NULL)"
    );
    this.sql.exec(
      "CREATE TABLE IF NOT EXISTS runner_rooms (device TEXT NOT NULL, room TEXT NOT NULL, PRIMARY KEY (device, room))"
    );
    this.sql.exec(
      "CREATE TABLE IF NOT EXISTS member_rooms (member TEXT NOT NULL, room TEXT NOT NULL, PRIMARY KEY (member, room))"
    );
    // Whose each chat of a team's first was. A chat's room is named by the
    // chat's id alone and outlives its row, and the rows forget a deletion
    // after a while: this never does, so an id stays its first member's.
    this.sql.exec("CREATE TABLE IF NOT EXISTS member_chats (id TEXT PRIMARY KEY, member TEXT NOT NULL)");
    this.sql.exec("CREATE INDEX IF NOT EXISTS member_chats_by_member ON member_chats (member)");
    // Which machine hosted a row when it was deleted, for as long as its
    // tombstone is kept: the tombstone holds no fields, and who sends that
    // deletion again is told it is done only where it was theirs
    // (`runnerSettled`).
    this.sql.exec("CREATE TABLE IF NOT EXISTS deleted_hosts (kind TEXT NOT NULL, id TEXT NOT NULL, device TEXT NOT NULL, PRIMARY KEY (kind, id))");
    this.sandboxes = new SandboxRunners({
      sql: this.sql,
      env,
      computer: (deviceId) => {
        const row = this.loadRow("devices", deviceId);
        return row !== undefined && !row.deleted;
      },
      claim: (userId, deviceId) => this.claimDeviceRoom(userId, deviceId),
      drop: (userId, deviceId, epoch) => this.dropRunnerSockets(userId, deviceId, epoch)
    });
    this.teamDevices = new TeamDevices({
      sql: this.sql,
      env,
      claim: (owner, deviceId) => this.claimDeviceRoom(owner, deviceId),
      drop: (owner, deviceId, epoch) => this.dropRunnerSockets(owner, deviceId, epoch),
      // A person's server is one of their computers, and they remove its
      // row as they do any of theirs; a team's has no one else to.
      forget: (owner, deviceId) => {
        if (isTeamOwner(owner)) this.forgetDevice(deviceId);
      }
    });
    this.consents = new MemberConsents({
      sql: this.sql,
      reach: (member, agentId) => {
        if (this.memberLeft(member)) return "none";
        const view = this.memberAgentView(member, agentId);
        return memberUses(view, agentId) ? "use" : view.levels.has(agentId) ? "see" : "none";
      },
      apps: (agentId) => allowedIntegrations(this.loadRow("agents", agentId))
    });
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
    for (const ws of ctx.getWebSockets()) {
      const state = ws.deserializeAttachment() as SocketState | null;
      if (state?.runner && isProjectDevice(state.runner) && state.projectEpoch !== this.runnerEpoch(state.runner)) {
        ws.close(REACH_CHANGED, "this Cloud chat's reach changed");
      }
    }
  }

  private getMeta(key: string): string | undefined {
    const rows = [...this.sql.exec("SELECT value FROM meta WHERE key = ?", key)];
    return rows[0]?.value as string | undefined;
  }

  private setMeta(key: string, value: string): void {
    this.sql.exec(
      "INSERT INTO meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
      key,
      value
    );
  }

  private seq(): number {
    const top = [...this.sql.exec("SELECT MAX(seq) AS top FROM rows")][0]?.top as number | null;
    return Math.max(top ?? 0, this.gcFloor(), Number(this.getMeta("seq") ?? "0"));
  }

  private gcFloor(): number {
    return Number(this.getMeta("gcFloor") ?? "0");
  }

  private loadRow(kind: string, id: string): Row | undefined {
    const rows = [
      ...this.sql.exec(
        "SELECT seq, deleted, del_hlc, fields, clocks FROM rows WHERE kind = ? AND id = ?",
        kind,
        id
      )
    ];
    const raw = rows[0];
    if (!raw) return undefined;
    return {
      kind,
      id,
      seq: raw.seq as number,
      deleted: (raw.deleted as number) === 1,
      ...(raw.del_hlc ? { delHlc: raw.del_hlc as string } : {}),
      fields: JSON.parse(raw.fields as string) as Row["fields"],
      clocks: JSON.parse(raw.clocks as string) as Row["clocks"]
    };
  }

  private saveRow(row: Row): void {
    this.sql.exec(
      "INSERT INTO rows (kind, id, seq, deleted, del_hlc, fields, clocks) VALUES (?, ?, ?, ?, ?, ?, ?) ON CONFLICT(kind, id) DO UPDATE SET seq = excluded.seq, deleted = excluded.deleted, del_hlc = excluded.del_hlc, fields = excluded.fields, clocks = excluded.clocks",
      row.kind,
      row.id,
      row.seq,
      row.deleted ? 1 : 0,
      row.delHlc ?? null,
      JSON.stringify(row.fields),
      JSON.stringify(row.clocks)
    );
  }

  private visible(rows: Row[], runner: string | undefined, view = runner === undefined ? undefined : this.runnerView(runner)): Row[] {
    if (runner === undefined || view === undefined) return rows;
    // Enrolled servers share the registry except for personal skills.
    if (isServerDevice(runner)) return rows.filter(row => row.kind !== "skills");
    const { reach, scope } = view;
    return rows.filter((row) => {
      if (!runnerCanSee(runner, row, reach, scope)) return false;
      if (row.kind !== "sessions" || row.deleted || !isCloudAgentDevice(runner)) return true;
      return scope.agentId !== undefined && this.cloudChatMatches(runner, scope.agentId, this.loadRow("chats", row.id));
    });
  }

  private runnerReach(device: string): RunnerReach {
    if (isEnrolledDevice(device)) return "devices";
    if (!isProjectDevice(device)) return "isolated";
    const chat = this.getMeta(projectChoiceKey(device))?.match(/^devices:([A-Za-z0-9_-]{1,128})$/)?.[1];
    return chat ? this.projectReach(device, chat) ?? "isolated" : "isolated";
  }

  private projectReach(device: string, chat: string): RunnerReach | undefined {
    if (!isProjectDevice(device) || this.getMeta(projectChildKey(device)) !== undefined) return;
    // A personal POST can precede publication of the chat. A published row
    // that names another host (or was deleted) cannot authorize this one.
    const row = this.loadRow("chats", chat);
    if (row && chatHost(row) !== device) return;
    return this.getMeta(projectChoiceKey(device)) === `devices:${chat}` ? "devices" : "isolated";
  }

  private projectGrants(): Map<string, string> {
    const grants = new Map<string, string>();
    for (const { key, value } of this.sql.exec<{ key: string; value: string }>(
      "SELECT key, value FROM meta WHERE key GLOB 'projectChoice:*' AND value GLOB 'devices:*'"
    )) {
      grants.set(key.slice("projectChoice:".length), value.slice("devices:".length));
    }
    return grants;
  }

  private runnerView(device: string): RunnerView {
    const reach = this.runnerReach(device);
    return { reach, scope: reach === "isolated" ? this.runnerScope(device) : NO_SCOPE };
  }

  private runnerEpoch(device: string): number {
    const epoch = Number(this.getMeta(runnerEpochKey(device)) ?? "0");
    return isProjectDevice(device) ? Math.max(epoch, PROJECT_EPOCH) : epoch;
  }

  private runnerBehind(device: string | undefined, cursor: number | null, full: boolean): boolean {
    if (device === undefined) return full;
    const key = runnerSentKey(device);
    const raw = this.getMeta(key);
    if (full) {
      if (raw === undefined) this.setMeta(key, JSON.stringify({ from: -1, sent: 0 }));
      return true;
    }
    if (cursor === null) return true;
    const record = raw === undefined ? undefined : (JSON.parse(raw) as { from: number; sent: number });
    if (record !== undefined && (cursor > record.from || record.sent >= RUNNER_FULL_TRIES)) return false;
    this.setMeta(key, JSON.stringify({ from: record?.from ?? cursor, sent: (record?.sent ?? 0) + 1 }));
    return true;
  }

  private agentRunsHere(device: string, agentId: string): boolean {
    const row = this.loadRow("agents", agentId);
    return !!row && !row.deleted && row.fields.runDeviceId === device;
  }

  private runnerScope(device: string): RunnerScope {
    if (isCloudAgentDevice(device)) {
      const agentId = this.getMeta(cloudAgentKey(device));
      return { ...NO_SCOPE, agentId, bound: !!agentId && this.agentRunsHere(device, agentId) };
    }
    const spaces = new Set<string>();
    const hosted = new Set<string>();
    const parents: [string, string, string][] = [];
    for (const raw of this.sql.exec<{ id: string; fields: string }>(
      "SELECT id, fields FROM rows WHERE kind = 'chats' AND deleted = 0"
    )) {
      try {
        const fields = JSON.parse(raw.fields) as Record<string, unknown>;
        if (fields.deviceId === device) {
          hosted.add(raw.id);
          if (typeof fields.spaceId === "string") spaces.add(fields.spaceId);
        }
        if (typeof fields.parentChatId === "string" && typeof fields.deviceId === "string") {
          parents.push([raw.id, fields.parentChatId, fields.deviceId]);
        }
      } catch {
      }
    }
    const children = new Set(parents.filter(([id, parent, target]) =>
      hosted.has(parent) && this.childOf(device, target, parent, id)).map(([id]) => id));
    return { spaces, children };
  }

  /** The chats that are no member's, by the chat each says it was
   * started from (`awaitedParent`). */
  private awaitedChats(): Map<string, string[]> {
    const awaited = new Map<string, string[]>();
    for (const raw of this.sql.exec<{ id: string; fields: string }>(
      "SELECT id, fields FROM rows WHERE kind = 'chats' AND deleted = 0"
    )) {
      try {
        const parent = awaitedParent(JSON.parse(raw.fields) as Row["fields"]);
        if (parent !== undefined) awaited.set(parent, [...(awaited.get(parent) ?? []), raw.id]);
      } catch {
      }
    }
    return awaited;
  }

  // parentChatId is writable chat data. Only CloudAccount can establish a
  // delegation, and only for the two machines it assigned to these chats.
  private childOf(device: string, target: string, parent: string, chat: string): boolean {
    if (isEnrolledDevice(device)) return true;
    return isProjectDevice(device) && isProjectDevice(target) &&
      this.getMeta(projectChildKey(target)) === `${device}:${parent}:${chat}`;
  }

  private delegatesTo(device: string, target: string): boolean {
    if (!isProjectDevice(device) || !isProjectDevice(target)) return false;
    const [from, parent, chat] = this.getMeta(projectChildKey(target))?.split(":") ?? [];
    if (from !== device || !parent || !chat || !this.childOf(device, target, parent, chat)) return false;
    const row = this.loadRow("chats", chat);
    return chatHost(row) === target && parentOf(row) === parent && chatHost(this.loadRow("chats", parent)) === device;
  }

  private knownDevice(device: string): boolean {
    const row = this.loadRow("devices", device);
    if (row && !row.deleted) return true;
    for (const raw of this.sql.exec<{ fields: string }>(
      "SELECT fields FROM rows WHERE kind = 'chats' AND deleted = 0"
    )) {
      try {
        if ((JSON.parse(raw.fields) as Record<string, unknown>).deviceId === device) return true;
      } catch {
      }
    }
    return false;
  }

  private cloudChatMatches(device: string, agentId: string, row: Row | undefined): boolean {
    return chatHost(row) === device && (row?.fields.agentId === undefined || row.fields.agentId === agentId);
  }

  private cloudWriteRefusal(device: string, scope: RunnerScope, before: Row | undefined, op: Op, chatNow: (id: string) => Row | undefined): string | null {
    if (op.kind !== "chats" && op.kind !== "sessions") return null;
    const refusal = "this chat belongs to another agent";
    if (!scope.bound || !scope.agentId) return refusal;
    if (op.kind === "chats") {
      // Check both sides so a write cannot remove a different binding.
      return [before?.fields.agentId, op.set?.agentId].some((id) => id !== undefined && id !== scope.agentId) ? refusal : null;
    }
    const chat = chatNow(op.id);
    // A batch may have just deleted the chat. Its persisted row still
    // identifies the agent for the matching session deletion.
    const host = op.op === "delete" && chat?.deleted ? this.loadRow("chats", op.id) : chat;
    return this.cloudChatMatches(device, scope.agentId, host) ? null : refusal;
  }

  private admitRunner(
    device: string,
    ask: { chat: string } | { target: string }
  ): { ok: boolean; epoch?: number } {
    // A machine that enrolls here, a sandbox, a team's device or a person's
    // server, is let in only while its record holds a key, and under that
    // record's epoch.
    const enrolls = isSandboxDevice(device) || isEnrolledDevice(device);
    const sandbox = isSandboxDevice(device) ? this.sandboxes.enrolled(device) : isEnrolledDevice(device) ? this.teamDevices.enrolled(device) : undefined;
    if (enrolls && sandbox === undefined) return { ok: false };
    const room = "chat" in ask ? `chat:${ask.chat}` : `device:${ask.target}`;
    if (isCloudAgentDevice(device)) {
      const agentId = this.getMeta(cloudAgentKey(device));
      if (!agentId) return { ok: false };
      if ("chat" in ask) {
        const row = this.loadRow("chats", gatedChat(ask.chat));
        if (!this.cloudChatMatches(device, agentId, row) || !this.agentRunsHere(device, agentId)) return { ok: false };
      } else if (ask.target !== device) return { ok: false };
      this.sql.exec("INSERT OR IGNORE INTO runner_rooms (device, room) VALUES (?, ?)", device, room);
      return { ok: true, epoch: this.runnerEpoch(device) };
    }
    let local = false;
    if ("chat" in ask) {
      const row = this.loadRow("chats", gatedChat(ask.chat));
      const host = chatHost(row);
      if (host === undefined) return { ok: false };
      const parent = parentOf(row);
      local = host === device || (parent !== undefined && this.childOf(device, host, parent, gatedChat(ask.chat)) &&
        chatHost(this.loadRow("chats", parent)) === device);
      // A team's devices are closed to each other, as a machine told to
      // keep to itself is: each reads the team's registry, and of a chat
      // another hosts, a member's or the team's own, neither its room nor
      // its blobs.
      if (!local && (isTeamDevice(device) || this.runnerReach(device) === "isolated")) return { ok: false };
    } else {
      if (sandbox && ask.target === device) return this.admitSandbox(sandbox, room);
      // Nor the room of another of the team's devices: nothing is handed
      // from one to another, so none calls or nudges another.
      if (isTeamDevice(device)) return { ok: false };
      local = ask.target === device || this.delegatesTo(device, ask.target);
      if (!local && (this.runnerReach(device) === "isolated" || !this.knownDevice(ask.target))) return { ok: false };
    }
    if (sandbox) return this.admitSandbox(sandbox, room);
    // Keep own rooms open when isolating, but close them on deletion.
    const key = local ? "local:" + room : room;
    this.reopenedRooms.get(device)?.add(key);
    this.sql.exec("INSERT OR IGNORE INTO runner_rooms (device, room) VALUES (?, ?)", device, key);
    return { ok: true, epoch: this.runnerEpoch(device) };
  }

  /** Track the actual room under the current enrollment, including tool rooms. */
  private admitSandbox(sandbox: Pick<SandboxRunner, "deviceId" | "createdAt" | "enrolledAt">, room: string): { ok: true; epoch: number } {
    this.sql.exec("INSERT OR IGNORE INTO runner_rooms (device, room) VALUES (?, ?)", sandbox.deviceId, room);
    return { ok: true, epoch: sandbox.enrolledAt ?? sandbox.createdAt };
  }

  /** Makes the device room of a machine that enrolls here its owner's, when
   * its record is made and before the machine comes. A device room is named
   * by its device alone and one nobody owns yet is whoever's hosts it first,
   * so without this anyone who learnt the id could take the room and the
   * machine would be refused in it for good. `false` where the room is
   * another's already: the id names a device kept elsewhere. */
  private async claimDeviceRoom(owner: string, device: string): Promise<boolean> {
    const ns = this.env.DEVICE_ROOMS;
    const reply = await ns
      .get(ns.idFromName(`d2/${device}`))
      .fetch(new Request("https://device/claim", { method: "POST", headers: { [AUTH_USER_HEADER]: owner } }));
    if (reply.status === 403) return false;
    if (!reply.ok) throw new Error(`device room ${reply.status}`);
    return true;
  }

  private disconnectProject(userId: string, device: string): Promise<number> {
    const epoch = this.runnerEpoch(device) + 1;
    this.setMeta(runnerEpochKey(device), String(epoch));
    return this.dropRunnerSockets(userId, device, epoch);
  }

  private async dropRunnerSockets(userId: string, device: string, epoch: number): Promise<number> {
    for (const socket of this.ctx.getWebSockets()) {
      if ((socket.deserializeAttachment() as SocketState | null)?.runner !== device) continue;
      try {
        socket.close(REACH_REVOKED, "this machine was removed");
      } catch {
      }
    }
    this.sql.exec("DELETE FROM meta WHERE key = ?", runnerSentKey(device));
    return this.dropFromRooms(userId, { device, epoch });
  }

  private async setRunnerReach(userId: string, device: string, reach: RunnerReach, chatId: string): Promise<number> {
    if (this.runnerReach(device) !== reach) {
      this.setMeta(runnerEpochKey(device), String(this.runnerEpoch(device) + 1));
      // The first pull from a new machine can carry a pre-existing cursor.
      // Leave it uninitialised until that cursor arrives.
      if (this.getMeta(runnerSentKey(device)) !== undefined) {
        this.setMeta(runnerSentKey(device), JSON.stringify({ from: this.seq(), sent: 0 }));
      }
      for (const socket of this.ctx.getWebSockets()) {
        if ((socket.deserializeAttachment() as SocketState | null)?.runner !== device) continue;
        try {
          socket.close(REACH_CHANGED, "this Cloud chat's reach changed");
        } catch {
        }
      }
    }
    this.setMeta(projectChoiceKey(device), `${reach}:${chatId}`);
    if (reach !== "isolated") return 0;
    return this.dropFromRooms(userId, { device, epoch: this.runnerEpoch(device) }, true);
  }

  private async dropFromRooms(userId: string, drop: RunnerDrop, keepLocal = false): Promise<number> {
    const { device } = drop;
    // A move has no caller to request another page. Drain every page, but
    // keep tracking any fresh admission made while an old drop is in flight.
    const reopened = isProjectDevice(device) && !keepLocal ? new Set<string>() : undefined;
    if (reopened) this.reopenedRooms.set(device, reopened);
    const where = keepLocal ? "device = ? AND room NOT LIKE 'local:%'" : "device = ?";
    let after = "";
    let failed = 0;
    try {
      for (;;) {
        const rooms = [...this.sql.exec<{ room: string }>(
          `SELECT room FROM runner_rooms WHERE ${where} AND room > ? ORDER BY room LIMIT ?`, device, after, MAX_DROPS_PER_CALL
        )].map(raw => raw.room);
        const results = await Promise.allSettled(rooms.map(room => this.dropRunner(userId, room.replace(/^local:/, ""), drop)));
        if (isProjectDevice(device) && this.runnerEpoch(device) !== drop.epoch) return 0;
        rooms.forEach((room, i) => {
          const result = results[i];
          if (result?.status === "rejected") {
            failed++;
            console.warn("registry: closing a runner out of a room failed", room, String(result.reason));
          } else if (!reopened?.has(room)) {
            this.sql.exec("DELETE FROM runner_rooms WHERE device = ? AND room = ?", device, room);
          }
        });
        if (!reopened) return [...this.sql.exec<{ n: number }>(`SELECT COUNT(*) AS n FROM runner_rooms WHERE ${where}`, device)][0]?.n ?? 0;
        if (rooms.length < MAX_DROPS_PER_CALL) return failed;
        after = rooms[rooms.length - 1]!;
      }
    } finally {
      if (reopened && this.reopenedRooms.get(device) === reopened) this.reopenedRooms.delete(device);
    }
  }

  private async dropRunner(userId: string, room: string, drop: RunnerDrop): Promise<void> {
    const [kind, id] = [room.slice(0, room.indexOf(":")), room.slice(room.indexOf(":") + 1)];
    const ns = kind === "chat" ? this.env.CHAT_ROOMS : this.env.DEVICE_ROOMS;
    const stub = ns.get(ns.idFromName(kind === "chat" ? `chat2/${id}` : `d2/${id}`));
    const reply = await stub.fetch(
      new Request(`https://room${RUNNER_DROP_PATH}`, {
        method: "POST",
        headers: { [AUTH_USER_HEADER]: userId, "content-type": "application/json" },
        body: JSON.stringify(drop)
      })
    );
    if (!reply.ok) throw new Error(`room ${reply.status}`);
  }

  private memberEpoch(member: string): number {
    return Number(this.getMeta(memberEpochKey(member)) ?? "0");
  }

  /** Whether the member left the team a moment ago. The worker asks WorkOS
   * who is in the team and keeps the answer a minute, so one that didn't
   * hear of the leaving still sends them on in the team's name. For that
   * minute they are let into nothing here, whatever a worker says: or what
   * they opened then would stay open after it. */
  private memberLeft(member: string, now = Date.now()): boolean {
    const at = this.getMeta(memberLeftKey(member));
    if (at === undefined) return false;
    if (now - Number(at) < TEAM_ROLE_KEPT_MS) return true;
    this.sql.exec("DELETE FROM meta WHERE key = ?", memberLeftKey(member));
    return false;
  }

  /** The member a chat's id was first a chat of. */
  private firstMember(chat: string): string | undefined {
    return [...this.sql.exec<{ member: string }>("SELECT member FROM member_chats WHERE id = ?", chat)][0]?.member;
  }

  /** The machine that hosted a row when it was deleted, while its tombstone is kept. */
  private deletedHost(kind: string, id: string): string | undefined {
    return [...this.sql.exec<{ device: string }>("SELECT device FROM deleted_hosts WHERE kind = ? AND id = ?", kind, id)][0]?.device;
  }

  /** What the rules for a team's members ask of the room (registry-member.ts). */
  private readonly facts: TeamFacts = {
    firstMember: (chat) => this.firstMember(chat),
    keptDevice: (device) => isTeamDevice(device) && this.teamDevices.get(device) !== undefined
  };

  /** What a member reads here, with every chat that ever was theirs. */
  private viewOf(member: string, admin: boolean, rows: readonly Row[]): MemberView {
    const had = new Set([...this.sql.exec<{ id: string }>("SELECT id FROM member_chats WHERE member = ?", member)].map((raw) => raw.id));
    return memberView(member, admin, rows, had);
  }

  /** The whole of what a member reads here. A member is always sent all of
   * it: what they read changes with what they are granted, which no cursor
   * of theirs can know. */
  private memberState(member: string, admin: boolean, all = this.rowsSince(0), view = this.viewOf(member, admin, all)) {
    return {
      seq: this.seq(),
      full: true,
      gcFloor: this.gcFloor(),
      rows: memberRows(view, all),
      presence: Object.fromEntries([...this.freshPresence()].filter(([device]) => memberHears(view, device)))
    };
  }

  /** The rows that say which agents a member was given, and so which of
   * the team's machines they hear of. */
  private reachRows(): Row[] {
    return [
      ...this.sql.exec("SELECT kind, id, seq, deleted, del_hlc, fields, clocks FROM rows WHERE kind IN ('agents', 'agentGrants') AND deleted = 0")
    ].map(rowOf);
  }

  /** Tells every socket that `device` is there: a person's devices and a
   * team's machines of each, a team's member only of a machine an agent
   * they were given is on, in the frame a person's devices are sent. That
   * it stopped is never said; whoever listens counts the silence. */
  private sayPresence(device: string, at: number, except?: WebSocket): void {
    let reach: Row[] | undefined;
    const hears = new Map<string, boolean>();
    for (const socket of this.ctx.getWebSockets()) {
      if (socket === except) continue;
      const state = socket.deserializeAttachment() as SocketState | null;
      if (!state?.ready) continue;
      if (state.runner && isCloudAgentDevice(state.runner) && state.runner !== device) continue;
      if (state.member !== undefined && state.memberAdmin !== true) {
        let heard = hears.get(state.member);
        if (heard === undefined) {
          reach ??= this.reachRows();
          heard = memberHears(memberView(state.member, false, reach), device);
          hears.set(state.member, heard);
        }
        if (!heard) continue;
      }
      send(socket, { t: "presence", device, at });
    }
  }

  /** The grants that say what a member was given of an agent. */
  private grantsOf(member: string, agentId: string): (Row | undefined)[] {
    return [this.loadRow("agentGrants", grantId(agentId, member)), this.loadRow("agentGrants", grantId(agentId, EVERYONE))];
  }

  /** What a member reads of one agent: whether they reach it, how far, and
   * whether it is put away. */
  private memberAgentView(member: string, agentId: string): MemberView {
    const rows = [this.loadRow("agents", agentId), ...this.grantsOf(member, agentId)].filter((row) => row !== undefined);
    return memberView(member, false, rows);
  }

  /** The agent of the chat a member opened, where `chat` is in a thread of
   * theirs. */
  private memberChatAgent(member: string, chat: string): string | undefined {
    const root = memberChat(this.loadRow("chats", chat), (id) => this.loadRow("chats", id));
    const agentId = root?.fields.agentId;
    return root === undefined || root.fields.memberId !== member || typeof agentId !== "string" ? undefined : agentId;
  }

  /** Whether the chat is this member's and they may still use its agent. */
  private memberReaches(member: string, chat: string): boolean {
    if (this.memberLeft(member)) return false;
    const agentId = this.memberChatAgent(member, chat);
    return agentId !== undefined && memberUses(this.memberAgentView(member, agentId), agentId);
  }

  /** Whether the chat is this member's to read and no more: its agent was
   * put away, and they were given it to use. What was said there stays
   * theirs to read; once the agent is taken from them, or removed, it is
   * closed to them like any chat they no longer reach. */
  private memberReads(member: string, chat: string): boolean {
    const agentId = this.memberChatAgent(member, chat);
    if (agentId === undefined || this.memberLeft(member)) return false;
    const agent = this.loadRow("agents", agentId);
    if (agent === undefined || agent.deleted || agent.fields.archived !== true) return false;
    return atLeast(grantedLevel(member, this.grantsOf(member, agentId)), "use");
  }

  /** Whether the chat is in this member's thread, with an agent that is
   * there and that they may no longer use: closed to them, and theirs to
   * tidy away (`memberOpRefusal`). They are told so, and nothing they did
   * not know: the chat is in their list. A chat whose agent was put away or
   * removed is none, and neither is one of a person who left. */
  private memberUsesNoMore(member: string, chat: string): boolean {
    const agentId = this.memberChatAgent(member, chat);
    if (agentId === undefined || this.memberLeft(member)) return false;
    const agent = this.loadRow("agents", agentId);
    return agent !== undefined && !agent.deleted && agent.fields.archived !== true && !memberUses(this.memberAgentView(member, agentId), agentId);
  }

  /** What a member keeps in the team: whether any of its agents, and, of a
   * device, whether it is one of the team's own and an agent they keep
   * lives or runs on it. */
  private memberKeeps(member: string, device?: string): MemberKeeps {
    if (this.memberLeft(member)) return { manages: false, left: true };
    const rows = this.reachRows();
    const view = memberView(member, false, rows);
    const kept = rows.filter((row) => row.kind === "agents" && view.levels.get(row.id) === "manage");
    if (device === undefined) return { manages: kept.length > 0 };
    return {
      manages: kept.length > 0,
      device: {
        known: isTeamDevice(device) && this.teamDevices.get(device) !== undefined,
        keeps: kept.some((agent) => agent.fields.homeDeviceId === device || agent.fields.runDeviceId === device)
      }
    };
  }

  /** Whose turn a team's device runs in `chat`: the member the room stamped
   * on the row, where the chat is one this device hosts and it is still
   * enrolled. A device says only which chat; the rest is read here. A chat
   * started from a member's says whose it is too, and is none they asked
   * in: only the chat they opened answers. And only where its agent runs on
   * this device, by the agent's own row: asked apart from what a chat's row
   * keeps (`hostedOpRefusal`), so a device reads for no agent of another's
   * however a chat came to name one. */
  private memberTurn(device: string, chat: string): MemberTurn {
    if (!isTeamDevice(device) || this.teamDevices.enrolled(device) === undefined) return { ok: false };
    const row = this.loadRow("chats", chat);
    const member = row?.fields.memberId;
    const agentId = row?.fields.agentId;
    if (chatHost(row) !== device || parentOf(row) !== undefined) return { ok: false };
    if (typeof member !== "string" || !isMemberId(member) || typeof agentId !== "string") return { ok: false };
    const agent = this.loadRow("agents", agentId);
    if (agent === undefined || agent.deleted || agentHost(agent) !== device) return { ok: false };
    const consented = this.consents.apps(member, agentId);
    return {
      ok: true,
      member,
      agentId,
      uses: this.memberReaches(member, chat),
      consents: consented !== undefined,
      integrations: allowedIntegrations(agent),
      consented: consented ?? []
    };
  }

  /** Lets a member into a chat room of theirs, remembering the room so
   * that losing the agent closes them out of it. */
  private admitMember(member: string, chat: string, room: string): MemberAdmitted {
    if (gatedChat(room) !== chat) return { ok: false };
    if (!this.memberReaches(member, chat)) {
      // Read by one request at a time, each asked for here: no socket is
      // held there, so there is no room to remember closing them out of.
      if (this.memberReads(member, chat)) return { ok: false, reads: true, epoch: this.memberEpoch(member) };
      return this.memberUsesNoMore(member, chat) ? { ok: false, noRight: true } : { ok: false };
    }
    this.sql.exec("INSERT OR IGNORE INTO member_rooms (member, room) VALUES (?, ?)", member, room);
    const row = this.loadRow("chats", chat);
    // The chat they opened is theirs to write. One started from it they
    // read, and so what a tool started in any chat of the thread: a room
    // of the chat's that is not the chat's own. A chat started from another
    // stays so once that one is deleted, though the thread then begins at it.
    const opened = room === chat && parentOf(row) === undefined && memberChat(row, (id) => this.loadRow("chats", id))?.id === chat;
    const host = chatHost(row);
    return { ok: true, epoch: this.memberEpoch(member), ...(opened ? {} : { started: true }), ...(host === undefined ? {} : { host }) };
  }

  /** Closes members out of the chat rooms they no longer reach, after what
   * members are granted changed; with `gone`, closes that member out of
   * every room. A room is forgotten once it has closed them out, so one
   * that couldn't be reached is tried again at the next change. Says how
   * many are still to close. */
  private async dropLapsedMembers(owner: string, gone?: string): Promise<number> {
    const lapsed = [...this.sql.exec<{ member: string; room: string }>("SELECT member, room FROM member_rooms")].filter(
      ({ member, room }) => (gone === undefined ? !this.memberReaches(member, gatedChat(room)) : member === gone)
    );
    const epochs = new Map<string, number>();
    for (const { member } of lapsed) {
      if (epochs.has(member)) continue;
      epochs.set(member, this.memberEpoch(member) + 1);
      this.setMeta(memberEpochKey(member), String(epochs.get(member)));
    }
    const results = await Promise.allSettled(
      lapsed.map(({ member, room }) => this.dropRunner(owner, `chat:${room}`, { device: memberKey(member), epoch: epochs.get(member)! }))
    );
    let pending = 0;
    lapsed.forEach(({ member, room }, i) => {
      if (results[i]?.status === "fulfilled") {
        this.sql.exec("DELETE FROM member_rooms WHERE member = ? AND room = ?", member, room);
      } else {
        pending += 1;
        console.warn("registry: closing a member out of a room failed", room, String((results[i] as PromiseRejectedResult).reason));
      }
    });
    return pending;
  }

  /** A person who left the team, or whose place in it changed: off this
   * registry and out of every chat room of the team's, at once. What one
   * who left let its agents do is void. */
  private async dropMember(owner: string, member: string, left: boolean): Promise<number> {
    if (left) {
      this.consents.forget(member);
      const now = Date.now();
      // Only the last minute's leavings are kept.
      this.sql.exec("DELETE FROM meta WHERE key LIKE 'memberLeft:%' AND CAST(value AS INTEGER) <= ?", now - TEAM_ROLE_KEPT_MS);
      this.setMeta(memberLeftKey(member), String(now));
    } else {
      // A worker that didn't hear of it takes them for what they were for
      // as long as it keeps a role, and a socket it opens for them reads as
      // that for as long as it stays open: so theirs are closed once more
      // when every worker asks again.
      this.setMeta(memberAskKey(member), String(Date.now() + TEAM_ROLE_KEPT_MS));
      await this.scheduleAlarm();
    }
    this.closeMember(member);
    return this.dropLapsedMembers(owner, member);
  }

  private closeMember(member: string): void {
    for (const socket of this.ctx.getWebSockets()) {
      if ((socket.deserializeAttachment() as SocketState | null)?.member !== member) continue;
      try {
        socket.close(REACH_REVOKED, "no longer in this team");
      } catch {
      }
    }
  }

  /** Closes the sockets of every member whose place changed a role's
   * keeping ago, so that they come back as what they are now. */
  private askMembersAgain(now = Date.now()): void {
    const due = [...this.sql.exec<{ key: string }>("SELECT key FROM meta WHERE key LIKE 'memberAsk:%' AND CAST(value AS INTEGER) <= ?", now)];
    for (const { key } of due) {
      this.closeMember(key.slice("memberAsk:".length));
      this.sql.exec("DELETE FROM meta WHERE key = ?", key);
    }
  }

  private nextMemberAsk(): number {
    const next = [...this.sql.exec<{ at: number | null }>("SELECT MIN(CAST(value AS INTEGER)) AS at FROM meta WHERE key LIKE 'memberAsk:%'")][0]?.at;
    return typeof next === "number" ? next : Infinity;
  }

  /** Whether a machine that enrolls here holds no key any more: it was
   * removed, or never came. */
  private unenrolled(device: string): boolean {
    if (isCloudAgentDevice(device)) return !this.getMeta(cloudAgentKey(device));
    if (isSandboxDevice(device)) return this.sandboxes.enrolled(device) === undefined;
    return isEnrolledDevice(device) && this.teamDevices.enrolled(device) === undefined;
  }

  /** Takes the row of a device that was removed out of the registry, and
   * that it was there, and tells everyone who reads of it. A team's device
   * writes its own row and nobody writes it for it, so once it is removed
   * the room does: the row would otherwise stay for good. The agents that
   * live on it are not touched. They name a device that is gone, which is
   * how who keeps them sees that they have nowhere to run. */
  private forgetDevice(device: string): void {
    this.presence.delete(device);
    const before = this.loadRow("devices", device);
    if (before === undefined || before.deleted) return;
    // Later than anything the device said of itself, by its own clock too.
    const said = Number((maxClock(before) ?? "").slice(0, 13)) || 0;
    const hlc = encodeHlc(Math.max(Date.now(), said + 1), 0, "room");
    const { row, changed } = applyOp(before, { kind: "devices", id: device, op: "delete", hlc });
    if (!changed || row === undefined) return;
    row.seq = this.seq() + 1;
    this.saveRow(row);
    if (this.env.REGISTRY_ROOM_WRITE_THROUGH === "1") this.setMeta("seq", String(row.seq));
    this.markBackupDirty();
    this.ctx.waitUntil(this.armFlush());
    this.sendRows([row], row.seq, false);
  }

  private forgetRunner(device: string): void {
    for (const key of [projectChoiceKey(device), projectChildKey(device), `runnerReach:${device}`, runnerSentKey(device)]) {
      this.sql.exec("DELETE FROM meta WHERE key = ?", key);
    }
    if (!isProjectDevice(device)) this.sql.exec("DELETE FROM meta WHERE key = ?", runnerEpochKey(device));
    this.sql.exec("DELETE FROM runner_rooms WHERE device = ?", device);
  }

  private rowsSince(cursor: number, devicesOnly = false): Row[] {
    const out: Row[] = [];
    for (const raw of this.sql.exec(
      "SELECT kind, id, seq, deleted, del_hlc, fields, clocks FROM rows WHERE seq > ?" +
        (devicesOnly ? " AND kind = 'devices' AND deleted = 0" : "") + " ORDER BY seq",
      cursor
    )) {
      out.push(rowOf(raw));
    }
    return out;
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    const userId = request.headers.get(AUTH_USER_HEADER);
    if (!userId) return json({ error: "unauthenticated" }, 401);
    const runner = request.headers.get(RUNNER_DEVICE_HEADER) || undefined;
    const runnerAccount = runner === undefined ? undefined : request.headers.get(RUNNER_ACCOUNT_HEADER) || undefined;
    if (runner !== undefined && !["/ws", "/rows", "/push"].includes(url.pathname)) {
      return json({ error: "forbidden" }, 403);
    }
    // A member of the team this registry is: a guest who syncs rows, as
    // the worker's team routes sent them (team-routes.ts).
    const member = request.headers.get(MEMBER_HEADER) || undefined;
    const memberAdmin = member !== undefined && request.headers.get(MEMBER_ROLE_HEADER) === "admin";
    const memberName = member === undefined ? undefined : sentMemberName(request);
    if (member !== undefined && (runner !== undefined || !["/ws", "/rows", "/push"].includes(url.pathname))) {
      return json({ error: "forbidden" }, 403);
    }
    if (member !== undefined && this.memberLeft(member)) {
      return json({ error: "left_team", message: "You are no longer in this team." }, 403);
    }
    if (runner !== undefined && isCloudAgentDevice(runner) && this.unenrolled(runner)) {
      return json({ error: "revoked" }, 403);
    }
    if (runner !== undefined && isSandboxDevice(runner) && this.sandboxes.enrolled(runner) === undefined) {
      return json({ error: "revoked", message: "This sandbox is not enrolled." }, 403);
    }
    if (runner !== undefined && isEnrolledDevice(runner) && this.teamDevices.enrolled(runner) === undefined) {
      return json({ error: "revoked", message: `This ${isTeamDevice(runner) ? "team device" : "server"} is not enrolled.` }, 403);
    }
    if (url.pathname.startsWith("/skill-put/") && request.method === "PUT") {
      const orgId = url.searchParams.get("org");
      if (isTeamOwner(userId) || runner || member || !orgId) return json({ error: "forbidden" }, 403);
      const path = "/skill-blob/" + url.pathname.slice("/skill-put/".length);
      return this.skillWrite(() => forward(this.env.REGISTRY_ROOMS, `reg1/${orgId}/${userId}`, request,
        { kind: "user", userId, orgId }, path, ""));
    }
    if (url.pathname.startsWith("/skill-blob/")) {
      if (isTeamOwner(userId) || runner || member) return json({ error: "forbidden" }, 403);
      const hash = url.pathname.slice("/skill-blob/".length);
      const transfer = () => skillBlob(request, this.env.BLOBS, userId, this.ctx.id.toString(), hash);
      if (request.method !== "PUT") return transfer();
      return this.skillWrite(async () => {
        const response = await transfer();
        if (response.ok && this.deadline("skillsDue") === undefined) {
          this.setMeta("skillsOwner", userId);
          this.setMeta("skillsDue", String(Date.now() + DAY_MS));
          await this.scheduleAlarm();
        }
        return response;
      });
    }
    const sandboxCall = await this.sandboxes.handle(request, url, userId);
    if (sandboxCall) return sandboxCall;
    const teamDeviceCall = await this.teamDevices.handle(request, url, userId);
    if (teamDeviceCall) return teamDeviceCall;
    const consentCall = isTeamOwner(userId) ? this.consents.handle(request, url) : undefined;
    if (consentCall) return consentCall;

    if (url.pathname === "/ws") {
      const device = runner ?? url.searchParams.get("device") ?? "";
      const pair = new WebSocketPair();
      this.ctx.acceptWebSocket(pair[1]);
      const state: SocketState = {
        userId,
        device,
        ...(runner ? { runner } : {}),
        ...(runner && isProjectDevice(runner) ? { projectEpoch: this.runnerEpoch(runner) } : {}),
        ...(runnerAccount ? { runnerAccount } : {}),
        ...(member ? { member } : {}),
        ...(memberAdmin ? { memberAdmin } : {}),
        ...(memberName ? { memberName } : {})
      };
      pair[1].serializeAttachment(state);
      return new Response(null, { status: 101, webSocket: pair[0] });
    }

    if (url.pathname === "/stats" && request.method === "GET") {
      const rowCount = [...this.sql.exec("SELECT COUNT(*) AS n FROM rows")][0]
        ?.n as number;
      const tombstones = [
        ...this.sql.exec("SELECT COUNT(*) AS n FROM rows WHERE deleted = 1")
      ][0]?.n as number;
      return json({
        seq: this.seq(),
        gcFloor: this.gcFloor(),
        rowCount,
        tombstones,
        connectedSockets: this.ctx.getWebSockets().length,
        pushOutcomes: this.mergedOutcomes(),
        lastBackupSeq: Number(this.getMeta("backupSeq") ?? "0"),
        lastGcAt: Number(this.getMeta("lastGcAt") ?? "0"),
        pushTargets: this.pushTargets().map((t) => ({ device: t.device, environment: t.environment, prefs: t.prefs })),
        pushConfigured: apnsConfig(this.env) !== undefined,
        pushLog: JSON.parse(this.getMeta("pushLog") ?? "[]") as PushLogEntry[],
        writesSinceStart: this.sql.snapshot()
      });
    }

    if (url.pathname === "/push-target") {
      const device = url.searchParams.get("device") ?? "";
      if (device === "") return json({ error: "bad_request", message: "device required" }, 400);
      if (request.method === "DELETE") {
        this.sql.exec("DELETE FROM push_targets WHERE device = ?", device);
        return json({ ok: true });
      }
      if (request.method === "POST") {
        let body: Record<string, unknown>;
        try {
          body = (await request.json()) as Record<string, unknown>;
        } catch {
          return json({ error: "bad_request", message: "malformed body" }, 400);
        }
        const token = typeof body.token === "string" ? body.token : "";
        const environment = body.environment === "sandbox" ? "sandbox" : body.environment === "production" ? "production" : undefined;
        if (!TOKEN_RE.test(token) || environment === undefined) {
          return json({ error: "bad_request", message: "token and environment required" }, 400);
        }
        this.sql.exec(
          "INSERT INTO push_targets (device, token, environment, prefs, updated_at) VALUES (?, ?, ?, ?, ?) ON CONFLICT(device) DO UPDATE SET token = excluded.token, environment = excluded.environment, prefs = excluded.prefs, updated_at = excluded.updated_at",
          device,
          token,
          environment,
          JSON.stringify(parsePrefs(body.prefs)),
          Date.now()
        );
        return json({ ok: true });
      }
    }

    if (url.pathname === "/rows" && request.method === "GET" && member !== undefined) {
      return json(this.memberState(member, memberAdmin));
    }

    if (url.pathname === "/rows" && request.method === "GET") {
      const sinceRaw = url.searchParams.get("since");
      const sinceNum = sinceRaw === null ? NaN : Number(sinceRaw);
      const cursor = Number.isInteger(sinceNum) && sinceNum >= 0 ? sinceNum : null;
      const device = runner ?? url.searchParams.get("device") ?? "";
      if (device !== "" && url.searchParams.get("beat") === "1") {
        const at = Date.now();
        this.presence.set(device, at);
        this.sayPresence(device, at);
      }
      const seq = this.seq();
      const gcFloor = this.gcFloor();
      const full = this.runnerBehind(runner, cursor, cursor === null || cursor < gcFloor || cursor > seq);
      return json({
        seq,
        full,
        gcFloor,
        rows: this.visible(this.rowsSince(full || cursor === null ? 0 : cursor, !runner && url.searchParams.get("devicesOnly") === "1"), runner),
        presence: runner && isCloudAgentDevice(runner) ? {} : Object.fromEntries(this.freshPresence())
      });
    }

    if (url.pathname === "/agent-host" && request.method === "GET" && !isTeamOwner(userId)) {
      const id = url.searchParams.get("agent");
      if (!validAgentId(id)) return json({ error: "bad_request" }, 400);
      const agent = this.loadRow("agents", id);
      return json({ deviceId: agent && !agent.deleted ? agent.fields.runDeviceId ?? null : null });
    }
    if (url.pathname === "/chat-host" && request.method === "GET") {
      const chat = url.searchParams.get("chat") ?? "";
      const row = this.loadRow("chats", chat);
      const deviceId = chatHost(row) ?? null;
      const agentId = row?.fields.agentId;
      if (deviceId && isCloudAgentDevice(deviceId) && validAgentId(agentId) && this.agentRunsHere(deviceId, agentId)) {
        return json({ deviceId, known: true, agentId, spaceId: row?.fields.spaceId });
      }
      return json({ deviceId, known: row !== undefined });
    }

    if (url.pathname === "/project-access" && request.method === "POST") {
      const { projects, target } = await request.json<{ projects: { device: string; chatId: string }[]; target?: string }>();
      const reaches: [string, RunnerReach][] = [];
      for (const { device, chatId } of projects) {
        const reach = this.projectReach(device, chatId);
        if (reach) reaches.push([device, reach]);
      }
      const parent = projects[0]?.device;
      return json({ reaches, delegated: !!parent && !!target && this.delegatesTo(parent, target) });
    }
    if (url.pathname === "/runner-reach" && request.method === "POST") {
      const body = (await request.json().catch(() => null)) as {
        device?: unknown; reach?: unknown; agentId?: unknown; chatId?: unknown; parentChatId?: unknown; parentDeviceId?: unknown
      } | null;
      const device = typeof body?.device === "string" ? body.device : "";
      if (!ID_RE.test(device) || !isRunnerReach(body?.reach)) return json({ error: "bad_request" }, 400);
      if (isCloudAgentDevice(device)) {
        if (body.reach !== "isolated" || !validAgentId(body.agentId)) return json({ error: "bad_request" }, 400);
        this.setMeta(cloudAgentKey(device), body.agentId);
        this.setMeta(runnerEpochKey(device), String(Date.now()));
        return json({ pending: await this.dropRunnerSockets(userId, device, this.runnerEpoch(device)) });
      }
      if (!isProjectDevice(device) || isTeamOwner(userId) || typeof body.chatId !== "string" || !ID_RE.test(body.chatId)) {
        return json({ error: "bad_request" }, 400);
      }
      if (body.parentChatId !== undefined || body.parentDeviceId !== undefined) {
        if (body.reach !== "isolated" || typeof body.parentChatId !== "string" || !ID_RE.test(body.parentChatId) ||
            typeof body.parentDeviceId !== "string" || !ID_RE.test(body.parentDeviceId) || !isProjectDevice(body.parentDeviceId)) {
          return json({ error: "bad_request" }, 400);
        }
        this.setMeta(projectChildKey(device), `${body.parentDeviceId}:${body.parentChatId}:${body.chatId}`);
      }
      if (body.reach === "devices" && this.getMeta(projectChildKey(device)) !== undefined) return json({ error: "forbidden" }, 403);
      if (body.reach === "devices" && !this.projectReach(device, body.chatId)) return json({ error: "host_changed" }, 409);
      return json({ pending: await this.setRunnerReach(userId, device, body.reach, body.chatId) });
    }
    if (url.pathname === "/runner-forget" && request.method === "POST") {
      const body = (await request.json().catch(() => null)) as { device?: unknown; disconnectOnly?: boolean } | null;
      const device = typeof body?.device === "string" ? body.device : "";
      if (!ID_RE.test(device)) return json({ error: "bad_request" }, 400);
      if (body?.disconnectOnly === true) {
        if (!isProjectDevice(device)) return json({ error: "bad_request" }, 400);
        const pending = await this.disconnectProject(userId, device);
        return json(pending ? { pending } : { ok: true });
      }
      if (isCloudAgentDevice(device)) {
        this.sql.exec("DELETE FROM meta WHERE key = ?", cloudAgentKey(device));
        this.forgetDevice(device);
        const pending = await this.dropRunnerSockets(userId, device, this.runnerEpoch(device) + 1);
        if (pending) return json({ pending });
      } else if (isProjectDevice(device)) {
        this.sql.exec("DELETE FROM meta WHERE key IN (?, ?)", projectChoiceKey(device), projectChildKey(device));
        const pending = await this.disconnectProject(userId, device);
        if (pending) return json({ pending });
      }
      this.forgetRunner(device);
      return json({ ok: true });
    }

    if (url.pathname === "/runner-active" && request.method === "GET") {
      const device = url.searchParams.get("device") ?? "";
      const record = isSandboxDevice(device) ? this.sandboxes.enrolled(device) : this.teamDevices.enrolled(device);
      return record?.enrolledAt !== undefined && String(record.enrolledAt) === url.searchParams.get("at")
        ? new Response(null, { status: 204 })
        : json({ error: "revoked" }, 403);
    }
    if (url.pathname === "/runner-admit" && request.method === "GET") {
      const device = url.searchParams.get("device") ?? "";
      const chat = url.searchParams.get("chat");
      const target = url.searchParams.get("target");
      if (!ID_RE.test(device) || (chat === null) === (target === null)) return json({ error: "bad_request" }, 400);
      return json(this.admitRunner(device, chat !== null ? { chat } : { target: target! }));
    }

    if (url.pathname === MEMBER_ADMIT_PATH && request.method === "GET") {
      const who = url.searchParams.get("member") ?? "";
      const chat = url.searchParams.get("chat") ?? "";
      const room = url.searchParams.get("room") ?? chat;
      if (who === "" || !ID_RE.test(chat) || !ID_RE.test(room)) return json({ error: "bad_request" }, 400);
      return json(this.admitMember(who, chat, room));
    }
    if (url.pathname === MEMBER_TURN_PATH && request.method === "GET") {
      const device = url.searchParams.get("device") ?? "";
      const chat = url.searchParams.get("chat") ?? "";
      if (!ID_RE.test(device) || !ID_RE.test(chat)) return json({ error: "bad_request" }, 400);
      return json(this.memberTurn(device, chat));
    }
    if (url.pathname === MEMBER_KEEPS_PATH && request.method === "GET" && isTeamOwner(userId)) {
      const who = url.searchParams.get("member") ?? "";
      const device = url.searchParams.get("device");
      if (who === "" || (device !== null && !ID_RE.test(device))) return json({ error: "bad_request" }, 400);
      return json(this.memberKeeps(who, device ?? undefined));
    }
    if (url.pathname === MEMBER_DROP_PATH && request.method === "POST") {
      const who = url.searchParams.get("member") ?? "";
      if (who === "") return json({ error: "bad_request" }, 400);
      return json({ pending: await this.dropMember(userId, who, url.searchParams.get("left") !== "0") });
    }

    if (url.pathname === "/push" && request.method === "POST") {
      const device = runner ?? url.searchParams.get("device") ?? "";
      const declared = Number(request.headers.get("content-length") ?? "0");
      if (declared > 2 * 1024 * 1024) return json({ error: "too_large" }, 413);
      let frame: Record<string, unknown>;
      try {
        frame = (await request.json()) as Record<string, unknown>;
      } catch {
        return json({ error: "bad_push", message: "malformed body" }, 400);
      }
      const pushing = member === undefined ? undefined : { member, admin: memberAdmin, ...(memberName ? { name: memberName } : {}) };
      const outcome = this.applyPushBatch(device, frame, userId, runner, pushing);
      if (!outcome.ok) return json({ error: outcome.code, message: outcome.message, ...refusedBatch(outcome) }, 400);
      // Who took an agent from a member is answered once that member is out.
      if (outcome.movedChats.size) await this.invalidateHosts(userId, outcome.movedChats);
      if (outcome.reach) await this.dropLapsedMembers(userId);
      return json({
        batch: outcome.batch,
        seq: outcome.seq,
        applied: outcome.applied,
        ...(outcome.rejected.length > 0 ? { rejected: outcome.rejected } : {})
      });
    }

    if (url.pathname === "/reset" && request.method === "POST") {
      const projects = [...this.sql.exec<{ device: string }>("SELECT DISTINCT device FROM runner_rooms")]
        .map(row => row.device).filter(isProjectDevice);
      this.sql.exec("DELETE FROM rows");
      this.sql.exec("DELETE FROM deleted_hosts");
      // Delegations are issued by CloudAccount. They work again only once
      // both chat rows match the original hosts and parent relationship.
      this.sql.exec("DELETE FROM meta WHERE key NOT GLOB 'runnerEpoch:cloud-*' AND key NOT GLOB 'projectChild:cloud-*'");
      this.unflushedOutcomes.clear();
      this.presence.clear();
      this.flushAt = undefined;
      for (const ws of this.ctx.getWebSockets()) {
        try {
          ws.close(4410, "registry reset");
        } catch {
        }
      }
      const pending = await Promise.all(projects.map(device => {
        const epoch = this.runnerEpoch(device) + 1;
        this.setMeta(runnerEpochKey(device), String(epoch));
        return this.dropFromRooms(userId, { device, epoch });
      }));
      if (pending.some(n => n > 0)) return json({ error: "unavailable" }, 503);
      return json({ ok: true });
    }

    return json({ error: "not found" }, 404);
  }

  async webSocketMessage(ws: WebSocket, message: ArrayBuffer | string): Promise<void> {
    if (typeof message !== "string") {
      ws.close(1003, "text frames only");
      return;
    }
    if (message.length > MAX_FRAME_BYTES) {
      ws.close(1009, "frame too large");
      return;
    }
    let frame: Record<string, unknown>;
    try {
      frame = JSON.parse(message) as Record<string, unknown>;
    } catch {
      ws.close(1002, "bad json");
      return;
    }
    const state = ws.deserializeAttachment() as SocketState;
    // What a removed machine had already sent when its socket was closed.
    if (state.runner !== undefined && (this.unenrolled(state.runner) ||
        (isProjectDevice(state.runner) && state.projectEpoch !== this.runnerEpoch(state.runner)))) {
      try {
        ws.close(REACH_REVOKED, "this machine was removed");
      } catch {
      }
      return;
    }
    switch (frame.t) {
      case "hello":
        this.handleHello(ws, state, frame);
        return;
      case "push":
        await this.handlePush(ws, state, frame);
        return;
      case "presence":
        this.handlePresence(ws, state, frame);
        return;
      case "probe":
        send(ws, { t: "probe-ok", seq: this.seq() });
        return;
      default:
        send(ws, { t: "error", code: "bad_frame", message: `unknown frame: ${String(frame.t)}` });
    }
  }

  async webSocketClose(): Promise<void> {
  }

  async webSocketError(): Promise<void> {
  }

  private handleHello(ws: WebSocket, state: SocketState, frame: Record<string, unknown>): void {
    const cursor = typeof frame.cursor === "number" && frame.cursor >= 0 ? frame.cursor : null;
    // What a member calls their device is kept only where it is a device's
    // id: it names the notes on who pushed, and nothing else here.
    const named = state.member === undefined ? frame.device : memberDevice(frame.device);
    if (state.runner === undefined && typeof named === "string" && named.length > 0) {
      state.device = named;
    }
    state.ready = true;
    ws.serializeAttachment(state);
    if (state.member !== undefined) {
      send(ws, { t: "state", ...this.memberState(state.member, state.memberAdmin === true) });
      return;
    }
    const seq = this.seq();
    const gcFloor = this.gcFloor();
    const full = this.runnerBehind(state.runner, cursor, cursor === null || cursor < gcFloor || cursor > seq);
    const rows = this.visible(full || cursor === null ? this.rowsSince(0) : this.rowsSince(cursor), state.runner);
    send(ws, {
      t: "state",
      seq,
      full,
      gcFloor,
      rows,
      presence: state.runner && isCloudAgentDevice(state.runner) ? {} : Object.fromEntries(this.freshPresence())
    });
  }

  private async handlePush(ws: WebSocket, state: SocketState, frame: Record<string, unknown>): Promise<void> {
    if (!state.ready) {
      this.recordPush(state.device, false, state.member);
      send(ws, { t: "error", code: "bad_push", message: "hello first / malformed push" });
      return;
    }
    const outcome = this.applyPushBatch(
      state.device,
      frame,
      state.userId,
      state.runner,
      state.member === undefined ? undefined : { member: state.member, admin: false, ...(state.memberName ? { name: state.memberName } : {}) }
    );
    if (!outcome.ok) {
      send(ws, { t: "error", code: outcome.code, message: outcome.message, ...refusedBatch(outcome) });
      return;
    }
    if (outcome.movedChats.size) await this.invalidateHosts(state.userId, outcome.movedChats);
    if (outcome.reach) this.ctx.waitUntil(this.dropLapsedMembers(state.userId));
    for (const rejected of outcome.rejected.slice(0, 20)) {
      send(ws, { t: "error", code: "not_owner", message: `${rejected.kind}/${rejected.id}: ${rejected.error}` });
    }
    send(ws, {
      t: "ack",
      batch: outcome.batch,
      seq: outcome.seq,
      applied: outcome.applied,
      ...(outcome.rejected.length > 0 ? { rejected: outcome.rejected } : {})
    });
  }

  private applyPushBatch(
    device: string,
    frame: Record<string, unknown>,
    owner: string,
    runner?: string,
    pushing?: PushingMember
  ): PushRefusal | { ok: true; batch: string; seq: number; applied: number; rejected: RejectedOp[]; reach: boolean; movedChats: Set<string> } {
    const team = isTeamOwner(owner);
    const batch = typeof frame.batch === "string" ? frame.batch : "";
    const recordPush = (ok: boolean): void => this.recordPush(device, ok, pushing?.member);
    if (batch === "" || !Array.isArray(frame.ops)) {
      recordPush(false);
      return { ok: false, code: "bad_push", message: "malformed push" };
    }
    const ops = frame.ops as WireOp[];
    // From here on the refusal is about the batch's own content, so no
    // replay of it can ever pass: say which batch, and that it is for good,
    // so the client stops queueing it instead of re-sending it forever.
    if (ops.length === 0 || ops.length > MAX_BATCH_OPS) {
      recordPush(false);
      return { ok: false, code: "bad_push", message: `batch of ${ops.length} ops`, batch, permanent: true };
    }
    for (const op of ops) {
      const shape = validateShape(op);
      const invalid = shape ?? validateKindFields(op);
      if (invalid) {
        recordPush(false);
        const named = op as Partial<WireOp> | null;
        const message = `${typeof named?.kind === "string" ? named.kind : "?"}/${typeof named?.id === "string" ? named.id : "?"}: ${invalid}`;
        return shape
          ? { ok: false, code: "invalid_op", message, batch, permanent: true }
          : { ok: false, code: "invalid_op", message };
      }
    }

    const nextSeq = this.seq() + 1;
    const touched = new Map<string, Row>();
    const previousCloudHosts = new Map<string, string>();
    const movedProjects = new Set<string>();
    const movedChats = new Set<string>();
    let grants: Map<string, string> | undefined;
    const sessionsBefore = new Map<string, Row | undefined>();
    const requestsBefore = new Map<string, Row | undefined>();
    let applied = 0;
    const rejected: RejectedOp[] = [];
    const reach = runner === undefined ? undefined : this.runnerReach(runner);
    const scope = runner === undefined ? undefined : this.runnerScope(runner);
    const children = scope?.children;
    const sandbox = runner !== undefined && isSandboxDevice(runner) ? this.sandboxes.get(runner) : undefined;
    const pusher = pushing === undefined ? undefined : this.viewOf(pushing.member, pushing.admin, this.rowsSince(0));
    // In a team's registry, whoever isn't a member is one of its machines.
    const hosted = team && pusher === undefined;
    // A device of the team's own writes what it hosts, and nothing of what
    // another of them does (`teamDeviceOpRefusal`).
    const closed = hosted && runner !== undefined && isTeamDevice(runner) ? runner : undefined;
    const chatNow = (id: string) => touched.get(`chats ${id}`) ?? this.loadRow("chats", id);
    // Whether a chat that is there and no member's already says it was
    // started from `id`, as the batch has left them: making `id` a member's
    // would make that one theirs to read.
    let waiting: Map<string, string[]> | undefined;
    const awaited = (id: string): boolean => {
      for (const row of touched.values()) {
        if (row.kind === "chats" && !row.deleted && awaitedParent(row.fields) === id) return true;
      }
      waiting ??= this.awaitedChats();
      return (waiting.get(id) ?? []).some((chat) => !touched.has(`chats ${chat}`));
    };
    // The hosts of the rows this batch deletes (`deleted_hosts`).
    const deletedHosts = new Map<string, { kind: string; id: string; device: string }>();
    // The member each chat this batch makes a member's is (`member_chats`).
    const firstMembers = new Map<string, string>();
    for (const sent of ops) {
      if (sent.kind === "skills" && (team || runner || pushing)) {
        rejected.push({ kind: sent.kind, id: sent.id, error: "personal devices only" });
        continue;
      }
      const key = `${sent.kind} ${sent.id}`;
      const before = touched.get(key) ?? this.loadRow(sent.kind, sent.id);
      // A batch sent again, after a dropped connection, finds what it wrote
      // the first time: what it would change of that is nothing, and it is
      // taken as done (`memberSettled`, `runnerSettled`), never refused.
      const settled =
        pusher !== undefined
          ? memberSettled(pusher, before, sent)
          : runner !== undefined && !isServerDevice(runner) && runnerSettled(runner, before, sent, deletedHosts.get(key)?.device ?? this.deletedHost(sent.kind, sent.id));
      if (settled) continue;
      const refusal =
        pusher !== undefined
          ? memberOpRefusal(pusher, before, sent, (id) => touched.get(`agents ${id}`) ?? this.loadRow("agents", id), awaited, this.facts)
          : hosted
            ? (hostedOpRefusal(before, sent, chatNow, runner, awaited, this.facts) ??
              (closed === undefined ? null : teamDeviceOpRefusal(closed, before, sent, chatNow)))
            : null;
      if (refusal !== null) {
        rejected.push({ kind: sent.kind, id: sent.id, error: refusal });
        continue;
      }
      // Whose a chat is, is the room's to say: a member's new chat is theirs,
      // and one a machine starts from it is too.
      const op = pusher !== undefined ? stampMember(sent, before, pusher.member, pushing?.name) : hosted ? stampHosted(sent, before, chatNow) : sent;
      // A person's server writes as their computers do: it is one of them,
      // enrolled by a key instead of a sign-in.
      if (runner !== undefined && !isServerDevice(runner)) {
        const reaches = closed !== undefined ? teamDeviceReach : hosted ? hostedReach(reach!, before, op, chatNow) : reach!;
        // No chat on another device is a team's device's child to rename or delete.
        const refusal = runnerOpRefusal(runner, before, op, reaches, closed !== undefined ? NO_SCOPE.children : children)
          ?? sandboxRowRefusal(sandbox, op)
          ?? (isCloudAgentDevice(runner) ? this.cloudWriteRefusal(runner, scope!, before, op, chatNow) : null);
        if (refusal !== null) {
          rejected.push({ kind: op.kind, id: op.id, error: refusal });
          continue;
        }
      }
      const requestHolder = op.kind === "requests" && before?.deleted
        ? deletedHosts.get(key)?.device ?? this.deletedHost(op.kind, op.id)
        : undefined;
      const asked = requestRowRefusal(device, team, before, op, requestHolder);
      if (asked !== null) {
        rejected.push({ kind: op.kind, id: op.id, error: asked });
        continue;
      }
      if (op.kind === "sessions" && !sessionsBefore.has(op.id)) sessionsBefore.set(op.id, before);
      if (op.kind === "requests" && !requestsBefore.has(op.id)) requestsBefore.set(op.id, before);
      const { row, changed } = op.kind === "skills"
        ? { row: mergeSkill(before, op), changed: true }
        : applyOp(before, op);
      if (!changed || row === undefined) continue;
      applied += 1;
      row.seq = nextSeq;
      const previous = before?.fields.runDeviceId;
      const oldHost = chatHost(before);
      if (row.kind === "chats" && oldHost && oldHost !== chatHost(row)) movedChats.add(row.id);
      if (row.kind === "chats" && before === undefined) {
        // A creation grant can precede the very first chat row.
        grants ??= this.projectGrants();
        for (const [device, chat] of grants) {
          if (chat !== row.id || chatHost(row) === device) continue;
          this.sql.exec("DELETE FROM meta WHERE key = ?", projectChoiceKey(device));
          movedProjects.add(device);
        }
      }
      if (oldHost && isProjectDevice(oldHost) && (oldHost !== chatHost(row) || parentOf(before) !== parentOf(row))) {
        // A parent may already hold a socket to this delegated chat.
        const parent = this.getMeta(projectChildKey(oldHost))?.split(":")[0];
        if (parent && isProjectDevice(parent)) movedProjects.add(parent);
        if (oldHost !== chatHost(row)) {
          movedProjects.add(oldHost);
          if (this.getMeta(projectChoiceKey(oldHost)) === `devices:${row.id}`) {
            this.sql.exec("DELETE FROM meta WHERE key = ?", projectChoiceKey(oldHost));
          }
        }
      }
      if (row.kind === "agents" && typeof previous === "string" && isCloudAgentDevice(previous) && !previousCloudHosts.has(row.id)) {
        previousCloudHosts.set(row.id, previous);
      }
      touched.set(key, row);
      const host = row.deleted ? (row.kind === "requests" ? device : hostedBy(before)) : undefined;
      if (host !== undefined) deletedHosts.set(key, { kind: row.kind, id: row.id, device: host });
      // Whose a chat first is, also where the batch deletes it again.
      if (team && row.kind === "chats" && !row.deleted && typeof row.fields.memberId === "string" && !firstMembers.has(row.id)) {
        firstMembers.set(row.id, row.fields.memberId);
      }
    }
    if (applied > 0) {
      for (const { kind, id, device: host } of deletedHosts.values()) {
        if (touched.get(`${kind} ${id}`)?.deleted !== true) continue;
        this.sql.exec("INSERT OR REPLACE INTO deleted_hosts (kind, id, device) VALUES (?, ?, ?)", kind, id, host);
      }
      // Whose a chat first is, is kept for good (`member_chats`).
      for (const [id, member] of firstMembers) this.sql.exec("INSERT OR IGNORE INTO member_chats (id, member) VALUES (?, ?)", id, member);
      for (const row of touched.values()) {
        this.saveRow(row);
        if (row.kind === "devices" && row.deleted) this.sql.exec("DELETE FROM meta WHERE key = ?", runnerSentKey(row.id));
      }
      if (this.env.REGISTRY_ROOM_WRITE_THROUGH === "1") this.setMeta("seq", String(nextSeq));
      // The backup alarm runs without the request that identified the owner.
      // An older room may already have a backup pending on its first write.
      if (this.getMeta("ownerKind") === undefined) this.setMeta("ownerKind", team ? "team" : "person");
      this.markBackupDirty();
    }
    for (const host of movedProjects) this.ctx.waitUntil(this.disconnectProject(owner, host));
    recordPush(true);
    if (rejected.length > 0) recordPush(false);
    const seq = applied > 0 ? nextSeq : this.seq();
    const moved = applied > 0 && [...touched.values()].some((row) => MEMBER_REACH_KINDS.has(row.kind));
    if (moved) this.consents.lapse();
    if (applied > 0) {
      this.sendRows([...touched.values()], seq, moved);
      this.notifySessions(sessionsBefore, touched);
      this.notifyRequests(requestsBefore, touched);
    }
    // A changed mapping closes existing admissions as well as preventing
    // new ones. Do not disturb a different agent's machine or a replay.
    for (const [agentId, deviceId] of previousCloudHosts) {
      if (this.getMeta(cloudAgentKey(deviceId)) !== agentId || this.agentRunsHere(deviceId, agentId)) continue;
      const epoch = this.runnerEpoch(deviceId) + 1;
      this.setMeta(runnerEpochKey(deviceId), String(epoch));
      this.ctx.waitUntil(this.dropFromRooms(owner, { device: deviceId, epoch }));
    }
    const deletedThread = team && [...touched.values()].some((row) => row.kind === "chats" && row.deleted);
    return { ok: true, batch, seq, applied, rejected, reach: moved || deletedThread, movedChats };
  }

  // Invalidate positive entries before acknowledging moves or deletes.
  // Creation and unrelated updates cost no calls. TTL covers an outage.
  private async invalidateHosts(owner: string, ids: Set<string>): Promise<void> {
    const ns = this.env.CHAT_ROOMS;
    await Promise.all([...ids].map(async id => {
      try {
        await ns.get(ns.idFromName(`chat2/${id}`)).fetch("https://room/host-changed", {
          method: "POST", headers: { [AUTH_USER_HEADER]: owner }
        });
      } catch (error) {
        console.warn("chat host invalidation failed", String(error));
      }
    }));
  }

  /** Sends rows that changed to every socket, each as far as it may read
   * them. `moved` says that what members are granted changed with them. */
  private sendRows(rows: Row[], seq: number, moved: boolean): void {
    const views = new Map<string, RunnerView>();
    let all: Row[] | undefined;
    const memberViews = new Map<string, MemberView>();
    for (const socket of this.ctx.getWebSockets()) {
      const socketState = socket.deserializeAttachment() as SocketState | null;
      if (!socketState?.ready) continue;
      if (socketState.member !== undefined) {
        all ??= this.rowsSince(0);
        const admin = socketState.memberAdmin === true;
        const viewKey = `${admin ? "a" : "m"} ${socketState.member}`;
        const view = memberViews.get(viewKey) ?? this.viewOf(socketState.member, admin, all);
        memberViews.set(viewKey, view);
        // What a member reads changed with what they are granted, so
        // they are sent all of it again; otherwise the rows of theirs.
        if (moved) send(socket, { t: "state", ...this.memberState(socketState.member, admin, all, view) });
        else send(socket, { t: "rows", seq, rows: memberRows(view, rows) });
        continue;
      }
      const runner = socketState.runner;
      let view: RunnerView | undefined;
      if (runner !== undefined) {
        if (isProjectDevice(runner) && socketState.projectEpoch !== this.runnerEpoch(runner)) continue;
        view = views.get(runner) ?? this.runnerView(runner);
        views.set(runner, view);
      }
      send(socket, { t: "rows", seq, rows: this.visible(rows, runner, view) });
    }
  }

  private pushTargets(): PushTarget[] {
    return [...this.sql.exec("SELECT device, token, environment, prefs FROM push_targets")].map((raw) => ({
      device: raw.device as string,
      token: raw.token as string,
      environment: (raw.environment as string) === "sandbox" ? "sandbox" : "production",
      prefs: parsePrefs(JSON.parse(raw.prefs as string))
    }));
  }

  private notifySessions(before: Map<string, Row | undefined>, touched: Map<string, Row>): void {
    if (before.size === 0) return;
    const now = Date.now();
    const notes: Notification[] = [];
    for (const [chatId, prev] of before) {
      const next = touched.get(`sessions ${chatId}`);
      if (!next) continue;
      const category = notificationFor(prev, next, now);
      if (category === null) continue;
      const chat = chatForNotification(touched.get(`chats ${chatId}`) ?? this.loadRow("chats", chatId));
      if (chat === null) continue;
      notes.push({ chatId, title: chat.title, category });
    }
    if (notes.length === 0) return;
    const targets = this.pushTargets();
    const config = apnsConfig(this.env);
    const log: PushLogEntry[] = [];
    const sends: Array<() => Promise<void>> = [];
    for (const note of notes) {
      for (const target of targets) {
        if (!target.prefs[note.category]) continue;
        const entry: PushLogEntry = { at: now, chatId: note.chatId, category: note.category, device: target.device, result: "pending" };
        log.push(entry);
        if (config === undefined) {
          entry.result = "not configured";
          continue;
        }
        sends.push(async () => {
          try {
            const r = await sendApns(config, target.environment, target.token, apnsPayload(note.chatId, note.title, note.category), note.chatId);
            entry.result = r.reason ? `${r.status} ${r.reason}` : String(r.status);
            if (isDeadToken(r)) {
              this.sql.exec("DELETE FROM push_targets WHERE device = ? AND token = ?", target.device, target.token);
            }
          } catch (err) {
            entry.result = `error ${(err as Error).message}`;
          }
        });
      }
    }
    if (targets.length === 0) {
      for (const note of notes) log.push({ at: now, chatId: note.chatId, category: note.category, device: "", result: "no targets" });
    }
    if (sends.length > 0) {
      this.ctx.waitUntil(Promise.all(sends.map((send) => send())).then(() => this.appendPushLog(log)));
    } else {
      this.appendPushLog(log);
    }
  }

  /** Tells the person's phones of each request a batch said for the first
   * time (request-pushes.ts), the phones that asked to be told of them, and
   * only so many at once. */
  private notifyRequests(before: Map<string, Row | undefined>, touched: Map<string, Row>): void {
    if (before.size === 0) return;
    const now = Date.now();
    const found: RequestNote[] = [];
    for (const [id, prev] of before) {
      const note = requestNoteFor(prev, touched.get(`requests ${id}`));
      if (note !== null) found.push(note);
    }
    if (found.length === 0) return;
    const notes = found.slice(0, takeRequestNotes(this.requestNotesSent, found.length, now));
    const log: PushLogEntry[] = found
      .slice(notes.length)
      .map((note) => ({ at: now, chatId: "", requestId: note.id, category: "request", device: "", result: "capped" }));
    const targets = this.pushTargets().filter((target) => target.prefs.requests === true);
    const config = apnsConfig(this.env);
    const sends: Array<() => Promise<void>> = [];
    for (const note of notes) {
      if (targets.length === 0) log.push({ at: now, chatId: "", requestId: note.id, category: "request", device: "", result: "no targets" });
      for (const target of targets) {
        const entry: PushLogEntry = { at: now, chatId: "", requestId: note.id, category: "request", device: target.device, result: "pending" };
        log.push(entry);
        if (config === undefined) {
          entry.result = "not configured";
          continue;
        }
        sends.push(async () => {
          try {
            const r = await sendApns(config, target.environment, target.token, requestPayload(note), requestCollapseId(note));
            entry.result = r.reason ? `${r.status} ${r.reason}` : String(r.status);
            if (isDeadToken(r)) this.sql.exec("DELETE FROM push_targets WHERE device = ? AND token = ?", target.device, target.token);
          } catch (err) {
            entry.result = `error ${(err as Error).message}`;
          }
        });
      }
    }
    if (sends.length > 0) this.ctx.waitUntil(Promise.all(sends.map((send) => send())).then(() => this.appendPushLog(log)));
    else this.appendPushLog(log);
  }

  private appendPushLog(entries: PushLogEntry[]): void {
    const log = JSON.parse(this.getMeta("pushLog") ?? "[]") as PushLogEntry[];
    this.setMeta("pushLog", JSON.stringify([...log, ...entries].slice(-PUSH_LOG_MAX)));
  }

  private handlePresence(ws: WebSocket, state: SocketState, frame: Record<string, unknown>): void {
    // A member's device is none of the team's: it has no presence here.
    if (!state.ready || state.device === "" || state.member !== undefined) return;
    const at = typeof frame.at === "number" ? Math.min(frame.at, Date.now()) : Date.now();
    this.presence.set(state.device, at);
    this.sayPresence(state.device, at, ws);
  }

  /** Notes a push by `device`, and for a team's member under who they
   * are, with only so many devices each (push-outcomes.ts). */
  private recordPush(device: string, ok: boolean, member?: string): void {
    const key = outcomeKey(device, member);
    // Names that are new with every push are written down before they pile up.
    if (!this.unflushedOutcomes.has(key) && this.unflushedOutcomes.size >= MAX_UNFLUSHED_OUTCOMES) {
      this.setMeta("pushOutcomes", JSON.stringify(this.mergedOutcomes()));
      this.unflushedOutcomes.clear();
    }
    const entry = this.unflushedOutcomes.get(key) ?? { ok: 0, rejected: 0, lastOkAt: 0 };
    if (ok) {
      entry.ok += 1;
      entry.lastOkAt = Date.now();
    } else {
      entry.rejected += 1;
    }
    this.unflushedOutcomes.set(key, entry);
    if (ok) {
      this.ctx.waitUntil(this.armFlush());
    } else {
      this.setMeta("pushOutcomes", JSON.stringify(this.mergedOutcomes()));
      this.unflushedOutcomes.clear();
    }
  }

  private mergedOutcomes(): Record<string, PushOutcome> {
    const outcomes = JSON.parse(this.getMeta("pushOutcomes") ?? "{}") as Record<string, PushOutcome>;
    for (const [key, delta] of this.unflushedOutcomes) {
      const entry = outcomes[key] ?? { ok: 0, rejected: 0, lastOkAt: 0 };
      entry.ok += delta.ok;
      entry.rejected += delta.rejected;
      entry.lastOkAt = Math.max(entry.lastOkAt, delta.lastOkAt);
      outcomes[key] = entry;
    }
    return capMemberOutcomes(outcomes);
  }

  private async armFlush(): Promise<void> {
    if (this.flushAt !== undefined) return;
    this.flushAt = Date.now() + BOOKKEEPING_FLUSH_MS;
    try {
      await this.scheduleAlarm();
    } catch (error) {
      this.flushAt = undefined;
      throw error;
    }
  }

  private flushBookkeeping(): void {
    const head = this.seq();
    if (head !== Number(this.getMeta("seq") ?? "0")) this.setMeta("seq", String(head));
    if (this.unflushedOutcomes.size > 0) {
      this.setMeta("pushOutcomes", JSON.stringify(this.mergedOutcomes()));
      this.unflushedOutcomes.clear();
    }
    this.flushAt = undefined;
  }

  private deadline(key: string): number | undefined {
    const raw = this.getMeta(key);
    const value = Number(raw);
    return raw?.trim() && Number.isFinite(value) ? value : undefined;
  }

  private markBackupDirty(): void {
    if (this.getMeta("backupDirty") !== "1") this.setMeta("backupDirty", "1");
    if (this.deadline("backupDue") === undefined) this.setMeta("backupDue", String(Date.now() + DAY_MS));
  }

  // Serialize quota checks, uploads and sweeps without blocking registry sockets.
  private skillQueue = Promise.resolve();
  private skillWrite<T>(run: () => Promise<T>): Promise<T> {
    const result = this.skillQueue.then(run);
    this.skillQueue = result.then(() => {}, () => {});
    return result;
  }

  private async sweepSkills(): Promise<void> {
    const user = this.getMeta("skillsOwner");
    if ((this.deadline("skillsDue") ?? Infinity) > Date.now()) return;
    if (!user) {
      this.sql.exec("DELETE FROM meta WHERE key = 'skillsDue'");
      return;
    }
    const now = Date.now();
    const prefix = `skills/${user}/${this.ctx.id}/`;
    const sql = this.sql;
    function* entries() {
      for (const row of sql.exec("SELECT fields FROM rows WHERE kind = 'skills' AND deleted = 0")) {
        yield JSON.parse(row.fields as string).entry;
      }
    }
    const live = () => references(entries(), now);
    const result = await collectSkills(this.env.BLOBS, prefix, JSON.parse(this.getMeta("skillsOrphans") ?? "{}"), live, now);
    this.setMeta("skillsOrphans", JSON.stringify(result.marks));
    if (result.remaining) this.setMeta("skillsDue", String(now + DAY_MS));
    else this.sql.exec("DELETE FROM meta WHERE key = 'skillsDue'");
  }

  private async scheduleAlarm(): Promise<void> {
    const backup =
      this.getMeta("backupDirty") === "1" ? (this.deadline("backupDue") ?? Date.now() + DAY_MS) : Infinity;
    const next = Math.min(this.deadline("skillsDue") ?? Infinity, backup, this.flushAt ?? Infinity, this.nextMemberAsk());
    if (!Number.isFinite(next)) return;
    const existing = await this.ctx.storage.getAlarm();
    if (existing !== null && existing <= next) return;
    this.sql.alarm();
    await this.ctx.storage.setAlarm(next);
  }

  async alarm(): Promise<void> {
    this.flushBookkeeping();
    this.askMembersAgain();
    if ((this.deadline("skillsDue") ?? Infinity) <= Date.now()) {
      try {
        await this.skillWrite(() => this.sweepSkills());
      } catch (error) {
        console.error("skill collection failed", error);
        this.setMeta("skillsDue", String(Date.now() + 3600_000));
      }
    }
    if (this.getMeta("backupDirty") === "1" && (this.deadline("backupDue") ?? 0) <= Date.now()) {
      try {
        await this.backup();
      } catch (error) {
        console.error("registry backup failed", error);
        this.setMeta("backupDue", String(Date.now() + 3600_000));
      }
    }
    await this.scheduleAlarm();
  }

  private async backup(): Promise<void> {
    const horizon = Date.now() - TOMBSTONE_RETAIN_MS;
    const horizonHlc = `${String(horizon).padStart(13, "0")}-`;
    // A team device can be offline indefinitely. Its agent folders and chats
    // need a positive deletion record on sync, and no new agent may take that
    // id. A revoked grant also needs its deletion clock so an offline
    // replay cannot restore access. Keep both until ownership is known.
    const expired = "deleted = 1 AND del_hlc < ?" + (this.getMeta("ownerKind") === "person" ? "" : " AND kind NOT IN ('agents', 'agentGrants')");
    let purgedMaxSeq = 0;
    for (const raw of this.sql.exec(`SELECT seq FROM rows WHERE ${expired}`, horizonHlc)) {
      purgedMaxSeq = Math.max(purgedMaxSeq, raw.seq as number);
    }
    if (purgedMaxSeq > 0) {
      this.sql.exec(`DELETE FROM rows WHERE ${expired}`, horizonHlc);
      this.sql.exec(
        "DELETE FROM deleted_hosts WHERE NOT EXISTS (SELECT 1 FROM rows WHERE rows.kind = deleted_hosts.kind AND rows.id = deleted_hosts.id AND rows.deleted = 1)"
      );
      this.setMeta("gcFloor", String(Math.max(this.gcFloor(), purgedMaxSeq)));
      this.setMeta("lastGcAt", String(Date.now()));
    }

    const seq = this.seq();
    if (seq > Number(this.getMeta("backupSeq") ?? "0")) {
      const rows = this.rowsSince(0);
      await this.env.BLOBS.put(
        `backup/registry/${this.ctx.id.toString()}/latest.json`,
        JSON.stringify({ seq, at: Date.now(), rows })
      );
      this.setMeta("backupSeq", String(seq));
      // A write during the upload saw an already dirty room. Preserve its
      // backup and move the deadline on, as the chat room does.
      if (this.seq() > seq) {
        this.setMeta("backupDue", String(Date.now() + DAY_MS));
        return;
      }
    }
    this.setMeta("backupDirty", "0");
    this.sql.exec("DELETE FROM meta WHERE key = 'backupDue'");
  }
}

/** A row as the room's table keeps it. */
const rowOf = (raw: Record<string, SqlStorageValue>): Row => ({
  kind: raw.kind as string,
  id: raw.id as string,
  seq: raw.seq as number,
  deleted: (raw.deleted as number) === 1,
  ...(raw.del_hlc ? { delHlc: raw.del_hlc as string } : {}),
  fields: JSON.parse(raw.fields as string) as Row["fields"],
  clocks: JSON.parse(raw.clocks as string) as Row["clocks"]
});

/** The apps an agent may reach of a member's connected accounts, by its row. */
const allowedIntegrations = (agent: Row | undefined): string[] => {
  const allowed = agent === undefined || agent.deleted ? undefined : agent.fields.allowedIntegrations;
  return Array.isArray(allowed) ? allowed.filter((id): id is string => typeof id === "string") : [];
};

const send = (ws: WebSocket, frame: Record<string, unknown>): void => {
  try {
    ws.send(JSON.stringify(frame));
  } catch {
  }
};

const json = (value: unknown, status = 200): Response =>
  new Response(JSON.stringify(value), {
    status,
    headers: { "content-type": "application/json" }
  });
