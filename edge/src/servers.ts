/** A person's own server: a computer with no screen to sign in on, added
 * from a device that is signed in. It enrolls once with a key of its own
 * and is handed runner tokens in the person's name until they remove it,
 * as a team's device is in the team's. Its id says what it is, so the edge
 * knows who keeps its record (`registry-team-devices.ts`). */
import { isTeamDevice } from "./team";

export const SERVER_DEVICE_PREFIX = "srv-";

export const SERVER_DEVICE_ID_RE = /^srv-[A-Za-z0-9-]{1,100}$/;

export const isServerDevice = (deviceId: string): boolean => deviceId.startsWith(SERVER_DEVICE_PREFIX);

/** The most servers one person keeps. */
export const MAX_SERVERS = 16;

/** A device that enrolls with its owner's registry room and reads the
 * whole of that registry: a team's device, or a person's server. */
export const isEnrolledDevice = (deviceId: string): boolean => isTeamDevice(deviceId) || isServerDevice(deviceId);

/** The code a person reads off a signed-in device and types on the server:
 * eight of these, shown in two fours. No letter or digit in it is mistaken
 * for another. */
const CODE_ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CODE_LENGTH = 8;

export const SERVER_CODE_TTL_MS = 10 * 60_000;

/** A fresh code, as it is shown: `ABCD-EFGH`. */
export const newServerCode = (): string => {
  const bytes = crypto.getRandomValues(new Uint8Array(CODE_LENGTH));
  // 32 symbols: each byte's low five bits pick one evenly.
  const code = [...bytes].map((byte) => CODE_ALPHABET[byte & 31]).join("");
  return `${code.slice(0, 4)}-${code.slice(4)}`;
};

/** The code as it is kept and compared, however it was typed: `undefined`
 * for what could not be one. */
export const normalServerCode = (typed: unknown): string | undefined => {
  if (typeof typed !== "string" || typed.length > 64) return undefined;
  const code = typed.toUpperCase().replace(/[^A-Z0-9]/g, "");
  return code.length === CODE_LENGTH && [...code].every((c) => CODE_ALPHABET.includes(c)) ? code : undefined;
};
