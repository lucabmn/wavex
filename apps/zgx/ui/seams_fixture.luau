-- The transcript's switch lines (screens/chat/seams): an account changed at its limit ("limit:…"), the chat moved to another device ("move:<device>:…"), and the usual change of agent. Names are made up.

ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local T = require("@ds/transcript")
local seams = require("@app/screens/chat/seams")
local stub = require("@app/move_chat_stub")
local move_chat = require("@account/move_chat") :: any

move_chat.devices = function(): { any }
	return stub.devices()
end

ui.command { id = "theme_light", title = "Light", run = function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-light")
end }

local function said(id: string, role: string, text: string): any
	return { id = id, role = role, text = text, copy = text, blocks = if role == "assistant" then { { id = `{id}:t`, kind = "text", text = text } } else nil }
end

local messages = ui.state("seams_messages", {
	said("u1", "user", "Run the slow suite and tell me what fails."),
	said("a1", "assistant", "Two tests fail, both in the date helpers."),
	{ id = "limit:7f2", role = "switch", text = "", from = "Work", to = "Home" },
	said("a2", "assistant", "Fixed both; the suite passes now."),
	{ id = "move:studio:9c1", role = "switch", text = "", from = "MacBook Pro", to = "Studio" },
	said("u2", "user", "Now run it on this machine too."),
	{ id = "switch:3", role = "switch", text = "", from = "Claude Code", to = "Codex", from_mark = "claude", to_mark = "openai" },
	said("a3", "assistant", "It passes here as well."),
} :: { any })

-- The transcript keeps state of its own: it is built in a component.
return ui.component(function(): Node
	return ui.column {
		id = "page",
		w_full = true,
		h_full = true,
		bg = "$wavex.window",
		items = "center",
		px = "$space.8",
		ui.column {
			w_full = true,
			max_w = 760,
			h_full = true,
			T.Transcript {
				messages = messages,
				seam = seams.of,
			},
		},
	}
end)({})
