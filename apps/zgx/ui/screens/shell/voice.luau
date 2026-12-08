-- The voice agent: a spoken call with Codex that works across chats, as the phones have it (src/voice_call.rs runs it; this computer owns the microphone and speaker). The sidebar's foot starts one; its card, under the title bar at the right, has the orb, who is speaking, the last words, and mute, transcript and end. The call goes on with the card put away, a small orb standing where it was to bring it back.

local ds = require("@ds")
local sessions = require("@account/sessions")
local route = require("@app/screens/shell/route")
local prefs = require("@app/screens/settings/prefs")
local locale = require("@ds/locale")

local M = {}

M.state = ui.shared("voice_call", { phase = "idle" } :: any)
M.open = ui.state("shell_voice_open", false)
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

function M.start()
	if not M.live() then
		local style = prefs.voice_style:peek()
		ask({ op = "start", host = host(), voice = if style == "" then nil else style })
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
		ds.Button {
			id = "sidebar-voice",
			tone = "ghost",
			size = "sm",
			on_click = M.toggle,
			ui.show(M.live, function(): Node
				return ds.Orb { id = "sidebar-voice-orb", preset = "inline", size = ui.raw(16, "the orb at the row's glyph size") }
			end, ds.Icon { name = "waveform", size = 16 }),
			function(): string
				return if M.live() then M.status() else locale.s("shell.voice.start")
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
					return locale.s(if M.state:get().speaker == "user" then "shell.voice.you" else "shell.voice.codex")
				end,
				style = "caption",
				tone = "tertiary",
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
				return locale.s(if M.state:get().phase == "active" then "shell.voice.hint" else "shell.voice.connecting_hint")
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
						return locale.s(if awaiting() then "shell.voice.answer" else "shell.voice.transcript")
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
			ds.Orb { id = "voice-orb", preset = "hero", size = M.ORB, label = M.status },
			caption(),
			controls(),
		}))
	end, pill())
end

return M
