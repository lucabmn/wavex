import { buildOutgoingHandoffPrompt } from "./handoff";
import {
  cancelHarnessTurn,
  forgetHarnessSession,
  respondHarnessApproval,
  respondHarnessQuestion,
  sendHarnessTurn,
} from "./harness/registry";
import { mergeStream } from "./harness/streamText";
import type { HostId } from "./host";
import type { HarnessId } from "./session";

const HANDOFF_TIMEOUT_MS = 45_000;
const HANDOFF_CLEANUP_TIMEOUT_MS = 8_000;

export async function forgetOutgoingHandoff(input: {
  harness: HarnessId;
  sessionId: string;
  hostId?: HostId;
}): Promise<void> {
  const cleanup = forgetHarnessSession(input.harness, input.sessionId, input.hostId);
  await new Promise<void>((resolve, reject) => {
    const timer = setTimeout(
      () => reject(new Error(`${input.harness} cleanup timed out while switching providers`)),
      HANDOFF_CLEANUP_TIMEOUT_MS,
    );
    cleanup.then(resolve, reject).finally(() => clearTimeout(timer));
  });
}

export async function requestOutgoingHandoff(input: {
  harness: HarnessId;
  sessionId: string;
  hostId?: HostId;
  cwd: string;
  model: string;
  modelSettings?: Record<string, string>;
  userRequest: string;
}): Promise<string> {
  let brief = "";
  const turn = sendHarnessTurn({
    harness: input.harness,
    sessionId: input.sessionId,
    hostId: input.hostId,
    cwd: input.cwd,
    model: input.model,
    modelSettings: input.modelSettings,
    runtimeMode: "supervised",
    text: buildOutgoingHandoffPrompt(input.userRequest),
    onEvent: (event) => {
      if (event.type === "message.delta") {
        brief = mergeStream(brief, event.text);
      }
      if (event.type === "approval.requested") {
        respondHarnessApproval(input.harness, input.sessionId, event.requestId, "deny");
      }
      if (event.type === "question.asked") {
        respondHarnessQuestion(input.harness, input.sessionId, event.requestId, {
          kind: "skipped",
        });
      }
    },
  });
  try {
    await new Promise<void>((resolve, reject) => {
      const timer = setTimeout(() => {
        void cancelHarnessTurn(input.harness, input.sessionId).catch(() => undefined);
        resolve();
      }, HANDOFF_TIMEOUT_MS);
      turn.then(resolve, reject).finally(() => clearTimeout(timer));
    });
  } catch {
    // Caller falls back to the deterministic packet.
  }
  return brief.trim();
}
