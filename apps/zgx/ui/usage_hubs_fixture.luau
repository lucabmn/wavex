-- The usage page's shell (ui/usage_fixture.luau) with a stand-in for the usage hubs' host actions (account/usage_hubs, target/wavex-tools/hubs/CONTRACT.md): a hub that reads (Codex with a reset in the bank and one account turned off, Claude, Grok, and a provider Wavex reads no limits for), one that refuses its key, or none. Commands switch between them and set how the next call goes; every call is noted in the state `usage_hubs_fixture_calls`, the key only as whether one was sent.

local usage_hubs = require("@account/usage_hubs") :: any
local shell = require("@app/usage_fixture")

-- By the page's own clock: "Read 2 minutes ago", "Resets in 38 minutes".
local NOW = os.time()

local function home(): any
	return {
		id = "hub-home",
		name = "Home hub",
		url = "http://127.0.0.1:8317",
		api = "v8",
		state = "ok",
		fetched = NOW - 120,
		accounts = {
			{
				id = "codex-ada.json",
				hub = "hub-home",
				provider = "codex",
				harness = "codex",
				email = "ada@example.com",
				plan = "Plus",
				disabled = false,
				unsupported = false,
				windows = {
					{ label = "5 hours", used = 1, resets = NOW + 38 * 60 },
					{ label = "Week", used = 0.46, resets = NOW + 3 * 86400 },
				},
				fetched = NOW - 120,
				banked = 2,
				resets = {
					{ id = "credit-1", title = "Full reset", expires = NOW + 6 * 86400 },
					{ id = "credit-2", title = "Full reset", expires = NOW + 19 * 86400 },
				},
				models = { "gpt-6.3-astra", "gpt-6.3-astra-mini", "codex-mini" },
			},
			{
				id = "codex-lab.json",
				hub = "hub-home",
				provider = "codex",
				harness = "codex",
				email = "lab@example.com",
				plan = "Pro",
				disabled = true,
				unsupported = false,
				windows = {},
				models = {},
			},
			{
				id = "claude-ada.json",
				hub = "hub-home",
				provider = "claude",
				harness = "claude-code",
				email = "ada@example.com",
				plan = "Max",
				disabled = false,
				unsupported = false,
				windows = {
					{ label = "Session (5h)", used = 0.31, resets = NOW + 2 * 3600 },
					{ label = "Week", used = 0.57, resets = NOW + 4 * 86400 },
					{ label = "Week (Opus)", used = 0.88, resets = NOW + 4 * 86400 },
				},
				fetched = NOW - 120,
				models = { "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5" },
			},
			{
				id = "grok-team.json",
				hub = "hub-home",
				provider = "grok",
				email = "team@example.com",
				plan = "SuperGrok",
				disabled = false,
				unsupported = false,
				windows = { { label = "Credits", used = 0.22 } },
				fetched = NOW - 120,
				error = nil,
				models = { "grok-5", "grok-5-mini" },
			},
			{
				id = "qwen-ada.json",
				hub = "hub-home",
				provider = "qwen",
				email = "qwen@example.com",
				disabled = false,
				unsupported = true,
				windows = {},
				models = { "qwen4-coder-plus", "qwen4-coder-flash" },
			},
		},
	}
end

local function lab(): any
	return {
		id = "hub-lab",
		name = "Lab hub",
		url = "http://127.0.0.2:8317",
		api = nil,
		state = "failed",
		error = "unauthorized",
		accounts = {},
	}
end

-- The hubs each device has: "" this computer.
local hubs: { [string]: { any } } = { [""] = {} }
-- How the next call goes: answered, refused with a reason, or held unanswered.
local refuse_next: string? = nil
local hold_next = false

local said: { string } = {}
local calls = ui.state("usage_hubs_fixture_calls", "")
local function note(what: string)
	table.insert(said, what)
	calls:set(table.concat(said, ","))
end

-- What a change said of chats, beside the call itself: `chats:{on}:{client key}`, the key as `kept` (none sent), `fetch` (read it again) or `key`.
local function note_chats(p: { [string]: any })
	if p.use_for_chats ~= nil then
		local key = if p.client_key == nil then "kept" elseif p.client_key == "" then "fetch" else "key"
		note(`chats:{p.use_for_chats == true}:{key}`)
	end
end

local function answer(value: any): any
	local refused, hold = refuse_next, hold_next
	refuse_next, hold_next = nil, false
	return {
		after = function(_: any, ok: ((any) -> ())?, bad: ((any) -> ())?)
			if hold then
				return
			end
			ui.after(0, function()
				if refused then
					if bad then
						bad({ message = refused })
					end
				elseif ok then
					ok(value)
				end
			end)
		end,
	}
end

local function find(list: { any }, id: string): (any, number?)
	for i, h in list do
		if h.id == id then
			return h, i
		end
	end
	return nil, nil
end

usage_hubs.call = function(action: string, p: { [string]: any }): any
	local d = p.device or ""
	local list = hubs[d] or {}
	hubs[d] = list
	if action == "usage_hubs.list" then
		note(`list:{d}:{p.force == true}`)
		return answer({ hubs = list })
	elseif action == "usage_hubs.add" then
		note(`add:{d}:{p.name or ""}:{p.url}:{if p.key and p.key ~= "" then "key" else "nokey"}`)
		local h = home()
		h.id = `hub-{#list + 1}`
		h.name = p.name or ""
		h.url = p.url
		h.use_for_chats = p.use_for_chats == true
		note_chats(p)
		if not refuse_next and not hold_next then
			table.insert(list, h)
		end
		return answer(h)
	elseif action == "usage_hubs.update" then
		note(`update:{d}:{p.id}:{p.name or ""}:{p.url or ""}:{if p.key then "key" else "kept"}`)
		note_chats(p)
		local h = find(list, p.id)
		if h and not refuse_next then
			h.name = p.name or h.name
			h.url = p.url or h.url
			if p.use_for_chats ~= nil then
				h.use_for_chats = p.use_for_chats == true
			end
		end
		return answer(h)
	elseif action == "usage_hubs.remove" then
		note(`remove:{d}:{p.id}`)
		local _, i = find(list, p.id)
		if i and not refuse_next then
			table.remove(list, i)
		end
		return answer(true)
	elseif action == "usage_hubs.use_reset" then
		note(`use_reset:{d}:{p.hub}:{p.account}:{p.credit or ""}`)
		local h = find(list, p.hub)
		if h and not refuse_next then
			for _, a in h.accounts do
				if a.id == p.account then
					a.banked = math.max(0, (a.banked or 0) - 1)
					if a.resets and #a.resets > 0 then
						table.remove(a.resets, 1)
					end
					a.windows[1].used = 0
				end
			end
		end
		return answer(h)
	end
	return answer(nil)
end

-- What this computer has, asked again as the page would.
local function publish(list: { any })
	hubs[""] = list
	usage_hubs.list("", true)
end

ui.command { id = "hubs.ok", title = "hubs.ok", run = function()
	publish { home() }
end }
ui.command { id = "hubs.both", title = "hubs.both", run = function()
	publish { home(), lab() }
end }
ui.command { id = "hubs.failed", title = "hubs.failed", run = function()
	publish { lab() }
end }
ui.command { id = "hubs.none", title = "hubs.none", run = function()
	publish {}
end }
-- A hub that was read before and now can't be: what it said stays, and why it can't be read stands over it.
ui.command { id = "hubs.stale", title = "hubs.stale", run = function()
	local h = home()
	h.state = "failed"
	h.error = "unreachable"
	h.fetched = NOW - 2 * 3600
	publish { h }
end }
-- Another device with a hub of its own.
ui.command { id = "hubs.desk", title = "hubs.desk", run = function()
	local h = home()
	h.id = "hub-desk"
	h.name = "Desk hub"
	hubs["desk"] = { h }
end }
for _, reason in { "unreachable", "unauthorized", "not_a_hub", "offline" } do
	ui.command { id = `hubs.refuse_{reason}`, title = `hubs.refuse_{reason}`, run = function()
		refuse_next = reason
	end }
end
-- The engine's own words for a hub that won't take chats, said as they are.
ui.command { id = "hubs.refuse_client_key", title = "hubs.refuse_client_key", run = function()
	refuse_next = "The hub refused the client key."
end }
-- A hub that runs chats.
ui.command { id = "hubs.chats", title = "hubs.chats", run = function()
	local h = home()
	h.use_for_chats = true
	publish { h }
end }
-- The hub's account under Claude Code, as the engine lists it while the hub runs chats; `hubs.chat_accounts_on` has it in use.
for _, on in { false, true } do
	ui.command { id = if on then "hubs.chat_accounts_on" else "hubs.chat_accounts", title = "hubs.chat_accounts", run = function()
		local agents = require("@account/agents") :: any
		local now = agents.now:peek()
		local list = {}
		for _, a in now.list do
			local copy = table.clone(a)
			if a.id == "claude-code" then
				local rows = {}
				for _, row in a.accounts do
					local r = table.clone(row)
					if on then
						r.active = false
					end
					table.insert(rows, r)
				end
				table.insert(rows, {
					id = "hub-claude-code-hub-home",
					email = "CLIProxyAPI · Home hub",
					plan = "",
					key = true,
					active = on,
					switchable = true,
					session = 0,
					week = 0,
					windows = {},
				})
				copy.accounts = rows
			end
			table.insert(list, copy)
		end
		agents.now:set({ state = now.state, list = list, target = now.target })
	end }
end
ui.command { id = "hubs.hold", title = "hubs.hold", run = function()
	hold_next = true
end }
ui.command { id = "hubs.settings", title = "hubs.settings", run = function()
	require("@app/screens/shell/route").settings("providers")
end }

return shell
