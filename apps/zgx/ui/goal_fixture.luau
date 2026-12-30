-- A chat with a goal (screens/chat/goal): the dialog, the line over the composer in every state, and the transcript's line where the engine went on by itself; on a stand-in for the `goal.*` host actions. Names and words are made up.
-- `goal.at.<state>` puts the goal in that state (`paused_question` for one paused by a question); `goal.none` clears it; `goal.open` / `goal.open_edit` open the dialog; `goal.set_fails` refuses the next set; `goal.old` makes the chat's device one without goals; `goal.crowded` stands the limit card over it too; `goal.long` a goal of many words; `goal.entries` notes the plus menu's entries in `goal_entries`. Every call is noted in `goal_calls`.

ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local Composer = require("@ds/composer")
local T = require("@ds/transcript")
local goals = require("@account/goals") :: any
local goal = require("@app/screens/chat/goal")
local seams = require("@app/screens/chat/seams")

local CHAT = "c1"
local NOW = 1798797600000

local said: { string } = {}
local calls = ui.state("goal_calls", "")
local function note(what: string)
	table.insert(said, what)
	calls:set(table.concat(said, ","))
end

local all = ui.state("goal_fixture_goals", {} :: { [string]: any })
local has_goals = ui.state("goal_fixture_has_goals", true)
local refuse_next = false
local crowded = ui.state("goal_fixture_crowded", false)

goals.devices = function(): { any }
	return { { id = "desk", name = "Desk", platform = "macos", here = true, online = true, goals = has_goals:get() } }
end
goals.read = function(): any
	return all:get()
end
goals.tell = function(action: string, params: any)
	note(`{action}:{params.chat}`)
end

local function base(state: string, extra: { [string]: any }?): any
	local g: any = {
		chat = CHAT,
		goal = {
			text = "The import tests pass on the sample data",
			check = { command = "npm test -- import", timeout_seconds = 600 },
			budget = { turns = 10 },
			helpers = 0,
		},
		state = state,
		spent = { turns = 3, minutes = 14 },
		helpers_running = 0,
		note = "Two date fields still parse in the wrong time zone.",
		last_check = { ok = false, exit_code = 1, tail = "FAIL import/dates.test.ts\n  2 failed, 31 passed", at = NOW },
		started_at = NOW - 14 * 60000,
	}
	for k, v in extra or {} do
		g[k] = v
	end
	return g
end

local function say(g: any?)
	all:set(if g then { [CHAT] = g } else {})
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

goals.call = function(action: string, params: any): any
	if action == "goal.set" then
		note(`set:{params.chat}:{params.text}:{params.command or "-"}:{params.turns or "-"}:{params.minutes or "-"}:{params.usd or "-"}:{params.helpers or "-"}`)
		if refuse_next then
			refuse_next = false
			return answer(false, "refused")
		end
		local g = base("working", { spent = { turns = 0, minutes = 0 }, note = nil, last_check = nil })
		g.goal = {
			text = params.text,
			check = if params.command then { command = params.command } else nil,
			budget = { turns = params.turns or 10, minutes = params.minutes, usd = params.usd },
			helpers = params.helpers or 0,
		}
		say(g)
		return answer(true, true)
	elseif action == "goal.control" then
		note(`control:{params.chat}:{params.action}:{params.turns or "-"}`)
		local g = all:peek()[CHAT]
		if params.action == "clear" or not g then
			say(nil)
		else
			g = table.clone(g)
			if params.action == "pause" then
				g.state = "paused"
				g.paused_by = "person"
			else
				g.state = "working"
				g.paused_by = nil
				if params.turns then
					g.goal = table.clone(g.goal)
					g.goal.budget = { turns = params.turns }
				end
			end
			say(g)
		end
		return answer(true, true)
	end
	return nil
end

local function command(id: string, run: () -> ())
	ui.command { id = `goal.{id}`, title = `goal.{id}`, run = run }
end
for _, s in { "working", "checking", "paused", "done", "blocked", "outOfBudget" } do
	command(`at.{s}`, function()
		local extra: any = {}
		if s == "outOfBudget" then
			extra.spent = { turns = 10, minutes = 52, usd = 3.4 }
			extra.goal = table.clone(base(s).goal)
		elseif s == "done" then
			extra.spent = { turns = 6, minutes = 31 }
			extra.last_check = { ok = true, exit_code = 0, tail = "33 passed", at = NOW }
			extra.note = "All 33 import tests pass."
		elseif s == "blocked" then
			extra.note = "The sample file is missing from the folder; I can't go on without it."
		elseif s == "paused" then
			extra.paused_by = "person"
		end
		say(base(s, extra))
	end)
end
command("at.paused_question", function()
	say(base("paused", { paused_by = "question" }))
end)
command("at.helpers", function()
	say(base("working", { helpers_running = 2, spent = { turns = 4, minutes = 20, usd = 1.25 }, goal = { text = "The import tests pass on the sample data", budget = { turns = 10 }, helpers = 2 } }))
end)
command("long", function()
	say(base("working", { goal = { text = "Every page of the import wizard works with the keyboard alone, reads well with a screen reader, and keeps the person's input when they go back a step", budget = { turns = 20 }, helpers = 0 } }))
end)
command("none", function()
	say(nil)
end)
command("open", function()
	goal.open(CHAT, "desk")
end)
command("open_edit", function()
	say(base("working"))
	goal.open(CHAT, "desk")
end)
command("set_fails", function()
	refuse_next = true
end)
command("old", function()
	has_goals:set(false)
end)
command("crowded", function()
	crowded:set(true)
end)
command("entries", function()
	local out = {}
	for _, e in goal.entries(CHAT, "desk") do
		table.insert(out, e.label)
	end
	for _, e in goal.palette(CHAT, "desk") do
		table.insert(out, e.label)
	end
	ui.state("goal_entries", ""):set(table.concat(out, "|"))
end)
ui.command { id = "theme_light", title = "Light", run = function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-light")
end }

local HARNESSES: { ds.Harness } = { { id = "claude-code", label = "Claude Code", mark = "claude" } }
local MODELS: { ds.Model } = { { value = "claude-opus-5-5", label = "Claude Opus 5.5", harness = "claude-code" } }

local function line(id: string, role: string, words: string): any
	return { id = id, role = role, text = words, copy = words, blocks = if role == "assistant" then { { id = `{id}:t`, kind = "text", text = words } } else nil }
end

local messages = ui.state("goal_messages", {
	line("u1", "user", "Make the import tests pass on the sample data."),
	line("a1", "assistant", "Three of the date tests fail; I'm fixing the parser first."),
	{ id = "goal:2", role = "switch", text = "Goal: the import tests pass on the sample data. Last check failed (exit 1). 8 turns left.", to = "2/10" },
	line("a2", "assistant", "The parser is fixed; two time-zone cases are left."),
	{ id = "goal:3", role = "switch", text = "", to = "3/10" },
	line("a3", "assistant", "Looking at how the sample data writes its offsets."),
} :: { any })

-- The transcript keeps state of its own: it is built in a component.
return ui.component(function(): Node
	return ui.column {
		id = "page",
		w_full = true,
		h_full = true,
		bg = "$wavex.window",
		items = "center",
		px = "$space.8",
		pb = "$space.2",
		goal.Dialog(),
		ui.column {
			w_full = true,
			max_w = 760,
			h_full = true,
			ui.column {
				w_full = true,
				grow = 1,
				min_h = 0,
				T.Transcript { messages = messages, seam = seams.of },
			},
			ui.column {
				w_full = true,
				ui.show(function(): boolean
					return crowded:get()
				end, function(): Node
					return ui.column {
						w_full = true,
						pb = "$space.2",
						ui.column {
							id = "fixture-limit-card",
							w_full = true,
							px = "$space.4",
							py = "$space.3",
							rounded = "$wavex.composer.radius",
							border = 1,
							border_color = "$wavex.composer.edge",
							bg = "$wavex.composer.solid",
							ds.Text { "Work is at its limit", style = "body" },
						},
					}
				end),
				goal.Line {
					chat = function(): string?
						return CHAT
					end,
					device = function(): string?
						return "desk"
					end,
					crowded = function(): boolean
						return crowded:get()
					end,
				},
				ds.Composer {
					value = ui.state("goal_fixture_draft", ""),
					model = ui.state("goal_fixture_model", "claude-opus-5-5" :: string?),
					effort = ui.state("goal_fixture_effort", "high" :: string?),
					harnesses = HARNESSES,
					models = MODELS,
					notice = ui.state("goal_fixture_notice", nil :: Composer.Notice?),
				},
			},
		},
		ds.toast.Host {},
	}
end)({})
