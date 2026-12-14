import { afterEach, describe, expect, it, vi } from "vitest";
import { composioProvider } from "./composio";

const user = "wx_test";
const provider = composioProvider({ COMPOSIO_API_URL: "https://composio.test", COMPOSIO_API_KEY: "test-key" })!;
const account = { id: "ca_test", toolkit: { slug: "outlook" }, status: "ACTIVE" };
const invalid = { status: 502, message: "The integrations service sent something unreadable." };

const listing = (...pages: unknown[][]) => {
  const requests: URL[] = [];
  vi.stubGlobal("fetch", async (url: URL) => {
    requests.push(url);
    return Response.json({ items: pages.shift(), next_cursor: pages.length ? "next" : null });
  });
  return requests;
};

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("Composio connected accounts", () => {
  it("uses one user filter on every page, including for rows without a user_id", async () => {
    const requests = listing([account], [{ ...account, id: "ca_next", user_id: user }]);
    expect(await provider.connections(user)).toEqual([
      { id: account.id, app: "outlook", state: "connected", createdAt: 0 },
      { id: "ca_next", app: "outlook", state: "connected", createdAt: 0 }
    ]);
    expect(requests.map((url) => url.searchParams.getAll("user_ids"))).toEqual([[user], [user]]);
    expect(requests.map((url) => url.searchParams.get("cursor"))).toEqual([null, "next"]);
  });

  it.each(["wx_other", "WX_TEST", "wx_test ", "", null, 1, false, [user], { id: user }].map((owner) => ({ owner })))(
    "rejects the whole listing for a mismatched or malformed user_id (case %#)",
    async ({ owner }) => {
      listing([account], [{ ...account, id: "ca_other", user_id: owner }]);
      await expect(provider.connections(user)).rejects.toMatchObject(invalid);
    }
  );

  it.each([
    { user_id: "wx_other" },
    { toolkit: { slug: "one_drive" } },
    { toolkit: { slug: "unknown" } },
    { status: "EXPIRED" },
    { created_at: "2026-01-01T00:00:00Z" }
  ])("rejects conflicting copies of an id across pages (case %#)", async (change) => {
    listing([{ ...account, user_id: user }], [{ ...account, ...change }]);
    await expect(provider.connections(user)).rejects.toMatchObject(invalid);
  });

  it("does not use a partial listing when more pages remain at the limit", async () => {
    listing(...Array.from({ length: 11 }, (_, i) => [{ ...account, id: `ca_${i}`, user_id: i === 10 ? "wx_other" : user }]));
    await expect(provider.connections(user)).rejects.toMatchObject(invalid);
  });

  it.each([
    { items: [], next_cursor: 2 },
    { items: [], next_cursor: " " },
    { items: [], total_items: 2 },
    { items: [null] },
    { items: [{ ...account, id: null }] },
    { items: [{ ...account, id: "  " }] },
    { items: [{ ...account, id: "ca_test ", status: "EXPIRED" }] }
  ])("rejects a damaged second page before using the first account (case %#)", async (second) => {
    const pages = [{ items: [account], next_cursor: "next" }, second, { items: [] }];
    vi.stubGlobal("fetch", async () => Response.json(pages.shift()));
    await expect(provider.connections(user)).rejects.toMatchObject(invalid);
  });

  it("rejects inconsistent account totals even when the last page matches the number of rows", async () => {
    const pages = [
      { items: [account], total_items: 3, next_cursor: "next" },
      { items: [{ ...account, id: "ca_next" }], total_items: 2 }
    ];
    vi.stubGlobal("fetch", async () => Response.json(pages.shift()));
    await expect(provider.connections(user)).rejects.toMatchObject(invalid);
  });

  it("keeps details of a failed lookup out of logs and replies", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    const detail = "synthetic-lookup-detail";
    vi.stubGlobal("fetch", async () => { throw new Error(detail); });
    await expect(provider.connections(user)).rejects.toMatchObject({ status: 503 });
    vi.stubGlobal("fetch", async () => Response.json({ error: { message: detail } }, { status: 400 }));
    await expect.soft(provider.connections(user)).rejects.toMatchObject({ status: 400, message: "The integrations service answered 400." });
    expect(JSON.stringify(warn.mock.calls).includes(detail)).toBe(false);
  });
});
