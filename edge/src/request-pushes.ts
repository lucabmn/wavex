import type { FieldValue, Op, Row } from "./registry-core";

/** A request that waits on the person, said in their own registry by the
 * device whose engine holds it: an agent asking for a change to the
 * person's agents (`agent`), or for an MCP server (`mcp`). The row says what
 * it asks for, which device holds it, and since when, and nothing else:
 * never what the request says, which stays with the engine that answers it.
 * The holding device deletes the row once the request is answered or gone.
 * Its phone is told once, as it is told that a chat waits on it
 * (push-notify.ts); the edge decides nothing of the request.
 *
 * Only a device of the person's own says one. A Cloud machine or a sandbox
 * writes no row of this kind (`runnerOpRefusal`), a member writes none in a
 * team's registry (`memberOpRefusal`), and a team's registry holds none at
 * all (`requestRowRefusal`). */
export const REQUESTS_KIND = "requests";

export type RequestAsk = "agent" | "mcp";

const DEVICE_RE = /^[A-Za-z0-9_-]{1,128}$/;

// Older rows have bare ids. The engine namespaces its ids by kind, and
// the whole id (including that prefix) identifies the row on the phone.
const matchesAsk = (id: string, ask: FieldValue): boolean => {
  const colon = id.indexOf(":");
  return colon < 0 || (colon < id.length - 1 && id.slice(0, colon) === ask);
};

const FIELDS: Record<string, (value: FieldValue) => boolean> = {
  ask: (value) => value === "agent" || value === "mcp",
  deviceId: (value) => typeof value === "string" && DEVICE_RE.test(value),
  createdAt: (value) => typeof value === "number" && Number.isSafeInteger(value) && value >= 0
};

/** Why `device` may not write this request row, or null where it may. A row
 * of another kind says nothing here. */
export const requestRowRefusal = (
  device: string, team: boolean, before: Row | undefined, op: Op, holderWhenDeleted?: string
): string | null => {
  if (op.kind !== REQUESTS_KIND) return null;
  if (team) return "a request waits on a person's own device, never in a team's registry";
  // Check the previous holder independently of the incoming deviceId.
  // A delete of an unseen id would suppress the first notification.
  const holder = before?.deleted ? holderWhenDeleted : before?.fields.deviceId;
  if ((before !== undefined || op.op === "delete") && holder !== device) return "a request is said by the device that holds it";
  if (op.op === "delete") return null;
  const set = op.set ?? {};
  for (const [key, value] of Object.entries(set)) {
    const check = Object.hasOwn(FIELDS, key) ? FIELDS[key] : undefined;
    if (check === undefined) return `a request row holds no ${key}`;
    if (value === null || !check(value)) return `invalid request field: ${key}`;
  }
  const live = before !== undefined && !before.deleted ? before : undefined;
  if ((set.deviceId ?? live?.fields.deviceId) !== device) return "a request is said by the device that holds it";
  const ask = set.ask ?? live?.fields.ask;
  if (ask === undefined) return "a new request says what it asks for";
  if (live !== undefined && ask !== live.fields.ask) return "a request keeps what it asks for";
  if (!matchesAsk(op.id, ask)) return "a request id must match its kind";
  return null;
};

/** What the person's phone is told of a request: what it asks for, which
 * request, and which device holds it. */
export interface RequestNote {
  readonly ask: RequestAsk;
  readonly id: string;
  readonly deviceId: string;
}

/** The note for a request row a batch left as `after`, where it is one the
 * room never held before: a row is told once, and never again, also where
 * it is deleted and said anew. */
export const requestNoteFor = (before: Row | undefined, after: Row | undefined): RequestNote | null => {
  if (before !== undefined || after === undefined || after.deleted || after.kind !== REQUESTS_KIND) return null;
  const { ask, deviceId } = after.fields;
  if ((ask !== "agent" && ask !== "mcp") || !matchesAsk(after.id, ask) || typeof deviceId !== "string") return null;
  return { ask, id: after.id, deviceId };
};

/** The most requests one batch tells of, and one room within a window. */
export const MAX_REQUEST_NOTES_PER_BATCH = 4;
export const MAX_REQUEST_NOTES_PER_WINDOW = 12;
export const REQUEST_NOTE_WINDOW_MS = 10 * 60_000;

/** How many of `wanted` notes may go out now, by when the room sent its
 * last ones (`sent`, which this keeps). */
export const takeRequestNotes = (sent: number[], wanted: number, now: number): number => {
  while (sent.length > 0 && now - sent[0]! >= REQUEST_NOTE_WINDOW_MS) sent.shift();
  const may = Math.max(0, Math.min(wanted, MAX_REQUEST_NOTES_PER_BATCH, MAX_REQUEST_NOTES_PER_WINDOW - sent.length));
  for (let i = 0; i < may; i++) sent.push(now);
  return may;
};

export const REQUEST_TITLE = "Needs you";

export const requestBody = (ask: RequestAsk): string =>
  ask === "agent" ? "An agent asks to change your agents" : "An agent asks to add an MCP server";

/** The notification category a phone answers from (iOS registers it). */
export const requestCategory = (ask: RequestAsk): string => (ask === "agent" ? "WAVEX_AGENT_REQUEST" : "WAVEX_MCP_REQUEST");

export const requestPayload = (note: RequestNote) => ({
  aps: {
    alert: { title: REQUEST_TITLE, body: requestBody(note.ask) },
    sound: "default",
    "thread-id": "requests",
    category: requestCategory(note.ask)
  },
  category: "request",
  request: { kind: note.ask, id: note.id, deviceId: note.deviceId }
});

/** The collapse id of a request's notification: the same request, told
 * again, replaces what was shown. */
export const requestCollapseId = (note: RequestNote): string => `req-${note.id}`;
