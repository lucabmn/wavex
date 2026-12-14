/** What each member of a team lets each of the team's agents do with the
 * accounts they connected: read them, in a chat of theirs with it, or
 * nothing. It is the member's own word and no one else's: an admin doesn't
 * give it for them, and it is no row of the registry, so nothing that syncs
 * rows reads or writes it. A team's registry room keeps it beside what the
 * member may use, because it lapses with that: when they leave the team, or
 * the agent is taken from them. The worker asks here for the member, by
 * their login (integrations/team.ts).
 *
 * A yes is for the apps it was given for and no other: the ones the agent
 * might reach when the member said it, or of those the ones their client
 * named. An app an admin gives the agent later is read only once the member
 * says yes again, so what they agreed to never grows by someone else's word. */
import type { WriteMeter } from "./write-meter";

export const MEMBER_CONSENT_PATH = "/member-consent";

/** An agent's id, as crates/proto/src/agents.rs takes one. */
export const AGENT_ID_RE = /^[A-Za-z0-9_-]{1,64}$/;

export interface MemberConsent {
  readonly agentId: string;
  /** When it was given, or last given for more, in epoch milliseconds. */
  readonly at: number;
  /** The apps it is for. */
  readonly apps: readonly string[];
}

/** The most apps one yes keeps: an agent names 64 at a time. */
const MAX_CONSENT_APPS = 256;

/** The apps a member's client named in a yes, as the worker passes them on:
 * a list of ids as an agent's row holds them, or nothing where it isn't one. */
export const namedApps = (value: unknown): string[] | undefined =>
  Array.isArray(value) && value.length <= 64 && value.every((id) => typeof id === "string" && id.length > 0 && id.length <= 128)
    ? (value as string[])
    : undefined;

/** What giving one answers: the member may only let an agent they may use. */
export type ConsentAnswer = ({ readonly ok: true } & MemberConsent) | { readonly ok: false; readonly why: "not_found" | "no_right" };

export interface ConsentHost {
  readonly sql: WriteMeter;
  /** What the member may do with the agent: use it, only see it, or nothing. */
  reach(member: string, agentId: string): "use" | "see" | "none";
  /** The apps the agent may reach now, by its own row. */
  apps(agentId: string): readonly string[];
}

const json = (value: unknown, status = 200): Response =>
  new Response(JSON.stringify(value), { status, headers: { "content-type": "application/json" } });

export class MemberConsents {
  constructor(private readonly host: ConsentHost) {
    host.sql.exec(
      "CREATE TABLE IF NOT EXISTS member_consents (member TEXT NOT NULL, agent TEXT NOT NULL, at INTEGER NOT NULL, apps TEXT, PRIMARY KEY (member, agent))"
    );
    // A table from before a yes said which apps it is for.
    if (![...host.sql.exec("PRAGMA table_info(member_consents)")].some((column) => column.name === "apps")) {
      host.sql.exec("ALTER TABLE member_consents ADD COLUMN apps TEXT");
    }
  }

  has(member: string, agentId: string): boolean {
    return [...this.host.sql.exec("SELECT 1 FROM member_consents WHERE member = ? AND agent = ?", member, agentId)].length > 0;
  }

  /** The apps a kept yes is for. One from before a yes said so is taken as
   * given for the apps its agent has when it is first read, and says so
   * from then on. */
  private covered(member: string, agentId: string, kept: string | null): string[] {
    if (kept !== null) {
      try {
        return namedApps(JSON.parse(kept)) ?? [];
      } catch {
        return [];
      }
    }
    const apps = [...this.host.apps(agentId)];
    this.host.sql.exec("UPDATE member_consents SET apps = ? WHERE member = ? AND agent = ?", JSON.stringify(apps), member, agentId);
    return apps;
  }

  /** The apps the member let the agent read; nothing where they said no yes. */
  apps(member: string, agentId: string): string[] | undefined {
    const kept = [...this.host.sql.exec<{ apps: string | null }>("SELECT apps FROM member_consents WHERE member = ? AND agent = ?", member, agentId)][0];
    return kept === undefined ? undefined : this.covered(member, agentId, kept.apps);
  }

  private of(member: string): MemberConsent[] {
    return [
      ...this.host.sql.exec<{ agent: string; at: number; apps: string | null }>("SELECT agent, at, apps FROM member_consents WHERE member = ? ORDER BY agent", member)
    ].map((raw) => ({ agentId: raw.agent, at: raw.at, apps: this.covered(member, raw.agent, raw.apps) }));
  }

  /** The member's yes: for the apps the agent may reach now, or of those
   * the ones `named`. Said again it adds to what it was for and takes
   * nothing from it, and is the yes it was where it adds nothing. */
  private give(member: string, agentId: string, now: number, named?: readonly string[]): ConsentAnswer {
    const reach = this.host.reach(member, agentId);
    // An agent they were given nothing of is, to them, not there.
    if (reach !== "use") return { ok: false, why: reach === "see" ? "no_right" : "not_found" };
    const may = this.host.apps(agentId);
    const said = named === undefined ? may : may.filter((app) => named.includes(app));
    const before = this.apps(member, agentId);
    if (before === undefined) {
      this.host.sql.exec("INSERT INTO member_consents (member, agent, at, apps) VALUES (?, ?, ?, ?)", member, agentId, now, JSON.stringify(said));
    } else {
      const more = said.filter((app) => !before.includes(app));
      if (more.length > 0) {
        const apps = [...before, ...more].slice(-MAX_CONSENT_APPS);
        this.host.sql.exec("UPDATE member_consents SET at = ?, apps = ? WHERE member = ? AND agent = ?", now, JSON.stringify(apps), member, agentId);
      }
    }
    return { ok: true, ...this.of(member).find((c) => c.agentId === agentId)! };
  }

  /** A person who left the team lets its agents do nothing more. */
  forget(member: string): void {
    this.host.sql.exec("DELETE FROM member_consents WHERE member = ?", member);
  }

  /** Drops what was given for an agent its member may no longer use, so
   * being given the agent again is no yes to this again. */
  lapse(): void {
    for (const { member, agent } of [...this.host.sql.exec<{ member: string; agent: string }>("SELECT member, agent FROM member_consents")]) {
      if (this.host.reach(member, agent) !== "use") {
        this.host.sql.exec("DELETE FROM member_consents WHERE member = ? AND agent = ?", member, agent);
      }
    }
  }

  handle(request: Request, url: URL): Response | undefined {
    if (url.pathname !== MEMBER_CONSENT_PATH) return undefined;
    const member = url.searchParams.get("member") ?? "";
    if (member === "") return json({ error: "bad_request" }, 400);
    if (request.method === "GET") return json({ consents: this.of(member) });
    const agentId = url.searchParams.get("agent") ?? "";
    if (!AGENT_ID_RE.test(agentId)) return json({ error: "bad_request" }, 400);
    if (request.method === "PUT") {
      // The apps the member's client named, where it named any.
      const sent = url.searchParams.get("apps");
      let named: string[] | undefined;
      if (sent !== null) {
        try {
          named = namedApps(JSON.parse(sent));
        } catch {
        }
        if (named === undefined) return json({ error: "bad_request" }, 400);
      }
      return json(this.give(member, agentId, Date.now(), named));
    }
    if (request.method === "DELETE") {
      const removed = this.has(member, agentId);
      this.host.sql.exec("DELETE FROM member_consents WHERE member = ? AND agent = ?", member, agentId);
      return json({ removed });
    }
    return json({ error: "method_not_allowed" }, 405);
  }
}
