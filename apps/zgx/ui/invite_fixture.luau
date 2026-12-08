ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
ds.PrivateText.hidden:set(false)
local invite = ui.component(require("@screens/onboarding/invite"))

return ui.column {
	w_full = true,
	h_full = true,
	ds.Onboarding.Frame {
		rail = require("@screens/onboarding/route")() :: any,
		invite {
			on_back = function() end,
			on_continue = function() end,
		},
	},
}
