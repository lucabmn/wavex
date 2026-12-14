import { Response, type Request } from "miniflare";

/** Composio's REST v3.1 as far as `src/integrations/composio.ts` uses it,
 * with the documented field names. Listings come two at a time so paging
 * is always exercised. */

interface Account {
  id: string;
  user_id: string;
  toolkit: string;
  auth_config: string;
  status: string;
  created_at: string;
  callback_url?: string;
}

interface Call {
  method: string;
  path: string;
  key: string;
  body?: unknown;
}

const TOOLS = [
  { slug: "OUTLOOK_LIST_MESSAGES", name: "List messages", toolkit: "outlook", tags: ["readOnlyHint", "important"] },
  { slug: "OUTLOOK_GET_MESSAGE", name: "Get message", toolkit: "outlook", tags: ["readOnlyHint"] },
  { slug: "OUTLOOK_SEND_EMAIL", name: "Send email", toolkit: "outlook", tags: ["createHint"] },
  { slug: "OUTLOOK_DELETE_MESSAGE", name: "Delete message", toolkit: "outlook", tags: ["destructiveHint"] },
  // Marked as nothing: the edge has to take it for one that changes things.
  { slug: "OUTLOOK_UNMARKED", name: "Unmarked", toolkit: "outlook" },
  { slug: "OUTLOOK_FAILS", name: "Fails", toolkit: "outlook", tags: ["readOnlyHint"] },
  { slug: "OUTLOOK_OLD", name: "Old", toolkit: "outlook", tags: ["readOnlyHint"], is_deprecated: true },
  // Synthetic calendar tools advertised at runtime by this fake Outlook toolkit.
  { slug: "OUTLOOK_LIST_EVENTS", name: "List events", toolkit: "outlook", tags: ["readOnlyHint"] },
  { slug: "OUTLOOK_CREATE_EVENT", name: "Create event", toolkit: "outlook", tags: ["createHint"] },
  { slug: "SHARE_POINT_SEARCH", name: "Search", toolkit: "share_point", tags: ["readOnlyHint"] },
  { slug: "ONE_DRIVE_DOWNLOAD_FILE", name: "Download a file", toolkit: "one_drive", tags: ["readOnlyHint"] },
  { slug: "MICROSOFT_TEAMS_LIST_CHATS", name: "List chats", toolkit: "microsoft_teams", tags: ["readOnlyHint"] }
];

const PAGE = 2;

export const createComposioFake = () => {
  const accounts: Account[] = [];
  const extraAccounts = new Map<string, Account>();
  const authConfigs: { id: string; toolkit: string }[] = [];
  const calls: Call[] = [];
  const revoked: string[] = [];
  const failures = new Map<string, { times: number; status: number }>();
  let next = 0;
  let clock = Date.parse("2026-01-01T00:00:00Z");
  const now = () => new Date((clock += 1000)).toISOString();
  const reply = (status: number, body: unknown) =>
    new Response(JSON.stringify(body), { status, headers: { "content-type": "application/json" } });
  const error = (status: number, message: string) =>
    reply(status, { error: { message, code: status, slug: "fake", status, request_id: "req_fake" } });
  const paged = (url: URL, items: unknown[]) => {
    const start = Number(url.searchParams.get("cursor") ?? "0");
    const end = start + PAGE;
    return reply(200, { items: items.slice(start, end), next_cursor: end < items.length ? String(end) : null, total_items: items.length });
  };

  return async (request: Request): Promise<Response> => {
    const url = new URL(request.url);
    const text = await request.text();
    const body = text ? (JSON.parse(text) as Record<string, unknown>) : undefined;

    if (url.pathname === "/__state") return reply(200, { accounts, authConfigs, calls, revoked });
    if (url.pathname === "/__include") {
      const target = accounts.find((a) => a.id === body?.for);
      const extra = accounts.find((a) => a.id === body?.id);
      if (!target || !extra) return error(404, "Unknown test account");
      extraAccounts.set(target.user_id, extra);
      return reply(200, { ok: true });
    }
    if (url.pathname === "/__activate") {
      const account = accounts.find((a) => a.id === body?.id);
      if (account) account.status = typeof body?.status === "string" ? body.status : "ACTIVE";
      return reply(account ? 200 : 404, { ok: !!account });
    }
    if (url.pathname === "/__fail") {
      failures.set(String(body?.path), { times: Number(body?.times ?? 1), status: Number(body?.status ?? 500) });
      return reply(200, { ok: true });
    }

    const key = request.headers.get("x-api-key") ?? "";
    calls.push({ method: request.method, path: url.pathname + url.search, key, ...(body ? { body } : {}) });
    if (key !== "test-composio-key") return error(401, "Invalid API key");
    if (!url.pathname.startsWith("/api/v3.1/")) return error(404, `fake Composio has no ${url.pathname}`);
    const path = url.pathname.slice("/api/v3.1".length);

    const failing = failures.get(path);
    if (failing && failing.times > 0) {
      failing.times -= 1;
      return failing.status === 429
        ? reply(429, { message: "Rate limit exceeded. Limit: 2000 requests per 1 minutes" })
        : error(failing.status, `secret-internal-detail for ${key}`);
    }

    if (path === "/auth_configs" && request.method === "GET") {
      const toolkit = url.searchParams.get("toolkit_slug");
      return paged(
        url,
        authConfigs
          .filter((c) => c.toolkit === toolkit)
          .map((c) => ({ id: c.id, toolkit: { slug: c.toolkit }, is_composio_managed: true, status: "ENABLED" }))
      );
    }
    if (path === "/auth_configs" && request.method === "POST") {
      const toolkit = (body?.toolkit as { slug?: string } | undefined)?.slug ?? "";
      const config = { id: `ac_fake${++next}`, toolkit };
      authConfigs.push(config);
      return reply(201, { toolkit: { slug: toolkit }, auth_config: { id: config.id, is_composio_managed: true } });
    }

    if (path === "/connected_accounts/link" && request.method === "POST") {
      const config = authConfigs.find((c) => c.id === body?.auth_config_id);
      if (!config) return error(404, "Auth config not found");
      const account: Account = {
        id: `ca_fake${++next}`,
        user_id: String(body?.user_id),
        toolkit: config.toolkit,
        auth_config: config.id,
        status: "INITIATED",
        created_at: now(),
        ...(typeof body?.callback_url === "string" ? { callback_url: body.callback_url } : {})
      };
      accounts.push(account);
      return reply(201, {
        link_token: `lt_${account.id}`,
        redirect_url: `https://connect.composio.test/link/lt_${account.id}`,
        expires_at: "2030-01-01T00:00:00Z",
        connected_account_id: account.id
      });
    }
    if (path === "/connected_accounts" && request.method === "GET") {
      const user = url.searchParams.get("user_ids");
      const extra = user && extraAccounts.get(user);
      const mine = accounts
        .filter((a) => a.user_id === user || a === extra)
        .sort((a, b) => b.created_at.localeCompare(a.created_at))
        .map((a) => ({ id: a.id, user_id: a.user_id, toolkit: { slug: a.toolkit }, status: a.status, created_at: a.created_at, auth_config: { id: a.auth_config } }));
      return paged(url, mine);
    }
    const one = /^\/connected_accounts\/([^/]+)$/.exec(path);
    if (one && request.method === "DELETE") {
      const at = accounts.findIndex((a) => a.id === one[1]);
      if (at < 0) return error(404, "Connected account not found");
      accounts.splice(at, 1);
      if (url.searchParams.get("revoke_on_delete") === "true") revoked.push(one[1]!);
      return reply(200, { success: true });
    }

    if (path === "/tools" && request.method === "GET") {
      const toolkit = url.searchParams.get("toolkit_slug");
      return paged(
        url,
        TOOLS.filter((t) => t.toolkit === toolkit).map((t) => ({
          slug: t.slug,
          name: t.name,
          description: `${t.name} in ${t.toolkit}.`,
          toolkit: { slug: t.toolkit },
          input_parameters: { type: "object", properties: { query: { type: "string" } } },
          ...(t.tags ? { tags: t.tags } : {}),
          ...(t.is_deprecated ? { is_deprecated: true } : {})
        }))
      );
    }
    const execute = /^\/tools\/execute\/([^/]+)$/.exec(path);
    if (execute && request.method === "POST") {
      const tool = TOOLS.find((t) => t.slug === execute[1]);
      if (!tool) return error(404, "Tool not found");
      const account = accounts.find((a) => a.id === body?.connected_account_id);
      if (!account || account.user_id !== body?.user_id || account.toolkit !== tool.toolkit) {
        return error(404, "Connected account not found");
      }
      if (account.status !== "ACTIVE") return error(400, "Connected account is not active");
      if (tool.slug === "OUTLOOK_FAILS") return reply(200, { data: {}, error: "The mailbox was not found.", successful: false });
      const args = (body?.arguments ?? {}) as Record<string, unknown>;
      if (tool.slug === "ONE_DRIVE_DOWNLOAD_FILE" && typeof args.size === "number") {
        return reply(200, { data: { content: "x".repeat(args.size) }, error: null, successful: true });
      }
      return reply(200, { data: { tool: tool.slug, account: account.id, arguments: args }, error: null, successful: true, log_id: "log_fake" });
    }

    return error(404, `fake Composio has no ${request.method} ${path}`);
  };
};
