-- Setup on its own, every step reachable with =step:"<step>": the account, GitHub, agents and integrations
-- answer from the settings stub, so nothing here reaches a real service.
ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
require("@app/settings_stub")
local state = require("@app/screens/onboarding/state")
-- The window's own look is the host's: here the theme alone changes.
require("@app/screens/onboarding/actions").apply_scheme = function() end
-- Choosing an organization and marking steps seen tell the account service; here they are taken and nothing is sent.
local function taken(): any
	return { after = function(_self: any, ok: ((any) -> ())?)
		if ok then
			ok(nil)
		end
	end }
end
local account_api = require("@account/api") :: any
account_api.choose_org = taken
account_api.onboarded = taken

for _, scheme in { "light", "dark" } do
	ui.command {
		id = `fixture.{scheme}`,
		title = `Fixture: {scheme}`,
		run = function()
			ui.theme.follow_system(false)
			ui.theme.current:set(`wavex-{scheme}`)
		end,
	}
end

ui.command {
	id = "fixture.signed_in",
	title = "Fixture: the signed-in way",
	run = function()
		state.path:set("signed_in")
	end,
}

local onboarding = require("@app/screens/onboarding")
return onboarding()
