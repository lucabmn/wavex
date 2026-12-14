/** Which member of a team wrote what in a chat of the team's. A row says
 * which device sent it, and a device names itself; who a member is the
 * worker knows from their login (team-routes.ts), so the room writes that
 * down beside the row and takes no one's word for it. It is kept apart from
 * the log: the rows, their frames and a room's backup stay as they are, and
 * a room no member writes to holds none of this at all. A row is known by
 * its batch, which it keeps from the relay queue into the log.
 *
 * Most of what a member's client writes is no word of theirs: how a chat
 * starts, how far they have read, what keeps it in step. A row is a message
 * of theirs to the chat's agent only where their client says so as it
 * sends it (`MESSAGE_MARK`), and the room notes those apart: on them rests
 * how long the agent may read the member's connected accounts
 * (integrations/team.ts). */

/** What a member's client says of a row that is a message the person sent
 * the chat's agent: `message=1` in the query of a row posted over HTTPS,
 * `"message": 1` in the header of a `push` or `enqueue` frame. Nothing else
 * says it: not another value, another name, or another frame. */
export const MESSAGE_MARK = "message";

/** Whether a row posted over HTTPS says it is a message. */
export const queryMarksMessage = (query: URLSearchParams): boolean => {
  const said = query.getAll(MESSAGE_MARK);
  return said.length === 1 && said[0] === "1";
};

/** Whether a frame's header says its row is a message. */
export const headerMarksMessage = (header: Record<string, unknown>): boolean => header[MESSAGE_MARK] === 1;

/** Asks when a member last sent a message here. Only the worker asks: no
 * route into a chat's room leads to it (chat-route.ts). */
export const MEMBER_ASKED_PATH = "/member-asked";

const DAY_MS = 24 * 60 * 60 * 1000;

/** How long the room remembers who wrote a row. The log is folded into a
 * checkpoint long before; nothing reads further back than a turn. */
export const MEMBER_ROW_RETAIN_MS = 7 * DAY_MS;

const TABLE = "member_rows";

/** The rows that were a member's messages, by their batch: kept apart from
 * who wrote a row, so a room that held those before this was noted reads
 * every row it has as no message. */
const ASKS = "member_asks";

const held = (sql: SqlStorage, table = TABLE): boolean =>
  [...sql.exec("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?", table)].length > 0;

/** Notes that `member` wrote the row of `batchId`, at `at`, and with
 * `message` that it is a message of theirs. A batch that was already noted
 * keeps who wrote it first and when, and stays what it was: one that came
 * as no message is none, whatever is said of it when it is sent again. */
export const noteMemberRow = (sql: SqlStorage, member: string, batchId: string, at: number, message = false): void => {
  sql.exec(`CREATE TABLE IF NOT EXISTS ${TABLE} (batch_id TEXT PRIMARY KEY, member TEXT NOT NULL, at INTEGER NOT NULL)`);
  sql.exec(`CREATE INDEX IF NOT EXISTS ${TABLE}_by_member ON ${TABLE} (member, at)`);
  sql.exec(`DELETE FROM ${TABLE} WHERE member = ? AND at < ?`, member, at - MEMBER_ROW_RETAIN_MS);
  const known = [...sql.exec(`SELECT 1 FROM ${TABLE} WHERE batch_id = ?`, batchId)].length > 0;
  if (known) return;
  sql.exec(`INSERT INTO ${TABLE} (batch_id, member, at) VALUES (?, ?, ?)`, batchId, member, at);
  if (!message) return;
  sql.exec(`CREATE TABLE IF NOT EXISTS ${ASKS} (batch_id TEXT PRIMARY KEY, member TEXT NOT NULL, at INTEGER NOT NULL)`);
  sql.exec(`CREATE INDEX IF NOT EXISTS ${ASKS}_by_member ON ${ASKS} (member, at)`);
  sql.exec(`DELETE FROM ${ASKS} WHERE member = ? AND at < ?`, member, at - MEMBER_ROW_RETAIN_MS);
  sql.exec(`INSERT OR IGNORE INTO ${ASKS} (batch_id, member, at) VALUES (?, ?, ?)`, batchId, member, at);
};

/** The member who wrote the row of `batchId`, where one did. */
export const rowMember = (sql: SqlStorage, batchId: string): string | undefined =>
  held(sql) ? ([...sql.exec(`SELECT member FROM ${TABLE} WHERE batch_id = ?`, batchId)][0]?.member as string | undefined) : undefined;

/** When `member` last sent a message here, in epoch milliseconds. */
export const memberLastAsked = (sql: SqlStorage, member: string): number | undefined => {
  if (!held(sql, ASKS)) return undefined;
  const at = [...sql.exec(`SELECT MAX(at) AS at FROM ${ASKS} WHERE member = ?`, member)][0]?.at;
  return typeof at === "number" ? at : undefined;
};

export const forgetMemberRows = (sql: SqlStorage): void => {
  sql.exec(`DROP TABLE IF EXISTS ${TABLE}`);
  sql.exec(`DROP TABLE IF EXISTS ${ASKS}`);
};
