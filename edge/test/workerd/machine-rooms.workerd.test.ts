import { env } from "cloudflare:test";
import { describe, expect, it } from "vitest";
import type { Verified } from "../../src/auth";
import { decodeDeviceFrame, encodeDeviceFrame, type DeviceFrameHeader } from "../../src/device-room";
import type { Env } from "../../src/env";
import { encodeHlc, type Op } from "../../src/registry-core";
import { handleTeamRoute } from "../../src/team-routes";
import { call, enroll, requestToken, runnerKey, type RunnerKey } from "./cloud-helpers";

// Whose a machine's device room is. A room is named by its device alone, so
// before these rules it was whoever's hosted it first: anyone who knew the id
// of a team's device, a sandbox or a server could take its room before the
// machine came, and the machine was then refused for good.

const edgeEnv = { ...(env as unknown as Env), WORKOS_API_KEY: "sk_test" };

const rand = () => crypto.randomUUID().slice(0, 8);
const newId = (prefix: string) => `${prefix}_${crypto.randomUUID().replaceAll("-", "").slice(0, 16)}`;
let clock = 0;
const hlc = (device: string) => encodeHlc(Date.now(), clock++, device);
const upsert = (kind: string, id: string, set: Op["set"], device: string): Op => ({ kind, id, op: "upsert", set, hlc: hlc(device) });

const bearer = (userId: string, orgId = "org1") => `Bearer ${userId}@${orgId}`;
const ws = { upgrade: "websocket" };

const joined = async (role: "admin" | "member", org = "org1") => {
  const userId = newId("user");
  await fetch("https://api.workos.com/__memberships", { method: "POST", body: JSON.stringify({ user_id: userId, organization_id: org, role }) });
  return userId;
};

/** A request as the edge answers it with WorkOS to ask. */
const asked = (userId: string, method: string, path: string, body?: unknown, org = "org1") => {
  const url = new URL(`https://edge.test${path}`);
  const auth: Verified = { userId, orgId: org, kind: "user" };
  const request = new Request(url, {
    method,
    headers: body === undefined ? {} : { "content-type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body)
  });
  return handleTeamRoute(request, edgeEnv, auth, url) as Promise<Response>;
};

const push = async (auth: string, device: string, ops: Op[], org = "org1") => {
  const reply = await call("POST", `/registry/${org}/push?device=${device}`, auth, { batch: `b-${rand()}`, ops });
  expect(reply.status, await reply.clone().text()).toBe(200);
};

/** How the room answers someone who asks to host it, or to call into it. */
const dial = async (device: string, role: "host" | "client", auth: string) => {
  const reply = await call("GET", `/device/${device}/ws?role=${role}&connId=c-${rand()}`, auth, undefined, ws);
  reply.webSocket?.accept();
  reply.webSocket?.close();
  return reply.status;
};

/** The machine's own token, once its key has enrolled with `code`. */
const signedIn = async (who: { userId: string; orgId: string }, device: string, code: string, key: RunnerKey) => {
  const enrolled = await enroll(who, device, code, key.publicKey);
  expect(enrolled.status, await enrolled.clone().text()).toBe(200);
  const granted = await requestToken(who, device, key);
  expect(granted.status, await granted.clone().text()).toBe(200);
  return `Bearer ${((await granted.json()) as { accessToken: string }).accessToken}`;
};

const team = (org = "org1") => ({ userId: `team-${org}`, orgId: org });

/** What an admin gets for adding a device: its enrollment code. */
const added = async (admin: string, device: string, org = "org1") => {
  const made = await asked(admin, "POST", `/team/${org}/devices`, { deviceId: device, name: "Team server" }, org);
  expect(made.status, await made.clone().text()).toBe(200);
  return ((await made.json()) as { enroll: string }).enroll.split(".").at(-1)!;
};

describe("the room of a team's device", () => {
  it("is the team's from when an admin adds the device, and nobody's who comes before it", async () => {
    const admin = await joined("admin");
    const member = await joined("member");
    const stranger = newId("user");
    const device = `tdev-${rand()}`;
    const code = await added(admin, device);

    // A person who wrote a row under the device's name into a registry of
    // their own, so that a Cloud machine of theirs is let as far as the room.
    await push(bearer(stranger), "laptop", [upsert("devices", device, { name: "not mine" }, "laptop")]);
    const callers: [string, string][] = [
      ["a member", bearer(member)],
      ["the admin", bearer(admin)],
      ["a person of another team", bearer(stranger, "org2")],
      ["a person of no team", `Bearer ${stranger}`],
      ["a token naming the device, which never enrolled", `Bearer runner:team-org1@org1:${device}`],
      ["a person's machine under the device's name", `Bearer runner:${stranger}@org1:${device}`],
      ["a person's Cloud machine", `Bearer runner:${stranger}@org1:cloud-${rand()}`]
    ];
    const before: Record<string, number> = {};
    for (const [who, auth] of callers) {
      before[`${who}, as host`] = await dial(device, "host", auth);
      before[`${who}, as client`] = await dial(device, "client", auth);
    }
    expect(before).toEqual(Object.fromEntries(Object.keys(before).map((who) => [who, 403])));

    // The device itself comes after all of them and is its room's host.
    const runner = await signedIn(team(), device, code, await runnerKey());
    await push(runner, device, [upsert("devices", device, { name: "Team server" }, device)]);
    const host = await call("GET", `/device/${device}/ws?role=host`, runner, undefined, ws);
    expect(host.status).toBe(101);
    host.webSocket!.accept();
    host.webSocket!.binaryType = "arraybuffer";
    const relayed: DeviceFrameHeader[] = [];
    host.webSocket!.addEventListener("message", (e) => relayed.push(decodeDeviceFrame(new Uint8Array(e.data as ArrayBuffer)).header));

    // Another of the team's enrolled devices is no caller of it: a team's
    // devices are closed to each other, and it has this one woken for nothing.
    const second = `tdev-${rand()}`;
    const other = await signedIn(team(), second, await added(admin, second), await runnerKey());
    expect(await dial(device, "client", other)).toBe(403);
    expect(await dial(device, "host", other)).toBe(403);
    expect((await call("POST", `/device/${device}/nudge`, other, { chatId: "c1" })).status).toBe(403);
    // Its own room it reaches as before.
    expect(await dial(second, "host", other)).toBe(101);
    expect(relayed).toEqual([]);

    // And everyone else stays out of it as before. (Where a token is only
    // a name, the name of a device that has enrolled by now is that device.)
    for (const [who, auth] of callers.filter(([, auth]) => auth !== `Bearer runner:team-org1@org1:${device}`)) {
      expect(await dial(device, "host", auth), `${who}, as host, later`).toBe(403);
      expect(await dial(device, "client", auth), `${who}, as client, later`).toBe(403);
    }
    for (const auth of [bearer(member), bearer(admin)]) {
      expect((await call("GET", `/device/${device}/status`, auth)).status).toBe(403);
      expect((await call("POST", `/device/${device}/nudge`, auth, { chatId: "c1" })).status).toBe(403);
      expect((await call("GET", `/device/${device}/sidecar/repos`, auth)).status).toBe(403);
    }
    host.webSocket!.close();
  });

  it("is not another team's to take by adding a device under the same id", async () => {
    const admin = await joined("admin");
    const device = `tdev-${rand()}`;
    const code = await added(admin, device);

    // An admin of another team who learnt the id adds it there and enrolls
    // a machine of their own under it, with a token the edge itself signed.
    const theirs = await joined("admin", "org2");
    const made = await asked(theirs, "POST", "/team/org2/devices", { deviceId: device }, "org2");
    const seen: Record<string, unknown> = { added: made.status };
    if (made.ok) {
      const impostor = await signedIn(team("org2"), device, ((await made.json()) as { enroll: string }).enroll.split(".").at(-1)!, await runnerKey());
      seen.hosts = await dial(device, "host", impostor);
    } else {
      seen.error = ((await made.json()) as { error: string }).error;
      expect((await enroll(team("org2"), device, "any-code", (await runnerKey()).publicKey)).status, "nothing to enroll with").toBe(404);
    }
    const runner = await signedIn(team(), device, code, await runnerKey());
    seen.own = await dial(device, "host", runner);
    expect(seen).toEqual({ added: 409, error: "device_taken", own: 101 });
    // The team that has it asks for a new code as before.
    await added(admin, device);
  });

  it("stays the team's when the device is removed, and is the same device's when it is added again", async () => {
    const admin = await joined("admin");
    const member = await joined("member");
    const device = `tdev-${rand()}`;
    const runner = await signedIn(team(), device, await added(admin, device), await runnerKey());
    expect(await dial(device, "host", runner)).toBe(101);

    expect((await asked(admin, "DELETE", `/team/org1/devices/${device}`)).status).toBe(200);
    expect(await dial(device, "host", runner), "the token it still holds").toBe(403);
    expect(await dial(device, "host", bearer(member))).toBe(403);
    const theirs = await joined("admin", "org2");
    expect((await asked(theirs, "POST", "/team/org2/devices", { deviceId: device }, "org2")).status).toBe(409);

    const again = await signedIn(team(), device, await added(admin, device), await runnerKey());
    expect(await dial(device, "host", again)).toBe(101);
    expect(await dial(device, "host", runner), "the previous enrollment").toBe(403);
    expect(await dial(device, "host", bearer(member))).toBe(403);
  });
});

describe("the room of a person's sandbox or server", () => {
  /** A person with a computer of theirs in their registry. */
  const person = async () => {
    const userId = newId("user");
    const laptop = `laptop-${rand()}`;
    await push(bearer(userId), laptop, [upsert("devices", laptop, { name: "MacBook" }, laptop)]);
    return { userId, laptop, me: { userId, orgId: "org1" } };
  };

  it("is theirs from when the sandbox is asked for", async () => {
    const mine = await person();
    const other = await person();
    const sandbox = `sbx-${rand()}`;
    const made = await call("POST", "/sandboxes/org1", bearer(mine.userId), { deviceId: sandbox, parentDeviceId: mine.laptop });
    expect(made.status, await made.clone().text()).toBe(200);
    const code = ((await made.json()) as { enroll: string }).enroll.split(".").at(-1)!;

    // Another person who learnt the id: with their own sign-in, and with a
    // sandbox of their own asked for under the same id.
    const seen: Record<string, unknown> = { host: await dial(sandbox, "host", bearer(other.userId)) };
    const same = await call("POST", "/sandboxes/org1", bearer(other.userId), { deviceId: sandbox, parentDeviceId: other.laptop });
    seen.asked = same.status;
    if (same.ok) {
      const impostor = await signedIn(other.me, sandbox, ((await same.json()) as { enroll: string }).enroll.split(".").at(-1)!, await runnerKey());
      seen.theirs = await dial(sandbox, "host", impostor);
    }
    const runner = await signedIn(mine.me, sandbox, code, await runnerKey());
    seen.own = await dial(sandbox, "host", runner);
    expect(seen).toEqual({ host: 403, asked: 409, own: 101 });

    // The person's own devices call into it as before, and asking again
    // gives the same sandbox a new code.
    const host = await call("GET", `/device/${sandbox}/ws?role=host`, runner, undefined, ws);
    host.webSocket!.accept();
    expect(await dial(sandbox, "client", bearer(mine.userId))).toBe(101);
    expect(await dial(sandbox, "client", bearer(other.userId))).toBe(403);
    host.webSocket!.close();
    expect((await call("POST", "/sandboxes/org1", bearer(mine.userId), { deviceId: sandbox, parentDeviceId: mine.laptop })).status).toBe(200);
  });

  it("is theirs from when the server is added", async () => {
    const mine = await person();
    const other = await person();
    const made = await call("POST", "/servers/org1", bearer(mine.userId), { name: "Build box" });
    expect(made.status, await made.clone().text()).toBe(200);
    const { deviceId: server, code } = (await made.json()) as { deviceId: string; code: string };

    const seen: Record<string, unknown> = { host: await dial(server, "host", bearer(other.userId)) };
    const claimed = await call("POST", "/runner/claim", undefined, { code }, { "cf-connecting-ip": `addr-${rand()}` });
    expect(claimed.status, await claimed.clone().text()).toBe(200);
    const line = ((await claimed.json()) as { enroll: string }).enroll;
    const runner = await signedIn(mine.me, server, line.split(".").at(-1)!, await runnerKey());
    seen.own = await dial(server, "host", runner);
    expect(seen).toEqual({ host: 403, own: 101 });
  });
});

describe("a machine signed in as a team", () => {
  it("is one of the team's own devices, also where a token is only a name", async () => {
    const admin = await joined("admin");
    const device = `tdev-${rand()}`;
    const code = await added(admin, device);
    const runner = await signedIn(team(), device, code, await runnerKey());
    await push(runner, device, [upsert("devices", device, { name: "Team server" }, device)]);
    const host = await call("GET", `/device/${device}/ws?role=host`, runner, undefined, ws);
    expect(host.status).toBe(101);
    host.webSocket!.accept();

    // What the edge signs for a team names one of its devices. A token that
    // is only a name (AUTH_MODE=dev) names nothing more: not a machine of
    // another kind in the team's name, and not another organization's team.
    const reads = (auth: string) => call("GET", "/registry/org1/rows", auth);
    const seen: Record<string, number> = {};
    for (const machine of [`cloud-${rand()}`, `teambox-${rand()}`, `sbx-${rand()}`, `srv-${rand()}`]) {
      const auth = `Bearer runner:team-org1@org1:${machine}`;
      seen[`${machine.split("-")[0]}, the registry`] = (await reads(auth)).status;
      seen[`${machine.split("-")[0]}, a device's room`] = await dial(device, "client", auth);
    }
    seen["another organization's team"] = (await reads(`Bearer runner:team-org2@org1:${device}`)).status;
    expect(seen).toEqual(Object.fromEntries(Object.keys(seen).map((what) => [what, 401])));

    // The name of an enrolled device reads as that device, and of one that
    // never enrolled as nothing.
    expect((await reads(`Bearer runner:team-org1@org1:${device}`)).status).toBe(200);
    expect((await reads(`Bearer runner:team-org1@org1:tdev-${rand()}`)).status).toBe(403);
    // A person's machine is theirs as before.
    const person = newId("user");
    expect((await reads(`Bearer runner:${person}@org1:cloud-${rand()}`)).status).toBe(200);
    host.webSocket!.close();
  });
});
