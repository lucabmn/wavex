-- A stand-in for the `move.*` host actions (account/move_chat, src/move_chat.rs) for ui/move_chat_fixture.luau and ui/move_status_fixture.luau: names, paths and sizes are made up.
-- `M.say(name)` picks what the next plan says (see PLANS); `M.at(state, sent, total)` puts a move under way or ends it; every call is noted in the state `move_calls`.

local move_chat = require("@account/move_chat") :: any

local M = {}

M.CHAT = "a3"

local said: { string } = {}
local calls = ui.state("move_calls", "")
function M.note(what: string)
	table.insert(said, what)
	calls:set(table.concat(said, ","))
end

local moves = ui.state("move_stub_moves", {} :: { [string]: any })
local scenario = ui.state("move_stub_plan", "ready")
-- What the next ask does: answers, fails, or never answers ("slow").
local plan_answer = ui.state("move_stub_plan_answer", "ok")
local start_answer = ui.state("move_stub_start_answer", "ok")

local function changes(extra: { [string]: any }?): any
	local c: any = {
		branch = "tidy/tests",
		ahead = 3,
		files = 7,
		bytes = 48 * 1024,
		untracked = 1,
		skipped = {
			{ path = ".env.local", why = "secret" },
			{ path = "fixtures/tiles-large.bin", why = "tooLarge" },
		},
	}
	for k, v in extra or {} do
		c[k] = v
	end
	return c
end

-- Each plan by name: a change of the ready one.
local PLANS: { [string]: { [string]: any } } = {
	ready = {},
	busy = { busy = true, warnings = { "turnStops", "freshSession" } },
	found = { folder = { state = "found", path = "/Users/example/code/atlas", repo = "github.com/example/atlas" } },
	clone = { folder = { state = "clone", path = "/Users/example/code/atlas", repo = "github.com/example/atlas" } },
	none = { folder = { state = "none", path = nil, repo = nil }, blockers = { "noFolder" } },
	clean = { changes = changes { ahead = 0, files = 0, bytes = 0, untracked = 0, skipped = {} } },
	files_only = { changes = changes { ahead = 0, files = 2, skipped = {} } },
	model = { warnings = { "modelChanges", "freshSession" } },
	left = { warnings = { "changesLeft", "freshSession" } },
	signed_out = { agent = { state = "signedOut", label = "Claude Code" }, blockers = { "agentSignedOut" } },
	missing = { agent = { state = "missing", label = "Claude Code" }, blockers = { "agentMissing" } },
	dirty = { blockers = { "targetDirty" } },
	conflict = { blockers = { "conflict" } },
	comparison = { blockers = { "conflict" }, reasons = { { code = "comparison" } } },
	children = { blockers = { "childChats" } },
	not_yours = { blockers = { "notYours" } },
	offline = { blockers = { "offline" } },
	several = { agent = { state = "signedOut", label = "Claude Code" }, blockers = { "agentSignedOut", "targetDirty" } },
	reasons = { reasons = { { code = "unsupportedFile", path = "tools/build.lnk" }, { code = "detachedHead" } } },
	no_space = { reasons = { { code = "noSpace" } } },
}
M.PLANS = PLANS

function M.plan_for(chat: string, to: string): any
	local p: any = {
		chat = chat,
		from = "mac",
		to = to,
		busy = false,
		folder = { state = "same", path = "/work/atlas", repo = "github.com/example/atlas" },
		changes = changes(),
		agent = { state = "ready", label = "Claude Code" },
		blockers = {},
		warnings = { "freshSession" },
	}
	for k, v in PLANS[scenario:peek()] or {} do
		p[k] = v
	end
	return p
end

local function answer(ok: boolean, value: any): any
	return {
		after = function(_self: any, on_ok: ((any) -> ())?, on_failed: ((any) -> ())?)
			if ok and on_ok then
				on_ok(value)
			elseif not ok and on_failed then
				on_failed({ message = value })
			end
		end,
	}
end

local function never(): any
	return { after = function() end }
end

function M.at(state: string?, sent: number?, total: number?, extra: { [string]: any }?)
	if not state then
		moves:set({})
		return
	end
	local m: any = { chat = M.CHAT, to = "studio", state = state, sent = sent or 0, total = total or 0, error = nil, detail = nil, started_at = 1000 }
	for k, v in extra or {} do
		m[k] = v
	end
	moves:set({ [M.CHAT] = m })
end

function M.say(name: string)
	scenario:set(name)
end

function M.plan_fails(how: string)
	plan_answer:set(how)
end

function M.start_fails(how: string?)
	start_answer:set(how or "failed")
end

move_chat.read = function(): any
	return moves:get()
end
move_chat.tell = function(action: string, params: any)
	M.note(`{action}:{params.chat}:{params.device or ""}`)
end
move_chat.call = function(action: string, params: any): any
	if action == "move.plan" then
		M.note(`plan:{params.chat}:{params.to}`)
		local how = plan_answer:peek()
		if how == "slow" then
			return never()
		elseif how ~= "ok" then
			plan_answer:set("ok")
			return answer(false, how)
		end
		return answer(true, M.plan_for(params.chat, params.to))
	elseif action == "move.start" then
		M.note(`start:{params.chat}:{params.to}:{params.folder or "-"}:{if params.confirm_turn_stop then "stop" else "-"}`)
		local how = start_answer:peek()
		if how ~= "ok" then
			start_answer:set("ok")
			return answer(false, if how == "turn" then "turnStops" else "refused")
		end
		M.at("preparing")
		return answer(true, { chat = params.chat, to = params.to, state = "preparing", sent = 0, total = 0, started_at = 1000 })
	elseif action == "move.cancel" then
		M.note(`cancel:{params.chat}`)
		M.at("cancelled")
		return answer(true, true)
	end
	return nil
end

-- The person's devices: here, Studio (takes chats), a laptop that's off, a box with an older Wavex, a phone and an agent's sandbox (never offered).
function M.devices(here_moves: boolean?): { any }
	return {
		{ id = "mac", name = "MacBook Pro", platform = "macos", here = true, online = true, chat_move = here_moves ~= false },
		{ id = "studio", name = "Studio", platform = "macos", here = false, online = true, chat_move = true },
		{ id = "travel", name = "Travel laptop", platform = "windows", here = false, online = false, chat_move = true },
		{ id = "box", name = "devbox", platform = "linux", here = false, online = true },
		{ id = "phone", name = "Phone", platform = "ios", here = false, online = true, chat_move = true },
		{ id = "sbx-1", name = "wavex-sbx", platform = "linux", here = false, online = true, sandbox = true, chat_move = true },
	}
end

return M
