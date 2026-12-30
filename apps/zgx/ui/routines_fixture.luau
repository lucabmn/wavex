-- An agent's routines with GitHub triggers and their history, made-up data only.
-- Commands: `routines.new_github`, `routines.edit_trigger`, `routines.history`,
-- `routines.history_empty`, `routines.old_device`, `theme_light`. State
-- `routines_fixture.check` picks what the check of a trigger answers (ok, none,
-- noAccess, notFound, noGh, signedOut, failed); `routines_fixture.width` narrows.
-- Every write is only heard (`routines_fixture.heard`); nothing reaches an engine.

local ds = require("@ds")
ds.setup()
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local routines_api = require("@account/routines")
local routines = require("@app/screens/agents/routines")

local NOW = os.time()

local heard = ui.state("routines_fixture.heard", {} :: { string })
local check = ui.state("routines_fixture.check", "ok")
local width = ui.state("routines_fixture.width", 0)
local saved = ui.state("routines_fixture.saved", nil :: any)

local function hear(what: string)
	heard:push(what)
end

-- A promise that settles at once.
local function settled(value: any, err: any?): any
	return {
		after = function(_self: any, done: ((any) -> ())?, failed: ((any) -> ())?)
			if err ~= nil then
				if failed then
					failed(err)
				end
			elseif done then
				done(value)
			end
		end,
	}
end

local function devices(v2: boolean)
	local now = table.clone(sessions.now:peek()) :: any
	now.devices = {
		{ id = "studio", name = "Studio", platform = "macos", here = true, online = true, routines = true, routines_v2 = v2, environment = v2 },
	}
	sessions.now:set(now)
end
devices(true)
roster.now:set({
	state = "ready",
	agents = {
		{ id = "mira", name = "Mira", role = "Maintainer", homeDeviceId = "studio", mainChatId = "mira-main", createdAt = "2026-01-01T00:00:00Z" },
	},
	groups = {},
} :: any)

local TRIAGE = {
	id = "r-triage",
	agentId = "mira",
	title = "Triage new pull requests",
	prompt = "Read the pull request, label it and say what it needs.",
	target = "task",
	enabled = true,
	schedule = { kind = "every", minutes = 5 },
	trigger = { kind = "github", repo = "example/atlas", events = { "prOpened", "prReady" }, branch = "main", from = "collaborators" },
	maxRunsPerDay = 20,
	overlap = "skip",
}
local ROUTINES: { any } = {
	TRIAGE,
	{
		id = "r-issues",
		agentId = "mira",
		title = "Answer new issues",
		prompt = "Reply with what is needed to reproduce it.",
		target = "task",
		enabled = true,
		schedule = { kind = "every", minutes = 10 },
		trigger = { kind = "github", repo = "example/atlas", events = { "issueOpened", "issueLabeled" }, labels = { "bug" }, from = "anyone" },
		maxRunsPerDay = 10,
		overlap = "queue",
	},
	{ id = "r-brief", agentId = "mira", title = "Morning brief", prompt = "Sum up the night.", target = "main", enabled = true, next = NOW + 3600, schedule = { kind = "daily", hour = 9, minute = 0, weekdays = { 1, 2, 3, 4, 5 } } },
}
local function publish()
	roster.routines:set({ agent = "mira", state = "ready", routines = ROUTINES } :: any)
end
publish()
-- The page asks the host to follow Mira's routines, which says "loading" with no engine: they are put back after.
ui.after(30, publish)

local RUNS: { any } = {
	{ id = "u1", routineId = "r-triage", at = NOW - 120, cause = "github", event = { kind = "prOpened", title = "Sync settings across devices", url = "https://github.com/example/atlas/pull/42", count = 1 }, status = "running", chatId = "t-42" },
	{ id = "u2", routineId = "r-triage", at = NOW - 3600, endedAt = NOW - 3400, cause = "github", event = { kind = "prReady", title = "Faster cold start on Windows", url = "https://github.com/example/atlas/pull/40", count = 3 }, status = "done", chatId = "t-40" },
	{ id = "u3", routineId = "r-triage", at = NOW - 5400, cause = "github", event = { kind = "prOpened", count = 4 }, status = "skipped", reason = "cap" },
	{ id = "u4", routineId = "r-triage", at = NOW - 7200, endedAt = NOW - 7150, cause = "manual", status = "failed", error = "The agent stopped: out of credits", chatId = "t-39" },
	{ id = "u5", routineId = "r-triage", at = NOW - 9000, cause = "github", event = { kind = "prOpened", count = 1 }, status = "skipped", reason = "overlap" },
	{ id = "u6", routineId = "r-triage", at = NOW - 86400, endedAt = NOW - 86000, cause = "github", event = { kind = "prMerged", title = "Fix the login loop after a token expires", url = "https://github.com/example/atlas/pull/39", count = 1 }, status = "done", chatId = "t-38" },
}
local runs_shown = ui.state("routines_fixture.runs", "full")

local CHECKS: { [string]: any } = {
	ok = { ok = true, recent = 4 },
	none = { ok = true, recent = 0 },
	noAccess = { ok = false, problem = "noAccess" },
	notFound = { ok = false, problem = "notFound" },
	noGh = { ok = false, problem = "noGh" },
	signedOut = { ok = false, problem = "signedOut" },
}

;(roster :: any).save_routine = function(r: any): any
	saved:set(r)
	hear(`save:{r.title}`)
	return settled(r)
end
;(routines_api :: any).check_trigger = function(t: any): any
	hear(`check:{t.repo}:{table.concat(t.events, ",")}:{t.from}`)
	local which = check:peek()
	if which == "failed" then
		return settled(nil, { message = "HTTP 502 from GitHub" })
	end
	return settled(CHECKS[which] or CHECKS.ok)
end
;(routines_api :: any).watch_runs = function(routine: string, agent: string, stop: boolean?)
	hear(if stop then `unwatch:{routine}` else `watch:{routine}:{agent}`)
	if not stop then
		routines_api.runs_now:set({ routine = routine, state = "ready", runs = if runs_shown:peek() == "empty" then {} else RUNS } :: any)
	end
end
-- Opening a run's chat or its event is only heard.
;(require("@app/screens/shell/route") :: any).open_session = function(id: string)
	hear(`open_chat:{id}`)
end
;(require("@ds/links") :: any).open = function(url: string)
	hear(`open_link:{url}`)
end
;(routines_api :: any).older = function(routine: string): any
	hear(`older:{routine}`)
	return settled({})
end

ui.command { id = "theme_light", title = "Light", run = function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-light")
end }
ui.command { id = "routines.new_github", title = "New routine started by GitHub", run = function()
	-- A draft without an id: the dialog opens as "new", already started by GitHub.
	routines.open("mira", {
		title = "Triage new pull requests",
		prompt = "Read the pull request, label it and say what it needs.",
		target = "task",
		enabled = true,
		schedule = { kind = "every", minutes = 5 },
		trigger = { kind = "github", repo = "example/atlas", events = { "prOpened" }, from = "collaborators" },
	} :: any)
end }
ui.command { id = "routines.edit_trigger", title = "Edit the triage routine", run = function()
	routines.open("mira", TRIAGE :: any)
end }
ui.command { id = "routines.edit_anyone", title = "Edit the issues routine", run = function()
	routines.open("mira", ROUTINES[2] :: any)
end }
ui.command { id = "routines.history", title = "History", run = function()
	runs_shown:set("full")
	routines.open_history(TRIAGE :: any)
end }
ui.command { id = "routines.history_empty", title = "History, none yet", run = function()
	runs_shown:set("empty")
	routines.open_history(ROUTINES[3] :: any)
end }
ui.command { id = "routines.old_device", title = "A computer without GitHub triggers", run = function()
	devices(false)
end }

return ui.presence(function(): string
	return tostring(width:get())
end, function(): Node
	local w = width:peek()
	return ui.column {
		id = "root",
		w_full = true,
		h_full = true,
		items = "center",
		bg = "$wavex.window",
		ui.column {
			w = if w > 0 then ui.raw(w, "a narrow window's page") else nil,
			w_full = w == 0,
			h_full = true,
			max_w = ui.raw(760, "the agent page's column"),
			px = "$space.6",
			py = "$space.6",
			gap = "$space.4",
			ds.Text { "Routines", style = "title", heading = 1 },
			routines.Section { agent = "mira" },
			routines.Dialogs(),
		},
	}
end, { w_full = true, h_full = true })
