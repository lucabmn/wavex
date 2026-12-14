-- The shell with an office in it, for the stage's tests: a chief, two groups and an agent in none, then what happens to them. The stage's arithmetic (where everyone sits, how the camera moves, what is new between two moments) is run here too, and what it got wrong is kept for a test to read.

local roster = require("@account/roster")
local sessions = require("@account/sessions")
local route = require("@app/screens/shell/route")
local Plan = require("@ds/office_plan")
local State = require("@ds/agent_state")
local shell = require("@app/shell_fixture")

local NOW = os.time()

local GROUPS: { any } = {
	{ id = "lab", name = "Lab", hue = "violet", orderKey = "a" },
	{ id = "desk", name = "Front desk", hue = "teal", orderKey = "b" },
}
local AGENTS: { any } = {
	{ id = "boss", name = "Boss", role = "Chief of staff", chief = true, groupId = "lab", homeDeviceId = "mac", mainChatId = "boss-main", createdAt = "2026-01-01T00:00:00Z" },
	{ id = "ivy", name = "Ivy", role = "Research", groupId = "lab", homeDeviceId = "mac", mainChatId = "ivy-main", createdAt = "2026-01-02T00:00:00Z" },
	{ id = "kai", name = "Kai", role = "Experiments", groupId = "lab", homeDeviceId = "mac", mainChatId = "kai-main", createdAt = "2026-01-03T00:00:00Z" },
	{ id = "remy", name = "Remy", role = "Mail", groupId = "desk", homeDeviceId = "mac", mainChatId = "remy-main", createdAt = "2026-01-04T00:00:00Z" },
	{ id = "sol", name = "Sol", role = "Odd jobs", homeDeviceId = "mac", mainChatId = "sol-main", createdAt = "2026-01-05T00:00:00Z" },
}
local function main_chat(id: string, name: string): any
	return { id = `{id}-main`, title = name, device = "mac", agent_id = id, updated = NOW - 500, created = NOW - 9000 }
end
local CHATS: { any } = {
	main_chat("boss", "Boss"),
	main_chat("ivy", "Ivy"),
	main_chat("kai", "Kai"),
	main_chat("remy", "Remy"),
	main_chat("sol", "Sol"),
	{ id = "t-old", title = "Sort last week's mail", device = "mac", agent_id = "remy", assigned_by = "boss-main", updated = NOW - 4000, created = NOW - 5000 },
}

local agents, groups, chats = AGENTS, GROUPS, CHATS

local function show()
	roster.now:set({ state = "ready", agents = agents, groups = groups } :: any)
	local now = table.clone(sessions.now:peek())
	local kept: { any } = {}
	for _, c in now.chats do
		if not (c :: any).agent_id then
			table.insert(kept, c)
		end
	end
	for _, c in chats do
		table.insert(kept, table.clone(c))
	end
	now.chats = kept
	sessions.now:set(now)
end

local function with(chat: any)
	chats = table.clone(chats)
	table.insert(chats, chat)
	show()
end

ui.command {
	id = "stage.office",
	title = "stage.office",
	run = function()
		agents, groups, chats = AGENTS, GROUPS, CHATS
		show()
		route.agents()
	end,
}
-- The chief hands Kai a task.
ui.command {
	id = "stage.handed",
	title = "stage.handed",
	run = function()
		with({ id = "t-handed", title = "Run the trial again", device = "mac", agent_id = "kai", assigned_by = "boss-main", updated = os.time(), created = os.time() })
	end,
}
-- The person hands Remy one themselves.
ui.command {
	id = "stage.asked",
	title = "stage.asked",
	run = function()
		with({ id = "t-asked", title = "Answer the landlord", device = "mac", agent_id = "remy", updated = os.time(), created = os.time() })
	end,
}
-- A task from last week shows late, as a list from another device does.
ui.command {
	id = "stage.late",
	title = "stage.late",
	run = function()
		with({ id = "t-late", title = "Read the old minutes", device = "mac", agent_id = "ivy", assigned_by = "boss-main", updated = NOW - 86400, created = NOW - 86400 })
	end,
}
-- Ivy stops on the person.
ui.command {
	id = "stage.stopped",
	title = "stage.stopped",
	run = function()
		local next: { any } = {}
		for _, c in chats do
			local copy = table.clone(c)
			if copy.id == "ivy-main" then
				copy.status = "input"
			end
			table.insert(next, copy)
		end
		chats = next
		show()
	end,
}
-- Sixty agents: the chief, three groups of different sizes and a few in none.
ui.command {
	id = "stage.crowd",
	title = "stage.crowd",
	run = function()
		local many: { any } = { AGENTS[1] }
		local talk: { any } = { CHATS[1] }
		local rooms = { "lab", "lab", "lab", "desk", "desk", "annex" }
		for n = 1, 59 do
			local id = `a{n}`
			table.insert(many, { id = id, name = `Agent {n}`, groupId = rooms[n % 7 + 1], homeDeviceId = "mac", mainChatId = `{id}-main`, createdAt = "2026-02-01T00:00:00Z" })
			table.insert(talk, main_chat(id, `Agent {n}`))
		end
		agents = many
		groups = { GROUPS[1], GROUPS[2], { id = "annex", name = "Annex", orderKey = "c" } }
		chats = talk
		show()
		route.agents()
	end,
}

-- The arithmetic, checked where it runs: each group of checks says how many it made and which failed.
type Checks = { ran: number, failed: { string } }
local results: { [string]: Checks } = {}
local function checks(name: string, run: (expect: (ok: boolean, what: string) -> ()) -> ())
	local out: Checks = { ran = 0, failed = {} }
	local ok, err = pcall(run, function(passed: boolean, what: string)
		out.ran += 1
		if not passed then
			table.insert(out.failed, what)
		end
	end)
	if not ok then
		table.insert(out.failed, `it stopped: {err}`)
	end
	results[name] = out
end

local function person(id: string, group: string?, chief: boolean?): Plan.Person
	return { id = id, group = group, chief = chief }
end
local TWO: { Plan.Group } = { { id = "lab" }, { id = "desk" } }
local TEAM: { Plan.Person } = { person("boss", "lab", true), person("ivy", "lab"), person("kai", "lab"), person("remy", "desk"), person("sol") }
local function tile(p: Plan.Plan, id: string): string
	local s = p.at[id]
	return if s then `{s.i},{s.j}` else "nowhere"
end
-- Who sits somewhere else in `b` than in `a`, of those in both.
local function moved(a: Plan.Plan, b: Plan.Plan): string
	local out: { string } = {}
	for _, s in a.seats do
		if b.at[s.id] and tile(b, s.id) ~= tile(a, s.id) then
			table.insert(out, s.id)
		end
	end
	table.sort(out)
	return table.concat(out, " ")
end
local function apart(p: Plan.Plan): boolean
	local taken: { [string]: boolean } = {}
	for _, s in p.seats do
		local at = `{s.i},{s.j}`
		if taken[at] then
			return false
		end
		taken[at] = true
	end
	return true
end
local function without(list: { Plan.Person }, id: string): { Plan.Person }
	local out: { Plan.Person } = {}
	for _, p in list do
		if p.id ~= id then
			table.insert(out, p)
		end
	end
	return out
end
local function plus(list: { Plan.Person }, p: Plan.Person): { Plan.Person }
	local out = table.clone(list)
	table.insert(out, p)
	return out
end

checks("arrange", function(expect)
	local plan = Plan.arrange(TWO, TEAM)
	expect(#plan.seats == 5 and apart(plan), "everyone has a desk of their own")
	expect(tile(plan, "boss") == "0,0" and plan.at.boss.area == Plan.CHIEF, `the chief sits at the head, not at {tile(plan, "boss")} in {plan.at.boss.area}`)
	expect(plan.seats[1].id == "boss", "the chief comes first")
	local order: { string } = {}
	for _, a in plan.areas do
		table.insert(order, a.key)
	end
	expect(table.concat(order, " ") == `{Plan.CHIEF} lab desk {Plan.LOOSE}`, `the parts follow the groups' order: {table.concat(order, " ")}`)
	expect(plan.at.ivy.area == "lab" and plan.at.remy.area == "desk" and plan.at.sol.area == Plan.LOOSE, "each sits in its group's part")
	local walk: { string } = {}
	for _, s in plan.seats do
		table.insert(walk, s.id)
	end
	expect(table.concat(walk, " ") == "boss ivy kai remy sol", `the seats are walked part by part: {table.concat(walk, " ")}`)
	expect(moved(plan, Plan.arrange(TWO, TEAM)) == "", "the same office is set out the same way")

	-- A newcomer takes the next desk of its part, and one who leaves last frees theirs: no one else moves.
	local joined = Plan.arrange(TWO, plus(TEAM, person("nova", "lab")))
	expect(moved(plan, joined) == "" and joined.at.nova.area == "lab", `a newcomer moves {moved(plan, joined)}`)
	expect(moved(plan, Plan.arrange(TWO, without(TEAM, "kai"))) == "", "the last of a part leaving moves no one")
	-- One who leaves from the middle is followed up by those after them in the same part, and by no one else.
	local closed = Plan.arrange(TWO, without(TEAM, "ivy"))
	expect(moved(plan, closed) == "kai", `leaving from the middle moves only who sat after: {moved(plan, closed)}`)
	-- The first agent in no group, and a chief being named, move no group.
	local grouped = without(TEAM, "sol")
	expect(moved(Plan.arrange(TWO, grouped), plan) == "", "the first agent in no group moves no one")
	local no_chief = { person("ivy", "lab"), person("kai", "lab"), person("remy", "desk") }
	expect(moved(Plan.arrange(TWO, no_chief), Plan.arrange(TWO, plus(no_chief, person("boss", "lab", true)))) == "", "naming a chief moves no one")
	-- A part keeps its place while it grows inside the room it has.
	local grown = TEAM
	for n = 1, 2 do
		grown = plus(grown, person(`lab{n}`, "lab"))
	end
	expect(moved(plan, Plan.arrange(TWO, grown)) == "", "a part filling its room moves no other part")

	local empty = Plan.arrange({ { id = "lab" }, { id = "desk" }, { id = "attic" } }, TEAM)
	local attic = false
	for _, a in empty.areas do
		attic = attic or (a.key == "attic" and a.count == 0)
	end
	expect(attic, "a group with no one in it still has its part")
	expect(Plan.arrange(TWO, { person("lost", "gone") }).at.lost.area == Plan.LOOSE, "an agent of a group that is gone sits with those in none")

	local many: { Plan.Person } = { person("boss", nil, true) }
	for n = 1, 79 do
		table.insert(many, person(`a{n}`, ({ "lab", "desk" })[n % 3]))
	end
	local crowd = Plan.arrange(TWO, many)
	expect(#crowd.seats == 80 and apart(crowd), "eighty agents each have a desk")
	local inside = true
	for _, s in crowd.seats do
		local b = crowd.bounds
		inside = inside and s.x > b.x and s.x < b.x + b.w and s.y > b.y and s.y < b.y + b.h
	end
	expect(inside, "the floor reaches under every desk")
	-- What there is to see is every desk, and lies on the floor.
	local seen = true
	for _, p in { plan, crowd } do
		local b, c = p.bounds, p.content
		seen = seen and c.x >= b.x and c.y >= b.y and c.x + c.w <= b.x + b.w and c.y + c.h <= b.y + b.h
		for _, s in p.seats do
			seen = seen and s.x - 48 >= c.x and s.x + 48 <= c.x + c.w and s.y - 50 >= c.y and s.y + 50 <= c.y + c.h
		end
	end
	expect(seen, "everything to see is on the floor, and every desk is part of it")
	local none = Plan.arrange({}, {})
	expect(#none.seats == 0 and none.bounds.w > 0 and none.bounds.h > 0 and none.content.w > 0, "an office with no one in it is still a floor")
end)

local function near(a: number, b: number): boolean
	return math.abs(a - b) < 0.01
end

checks("camera", function(expect)
	local b: Plan.Rect = { x = -600, y = -100, w = 1600, h = 800 }
	local vw, vh = 1000, 600
	local fit = Plan.fit(b, vw, vh)
	expect(fit.fitted and near(fit.scale, math.min((vw - 2 * Plan.PAD) / b.w, (vh - 2 * Plan.PAD) / b.h)), `everything shown is as large as fits: {fit.scale}`)
	expect(near(fit.x + fit.scale * (b.x + b.w / 2), vw / 2) and near(fit.y + fit.scale * (b.y + b.h / 2), vh / 2), "and sits in the middle")
	local small: Plan.Rect = { x = 0, y = 0, w = 300, h = 150 }
	expect(near(Plan.fit(small, vw, vh).scale, Plan.FIT_MAX), "a small floor is not blown up to fill the view")

	local lo, hi = Plan.limits(b, vw, vh)
	expect(lo <= fit.scale and lo <= Plan.ZOOM_MIN and hi >= 1 and hi <= Plan.ZOOM_MAX, `the zoom's ends hold everything and its real size: {lo} to {hi}`)
	local huge: Plan.Rect = { x = 0, y = 0, w = 12000, h = 6000 }
	local far, close = Plan.limits(huge, vw, vh)
	expect(far < Plan.ZOOM_MIN and near(far, Plan.fit_zoom(huge, vw, vh)) and near(close, 1), `a very large floor zooms out to all of it and in to its real size: {far} to {close}`)

	-- A point under the pointer stays under it.
	local from: Plan.View = { x = 120, y = 40, scale = 0.8, fitted = false }
	local px, py = 640, 310
	local wx, wy = (px - from.x) / from.scale, (py - from.y) / from.scale
	local to = Plan.zoom_at(from, 1.25, px, py, b, vw, vh)
	expect(near(to.scale, 1) and not to.fitted, `a zoom multiplies: {to.scale}`)
	expect(near(to.x + to.scale * wx, px) and near(to.y + to.scale * wy, py), "what is under the pointer stays there")
	local back = Plan.zoom_at(to, 0.8, px, py, b, vw, vh)
	expect(near(back.x, from.x) and near(back.y, from.y) and near(back.scale, from.scale), "zooming out again is where it began")

	local v = from
	for _ = 1, 40 do
		v = Plan.zoom_at(v, 1.25, px, py, b, vw, vh)
	end
	expect(near(v.scale, hi), `zooming in stops at the most: {v.scale}`)
	for _ = 1, 80 do
		v = Plan.zoom_at(v, 0.8, px, py, b, vw, vh)
	end
	expect(near(v.scale, lo), `zooming out stops at the least: {v.scale}`)

	-- However far it is moved, some of the floor stays in view.
	for _, d in { { 1e6, 0 }, { -1e6, 0 }, { 0, 1e6 }, { 0, -1e6 } } do
		local p = Plan.pan(from, d[1], d[2], b, vw, vh)
		local left, right = p.x + p.scale * b.x, p.x + p.scale * (b.x + b.w)
		local top, bottom = p.y + p.scale * b.y, p.y + p.scale * (b.y + b.h)
		expect(right >= Plan.KEEP - 0.01 and left <= vw - Plan.KEEP + 0.01 and bottom >= Plan.KEEP - 0.01 and top <= vh - Plan.KEEP + 0.01, `moved by {d[1]}, {d[2]} the floor is still in view`)
	end
	local held = Plan.clamp(from, b, vw, vh)
	local again = Plan.clamp(held, b, vw, vh)
	expect(near(held.x, again.x) and near(held.y, again.y) and near(held.scale, again.scale), "a view within its bounds is left alone")
	local moved_by = Plan.pan(from, 30, -20, b, vw, vh)
	expect(near(moved_by.x, from.x + 30) and near(moved_by.y, from.y - 20) and not moved_by.fitted, "a small move is that move")

	expect(near(Plan.step(1, 1, 0.25, 2), 1.25) and near(Plan.step(1, -1, 0.25, 2), 0.8), "a step is the next zoom in or out")
	expect(near(Plan.step(1.9, 1, 0.25, 2), 2) and near(Plan.step(2, 1, 0.25, 2), 2), "a step in stops at the most")
	expect(near(Plan.step(0.43, -1, 0.4, 2), 0.4) and near(Plan.step(0.4, -1, 0.4, 2), 0.4), "a step out stops at the least")
	expect(near(Plan.step(0.9, 1, 0.25, 2), 1), "a step from between two lands on the next")

	-- Focus on a desk out of sight brings it in; one in sight moves nothing.
	local seen: Plan.Rect = { x = 200, y = 200, w = 96, h = 88 }
	expect(Plan.reveal(from, seen, b, vw, vh) == from, "a desk in view moves nothing")
	local hidden: Plan.Rect = { x = 900, y = 600, w = 96, h = 88 }
	local shown = Plan.reveal(from, hidden, b, vw, vh)
	local sx, sy = shown.x + shown.scale * hidden.x, shown.y + shown.scale * hidden.y
	expect(sx >= 0 and sx + hidden.w * shown.scale <= vw and sy >= 0 and sy + hidden.h * shown.scale <= vh and near(shown.scale, from.scale), "a desk out of view is brought in at the same zoom")

	local a, z = { x = 100, y = 400 }, { x = 700, y = 200 }
	expect(string.match(Plan.arc(a, z), "^M100%.0 400%.0 Q400%.0 [%d%.%-]+ 700%.0 200%.0$") ~= nil, `a flight is one arc from desk to desk: {Plan.arc(a, z)}`)
	expect(Plan.flight_ms(a, a) >= 450 and Plan.flight_ms(a, { x = 9000, y = 9000 }) <= 900, "a flight takes between half a second and a second")
	local entry = Plan.entry({ x = 0, y = 0, w = 1000, h = 500 }, { x = 300, y = 200 })
	expect(entry.x == 300 and entry.y >= 500, "what the person hands over comes in from the front")
end)

checks("news", function(expect)
	local function chat(agent: string, state: string?, task: boolean?, by: string?, created: number?): Plan.Chat
		return { agent = agent, state = (state or "other") :: any, task = task == true, by = by, created = created or 1000 }
	end
	local function said(list: { Plan.News }): string
		local out: { string } = {}
		for _, n in list do
			table.insert(out, `{n.kind}:{n.from or "you"}>{n.to}`)
		end
		return table.concat(out, " ")
	end
	local before: Plan.Look = { chats = { ["ivy-main"] = chat("ivy"), ["kai-main"] = chat("kai"), ["t-1"] = chat("kai", "other", true, "boss") } }
	local function after(change: (chats: { [string]: Plan.Chat }) -> ()): Plan.Look
		local chats = table.clone(before.chats)
		change(chats)
		return { chats = chats }
	end
	expect(said(Plan.news(nil, before, 1000)) == "", "the first look is not news")
	expect(said(Plan.news(before, nil, 1000)) == "", "nor is a look that isn't there")
	expect(said(Plan.news(before, before, 1000)) == "", "nothing changed, nothing is new")
	expect(said(Plan.news(before, after(function(c)
		c["t-2"] = chat("ivy", "other", true, "boss")
	end), 1000)) == "handoff:boss>ivy", "a task an agent hands over flies from its desk")
	expect(said(Plan.news(before, after(function(c)
		c["t-2"] = chat("ivy", "other", true)
	end), 1000)) == "handoff:you>ivy", "a task the person hands over comes from them")
	expect(said(Plan.news(before, after(function(c)
		c["nova-main"] = chat("nova")
	end), 1000)) == "", "a new agent's own chat is no task")
	expect(said(Plan.news(before, after(function(c)
		c["t-2"] = chat("ivy", "other", true, "boss", 1000 - Plan.FRESH - 1)
	end), 1000)) == "", "a task from long ago that shows late is not news")
	expect(said(Plan.news(before, after(function(c)
		c["t-2"] = chat("ivy", "other", true, "boss", 1000 - Plan.FRESH + 1)
	end), 1000)) == "handoff:boss>ivy", "one from a moment ago is")
	expect(said(Plan.news(before, after(function(c)
		c["ivy-main"] = chat("ivy", "needs")
	end), 1000)) == "needs:you>ivy", "an agent that stops on the person says so")
	expect(said(Plan.news(before, after(function(c)
		c["kai-main"] = chat("kai", "needs")
		c["t-1"] = chat("kai", "needs", true, "boss")
	end), 1000)) == "needs:you>kai", "and says it once, however many of its chats stopped")
	expect(said(Plan.news(before, after(function(c)
		c["t-1"] = chat("kai", "done", true, "boss")
	end), 1000)) == "done:you>kai", "an agent that finishes says so")
	local stopped = after(function(c)
		c["ivy-main"] = chat("ivy", "needs")
	end)
	expect(said(Plan.news(stopped, before, 1000)) == "", "an agent going back to work is no news")
	expect(said(Plan.news(stopped, stopped, 1000)) == "", "what was already so is not said again")
	expect(said(Plan.news(before, after(function(c)
		c["t-1"] = nil
	end), 1000)) == "", "a task that goes is no news")
	expect(said(Plan.news(before, after(function(c)
		c["t-9"] = chat("kai", "other", true, "boss")
		c["t-2"] = chat("ivy", "needs", true)
	end), 1000)) == "handoff:you>ivy needs:you>ivy handoff:boss>kai", "what is new comes in one order every time")
end)

checks("status", function(expect)
	local function is(mood: State.Mood, offline: boolean, asleep: boolean, want: string)
		local got = State.status(mood, offline, asleep)
		expect(got == want, `{mood}{if offline then ", offline" else ""}{if asleep then ", asleep" else ""} is {want}, not {got}`)
	end
	is("idle", false, false, "idle")
	is("working", false, false, "working")
	is("done", false, false, "done")
	is("needs", false, false, "input")
	is("failed", false, false, "failed")
	is("idle", false, true, "asleep")
	is("done", false, true, "asleep")
	is("idle", true, false, "offline")
	is("working", true, false, "offline")
	is("idle", true, true, "offline")
	-- What wants the person is said whatever else is so.
	is("needs", true, true, "input")
	is("failed", true, false, "failed")
	expect(not State.marked("idle") and State.marked("asleep") and State.marked("offline"), "only an idle agent goes without a dot")
end)

ui.state("stage_checks", results)

return shell
