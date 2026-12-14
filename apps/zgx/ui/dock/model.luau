-- What the dock shows of the agents, worked out from the same roster and chats as the agents pages (screens/agents/model), which it only reads: who sits in the strip, what each is doing in a line, whose chat is open beside it, who its call button reaches and how a call stands, and where the strip, the card and the chat panel are in its window.

local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local prefs = require("@app/screens/settings/prefs")

local M = {}

-- The window (src/dock.rs): which edge it stands at, how tall the free part of the screen is (`room`), how far the strip's top stands below that part's top (`top`), and whether it can be cut to its content, which is what leaves room beside the strip for the card and the panel.
export type Window = { on: boolean, available: boolean, edge: string, shaped: boolean, room: number, top: number? }
M.window = ui.shared("dock", { on = false, available = false, edge = "right", shaped = false, room = 640 } :: Window)
-- Whether the dock's window is the one the person is in: the panel lets go of the keyboard when it isn't.
M.active = ui.shared("dock.active", false)

-- Everything is laid out in whole points the window can be told.
M.MARGIN = 8
M.STRIP = 64
-- A seat, the count and the call are the lg step, 40 round; a face sits in its seat with a 2 ring for the open one's edge.
M.SEAT = 40
M.FACE = 36
M.ROW = 54
M.GRIP = 22
M.FOOT = 5
-- Seats the strip shows before its list scrolls.
M.MOST = 8
M.GAP = 10
M.CARD_W = 232
M.CARD_H = 60
M.PANEL_W = 380
M.PANEL_H = 560
M.PANEL_GAP = 18
-- Room around the panel for its shadow, inside what the window is cut to.
M.HALO = 14
-- Where the panel's head is level with the seat it belongs to: the middle of its avatar.
M.PANEL_ALIGN = 32

-- The agents in use, the chief first: the order of the office.
M.agents = model.live

-- Whose chat is open beside the strip (an agent's id, "" for none), and whether it stays open when the person clicks elsewhere.
M.opened = ui.state("dock_opened", "")
M.pinned = ui.state("dock_pinned", false)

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
		return if s.mood == "idle" and not s.offline and a.role and a.role ~= "" then a.role else words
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
	w: number,
	h: number,
	strip: Rect,
	list_h: number,
	needs: boolean,
	call: boolean,
	card_x: number,
	-- Where the panel is, while one is open.
	panel: Rect?,
}
-- The open panel's seat: its place in the strip from 1, and how far the list is scrolled.
export type Open = { index: number, scrolled: number }

-- The strip's height for `count` seats, and the list's within it, kept inside the room there is.
local function heights(count: number, needs: boolean, win: Window, call: boolean): (number, number, number)
	local head = M.GRIP + (if needs then M.ROW else 0)
	local foot = M.FOOT + (if call then M.ROW else 0)
	-- More than it shows, half a seat more says the list goes on.
	local seats = if count > M.MOST then M.MOST * M.ROW + M.ROW // 2 else count * M.ROW
	local want = head + seats + foot
	local most = math.max(head + M.ROW + foot, win.room - 2 * M.MARGIN)
	local strip_h = math.min(want, most)
	return strip_h, head, strip_h - head - foot
end

-- Where everything is for `count` agents, in the window's points. With a call button the foot is a row taller. With a panel open the window grows to hold it: beside the strip on the side towards the middle of the screen, level with its seat, kept inside the free part of the screen.
function M.layout(count: number, needs: boolean, win: Window, call: boolean?, open: Open?): Layout
	local strip_h, head, list_h = heights(count, needs, win, call == true)
	local left = win.edge == "left"
	if open == nil then
		local w = M.MARGIN + M.STRIP + (if win.shaped then M.GAP + M.CARD_W else 0)
		local h = if win.shaped then math.max(strip_h, M.CARD_H) else strip_h
		local strip_x = if left then M.MARGIN else w - M.MARGIN - M.STRIP
		return {
			w = w,
			h = h,
			strip = { x = strip_x, y = (h - strip_h) // 2, w = M.STRIP, h = strip_h },
			list_h = list_h,
			needs = needs,
			call = call == true,
			card_x = if left then strip_x + M.STRIP + M.GAP else strip_x - M.GAP - M.CARD_W,
			panel = nil,
		}
	end
	local room = math.max(win.room, strip_h)
	local panel_h = math.max(200, math.min(M.PANEL_H, room - 2 * M.HALO))
	-- Where the strip's top is below the free part's top; a window that doesn't say stands it in the middle.
	local top = if type(win.top) == "number" then win.top else (room - strip_h) // 2
	-- The seat's middle, from the strip's top, as far as the list shows it.
	local seat = head + (open.index - 1) * M.ROW + M.ROW // 2 - open.scrolled
	seat = math.clamp(seat, head + M.ROW // 2, head + math.max(M.ROW, list_h) - M.ROW // 2)
	local lowest = -top + M.HALO
	local highest = math.max(lowest, -top + room - M.HALO - panel_h)
	local at = math.clamp(seat - M.PANEL_ALIGN, lowest, highest)
	local from = math.min(0, at - M.HALO)
	local to = math.max(strip_h, at + panel_h + M.HALO)
	local strip_x, panel_x, w
	if left then
		strip_x = M.MARGIN
		panel_x = M.MARGIN + M.STRIP + M.PANEL_GAP
		w = panel_x + M.PANEL_W + M.HALO
	else
		panel_x = M.HALO
		strip_x = M.HALO + M.PANEL_W + M.PANEL_GAP
		w = strip_x + M.STRIP + M.MARGIN
	end
	return {
		w = w,
		h = to - from,
		strip = { x = strip_x, y = -from, w = M.STRIP, h = strip_h },
		list_h = list_h,
		needs = needs,
		call = call == true,
		card_x = if left then strip_x + M.STRIP + M.GAP else strip_x - M.GAP - M.CARD_W,
		panel = { x = panel_x, y = at - from, w = M.PANEL_W, h = panel_h },
	}
end

-- What the window is cut to: the strip, and the panel with room for its shadow, or the card.
function M.solid(l: Layout, card: Rect?): { Rect }
	local out: { Rect } = { l.strip }
	if l.panel then
		local p = l.panel
		local x, y = math.max(0, p.x - M.HALO), math.max(0, p.y - M.HALO)
		table.insert(out, { x = x, y = y, w = math.min(l.w, p.x + p.w + M.HALO) - x, h = math.min(l.h, p.y + p.h + M.HALO) - y })
	elseif card then
		table.insert(out, card)
	end
	return out
end

-- Where the card stands for the row `index` of the strip (0 is the count of what needs the person): level with its row, kept inside the window.
function M.card_y(l: Layout, index: number, scrolled: number?): number
	local head = l.strip.y + M.GRIP
	local row_top = if l.needs and index == 0 then head else head + (if l.needs then M.ROW else 0) + (index - 1) * M.ROW - (scrolled or 0)
	local y = row_top + (M.ROW - M.CARD_H) // 2
	return math.clamp(y, 0, math.max(0, l.h - M.CARD_H))
end

-- Where the card stands for the call button, which is the strip's last row.
function M.call_card_y(l: Layout): number
	local row_top = l.strip.y + l.strip.h - M.FOOT - M.ROW
	return math.clamp(row_top + (M.ROW - M.CARD_H) // 2, 0, math.max(0, l.h - M.CARD_H))
end

return M
