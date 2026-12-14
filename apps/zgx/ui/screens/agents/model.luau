-- What the agents pages show, worked out from the roster and the chats: each agent's tasks and how it is doing, the board's lanes, and what needs the person.

local integrations = require("@account/integrations")
local mcp = require("@account/mcp")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local rank = require("@app/screens/agents/rank")

local M = {}

export type Chat = sessions.Chat
-- How an agent is doing, by the chat of its that most wants attention.
export type Mood = "needs" | "failed" | "working" | "done" | "idle"
export type Standing = { mood: Mood, tasks: { Chat }, open: number, needs: number, working: number, offline: boolean }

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

-- Every agent's standing, by its id.
M.standing = ui.computed(function(): { [string]: Standing }
	local now = sessions.now:get()
	local by: { [string]: { Chat } } = {}
	for _, c in now.chats do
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
		local open, needs, working = 0, 0, 0
		for _, c in chats do
			if M.asks(c) then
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
			needs = needs,
			working = working,
			offline = now.state == "ready" and not online(now.devices, a.runDeviceId or a.homeDeviceId),
		}
	end
	return out
end)

local NOTHING: Standing = { mood = "idle", tasks = {}, open = 0, needs = 0, working = 0, offline = false }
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
	for _, c in sessions.now:get().chats do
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

-- How many chats are stopped on the person or went wrong, and how many requests wait for an answer.
M.needing = ui.computed(function(): number
	local n = #M.requests:get() + #M.writes:get() + #M.servers:get()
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
			return d.name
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

-- An agent's own colour: the one it was given, or one its id always lands on.
function M.hue(a: { id: string, icon: roster.Icon? }): string
	if a.icon and a.icon.hue then
		return a.icon.hue
	end
	local sum = 0
	for i = 1, #a.id do
		sum = (sum * 31 + string.byte(a.id, i)) % 9973
	end
	return HUES[sum % #HUES + 1]
end

return M
