-- What the dock shows of the agents, worked out from the same roster and chats as the agents pages (screens/agents/model), which it only reads: who sits in the strip, what each is doing in a line, whose chat is open beside it, who its call button reaches and how a call stands, and where the strip, the card and the chat panel are in its window.

local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local prefs = require("@app/screens/settings/prefs")

local M = {}

-- The window (src/dock.rs): which edge it stands at, how tall the free part of the screen is (`room`), whether it can be cut to its content, and what the person chose of the sidebar: folded to its rail (`collapsed`), and its size in points (`width`, `height`; 0 for the default).
export type Window = {
	on: boolean,
	available: boolean,
	primary: boolean?,
	edge: string,
	shaped: boolean,
	resizable: boolean?,
	room: number,
	across: number?,
	top: number?,
	collapsed: boolean?,
	width: number?,
	height: number?,
}
M.window = ui.shared("dock", { on = false, available = false, edge = "right", shaped = false, room = 640 } :: Window)
-- Whether the dock's window is the one the person is in.
M.active = ui.shared("dock.active", false)
-- How far the pointer went since a resize grip was pressed, in points, as the host measures it on the desktop (src/dock.rs): the window moves under the pointer as it grows, so its own coordinates can't say.
M.stretch = ui.shared("dock.stretch", { dx = 0, dy = 0, on = false } :: { dx: number, dy: number, on: boolean })

-- Everything is laid out in whole points the window can be told.
-- Air around the sidebar: its shadow, and a gap to the screen's edge so it floats.
M.HALO = 10
M.W = 320
M.W_MIN = 248
M.W_MAX = 520
M.H = 560
M.H_MIN = 260
-- The folded rail: as wide as a face and its ring, a row per agent.
M.RAIL = 56
M.RAIL_ROW = 44
M.HEAD = 44
M.FOOT = 48
-- Faces the rail shows before its list scrolls.
M.MOST = 8
-- The grips the sidebar is resized by: its side towards the middle of the screen, its foot, and their corner.
M.GRIP = 6
M.CORNER = 16

-- The agents in use, the chief first: the order of the office.
M.agents = model.live

-- Whose chat is open in the sidebar (an agent's id, "" for none). `pinned` is the strip's old "keep open", which the sidebar has no use for: it stays for the panel beside a strip.
M.opened = ui.state("dock_opened", "")
M.pinned = ui.state("dock_pinned", false)
-- A task's chat opened from the inbox or the tasks, in place of the agent's own; it counts only while its agent is the one opened.
M.task = ui.state("dock_task", { agent = "", chat = "" })

-- Opens `a`'s chat in the sidebar: its own conversation, or the task `chat` of its.
function M.open(a: roster.Agent, chat: string?)
	ui.batch(function()
		M.task:set({ agent = a.id, chat = chat or "" })
		M.opened:set(a.id)
	end)
end

-- The chat the sidebar shows for the agent opened.
function M.open_chat(): string?
	local a = M.open_agent()
	if not a then
		return nil
	end
	local t = M.task:get()
	if t.agent == a.id and t.chat ~= "" then
		return t.chat
	end
	return a.mainChatId
end

function M.needing(): number
	return model.needing:get()
end

local RANK: { [string]: number } = { needs = 1, failed = 2, working = 3, done = 4 }

local function rank(c: model.Chat): number?
	if model.asks(c) then
		return RANK.needs
	elseif c.status == "failed" then
		return RANK.failed
	elseif c.status == "working" or c.status == "waiting" then
		return RANK.working
	elseif c.status == "done" then
		return RANK.done
	end
	return nil
end

-- The chat that says the most about how an agent is doing: the one that set its mood, the latest of those.
local function telling(a: roster.Agent): model.Chat?
	local best: model.Chat? = nil
	local best_rank = math.huge
	for _, c in sessions.now:get().chats do
		if (c :: any).agent_id == a.id then
			local r = rank(c)
			if r and (r < best_rank or (r == best_rank and best ~= nil and c.updated > best.updated)) then
				best, best_rank = c, r
			end
		end
	end
	return best
end

-- An agent's state in words, as its seat in the office says it.
function M.mood(a: roster.Agent): string
	local s = model.standing_of(a.id)
	return parts.mood_words(s.mood, s.offline)
end

-- What an agent is doing, in a line: what it said it needs, else its state and the task that state comes from.
function M.doing(a: roster.Agent): string
	local s = model.standing_of(a.id)
	local words = parts.mood_words(s.mood, s.offline)
	local c = telling(a)
	if c == nil then
		-- Its role stands beside its name already: the line says how it is.
		return words
	end
	local said = model.note(c)
	if said then
		return said
	elseif c.id == a.mainChatId then
		-- Its own conversation has its name for a title, which says nothing here.
		return words
	end
	return ui.t("dock.doing", { state = words, task = c.title }):get()
end

-- An agent's own conversation, as the chats list has it: the one its panel shows.
function M.main_chat(a: roster.Agent): model.Chat?
	local id = a.mainChatId
	if not id then
		return nil
	end
	for _, c in sessions.now:get().chats do
		if c.id == id then
			return c
		end
	end
	return nil
end

-- Whether a click on the agent's seat opens its chat beside the strip: it has a conversation of its own, and it isn't a cloud machine still being made.
function M.chats_here(a: roster.Agent): boolean
	return a.mainChatId ~= nil and not roster.pending_cloud(a)
end

-- The agent whose chat is open, while it is still in the strip.
function M.open_agent(): roster.Agent?
	local id = M.opened:get()
	if id == "" then
		return nil
	end
	for _, a in M.agents:get() do
		if a.id == id then
			return a
		end
	end
	return nil
end

-- The call the app is in, as the main window's card shows it (src/voice_call.rs): one call, whichever window started it, and it goes on when that window closes.
M.call = ui.shared("voice_call", { phase = "idle" } :: any)
-- The device that speaks and the voice, as the main window's Settings has them now (screens/shell/voice tells the app): the dock keeps no settings of its own.
M.voice = ui.shared("voice_prefs", { host = "", voice = "" } :: { host: string, voice: string })
-- Until a main window has told the app (the app started to the dock alone, or its window never opened), the dock tells it what Settings last kept, so a call from here goes out with the person's device and voice too. Once the app was told, it is the main window's word that counts. A fixture has no app to tell.
ui.effect(function()
	local host, voice = prefs.voice_host:get(), prefs.voice_style:get()
	local told = M.voice:peek()
	if told.host == "" and told.voice == "" and (host ~= "" or voice ~= "") then
		pcall(ui.invoke, "voice.prefs", { host = host, voice = voice })
	end
end)

function M.calling(): boolean
	return M.call:get().phase ~= "idle"
end

-- Whether an agent can be called, by what its own page goes by: in use, with a chat of its own to answer in.
function M.callable(a: roster.Agent): boolean
	return a.archived ~= true and a.mainChatId ~= nil and not roster.pending_cloud(a)
end

-- Who the call button reaches: the chief, as a call that names nobody does, and without a chief the first agent in the strip that can be called.
function M.callee(): roster.Agent?
	local first: roster.Agent? = nil
	for _, a in M.agents:get() do
		if M.callable(a) then
			if a.chief == true then
				return a
			end
			first = first or a
		end
	end
	return first
end

-- Who the call is with, while there is one.
function M.called(): roster.Agent?
	local id = M.call:get().agent
	return if type(id) == "string" then roster.agent(id) else nil
end

-- Whether the strip has a call button: there is a call to end, or somebody to call.
function M.can_call(): boolean
	return M.calling() or M.callee() ~= nil
end

local STATUS: { [string]: boolean } = { listening = true, speaking = true, working = true, awaiting = true, muted = true }

-- How the call stands, in the words of its card in the main window.
function M.call_status(): string
	local s = M.call:get()
	if s.phase == "ending" then
		return ui.t("shell.voice.status.ending"):get()
	elseif s.phase ~= "active" then
		return ui.t("shell.voice.status.connecting"):get()
	end
	local orb = if STATUS[s.orb] then s.orb else "listening"
	return ui.t(`shell.voice.status.{orb}`):get()
end

-- The device that speaks, as Settings has it: the one picked there while it can, else this one.
local function voice_host(): string?
	local chosen = M.voice:peek().host
	if chosen ~= "" then
		for _, d in sessions.devices:peek() do
			local device: any = d
			if d.id == chosen and device.voice == true and not device.cloud and (device.here or device.online) then
				return chosen
			end
		end
	end
	return sessions.here:peek()
end

-- Starts a call with `who` (whoever the button reaches when nobody is named), or ends the one there is. The same request the agents pages make.
function M.toggle_call(failed: (err: any) -> (), who: roster.Agent?)
	local args: { [string]: any }
	if M.calling() then
		args = { op = "stop" }
	else
		local a = who or M.callee()
		if not a then
			return
		end
		local style = M.voice:peek().voice
		args = { op = "start", host = voice_host(), voice = if style == "" then nil else style, agent = a.id }
	end
	local ok, pending = pcall(ui.call, "voice.call", args)
	if ok then
		pending:after(function() end, failed)
	end
end

export type Rect = { x: number, y: number, w: number, h: number }
export type Layout = {
	-- The window, in points.
	w: number,
	h: number,
	-- The sidebar, or its rail, inside the window's air.
	panel: Rect,
	collapsed: boolean,
}

-- The sidebar's size as the person left it, kept inside what it may be and the room the screen has.
function M.size(win: Window, live: { w: number, h: number }?): (number, number)
	local w = if live then live.w elseif type(win.width) == "number" and win.width > 0 then win.width else M.W
	local h = if live then live.h elseif type(win.height) == "number" and win.height > 0 then win.height else M.H
	local tallest = math.max(M.H_MIN, (win.room or M.H) - 2 * M.HALO)
	local across = win.across or 0
	local widest = if across > 0 then math.clamp(across - 2 * M.HALO, M.W_MIN, M.W_MAX) else M.W_MAX
	return math.floor(math.clamp(w, M.W_MIN, widest)), math.floor(math.clamp(h, M.H_MIN, tallest))
end

-- The size a resize grip asks for: `start` changed by how far the pointer went, towards the middle of the screen growing it.
function M.stretched(start: { w: number, h: number }, dx: number, dy: number, edge: string, axes: string): { w: number, h: number }
	local w, h = start.w, start.h
	if string.find(axes, "x", 1, true) then
		w = start.w + (if edge == "left" then dx else -dx)
	end
	if string.find(axes, "y", 1, true) then
		h = start.h + dy
	end
	return { w = math.clamp(w, M.W_MIN, M.W_MAX), h = math.max(M.H_MIN, h) }
end

-- The rail's height for `count` faces: its head, the inbox, the faces up to the most it shows, and the call.
function M.rail_h(count: number, needs: boolean, call: boolean, room: number): number
	local rows = math.min(count, M.MOST) + (if needs then 1 else 0) + (if call then 1 else 0)
	local want = M.HEAD + rows * M.RAIL_ROW + 8
	return math.floor(math.clamp(want, M.HEAD + M.RAIL_ROW, math.max(M.HEAD + M.RAIL_ROW, room - 2 * M.HALO)))
end

-- Where everything is: the sidebar (or its rail) with air around it, the window just as large.
function M.layout(win: Window, collapsed: boolean, size: { w: number, h: number }?, rail: { count: number, needs: boolean, call: boolean }?): Layout
	local pw, ph
	if collapsed then
		local r = rail or { count = 0, needs = false, call = false }
		pw, ph = M.RAIL, M.rail_h(r.count, r.needs, r.call, win.room or M.H)
	else
		pw, ph = M.size(win, size)
	end
	return {
		w = pw + 2 * M.HALO,
		h = ph + 2 * M.HALO,
		panel = { x = M.HALO, y = M.HALO, w = pw, h = ph },
		collapsed = collapsed,
	}
end

-- What the window is cut to: the sidebar and its air, all of it, so its shadow is drawn and a grip at its side is reached.
function M.solid(l: Layout): { Rect }
	return { { x = 0, y = 0, w = l.w, h = l.h } }
end

-- What waits for the person, as the inbox lists it: what an agent stopped on them for, then what went wrong.
M.inbox = ui.computed(function(): { model.Card }
	local out: { model.Card } = {}
	for _, card in model.inbox:get() do
		if model.asks(card.chat) or card.chat.status == "failed" then
			table.insert(out, card)
		end
	end
	return out
end)

-- What of an agent's own tasks waits for the person, each its own chat: listed under its row, so a click there opens that task where it waits, and its row's line needn't name it again.
function M.waiting_tasks(a: roster.Agent): { model.Card }
	local out: { model.Card } = {}
	for _, card in M.inbox:get() do
		if card.agent.id == a.id and card.chat.id ~= a.mainChatId then
			table.insert(out, card)
		end
	end
	return out
end

-- What the agents are at now, newest first: each task at work, not their own conversations.
M.working = ui.computed(function(): { model.Card }
	local out: { model.Card } = {}
	for _, card in model.tasks:get() do
		local s = card.chat.status
		if not card.main and (s == "working" or s == "waiting") and not model.asks(card.chat) then
			table.insert(out, card)
		end
	end
	table.sort(out, function(x: model.Card, y: model.Card): boolean
		if x.chat.updated ~= y.chat.updated then
			return x.chat.updated > y.chat.updated
		end
		return x.chat.id < y.chat.id
	end)
	return out
end)

-- The requests the agents made that the inbox answers in the main window: what the dock can't answer itself.
function M.requests(): number
	return #model.requests:get() + #model.writes:get() + #model.servers:get()
end

-- An agent as the main window's sidebar shows it (ds.AgentRow): its face, how it is doing and a line of what it is at.
function M.row(a: roster.Agent): any
	local st = model.standing_of(a.id)
	local latest: number? = nil
	for _, c in sessions.now:get().chats do
		if (c :: any).agent_id == a.id and (latest == nil or c.updated > latest) then
			latest = c.updated
		end
	end
	return {
		id = a.id,
		name = a.name,
		role = a.role,
		hue = model.hue(a),
		emoji = if a.icon then a.icon.emoji else nil,
		image = if a.icon then a.icon.image else nil,
		chief = a.chief,
		status = parts.status(a.id),
		time = latest,
		-- With its waiting tasks listed under it, the line only says how it is.
		line = if #M.waiting_tasks(a) > 0 then parts.mood_words(st.mood, st.offline) else M.doing(a),
		needs = st.needs,
	}
end

return M
