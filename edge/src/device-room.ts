import { ensureNudges, enqueueNudge, pendingNudges, acknowledgeNudge, requestReconcile, recordSend, NUDGE_PAGE } from "./device-nudges";
import { BytesReader, BytesWriter } from "loro-protocol";
import { createBlobStore, getJsonBlob, putJsonBlob, type BlobStore } from "./blobs";
import { AUTH_USER_HEADER, CALLER_DEVICE_HEADER, MEMBER_HEADER, RUNNER_DEVICE_HEADER, type Env } from "./env";
import { REACH_REVOKED, RUNNER_DROP_PATH, admittedRunner, applyDrop, parseDrop, revoked, runnerDroppedKey, type RunnerDrop } from "./runner-revocation";
import { isProjectDevice } from "./cloud/policy";
import { isMemberId, isTeamOwner } from "./team";
import {
  ASKS_PER_MINUTE,
  ASK_TIMEOUT_MS,
  DEVICE_ASK_PATH,
  MAX_ASKS_UNDER_WAY,
  MAX_ASK_REPLY_BYTES,
  isAskRefusal,
  parseAsk,
  type DeviceAsk
} from "./team-device-ask";

export interface DeviceFrameHeader {
  s: string;
  k: string;
  to?: string;
  from?: string;
  fromDevice?: string;
  /** The account the sender is signed in as. */
  fromUser?: string;
  /** `runner` when a machine sent the frame (a Cloud machine or a sandbox);
   * absent for a person's own app. */
  fromKind?: "runner";
}

export const encodeDeviceFrame = (header: DeviceFrameHeader, payload: Uint8Array): Uint8Array => {
  const writer = new BytesWriter();
  writer.pushVarString(JSON.stringify(header));
  writer.pushBytes(payload);
  return writer.finalize();
};

export const decodeDeviceFrame = (
  bytes: Uint8Array
): { header: DeviceFrameHeader; payload: Uint8Array } => {
  const reader = new BytesReader(bytes);
  const header = JSON.parse(reader.readVarString()) as DeviceFrameHeader;
  const payload = reader.readBytes(reader.remaining);
  return { header, payload };
};

interface SocketState {
  scoped?: true;
  userId: string;
  role: "host" | "client";
  connId: string;
  callerDevice?: string;
  /** Older clients could be machines without an admission epoch. */
  machine?: boolean;
  runner?: RunnerDrop;
  joinedAt?: number;
  nudgeAck?: boolean;
}

const HOST_TAG = "host";
const clientTag = (connId: string) => `client:${connId}`;

const HOST_LIVENESS_MS = 75_000;

const RELAY_KIND = " relay";
const RPC_KIND = "rpc";

/** How one call asked of a team's device over HTTPS ended (team-device-ask.ts). */
type AskOutcome =
  | { readonly kind: "value"; readonly value: unknown }
  | { readonly kind: "refused"; readonly message: string }
  | { readonly kind: "large" | "timeout" | "gone" };

/** A call that waits for the device's answer: the host socket it was sent
 * on, by its connection's id, and what takes the answer. */
interface WaitingAsk {
  readonly host: string;
  settle(outcome: AskOutcome): void;
}

const ASK_WINDOW_MS = 60_000;
const MAX_REFUSAL_CHARS = 2000;

export const NUDGE_KIND = "nudge";
const NUDGE_ACK_KIND = "nudgeAck";
const CHAT_ID_RE = /^[A-Za-z0-9_-]{1,64}$/;

export class DeviceRoom implements DurableObject {
  private readonly ctx: DurableObjectState;
  private readonly blobs: BlobStore;
  /** The calls under way, by the id each is known to the device by. A
   * call holds its request open, so the room is awake while one waits. */
  private readonly asks = new Map<string, WaitingAsk>();
  /** When each person last asked, to count how often. */
  private readonly asked = new Map<string, number[]>();

  constructor(ctx: DurableObjectState, env: Env) {
    this.ctx = ctx;
    void env;
    ctx.storage.sql.exec(
      "CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL)"
    );
    ensureNudges(ctx.storage.sql);
    this.blobs = createBlobStore(ctx.storage.sql);
    ctx.setWebSocketAutoResponse(new WebSocketRequestResponsePair("ping", "pong"));
    for (const ws of ctx.getWebSockets()) {
      const state = ws.deserializeAttachment() as SocketState | null;
      if (state && this.stale(state)) ws.close(REACH_REVOKED, "this Cloud chat no longer reaches here");
    }
  }

  private stale(state: SocketState): boolean {
    // Older unlabelled clients could be machines. Require a new admission
    // before relaying anything in a personal room.
    if (state.role === "client" && !state.scoped && !isTeamOwner(state.userId)) return true;
    if (state.runner) return revoked(state.runner, this.getMeta(runnerDroppedKey(state.runner.device)));
    return state.machine === true;
  }

  private getMeta(key: string): string | undefined {
    const rows = [...this.ctx.storage.sql.exec("SELECT value FROM meta WHERE key = ?", key)];
    return rows[0]?.value as string | undefined;
  }

  private setMeta(key: string, value: string): void {
    this.ctx.storage.sql.exec(
      "INSERT INTO meta (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
      key,
      value
    );
  }

  private liveHost(exclude?: WebSocket): WebSocket | undefined {
    return pickLiveHost(
      this.ctx.getWebSockets(HOST_TAG).map((ws) => ({
        ws,
        lastSeenAt: Math.max(
          this.ctx.getWebSocketAutoResponseTimestamp(ws)?.getTime() ?? 0,
          (ws.deserializeAttachment() as SocketState | null)?.joinedAt ?? 0
        )
      })),
      Date.now(),
      exclude
    );
  }

  async fetch(request: Request): Promise<Response> {
    const url = new URL(request.url);
    const userId = request.headers.get(AUTH_USER_HEADER);
    if (!userId) return new Response("unauthenticated", { status: 401 });
    const owner = this.getMeta("owner");
    const runner = admittedRunner(request);
    const machine = request.headers.get(RUNNER_DEVICE_HEADER);
    const refused = () => (runner && revoked(runner, this.getMeta(runnerDroppedKey(runner.device)))) ||
      (!runner && machine && (url.pathname === "/ws" || url.pathname === "/nudge" ||
        (url.pathname === "/status" && isProjectDevice(machine))));
    if (refused()) return new Response("forbidden", { status: 403 });

    if (url.pathname === "/ws") {
      const role = url.searchParams.get("role") === "host" ? "host" : "client";
      if (role === "host") {
        if (!owner) this.setMeta("owner", userId);
        else if (owner !== userId) return new Response("forbidden", { status: 403 });
      } else {
        if (!owner || owner !== userId) return new Response("forbidden", { status: 403 });
      }
      const connId = url.searchParams.get("connId") ?? crypto.randomUUID();
      const pair = new WebSocketPair();
      if (role === "host") {
        const stales = this.ctx.getWebSockets(HOST_TAG);
        for (const stale of stales) {
          try {
            stale.close(4409, "superseded by new host connection");
          } catch {
          }
        }
        // The new host knows none of the old one's calls: clients must ask again.
        if (stales.length) {
          for (const client of this.ctx.getWebSockets()) {
            const cs = client.deserializeAttachment() as SocketState | null;
            if (cs?.role === "client") this.deliver(client, { s: "", k: RELAY_KIND }, encodeRelayError("host_closed"));
          }
        }
        this.ctx.acceptWebSocket(pair[1], [HOST_TAG]);

      } else {
        this.ctx.acceptWebSocket(pair[1], [clientTag(connId)]);
      }
      const callerDevice = role === "client" ? runner?.device ?? request.headers.get(CALLER_DEVICE_HEADER) ?? undefined : undefined;
      const state: SocketState = {
        scoped: true,
        userId,
        role,
        connId,
        ...(callerDevice ? { callerDevice } : {}),
        ...(role === "client" && request.headers.has(RUNNER_DEVICE_HEADER) ? { machine: true } : {}),
        ...(runner ? { runner } : {}),
        joinedAt: Date.now(),
        nudgeAck: url.searchParams.get("nudgeAck") === "1"
      };
      pair[1].serializeAttachment(state);
      if (role === "host") this.replayNudges(pair[1], true);
      const headers = callerDevice ? { [CALLER_DEVICE_HEADER]: callerDevice } : undefined;
      return new Response(null, { status: 101, webSocket: pair[0], headers });
    }

    if (url.pathname === RUNNER_DROP_PATH && request.method === "POST") {
      if (owner && owner !== userId) return new Response("forbidden", { status: 403 });
      const drop = parseDrop(await request.json().catch(() => null));
      if (!drop) return json({ error: "bad_request" }, 400);
      const closed = applyDrop(
        drop,
        { get: (key) => this.getMeta(key), set: (key, value) => this.setMeta(key, value) },
        this.ctx.getWebSockets(),
        (socket) => (socket.deserializeAttachment() as SocketState | null)?.runner
      );
      return json({ closed });
    }

    const sidecar = url.pathname.match(/^\/sidecar\/([a-z0-9-]{1,64})$/);
    if (sidecar) {
      const name = sidecar[1]!;
      if (!owner || owner !== userId) return json({ error: "forbidden" }, owner ? 403 : 404);
      if (request.method === "GET") {
        const value = getJsonBlob<unknown>(this.blobs, `sidecar:${name}`);
        return value === undefined ? json({ error: "not_found" }, 404) : json(value);
      }
      if (request.method === "POST") {
        putJsonBlob(this.blobs, `sidecar:${name}`, await request.json());
        return json({ ok: true });
      }
    }

    if (url.pathname === "/status" && request.method === "GET") {
      if (!owner || owner !== userId) return json({ error: "forbidden" }, owner ? 403 : 404);
      return json({
        hostConnected: this.liveHost() !== undefined,
        hostSockets: this.ctx.getWebSockets(HOST_TAG).length
      });
    }

    if (url.pathname === "/claim" && request.method === "POST") {
      if (!owner) this.setMeta("owner", userId);
      else if (owner !== userId) return json({ error: "forbidden" }, 403);
      return json({ ok: true });
    }

    if (url.pathname === DEVICE_ASK_PATH && request.method === "POST") {
      // A team's room alone, and only as the worker's team route sends it:
      // that route says who asks, by their login (team-devices.ts).
      if (!owner || owner !== userId) return json({ error: "forbidden" }, owner ? 403 : 404);
      const asker = request.headers.get(MEMBER_HEADER) ?? "";
      if (!isTeamOwner(owner) || !isMemberId(asker) || request.headers.has(RUNNER_DEVICE_HEADER)) return json({ error: "forbidden" }, 403);
      const ask = parseAsk(await request.json().catch(() => null));
      if (isAskRefusal(ask)) return json({ error: ask.error, message: ask.message }, ask.status);
      return this.ask(asker, ask);
    }

    if (url.pathname === "/nudge" && request.method === "POST") {
      if (!owner || owner !== userId) return json({ error: "forbidden" }, owner ? 403 : 404);
      const body = (await request.json().catch(() => null)) as { chatId?: string } | null;
      if (refused()) return json({ error: "forbidden" }, 403);
      const chatId = body?.chatId;
      if (!chatId || !CHAT_ID_RE.test(chatId)) return json({ error: "bad_chat_id" }, 400);
      const queued = enqueueNudge(this.ctx.storage.sql, chatId);
      const host = this.liveHost();
      if (host) this.replayNudges(host);
      if (!queued) return json({ error: "nudge_queue_full", retryable: true }, 503);
      return json({ delivered: !!host, queued: true });
    }

    return new Response("not found", { status: 404 });
  }

  /** Asks the device one thing for `asker` and answers with what it says
   * first. The call goes to the device as a client's would, on a connection
   * of its own that is closed with the answer, stamped with who asks as a
   * person: never as a machine, and under no device's name, since none
   * proved itself. */
  private async ask(asker: string, ask: DeviceAsk): Promise<Response> {
    const now = Date.now();
    const recent = (this.asked.get(asker) ?? []).filter((at) => now - at < ASK_WINDOW_MS);
    this.asked.set(asker, recent);
    if (recent.length >= ASKS_PER_MINUTE || this.asks.size >= MAX_ASKS_UNDER_WAY) {
      return json({ error: "too_many", message: "This device was asked too often. Wait a minute, then try again." }, 429);
    }
    recent.push(now);
    if (this.asked.size > 256) {
      for (const [who, times] of this.asked) {
        if (times.every((at) => now - at >= ASK_WINDOW_MS)) this.asked.delete(who);
      }
    }
    const host = this.liveHost();
    if (!host) return askOffline();
    const hostId = (host.deserializeAttachment() as SocketState).connId;
    const connId = `ask-${crypto.randomUUID()}`;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const answered = new Promise<AskOutcome>((settle) => {
      timer = setTimeout(() => settle({ kind: "timeout" }), ASK_TIMEOUT_MS);
      this.asks.set(connId, { host: hostId, settle });
    });
    this.deliver(
      host,
      { s: RPC_KIND, k: RPC_KIND, from: connId, fromUser: asker },
      new TextEncoder().encode(JSON.stringify({ id: ASK_CALL_ID, method: ask.method, params: ask.params }))
    );
    const outcome = await answered;
    clearTimeout(timer);
    this.asks.delete(connId);
    // The device is told the call is over, so a watch stops with it.
    if (outcome.kind !== "gone") this.deliver(host, { s: "", k: RELAY_KIND, from: connId }, encodeRelayError("client_closed"));
    switch (outcome.kind) {
      case "value":
        return json({ result: outcome.value ?? null });
      case "refused":
        return json({ error: "device_refused", message: outcome.message }, 502);
      case "large":
        return json({ error: "reply_too_large", message: "The device's answer is too large to pass on." }, 502);
      case "timeout":
        return json({ error: "device_timeout", message: "The device didn't answer in time." }, 504);
      case "gone":
        return askOffline();
    }
  }

  /** What the device sent back to a call that waits: its value, the first
   * thing a watch says, or its refusal. Anything else is passed over. */
  private answer(waiting: WaitingAsk, frame: { header: DeviceFrameHeader; payload: Uint8Array }): void {
    if (frame.header.k !== RPC_KIND) return;
    if (frame.payload.length > MAX_ASK_REPLY_BYTES) {
      waiting.settle({ kind: "large" });
      return;
    }
    let reply: unknown;
    try {
      reply = JSON.parse(new TextDecoder().decode(frame.payload));
    } catch {
      return;
    }
    if (typeof reply !== "object" || reply === null || (reply as { id?: unknown }).id !== ASK_CALL_ID) return;
    const said = reply as { ok?: unknown; err?: unknown; item?: unknown; done?: unknown };
    if (typeof said.err === "string") waiting.settle({ kind: "refused", message: said.err.slice(0, MAX_REFUSAL_CHARS) });
    else if (Object.hasOwn(said, "ok")) waiting.settle({ kind: "value", value: said.ok });
    else if (Object.hasOwn(said, "item")) waiting.settle({ kind: "value", value: said.item });
    else if (said.done === true) waiting.settle({ kind: "value", value: null });
  }

  private nudgeAlarm?: number;

  private replayNudges(host: WebSocket, reconnect = false): void {
    const { nudgeAck } = host.deserializeAttachment() as SocketState;
    const { storage } = this.ctx;
    const sql = storage.sql;
    const now = Date.now();
    let rows = pendingNudges(sql);
    // Keep retry budgets across hibernation and reconnects. A newer receipt
    // starts at zero. A failed reconciliation must never create another one.
    if (nudgeAck) {
      const expired = rows.filter(row => row.rounds >= 8 && row.retry_at <= now);
      if (expired.length) {
        for (const row of expired) acknowledgeNudge(sql, row.chat_id, row.token);
        if (expired.some(row => row.chat_id !== "*")) requestReconcile(sql);
        rows = pendingNudges(sql);
      }
    }
    let next = Infinity;
    let sent = 0;
    for (const row of rows) {
      if (row.chat_id === "*" && !nudgeAck) continue;
      if (nudgeAck && row.retry_at > now && (!reconnect || row.rounds >= 8)) {
        next = Math.min(next, row.retry_at);
        sent++;
        continue;
      }
      if (sent >= NUDGE_PAGE) {
        if (!nudgeAck) next = now + 5000;
        continue;
      }
      this.deliver(host, { s: row.chat_id, k: NUDGE_KIND },
        new TextEncoder().encode(JSON.stringify({ chatId: row.chat_id, token: row.token })));
      if (nudgeAck) next = Math.min(next, recordSend(sql, row, now));
      else acknowledgeNudge(sql, row.chat_id, row.token);
      sent++;
    }
    // An ACK that frees a slot often leaves the earliest deadline unchanged.
    if (next === this.nudgeAlarm) return;
    this.nudgeAlarm = next;
    if (Number.isFinite(next)) this.ctx.waitUntil(storage.setAlarm(next));
    else this.ctx.waitUntil(storage.deleteAlarm());
  }

  async alarm(): Promise<void> {
    this.nudgeAlarm = undefined;
    const host = this.liveHost();
    if (host) this.replayNudges(host);
  }

  webSocketMessage(ws: WebSocket, message: ArrayBuffer | string): void {
    if (typeof message === "string") return;
    const state = ws.deserializeAttachment() as SocketState;
    if (this.stale(state)) {
      ws.close(REACH_REVOKED, "this Cloud chat no longer reaches here");
      return;
    }
    let frame: { header: DeviceFrameHeader; payload: Uint8Array };
    try {
      frame = decodeDeviceFrame(new Uint8Array(message));
    } catch {
      ws.close(1002, "Frame error");
      return;
    }
    if (state.role === "client") {
      const host = this.liveHost();
      if (!host) {
        this.deliver(ws, { s: frame.header.s, k: RELAY_KIND }, encodeRelayError("host_offline"));
        return;
      }
      this.deliver(
        host,
        {
          s: frame.header.s,
          k: frame.header.k,
          from: state.connId,
          ...(state.callerDevice ? { fromDevice: state.callerDevice } : {}),
          fromUser: state.userId,
          ...(state.machine ? { fromKind: "runner" as const } : {})
        },
        frame.payload
      );
      return;
    }
    if (frame.header.k === NUDGE_ACK_KIND && state.nudgeAck) {
      try {
        const ack = JSON.parse(new TextDecoder().decode(frame.payload)) as { chatId?: string; token?: string };
        if (typeof ack.chatId === "string" && typeof ack.token === "string") {
          acknowledgeNudge(this.ctx.storage.sql, ack.chatId, ack.token);
          this.replayNudges(ws);
        }
      } catch { }
      return;
    }
    const to = frame.header.to;
    if (!to) return;
    const waiting = this.asks.get(to);
    if (waiting) {
      if (waiting.host === state.connId) this.answer(waiting, frame);
      return;
    }
    const target = this.ctx.getWebSockets(clientTag(to))[0];
    if (!target) {
      this.deliver(ws, { s: frame.header.s, k: RELAY_KIND, to }, encodeRelayError("client_gone"));
      return;
    }
    this.deliver(target, { s: frame.header.s, k: frame.header.k }, frame.payload);
  }

  webSocketClose(ws: WebSocket): void {
    const state = ws.deserializeAttachment() as SocketState | null;
    if (!state) return;
    if (state.role === "client") {
      const host = this.liveHost();
      if (host) {
        this.deliver(host, { s: "", k: RELAY_KIND, from: state.connId }, encodeRelayError("client_closed"));
      }
      return;
    }
    // Whatever was asked of this host goes unanswered.
    for (const waiting of this.asks.values()) {
      if (waiting.host === state.connId) waiting.settle({ kind: "gone" });
    }
    if (this.liveHost(ws)) return;
    for (const client of this.ctx.getWebSockets()) {
      const cs = client.deserializeAttachment() as SocketState | null;
      if (cs?.role !== "client") continue;
      this.deliver(client, { s: "", k: RELAY_KIND }, encodeRelayError("host_closed"));
    }
  }

  webSocketError(ws: WebSocket): void {
    this.webSocketClose(ws);
  }

  private deliver(ws: WebSocket, header: DeviceFrameHeader, payload: Uint8Array): void {
    try {
      ws.send(encodeDeviceFrame(header, payload));
    } catch {
    }
  }
}

export const pickLiveHost = <T>(
  hosts: ReadonlyArray<{ ws: T; lastSeenAt: number }>,
  now: number,
  exclude?: T
): T | undefined => {
  let best: { ws: T; lastSeenAt: number } | undefined;
  for (const host of hosts) {
    if (host.ws === exclude) continue;
    if (!best || host.lastSeenAt > best.lastSeenAt) best = host;
  }
  return best && now - best.lastSeenAt <= HOST_LIVENESS_MS ? best.ws : undefined;
};

const encodeRelayError = (code: string): Uint8Array =>
  new TextEncoder().encode(JSON.stringify({ error: code }));

/** The id of the one call a connection opened for an ask carries. */
const ASK_CALL_ID = 1;

const askOffline = (): Response => json({ error: "device_offline", message: "This device isn't connected right now." }, 503);

const json = (value: unknown, status = 200): Response =>
  new Response(JSON.stringify(value), {
    status,
    headers: { "content-type": "application/json" }
  });
