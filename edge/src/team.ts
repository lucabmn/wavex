/** A team's rooms have one owner like anyone's: the team itself. Its
 * registry, its chats and its blobs are kept under this id, its devices
 * sign in as it, and its members come in as guests (member-access.ts). No
 * person's token may carry an id of this shape (auth.ts). */
export const TEAM_OWNER_PREFIX = "team-";

export const teamOwner = (orgId: string): string => `${TEAM_OWNER_PREFIX}${orgId}`;

export const isTeamOwner = (userId: string): boolean => userId.startsWith(TEAM_OWNER_PREFIX);

/** Whom a grant names when it is for every member of the team. */
export const EVERYONE = "everyone";

/** The ids a member may have. A chat room knows a member by `memberKey`,
 * which must fit what a room takes for a device (runner-revocation.ts), or
 * closing a member out of a room would be refused. */
const MEMBER_ID_RE = /^[A-Za-z0-9_-]{1,120}$/;

export const isMemberId = (userId: string): boolean => MEMBER_ID_RE.test(userId) && userId !== EVERYONE;

/** How a chat room names a member it let in: the place a guest machine's
 * device id has, so closing one out works as it does for a machine. */
export const memberKey = (member: string): string => `mbr-${member}`;

/** The most a member's name on a chat's row holds. */
export const MAX_MEMBER_NAME = 80;

/** What a member is called, as a chat's row may say it: one line of at most
 * `MAX_MEMBER_NAME` characters, or nothing. A person picks their own name
 * and an agent is told it, so no control character, line break or
 * direction mark of theirs gets there. */
export const memberNameOf = (raw: unknown): string | undefined => {
  if (typeof raw !== "string") return undefined;
  const line = raw
    .replace(/[\p{Cc}\p{Zl}\p{Zp}؜‎‏‪-‮⁦-⁩﻿]/gu, " ")
    .replace(/\s+/gu, " ")
    .trim();
  const name = [...line].slice(0, MAX_MEMBER_NAME).join("").trim();
  return name === "" ? undefined : name;
};

export type TeamRole = "admin" | "member" | "none";

/** How long a worker keeps what WorkOS said a person is in a team
 * (team-role.ts). Until then a worker that didn't hear of a change still
 * takes their token's word, so the team's registry room, which is told at
 * once, holds a person who left out for as long (registry-room.ts). */
export const TEAM_ROLE_KEPT_MS = 60_000;

/** A team's own device: a server signed in as the team, where its agents
 * live. Its id says what it is, as a sandbox's and a Cloud machine's do,
 * so the edge knows who keeps its record (`registry-team-devices.ts`). */
export const TEAM_DEVICE_PREFIX = "tdev-";
export const TEAM_DEVICE_ID_RE = /^tdev-[A-Za-z0-9-]{1,100}$/;

export const isTeamDevice = (deviceId: string): boolean => deviceId.startsWith(TEAM_DEVICE_PREFIX);

/** The most devices one team keeps. */
export const MAX_TEAM_DEVICES = 32;
