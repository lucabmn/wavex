-- A new chat's composer with "Try on several models" (screens/chat/compare_pick) as screens/chat/composer.luau would hold it: the row at the model picker's foot, the dialog, the line over the composer, and the send that starts a comparison; on ui/compare_stub.luau.
-- `pick.models` opens the model picker; `pick.three` ticks three models as the dialog would; `pick.old` puts the project on a device whose Wavex doesn't compare; `pick.start_fails` refuses the next start.

ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local Composer = require("@ds/composer")
local stub = require("@app/compare_stub")
local compare = require("@account/compare") :: any
local pick = require("@app/screens/chat/compare_pick")

local device = ui.state("pick_fixture_device", "mac")
compare.devices = function(): { any }
	return stub.devices()
end

local opened = ui.state("pick_fixture_opened", "")
local sent = ui.state("pick_fixture_sent", "")
local model = ui.state("pick_fixture_model", "claude-code/opus" :: string?)
local draft = ui.state("pick_fixture_draft", "Make the date helpers pass the slow suite")
local open_model = ui.state("pick_fixture_open_model", 0)

local props: pick.Props = {
	models = function(): { ds.Model }
		return stub.MODELS :: any
	end,
	harnesses = function(): { ds.Harness }
		return stub.HARNESSES :: any
	end,
	device = function(): string?
		return device:get()
	end,
	current = function(): string?
		return model:get()
	end,
}

local function command(id: string, run: () -> ())
	ui.command { id = `pick.{id}`, title = `pick.{id}`, run = run }
end
command("models", function()
	open_model:set(open_model:peek() + 1)
end)
command("three", function()
	pick.picked:set({
		{ harness = "claude-code", model = "opus" },
		{ harness = "codex", model = "gpt-6" },
		{ harness = "cursor", model = "composer" },
	})
end)
command("old", function()
	device:set("studio")
end)
command("start_fails", function()
	stub.fail("start")
end)
ui.command { id = "theme_light", title = "Light", run = function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-light")
end }

return ui.column {
	id = "page",
	w_full = true,
	h_full = true,
	bg = "$wavex.window",
	items = "center",
	justify = "end",
	px = "$space.8",
	pb = "$space.8",
	pick.Dialog(props),
	ui.column {
		w_full = true,
		max_w = 760,
		pick.Chip(props),
		ds.Composer {
			value = draft,
			model = model,
			effort = ui.state("pick_fixture_effort", "high" :: string?),
			harnesses = stub.HARNESSES :: any,
			models = stub.MODELS :: any,
			notice = ui.state("pick_fixture_notice", nil :: Composer.Notice?),
			open_model = open_model,
			model_after = function(): Node
				return pick.Row(props)
			end,
			model_over = pick.button_words,
			on_send = function(text: string): boolean?
				-- As screens/chat/composer.luau would: a comparison while several are ticked, else one chat.
				local started = pick.send("atlas", text, device:peek(), nil, function(id: string)
					opened:set(id)
				end, "edits")
				if started == nil then
					sent:set(text)
					return true
				end
				return started
			end,
		},
	},
}
