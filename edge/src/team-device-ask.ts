/** What a person may ask of one of their team's own devices, and how.
 *
 * Nobody dials a team's device: its room is the team's, and only the
 * team's machines hold a socket in it (device-room.ts). But who sets one of
 * the team's agents up has to know what the device it lives on offers. So
 * an admin of the team, and who keeps an agent on that device, asks it one
 * thing at a time over HTTPS:
 *
 *   POST /team/{org}/devices/{device}/rpc   {method, params?}  ->  {result}
 *
 * The worker checks who asks (team-routes.ts), the device's room passes the
 * one call on to the device, stamped with the asker's login as a person's
 * call and no machine's, and answers with what the device said first. No
 * socket is held for the asker, so nothing outlives the answer and nothing
 * is there to close when they lose the right: the next call is refused.
 *
 * What is asked is a list, kept here and held to by the worker and by the
 * room both: what a computer says of itself, with nothing of a member in
 * it. A team's device holds every caller to the same list itself
 * (crates/engine/src/rpc/peer_gate.rs). */

/** The calls, by the names crates/rpc/src/lib.rs gives them: which
 * harnesses and models the device has, how it is doing, and which Wavex it
 * runs. */
export const ASKED_METHODS: readonly string[] = ["ListHarnesses", "ListModels", "DeviceStats", "UpdateStatus"];

/** The path of the device's room that takes one such call. Only the
 * worker's team route sends there. */
export const DEVICE_ASK_PATH = "/ask";

/** The most a call's body holds, as for the team's other small requests. */
export const MAX_ASK_BODY_BYTES = 4096;

/** The most of a device's answer that is passed on. */
export const MAX_ASK_REPLY_BYTES = 512 * 1024;

/** How long a device has to answer. */
export const ASK_TIMEOUT_MS = 15_000;

/** How often one person asks one device within a minute, and how many
 * calls to it are under way at once. */
export const ASKS_PER_MINUTE = 60;
export const MAX_ASKS_UNDER_WAY = 16;

export interface DeviceAsk {
  readonly method: string;
  readonly params: Record<string, unknown>;
}

export interface AskRefusal {
  readonly status: number;
  readonly error: string;
  readonly message: string;
}

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** The call a body asks for, or why it is none that is passed on. A call
 * that names a device to pass it on to is refused whichever device it
 * names: what is asked here is asked of this device. */
export const parseAsk = (body: unknown): DeviceAsk | AskRefusal => {
  if (!isObject(body)) return { status: 400, error: "bad_request", message: "Body must be a JSON object." };
  const { method, params } = body;
  if (typeof method !== "string") return { status: 400, error: "bad_request", message: "Expected {method, params}." };
  if (!ASKED_METHODS.includes(method)) {
    return {
      status: 403,
      error: "method_not_asked",
      message: "A team's device is asked only ListHarnesses, ListModels, DeviceStats and UpdateStatus this way."
    };
  }
  if (params !== undefined && params !== null && !isObject(params)) {
    return { status: 400, error: "bad_request", message: "params must be a JSON object." };
  }
  const asked = params ?? {};
  if (Object.hasOwn(asked, "targetDeviceId")) {
    return { status: 403, error: "target_not_asked", message: "A call to a team's device names no device to pass it on to." };
  }
  return { method, params: asked };
};

export const isAskRefusal = (ask: DeviceAsk | AskRefusal): ask is AskRefusal => "status" in ask;
