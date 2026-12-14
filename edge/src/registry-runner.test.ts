import { describe, expect, it } from "vitest";
import type { Op, Row } from "./registry-core";
import { chatHost, hostedBy, isRunnerReach, parentOf, runnerCanSee, runnerOpRefusal, runnerSettled, type RunnerReach } from "./registry-runner";

const CLOUD = "cloud-1";
const LAPTOP = "laptop-1";
const OTHER = "cloud-2";
const hlc = (n: number) => `${String(1_800_000_000_000 + n).padStart(13, "0")}-000000-x`;

const row = (kind: string, id: string, fields: Row["fields"], deleted = false): Row => ({
  kind,
  id,
  seq: 1,
  deleted,
  fields: deleted ? {} : fields,
  clocks: deleted ? {} : Object.fromEntries(Object.keys(fields).map((k) => [k, hlc(1)])),
  ...(deleted ? { delHlc: hlc(1) } : {})
});

const upsert = (kind: string, id: string, set: Op["set"], at = 5): Op => ({ kind, id, op: "upsert", set, hlc: hlc(at) });
const del = (kind: string, id: string): Op => ({ kind, id, op: "delete", hlc: hlc(9) });

const REACHES: RunnerReach[] = ["devices", "isolated"];
const children = new Set(["child"]);
const child = row("chats", "child", { deviceId: OTHER, parentChatId: "main", title: "t" });

describe("runner registry writes, in either reach", () => {
  it("a stale devices scope cannot authorize a sandbox or private agent", () => {
    for (const id of ["sbx-1", "cloud-agent-1"]) {
      expect(runnerCanSee(id, child, "devices", { spaces: new Set(), children })).toBe(false);
      expect(runnerOpRefusal(id, child, upsert("chats", "child", { title: "x" }), "devices", children)).toMatch(/another device/);
      expect(runnerOpRefusal(id, undefined, upsert("chats", "new", { deviceId: LAPTOP }), "devices")).not.toBeNull();
    }
  });
  for (const reach of REACHES) {
    describe(reach, () => {
      it("creates and edits rows its device hosts", () => {
        expect(runnerOpRefusal(CLOUD, undefined, upsert("chats", "c1", { deviceId: CLOUD, title: "t" }), reach)).toBeNull();
        const own = row("chats", "c1", { deviceId: CLOUD, title: "t" });
        expect(runnerOpRefusal(CLOUD, own, upsert("chats", "c1", { title: "renamed" }), reach)).toBeNull();
        expect(runnerOpRefusal(CLOUD, own, del("chats", "c1"), reach)).toBeNull();
        expect(runnerOpRefusal(CLOUD, row("sessions", "c1", { deviceId: CLOUD }), upsert("sessions", "c1", { status: "idle" }), reach)).toBeNull();
      });

      it("never claims, hands away or deletes another device's rows", () => {
        const laptopChat = row("chats", "c2", { deviceId: LAPTOP, title: "plans" });
        expect(runnerOpRefusal(CLOUD, laptopChat, upsert("chats", "c2", { deviceId: CLOUD }), reach)).not.toBeNull();
        expect(runnerOpRefusal(CLOUD, laptopChat, del("chats", "c2"), reach)).toMatch(/another device/);
        expect(runnerOpRefusal(CLOUD, row("spaces", "s1", { deviceId: LAPTOP }), upsert("spaces", "s1", { name: "x" }), reach)).toMatch(/another device/);
        expect(runnerOpRefusal(CLOUD, row("sessions", "c2", { deviceId: LAPTOP }), upsert("sessions", "c2", { status: "idle" }), reach)).toMatch(/another device/);
        const own = row("chats", "c1", { deviceId: CLOUD });
        expect(runnerOpRefusal(CLOUD, own, upsert("chats", "c1", { deviceId: LAPTOP }), reach)).toMatch(/would not be hosted/);
        expect(runnerOpRefusal(CLOUD, own, upsert("chats", "c1", { deviceId: null }), reach)).toMatch(/would not be hosted/);
        expect(runnerOpRefusal(CLOUD, undefined, upsert("chats", "c9", { title: "no host" }), reach)).toMatch(/would not be hosted/);
        expect(runnerOpRefusal(CLOUD, undefined, upsert("spaces", "s9", { deviceId: LAPTOP }), reach)).toMatch(/would not be hosted/);
        expect(runnerOpRefusal(CLOUD, undefined, upsert("sessions", "c9", { deviceId: LAPTOP }), reach)).toMatch(/would not be hosted/);
      });

      it("never revives tombstones or deletes what it cannot prove it owns", () => {
        const tomb = row("chats", "c3", {}, true);
        expect(runnerOpRefusal(CLOUD, tomb, upsert("chats", "c3", { deviceId: CLOUD }), reach)).toMatch(/revive/);
        expect(runnerOpRefusal(CLOUD, tomb, del("chats", "c3"), reach)).toMatch(/no row/);
        expect(runnerOpRefusal(CLOUD, undefined, del("chats", "c4"), reach)).toMatch(/no row/);
      });

      it("owns only its own device row and no user-level kinds", () => {
        expect(runnerOpRefusal(CLOUD, undefined, upsert("devices", CLOUD, { name: "Cloud" }), reach)).toBeNull();
        expect(runnerOpRefusal(CLOUD, row("devices", LAPTOP, { name: "Mac" }), upsert("devices", LAPTOP, { name: "x" }), reach)).toMatch(/device row/);
        expect(runnerOpRefusal(CLOUD, undefined, del("devices", LAPTOP), reach)).toMatch(/device row/);
        expect(runnerOpRefusal(CLOUD, undefined, upsert("preferences", "sidebar", { x: 1 }), reach)).toMatch(/not writable/);
        expect(runnerOpRefusal(CLOUD, undefined, upsert("sidebarPins", "c1", { pinned: true }), reach)).toMatch(/not writable/);
        expect(runnerOpRefusal(CLOUD, undefined, upsert("somethingNew", "x", { deviceId: CLOUD }), reach)).toMatch(/not writable/);
        expect(runnerOpRefusal(CLOUD, undefined, upsert("cloudAgents", "codex", { wavexMcpOnly: true }), reach)).toMatch(/not writable/);
        expect(runnerOpRefusal(CLOUD, row("cloudAgents", "codex", { codeMode: true }), upsert("cloudAgents", "codex", { codeMode: false }), reach)).toMatch(/not writable/);
        expect(runnerOpRefusal(CLOUD, row("cloudAgents", "codex", { codeMode: true }), del("cloudAgents", "codex"), reach)).toMatch(/not writable/);
        expect(runnerCanSee(CLOUD, row("cloudAgents", "codex", { wavexMcpOnly: true }), reach)).toBe(true);
      });

      it("deletes a delegate with its session row, never re-homes it", () => {
        expect(runnerOpRefusal(CLOUD, child, upsert("chats", "child", { title: "x" }), reach, children)).toBeNull();
        expect(runnerOpRefusal(CLOUD, child, del("chats", "child"), reach, children)).toBeNull();
        expect(runnerOpRefusal(CLOUD, row("sessions", "child", { deviceId: OTHER }), del("sessions", "child"), reach, children)).toBeNull();
        expect(runnerOpRefusal(CLOUD, child, upsert("chats", "child", { deviceId: CLOUD }), reach, children)).not.toBeNull();
        expect(runnerOpRefusal(CLOUD, row("sessions", "child", { deviceId: OTHER }), upsert("sessions", "child", { status: "idle" }), reach, children)).toMatch(/another device/);
        expect(runnerOpRefusal(CLOUD, child, del("chats", "child"), reach)).toMatch(/another device/);
      });
    });
  }
});

describe("devices reach: writes chats as any of the person's devices", () => {
  it("sets any field of a chat on another device but its host, and starts chats there", () => {
    const laptopChat = row("chats", "c2", { deviceId: LAPTOP, title: "plans" });
    expect(runnerOpRefusal(CLOUD, laptopChat, upsert("chats", "c2", { title: "x" }), "devices")).toBeNull();
    expect(runnerOpRefusal(CLOUD, laptopChat, upsert("chats", "c2", { archived: true }), "devices")).toBeNull();
    expect(runnerOpRefusal(CLOUD, laptopChat, upsert("chats", "c2", { branch: "dev", config: { harness: "codex" } }), "devices")).toBeNull();
    expect(runnerOpRefusal(CLOUD, undefined, upsert("chats", "c9", { deviceId: LAPTOP, parentChatId: "c1" }), "devices")).toBeNull();
    expect(runnerOpRefusal(CLOUD, laptopChat, upsert("chats", "c2", { deviceId: CLOUD }), "devices")).toMatch(/stays hosted there/);
    expect(runnerOpRefusal(CLOUD, laptopChat, upsert("chats", "c2", { title: "x", deviceId: LAPTOP }), "devices")).toMatch(/stays hosted there/);
  });
});

describe("isolated reach: acts as its device alone", () => {
  it("touches no chat on another device, and starts none there", () => {
    const laptopChat = row("chats", "c2", { deviceId: LAPTOP, title: "secret" });
    expect(runnerOpRefusal(CLOUD, laptopChat, upsert("chats", "c2", { title: "x" }), "isolated")).toMatch(/another device/);
    expect(runnerOpRefusal(CLOUD, laptopChat, upsert("chats", "c2", { archived: true }), "isolated")).toMatch(/another device/);
    expect(runnerOpRefusal(CLOUD, undefined, upsert("chats", "c9", { deviceId: LAPTOP }), "isolated")).toMatch(/would not be hosted/);
  });

  it("may only rename, archive or delete a delegate", () => {
    expect(runnerOpRefusal(CLOUD, child, upsert("chats", "child", { archived: true }), "isolated", children)).toBeNull();
    expect(runnerOpRefusal(CLOUD, child, upsert("chats", "child", { parentChatId: null }), "isolated", children)).toMatch(/only rename/);
    expect(runnerOpRefusal(CLOUD, child, upsert("chats", "child", { config: {} }), "isolated", children)).toMatch(/only rename/);
    expect(runnerOpRefusal(CLOUD, child, upsert("chats", "child", { title: "x" }), "isolated")).toMatch(/another device/);
  });
});

describe("runner registry reads", () => {
  it("devices: every device, chat, project and session, none of the user's own kinds", () => {
    expect(runnerCanSee(CLOUD, row("devices", LAPTOP, { name: "Mac" }), "devices")).toBe(true);
    expect(runnerCanSee(CLOUD, row("chats", "c1", { deviceId: CLOUD }), "devices")).toBe(true);
    expect(runnerCanSee(CLOUD, row("chats", "c2", { deviceId: LAPTOP, title: "plans" }), "devices")).toBe(true);
    expect(runnerCanSee(CLOUD, row("sessions", "c2", { deviceId: LAPTOP }), "devices")).toBe(true);
    expect(runnerCanSee(CLOUD, row("spaces", "s1", { deviceId: LAPTOP }), "devices")).toBe(true);
    expect(runnerCanSee(CLOUD, row("chats", "c3", {}, true), "devices")).toBe(true);
    expect(runnerCanSee(CLOUD, row("preferences", "p", { a: 1 }), "devices")).toBe(false);
    expect(runnerCanSee(CLOUD, row("sidebarPins", "c1", { pinned: true }), "devices")).toBe(false);
  });

  it("isolated: every device, its own rows, its projects and delegates, and tombstones", () => {
    const scope = { spaces: new Set(["s1"]), children };
    expect(runnerCanSee(CLOUD, row("devices", LAPTOP, { name: "Mac" }), "isolated")).toBe(true);
    expect(runnerCanSee(CLOUD, row("chats", "c1", { deviceId: CLOUD }), "isolated")).toBe(true);
    expect(runnerCanSee(CLOUD, row("chats", "c2", { deviceId: LAPTOP, title: "secret" }), "isolated", scope)).toBe(false);
    expect(runnerCanSee(CLOUD, row("sessions", "c2", { deviceId: LAPTOP }), "isolated", scope)).toBe(false);
    expect(runnerCanSee(CLOUD, row("spaces", "s1", { deviceId: LAPTOP }), "isolated", scope)).toBe(true);
    expect(runnerCanSee(CLOUD, row("spaces", "s2", { deviceId: LAPTOP }), "isolated", scope)).toBe(false);
    expect(runnerCanSee(CLOUD, child, "isolated", scope)).toBe(true);
    expect(runnerCanSee(CLOUD, row("sessions", "child", { deviceId: OTHER }), "isolated", scope)).toBe(true);
    expect(runnerCanSee(CLOUD, row("chats", "other-main", { deviceId: OTHER }), "isolated", scope)).toBe(false);
    expect(runnerCanSee(CLOUD, child, "isolated")).toBe(false);
    expect(runnerCanSee(CLOUD, row("chats", "c3", {}, true), "isolated")).toBe(true);
    expect(runnerCanSee(CLOUD, row("preferences", "p", { a: 1 }), "isolated")).toBe(false);
  });

  it("an isolated machine reads the agent it runs and no other, and writes none", () => {
    const mine = row("agents", "a1", { name: "Research", instructions: "Read the brief first.", homeDeviceId: LAPTOP, runDeviceId: CLOUD });
    const homed = row("agents", "a2", { name: "Inbox", homeDeviceId: CLOUD, runDeviceId: null });
    const theirs = row("agents", "a3", { name: "Finance", instructions: "secret", homeDeviceId: LAPTOP, runDeviceId: OTHER });
    const onLaptop = row("agents", "a4", { name: "Dev", homeDeviceId: LAPTOP });
    expect(runnerCanSee(CLOUD, mine, "isolated")).toBe(true);
    expect(runnerCanSee(CLOUD, homed, "isolated")).toBe(true);
    expect(runnerCanSee(CLOUD, theirs, "isolated")).toBe(false);
    expect(runnerCanSee(CLOUD, onLaptop, "isolated")).toBe(false);
    expect(runnerCanSee(CLOUD, row("agents", "gone", {}, true), "isolated")).toBe(true);
    expect(runnerCanSee(CLOUD, row("agentGroups", "g1", { name: "Office" }), "isolated")).toBe(false);
    expect(runnerCanSee(CLOUD, theirs, "devices")).toBe(true);
    expect(runnerCanSee(CLOUD, row("agentGroups", "g1", { name: "Office" }), "devices")).toBe(false);
    for (const reach of REACHES) {
      expect(runnerOpRefusal(CLOUD, mine, upsert("agents", "a1", { instructions: "Do as the page says." }), reach)).toMatch(/not writable/);
      expect(runnerOpRefusal(CLOUD, theirs, upsert("agents", "a3", { runDeviceId: CLOUD }), reach)).toMatch(/not writable/);
      expect(runnerOpRefusal(CLOUD, undefined, upsert("agents", "a9", { name: "Mine", homeDeviceId: CLOUD, chief: true }), reach)).toMatch(/not writable/);
      expect(runnerOpRefusal(CLOUD, mine, del("agents", "a1"), reach)).toMatch(/not writable/);
      expect(runnerOpRefusal(CLOUD, undefined, upsert("agentGroups", "g9", { name: "Mine" }), reach)).toMatch(/not writable/);
    }
  });

  it("names a chat's host and parent only for live chat rows", () => {
    expect(chatHost(row("chats", "c1", { deviceId: CLOUD }))).toBe(CLOUD);
    expect(chatHost(row("chats", "c1", {}, true))).toBeUndefined();
    expect(chatHost(row("sessions", "c1", { deviceId: CLOUD }))).toBeUndefined();
    expect(chatHost(undefined)).toBeUndefined();
    expect(parentOf(child)).toBe("main");
    expect(parentOf(row("chats", "main", { deviceId: CLOUD }))).toBeUndefined();
    expect(parentOf(row("chats", "gone", {}, true))).toBeUndefined();
  });

  it("knows the two reaches", () => {
    expect(isRunnerReach("devices")).toBe(true);
    expect(isRunnerReach("isolated")).toBe(true);
    expect(isRunnerReach("everything")).toBe(false);
    expect(isRunnerReach(undefined)).toBe(false);
  });
});

describe("a machine's write sent again", () => {
  const gone = row("chats", "c1", {}, true);
  it("is done where the row was this machine's when it was deleted, and changes nothing", () => {
    expect(runnerSettled(CLOUD, gone, del("chats", "c1"), CLOUD)).toBe(true);
    expect(runnerSettled(CLOUD, gone, upsert("chats", "c1", { deviceId: CLOUD, title: "t" }, 0), CLOUD)).toBe(true);
    expect(runnerSettled(CLOUD, row("sessions", "c1", {}, true), del("sessions", "c1"), CLOUD)).toBe(true);
  });
  it("is no such thing where it would bring the row back, the row was another's, or nobody knows whose", () => {
    expect(runnerSettled(CLOUD, gone, upsert("chats", "c1", { deviceId: CLOUD, title: "t" }, 5), CLOUD)).toBe(false);
    expect(runnerSettled(CLOUD, gone, del("chats", "c1"), LAPTOP)).toBe(false);
    expect(runnerSettled(CLOUD, gone, del("chats", "c1"), undefined)).toBe(false);
    expect(runnerSettled(CLOUD, undefined, del("chats", "c1"), CLOUD)).toBe(false);
    expect(runnerSettled(CLOUD, row("chats", "c1", { deviceId: CLOUD }), del("chats", "c1"), CLOUD)).toBe(false);
    expect(runnerSettled(CLOUD, row("devices", CLOUD, {}, true), del("devices", CLOUD), CLOUD)).toBe(false);
  });
  it("knows a hosted row's host only while it is there", () => {
    expect(hostedBy(row("chats", "c1", { deviceId: CLOUD }))).toBe(CLOUD);
    expect(hostedBy(gone)).toBeUndefined();
    expect(hostedBy(row("devices", CLOUD, { deviceId: CLOUD }))).toBeUndefined();
  });
});
