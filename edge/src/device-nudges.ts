export const NUDGE_PAGE = 64;
export const NUDGE_CAP = 4096;
export type PendingNudge = { chat_id: string; token: string; rounds: number; retry_at: number };

export function ensureNudges(sql: SqlStorage): void {
  sql.exec("CREATE TABLE IF NOT EXISTS pending_nudges (chat_id TEXT PRIMARY KEY, queued_at INTEGER NOT NULL)");
  const columns = [...sql.exec("PRAGMA table_info(pending_nudges)")];
  if (!columns.some((c) => c.name === "token")) {
    sql.exec("ALTER TABLE pending_nudges ADD COLUMN token TEXT NOT NULL DEFAULT ''");
  }
  sql.exec("UPDATE pending_nudges SET token=lower(hex(randomblob(16))) WHERE token=''");
  sql.exec("CREATE TABLE IF NOT EXISTS nudge_reconcile (id INTEGER PRIMARY KEY CHECK(id=1), token TEXT NOT NULL)");
  for (const table of ["pending_nudges", "nudge_reconcile"]) {
    const info = [...sql.exec(`PRAGMA table_info(${table})`)];
    for (const field of ["rounds", "retry_at"]) {
      if (!info.some(c => c.name === field)) sql.exec(`ALTER TABLE ${table} ADD COLUMN ${field} INTEGER NOT NULL DEFAULT 0`);
    }
  }
  sql.exec("CREATE INDEX IF NOT EXISTS nudge_window ON pending_nudges(retry_at DESC, queued_at, chat_id)");
}

export function enqueueNudge(sql: SqlStorage, chatId: string): boolean {
  const exists = [...sql.exec("SELECT 1 FROM pending_nudges WHERE chat_id=?", chatId)].length > 0;
  const count = [...sql.exec("SELECT count(*) AS n FROM pending_nudges")][0].n as number;
  if (!exists && count >= NUDGE_CAP) {
    requestReconcile(sql);
    return false;
  }
  sql.exec("INSERT INTO pending_nudges(chat_id,queued_at,token) VALUES (?,?,?) ON CONFLICT(chat_id) DO UPDATE SET queued_at=excluded.queued_at,token=excluded.token,rounds=0,retry_at=0",
    chatId, Date.now(), crypto.randomUUID());
  return true;
}

export function pendingNudges(sql: SqlStorage): PendingNudge[] {
  const reconcile = [...sql.exec("SELECT '*' AS chat_id,token,rounds,retry_at FROM nudge_reconcile")];
  const rows = [...sql.exec("SELECT chat_id,token,rounds,retry_at FROM pending_nudges ORDER BY retry_at DESC,queued_at,chat_id LIMIT ?", NUDGE_PAGE + 1)];
  return [...reconcile, ...rows] as PendingNudge[];
}

export function acknowledgeNudge(sql: SqlStorage, chatId: string, token: string): void {
  if (chatId === "*") sql.exec("DELETE FROM nudge_reconcile WHERE id=1 AND token=?", token);
  else sql.exec("DELETE FROM pending_nudges WHERE chat_id=? AND token=?", chatId, token);
}

export function requestReconcile(sql: SqlStorage): void {
  sql.exec("INSERT OR REPLACE INTO nudge_reconcile(id,token) VALUES (1,?)", crypto.randomUUID());
}

export function recordSend(sql: SqlStorage, row: PendingNudge, now: number): number {
  const next = now + Math.min(300_000, 5000 * 2 ** row.rounds);
  if (row.chat_id === "*") sql.exec("UPDATE nudge_reconcile SET rounds=rounds+1,retry_at=? WHERE id=1", next);
  else sql.exec("UPDATE pending_nudges SET rounds=rounds+1,retry_at=? WHERE chat_id=?", next, row.chat_id);
  return next;
}
