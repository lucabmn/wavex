import type { Env } from "./env";
import { json } from "./http";
import staging from "./models/staging-v1.json";
import production from "./models/production-v1.json";

// Public metadata only. Never publish an account's model grants. Store only
// additions so a deploy can correct labels or withdraw an ID immediately.
const key = "catalogs/models-v1.json";
const providers = {
  "claude-code": "anthropic",
  codex: "openai",
  grok: "xai",
  antigravity: "google",
  "acp.gemini": "google",
  opencode: "opencode"
} as const;
type Harness = keyof typeof providers;
type Addition = { id: string; label: string };
type Additions = Partial<Record<Harness, Addition[]>>;

function valid({ id, label }: Addition): boolean {
  return typeof id === "string" && /^[a-zA-Z0-9][a-zA-Z0-9._:/-]{0,127}$/.test(id)
    && typeof label === "string" && label.trim().length > 0 && label.length <= 64
    && !/[\x00-\x1f\x7f-\x9f]/.test(label);
}

async function saved(env: Env): Promise<Additions> {
  const object = await env.RELEASES.get(key);
  return object ? await object.json<Additions>() : {};
}

export async function refreshModelList(env: Env, get = fetch): Promise<void> {
  if (env.MODEL_LIST !== "production") return;
  const response = await get("https://models.dev/api.json", { signal: AbortSignal.timeout(20000) });
  if (!response.ok) throw new Error("model feed HTTP " + response.status);
  type Entry = {
    id: string;
    name: string;
    release_date: string;
    tool_call: boolean;
    modalities?: { output?: string[] };
    status?: string;
    cost?: { input?: number; output?: number };
  };
  const feed = await response.json<Record<string, { models: Record<string, Entry> }>>();
  const previous = await saved(env);
  const next = { ...previous };
  for (const harness of Object.keys(providers) as Harness[]) {
    const rows = Object.values(feed[providers[harness]]?.models ?? {})
      // Only offer free Zen models without an account-specific provider list.
      .filter(m => harness !== "opencode" || (m.cost?.input === 0 && m.cost.output === 0))
      .filter(m => m.tool_call === true && m.modalities?.output?.includes("text")
        && m.status !== "deprecated" && valid({ id: m.id, label: m.name }))
      .sort((a, b) => String(b.release_date).localeCompare(String(a.release_date)) || a.id.localeCompare(b.id))
      .slice(0, 24)
      .map(m => ({ id: harness === "opencode" ? "opencode/" + m.id : m.id, label: m.name }))
      .filter(valid);
    if (rows.length) next[harness] = rows;
  }
  if (JSON.stringify(next) !== JSON.stringify(previous)) await env.RELEASES.put(key, JSON.stringify(next));
}

async function productionList(env: Env) {
  try {
    const extra = await saved(env);
    const list = structuredClone(production);
    for (const h of Object.keys(providers) as Harness[]) {
      const models: Addition[] = list.harnesses[h].models;
      for (const row of extra[h] ?? []) {
        if (models.length >= 100) break;
        if (valid(row) && !models.some(m => m.id === row.id)) {
          models.push({ id: row.id, label: row.label });
        }
      }
    }
    // Older engines reject the entire document above this bound.
    if (new TextEncoder().encode(JSON.stringify(list)).length <= 65536) return list;
  } catch {
    // A cold or unavailable bucket must not break discovery.
  }
  return production;
}

export async function modelListRoute(request: Request, env: Env, url: URL): Promise<Response | null> {
  if (url.pathname !== "/models/v1.json" || (request.method !== "GET" && request.method !== "HEAD")) {
    return null;
  }
  const list = env.MODEL_LIST === "production" ? await productionList(env)
    : env.MODEL_LIST === "staging" ? staging : undefined;
  if (!list) return json({ error: "not_found" }, 404);
  const body = JSON.stringify(list);
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(body)));
  const etag = `"${[...digest.slice(0, 16)].map((b) => b.toString(16).padStart(2, "0")).join("")}"`;
  const headers = new Headers({
    "content-type": "application/json",
    "cache-control": "public, max-age=300",
    etag
  });
  const match = request.headers.get("if-none-match");
  if (match && match.split(",").some((tag) => tag.trim() === etag)) {
    return new Response(null, { status: 304, headers });
  }
  headers.set("content-length", String(new TextEncoder().encode(body).length));
  return new Response(request.method === "HEAD" ? null : body, { headers });
}
