import { describe, expect, it } from "vitest";
import { encodeHlc, type Op, type Row } from "./registry-core";
import {
  MAX_REQUEST_NOTES_PER_BATCH,
  MAX_REQUEST_NOTES_PER_WINDOW,
  REQUEST_NOTE_WINDOW_MS,
  requestCollapseId,
  requestNoteFor,
  requestPayload,
  requestRowRefusal,
  takeRequestNotes
} from "./request-pushes";
import { parsePrefs } from "./push-notify";

const hlc = encodeHlc(1_800_000_000_000, 0, "desk");
const upsert = (id: string, set: Op["set"]): Op => ({ kind: "requests", id, op: "upsert", set, hlc });
const row = (id: string, fields: Row["fields"], deleted = false): Row => ({ kind: "requests", id, seq: 1, deleted, fields, clocks: {} });

describe("a request row", () => {
  it("is said by the device that holds it, with what it asks for, and nothing else", () => {
    expect(requestRowRefusal("desk", false, undefined, upsert("r1", { ask: "agent", deviceId: "desk", createdAt: 1 }))).toBeNull();
    expect(requestRowRefusal("desk", false, undefined, upsert("r1", { ask: "mcp", deviceId: "desk" }))).toBeNull();
    expect(requestRowRefusal("laptop", false, undefined, upsert("r1", { ask: "agent", deviceId: "desk" }))).toBe("a request is said by the device that holds it");
    expect(requestRowRefusal("", false, undefined, upsert("r1", { ask: "agent", deviceId: "" }))).toBe("invalid request field: deviceId");
    expect(requestRowRefusal("desk", false, undefined, upsert("r1", { deviceId: "desk" }))).toBe("a new request says what it asks for");
    expect(requestRowRefusal("desk", false, undefined, upsert("r1", { ask: "plugin", deviceId: "desk" }))).toBe("invalid request field: ask");
    // What a request says is never here: not its command, address, reason or any words of an agent's.
    for (const key of ["command", "url", "reason", "title", "name", "args"]) {
      expect(requestRowRefusal("desk", false, undefined, upsert("r1", { ask: "mcp", deviceId: "desk", [key]: "x" })), key).toBe(`a request row holds no ${key}`);
    }
    const live = row("r1", { ask: "mcp", deviceId: "desk" });
    expect(requestRowRefusal("desk", false, live, upsert("r1", { createdAt: 2 }))).toBeNull();
    expect(requestRowRefusal("laptop", false, live, upsert("r1", { createdAt: 2 }))).toBe("a request is said by the device that holds it");
    expect(requestRowRefusal("desk", false, live, upsert("r1", { ask: "agent" }))).toBe("a request keeps what it asks for");
    expect(requestRowRefusal("desk", false, live, upsert("r1", { deviceId: null }))).toBe("invalid request field: deviceId");
    const remove: Op = { kind: "requests", id: "r1", op: "delete", hlc };
    expect(requestRowRefusal("desk", false, live, remove)).toBeNull();
    expect(requestRowRefusal("laptop", false, live, remove)).toBe("a request is said by the device that holds it");
    expect(requestRowRefusal("laptop", false, live, upsert("r1", { deviceId: "laptop" }))).toBe("a request is said by the device that holds it");
    expect(requestRowRefusal("laptop", false, undefined, remove)).not.toBeNull();
  });

  it("keeps the engine's full row id and checks its kind before telling the phone", () => {
    for (const [id, ask] of [["agent:q1", "agent"], ["mcp:m1", "mcp"], ["req-1", "mcp"]]) {
      const fields = { ask, deviceId: "desk" };
      expect(requestRowRefusal("desk", false, undefined, upsert(id, fields))).toBeNull();
      expect(requestNoteFor(undefined, row(id, fields))).toEqual({ ...fields, id });
    }
    for (const [id, ask] of [["agent:q1", "mcp"], ["mcp:m1", "agent"], ["unknown:1", "agent"], ["agent:", "agent"], ["r1", "unknown"]]) {
      const fields = { ask, deviceId: "desk" };
      expect(requestRowRefusal("desk", false, undefined, upsert(id, fields)), id).not.toBeNull();
      expect(requestNoteFor(undefined, row(id, fields)), id).toBeNull();
    }
  });

  it("is never one in a team's registry, and says nothing of rows of another kind", () => {
    expect(requestRowRefusal("tdev-1", true, undefined, upsert("r1", { ask: "agent", deviceId: "tdev-1" }))).toBe(
      "a request waits on a person's own device, never in a team's registry"
    );
    expect(requestRowRefusal("desk", true, undefined, { kind: "requests", id: "r1", op: "delete", hlc })).not.toBeNull();
    expect(requestRowRefusal("desk", false, undefined, { kind: "chats", id: "c1", op: "upsert", set: { title: "x" }, hlc })).toBeNull();
  });
});

describe("telling the phone of a request", () => {
  it("happens once, for a row the room never held", () => {
    const said = row("r1", { ask: "agent", deviceId: "desk", createdAt: 1 });
    expect(requestNoteFor(undefined, said)).toEqual({ ask: "agent", id: "r1", deviceId: "desk" });
    expect(requestNoteFor(said, { ...said, fields: { ...said.fields, createdAt: 2 } })).toBeNull();
    expect(requestNoteFor(row("r1", {}, true), said)).toBeNull();
    expect(requestNoteFor(undefined, row("r1", {}, true))).toBeNull();
    expect(requestNoteFor(undefined, undefined)).toBeNull();
    expect(requestNoteFor(undefined, { ...said, kind: "sessions" })).toBeNull();
  });

  it("says what it asks for, which request and which device, in the edge's own words", () => {
    expect(requestPayload({ ask: "agent", id: "r1", deviceId: "desk" })).toEqual({
      aps: {
        alert: { title: "Needs you", body: "An agent asks to change your agents" },
        sound: "default",
        "thread-id": "requests",
        category: "WAVEX_AGENT_REQUEST"
      },
      category: "request",
      request: { kind: "agent", id: "r1", deviceId: "desk" }
    });
    const mcp = requestPayload({ ask: "mcp", id: "r2", deviceId: "desk" });
    expect(mcp.aps.alert.body).toBe("An agent asks to add an MCP server");
    expect(mcp.aps.category).toBe("WAVEX_MCP_REQUEST");
    expect(requestCollapseId({ ask: "mcp", id: "r2", deviceId: "desk" })).toBe("req-r2");
  });

  it("is only so many at once, and within a while", () => {
    const sent: number[] = [];
    expect(takeRequestNotes(sent, 10, 0)).toBe(MAX_REQUEST_NOTES_PER_BATCH);
    let told = MAX_REQUEST_NOTES_PER_BATCH;
    while (told < MAX_REQUEST_NOTES_PER_WINDOW) told += takeRequestNotes(sent, 10, 1);
    expect(told).toBe(MAX_REQUEST_NOTES_PER_WINDOW);
    expect(takeRequestNotes(sent, 1, 2)).toBe(0);
    expect(takeRequestNotes(sent, 1, REQUEST_NOTE_WINDOW_MS + 1)).toBe(1);
  });

  it("goes only to a phone that asked for it", () => {
    expect(parsePrefs(undefined).requests).toBeUndefined();
    expect(parsePrefs({ requests: "yes" }).requests).toBeUndefined();
    expect(parsePrefs({ requests: true })).toEqual({ done: true, input: true, failed: true, requests: true });
  });
});
