-- The office's cards with short and long names, for the stage's tests and its pictures: every status once, with names of 5, 12 and 24 characters, on the stage (a length at a time) and in the list (all at once). Beside them, each name at its own width, for a test to measure what a card shows of it.

ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local Office = require("@ds/office")
local Status = require("@ds/status")

local KINDS: { Status.Kind } = { "working", "connecting", "waiting", "input", "approval", "plan", "done", "failed", "limited", "woke", "idle", "asleep", "offline" }
local WORDS = { "Scout", "Aster", "Birch", "Cedar", "Delta", "Ember", "Fable", "Grove", "Haven", "Ivory", "Jolly", "Karma", "Lunar" }
-- 5, 12 and 24 characters.
local function named(word: string, len: number): string
	return if len == 5 then word elseif len == 12 then `{word} Carver` else `{word} Montgomery-Shields`
end
-- On the stage each pod has someone at work, so every pod shows its card, and one at rest at most, so everyone has a full row (two at rest would share a line).
local PODS: { [Status.Kind]: string } = {
	working = "g1",
	connecting = "g1",
	done = "g1",
	input = "g2",
	approval = "g2",
	woke = "g2",
	plan = "g3",
	failed = "g3",
	idle = "g3",
	limited = "g4",
	asleep = "g4",
	waiting = "g5",
	offline = "g5",
}
local GROUPS: { Office.Group } = {
	{ id = "g1", name = "Core team", hue = "blue" },
	{ id = "g2", name = "Support", hue = "teal" },
	{ id = "g3", name = "Growth", hue = "amber" },
	{ id = "g4", name = "Finance", hue = "violet" },
	{ id = "g5", name = "Legal", hue = "rose" },
}

local function person(i: number, kind: Status.Kind, len: number): Office.Person
	local word = WORDS[i]
	return {
		id = `{word}-{len}`,
		name = named(word, len),
		group = PODS[kind],
		status = kind,
		-- The row says its status by its kind, for a test to name it.
		words = kind,
		line = "Research",
		task = "Read the Q3 report",
		progress = 0.4,
		call = "ready",
	}
end

-- Roles short and long beside tasks short and long, most rows with someone they work with: for the role's line and the task's. Iris's short task leaves her partner its words; Theo's and Dana's long ones keep only the partner's picture; Kai works alone.
local ROLES: { Office.Person } = {
	{ id = "maya", name = "Maya", group = "g2", status = "working", words = "working", line = "Chief of staff", task = "Plan the week", progress = 0.5 },
	{ id = "iris", name = "Iris", group = "g1", status = "working", words = "working", line = "Customer support", task = "Reply to Ana", progress = 0.3 },
	{ id = "theo", name = "Theo", group = "g1", status = "working", words = "working", line = "Backend engineer", task = "Fix the flaky upload test on the build machine before Friday", progress = 0.6 },
	{ id = "dana", name = "Dana", group = "g1", status = "working", words = "working", line = "Head of developer relations", task = "Write the launch post for the new public API and its guides", progress = 0.2 },
	{ id = "kai", name = "Kai", group = "g1", status = "working", words = "working", line = "Customer support", task = "Answer every open ticket about refunds from last week", progress = 0.8 },
}
local ROLE_LINKS: { Office.Link } = {
	{ from = "maya", to = "iris", n = 1 },
	{ from = "maya", to = "theo", n = 2 },
	{ from = "iris", to = "dana", n = 1 },
}

local form = ui.state("names_form", "stage5")
local people = ui.computed(function(): { Office.Person }
	local out: { Office.Person } = {}
	local f = form:get()
	if f == "roles" then
		return ROLES
	end
	local lens = if f == "grid" then { 5, 12, 24 } elseif f == "stage12" then { 12 } elseif f == "stage24" then { 24 } else { 5 }
	for _, len in lens do
		for i, kind in KINDS do
			table.insert(out, person(i, kind, len))
		end
	end
	return out
end)

for _, f in { "stage5", "stage12", "stage24", "grid", "roles" } do
	ui.command {
		id = `names.{f}`,
		title = `names.{f}`,
		run = function()
			form:set(f)
		end,
	}
end
ui.command { id = "theme_dark", title = "Dark", run = function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-dark")
end }
ui.command { id = "theme_light", title = "Light", run = function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-light")
end }

-- Each name at its own width, out of sight.
local probes: { Node } = {}
for _, word in WORDS do
	for _, len in { 5, 12, 24 } do
		table.insert(probes, ui.text {
			named(word, len),
			id = `probe-{word}-{len}`,
			literal = true,
			text_size = "$font.size.sm",
			line_height = 18,
			weight = "$font.weight.semibold",
		})
	end
end
-- Each role and each task at its own width, as a row sets them.
for _, p in ROLES do
	table.insert(probes, ui.text { p.line, id = `probe-role-{p.id}`, literal = true, text_size = ui.raw(11, "a card row's role, as it sets it"), line_height = 12 })
	table.insert(probes, ui.text { p.task, id = `probe-task-{p.id}`, literal = true, text_size = ui.raw(11.5, "a card row's task, as it sets it"), line_height = 14 })
end

return ui.div {
	w_full = true,
	h_full = true,
	relative = true,
	bg = "$surface.base",
	ui.div {
		absolute = true,
		left = -4000,
		top = 0,
		aria_hidden = true,
		ui.column { items = "start", table.unpack(probes) },
	},
	Office.Office {
		id = "names-office",
		people = function(): { Office.Person }
			return people:get()
		end,
		groups = function(): { Office.Group }
			return GROUPS
		end,
		on_open = function(_id: string) end,
		on_call = function(_id: string) end,
		links = function(): { Office.Link }
			return if form:get() == "roles" then ROLE_LINKS else {}
		end,
	},
}
