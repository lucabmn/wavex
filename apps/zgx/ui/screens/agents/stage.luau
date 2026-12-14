-- The office: every agent at a desk on one floor, a part of it per group and the chief at its head. This page says who sits there and what just happened; the floor, its camera and what flies over it are the design system's (ds/office).

local Office = require("@ds/office")
local Plan = require("@ds/office_plan")
local State = require("@ds/agent_state")
local Status = require("@ds/status")
local locale = require("@ds/locale")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local private = require("@app/screens/agents/private_cloud")
local voice = require("@app/screens/shell/voice")
local agent_text = require("@app/screens/settings/agent_text")
local ds = require("@ds")

local M = {}

-- Where the person left the camera, for as long as this window runs.
local view = ui.state("agents_stage_view", table.clone(Office.FIRST))
local signals = ui.state("agents_stage_signals", { seq = 0, list = {} } :: Office.Signals)

-- An agent sleeps while the machine it runs in is stopped, or while its own chat is put to sleep until later.
local asleep = ui.computed(function(): { [string]: boolean }
	local out: { [string]: boolean } = {}
	for _, box in roster.sandboxes:get().sandboxes or {} do
		if box.state == "stopped" then
			out[box.agentId] = true
		end
	end
	local own: { [string]: string } = {}
	for _, a in model.live:get() do
		if a.mainChatId then
			own[a.mainChatId] = a.id
		end
	end
	local now = os.time()
	for _, c in sessions.now:get().chats do
		local agent = own[c.id]
		if agent and c.sleep_until and c.sleep_until > now then
			out[agent] = true
		end
	end
	return out
end)

-- How an agent is doing, as the one status its seat shows.
function M.status(id: string): Status.Kind
	local s = model.standing_of(id)
	return State.status(s.mood, s.offline, asleep:get()[id] == true and s.mood ~= "working")
end

local function words(id: string): string
	local s = model.standing_of(id)
	return if M.status(id) == "asleep" then ui.t("agents.mood.asleep"):get() else parts.mood_words(s.mood, s.offline)
end

-- The short word a card says it in, beside the agent's role.
local function pill(status: Status.Kind): string
	if status == "input" then
		return ui.t("agents.mood.needs"):get()
	end
	return Status.KINDS[status].label
end

-- What an agent is on now: its newest task at work or waiting on the person; else what its own chat is at, which is newer than any task it left: what it says it needs the person for, or that chat while it works or is stopped on the person, by its title, or as its main chat where its title is only the agent's name; else its newest task still open, or finished and not yet looked at; else that it has nothing.
function M.on_now(a: roster.Agent): string
	local s = model.standing_of(a.id)
	local open: string? = nil
	local finished: string? = nil
	for _, c in s.tasks do
		local lane = model.lane(c)
		if lane == "doing" or lane == "waiting" then
			return c.title
		elseif (lane == "todo" or lane == "blocked") and open == nil then
			open = c.title
		elseif c.status == "done" and finished == nil then
			finished = c.title
		end
	end
	for _, c in sessions.now:get().chats do
		if c.id == a.mainChatId then
			local note = model.note(c)
			if note then
				return agent_text.shown(note)
			elseif c.status == "working" or c.status == "waiting" or c.status == "input" then
				return if c.title ~= "" and c.title ~= a.name then c.title else ui.t("agents.inbox.main"):get()
			end
		end
	end
	-- What it finished and the person hasn't looked at yet stands until something new does.
	if open or finished then
		return (open or finished) :: string
	end
	return ui.t("agents.office.nothing_now"):get()
end

-- How much of what was handed to it is done, or nothing when nothing was.
local function progress(id: string): number?
	local tasks = model.standing_of(id).tasks
	if #tasks == 0 then
		return nil
	end
	local done = 0
	for _, c in tasks do
		if model.lane(c) == "done" then
			done += 1
		end
	end
	return done / #tasks
end

local function seated(): { Office.Person }
	local calling = if voice.live() then voice.callee() else nil
	local out: { Office.Person } = {}
	for _, a in model.live:get() do
		local s = model.standing_of(a.id)
		local status = M.status(a.id)
		table.insert(out, {
			id = a.id,
			name = a.name,
			group = a.groupId,
			chief = a.chief == true,
			hue = model.hue(a),
			emoji = if a.icon then a.icon.emoji else nil,
			status = status,
			words = words(a.id),
			pill = pill(status),
			line = a.role or "",
			task = M.on_now(a),
			progress = progress(a.id),
			needs = s.needs,
			call = if a.mainChatId == nil or private.pending(a) then "none" elseif calling and calling.id == a.id then "live" else "ready",
		})
	end
	return out
end

-- The groups in their own order: each is a part of the floor, with or without anyone in it.
local groups = ui.computed(function(): { Office.Group }
	local sorted = table.clone(roster.groups:get())
	table.sort(sorted, function(x: roster.Group, y: roster.Group): boolean
		local a, b = x.orderKey or x.createdAt or "", y.orderKey or y.createdAt or ""
		if a ~= b then
			return a < b
		end
		return x.id < y.id
	end)
	local out: { Office.Group } = {}
	for _, g in sorted do
		table.insert(out, { id = g.id, name = g.name, hue = g.hue })
	end
	return out
end)

-- Every chat of an agent in use, as the stage compares two moments; nothing until both the agents and the chats are known.
function M.look(): Plan.Look?
	local now = sessions.now:get()
	if roster.now:get().state ~= "ready" or now.state ~= "ready" then
		return nil
	end
	local main: { [string]: boolean } = {}
	local seated: { [string]: boolean } = {}
	for _, a in model.live:get() do
		seated[a.id] = true
		if a.mainChatId then
			main[a.mainChatId] = true
		end
	end
	local owner: { [string]: string } = {}
	for _, c in now.chats do
		if c.agent_id and seated[c.agent_id] then
			owner[c.id] = c.agent_id
		end
	end
	local chats: { [string]: Plan.Chat } = {}
	for _, c in now.chats do
		local agent = owner[c.id]
		if agent then
			chats[c.id] = {
				agent = agent,
				by = if c.assigned_by then owner[c.assigned_by] else nil,
				task = not main[c.id],
				state = if model.asks(c) then "needs" elseif c.status == "done" then "done" else "other",
				created = c.created,
			}
		end
	end
	return { chats = chats }
end

-- How everyone is doing, counted: what needs the person first, then what went wrong, what is at work, finished, at rest and away.
local SUMMARY: { { key: string, dot: string } } = {
	{ key = "needs", dot = "input" },
	{ key = "failed", dot = "failed" },
	{ key = "working", dot = "working" },
	{ key = "done", dot = "done" },
	{ key = "idle", dot = "idle" },
	{ key = "away", dot = "offline" },
}
local function counted_as(kind: Status.Kind): string
	if kind == "input" or kind == "approval" or kind == "plan" then
		return "needs"
	elseif kind == "failed" or kind == "limited" then
		return "failed"
	elseif kind == "working" or kind == "connecting" or kind == "waiting" then
		return "working"
	elseif kind == "done" then
		return "done"
	elseif kind == "asleep" or kind == "offline" then
		return "away"
	end
	return "idle"
end

type Count = { key: string, dot: string, n: number }

-- Along the floor's foot: a task for the chief, and everyone counted by how they are doing.
local function bar(people: any, on_task: (id: string) -> ()): Node
	local function chief(): roster.Agent?
		for _, a in model.live:get() do
			if a.chief and not private.pending(a) then
				return a
			end
		end
		return nil
	end
	local counts = ui.computed(function(): { Count }
		local by: { [string]: number } = {}
		for _, p in people:get() do
			local key = counted_as(p.status)
			by[key] = (by[key] or 0) + 1
		end
		local out: { Count } = {}
		for _, s in SUMMARY do
			if (by[s.key] or 0) > 0 then
				table.insert(out, { key = s.key, dot = s.dot, n = by[s.key] })
			end
		end
		return out
	end)
	local function task_words(): string
		local a = chief()
		return ui.t("agents.task.title", { name = if a then a.name else "" }):get()
	end
	return ds.Surface {
		kind = "raised",
		id = "agents-office-bar",
		pointer_events = "auto",
		p = "$space.1",
		min_w = 0,
		overflow = "hidden",
		ui.row {
			items = "center",
			min_w = 0,
			gap = "$space.1",
			ui.show(
				function(): boolean
					return chief() ~= nil
				end,
				ui.row {
					items = "center",
					gap = "$space.1",
					shrink = 0,
					ds.Button {
						tone = "ghost",
						size = "sm",
						label = task_words,
						on_click = function()
							local a = chief()
							if a then
								on_task(a.id)
							end
						end,
						ds.Icon { name = "plus", size = 14 },
						ui.text { task_words, literal = true },
					},
					ui.div { w = 1, h = 16, bg = "$border", aria_hidden = true },
				}
			),
			-- As many counts as there is room for: the rest wait on a line out of sight.
			ui.row {
				flex_wrap = true,
				h = 28,
				min_w = 0,
				shrink = 1,
				overflow = "hidden",
				items = "center",
				gap = "$space.1",
				ui.each(counts :: any, function(_c: Count, _i: number, now: State<Count>): Node
					return ui.row {
						class = "agents-office-count",
						h = 28,
						items = "center",
						gap = "$space.1",
						px = "$space.2",
						shrink = 0,
						ui.switch(function(): string
							return now:get().dot
						end, {
							input = function(): Node
								return ds.StatusDot { kind = "input", size = 7 }
							end,
							failed = function(): Node
								return ds.StatusDot { kind = "failed", size = 7 }
							end,
							working = function(): Node
								return ds.StatusDot { kind = "working", size = 7 }
							end,
							done = function(): Node
								return ds.StatusDot { kind = "done", size = 7 }
							end,
							offline = function(): Node
								return ds.StatusDot { kind = "offline", size = 7 }
							end,
							idle = function(): Node
								return ui.div { w = 7, h = 7, rounded = "$radius.full", border = 1, border_color = "$text.tertiary", aria_hidden = true }
							end,
						}),
						ds.Text {
							function(): string
								local c = now:get()
								return ui.t(`agents.office.count.{c.key}`, { n = c.n }):get()
							end,
							style = "caption",
							tone = "secondary",
							literal = true,
						},
					}
				end, {
					key = function(c: Count): string
						return c.key
					end,
				}),
			},
		},
	}
end

local Stage = ui.component(function(props: { on_open: (id: string) -> (), on_task: ((id: string) -> ())? }): Node
	local people = ui.computed(seated)
	-- What is new is what changed while the office was open: the first look is where it starts from.
	local last: Plan.Look? = nil
	ui.effect(function()
		local now = M.look()
		local news = Plan.news(last, now, os.time())
		last = now
		if #news > 0 then
			signals:set({ seq = signals:peek().seq + 1, list = news })
		end
	end)
	return Office.Office {
		id = "agents-stage",
		people = function(): { Office.Person }
			return people:get()
		end,
		groups = function(): { Office.Group }
			return groups:get()
		end,
		view = view,
		signals = signals,
		on_open = props.on_open,
		on_call = function(id: string)
			if not private.pending(roster.agent(id)) then
				voice.call({ agent = id })
			end
		end,
		call_label = function(name: string): string
			return locale.s("agents.call.tooltip", { name = name })
		end,
		face = function(id: string, size: number): Node
			return parts.Face {
				size = size,
				mood = false,
				agent = function(): roster.Agent?
					return roster.agent(id)
				end,
			}
		end,
		needs_words = function(n: number): string
			return ui.t("agents.office.for_you", { n = n }):get()
		end,
		bar = bar(people, props.on_task or function(_id: string) end),
		empty = { title = ui.t("agents.empty.title"), body = ui.t("agents.empty.body") },
	}
end)

function M.Stage(props: { on_open: (id: string) -> (), on_task: ((id: string) -> ())? }): Node
	return Stage(props)
end

return M
