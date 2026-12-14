-- What the dock shows of the agents, worked out from the same roster and chats as the agents pages (screens/agents/model), which it only reads: who is in the strip, what each is doing in a line, who its call button reaches and how a call stands, and where the strip's parts are in its window.

local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local prefs = require("@app/screens/settings/prefs")

local M = {}

-- The window (src/dock.rs): which edge it stands at, how tall it may be, and whether it can be cut to its content, which is what leaves room beside the strip for the card.
export type Window = { on: boolean, available: boolean, edge: string, shaped: boolean, room: number }
M.window = ui.shared("dock", { on = false, available = false, edge = "right", shaped = false, room = 640 } :: Window)

-- Everything is laid out in whole points the window can be told: no padding or gap takes part in it.
M.MARGIN = 8
M.FACE = 36
M.ROW = 44
M.STRIP = 52
M.GRIP = 18
M.FOOT = 8
M.GAP = 8
M.CARD_W = 240
M.CARD_H = 72

-- The agents in use, the chief first: the order of the office.
M.agents = model.live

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

-- Who the call button reaches: the chief, as a call that names nobody does, and without a chief the first agent in the strip. Only one that can be called, by what its own page goes by: in use, with a chat of its own to answer in.
function M.callee(): roster.Agent?
	local first: roster.Agent? = nil
	for _, a in M.agents:get() do
		if a.archived ~= true and a.mainChatId ~= nil and not roster.pending_cloud(a) then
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

-- Starts the call with whoever the button reaches, or ends the one there is. The same request the agents pages make.
function M.toggle_call(failed: (err: any) -> ())
	local args: { [string]: any }
	if M.calling() then
		args = { op = "stop" }
	else
		local a = M.callee()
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
export type Layout = { w: number, h: number, strip: Rect, list_h: number, needs: boolean, call: boolean, card_x: number }

-- Where everything is for `count` agents, in the window's points. With a call button the foot is a row taller.
function M.layout(count: number, needs: boolean, win: Window, call: boolean?): Layout
	local head = M.GRIP + (if needs then M.ROW else 0)
	local foot = M.FOOT + (if call then M.ROW else 0)
	local want = head + count * M.ROW + foot
	local most = math.max(head + M.ROW + foot, win.room - 2 * M.MARGIN)
	local strip_h = math.min(want, most)
	local w = M.MARGIN + M.STRIP + (if win.shaped then M.GAP + M.CARD_W else 0)
	local h = if win.shaped then math.max(strip_h, M.CARD_H) else strip_h
	local left = win.edge == "left"
	local strip_x = if left then M.MARGIN else w - M.MARGIN - M.STRIP
	return {
		w = w,
		h = h,
		strip = { x = strip_x, y = (h - strip_h) // 2, w = M.STRIP, h = strip_h },
		list_h = strip_h - head - foot,
		needs = needs,
		call = call == true,
		card_x = if left then strip_x + M.STRIP + M.GAP else strip_x - M.GAP - M.CARD_W,
	}
end

-- Where the card stands for the row `index` of the strip (0 is the count of what needs the person): level with its row, kept inside the window.
function M.card_y(l: Layout, index: number): number
	local row_top = l.strip.y + M.GRIP + (if l.needs then index * M.ROW else (index - 1) * M.ROW)
	local y = row_top + (M.ROW - M.CARD_H) // 2
	return math.clamp(y, 0, math.max(0, l.h - M.CARD_H))
end

-- Where the card stands for the call button, which is the strip's last row.
function M.call_card_y(l: Layout): number
	local row_top = l.strip.y + l.strip.h - M.FOOT - M.ROW
	return math.clamp(row_top + (M.ROW - M.CARD_H) // 2, 0, math.max(0, l.h - M.CARD_H))
end

return M
