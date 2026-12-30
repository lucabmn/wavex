-- A chat while it moves to another device (screens/chat/move): the calm line above the composer, the composer held with its draft kept, and the transcript's "Moved to Studio" once it has; on ui/move_chat_stub.luau.
-- `move.at.<state>` puts the move in that state (`sending` half way); `move.none` ends it; `move.failed_detail` fails with the device's own words.

ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local Composer = require("@ds/composer")
local stub = require("@app/move_chat_stub")
local move_chat = require("@account/move_chat") :: any
local move = require("@app/screens/chat/move")

move_chat.devices = function(): { any }
	return stub.devices()
end

local function command(id: string, run: () -> ())
	ui.command { id = `move.{id}`, title = `move.{id}`, run = run }
end
command("at.preparing", function()
	stub.at("preparing")
end)
command("at.sending", function()
	stub.at("sending", 18 * 1024 * 1024, 40 * 1024 * 1024)
end)
command("at.applying", function()
	stub.at("applying", 40 * 1024 * 1024, 40 * 1024 * 1024)
end)
command("at.failed", function()
	stub.at("failed", 3 * 1024 * 1024, 40 * 1024 * 1024, { error = "unreachable" })
end)
command("failed_detail", function()
	stub.at("failed", 0, 0, { error = "diskFull", detail = "Studio has no room left for the project." })
end)
command("failed_reasons", function()
	stub.at("failed", 0, 0, { error = "noSpace", reasons = { { code = "noSpace" } }, detail = "ENOSPC: no space left on device" })
end)
command("at.cancelled", function()
	stub.at("cancelled", 3 * 1024 * 1024, 40 * 1024 * 1024)
end)
command("at.done", function()
	stub.at("done", 40 * 1024 * 1024, 40 * 1024 * 1024)
end)
command("none", function()
	stub.at(nil)
end)
ui.command { id = "theme_light", title = "Light", run = function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-light")
end }

local HARNESSES: { ds.Harness } = { { id = "claude-code", label = "Claude Code", mark = "claude" } }
local MODELS: { ds.Model } = { { value = "claude-opus-5-5", label = "Claude Opus 5.5", harness = "claude-code" } }
local draft = ui.state("move_fixture_draft", "Then run the slow tests too")

local function chat(): string?
	return stub.CHAT
end

return ui.column {
	id = "page",
	w_full = true,
	h_full = true,
	bg = "$wavex.window",
	items = "center",
	justify = "end",
	px = "$space.8",
	pb = "$space.2",
	move.Dialog(),
	ui.column {
		w_full = true,
		max_w = 760,
		gap = "$space.4",
		ds.Text { "Tidied the test helpers and split the slow suite.", style = "body", wrap = true },
		ui.show(function(): boolean
			local m = move_chat.of(stub.CHAT)
			return m ~= nil and m.state == "done"
		end, function(): Node
			return move.Line("studio")
		end),
		ui.column {
			w_full = true,
			move.Status {
				chat = chat,
				device = function(): string?
					return "mac"
				end,
			},
			ds.Composer {
				value = draft,
				disabled = function(): boolean
					return move.holds(stub.CHAT)
				end,
				model = ui.state("move_fixture_model", "claude-opus-5-5" :: string?),
				effort = ui.state("move_fixture_effort", "high" :: string?),
				harnesses = HARNESSES,
				models = MODELS,
				notice = ui.state("move_fixture_notice", nil :: Composer.Notice?),
			},
		},
	},
}
