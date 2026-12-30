local ds = require("@ds")
ds.setup()

local light = ui.state("github_fixture.light", false)
-- For pictures: one project on this device, as the app would list it.
local projects = ui.state("github_fixture.projects", false)
ui.effect(function()
	if projects:get() then
		ui.shared("sessions", nil :: any):set({
			here = "d1",
			chats = {},
			projects = { { id = "p1", name = "Atlas", path = "/work/atlas", device = "d1", repository = "commit:atlas", created = 200 } },
		})
	end
end)

return ui.column {
	id = "root",
	w_full = true,
	h_full = true,
	theme = function(): string
		return if light:get() then "wavex-light" else "wavex-dark"
	end,
	bg = "$wavex.window",
	ui.column {
		w_full = true,
		h_full = true,
		provide = { page = { id = "pulls", title = "Pull requests" }, panel = { page = { plugin = "github", id = "pulls" } } },
		ui.column { id = "slot", class = "plugin-page plugin-github", w_full = true, h_full = true, ui.text { "placeholder" } },
	},
}
