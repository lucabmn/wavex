import { describe, expect, it } from "vitest";
import {
  applyOp,
  encodeHlc,
  hlcNewer,
  MAX_AGENT_INSTRUCTIONS_UNITS,
  maxClock,
  rowToSeedOp,
  validateOp,
  type Op,
  type Row
} from "./registry-core";

const hlc = (ms: number, device = "dev-a", counter = 0) => encodeHlc(ms, counter, device);

const upsert = (over: Partial<Op> = {}): Op => ({
  kind: "chats",
  id: "chat-1",
  op: "upsert",
  set: { title: "hello", archived: false },
  hlc: hlc(1000),
  ...over
});

const applied = (row: Row | undefined, op: Op): Row => {
  const result = applyOp(row, op);
  expect(result.changed).toBe(true);
  expect(result.row).toBeDefined();
  return result.row as Row;
};

describe("an op's shape", () => {
  it("is refused where a name is not text, however it would read as one", () => {
    const odd = (over: Record<string, unknown>): Op => ({ ...upsert(), ...over }) as unknown as Op;
    expect(validateOp(null as unknown as Op)).toBe("bad op");
    expect(validateOp("chats" as unknown as Op)).toBe("bad op");
    expect(validateOp(odd({ kind: ["chats"] }))).toBe("bad kind");
    expect(validateOp(odd({ id: 123 }))).toBe("bad id");
    expect(validateOp(odd({ id: ["chat-1"] }))).toBe("bad id");
    expect(validateOp(odd({ hlc: [hlc(1000)] }))).toBe("bad hlc");
    expect(validateOp(odd({ clocks: "title" }))).toBe("bad clocks");
    expect(validateOp(odd({ clocks: { title: [hlc(1000)] } }))).toBe("bad clock: title");
    expect(validateOp(odd({ clocks: { title: hlc(1000) } }))).toBeNull();
    expect(validateOp(upsert())).toBeNull();
  });
});

describe("sidebar pin validation", () => {
  it("accepts separate membership and order writes, but not malformed keys or row deletion", () => {
    expect(validateOp(upsert({ kind: "sidebarPins", set: { pinned: false } }))).toBeNull();
    expect(validateOp(upsert({ kind: "sidebarPins", set: { orderKey: "8ab8" } }))).toBeNull();
    const invalidFields: NonNullable<Op["set"]>[] = [
      { orderKey: "80" },
      { orderKey: "" },
      { orderKey: "G" },
      { pinned: "true" },
      { other: true }
    ];
    for (const set of invalidFields) {
      expect(validateOp(upsert({ kind: "sidebarPins", set }))).not.toBeNull();
    }
    expect(validateOp({ kind: "sidebarPins", id: "a", op: "delete", hlc: hlc(1) })).not.toBeNull();
  });
});

describe("cloud agent choice validation", () => {
  it("holds only its three choices, each a boolean or cleared", () => {
    const op = (set: NonNullable<Op["set"]>) => upsert({ kind: "cloudAgents", set });
    expect(validateOp(op({ wavexMcpOnly: true, codeMode: false, nativeSubagents: true }))).toBeNull();
    expect(validateOp(op({ codeMode: null }))).toBeNull();
    const invalid: NonNullable<Op["set"]>[] = [{ wavexMcpOnly: "yes" }, { codeMode: 1 }, { somethingElse: true }];
    for (const set of invalid) {
      expect(validateOp(op(set))).not.toBeNull();
    }
  });
});

describe("agent validation", () => {
  const agent = (set: NonNullable<Op["set"]>) => upsert({ kind: "agents", id: "a1", set });
  const group = (set: NonNullable<Op["set"]>) => upsert({ kind: "agentGroups", id: "g1", set });

  it("accepts an agent as a client writes it, whole or one field at a time", () => {
    expect(
      validateOp(
        agent({
          id: "a1",
          name: "Research",
          icon: { kind: "emoji", value: "🔎" },
          role: "Reads what you send it",
          groupId: null,
          chief: false,
          instructions: "Read the brief first.",
          config: { harness: "codex" },
          homeDeviceId: "mac",
          runDeviceId: null,
          place: "host",
          voice: null,
          allowedServers: null,
          allowedIntegrations: ["sharepoint"],
          mainChatId: null,
          archived: false,
          createdAt: 1_800_000_000_000
        })
      )
    ).toBeNull();
    expect(validateOp(agent({ instructions: null }))).toBeNull();
    expect(validateOp(agent({ place: "somewhere" }))).toBeNull();
    expect(validateOp(upsert({ kind: "agents", id: "a1", op: "delete", set: undefined }))).toBeNull();
    expect(validateOp(group({ id: "g1", name: "Office", hue: "blue", leadAgentId: null, orderKey: "8", createdAt: 1 }))).toBeNull();
  });

  it("lets a newer client's field through, so a new field needs no deploy", () => {
    expect(validateOp(agent({ fieldFromANewerClient: { any: "shape" } }))).toBeNull();
    expect(validateOp(group({ fieldFromANewerClient: 3 }))).toBeNull();
  });

  it("holds instructions to what one op carries, measured as it is sent", () => {
    expect(validateOp(agent({ instructions: "a".repeat(MAX_AGENT_INSTRUCTIONS_UNITS) }))).toBeNull();
    expect(validateOp(agent({ instructions: "a".repeat(MAX_AGENT_INSTRUCTIONS_UNITS + 1) }))).toBe("invalid agent field: instructions");
    // A line break is one character and two on the wire.
    expect(validateOp(agent({ instructions: "\n".repeat(MAX_AGENT_INSTRUCTIONS_UNITS / 2) }))).toBeNull();
    expect(validateOp(agent({ instructions: "\n".repeat(MAX_AGENT_INSTRUCTIONS_UNITS / 2 + 1) }))).toBe("invalid agent field: instructions");
  });

  it("refuses a known field of the wrong shape, and names it", () => {
    const invalid: [NonNullable<Op["set"]>, string][] = [
      [{ name: "" }, "name"],
      [{ name: null }, "name"],
      [{ name: "n".repeat(129) }, "name"],
      [{ chief: "true" }, "chief"],
      [{ chief: null }, "chief"],
      [{ archived: 1 }, "archived"],
      [{ homeDeviceId: null }, "homeDeviceId"],
      [{ homeDeviceId: "" }, "homeDeviceId"],
      [{ runDeviceId: 7 }, "runDeviceId"],
      [{ place: "Host" }, "place"],
      [{ place: null }, "place"],
      [{ instructions: ["a"] }, "instructions"],
      [{ config: "codex" }, "config"],
      [{ config: [] }, "config"],
      [{ icon: "🔎" }, "icon"],
      [{ allowedServers: "all" }, "allowedServers"],
      [{ allowedServers: [1] }, "allowedServers"],
      [{ allowedServers: [""] }, "allowedServers"],
      [{ allowedIntegrations: Array.from({ length: 65 }, (_, i) => `i${i}`) }, "allowedIntegrations"],
      [{ createdAt: "now" }, "createdAt"],
      [{ createdAt: -1 }, "createdAt"]
    ];
    for (const [set, field] of invalid) expect(validateOp(agent(set)), JSON.stringify(set)).toBe(`invalid agent field: ${field}`);
    expect(validateOp(group({ name: "" }))).toBe("invalid agent group field: name");
    expect(validateOp(group({ hue: "#ff0000" }))).toBe("invalid agent group field: hue");
    expect(validateOp(group({ leadAgentId: 4 }))).toBe("invalid agent group field: leadAgentId");
  });

  it("checks no field by a name every object has", () => {
    expect(validateOp(agent({ constructor: "x", toString: 1, hasOwnProperty: null }))).toBeNull();
  });
});

describe("hlc", () => {
  it("orders by (ms, counter, device) lexicographically", () => {
    expect(hlc(2) > hlc(1)).toBe(true);
    expect(encodeHlc(1, 2, "a") > encodeHlc(1, 1, "a")).toBe(true);
    expect(encodeHlc(1, 1, "b") > encodeHlc(1, 1, "a")).toBe(true);
    expect(hlc(10000) > hlc(999)).toBe(true);
    expect(hlcNewer(hlc(1), undefined)).toBe(true);
    expect(hlcNewer(hlc(1), hlc(1))).toBe(false);
  });
});

describe("applyOp", () => {
  it("creates rows via upsert, never via update", () => {
    const row = applied(undefined, upsert());
    expect(row.fields).toEqual({ title: "hello", archived: false });
    expect(row.clocks.title).toBe(hlc(1000));
    expect(row.deleted).toBe(false);

    const miss = applyOp(undefined, { ...upsert(), op: "update" });
    expect(miss.changed).toBe(false);
    expect(miss.row).toBeUndefined();
  });

  it("field-level LWW: newer clock wins, older loses, ties lose", () => {
    let row = applied(undefined, upsert());
    const older = applyOp(row, {
      kind: "chats",
      id: "chat-1",
      op: "update",
      set: { title: "stale" },
      hlc: hlc(500)
    });
    expect(older.changed).toBe(false);
    const replay = applyOp(row, upsert());
    expect(replay.changed).toBe(false);
    row = applied(row, {
      kind: "chats",
      id: "chat-1",
      op: "update",
      set: { title: "renamed" },
      hlc: hlc(2000, "dev-b")
    });
    expect(row.fields).toEqual({ title: "renamed", archived: false });
    expect(row.clocks.archived).toBe(hlc(1000));
  });

  it("same-ms conflicts settle by device id, deterministically", () => {
    const base = applied(undefined, upsert());
    const fromA: Op = { kind: "chats", id: "chat-1", op: "update", set: { title: "A" }, hlc: hlc(5000, "dev-a") };
    const fromB: Op = { kind: "chats", id: "chat-1", op: "update", set: { title: "B" }, hlc: hlc(5000, "dev-b") };
    const ab = applyOp(applyOp(base, fromA).row, fromB);
    const ba = applyOp(applyOp(base, fromB).row, fromA);
    expect((ab.row as Row).fields.title).toBe("B");
    expect((ba.row as Row).fields.title).toBe("B");
  });

  it("null field values delete the field (still clocked)", () => {
    let row = applied(undefined, upsert({ set: { title: "x", name: "y" } }));
    row = applied(row, {
      kind: "chats",
      id: "chat-1",
      op: "update",
      set: { name: null },
      hlc: hlc(2000)
    });
    expect(row.fields).toEqual({ title: "x" });
    expect(row.clocks.name).toBe(hlc(2000));
    const stale = applyOp(row, {
      kind: "chats",
      id: "chat-1",
      op: "update",
      set: { name: "zombie" },
      hlc: hlc(1500)
    });
    expect(stale.changed).toBe(false);
  });

  it("delete tombstones only when causally newer than the row", () => {
    const row = applied(undefined, upsert({ hlc: hlc(1000) }));
    const staleDelete = applyOp(row, { kind: "chats", id: "chat-1", op: "delete", hlc: hlc(500) });
    expect(staleDelete.changed).toBe(false);
    const gone = applied(row, { kind: "chats", id: "chat-1", op: "delete", hlc: hlc(2000) });
    expect(gone.deleted).toBe(true);
    expect(gone.delHlc).toBe(hlc(2000));
    expect(gone.fields).toEqual({});
    const update = applyOp(gone, {
      kind: "chats",
      id: "chat-1",
      op: "update",
      set: { title: "ghost" },
      hlc: hlc(3000)
    });
    expect(update.changed).toBe(false);
    const staleRevive = applyOp(gone, upsert({ hlc: hlc(1500) }));
    expect(staleRevive.changed).toBe(false);
    const revived = applied(gone, upsert({ set: { title: "back" }, hlc: hlc(4000) }));
    expect(revived.deleted).toBe(false);
    expect(revived.fields).toEqual({ title: "back" });
  });

  it("delete on a missing row plants a guard tombstone", () => {
    const gone = applied(undefined, { kind: "chats", id: "chat-9", op: "delete", hlc: hlc(1000) });
    expect(gone.deleted).toBe(true);
    const late = applyOp(gone, upsert({ id: "chat-9", hlc: hlc(500) }));
    expect(late.changed).toBe(false);
  });

  it("per-field clock overrides (re-seed) preserve original causality", () => {
    let row = applied(undefined, upsert({ set: { title: "old", status: "idle" } }));
    row = applied(row, {
      kind: "chats",
      id: "chat-1",
      op: "update",
      set: { status: "working" },
      hlc: hlc(9000)
    });
    const seeded = applied(undefined, rowToSeedOp(row));
    expect(seeded.fields).toEqual(row.fields);
    expect(seeded.clocks).toEqual(row.clocks);
    const stale = applyOp(seeded, {
      kind: "chats",
      id: "chat-1",
      op: "update",
      set: { status: "errored" },
      hlc: hlc(5000)
    });
    expect(stale.changed).toBe(false);
  });

  it("rowToSeedOp round-trips tombstones", () => {
    const gone = applied(undefined, { kind: "spaces", id: "sp-1", op: "delete", hlc: hlc(7000) });
    const seeded = applied(undefined, rowToSeedOp(gone));
    expect(seeded.deleted).toBe(true);
    expect(seeded.delHlc).toBe(hlc(7000));
  });

  it("converges over every causally-valid arrival order", () => {
    const create = upsert({ hlc: hlc(1000) });
    const races: Op[] = [
      { kind: "chats", id: "chat-1", op: "update", set: { title: "renamed" }, hlc: hlc(3000, "dev-b") },
      { kind: "chats", id: "chat-1", op: "update", set: { archived: true }, hlc: hlc(2000, "dev-c") },
      { kind: "chats", id: "chat-1", op: "upsert", set: { title: "other", cwd: "/tmp" }, hlc: hlc(2500, "dev-d") }
    ];
    const outcomes: Row[] = [];
    const permute = (rest: Op[], acc: Op[]) => {
      if (rest.length === 0) {
        let row: Row | undefined;
        for (const op of [create, ...acc]) row = applyOp(row, op).row ?? row;
        outcomes.push(row as Row);
        return;
      }
      for (let i = 0; i < rest.length; i++) {
        permute([...rest.slice(0, i), ...rest.slice(i + 1)], [...acc, rest[i]]);
      }
    };
    permute(races, []);
    expect(outcomes).toHaveLength(6);
    for (const outcome of outcomes) {
      expect(outcome.fields).toEqual(outcomes[0].fields);
      expect(outcome.clocks).toEqual(outcomes[0].clocks);
      expect(outcome.deleted).toBe(false);
    }
    expect(outcomes[0].fields.title).toBe("renamed");
    expect(outcomes[0].fields.archived).toBe(true);
    expect(outcomes[0].fields.cwd).toBe("/tmp");
  });

  it("drops an update that outruns its row's create (never invent rows)", () => {
    const early = applyOp(undefined, {
      kind: "chats",
      id: "chat-1",
      op: "update",
      set: { title: "too early" },
      hlc: hlc(3000)
    });
    expect(early.changed).toBe(false);
    const row = applied(undefined, upsert({ hlc: hlc(1000) }));
    expect(row.fields.title).toBe("hello");
  });
});

describe("validateOp", () => {
  it("accepts well-formed ops and rejects malformed ones", () => {
    expect(validateOp(upsert())).toBeNull();
    expect(validateOp({ ...upsert(), kind: "Nope Kind" })).toMatch(/kind/);
    expect(validateOp({ ...upsert(), id: "" })).toMatch(/id/);
    expect(validateOp({ ...upsert(), op: "merge" as unknown as Op["op"] })).toMatch(/op/);
    expect(validateOp({ ...upsert(), hlc: "not-a-clock" })).toMatch(/hlc/);
    expect(validateOp({ ...upsert(), set: undefined })).toMatch(/set/);
    expect(validateOp({ ...upsert(), set: { "bad field!": 1 } })).toMatch(/field/);
    expect(validateOp({ kind: "chats", id: "c", op: "delete", hlc: hlc(1), set: {} })).toMatch(/delete/);
    expect(validateOp({ ...upsert(), clocks: { title: "junk" } })).toMatch(/clock/);
    const huge = upsert({ set: { blob: "x".repeat(20_000) } });
    expect(validateOp(huge)).toMatch(/large/);
  });
});

describe("maxClock", () => {
  it("returns the newest clock across fields and tombstone", () => {
    const row = applied(undefined, upsert({ set: { a: 1, b: 2 }, hlc: hlc(1000) }));
    const bumped = applied(row, {
      kind: "chats",
      id: "chat-1",
      op: "update",
      set: { b: 3 },
      hlc: hlc(5000)
    });
    expect(maxClock(bumped)).toBe(hlc(5000));
    expect(maxClock({ kind: "x", id: "y", seq: 0, deleted: true, delHlc: hlc(9), fields: {}, clocks: {} })).toBe(hlc(9));
  });
});
