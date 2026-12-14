import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { verifyToken } from "../../src/auth";
import type { Env } from "../../src/env";

// A token that is only a name (`alice@org`, `runner:alice@org:cloud-x`) is
// for a worker started by hand with `--var AUTH_MODE:dev`. Nothing that is
// deployed for people may read one.

/** `wrangler.jsonc` as an object: comments and trailing commas outside of
 * strings are left out. */
const jsonc = (text: string): Record<string, unknown> => {
  let out = "";
  for (let i = 0; i < text.length; i++) {
    const c = text[i]!;
    if (c === '"') {
      const start = i;
      for (i++; text[i] !== '"'; i++) if (text[i] === "\\") i++;
      out += text.slice(start, i + 1);
    } else if (c === "/" && text[i + 1] === "/") {
      while (i < text.length && text[i] !== "\n") i++;
    } else if (c === "/" && text[i + 1] === "*") {
      i = text.indexOf("*/", i + 2) + 1;
    } else {
      out += c;
    }
  }
  return JSON.parse(out.replace(/,(\s*[}\]])/g, "$1")) as Record<string, unknown>;
};

const NAMES = ["alice", "alice@org_1", "runner:user_1@org_1:cloud-abc", "runner:team-org_1@org_1:tdev-abc"];

describe("a token that is only a name", () => {
  it("is read only where AUTH_MODE is exactly dev: a missing or misspelt one is not", async () => {
    for (const mode of [undefined, "", "workos", "DEV", "Dev", " dev", "dev ", "development", "true", "1"]) {
      const env = { WORKOS_CLIENT_ID: "client_x", ...(mode === undefined ? {} : { AUTH_MODE: mode }) } as Env;
      for (const name of NAMES) expect(await verifyToken(env, name), `AUTH_MODE=${JSON.stringify(mode)} ${name}`).toBeUndefined();
    }
    const dev = { WORKOS_CLIENT_ID: "client_x", AUTH_MODE: "dev" } as Env;
    for (const name of NAMES) expect(await verifyToken(dev, name), name).toBeDefined();
  });

  it("is read by nothing wrangler.jsonc deploys", () => {
    const config = jsonc(readFileSync(new URL("../../wrangler.jsonc", import.meta.url), "utf8"));
    const deployed: [string, Record<string, unknown>][] = [
      ["production", config],
      ...Object.entries((config.env ?? {}) as Record<string, Record<string, unknown>>)
    ];
    expect(deployed.map(([name]) => name)).toContain("staging");
    // An environment inherits no `vars`, so each says it for itself.
    for (const [name, section] of deployed) {
      expect((section.vars as Record<string, unknown> | undefined)?.AUTH_MODE, name).toBe("workos");
    }
  });
});
