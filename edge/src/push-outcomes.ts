import { memberKey } from "./team";

/** A room's notes on who pushed to it: how often it took a push and how
 * often it refused one, by the device that sent it. A device names itself,
 * so for a team's member the note is kept under who they are by their login
 * with the name beside it: no name of theirs reads as a device of the
 * team's, and one member holds only so many. */
export interface PushOutcome {
  ok: number;
  rejected: number;
  lastOkAt: number;
}

/** The most devices of one member a room keeps notes on. A person has a few;
 * past that the one that pushed longest ago gives way. */
export const MAX_MEMBER_DEVICES = 16;

/** The form a device's id has everywhere at the edge. */
const DEVICE_RE = /^[A-Za-z0-9_-]{1,128}$/;

const UNNAMED = "(unknown)";

const MEMBER_PREFIX = memberKey("");

/** What a member calls their device, where that is a device's id; nothing
 * where it is not, so the note is kept as one of no name. */
export const memberDevice = (said: unknown): string => (typeof said === "string" && DEVICE_RE.test(said) ? said : "");

/** The name a push is noted under: the device's, and for a member theirs
 * with their device's beside it. A device's id holds no `/`, so no device
 * names itself into a member's notes or a member into a device's. */
export const outcomeKey = (device: string, member?: string): string => {
  const name = device === "" ? UNNAMED : device;
  return member === undefined ? name : `${memberKey(member)}/${memberDevice(device) || UNNAMED}`;
};

/** The member a note is kept for, where it is one's. */
const noteMember = (key: string): string | undefined => {
  const cut = key.indexOf("/");
  return cut > 0 && key.startsWith(MEMBER_PREFIX) ? key.slice(0, cut) : undefined;
};

/** `outcomes` with no more than `MAX_MEMBER_DEVICES` notes for any one
 * member: of those past it, the ones that pushed longest ago are dropped,
 * and of two that never did, the one noted first. */
export const capMemberOutcomes = (outcomes: Record<string, PushOutcome>): Record<string, PushOutcome> => {
  const theirs = new Map<string, string[]>();
  for (const key of Object.keys(outcomes)) {
    const member = noteMember(key);
    if (member !== undefined) theirs.set(member, [...(theirs.get(member) ?? []), key]);
  }
  for (const keys of theirs.values()) {
    if (keys.length <= MAX_MEMBER_DEVICES) continue;
    // A stable sort: the keys come in the order they were first noted.
    const oldestFirst = [...keys].sort((a, b) => outcomes[a]!.lastOkAt - outcomes[b]!.lastOkAt);
    for (const key of oldestFirst.slice(0, keys.length - MAX_MEMBER_DEVICES)) delete outcomes[key];
  }
  return outcomes;
};

/** The most notes a room holds in memory before it writes them down: a
 * member who names a new device with every push fills no more than this. */
export const MAX_UNFLUSHED_OUTCOMES = 256;
