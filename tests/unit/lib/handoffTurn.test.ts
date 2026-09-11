import { afterEach, describe, expect, it, vi } from "vitest";
import { forgetOutgoingHandoff, requestOutgoingHandoff } from "@/lib/handoffTurn";

const harness = vi.hoisted(() => ({
  cancelHarnessTurn: vi.fn(async () => undefined),
  forgetHarnessSession: vi.fn<() => Promise<void>>(),
  respondHarnessApproval: vi.fn(),
  respondHarnessQuestion: vi.fn(),
  sendHarnessTurn: vi.fn<() => Promise<void>>(),
}));

vi.mock("@/lib/harness/registry", () => harness);

afterEach(() => {
  vi.useRealTimers();
  vi.clearAllMocks();
});

describe("outgoing handoff", () => {
  it("settles after the timeout when a provider turn never finishes", async () => {
    vi.useFakeTimers();
    harness.sendHarnessTurn.mockReturnValue(new Promise(() => undefined));

    const request = requestOutgoingHandoff({
      harness: "claude",
      sessionId: "session-1",
      cwd: "/tmp/project",
      model: "claude-sonnet",
      userRequest: "continue with another provider",
    });

    const resultPromise = Promise.race([
      request.then((brief) => ({ settled: true, brief })),
      new Promise<{ settled: false; brief: string }>((resolve) =>
        setTimeout(() => resolve({ settled: false, brief: "" }), 45_001),
      ),
    ]);
    await vi.advanceTimersByTimeAsync(45_001);

    const result = await resultPromise;
    expect(result).toEqual({ settled: true, brief: "" });
    expect(harness.cancelHarnessTurn).toHaveBeenCalledWith("claude", "session-1");
  });

  it("rejects after the cleanup timeout when forgetting a provider never finishes", async () => {
    vi.useFakeTimers();
    harness.forgetHarnessSession.mockReturnValue(new Promise(() => undefined));

    const cleanup = forgetOutgoingHandoff({
      harness: "opencode",
      sessionId: "session-1",
    });
    const resultPromise = Promise.race([
      cleanup.then(
        () => "settled",
        (error: unknown) => (error instanceof Error ? error.message : String(error)),
      ),
      new Promise<string>((resolve) => setTimeout(() => resolve("still pending"), 8_001)),
    ]);
    await vi.advanceTimersByTimeAsync(8_001);

    await expect(resultPromise).resolves.toBe(
      "opencode cleanup timed out while switching providers",
    );
  });
});
