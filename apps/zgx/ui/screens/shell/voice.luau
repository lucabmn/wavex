-- The voice agent: a spoken call with Codex that works across chats, as the phones have it (src/voice_call.rs runs it; this computer owns the microphone and speaker). The sidebar's foot starts one; its card, under the title bar at the right, has the orb, who is speaking, the last words, and mute, transcript and end. The call goes on with the card put away, a small orb standing where it was to bring it back.

-- A call can be with one of the person's agents: the chief, when there is one, for a call that names nobody, and any agent from its page, its seat or the head of its main chat. The card then carries that agent's face and name, and the voice is its.

local ds = require("@ds")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local route = require("@app/screens/shell/route")
local prefs = require("@app/screens/settings/prefs")
local locale = require("@ds/locale")

local M = {}

M.state = ui.shared("voice_call", { phase = "idle" } :: any)
M.open = ui.state("shell_voice_open", false)

-- The device that speaks and the voice, told to the app as Settings has them and again whenever they change: the dock calls with them, and keeps no settings of its own. A fixture has no app to tell.
ui.effect(function()
	pcall(ui.invoke, "voice.prefs", { host = prefs.voice_host:get(), voice = prefs.voice_style:get() })
end)
local told = ui.state("shell_voice_told", 0)
local seconds = ui.state("shell_voice_seconds", 0)

M.CARD_W = 264
M.ORB = 128

local STATUS: { [string]: string } = {
	connecting = "shell.voice.status.connecting",
	listening = "shell.voice.status.listening",
	speaking = "shell.voice.status.speaking",
	working = "shell.voice.status.working",
	awaiting = "shell.voice.status.awaiting",
	muted = "shell.voice.status.muted",
	ending = "shell.voice.status.ending",
}
local ENDED: { [string]: string } = {
	microphoneDenied = "shell.voice.ended.microphone_denied",
	audioUnavailable = "shell.voice.ended.audio_unavailable",
	runtimeMissing = "shell.voice.ended.runtime_missing",
	signInRequired = "shell.voice.ended.sign_in_required",
	usageUnavailable = "shell.voice.ended.usage_unavailable",
	busy = "shell.voice.ended.busy",
	hostUnavailable = "shell.voice.ended.host_unavailable",
	hostIncompatible = "shell.voice.ended.host_incompatible",
	connectionLost = "shell.voice.ended.connection_lost",
	updateHost = "shell.voice.ended.update_host",
	calleeUnavailable = "shell.voice.ended.callee_unavailable",
}

function M.live(): boolean
	return M.state:get().phase ~= "idle"
end

function M.hosts(): { sessions.Device }
	local list = {}
	for _, d in sessions.devices:get() do
		local device: any = d
		if device.voice == true and not device.cloud and (device.here or device.online) then
			table.insert(list, d)
		end
	end
	return list
end

local function host(): string?
	local chosen = prefs.voice_host:peek()
	if chosen ~= "" then
		for _, d in M.hosts() do
			if d.id == chosen then
				return chosen
			end
		end
	end
	return sessions.here:peek()
end

local function failed(err: any)
	local why = if type(err) == "table" and err.message then tostring(err.message) else tostring(err)
	ds.toast.show {
		title = locale.s("shell.voice.ended.title"),
		body = if why == "offline" then locale.s(ENDED.hostUnavailable) else why,
		tone = "warning",
	}
end

local function ask(args: { [string]: any }, after: (() -> ())?)
	local ok, pending = pcall(ui.call, "voice.call", args)
	if not ok then
		return
	end
	pending:after(function()
		if after then
			after()
		end
	end, failed)
end

-- Who the call is with: the agent it asked for, then the one the voice device says answers. Nobody is Codex's own voice session, as before agents could be called.
function M.callee(): roster.Agent?
	local id = M.state:get().agent
	return if type(id) == "string" then roster.agent(id) else nil
end

-- Who a call that names nobody reaches: the chief, once it has a chat to hand to (the voice device decides the same way).
function M.chief(): roster.Agent?
	for _, a in roster.agents:get() do
		if a.chief == true and a.archived ~= true and a.mainChatId ~= nil then
			return a
		end
	end
	return nil
end

-- The agent whose main chat is the open one: the chat's head can call it.
function M.here(): roster.Agent?
	local at: any = route.current:get()
	if at.name ~= "session" or at.session == nil then
		return nil
	end
	for _, a in roster.agents:get() do
		if a.mainChatId == at.session and a.archived ~= true then
			return a
		end
	end
	return nil
end

function M.start()
	if not M.live() then
		local style = prefs.voice_style:peek()
		ask({ op = "start", host = host(), voice = if style == "" then nil else style })
	end
	M.open:set(true)
end

-- Calls one agent, or whoever's chat `chat` is. One call at a time: a call with somebody else ends for this one.
function M.call(target: { agent: string?, chat: string? })
	local with = M.state:peek().agent
	if not (M.live() and target.agent ~= nil and with == target.agent) then
		local style = prefs.voice_style:peek()
		ask({ op = "start", host = host(), voice = if style == "" then nil else style, agent = target.agent, chat = target.chat })
	end
	M.open:set(true)
end

function M.stop()
	ask({ op = "stop" })
end

function M.mute(muted: boolean)
	ask({ op = "mute", muted = muted })
end

function M.transcript()
	local chat = M.state:peek().chat
	if type(chat) ~= "string" then
		return
	end
	ask({ op = "transcript", chat = chat }, function()
		M.open:set(false)
		route.open_session(chat)
	end)
end

function M.toggle()
	if M.live() then
		M.open:set(not M.open:peek())
	else
		M.start()
	end
end

function M.status(): string
	local s = M.state:get()
	if s.phase == "ending" then
		return locale.s(STATUS.ending)
	elseif s.phase ~= "active" then
		return locale.s(STATUS.connecting)
	end
	return locale.s(STATUS[s.orb] or STATUS.listening)
end

function M.clock(): string
	local n = seconds:get()
	return string.format("%d:%02d", n // 60, n % 60)
end

ui.effect(function()
	local since = M.state:get().since
	if type(since) ~= "number" then
		seconds:set(0)
		return
	end
	local function count()
		seconds:set(math.max(0, (ui.now() - since) // 1000))
	end
	count()
	ui.every(1000, count)
end)

ui.effect(function()
	local s = M.state:get()
	if s.phase ~= "idle" then
		return
	end
	if M.open:peek() then
		M.open:set(false)
	end
	local serial = s.serial or 0
	if s.ended == nil or serial == told:peek() then
		return
	end
	told:set(serial)
	ds.toast.show {
		title = locale.s("shell.voice.ended.title"),
		body = locale.s(ENDED[s.ended] or ENDED.connectionLost),
		tone = "warning",
		key = "voice-ended",
	}
end)

-- The sidebar's foot starts a call and, while one lasts, says its state and brings the card back. (Both ends of the title bar are measured to the controls they hold, so the call's button isn't there.)
function M.Row(): Node
	return ui.row {
		w_full = true,
		shrink = 0,
		pb = "$space.1",
		-- Laid out like a sidebar row: the glyph centred in the row's 30 slot, the words where every row's words start.
		ds.Button {
			id = "sidebar-voice",
			tone = "ghost",
			size = "sm",
			w_full = true,
			h = ui.raw(30, "a sidebar row's height (ds/sidebar's SLOT)"),
			px = 0,
			gap = 0,
			justify = "start",
			on_click = M.toggle,
			ui.row {
				shrink = 0,
				w = ui.raw(30, "a sidebar row's glyph slot (ds/sidebar's SLOT)"),
				items = "center",
				justify = "center",
				ui.show(M.live, function(): Node
					return ds.Orb { id = "sidebar-voice-orb", preset = "inline", size = ui.raw(16, "the orb at the row's glyph size") }
				end, ds.Icon { name = "waveform", size = 16 }),
			},
			function(): string
				if M.live() then
					return M.status()
				end
				local chief = M.chief()
				return if chief then locale.s("shell.voice.agent.start", { name = chief.name }) else locale.s("shell.voice.start")
			end,
		},
	}
end

local function caption(): Node
	local function said(): string
		return M.state:get().caption or ""
	end
	return ui.column {
		id = "voice-caption",
		w_full = true,
		gap = "$space.1",
		items = "center",
		ui.show(function(): boolean
			return said() ~= ""
		end, ui.column {
			w_full = true,
			gap = "$space.1",
			items = "center",
			ds.Text {
				function(): string
					if M.state:get().speaker == "user" then
						return locale.s("shell.voice.you")
					end
					local a = M.callee()
					return if a then a.name else locale.s("shell.voice.codex")
				end,
				style = "caption",
				tone = "tertiary",
				literal = true,
			},
			ui.text {
				said,
				w_full = true,
				align = "center",
				text_size = "$font.size.sm",
				color = "$text.primary",
				lines = 4,
			},
		}, ds.Text {
			function(): string
				local active = M.state:get().phase == "active"
				local a = M.callee()
				if a then
					return locale.s(if active then "shell.voice.agent.hint" else "shell.voice.agent.connecting_hint", { name = a.name })
				end
				return locale.s(if active then "shell.voice.hint" else "shell.voice.connecting_hint")
			end,
			style = "caption",
			tone = "tertiary",
			align = "center",
		}),
	}
end

local function controls(): Node
	local function muted(): boolean
		return M.state:get().muted == true
	end
	local function awaiting(): boolean
		return M.state:get().work == "awaiting"
	end
	return ui.row {
		w_full = true,
		items = "center",
		justify = "between",
		gap = "$space.2",
		ui.row {
			items = "center",
			gap = "$space.1",
			ds.IconButton {
				id = "voice-mute",
				label = function(): string
					return locale.s(if muted() then "shell.voice.unmute" else "shell.voice.mute")
				end,
				icon = function(): any
					return if muted() then "microphone-off" else "microphone"
				end,
				lit = muted,
				disabled = function(): boolean
					return M.state:get().phase ~= "active"
				end,
				on_click = function()
					M.mute(not muted())
				end,
			},
			ui.div {
				relative = true,
				ds.Button {
					id = "voice-transcript",
					tone = "ghost",
					size = "sm",
					disabled = function(): boolean
						return type(M.state:get().chat) ~= "string"
					end,
					on_click = M.transcript,
					function(): string
						if not awaiting() then
							return locale.s("shell.voice.transcript")
						end
						local a = M.callee()
						return if a then locale.s("shell.voice.agent.answer", { name = a.name }) else locale.s("shell.voice.answer")
					end,
				},
				ui.show(awaiting, ui.div {
					id = "voice-awaiting",
					absolute = true,
					right = 0,
					top = 0,
					w = "$space.2",
					h = "$space.2",
					rounded = "$radius.full",
					bg = "$wavex.status.working",
					pointer_events = "none",
				}),
			},
		},
		ds.Button {
			id = "voice-end",
			tone = "danger",
			size = "sm",
			on_click = M.stop,
			ds.Icon { name = "phone-down", size = 16 },
			ui.t("shell.voice.end"),
		},
	}
end

local function pill(): Node
	return ui.show(M.live, function(): Node
		return ui.row(ds.glass({
			id = "voice-pill",
			role = "button",
			label = M.status,
			absolute = true,
			right = ds.island.metrics().inset,
			top = ui.raw(38 + ds.island.metrics().inset, "under the title bar"),
			p = "$space.1",
			rounded = "$radius.full",
			cursor = "pointer",
			on_click = function()
				M.open:set(true)
			end,
			ds.Orb { id = "voice-pill-orb", preset = "avatar", size = ui.raw(28, "the call's orb, small, where its card opens") },
		}))
	end)
end

function M.Card(): Node
	return ui.show(function(): boolean
		return M.open:get() and M.live()
	end, function(): Node
		return ui.column(ds.glass({
			id = "voice-card",
			role = "group",
			label = ui.t("shell.voice.title"),
			absolute = true,
			right = ds.island.metrics().inset,
			top = ui.raw(38 + ds.island.metrics().inset, "under the title bar"),
			w = M.CARD_W,
			p = "$space.4",
			gap = "$space.3",
			items = "center",
			on_key = function(e: any): boolean
				if e.key == "Escape" then
					M.open:set(false)
					return true
				end
				return false
			end,
			ui.row {
				w_full = true,
				items = "center",
				justify = "between",
				ds.Text { M.status, id = "voice-status", style = "label", tone = "secondary" },
				ds.Text { M.clock, id = "voice-clock", style = "caption", tone = "tertiary", tabular = true },
			},
			ui.show(function(): boolean
				return M.callee() ~= nil
			end, function(): Node
				return ui.row {
					id = "voice-callee",
					max_w = M.CARD_W - 32,
					items = "center",
					gap = "$space.2",
					ds.Tile {
						size = 20,
						label = function(): string?
							local a = M.callee()
							return if a then a.name else nil
						end,
						hue = function(): string?
							local a = M.callee()
							return if a then model.hue(a) else nil
						end,
						emoji = function(): string?
							local a = M.callee()
							return if a and a.icon then a.icon.emoji else nil
						end,
					},
					ds.Text {
						function(): string
							local a = M.callee()
							return if a then a.name else ""
						end,
						style = "label",
						truncate = true,
						literal = true,
					},
				}
			end),
			ds.Orb { id = "voice-orb", preset = "hero", size = M.ORB, label = M.status },
			caption(),
			controls(),
		}))
	end, pill())
end

return M
