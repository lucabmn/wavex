-- A stand-in for the `compare.*` host actions (account/compare, src/compare.rs) for ui/compare_fixture.luau and ui/compare_pick_fixture.luau: models, words and numbers are made up.
-- `M.say(name)` sets how the comparison stands (see STATES); every call is noted in the state `compare_calls`.

local compare = require("@account/compare") :: any

local M = {}

M.ID = "cmp1"

local said: { string } = {}
local calls = ui.state("compare_calls", "")
function M.note(what: string)
	table.insert(said, what)
	calls:set(table.concat(said, ","))
end

local watched = ui.state("compare_stub_watched", {} :: { [string]: any })
local listed = ui.state("compare_stub_listed", {} :: { any })
local fail_next = ui.state("compare_stub_fail", "")

M.HARNESSES = {
	{ id = "claude-code", label = "Claude Code", mark = "claude" },
	{ id = "codex", label = "Codex", mark = "openai" },
	{ id = "cursor", label = "Cursor", mark = "cursor" },
}
M.MODELS = {
	{ value = "claude-code/opus", label = "Claude Opus 5.5", harness = "claude-code" },
	{ value = "claude-code/sonnet", label = "Claude Sonnet 5.6", harness = "claude-code" },
	{ value = "codex/gpt-6", label = "GPT 6.3", harness = "codex" },
	{ value = "codex/gpt-6-mini", label = "GPT 6.3 mini", harness = "codex" },
	{ value = "cursor/composer", label = "Composer 2", harness = "cursor" },
}

local function entry(chat: string, harness: string, model: string, extra: { [string]: any }?): any
	local e: any = { chat = chat, harness = harness, model = model, state = "done", added = 0, removed = 0, files = 0, minutes = 0 }
	for k, v in extra or {} do
		e[k] = v
	end
	return e
end

-- The comparison, by how it stands.
local function base(): any
	return {
		id = M.ID,
		space = "atlas",
		title = "Make the date helpers pass the slow suite",
		prompt = "Make the date helpers pass the slow suite",
		base = "a1b2c3d",
		created_at = 1798797600000,
		state = "ready",
		entries = {
			entry("c1", "claude-code", "opus", { added = 42, removed = 7, files = 3, minutes = 6.4, usd = 0.84, summary = "Both failures came from the time zone helper reading the local zone. It now takes the zone it is given, and the slow suite passes." }),
			entry("c2", "codex", "gpt-6", { added = 118, removed = 31, files = 6, minutes = 9.2, summary = "Rewrote the date helpers around one parse step and added tests for the two failing cases. The slow suite passes." }),
			entry("c3", "cursor", "composer", { added = 12, removed = 2, files = 1, minutes = 3.1, usd = 0.21, summary = "Pinned the test clock to UTC. The suite passes, but the helper still reads the local zone." }),
		},
		picked = nil,
		verdict = nil,
	}
end

local STATES: { [string]: (any) -> () } = {
	ready = function(_c) end,
	running = function(c)
		c.state = "running"
		c.entries[1].state = "working"
		c.entries[1].summary = nil
		c.entries[2].state = "needsYou"
		c.entries[2].summary = "Should the helpers keep the old names for a release?"
		c.entries[3].state = "starting"
		c.entries[3].added, c.entries[3].removed, c.entries[3].files, c.entries[3].minutes, c.entries[3].summary = 0, 0, 0, 0, nil
	end,
	failed_one = function(c)
		c.entries[3].state = "failed"
		c.entries[3].error = "Its copy of the project couldn't be made: the disk is full."
		c.entries[3].summary = nil
	end,
	verdict_running = function(c)
		c.verdict = { state = "running", harness = "codex", model = "gpt-6", reasons = {} }
	end,
	verdict_done = function(c)
		c.verdict = {
			state = "done",
			harness = "codex",
			model = "gpt-6",
			best = "c1",
			reasons = {
				{ chat = "c1", good = "Fixes the cause in one place, with a small change.", bad = nil },
				{ chat = "c2", good = "Adds tests for both cases.", bad = "Renames more than the task needs." },
				{ chat = "c3", good = nil, bad = "Hides the bug in the tests instead of fixing it." },
			},
		}
	end,
	verdict_failed = function(c)
		c.verdict = { state = "failed", harness = "codex", model = "gpt-6", reasons = {}, error = "The reviewer's account is at its limit." }
	end,
	picked = function(c)
		c.state = "picked"
		c.picked = "c1"
	end,
	two = function(c)
		table.remove(c.entries, 3)
	end,
	four = function(c)
		table.insert(c.entries, entry("c4", "claude-code", "sonnet", { added = 30, removed = 9, files = 2, minutes = 4.8, summary = "Fixed the zone helper and one caller." }))
	end,
}
M.STATES = STATES

-- Puts the comparison in the states named, in order; "none" takes it away.
function M.say(...: string)
	local c = base()
	for _, name in { ... } do
		if name == "none" then
			listed:set({})
			watched:set({})
			return
		end
		local f = STATES[name]
		if f then
			f(c)
		end
	end
	listed:set({ c })
	if watched:peek()[M.ID] ~= nil then
		watched:set({ [M.ID] = c })
	end
	M.current = c
end

function M.fail(action: string)
	fail_next:set(action)
end

-- Each entry's changes as the engine sends them (CheckoutDiff in the script's words): the patch, and every file with its state and counts.
local PATCHES: { [string]: string } = {
	c1 = table.concat({
		"diff --git a/src/dates/zone.ts b/src/dates/zone.ts",
		"index 1111111..2222222 100644",
		"--- a/src/dates/zone.ts",
		"+++ b/src/dates/zone.ts",
		"@@ -1,6 +1,7 @@",
		" export function toZone(at: Date, zone?: string): Date {",
		"-  const tz = Intl.DateTimeFormat().resolvedOptions().timeZone",
		"+  // The zone given, never the machine's own.",
		"+  const tz = zone ?? 'UTC'",
		"   return shift(at, tz)",
		" }",
		"diff --git a/test/dates.slow.test.ts b/test/dates.slow.test.ts",
		"new file mode 100644",
		"--- /dev/null",
		"+++ b/test/dates.slow.test.ts",
		"@@ -0,0 +1,3 @@",
		"+test('keeps the zone it is given', () => {",
		"+  expect(toZone(at, 'Europe/Berlin')).toEqual(berlin)",
		"+})",
	}, "\n"),
	c2 = table.concat({
		"diff --git a/src/dates/parse.ts b/src/dates/parse.ts",
		"--- a/src/dates/parse.ts",
		"+++ b/src/dates/parse.ts",
		"@@ -3,4 +3,4 @@",
		"-export const parse = (s: string) => new Date(s)",
		"+export const parse = (s: string, zone = 'UTC') => fromIso(s, zone)",
	}, "\n"),
	c3 = "",
}
local FILES: { [string]: { any } } = {
	c1 = {
		{ path = "src/dates/zone.ts", status = "modified", added = 2, removed = 1, binary = false },
		{ path = "test/dates.slow.test.ts", status = "added", added = 3, removed = 0, binary = false },
		{ path = "docs/zones.png", status = "added", added = 0, removed = 0, binary = true },
	},
	c2 = {
		{ path = "src/dates/parse.ts", old_path = "src/dates/read.ts", status = "renamed", added = 1, removed = 1, binary = false },
	},
	c3 = {},
}
-- Whether the engine cuts the next patches short.
local cut = false
function M.cut(on: boolean)
	cut = on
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

local function failing(action: string): boolean
	if fail_next:peek() == action then
		fail_next:set("")
		return true
	end
	return false
end

compare.read = function(): any
	return watched:get()
end
compare.tell = function(action: string, params: any)
	M.note(`{action}:{params.id}`)
	if action == "compare.watch" then
		local c = listed:peek()[1]
		if c and c.id == params.id then
			watched:set({ [c.id] = c })
		end
	end
end
compare.call = function(action: string, params: any): any
	if action == "compare.list" then
		M.note("list")
		return answer(true, listed:peek())
	elseif action == "compare.start" then
		local models: { string } = {}
		for _, e in params.entries or {} do
			table.insert(models, `{e.harness}/{e.model}`)
		end
		M.note(`start:{params.space}:{table.concat(models, "+")}:{params.prompt}`)
		M.note(`access:{params.access or "-"}`)
		if failing("start") then
			return answer(false, "refused")
		end
		M.say("running")
		return answer(true, { id = M.ID })
	elseif action == "compare.diff" then
		M.note(`diff:{params.chat}`)
		if failing("diff") then
			return answer(false, "unreachable")
		end
		local files = FILES[params.chat] or {}
		local added, removed = 0, 0
		for _, f in files do
			added += f.added
			removed += f.removed
		end
		return answer(true, { patch = PATCHES[params.chat] or "", files = files, added = added, removed = removed, truncated = cut })
	elseif action == "compare.judge" then
		M.note(`judge:{params.harness}/{params.model}`)
		if failing("judge") then
			return answer(false, "refused")
		end
		local c = table.clone(listed:peek()[1])
		c.verdict = { state = "running", harness = params.harness, model = params.model, reasons = {} }
		listed:set({ c })
		watched:set({ [c.id] = c })
		return answer(true, true)
	elseif action == "compare.pick" then
		M.note(`pick:{params.chat}:{params.others}`)
		if failing("pick") then
			return answer(false, "refused")
		end
		local c = table.clone(listed:peek()[1])
		c.state, c.picked = "picked", params.chat
		listed:set({ c })
		watched:set({ [c.id] = c })
		return answer(true, true)
	end
	return nil
end

-- The person's devices: this one compares, Studio's Wavex doesn't yet.
function M.devices(here_compares: boolean?): { any }
	return {
		{ id = "mac", name = "MacBook Pro", platform = "macos", here = true, online = true, compare = here_compares ~= false },
		{ id = "studio", name = "Studio", platform = "macos", here = false, online = true },
	}
end

return M
