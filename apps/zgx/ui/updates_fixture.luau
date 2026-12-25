ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
local Updates = require("@app/screens/shell/updates")

-- Wavex here restarted for 4.4.0 and came back on 4.2.0 (the update didn't take).
ui.command {
	id = "fixture.update_not_applied",
	title = "Fixture: an update that didn't take",
	run = function()
		Updates.restarted_from:set("4.2.0")
		Updates.restarted_to:set("4.4.0")
		ui.shared("about", {}):set({ app_version = "4.2.0", self_updating = true, flow = "idle", available = true, latest = "4.4.0" })
	end,
}
-- The same, a launch later, with the reason the app gives.
ui.command {
	id = "fixture.update_missed",
	title = "Fixture: an update that didn't take, a launch later",
	run = function()
		Updates.missed:set({ from = "4.2.0", to = "4.4.0", at = 1 })
		ui.shared("about", {}):set({
			app_version = "4.2.0",
			self_updating = true,
			flow = "idle",
			available = true,
			latest = "4.4.0",
			last_update = { state = "failed", from = "4.2.0", reason = "Wavex couldn't back up its data before updating, so it stayed on 4.2.0." },
		})
	end,
}

return ui.column {
	w_full = true,
	h_full = true,
	items = "end",
	p = "$space.3",
	ui.show(Updates.shown, Updates.Button {}),
	require("@ds/toast").Host {},
}
