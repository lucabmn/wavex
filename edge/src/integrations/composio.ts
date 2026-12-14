/** Composio as the integrations backend (REST v3.1). The project key is a
 * Worker secret and goes nowhere but the `x-api-key` header. */
import {
  ProviderError,
  type AppId,
  type CallResult,
  type Connection,
  type ConnectionState,
  type IntegrationProvider,
  type Tool
} from "./provider";

export interface ComposioEnv {
  COMPOSIO_API_KEY?: string;
  COMPOSIO_API_URL?: string;
  /** JSON object, app id → auth config id, for apps that sign in through
   * an OAuth app of the operator's own instead of Composio's. */
  COMPOSIO_AUTH_CONFIGS?: string;
}

/** Composio's toolkit for each app. */
const TOOLKITS: Record<AppId, string> = {
  sharepoint: "share_point",
  onedrive: "one_drive",
  outlook: "outlook",
  teams: "microsoft_teams"
};

const READ_ONLY_TAG = "readOnlyHint";
const REQUEST_TIMEOUT_MS = 20_000;
const CALL_TIMEOUT_MS = 90_000;
const MAX_RESULT_BYTES = 1024 * 1024;
const ACCOUNTS = "/connected_accounts";
const PAGE = 200;
const MAX_PAGES = 10;
const TOOLS_TTL_MS = 10 * 60_000;
const MAX_DESCRIPTION = 2000;

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const text = (value: unknown): string | undefined => (typeof value === "string" && value.length > 0 ? value : undefined);

const appOfToolkit = (slug: unknown): AppId | undefined => {
  if (typeof slug !== "string") return undefined;
  const lower = slug.toLowerCase();
  return (Object.keys(TOOLKITS) as AppId[]).find((app) => TOOLKITS[app] === lower);
};

const stateOf = (status: unknown): ConnectionState =>
  status === "ACTIVE" ? "connected" : status === "INITIALIZING" || status === "INITIATED" ? "pending" : "broken";

/** Reads a body up to `max` bytes; `undefined` when it is longer. */
const readCappedText = async (response: Response, max: number): Promise<string | undefined> => {
  if (!response.body) return "";
  const reader = response.body.getReader();
  const decoder = new TextDecoder();
  let total = 0;
  let out = "";
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    total += value.byteLength;
    if (total > max) {
      reader.cancel().catch(() => {});
      return undefined;
    }
    out += decoder.decode(value, { stream: true });
  }
  return out + decoder.decode();
};

const parse = (body: string): unknown => {
  try {
    return JSON.parse(body) as unknown;
  } catch {
    return undefined;
  }
};

/** What Composio said went wrong: `{error: {message}}`, or the bare
 * `{message}` its rate limiter answers with. */
const failure = (body: unknown): string | undefined => {
  if (!isObject(body)) return undefined;
  const inner = isObject(body.error) ? text(body.error.message) : text(body.error);
  return (inner ?? text(body.message))?.slice(0, 300);
};

// Kept per isolate: which auth config an app signs in through, and each
// app's tools. Both are the same for every person.
const authConfigs = new Map<string, string>();
const toolLists = new Map<string, { at: number; tools: Tool[] }>();

export const composioProvider = (env: ComposioEnv): IntegrationProvider | undefined => {
  const key = env.COMPOSIO_API_KEY;
  if (!key) return undefined;
  const origin = (env.COMPOSIO_API_URL || "https://backend.composio.dev").replace(/\/+$/, "");
  const base = `${origin}/api/v3.1`;

  const request = async (
    method: string,
    path: string,
    options: { query?: Record<string, string>; body?: unknown; timeout?: number } = {}
  ): Promise<unknown> => {
    const url = new URL(base + path);
    for (const [name, value] of Object.entries(options.query ?? {})) url.searchParams.set(name, value);
    let response: Response;
    try {
      response = await fetch(url, {
        method,
        headers: { "x-api-key": key, ...(options.body === undefined ? {} : { "content-type": "application/json" }) },
        ...(options.body === undefined ? {} : { body: JSON.stringify(options.body) }),
        signal: AbortSignal.timeout(options.timeout ?? REQUEST_TIMEOUT_MS)
      });
    } catch (e) {
      // A lookup error may echo the user filter or the page cursor.
      if (path !== ACCOUNTS) console.warn("integrations: composio unreachable", method, path, String(e));
      throw new ProviderError(503, "The integrations service didn't answer; try again.");
    }
    const raw = await readCappedText(response, MAX_RESULT_BYTES);
    if (raw === undefined) throw new ProviderError(413, "The result is too large; ask for less at a time.");
    const body = parse(raw);
    if (!response.ok) {
      console.warn("integrations: composio refused", method, path, response.status);
      const said = path === ACCOUNTS ? undefined : failure(body);
      throw new ProviderError(response.status, said ?? `The integrations service answered ${response.status}.`);
    }
    if (body === undefined) throw new ProviderError(502, "The integrations service sent something unreadable.");
    return body;
  };

  /** Every item of a paged listing. */
  const pages = async (path: string, query: Record<string, string>): Promise<Record<string, unknown>[]> => {
    const items: Record<string, unknown>[] = [];
    const unreadable = () => new ProviderError(502, "The integrations service sent something unreadable.");
    let cursor: string | undefined;
    let total: number | undefined;
    for (let page = 0; page < MAX_PAGES; page++) {
      const body = await request("GET", path, { query: { ...query, limit: String(PAGE), ...(cursor ? { cursor } : {}) } });
      if (!isObject(body) || !Array.isArray(body.items)) throw unreadable();
      cursor = text(body.next_cursor);
      if (path === ACCOUNTS) {
        if (body.next_cursor != null && !cursor?.trim()) throw unreadable();
        if (body.total_items != null) {
          if (typeof body.total_items !== "number" || (total !== undefined && total !== body.total_items)) throw unreadable();
          total = body.total_items;
        }
      }
      for (const item of body.items) {
        if (isObject(item)) items.push(item);
        else if (path === ACCOUNTS) throw unreadable();
      }
      if (!cursor) break;
    }
    if (path === ACCOUNTS && (cursor || (total !== undefined && total !== items.length))) throw unreadable();
    return items;
  };

  const configured = (app: AppId): string | undefined => {
    const all = parse(env.COMPOSIO_AUTH_CONFIGS ?? "");
    return isObject(all) ? text(all[app]) : undefined;
  };

  /** The auth config `app` signs in through: the operator's, else one of
   * Composio's own, made the first time it is needed. */
  const authConfig = async (app: AppId): Promise<string> => {
    const fixed = configured(app);
    if (fixed) return fixed;
    const cacheKey = `${origin}|${app}`;
    const known = authConfigs.get(cacheKey);
    if (known) return known;
    const toolkit = TOOLKITS[app];
    const listed = await pages("/auth_configs", { toolkit_slug: toolkit, is_composio_managed: "true" });
    const found = listed.find(
      (item) =>
        item.is_composio_managed === true &&
        item.status !== "DISABLED" &&
        isObject(item.toolkit) &&
        appOfToolkit(item.toolkit.slug) === app &&
        text(item.id)
    );
    let id = found && text(found.id);
    if (!id) {
      const made = await request("POST", "/auth_configs", {
        body: { toolkit: { slug: toolkit }, auth_config: { type: "use_composio_managed_auth" } }
      });
      id = isObject(made) && isObject(made.auth_config) ? text(made.auth_config.id) : undefined;
      if (!id) throw new ProviderError(502, "The integrations service sent something unreadable.");
    }
    authConfigs.set(cacheKey, id);
    return id;
  };

  return {
    async connections(user) {
      const items = await pages(ACCOUNTS, { user_ids: user, order_by: "created_at", order_direction: "desc" });
      const out: Connection[] = [];
      const seen = new Set<string>();
      for (const item of items) {
        const id = text(item.id);
        // Older rows rely on the single user filter. Reject the entire listing
        // before selecting an app so a conflict can never switch accounts.
        if (!id || id.trim() !== id || seen.has(id) || ("user_id" in item && item.user_id !== user)) {
          throw new ProviderError(502, "The integrations service sent something unreadable.");
        }
        seen.add(id);
        const app = isObject(item.toolkit) ? appOfToolkit(item.toolkit.slug) : undefined;
        if (!app) continue;
        const created = Date.parse(text(item.created_at) ?? "");
        out.push({ id, app, state: stateOf(item.status), createdAt: Number.isFinite(created) ? created : 0 });
      }
      return out;
    },

    async connect(user, app, callbackUrl) {
      const made = await request("POST", "/connected_accounts/link", {
        body: { auth_config_id: await authConfig(app), user_id: user, callback_url: callbackUrl }
      });
      const url = isObject(made) ? text(made.redirect_url) : undefined;
      if (!url || !url.startsWith("https://")) throw new ProviderError(502, "The integrations service sent something unreadable.");
      const expires = Date.parse((isObject(made) && text(made.expires_at)) || "");
      return { url, ...(Number.isFinite(expires) ? { expiresAt: expires } : {}) };
    },

    async disconnect(id) {
      await request("DELETE", `/connected_accounts/${encodeURIComponent(id)}`, { query: { revoke_on_delete: "true" } });
    },

    async tools(app) {
      const cacheKey = `${origin}|${app}`;
      const cached = toolLists.get(cacheKey);
      if (cached && Date.now() - cached.at < TOOLS_TTL_MS) return cached.tools;
      const items = await pages("/tools", { toolkit_slug: TOOLKITS[app], include_deprecated: "false" });
      const tools: Tool[] = [];
      for (const item of items) {
        const name = text(item.slug);
        // Only this app's own, whatever the listing sends.
        if (!name || item.is_deprecated === true || !isObject(item.toolkit) || appOfToolkit(item.toolkit.slug) !== app) continue;
        tools.push({
          name,
          title: text(item.name) ?? name,
          description: (text(item.description) ?? "").slice(0, MAX_DESCRIPTION),
          input: isObject(item.input_parameters) ? item.input_parameters : { type: "object", properties: {} },
          writes: !(Array.isArray(item.tags) && item.tags.includes(READ_ONLY_TAG))
        });
      }
      toolLists.set(cacheKey, { at: Date.now(), tools });
      return tools;
    },

    async call(user, connection, tool, args): Promise<CallResult> {
      const body = await request("POST", `/tools/execute/${encodeURIComponent(tool)}`, {
        body: { user_id: user, connected_account_id: connection, arguments: args },
        timeout: CALL_TIMEOUT_MS
      });
      if (!isObject(body)) throw new ProviderError(502, "The integrations service sent something unreadable.");
      if (body.successful === true) return { ok: true, data: body.data };
      return { ok: false, error: (text(body.error) ?? "The tool failed without saying why.").slice(0, 2000), data: body.data };
    }
  };
};
