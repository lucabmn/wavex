--!strict
-- A chat's goal with a budget (target/polish/VERTRAG-ZIELE.md part A, src/goal.rs): the chat keeps working until the goal is reached, it is stuck, or the budget is spent.
-- A device whose Wavex has no goals (`goals` unset on it) shows nothing of them; a host without the actions neither.

local M = {}

M.TURNS = 10
M.MAX_TURNS = 50
M.MAX_HELPERS = 8
M.MAX_TEXT = 2000
M.MORE = 5

export type Goal = {
	chat: string,
	goal: {
		text: string,
		check: { command: string, timeout_seconds: number? }?,
		budget: { turns: number, minutes: number?, usd: number? },
		helpers: number,
	},
	state: "working" | "checking" | "paused" | "done" | "blocked" | "outOfBudget",
	spent: { turns: number, minutes: number, usd: number? },
	helpers_running: number,
	note: string?,
	last_check: { ok: boolean, exit_code: number?, tail: string, at: number? }?,
	paused_by: ("person" | "question" | "error" | "limit" | "restart")?,
	started_at: number?,
	ended_at: number?,
}

export type Ask = {
	text: string,
	command: string?,
	timeout: number?,
	turns: number?,
	minutes: number?,
	usd: number?,
	helpers: number?,
}

-- The ways out to the host, one place each for the fixtures to stand in for.
function M.call(action: string, params: { [string]: any }): any
	local ok, answer = pcall(ui.call, action, params)
	return if ok then answer else nil
end

function M.tell(action: string, params: { [string]: any })
	pcall(ui.invoke, action, params)
end

local shared = ui.shared("chat_goals", nil :: any)

function M.read(): { [string]: Goal }
	local all = shared:get()
	return if type(all) == "table" then all else {}
end

-- The person's devices, for the fixtures to stand in for.
function M.devices(): { any }
	local ok, sessions = pcall(require, "@account/sessions")
	if not ok then
		return {}
	end
	local now = (sessions :: any).now:get()
	return if now and now.devices then now.devices else {}
end

-- The device for the host: nil for this one.
local function device_param(device: string?): string?
	if not device or device == "" then
		return nil
	end
	for _, d in M.devices() do
		if d.id == device and d.here then
			return nil
		end
	end
	return device
end

-- Whether the chat's device sets goals at all.
function M.available(device: string?): boolean
	for _, d in M.devices() do
		if d.id == device or (device == nil or device == "") and d.here then
			return d.goals == true
		end
	end
	return false
end

function M.set(chat: string, ask: Ask, device: string?): any
	return M.call("goal.set", {
		chat = chat,
		text = ask.text,
		command = ask.command,
		timeout = ask.timeout,
		turns = ask.turns,
		minutes = ask.minutes,
		usd = ask.usd,
		helpers = ask.helpers,
		device = device_param(device),
	})
end

-- `turns`: the whole budget of turns after a resume, when it is raised.
function M.control(chat: string, action: "pause" | "resume" | "clear", device: string?, turns: number?): any
	return M.call("goal.control", { chat = chat, action = action, turns = turns, device = device_param(device) })
end

function M.of(chat: string?): Goal?
	if not chat or chat == "" then
		return nil
	end
	local g = M.read()[chat]
	return if type(g) == "table" then g else nil
end

-- Whether the goal still runs on its own: working or checking.
function M.running(g: Goal?): boolean
	return g ~= nil and (g.state == "working" or g.state == "checking")
end

-- Watches the chat's goal for as long as the returned function isn't called.
function M.watch(chat: string, device: string?): () -> ()
	M.tell("goal.watch", { chat = chat, device = device_param(device) })
	local released = false
	return function()
		if not released then
			released = true
			M.tell("goal.unwatch", { chat = chat })
		end
	end
end

return M
