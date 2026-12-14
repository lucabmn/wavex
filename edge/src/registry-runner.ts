import { isCloudAgentDevice } from "./cloud/policy";
import { isSandboxDevice } from "./runner-authority";
import { applyOp, type Op, type Row } from "./registry-core";

export type RunnerReach = "devices" | "isolated";

export const isRunnerReach = (value: unknown): value is RunnerReach => value === "devices" || value === "isolated";

const HOSTED_KINDS = new Set(["chats", "spaces", "sessions"]);

const HOST_FIELD = "deviceId";

const CHILD_FIELDS = new Set(["title", "archived"]);

export interface RunnerScope {
  readonly agentId?: string;
  /** Whether the registry still assigns this agent to its private Cloud machine. */
  readonly bound?: boolean;
  readonly spaces: ReadonlySet<string>;
  readonly children: ReadonlySet<string>;
}

export const NO_SCOPE: RunnerScope = { spaces: new Set(), children: new Set() };

const hostOf = (row: Row | undefined): string | undefined => {
  if (!row || row.deleted) return undefined;
  const host = row.fields.deviceId;
  return typeof host === "string" ? host : undefined;
};

export const runnerOpRefusal = (
  device: string,
  before: Row | undefined,
  op: Op,
  reach: RunnerReach,
  children: ReadonlySet<string> = NO_SCOPE.children
): string | null => {
  if (isSandboxDevice(device) || isCloudAgentDevice(device)) {
    reach = "isolated";
    children = NO_SCOPE.children;
  }
  if (op.kind === "devices") return op.id === device ? null : "not this runner's device row";
  if (!HOSTED_KINDS.has(op.kind)) return `kind ${op.kind} is not writable by a runner`;
  const live = before !== undefined && !before.deleted ? before : undefined;
  if (live && hostOf(live) !== device) {
    const child = children.has(op.id);
    if (op.op === "delete") {
      return child && (op.kind === "chats" || op.kind === "sessions") ? null : "hosted by another device";
    }
    if (op.kind !== "chats") return "hosted by another device";
    const keys = [...Object.keys(op.set ?? {}), ...Object.keys(op.clocks ?? {})];
    if (reach === "isolated") {
      if (!child) return "hosted by another device";
      return keys.every((key) => CHILD_FIELDS.has(key)) ? null : "a parent may only rename, archive or delete its child chats";
    }
    return keys.includes(HOST_FIELD) ? "a chat on another device stays hosted there" : null;
  }
  if (op.op === "delete") return live ? null : "no row of this runner's to delete";
  if (before?.deleted) return "a runner cannot revive a deleted row";
  const { row } = applyOp(before, op);
  if (!row || row.deleted) return null;
  const host = hostOf(row);
  if (reach === "devices" && before === undefined && op.kind === "chats" && host !== undefined) return null;
  if (host !== device) return "the row would not be hosted by this runner";
  return null;
};

/** Whether a machine's write to a row that was deleted is one the room
 * holds already: a client sends a batch until it hears it was taken, so the
 * same batch may come twice. Where the row was this machine's when it was
 * deleted (`hostWhenDeleted`, kept by the room beside the tombstone), so
 * that it could have deleted it itself, deleting it again is done, and so
 * is any write that changes nothing of the tombstone (`applyOp`): it stays
 * deleted. A row another machine hosted, or one the room keeps no host for,
 * is refused as before (`runnerOpRefusal`). */
export const runnerSettled = (device: string, before: Row | undefined, op: Op, hostWhenDeleted: string | undefined): boolean => {
  if (!HOSTED_KINDS.has(op.kind) || before === undefined || !before.deleted) return false;
  if (hostWhenDeleted !== device) return false;
  return op.op === "delete" || !applyOp(before, op).changed;
};

/** The machine that hosted a hosted row, where the row is there and says so. */
export const hostedBy = (row: Row | undefined): string | undefined => (HOSTED_KINDS.has(row?.kind ?? "") ? hostOf(row) : undefined);

export const runnerCanSee = (device: string, row: Row, reach: RunnerReach, scope: RunnerScope = NO_SCOPE): boolean => {
  if (isSandboxDevice(device)) reach = "isolated";
  if (isCloudAgentDevice(device)) {
    if (row.kind === "agents") return row.id === scope.agentId && (row.deleted || row.fields.runDeviceId === device);
    if (row.kind === "devices") return row.id === device;
    if (row.kind === "cloudAgents") return true;
    if (!row.deleted && (row.kind === "chats" || row.kind === "sessions") && !scope.bound) return false;
    if (row.kind === "chats" && row.fields.agentId !== undefined && row.fields.agentId !== scope.agentId) return false;
    return HOSTED_KINDS.has(row.kind) && (row.deleted || hostOf(row) === device);
  }
  if (row.kind === "devices") return true;
  if (row.kind === "cloudAgents") return true;
  if (row.kind === "agents") return reach === "devices" || row.deleted || runsAgent(device, row);
  if (!HOSTED_KINDS.has(row.kind)) return false;
  if (reach === "devices" || row.deleted) return true;
  if (hostOf(row) === device) return true;
  if (row.kind === "spaces") return scope.spaces.has(row.id);
  return !isSandboxDevice(device) && scope.children.has(row.id);
};

/** Whether `device` is where the agent lives or runs: its home, or the
 * sandbox or Cloud machine its turns run on (`runDeviceId`). A machine
 * reads the agent it runs (its name and instructions) and no other; it
 * never writes one. */
const runsAgent = (device: string, row: Row): boolean =>
  row.fields.runDeviceId === device || row.fields.homeDeviceId === device;

export const parentOf = (row: Row | undefined): string | undefined => {
  if (!row || row.deleted || row.kind !== "chats") return undefined;
  const parent = row.fields.parentChatId;
  return typeof parent === "string" && parent !== "" ? parent : undefined;
};

export const chatHost = (row: Row | undefined): string | undefined =>
  row?.kind === "chats" ? hostOf(row) : undefined;
