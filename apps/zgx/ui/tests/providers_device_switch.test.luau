local PAGE = "#settings-page"
local NAV = "#settings-nav"
local DIALOG = 'role:dialog "Agent settings"'
local SWITCH = `{DIALOG} >> role:switch "Native subagents"`

local function asked(app: any, entry: string): boolean
	for _, c in (app:state("settings_stub_calls") :: any) or {} do
		if c == entry then
			return true
		end
	end
	return false
end

local function open(): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.sign_in")
	app:command("cloud_stub.offer")
	app:command("shell.settings")
	app:frames(20)
	app:click(`{NAV} >> role:tab "Providers"`)
	app:frames(30)
	return app
end

test("an agent's settings on another device don't show this device's subagents while that device is still asked", function()
	local app = open()
	app:click(`{PAGE} >> role:button "Claude Code settings"`)
	app:frames(30)
	expect(app:tree(SWITCH)).to_contain("checked")
	app:click(`{DIALOG} >> role:button "Done"`)
	app:frames(30)
	-- The other device's answer is on its way: until it comes, nothing of this one stands for it.
	app:set_state("settings_stub_engine_hold", "GetNativeSubagents")
	app:click(`{PAGE} >> role:button "Device"`)
	app:frames(10)
	app:click('role:menuitem "Cloud"')
	app:frames(30)
	app:click(`{PAGE} >> role:button "Claude Code settings"`)
	app:frames(30)
	-- Withdrawn: a click asks Cloud nothing on the strength of this device's answer.
	pcall(function()
		app:click(SWITCH)
	end)
	app:frames(10)
	expect(asked(app, "settings.engine:SetNativeSubagents:claude-code:cloud")).to_be(false)
end)
