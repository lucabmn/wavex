-- What the agents pages show, worked out from the roster and the chats: each agent's tasks and how it is doing, the board's lanes, and what needs the person.

local boxes = require("@account/boxes")
local integrations = require("@account/integrations")
local mcp = require("@account/mcp")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local team = require("@account/team")
local ds = require("@ds")
local rank = require("@app/screens/agents/rank")

local M = {}

export type Chat = sessions.Chat
-- How an agent is doing, by the chat of its that most wants attention.
export type Mood = "needs" | "failed" | "working" | "done" | "idle"
-- `asks` counts its chats stopped on the person; `needs` its chats that wait for them, as the Agents tab counts chats (M.needing): those, and what went wrong. Requests are answered in Needs you, not on an agent's row.
export type Standing = { mood: Mood, tasks: { Chat }, open: number, asks: number, needs: number, working: number, offline: boolean }

M.LANES = { "todo", "doing", "waiting", "blocked", "done" } :: { roster.Lane }

-- What the chat's agent said it needs the person for (`needs_you`), if it said so.
function M.note(c: Chat): string?
	local said = c.task_needs
	return if said ~= nil and said ~= "" then said else nil
end

-- A chat that is stopped on the person, or whose agent said it needs them.
function M.asks(c: Chat): boolean
	return c.status == "input" or M.note(c) ~= nil
end

-- The lane a task shows in. A chat at work or asking is where it is, whatever lane it was put in by hand; otherwise the hand-picked lane, and without one the chat's own state.
function M.lane(c: Chat): roster.Lane
	if c.status == "working" or c.status == "waiting" then
		return "doing"
	elseif M.asks(c) then
		return "waiting"
	end
	local picked = (c :: any).task_lane
	if picked == "todo" or picked == "doing" or picked == "waiting" or picked == "blocked" or picked == "done" then
		return picked
	end
	if c.status == "failed" then
		return "blocked"
	elseif c.status == "done" or (c :: any).turn ~= nil then
		return "done"
	end
	return "todo"
end

local function mood_of(chats: { Chat }): Mood
	local mood: Mood = "idle"
	for _, c in chats do
		if M.asks(c) then
			return "needs"
		elseif c.status == "failed" then
			mood = "failed"
		elseif (c.status == "working" or c.status == "waiting") and mood ~= "failed" then
			mood = "working"
		elseif c.status == "done" and mood == "idle" then
			mood = "done"
		end
	end
	return mood
end

local function online(devices: { sessions.Device }, id: string?): boolean
	for _, d in devices do
		if d.id == id then
			return d.here or d.online ~= false
		end
	end
	return false
end

-- The agents that are in use, oldest first with the chief ahead of them.
M.live = ui.computed(function(): { roster.Agent }
	local out: { roster.Agent } = {}
	-- Two offline devices may each pick a chief. The registry is ordered
	-- by creation time and id, so the first live one wins, as in chief_of.
	local found = false
	for _, a in roster.agents:get() do
		if not a.archived then
			if a.chief and not found then
				table.insert(out, 1, a)
				found = true
			elseif a.chief then
				local other = table.clone(a)
				other.chief = false
				table.insert(out, other)
			else
				table.insert(out, a)
			end
		end
	end
	return out
end)

M.archived = ui.computed(function(): { roster.Agent }
	local out: { roster.Agent } = {}
	for _, a in roster.agents:get() do
		if a.archived then
			table.insert(out, a)
		end
	end
	return out
end)

-- A linked chat stays under its parent in the sidebar. Include it here
-- when it also carries a task. A cloud subagent may have the parent's
-- agent id for routing alone, which does not make it a board card.
local agent_chats = ui.computed(function(): { Chat }
	local now = sessions.now:get()
	local out: { Chat } = {}
	for _, c in now.chats do
		if c.agent_id then
			table.insert(out, c)
		end
	end
	for _, children in now.children or {} do
		for _, c in children do
			if c.agent_id and (c.assigned_by or c.task_lane or c.task_rank or M.note(c)) then
				table.insert(out, c)
			end
		end
	end
	return out
end)

-- Every agent's standing, by its id.
M.standing = ui.computed(function(): { [string]: Standing }
	local now = sessions.now:get()
	local by: { [string]: { Chat } } = {}
	for _, c in agent_chats:get() do
		local of = (c :: any).agent_id
		if of then
			by[of] = by[of] or {}
			table.insert(by[of], c)
		end
	end
	local out: { [string]: Standing } = {}
	for _, a in roster.agents:get() do
		local chats = by[a.id] or {}
		local tasks: { Chat } = {}
		local open, asks, needs, working = 0, 0, 0, 0
		for _, c in chats do
			if M.asks(c) then
				asks += 1
				needs += 1
			elseif c.status == "failed" then
				needs += 1
			elseif c.status == "working" or c.status == "waiting" then
				working += 1
			end
			if c.id ~= a.mainChatId then
				table.insert(tasks, c)
				if M.lane(c) ~= "done" then
					open += 1
				end
			end
		end
		table.sort(tasks, function(x: Chat, y: Chat): boolean
			return x.created > y.created
		end)
		out[a.id] = {
			mood = mood_of(chats),
			tasks = tasks,
			open = open,
			asks = asks,
			needs = needs,
			working = working,
			offline = now.state == "ready" and not online(now.devices, a.runDeviceId or a.homeDeviceId),
		}
	end
	return out
end)

local NOTHING: Standing = { mood = "idle", tasks = {}, open = 0, asks = 0, needs = 0, working = 0, offline = false }
function M.standing_of(id: string): Standing
	return M.standing:get()[id] or NOTHING
end

export type Card = { chat: Chat, agent: roster.Agent, main: boolean }

-- Every chat of a live agent, as the board and the inbox list it.
local cards = ui.computed(function(): { Card }
	local agents: { [string]: roster.Agent } = {}
	for _, a in M.live:get() do
		agents[a.id] = a
	end
	local out: { Card } = {}
	for _, c in agent_chats:get() do
		local a = agents[(c :: any).agent_id or ""]
		if a then
			table.insert(out, { chat = c, agent = a, main = c.id == a.mainChatId })
		end
	end
	table.sort(out, function(x: Card, y: Card): boolean
		if x.chat.updated ~= y.chat.updated then
			return x.chat.updated > y.chat.updated
		end
		return x.chat.id < y.chat.id
	end)
	return out
end)

-- A task's place in its lane, where the person gave it one.
function M.rank(c: Chat): string?
	local rank = c.task_rank
	return if rank ~= nil and rank ~= "" then rank else nil
end

-- The tasks handed to agents, in the board's order: the ones the person placed by hand, as placed, then the rest, newest first.
M.tasks = ui.computed(function(): { Card }
	local placed: { Card } = {}
	local rest: { Card } = {}
	for _, card in cards:get() do
		if not card.main then
			table.insert(if M.rank(card.chat) then placed else rest, card)
		end
	end
	table.sort(placed, function(x: Card, y: Card): boolean
		local a, b = M.rank(x.chat) :: string, M.rank(y.chat) :: string
		if a ~= b then
			return a < b
		end
		return x.chat.id < y.chat.id
	end)
	table.move(rest, 1, #rest, #placed + 1, placed)
	return placed
end)

-- The groups in the office's order: as the person ordered them, the ones nobody placed first, oldest first.
M.groups = ui.computed(function(): { roster.Group }
	local out = table.clone(roster.groups:get())
	table.sort(out, function(x: roster.Group, y: roster.Group): boolean
		local a, b = x.orderKey or x.createdAt or "", y.orderKey or y.createdAt or ""
		if a ~= b then
			return a < b
		end
		return x.id < y.id
	end)
	return out
end)

-- The place a group made now takes: after the last one placed by hand, and none while none has been, so it falls in by its age as the others do.
function M.key_for_new_group(): string?
	local last: string? = nil
	for _, g in roster.groups:peek() do
		local key = g.orderKey
		if key and key ~= "" and (last == nil or key > last) then
			last = key
		end
	end
	return if last then rank.between(last, nil) else nil
end

-- The agents in use that are in the group `id`.
function M.members(id: string): { roster.Agent }
	local out: { roster.Agent } = {}
	for _, a in M.live:get() do
		if a.groupId == id then
			table.insert(out, a)
		end
	end
	return out
end

-- What is stopped on the person or went wrong, then what finished and hasn't been looked at.
M.inbox = ui.computed(function(): { Card }
	local out: { Card } = {}
	for _, card in cards:get() do
		if M.asks(card.chat) then
			table.insert(out, card)
		end
	end
	for _, want in { "failed", "done" } do
		for _, card in cards:get() do
			if card.chat.status == want and not M.asks(card.chat) then
				table.insert(out, card)
			end
		end
	end
	return out
end)

-- What agents asked to change about the agents and the person hasn't answered, oldest first.
M.requests = ui.computed(function(): { roster.AgentRequest }
	local out: { roster.AgentRequest } = {}
	for _, r in roster.requests:get().requests or {} do
		if r.status == "pending" then
			table.insert(out, r)
		end
	end
	return out
end)

-- What agents asked to change in the person's accounts in other services and the person hasn't answered, oldest first.
M.writes = ui.computed(function(): { integrations.Request }
	local out: { integrations.Request } = {}
	for _, r in integrations.requests:get().requests or {} do
		if r.status == "pending" then
			table.insert(out, r)
		end
	end
	return out
end)

-- What agents asked to change about this computer's MCP servers and the person hasn't answered, oldest first: the same list Settings → MCP answers.
M.servers = ui.computed(function(): { mcp.Request }
	local out: { mcp.Request } = {}
	for _, r in mcp.now:get().requests or {} do
		if r.status == "pending" then
			table.insert(out, r)
		end
	end
	table.sort(out, function(x: mcp.Request, y: mcp.Request): boolean
		if x.createdAt ~= y.createdAt then
			return x.createdAt < y.createdAt
		end
		return x.id < y.id
	end)
	return out
end)

-- Which chats the host has seen stop on a question or an approval (src/chat.rs follow_asks), by id.
local chat_asks = ui.shared("chat.asks", {} :: { [string]: string })

-- Every other chat stopped on the person, on any device, newest first: a chat of no agent, a subagent's, one no agent's board holds. Answered from Needs you as an agent's is.
M.asking = ui.computed(function(): { Chat }
	local now = sessions.now:get()
	local asked = chat_asks:get()
	local held: { [string]: boolean } = {}
	for _, card in cards:get() do
		held[card.chat.id] = true
	end
	local out: { Chat } = {}
	local seen: { [string]: boolean } = {}
	local function take(c: Chat)
		-- An agent's chat is its agent's to count, on its card, even before the team is heard from: never twice.
		if held[c.id] or seen[c.id] or (c :: any).agent_id then
			return
		end
		if c.status == "input" or asked[c.id] ~= nil then
			seen[c.id] = true
			table.insert(out, c)
		end
	end
	for _, c in now.chats do
		take(c)
	end
	for _, children in now.children or {} do
		for _, c in children do
			take(c)
		end
	end
	table.sort(out, function(x: Chat, y: Chat): boolean
		if x.updated ~= y.updated then
			return (x.updated or 0) > (y.updated or 0)
		end
		return x.id < y.id
	end)
	return out
end)

-- Whether the device a chat runs on is off now, so an answer sent to it arrives once it is back.
function M.chat_offline(c: Chat): boolean
	local now = sessions.now:get()
	return now.state == "ready" and not online(now.devices, c.device)
end

-- How many chats are stopped on the person or went wrong, and how many requests wait for an answer.
M.needing = ui.computed(function(): number
	local n = #M.requests:get() + #M.writes:get() + #M.servers:get() + #M.asking:get()
	for _, card in cards:get() do
		if M.asks(card.chat) or card.chat.status == "failed" then
			n += 1
		end
	end
	return n
end)

function M.device_name(id: string?): string?
	for _, d in sessions.devices:get() do
		if d.id == id then
			return boxes.called(d)
		end
	end
	return nil
end

function M.group(id: string?): roster.Group?
	if not id then
		return nil
	end
	for _, g in roster.groups:get() do
		if g.id == id then
			return g
		end
	end
	return nil
end

local HUES = { "violet", "indigo", "blue", "sky", "cyan", "teal", "emerald", "lime", "amber", "orange", "rose", "pink" }
M.HUES = HUES

-- Where an id starts looking for its colour: the one it always landed on.
local function hue_start(id: string): number
	local sum = 0
	for i = 1, #id do
		sum = (sum * 31 + string.byte(id, i)) % 9973
	end
	return sum % #HUES
end

-- The outline and colour each agent was given, by its id: kept from launch to launch, so an agent keeps its figure whoever comes or goes.
export type Figure = { shape: number, hue: string }
local kept = ui.persist("agent_figures", {} :: { [string]: Figure })
M.figures = kept

-- Gives each agent of the person's and of the team's that has none yet a figure, oldest first: the first outline in its own order no other agent here has, and the first colour no other agent of that outline has (its own colour, when it was given one). Who has one keeps it.
local function cast(list: { { id: string, icon: roster.Icon?, createdAt: string? } }, was: { [string]: Figure }): { [string]: Figure }
	table.sort(list, function(a, b)
		local x, y = a.createdAt or "", b.createdAt or ""
		if x ~= y then
			return x < y
		end
		return a.id < b.id
	end)
	local out: { [string]: Figure } = table.clone(was)
	local shapes: { [number]: number } = {}
	local pairs_: { [string]: boolean } = {}
	local hues: { [string]: number } = {}
	local function take(f: Figure)
		shapes[f.shape] = (shapes[f.shape] or 0) + 1
		pairs_[`{f.shape}:{f.hue}`] = true
		hues[f.hue] = (hues[f.hue] or 0) + 1
	end
	local at: { [string]: number } = {}
	for i, h in HUES do
		at[h] = i
	end
	-- How far a colour is from the nearest one taken, round the wheel `HUES` is (neighbours there look alike), less for each agent that already has it.
	local function apart(h: string): number
		if hues[h] then
			return -hues[h]
		end
		local near = #HUES
		for other in hues do
			local d = math.abs(at[h] - (at[other] or at[h]))
			near = math.min(near, d, #HUES - d)
		end
		return near
	end
	local fresh: { any } = {}
	for _, a in list do
		local f = was[a.id]
		if f then
			local given = if a.icon and a.icon.hue then a.icon.hue else f.hue
			f = if given ~= f.hue then { shape = f.shape, hue = given } else f
			out[a.id] = f
			take(f)
		else
			table.insert(fresh, a)
		end
	end
	local n = ds.AgentCard.SHAPES
	for _, a in fresh do
		local from = ds.AgentCard.seed_of(a.id) % n
		local given = if a.icon and a.icon.hue then a.icon.hue else nil
		local h0 = hue_start(a.id)
		-- The least used outline, first in the agent's own order, with a colour beside it no other has.
		local best, best_n, best_hue = from, math.huge, given or HUES[h0 + 1]
		for i = 0, n - 1 do
			local s = (from + i) % n
			local used = shapes[s] or 0
			if used < best_n then
				local hue: string? = nil
				if given then
					hue = if pairs_[`{s}:{given}`] then nil else given
				else
					local far = -math.huge
					for j = 0, #HUES - 1 do
						local h = HUES[(h0 + j) % #HUES + 1]
						if not pairs_[`{s}:{h}`] and apart(h) > far then
							hue, far = h, apart(h)
						end
					end
				end
				if hue then
					best, best_n, best_hue = s, used, hue
				end
			end
		end
		local f = { shape = best, hue = best_hue }
		out[a.id] = f
		take(f)
	end
	return out
end
M.cast = cast

-- The figure a new agent would be cast with now, beside everyone here, in the colour `hue` if one was picked: what the editor shows before it is made.
local NEW_FIGURE = "~new"
function M.figure_for_new(hue: string?): Figure
	local list: { any } = {}
	for _, a in roster.now:get().agents or {} do
		table.insert(list, a)
	end
	for _, a in team.agents:get() do
		table.insert(list, a)
	end
	table.insert(list, { id = NEW_FIGURE, icon = if hue then { hue = hue } else nil, createdAt = "~" })
	return cast(list, kept:get())[NEW_FIGURE]
end

-- Gives the agent just made the figure it was shown with while it was being made, so it looks as it did.
function M.keep_figure(id: string, f: Figure)
	if kept:peek()[id] then
		local was = kept:peek()[id]
		if was.shape == f.shape and was.hue == f.hue then
			return
		end
	end
	kept:set_key({ id }, f)
	ds.AgentCard.figures:set_key({ id }, f.shape)
end

ui.effect(function()
	local list: { any } = {}
	for _, a in roster.now:get().agents or {} do
		table.insert(list, a)
	end
	for _, a in team.agents:get() do
		table.insert(list, a)
	end
	if #list == 0 then
		return
	end
	local was = kept:peek()
	local out = cast(list, was)
	local changed = false
	local drawn = ds.AgentCard.figures:peek()
	local redraw = false
	local shapes: { [string]: number } = {}
	for id, f in out do
		shapes[id] = f.shape
		-- The sidebar knows a team's agent as `team:<id>`.
		shapes[`team:{id}`] = f.shape
		local o = was[id]
		if not o or o.shape ~= f.shape or o.hue ~= f.hue then
			changed = true
		end
		if drawn[id] ~= f.shape or drawn[`team:{id}`] ~= f.shape then
			redraw = true
		end
	end
	if changed then
		kept:set(out)
	end
	if redraw then
		ds.AgentCard.figures:set(shapes)
	end
end)

-- An agent's own colour: the one it was given, else the one it was cast with (`M.figures`), else one its id always lands on.
function M.hue(a: { id: string, icon: roster.Icon? }): string
	if a.icon and a.icon.hue then
		return a.icon.hue
	end
	local f = kept:get()[a.id]
	if f then
		return f.hue
	end
	return HUES[hue_start(a.id) + 1]
end

return M
