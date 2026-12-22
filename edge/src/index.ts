import { authenticate } from "./auth";
import { chatRoute } from "./chat-route";
import { dialDeviceRoom } from "./device-link";
import { deviceParam, forward } from "./forward";
import { handleAuthRoute } from "./auth-routes";
import { handlePublicCardRoute, handleUsernameRoute } from "./card-routes";
import { publicCardGate } from "./card-gate";
import type { Env } from "./env";
import { SessionRoom } from "./session-room";
import { previewRoute } from "./preview-route";
import { modelListRoute, refreshModelList } from "./model-list";
import { releaseRoute } from "./releases";
import { PreviewRoom } from "./preview-room";
import { DeviceRoom } from "./device-room";
import { RegistryRoom } from "./registry-room";
import { ChatRoom } from "./chat-room";
import { CloudAccount } from "./cloud/cloud-account";
import { CloudIndex } from "./cloud/cloud-index";
import { DeleteWorkflow, ProvisionWorkflow, SleepWorkflow, WakeWorkflow } from "./cloud/workflows";
import {
  autoWakeCloudDevice,
  handleBillingPublicRoute,
  handleCloudRoute,
  handleRunnerPublicRoute
} from "./cloud/routes";
import { handleAdminRoute, runCloudCron } from "./cloud/billing";
import { sandboxProvider } from "./cloud/providers";
import { FakeProvider } from "./cloud/providers/fake";
import { skillRoute } from "./skill-blobs";
import { handleAttachmentBlob, handleToolSidecarBlob } from "./attachment-blobs";
import { isObjectUnavailable, unavailable } from "./http";
import { isSandboxDevice } from "./runner-authority";
import { runnerEnrollmentGate, runnerChatGate, runnerDeviceGate } from "./runner-access";
import type { RunnerDrop } from "./runner-revocation";
import { runnerRefusal } from "./runner-policy";
import { isProjectDevice } from "./cloud/policy";
import { handleSandboxRoute } from "./sandbox-routes";
import { handleServerRoute } from "./server-routes";
import { handleTeamRoute } from "./team-routes";
import { handleIntegrationsPublicRoute, handleIntegrationsRoute } from "./integrations/routes";
import { handleOnboardingRoute } from "./onboarding-routes";
import { handlePluginKeyRoute } from "./plugin-keys";
import { handleVaultRoute } from "./vault-routes";
import { handleUserDirectoryRoute, UserDirectory } from "./user-directory";
import { handleAdminDashboard, isAdminHost } from "./admin-ui";
import { captureWorkerError, handleErrorIngest, runErrorRetentionCron } from "./errors";
import installSh from "./install.sh";
import pairWindows from "./pair.ps1";

export { SessionRoom, DeviceRoom, RegistryRoom, ChatRoom, PreviewRoom, CloudAccount, CloudIndex, UserDirectory };
export { ProvisionWorkflow, WakeWorkflow, SleepWorkflow, DeleteWorkflow };

const ID_RE = /^[A-Za-z0-9_-]{1,128}$/;

const safeDecode = (segment: string): string | undefined => {
  try {
    return decodeURIComponent(segment);
  } catch {
    return undefined;
  }
};
const PART_RE = /^[A-Za-z0-9._:#~-]{1,200}$/;
const MAX_TOOL_BLOB_BYTES = 1024 * 1024;

const json = (value: unknown, status = 200): Response =>
  new Response(JSON.stringify(value), {
    status,
    headers: { "content-type": "application/json" }
  });

const routeFetch = async (request: Request, env: Env, ctx: ExecutionContext, url: URL): Promise<Response> => {
    if (isAdminHost(url)) {
      return handleAdminDashboard(request, env, url);
    }

    const parts = url.pathname.split("/").filter(Boolean);

    if (url.pathname === "/health") {
      return json({ ok: true, auth: env.AUTH_MODE === "dev" ? "dev" : "workos" });
    }

    if ((url.pathname === "/install.sh" || url.pathname === "/pair.ps1") && (request.method === "GET" || request.method === "HEAD")) {
      const windows = url.pathname === "/pair.ps1";
      return new Response(request.method === "HEAD" ? null : windows ? pairWindows : installSh, {
        headers: {
          "content-type": windows ? "text/plain; charset=utf-8" : "application/x-sh",
          "cache-control": "public, max-age=0, must-revalidate"
        }
      });
    }
    const release = await releaseRoute(request, env, url);
    if (release) return release;
    const modelList = await modelListRoute(request, env, url);
    if (modelList) return modelList;

    const errorIngest = await handleErrorIngest(request, env, url);
    if (errorIngest) return errorIngest;

    const authRouted = await handleAuthRoute(request, env, url);
    if (authRouted) return authRouted;

    const adminRouted = await handleAdminRoute(request, env, url);
    if (adminRouted) return adminRouted;
    const billingRouted = await handleBillingPublicRoute(request, env, url);
    if (billingRouted) return billingRouted;
    const runnerRouted = await handleRunnerPublicRoute(request, env, url);
    if (runnerRouted) return runnerRouted;
    const usersRouted = await handleUserDirectoryRoute(request, env, url);
    if (usersRouted) return usersRouted;
    const cardRouted = await publicCardGate(request, env, url, () => handlePublicCardRoute(request, env, ctx, url));
    if (cardRouted) return cardRouted;
    const integrationsPublic = handleIntegrationsPublicRoute(request, url);
    if (integrationsPublic) return integrationsPublic;

    const auth = await authenticate(env, request);
    if (!auth) return json({ error: "unauthenticated" }, 401);

    const refused = runnerRefusal(auth, request.method, url);
    if (refused) return json({ error: "forbidden", message: refused }, 403);
    // Authenticated sandbox heartbeats are discarded. No reads, writes or
    // admission follow this acknowledgment, even for an old enrollment.
    if (auth.kind === "runner" && auth.deviceId && isSandboxDevice(auth.deviceId) &&
        url.pathname === "/runner/heartbeat" && request.method === "POST") return json({ ok: true });
    const revoked = await runnerEnrollmentGate(env, auth);
    if (revoked) return revoked;

    if (url.pathname === "/dev/cloud/fake-sandboxes" && request.method === "GET") {
      const fake = env.AUTH_MODE === "dev" ? sandboxProvider(env, "fake") : undefined;
      return fake instanceof FakeProvider ? json({ sandboxes: fake.snapshot() }) : json({ error: "not_found" }, 404);
    }

    if (parts[0] === "skills" && parts[1] === "blobs" && parts.length === 3) {
      return skillRoute(request, env, auth, parts[2]);
    }

    const teamRouted = await handleTeamRoute(request, env, auth, url);
    if (teamRouted) return teamRouted;

    const usernameRouted = await handleUsernameRoute(request, env, auth, url);
    if (usernameRouted) return usernameRouted;
    const onboardingRouted = await handleOnboardingRoute(request, env, auth, url);
    if (onboardingRouted) return onboardingRouted;
    const pluginKeysRouted = await handlePluginKeyRoute(request, env, auth, url);
    if (pluginKeysRouted) return pluginKeysRouted;

    const sandboxRouted = await handleSandboxRoute(request, env, auth, url);
    if (sandboxRouted) return sandboxRouted;
    const serverRouted = await handleServerRoute(request, env, auth, url);
    if (serverRouted) return serverRouted;
    const integrationsRouted = await handleIntegrationsRoute(request, env, auth, url);
    if (integrationsRouted) return integrationsRouted;
    const cloudRouted = await handleCloudRoute(request, env, auth, url);
    if (cloudRouted) return cloudRouted;
    const vaultRouted = await handleVaultRoute(request, env, auth, url);
    if (vaultRouted) return vaultRouted;

    const preview = previewRoute(request, env, auth);
    if (preview) return preview;

    if (parts[0] === "session" && parts[1] && ID_RE.test(parts[1]) && parts[2] === "ws") {
      if (request.headers.get("upgrade")?.toLowerCase() !== "websocket") {
        return json({ error: "expected websocket" }, 426);
      }
      return forward(
        env.SESSION_ROOMS,
        `s2/${parts[1]}`,
        request,
        auth,
        "/ws",
        `?chatId=${parts[1]}${deviceParam(url)}`
      );
    }
    if (parts[0] === "tail" && parts[1] && ID_RE.test(parts[1]) && request.method === "GET") {
      return forward(env.SESSION_ROOMS, `s2/${parts[1]}`, request, auth, "/tail", "");
    }
    if (parts[0] === "stats" && parts[1] && ID_RE.test(parts[1]) && request.method === "GET") {
      return forward(env.SESSION_ROOMS, `s2/${parts[1]}`, request, auth, "/stats", "");
    }
    if (parts[0] === "diff" && parts[1] && ID_RE.test(parts[1])) {
      return forward(env.SESSION_ROOMS, `s2/${parts[1]}`, request, auth, "/diff", "");
    }
    if (parts[0] === "snapshot" && parts[1] && ID_RE.test(parts[1]) && request.method === "GET") {
      return forward(env.SESSION_ROOMS, `s2/${parts[1]}`, request, auth, "/snapshot", "");
    }
    if (parts[0] === "append" && parts[1] && ID_RE.test(parts[1]) && request.method === "POST") {
      return forward(env.SESSION_ROOMS, `s2/${parts[1]}`, request, auth, "/append", "");
    }

    let chatRunner: RunnerDrop | undefined;
    if (parts[0] === "chat2" && parts[1] && ID_RE.test(parts[1])) {
      const admission = await runnerChatGate(env, auth, parts[1]);
      if (admission.refused) return admission.refused;
      if (admission.epoch !== undefined && auth.deviceId) chatRunner = { device: auth.deviceId, epoch: admission.epoch };
    }
    const chatResponse = chatRoute(request, env, auth.userId, auth.orgId, chatRunner);
    if (chatResponse) return chatResponse;

    if (parts[0] === "workspace" && parts[1] && ID_RE.test(parts[1])) {
      const orgId = parts[1];
      if (auth.orgId !== orgId) return json({ error: "forbidden" }, 403);
      const room = `ws4/${orgId}/${auth.userId}`;
      if (parts[2] === "ws") {
        if (request.headers.get("upgrade")?.toLowerCase() !== "websocket") {
          return json({ error: "expected websocket" }, 426);
        }
        return forward(
          env.SESSION_ROOMS,
          room,
          request,
          auth,
          "/ws",
          `?chatId=${encodeURIComponent(room)}${deviceParam(url)}`,
          "workspace"
        );
      }
      if (parts[2] === "tail" && request.method === "GET") {
        return forward(env.SESSION_ROOMS, room, request, auth, "/tail", "", "workspace");
      }
      if (parts[2] === "stats" && request.method === "GET") {
        return forward(env.SESSION_ROOMS, room, request, auth, "/stats", "", "workspace");
      }
      if (parts[2] === "snapshot" && request.method === "GET") {
        return forward(env.SESSION_ROOMS, room, request, auth, "/snapshot", "", "workspace");
      }
      if (parts[2] === "reset-log" && request.method === "POST") {
        return forward(env.SESSION_ROOMS, room, request, auth, "/reset-log", "", "workspace");
      }
      if (parts[2] === "append" && request.method === "POST") {
        return forward(env.SESSION_ROOMS, room, request, auth, "/append", "", "workspace");
      }
    }

    if (parts[0] === "registry" && parts[1] && ID_RE.test(parts[1])) {
      const orgId = parts[1];
      if (auth.orgId !== orgId) return json({ error: "forbidden" }, 403);
      const room = `reg1/${orgId}/${auth.userId}`;
      if (parts[2] === "ws") {
        if (request.headers.get("upgrade")?.toLowerCase() !== "websocket") {
          return json({ error: "expected websocket" }, 426);
        }
        return forward(
          env.REGISTRY_ROOMS,
          room,
          request,
          auth,
          "/ws",
          `?${deviceParam(url).replace(/^&/, "")}`
        );
      }
      if (parts[2] === "stats" && request.method === "GET") {
        return forward(env.REGISTRY_ROOMS, room, request, auth, "/stats", "");
      }
      if (parts[2] === "rows" && request.method === "GET") {
        return forward(env.REGISTRY_ROOMS, room, request, auth, "/rows", url.search);
      }
      if (parts[2] === "push" && request.method === "POST") {
        return forward(env.REGISTRY_ROOMS, room, request, auth, "/push", url.search);
      }
      if (parts[2] === "push-target" && (request.method === "POST" || request.method === "DELETE")) {
        return forward(env.REGISTRY_ROOMS, room, request, auth, "/push-target", url.search);
      }
      if (parts[2] === "reset" && request.method === "POST") {
        return forward(env.REGISTRY_ROOMS, room, request, auth, "/reset", "");
      }
    }

    if (parts[0] === "device" && parts[1] && ID_RE.test(parts[1])) {
      const deviceId = parts[1];
      let runnerEpoch: number | undefined;
      if (parts[2] === "ws" || parts[2] === "nudge" || (parts[2] === "status" && isProjectDevice(auth.deviceId ?? ""))) {
        const admission = await runnerDeviceGate(env, auth, deviceId);
        if (admission.refused) return admission.refused;
        runnerEpoch = admission.epoch;
      }
      if (parts[2] === "ws") {
        if (request.headers.get("upgrade")?.toLowerCase() !== "websocket") {
          return json({ error: "expected websocket" }, 426);
        }
        return dialDeviceRoom(env, auth, request, url, deviceId, runnerEpoch);
      }
      if (parts[2] === "sidecar" && parts[3] && /^[a-z0-9-]{1,64}$/.test(parts[3])) {
        return forward(env.DEVICE_ROOMS, `d2/${deviceId}`, request, auth, `/sidecar/${parts[3]}`, "");
      }
      if (parts[2] === "status") {
        return forward(env.DEVICE_ROOMS, `d2/${deviceId}`, request, auth, "/status", "", undefined, undefined, runnerEpoch);
      }
      if (parts[2] === "nudge" && request.method === "POST") {
        autoWakeCloudDevice(env, ctx, auth, deviceId, env.CLOUD_EDGE_URL ?? url.origin);
        return forward(env.DEVICE_ROOMS, `d2/${deviceId}`, request, auth, "/nudge", "", undefined, undefined, runnerEpoch);
      }
    }

    if (parts[0] === "blob" && parts.length === 4 && parts[2] === "attachments" && ID_RE.test(parts[1]) && ID_RE.test(parts[3])) {
      return handleAttachmentBlob(request, env, auth, parts[1], parts[3]);
    }

    if (parts[0] === "blob" && parts.length === 3 && ID_RE.test(parts[1])) {
      const partId = safeDecode(parts[2]);
      if (partId === undefined || !PART_RE.test(partId)) {
        return json({ error: "bad part id" }, 400);
      }
      return handleToolSidecarBlob(request, env, auth, parts[1], partId, MAX_TOOL_BLOB_BYTES);
    }

    if (parts[0] === "attachments" && parts[1] && request.method === "PUT") {
      return json({ ok: true });
    }

    return json({ error: "not_found" }, 404);
};

export default {
  async fetch(request: Request, env: Env, ctx: ExecutionContext): Promise<Response> {
    const url = new URL(request.url);
    try {
      const response = await routeFetch(request, env, ctx, url);
      if (response.status === 503 && !response.headers.has("Retry-After")) {
        const retry = new Response(response.body, response);
        retry.headers.set("Retry-After", "30");
        return retry;
      }
      return response;
    } catch (err) {
      if (isObjectUnavailable(err)) return unavailable();
      console.error("edge: unhandled fetch exception", request.method, url.pathname, String(err));
      ctx.waitUntil(
        captureWorkerError(env, err, {
          handler: "fetch",
          method: request.method,
          path: url.pathname,
          host: url.hostname
        })
      );
      return json({ error: "internal_error" }, 500);
    }
  },

  scheduled(controller: ScheduledController, env: Env, ctx: ExecutionContext): void {
    ctx.waitUntil(
      Promise.all([
        refreshModelList(env).catch((err) => {
          return captureWorkerError(env, err, { handler: "scheduled", path: "cron:models" });
        }),
        runCloudCron(env, controller.scheduledTime).catch((err) => {
          console.error("edge: cloud cron failed", String(err));
          return captureWorkerError(env, err, { handler: "scheduled", path: "cron:cloud" });
        }),
        runErrorRetentionCron(env, controller.scheduledTime).catch((err) => {
          console.error("edge: error retention cron failed", String(err));
          return captureWorkerError(env, err, { handler: "scheduled", path: "cron:error-retention" });
        })
      ])
    );
  }
} satisfies ExportedHandler<Env>;
