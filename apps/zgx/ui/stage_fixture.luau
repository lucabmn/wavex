-- The shell with an office in it, for the stage's tests: a chief, two groups and an agent in none, then what happens to them. The stage's arithmetic (which pod everyone sits at, how the stage fits and where its cards go, what is new between two moments) is run here too, and what it got wrong is kept for a test to read.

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
		require("@app/screens/agents/work").office:set(true)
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
		require("@app/screens/agents/work").office:set(true)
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
-- Who sits where: each agent's pod key, the pod's place on the ring and its desk.
local function seat(p: Plan.Plan, id: string): string
	local at = p.at[id]
	if not at then
		return "nowhere"
	end
	local pod = p.pods[at.pod]
	return `{pod.key}#{pod.part}@{pod.slot_i}.{at.desk}`
end
-- Who sits somewhere else in `b` than in `a`, of those in both.
local function moved(a: Plan.Plan, b: Plan.Plan): string
	local out: { string } = {}
	for id in a.at do
		if b.at[id] and seat(b, id) ~= seat(a, id) then
			table.insert(out, id)
		end
	end
	table.sort(out)
	return table.concat(out, " ")
end
local function plus(list: { Plan.Person }, p: Plan.Person): { Plan.Person }
	local out = table.clone(list)
	table.insert(out, p)
	return out
end
local function slots_apart(p: Plan.Plan): boolean
	local taken: { [number]: boolean } = {}
	for _, pod in p.pods do
		if taken[pod.slot_i] or #pod.members > Plan.PER_POD or #pod.members == 0 then
			return false
		end
		taken[pod.slot_i] = true
	end
	return true
end

checks("arrange", function(expect)
	local plan = Plan.arrange(TWO, TEAM)
	expect(plan.chief == "boss" and plan.at.boss == nil, "the chief sits in the glass office, at no pod")
	expect(not plan.compact and #plan.pods == 3 and slots_apart(plan), `three pods, each in a place of its own: {#plan.pods}`)
	expect(seat(plan, "ivy") == "lab#1@1.1" and seat(plan, "kai") == "lab#1@1.2", `a group's agents share its pod in their order: {seat(plan, "ivy")} {seat(plan, "kai")}`)
	expect(seat(plan, "remy") == "desk#1@4.1", `the next group takes the next place round the ring: {seat(plan, "remy")}`)
	expect(seat(plan, "sol") == `{Plan.LOOSE}#1@{Plan.TEAM_SLOT}.1`, `an agent in no group sits at the team's pod in front: {seat(plan, "sol")}`)
	expect(plan.pods[1].group == "lab" and plan.pods[3].group == nil, "the team's pod belongs to no group")
	expect(moved(plan, Plan.arrange(TWO, TEAM)) == "", "the same office is set out the same way")

	-- Four to a pod: a fifth opens the group's second pod, in a place of its own.
	local big = TEAM
	for n = 1, 4 do
		big = plus(big, person(`lab{n}`, "lab"))
	end
	local grown = Plan.arrange(TWO, big)
	local parts = 0
	for _, pod in grown.pods do
		if pod.key == "lab" then
			parts += 1
		end
	end
	expect(parts == 2 and slots_apart(grown), `six in a group take two pods: {parts}`)
	expect(seat(grown, "lab4") == "lab#2@4.2" and seat(grown, "remy") == "desk#1@6.1", `the second pod takes the next place and the groups after move on: {seat(grown, "lab4")} {seat(grown, "remy")}`)
	expect(seat(grown, "sol") == seat(plan, "sol"), "the team keeps its place in front")

	-- A group that is gone, and a second chief, sit with their own.
	expect(seat(Plan.arrange(TWO, { person("lost", "gone") }), "lost") == `{Plan.LOOSE}#1@{Plan.TEAM_SLOT}.1`, "an agent of a group that is gone sits at the team's pod")
	local two_chiefs = Plan.arrange(TWO, plus(TEAM, person("vice", "desk", true)))
	expect(two_chiefs.chief == "boss" and seat(two_chiefs, "vice") == "desk#1@4.2", "only the first chief takes the glass office")
	-- No chief: the glass office stands empty and the boss sits with their group.
	local none = { person("boss", "lab"), person("ivy", "lab"), person("kai", "lab"), person("remy", "desk"), person("sol") }
	local headless = Plan.arrange(TWO, none)
	expect(headless.chief == nil and seat(headless, "boss") == "lab#1@1.1", `with no chief everyone sits at a pod: {seat(headless, "boss")}`)
	expect(seat(headless, "remy") == seat(plan, "remy") and seat(headless, "sol") == seat(plan, "sol"), "naming a chief moves no other group")

	-- More than the ring holds, by pods or by people: a list of cards instead.
	local spread: { Plan.Group } = {}
	local ten: { Plan.Person } = {}
	for n = 1, 10 do
		table.insert(spread, { id = `g{n}` })
		table.insert(ten, person(`p{n}`, `g{n}`))
	end
	expect(Plan.arrange(spread, ten).compact, "ten groups are more pods than places")
	local nine = table.clone(ten)
	table.remove(nine)
	local ring = Plan.arrange(spread, nine)
	expect(not ring.compact and #ring.pods == 9 and slots_apart(ring), "nine pods fill the ring")
	local crowd: { Plan.Person } = { person("boss", nil, true) }
	for n = 1, Plan.MOST_PEOPLE do
		table.insert(crowd, person(`a{n}`, ({ "lab", "desk" })[n % 2 + 1]))
	end
	expect(not Plan.arrange(TWO, crowd).compact, `{Plan.MOST_PEOPLE} agents besides the chief still sit on the floor`)
	expect(Plan.arrange(TWO, plus(crowd, person("one-more", "lab"))).compact, "one more makes it a list")
	local empty = Plan.arrange({}, {})
	expect(#empty.pods == 0 and not empty.compact and empty.chief == nil, "an office with no one in it is still a floor")
end)

local function near(a: number, b: number): boolean
	return math.abs(a - b) < 0.01
end

checks("layout", function(expect)
	-- The stage keeps its size and is scaled to fit, centred across, never past 125%.
	local fit = Plan.fit(1000, 700)
	expect(near(fit.k, math.min(1000 / Plan.W, 660 / Plan.H, 1.25)), `the stage is as large as fits: {fit.k}`)
	expect(near(fit.x, (1000 - Plan.W * fit.k) / 2), "and sits in the middle across")
	expect(near(Plan.fit(4000, 3000).k, 1.25), "a large window shows it at 125% at most")
	-- A card above a pod never rises past the top.
	local plan = Plan.arrange(TWO, TEAM)
	for _, size in { { 900, 560 }, { 1200, 820 }, { 760, 700 } } do
		local f = Plan.fit(size[1], size[2], plan)
		local inside = true
		for _, pod in plan.pods do
			if pod.slot.mode == "above" then
				local r = Plan.card_rect(pod.slot, #pod.members)
				inside = inside and f.y + (r.top + r.h) * f.k - r.h >= Plan.CARD_ROOM - 0.01
			end
		end
		expect(inside, `every card stays in a {size[1]} by {size[2]} stage`)
	end

	-- Cards: as wide for one as for more, a row more for each, 66 from the top to the first bar and 78 from bar to bar; those at rest share one line.
	local w1, h1 = Plan.card_size(1)
	local w3, h3 = Plan.card_size(3)
	local _, h4 = Plan.card_size(4, 2)
	expect(w1 == 200 and h1 == 75 and w3 == 200 and h3 == 75 + 2 * 78, `a card's size: {w1}x{h1}, {w3}x{h3}`)
	expect(math.abs(Plan.CARD_PT + 56 - 66) <= 1, `the first bar ends {Plan.CARD_PT + 56} from the card's top`)
	expect(h4 == 75 + 78 + Plan.REST_H, `four, two of them at rest, take two rows and the rest line: {h4}`)
	local hop = Plan.hop({ x = 100, y = 400 }, { x = 500, y = 400 })
	expect(near(hop.mid.x, 300) and hop.mid.y < 400, "the arc between two desks rises over the floor between them, its middle halfway")
	for i, slot in Plan.SLOTS do
		local r = Plan.card_rect(slot, 2)
		local on = r.stem.x >= r.left and r.stem.x <= r.left + r.w
		local joins = if slot.mode == "above" then near(r.stem.y1, r.top + r.h) else near(r.stem.y1, r.top) and r.stem.y2 < r.stem.y1
		expect(on and joins, `place {i}'s stem leaves its card toward its pod`)
	end
	expect(#Plan.desk_spots(1) == 1 and #Plan.desk_spots(3) == 3 and #Plan.desk_spots(4) == 4, "a pod has a desk per agent")

	-- Flights.
	local a, z = { x = 100, y = 400 }, { x = 700, y = 200 }
	expect(string.match(Plan.arc(a, z), "^M100%.0 400%.0 Q400%.0 [%d%.%-]+ 700%.0 200%.0$") ~= nil, `a flight is one arc from desk to desk: {Plan.arc(a, z)}`)
	expect(Plan.flight_ms(a, a) >= 450 and Plan.flight_ms(a, { x = 9000, y = 9000 }) <= 900, "a flight takes between half a second and a second")
	local entry = Plan.entry({ x = 300, y = 200 })
	expect(entry.x == 300 and entry.y >= Plan.H - 40, "what the person hands over comes in from the front")
	local hub = Plan.desk_top(plan, "boss")
	local ivy = Plan.desk_top(plan, "ivy")
	expect(hub ~= nil and ivy ~= nil and hub.x == Plan.hub_top().x and ivy.x > 0 and ivy.x < Plan.W and ivy.y > 0 and ivy.y < Plan.H, "an envelope lands on the stage, over the desk it goes to")
	expect(Plan.desk_top(plan, "nobody") == nil, "and nowhere for an agent that isn't there")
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
