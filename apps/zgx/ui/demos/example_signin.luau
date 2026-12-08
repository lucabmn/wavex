local kit = require("@demos/example_kit")
local signin = require("@screens/onboarding/signin")

local shown = ui.state("ex_si_state", "ready")

local WIN_W, WIN_H = 588, 520

local STATES = {
	{ value = "ready", label = "Ready" },
	{ value = "waiting", label = "Waiting" },
	{ value = "failed", label = "Failed" },
}

return {
	id = "ex_signin",
	title = "Sign in",
	about = "Setup's first screen for someone signed out, as the app draws it beside its route: two words in the serif, three lines on what an account gives, a member's card, and in the footer the way to an account or on without one. Then the sign-in waiting on the browser, and one that didn't finish.",
	demo = function()
		return kit.stage {
			states = STATES,
			state = shown,
			w = WIN_W,
			h = WIN_H,
			signin.screen {
				status = shown,
				on_create = function()
					shown:set(if shown:peek() == "ready" then "waiting" else "ready")
				end,
			},
		}
	end,
}
