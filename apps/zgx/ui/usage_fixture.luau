-- The shell with activity and usage to show, for its tests and pictures: Claude Code with two accounts (one near its weekly limit), Codex at its five-hour limit with resets in the bank, OpenCode's accounts by provider (a key with a credit window, and one the provider couldn't be asked about), two agents and two providers at work today, and a week and a month behind them. Commands switch the report to loading, empty, failed or unavailable.

local agents = require("@account/agents")
local roster = require("@account/roster")
local usage = require("@account/usage")
local shell = require("@app/shell_fixture")

-- Keep this synthetic workday populated when CI runs before office hours.
local day_of_run = os.date("*t") :: any
local NOW = os.time({ year = day_of_run.year, month = day_of_run.month, day = day_of_run.day, hour = 16, min = 15 })
local function midnight(at: number): number
	local d = os.date("*t", at) :: any
	return os.time({ year = d.year, month = d.month, day = d.day, hour = 0 })
end
local TODAY = midnight(NOW)

-- Accounts --------------------------------------------------------------------

local function agent(id: string, name: string, mark: string, accounts: { any }, groups: { any }?): any
	return {
		id = id,
		name = name,
		mark = mark,
		installed = true,
		can_install = true,
		enabled = true,
		version = "1.0.0",
		installing = false,
		login = "idle",
		accounts = accounts,
		groups = groups,
	}
end

local OPENCODE_KEY = {
	id = "oc-anthropic",
	email = "Team key",
	plan = "",
	key = true,
	credit_meter = true,
	provider = "anthropic",
	active = true,
	session = 0.34,
	week = 0,
	windows = { { label = "Credit used", used = 0.34 } },
	fetched = NOW - 120,
}
local OPENCODE_OPENAI = {
	id = "oc-openai",
	email = "ada@example.com",
	plan = "Plus",
	provider = "openai",
	active = false,
	session = 0,
	week = 0,
	windows = {},
	error = "The provider didn't answer (401). Sign in again to see its limits.",
	fetched = NOW - 3600,
}

local LIST: { any } = {
	agent("claude-code", "Claude Code", "claude", {
		{
			id = "cl1",
			email = "ada@example.com",
			plan = "Max",
			active = true,
			session = 0.62,
			week = 0.28,
			session_resets = NOW + 3 * 3600 + 600,
			week_resets = NOW + 4 * 86400,
			windows = {
				{ label = "Session (5h)", used = 0.62, resets = NOW + 3 * 3600 + 600 },
				{ label = "Week", used = 0.28, resets = NOW + 4 * 86400 },
				{ label = "Week (Opus)", used = 0.83, resets = NOW + 4 * 86400 },
			},
			fetched = NOW - 240,
		},
		{
			id = "cl2",
			email = "work@example.com",
			plan = "Pro",
			active = false,
			session = 0.12,
			week = 0.97,
			windows = {
				{ label = "Session (5h)", used = 0.12, resets = NOW + 5 * 3600 },
				{ label = "Week", used = 0.97, resets = NOW + 2 * 86400 + 7200 },
			},
			fetched = NOW - 600,
		},
	}),
	agent("codex", "Codex", "openai", {
		{
			id = "cx1",
			email = "ada@example.com",
			plan = "Pro",
			active = true,
			session = 1,
			week = 0.71,
			windows = {
				{ label = "5 hours", used = 1, resets = NOW + 42 * 60 },
				{ label = "Week", used = 0.71, resets = NOW + 2 * 86400 },
			},
			banked = 2,
			resets = {
				{ id = "r1", title = "Full reset", expires = NOW + 9 * 86400 },
				{ id = "r2", title = "Full reset", expires = NOW + 20 * 86400 },
			},
			fetched = NOW - 60,
		},
	}),
	agent("opencode", "OpenCode", "opencode", { OPENCODE_KEY, OPENCODE_OPENAI }, {
		{ id = "anthropic", name = "Anthropic", accounts = { OPENCODE_KEY } },
		{ id = "openai", name = "OpenAI", accounts = { OPENCODE_OPENAI } },
	}),
	agent("cursor", "Cursor", "cursor", {}),
}

local said = ui.state("usage_fixture_calls", {} :: { string })
local stub_agents = agents :: any
stub_agents.load = function()
	said:push("agents.load")
end
stub_agents.watch_device = function() end
stub_agents.refresh_device = function(key: string)
	said:push(`agents.refresh_device:{key}`)
end
stub_agents.use_reset = function(account: string, credit: string)
	said:push(`agents.use_reset:{account}:{credit}`)
end
agents.now:set({ state = "ready", list = LIST } :: any)

-- The agents whose faces the map shows.
roster.now:set({
	state = "ready",
	agents = {
		{ id = "ada", name = "Ada", role = "Chief of staff", chief = true, homeDeviceId = "mac", mainChatId = "ada-main", createdAt = "2026-01-01T00:00:00Z" },
		{ id = "scout", name = "Scout", role = "Research", homeDeviceId = "mac", mainChatId = "scout-main", createdAt = "2026-01-02T00:00:00Z" },
	},
	groups = {},
} :: any)

-- The report --------------------------------------------------------------------

local seed = 7
local function rand(): number
	seed = (seed * 1103515245 + 12345) % 2147483648
	return seed / 2147483648
end

-- How busy a half hour of the day is, for a lane: work through the day, a lull at noon, a late burst for some.
local function busy(cell: number, lane: number): number
	local hour = (cell - 1) / 2
	local base = if hour >= 9 and hour < 12 then 0.7 elseif hour >= 13 and hour < 18 then 0.85 elseif hour >= 20 and hour < 22 and lane % 2 == 0 then 0.5 else 0
	if base == 0 then
		return 0
	end
	local v = base * (0.3 + rand() * 0.9) - 0.15
	return math.clamp(v, 0, 1)
end

local LANES = {
	{ key = "agent:ada", name = "Ada", kind = "agent", agent = "ada", harness = "claude-code" },
	{ key = "agent:scout", name = "Scout", kind = "agent", agent = "scout", harness = "codex" },
	{ key = "harness:claude-code", name = "Claude Code", kind = "harness", harness = "claude-code" },
	{ key = "harness:codex", name = "Codex", kind = "harness", harness = "codex" },
}

local function the_map(day: string?): any
	local start = TODAY
	if day then
		local y, m, d = string.match(day, "^(%d+)-(%d+)-(%d+)$")
		start = os.time({ year = tonumber(y) :: number, month = tonumber(m) :: number, day = tonumber(d) :: number, hour = 0 })
	end
	local today = start == TODAY
	seed = 11 + math.floor(start / 86400) % 97
	local now_cell = if today then math.floor((NOW - start) / 1800) + 1 else 49
	local lanes = {}
	for i, l in LANES do
		local cells, active, turns = {}, 0, 0
		for c = 1, 48 do
			local ms = 0
			if c < now_cell then
				ms = math.floor(busy(c, i) * 1800 * 1000)
			elseif c == now_cell then
				ms = math.floor(math.min(NOW - (start + (c - 1) * 1800), 1800) * 600)
			end
			cells[c] = ms
			active += ms
			if ms > 0 then
				turns += 1 + math.floor(ms / 400000)
			end
		end
		local lane = table.clone(l) :: any
		lane.cells, lane.active_ms, lane.turns = cells, active, turns
		table.insert(lanes, lane)
	end
	return { day = day or os.date("%Y-%m-%d", TODAY), start = start, now = if today then NOW else nil, lanes = lanes }
end

local PROVIDERS = {
	{ harness = "claude-code", name = "Claude Code", share = 0.58, turns = 0.5 },
	{ harness = "codex", name = "Codex", share = 0.34, turns = 0.35 },
	{ harness = "opencode", name = "OpenCode", share = 0.08, turns = 0.15 },
}

local function full(range: string, day: string?): any
	seed = 3
	local count = if range == "day" then 24 elseif range == "month" then 30 else 7
	local unit = if range == "day" then "hour" else "day"
	local step = if range == "day" then 3600 else 86400
	local first = if range == "day" then TODAY else TODAY - (count - 1) * 86400
	local buckets = {}
	local total_tokens = 0
	for i = 1, count do
		local start = first + (i - 1) * step
		local by = {}
		local scale = if range == "day"
			then (if (i - 1) >= 9 and (i - 1) < 18 and start <= NOW then 180000 else 0)
			else (if os.date("*t", start).wday == 1 or os.date("*t", start).wday == 7 then 400000 else 2600000)
		for _, p in PROVIDERS do
			local tokens = math.floor(scale * p.share * (0.5 + rand()))
			if tokens > 0 then
				table.insert(by, { harness = p.harness, tokens = tokens, input = math.floor(tokens * 0.82), output = math.floor(tokens * 0.18), turns = math.floor(tokens / 40000) + 1, active_ms = tokens * 9 })
				total_tokens += tokens
			end
		end
		table.insert(buckets, { start = start, by = by })
	end
	local providers = {}
	for _, p in PROVIDERS do
		local tokens = math.floor(total_tokens * p.share)
		table.insert(providers, {
			harness = p.harness,
			name = p.name,
			tokens = tokens,
			input = math.floor(tokens * 0.82),
			output = math.floor(tokens * 0.18),
			turns = math.floor(p.turns * 260 * count / 7) + 3,
			active_ms = math.floor(tokens * 9),
			prev_tokens = if p.harness == "opencode" then math.floor(tokens / 14) else math.floor(tokens * (0.7 + rand() * 0.6)),
			prev_turns = 40,
			untracked_turns = if p.harness == "opencode" then 6 else 0,
		})
	end
	local turns, active = 0, 0
	for _, p in providers do
		turns += p.turns
		active += p.active_ms
	end
	local rhythm = {}
	for d = 1, 7 do
		local row = {}
		for h = 1, 24 do
			local hour = h - 1
			local work = d <= 5 and ((hour >= 9 and hour < 12) or (hour >= 13 and hour < 18))
			row[h] = if work then math.floor((0.4 + rand()) * 3600000 * count / 7) elseif d <= 5 and hour >= 20 and hour < 22 then 900000 else 0
		end
		rhythm[d] = row
	end
	local chats = {}
	local TITLES = {
		"Move the billing page to the new API",
		"Fix the flaky login test",
		"Draft the release notes",
		"Read the Q3 report",
		"Tidy the settings page",
		"Port the dock to Windows",
		"Find why sync drops files",
		"Write the onboarding copy",
		"Review the pricing table",
		"Sort the inbox",
	}
	for i, t in TITLES do
		local p = PROVIDERS[((i - 1) % 3) + 1]
		table.insert(chats, {
			chat = `chat-{i}`,
			title = t,
			harness = p.harness,
			model = if p.harness == "claude-code" then "claude-opus-5-5" elseif p.harness == "codex" then "gpt-6.3-astra" else "anthropic/claude-sonnet-5-5",
			agent = if i == 4 then "scout" else nil,
			turns = 40 - i * 3,
			tokens = math.floor(total_tokens / (i + 3)),
			active_ms = (12 - i) * 1500000,
			last = NOW - i * 5400,
		})
	end
	return {
		available = true,
		range = range,
		unit = unit,
		from = first,
		to = NOW,
		generated = NOW,
		tracked_since = if range == "month" then TODAY - 12 * 86400 else nil,
		totals = {
			turns = turns,
			input = math.floor(total_tokens * 0.82),
			output = math.floor(total_tokens * 0.18),
			tokens = total_tokens,
			active_ms = active,
			chats = 23 * count // 7 + 4,
			prev = { turns = math.floor(turns * 0.86), tokens = math.floor(total_tokens * 1.12), active_ms = math.floor(active * 0.9) },
		},
		busiest = { start = TODAY + 14 * 3600, turns = 31, active_ms = 3 * 3600000 + 1200000 },
		longest = { chat = "chat-1", title = TITLES[1], harness = "claude-code", model = "claude-opus-5-5", start = TODAY + 10 * 3600, ms = 47 * 60000 },
		waiting = { chat = "chat-4", title = TITLES[4], start = TODAY + 11 * 3600 + 1200, ms = 18 * 60000 },
		buckets = buckets,
		providers = providers,
		models = {
			{ model = "claude-opus-5-5", harness = "claude-code", tokens = math.floor(total_tokens * 0.41), turns = 120, active_ms = 21000000, prev_tokens = math.floor(total_tokens * 0.3) },
			{ model = "claude-sonnet-5-5", harness = "claude-code", tokens = math.floor(total_tokens * 0.17), turns = 64, active_ms = 9000000, prev_tokens = math.floor(total_tokens * 0.2) },
			{ model = "gpt-6.3-astra", harness = "codex", tokens = math.floor(total_tokens * 0.34), turns = 90, active_ms = 16000000, prev_tokens = math.floor(total_tokens * 0.35) },
			{ model = "anthropic/claude-sonnet-5-5", harness = "opencode", tokens = math.floor(total_tokens * 0.08), turns = 30, active_ms = 3000000, prev_tokens = math.floor(total_tokens * 0.004) },
		},
		accounts = {
			{ harness = "claude-code", account = "cl1", label = "ada@example.com", tokens = math.floor(total_tokens * 0.45), turns = 140, active_ms = 24000000 },
			{ harness = "claude-code", account = "cl2", label = "work@example.com", tokens = math.floor(total_tokens * 0.13), turns = 44, active_ms = 6000000 },
			{ harness = "codex", account = "cx1", label = "ada@example.com", tokens = math.floor(total_tokens * 0.34), turns = 90, active_ms = 16000000 },
			{ harness = "opencode", account = "oc-anthropic", label = "Team key", tokens = math.floor(total_tokens * 0.08), turns = 30, active_ms = 3000000 },
		},
		map = the_map(day),
		rhythm = rhythm,
		chats = chats,
	}
end

local function empty(range: string, day: string?): any
	local r = full(range, day)
	r.totals = { turns = 0, input = 0, output = 0, tokens = 0, active_ms = 0, chats = 0, prev = { turns = 0, tokens = 0, active_ms = 0 } }
	r.busiest, r.longest, r.waiting = nil, nil, nil
	r.providers, r.models, r.accounts, r.chats = {}, {}, {}, {}
	for _, b in r.buckets do
		b.by = {}
	end
	for _, l in r.map.lanes do
		for c = 1, 48 do
			l.cells[c] = 0
		end
		l.active_ms, l.turns = 0, 0
	end
	return r
end

-- What the report answers: `full`, `loading` (never), `empty`, `failed` or `unavailable`.
local answer = ui.state("usage_fixture_answer", "full")
local asked = ui.state("usage_fixture_asked", {} :: { string })
local stub_usage = usage :: any
stub_usage.report = function(range: string, day: string?, device: string?): any
	asked:push(`{range}:{day or ""}:{device or ""}`)
	local how = answer:peek()
	return {
		after = function(_, ok: ((any) -> ())?, bad: ((any) -> ())?)
			if how == "loading" then
				return
			end
			ui.after(0, function()
				if how == "failed" then
					if bad then
						bad({ message = "The engine closed the connection." })
					end
				elseif ok then
					if how == "unavailable" then
						ok({ available = false, reason = "device_offline" })
					elseif how == "empty" then
						ok(empty(range, day))
					else
						local result = full(range, day);
						(result :: any).importing = how == "importing"
						if how == "tick" then
							result.map.now += 60
							result.generated += 60
							result.to += 60
						end
						ok(result)
					end
				end
			end)
		end,
	}
end

local function variant(how: string)
	answer:set(how)
	local model = require("@app/screens/usage/model")
	if how == "loading" then
		-- The first load: nothing shown yet.
		model.report:set(nil)
	end
	model.load()
end
ui.command { id = "usage.open", title = "usage.open", run = function()
	require("@app/screens/shell/route").usage()
end }
for _, how in { "full", "tick", "importing", "loading", "empty", "failed", "unavailable" } do
	ui.command { id = `usage.{how}`, title = `usage.{how}`, run = function()
		variant(how)
	end }
end
-- No accounts at all: the plan limits say so and point to the providers.
ui.command { id = "usage.no_accounts", title = "usage.no_accounts", run = function()
	agents.now:set({ state = "ready", list = { agent("cursor", "Cursor", "cursor", {}) } } :: any)
end }

return shell
