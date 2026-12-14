import { describe, expect, it } from "vitest";
import { MAX_MEMBER_DEVICES, capMemberOutcomes, memberDevice, outcomeKey, type PushOutcome } from "./push-outcomes";

const note = (lastOkAt = 0): PushOutcome => ({ ok: lastOkAt > 0 ? 1 : 0, rejected: 0, lastOkAt });

describe("the name a push is noted under", () => {
  it("is the device's own, and a member's with who they are before it", () => {
    expect(outcomeKey("tdev-box")).toBe("tdev-box");
    expect(outcomeKey("")).toBe("(unknown)");
    expect(outcomeKey("ios-ab12cd34", "user_bob")).toBe("mbr-user_bob/ios-ab12cd34");
    expect(outcomeKey("", "user_bob")).toBe("mbr-user_bob/(unknown)");
  });

  it("takes from a member only what a device's id looks like", () => {
    expect(memberDevice("3f6c1c0e-7a52-4a53-9d0e-0d6a8b6f2f11")).toBe("3f6c1c0e-7a52-4a53-9d0e-0d6a8b6f2f11");
    for (const said of ["", "tdev-box/../x", "a b", "x".repeat(129), 7, null, undefined]) expect(memberDevice(said), String(said)).toBe("");
    // Whatever they call it, the note stays theirs and reads as no device of the team's.
    expect(outcomeKey("tdev-box", "user_bob")).toBe("mbr-user_bob/tdev-box");
    expect(outcomeKey("mbr-user_eve/phone", "user_bob")).toBe("mbr-user_bob/(unknown)");
  });
});

describe("how many devices of one member a room notes", () => {
  it("is held to the newest, and no one else's note goes for it", () => {
    const outcomes: Record<string, PushOutcome> = { "tdev-box": note(1), [outcomeKey("phone", "user_eve")]: note(2) };
    for (let i = 0; i < MAX_MEMBER_DEVICES + 3; i += 1) outcomes[outcomeKey(`phone-${i}`, "user_bob")] = note(100 + i);
    const kept = Object.keys(capMemberOutcomes(outcomes));
    expect(kept.filter((key) => key.startsWith("mbr-user_bob/"))).toEqual(
      Array.from({ length: MAX_MEMBER_DEVICES }, (_, i) => `mbr-user_bob/phone-${i + 3}`)
    );
    expect(kept).toContain("tdev-box");
    expect(kept).toContain("mbr-user_eve/phone");
  });

  it("drops of those that never pushed the ones noted first", () => {
    const outcomes: Record<string, PushOutcome> = {};
    for (let i = 0; i < MAX_MEMBER_DEVICES + 2; i += 1) outcomes[outcomeKey(`phone-${i}`, "user_bob")] = note();
    expect(Object.keys(capMemberOutcomes(outcomes))[0]).toBe("mbr-user_bob/phone-2");
    expect(Object.keys(outcomes)).toHaveLength(MAX_MEMBER_DEVICES);
  });
});
