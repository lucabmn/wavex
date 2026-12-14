/** Routes for integrations: a person connects their accounts in other
 * services, and their own devices list and run tools there as them.
 *
 *   GET    /integrations/{org}                     what can be connected, and what is
 *   POST   /integrations/{org}/connect             {app} → a page to sign in on
 *   DELETE /integrations/{org}/connections/{id}
 *   GET    /integrations/{org}/tools?app=&writes=1
 *   POST   /integrations/{org}/call                {app, tool, arguments, write?}
 *
 * Every call runs on the caller's own connection: nothing here takes the
 * name of a connection or of another person. A tool that changes something
 * runs only when the caller says `write: true`, which a device does once
 * its person has agreed; what counts as changing is decided here, from the
 * backend's own marking, never by the caller.
 *
 * A team's device asks for a member's chat with one of the team's agents,
 * and is answered as that member where they let it be (`team.ts`):
 *
 *   GET    /integrations/{org}/chat/{chat}          what the agent may read there
 *   GET    /integrations/{org}/chat/{chat}/tools?app=
 *   POST   /integrations/{org}/chat/{chat}/call     {app, tool, arguments}
 *
 * There only the tools that read are listed, and one that changes something
 * is refused whatever the device says. */
import type { Verified } from "../auth";
import { sha256B64url } from "../cloud/crypto";
import type { Env } from "../env";
import { json, jsonError, readJsonBody } from "../http";
import { composioProvider } from "./composio";
import { APPS, ProviderError, appName, appOf, type AppId, type Connection, type IntegrationProvider } from "./provider";
import { handleConsents, noConsent, teamTurnGate, type TeamEnv } from "./team";

type IntegrationsEnv = Pick<Env, "COMPOSIO_API_KEY" | "COMPOSIO_API_URL" | "COMPOSIO_AUTH_CONFIGS" | "CLOUD_EDGE_URL">;

/** Whose accounts a request uses, and how far it may go with them. */
interface Acting {
  /** The name the backend knows the person by (`providerUser`). */
  readonly user: string;
  /** For a team's agent, the apps it may reach, reading only; a person's
   * own device reaches all of theirs. */
  readonly reads?: readonly string[];
  /** Of those, the apps the member hasn't said yes for yet: the agent was
   * given them after the member's yes. */
  readonly asks?: readonly string[];
}

const teamEnv = (env: IntegrationsEnv & Partial<TeamEnv>): TeamEnv | undefined =>
  env.REGISTRY_ROOMS && env.CHAT_ROOMS ? (env as IntegrationsEnv & TeamEnv) : undefined;

const ID_RE = /^[A-Za-z0-9_-]{1,128}$/;
const TOOL_RE = /^[A-Za-z0-9_.-]{1,160}$/;
const MAX_CONNECT_BODY = 1024;
const MAX_CALL_BODY = 512 * 1024;
const CONNECTED_PATH = "/integrations/connected";

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** The name the backend knows a person by. It is derived, so the backend
 * never learns who they are at Wavex, and kept apart per organization. */
export const providerUser = async (orgId: string, userId: string): Promise<string> =>
  `wx_${await sha256B64url(`integrations/v1/${orgId}/${userId}`)}`;

/** The one connection an app is used through: a working one before one
 * still being made before a broken one, the newest of each. */
const chosen = (connections: readonly Connection[], app: AppId): Connection | undefined => {
  const rank = { connected: 0, pending: 1, broken: 2 } as const;
  return connections
    .filter((c) => c.app === app)
    .sort((a, b) => rank[a.state] - rank[b.state] || b.createdAt - a.createdAt)[0];
};

const refused = (e: unknown): Response => {
  if (!(e instanceof ProviderError)) throw e;
  if (e.status === 413) return jsonError(413, "too_large", e.message);
  if (e.status === 429) return jsonError(429, "rate_limited", "Too many requests to the integrations service; try again in a minute.");
  if (e.status === 503 || e.status === 408) return jsonError(503, "unavailable", e.message);
  // A key the backend doesn't take is the server's trouble, not the caller's.
  if (e.status === 401 || e.status === 403) return jsonError(502, "provider_failed", "The integrations service refused this server.");
  return jsonError(502, "provider_failed", e.message);
};

const connectedPage = (url: URL): Response => {
  const [title, body] =
    url.searchParams.get("status") === "failed"
      ? ["Couldn't connect", "Nothing was connected. Head back to Wavex and try again."]
      : ["Connected", "You can close this page and head back to Wavex."];
  const html = `<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>${title} · Wavex</title>
<style>:root{color-scheme:light dark}body{margin:0;min-height:100vh;display:grid;place-items:center;font:15px/1.5 -apple-system,BlinkMacSystemFont,"Inter",system-ui,sans-serif;background:#0d0d0f;color:#ededef}
@media (prefers-color-scheme:light){body{background:#f7f7f8;color:#18181b}.card{background:#fff;border-color:#e4e4e7}p{color:#52525b}}
.card{max-width:380px;padding:40px 32px;border:1px solid #27272a;border-radius:14px;background:#161618;text-align:center}
h1{margin:0 0 8px;font-size:19px;font-weight:600}p{margin:0;color:#a1a1aa}</style></head>
<body><div class="card"><h1>${title}</h1><p>${body}</p></div></body></html>`;
  return new Response(html, { headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-store" } });
};

/** Where signing in ends. Open to anyone: the browser that lands here
 * holds no Wavex login. */
export const handleIntegrationsPublicRoute = (request: Request, url: URL): Response | undefined =>
  url.pathname === CONNECTED_PATH && request.method === "GET" ? connectedPage(url) : undefined;

export const handleIntegrationsRoute = async (
  request: Request,
  env: IntegrationsEnv & Partial<TeamEnv>,
  auth: Verified,
  url: URL,
  provide: (env: IntegrationsEnv) => IntegrationProvider | undefined = composioProvider
): Promise<Response | undefined> => {
  const parts = url.pathname.split("/").filter(Boolean);
  if (parts[0] !== "integrations") return undefined;
  const orgId = parts[1];
  if (!orgId || !ID_RE.test(orgId)) return jsonError(404, "not_found", "Not found.");

  if (parts[2] === "consents") {
    const team = teamEnv(env);
    return team ? handleConsents(request, team, auth, orgId, parts.slice(3)) : jsonError(503, "unavailable", "Teams aren't set up on this server.");
  }

  if (parts[2] === "chat") {
    const chatId = parts[3];
    if (!chatId || !ID_RE.test(chatId) || parts.length > 5) return jsonError(404, "not_found", "Not found.");
    const team = teamEnv(env);
    const provider = provide(env);
    if (!team || !provider) return jsonError(503, "unavailable", "Integrations aren't set up on this server.");
    const turn = await teamTurnGate(team, auth, orgId, chatId);
    if (turn.refused) return turn.refused;
    const acting = { user: await providerUser(orgId, turn.member), reads: turn.integrations, asks: turn.asks };
    return (await serve(request, url, provider, acting, parts.slice(4))) ?? jsonError(404, "not_found", "Not found.");
  }

  if (parts.length > 4) return jsonError(404, "not_found", "Not found.");
  if (auth.kind !== "user") return jsonError(403, "forbidden", "Only a person's own devices use their integrations.");
  if (auth.orgId !== orgId) return jsonError(403, "forbidden", "Wrong organization.");

  const provider = provide(env);
  if (parts.length === 2 && request.method === "GET" && !provider) return json({ available: false, apps: [] });
  if (!provider) return jsonError(503, "unavailable", "Integrations aren't set up on this server.");
  const user = await providerUser(orgId, auth.userId);

  const served = await serve(request, url, provider, { user }, parts.slice(2));
  if (served) return served;

  try {
    if (parts.length === 3 && parts[2] === "connect") {
      if (request.method !== "POST") return jsonError(405, "method_not_allowed", "POST only.");
      const body = await readJsonBody(request, MAX_CONNECT_BODY);
      const app = isObject(body) ? appOf(body.app) : undefined;
      if (!app) return jsonError(400, "bad_request", "Unknown app.");
      const origin = (env.CLOUD_EDGE_URL ?? url.origin).replace(/\/+$/, "");
      return json(await provider.connect(user, app, `${origin}${CONNECTED_PATH}`));
    }

    if (parts.length === 4 && parts[2] === "connections") {
      if (request.method !== "DELETE") return jsonError(405, "method_not_allowed", "DELETE only.");
      const id = parts[3]!;
      // Theirs, or it isn't there.
      if (!ID_RE.test(id) || !(await provider.connections(user)).some((c) => c.id === id)) {
        return jsonError(404, "not_found", "No such connection.");
      }
      await provider.disconnect(id);
      return json({ removed: true });
    }
  } catch (e) {
    return refused(e);
  }

  return jsonError(404, "not_found", "Not found.");
};

/** What is the same whoever asks: what is connected, an app's tools, and
 * running one, on `acting`'s own connection. `rest` is the path after
 * whose it is; nothing is answered for a path that isn't one of these. */
const serve = async (
  request: Request,
  url: URL,
  provider: IntegrationProvider,
  acting: Acting,
  rest: readonly string[]
): Promise<Response | undefined> => {
  const reads = acting.reads;
  const asks = acting.asks ?? [];
  const closed = (app: AppId): Response | undefined => {
    if (reads !== undefined && !reads.includes(app)) return jsonError(403, "app_not_allowed", `This agent wasn't given ${appName(app)}.`);
    if (asks.includes(app)) {
      return noConsent("app", `The chat's member hasn't let this agent read their ${appName(app)} yet: it was given that app after they said yes.`);
    }
    return undefined;
  };
  try {
    if (rest.length === 0) {
      if (request.method !== "GET") return jsonError(405, "method_not_allowed", "GET only.");
      const connections = await provider.connections(acting.user);
      return json({
        available: true,
        apps: APPS.filter(({ id }) => reads === undefined || reads.includes(id)).map(({ id, name }) => {
          // What the member hasn't let the agent read says so, and nothing of their account there.
          if (asks.includes(id)) return { id, name, needsConsent: true };
          const connection = chosen(connections, id);
          // A connection's id is its owner's to hold: it names what they may remove.
          const said = connection && (reads === undefined ? { id: connection.id, state: connection.state } : { state: connection.state });
          return { id, name, ...(said ? { connection: said } : {}) };
        })
      });
    }

    if (rest.length === 1 && rest[0] === "tools") {
      if (request.method !== "GET") return jsonError(405, "method_not_allowed", "GET only.");
      const app = appOf(url.searchParams.get("app"));
      if (!app) return jsonError(400, "bad_request", "Unknown app.");
      const shut = closed(app);
      if (shut) return shut;
      const all = await provider.tools(app);
      const writes = reads === undefined && url.searchParams.get("writes") === "1";
      return json({ app, tools: writes ? all : all.filter((t) => !t.writes) });
    }

    if (rest.length === 1 && rest[0] === "call") {
      if (request.method !== "POST") return jsonError(405, "method_not_allowed", "POST only.");
      const body = await readJsonBody(request, MAX_CALL_BODY);
      if (!isObject(body)) return jsonError(400, "bad_request", "Body must be a JSON object of at most 512 KB.");
      const app = appOf(body.app);
      if (!app) return jsonError(400, "bad_request", "Unknown app.");
      const shut = closed(app);
      if (shut) return shut;
      if (typeof body.tool !== "string" || !TOOL_RE.test(body.tool)) return jsonError(400, "bad_request", "Bad tool.");
      const args = body.arguments ?? {};
      if (!isObject(args)) return jsonError(400, "bad_request", "arguments must be an object.");
      const tool = (await provider.tools(app)).find((t) => t.name === body.tool);
      if (!tool) return jsonError(404, "unknown_tool", `${appName(app)} has no tool named ${body.tool}.`);
      if (tool.writes && reads !== undefined) {
        return jsonError(403, "write_not_allowed", `${tool.name} changes something in ${appName(app)}; a team's agent only reads a member's accounts.`);
      }
      if (tool.writes && body.write !== true) {
        return jsonError(403, "write_not_allowed", `${tool.name} changes something in ${appName(app)}; that needs the person's go-ahead.`);
      }
      const connection = chosen(await provider.connections(acting.user), app);
      if (!connection || connection.state !== "connected") {
        return jsonError(409, "not_connected", `${appName(app)} isn't connected. The person connects it in Wavex's settings.`);
      }
      const result = await provider.call(acting.user, connection.id, tool.name, args);
      return json(result.ok ? { ok: true, result: result.data ?? null } : { ok: false, error: result.error, result: result.data ?? null });
    }
  } catch (e) {
    return refused(e);
  }
  return undefined;
};
