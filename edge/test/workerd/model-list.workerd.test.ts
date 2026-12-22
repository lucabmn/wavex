import { SELF, env } from "cloudflare:test";
import type { Env } from "../../src/env";
import { modelListRoute, refreshModelList } from "../../src/model-list";
import { describe, expect, it } from "vitest";

describe("hosted model list (/models/v1.json) in the worker", () => {
  it("is routed before sign-in: no bearer, and no list set here ⇒ 404, not 401", async () => {
    const response = await SELF.fetch("https://test/models/v1.json");
    expect(response.status).toBe(404);
    expect(await response.json()).toEqual({ error: "not_found" });
  });
});

it("serves the hourly job's R2 additions for production GET and HEAD", async () => {
  const production = { RELEASES: env.RELEASES, MODEL_LIST: "production" } as Env;
  const row = { id: "next", name: "Next", tool_call: true, modalities: { output: ["text"] } };
  await refreshModelList(production, async () => Response.json({ google: { models: { next: row } } }));
  const url = new URL("https://test/models/v1.json");
  const response = (await modelListRoute(new Request(url), production, url))!;
  const head = (await modelListRoute(new Request(url, { method: "HEAD" }), production, url))!;
  expect(head.headers.get("etag")).toEqual(response.headers.get("etag"));
  expect(await head.text()).toEqual("");
  expect(await response.text()).toContain('"id":"next"');
});
