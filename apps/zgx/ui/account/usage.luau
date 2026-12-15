-- Activity and usage: what the engine counted (turns, tokens, active time, by provider, model, account, chat and half hour), asked for a range. The providers' own plan limits come with their accounts (account/agents.luau), not from here.

local M = {}

export type Range = "day" | "week" | "month"

export type Prev = { turns: number?, tokens: number?, active_ms: number? }
export type Totals = { turns: number, input: number, output: number, tokens: number, active_ms: number, chats: number, prev: Prev? }
export type By = { harness: string, input: number?, output: number?, tokens: number?, turns: number?, active_ms: number? }
export type Bucket = { start: number, label: string?, by: { By } }
export type Provider = {
	harness: string,
	name: string?,
	tokens: number,
	input: number?,
	output: number?,
	turns: number,
	active_ms: number,
	prev_tokens: number?,
	prev_turns: number?,
	untracked_turns: number?,
}
export type Model = { model: string, harness: string, name: string?, tokens: number, turns: number, active_ms: number, prev_tokens: number? }
export type Account = { harness: string, account: string?, label: string, tokens: number, turns: number, active_ms: number }
export type Lane = {
	key: string,
	name: string,
	kind: string,
	harness: string?,
	agent: string?,
	cells: { number },
	turns: number,
	active_ms: number,
	peak: number?,
}
export type Map = { day: string, start: number, now: number?, lanes: { Lane } }
export type Chat = { chat: string, title: string?, harness: string?, model: string?, agent: string?, turns: number, tokens: number, active_ms: number, last: number? }
export type Report = {
	importing: boolean?,
	available: boolean,
	reason: string?,
	range: string?,
	unit: string?,
	from: number?,
	to: number?,
	generated: number?,
	tracked_since: number?,
	totals: Totals?,
	busiest: { start: number, turns: number, active_ms: number }?,
	longest: { chat: string, title: string?, harness: string?, model: string?, start: number, ms: number }?,
	waiting: { chat: string, title: string?, start: number, ms: number }?,
	buckets: { Bucket }?,
	providers: { Provider }?,
	models: { Model }?,
	accounts: { Account }?,
	map: Map?,
	rhythm: { { number } }?,
	chats: { Chat }?,
}

-- Asks the engine for a range's report: `day` is the activity map's date (YYYY-MM-DD, today when nil), `device` another device's (this one when nil). Answers with `:after(ok, failed)`.
function M.report(range: Range, day: string?, device: string?): any
	return ui.call("usage.report", { range = range, day = day, device = device })
end

return M
