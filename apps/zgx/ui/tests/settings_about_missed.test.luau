local PAGE = "#settings-page"

local function about(app: any)
	app:command("shell.settings")
	app:frames(20)
	app:scroll("#settings-nav", 2000)
	app:click('#settings-nav >> role:tab "About & updates"')
	app:frames(30)
end

local function shows(app: any, text: string): boolean
	return app:tree(PAGE):find(text, 1, true) ~= nil
end

test("an update that didn't install says so on About, with the app's reason and a way to try again", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.update_missed")
	about(app)
	expect(shows(app, "Wavex 4.4.0 didn't install")).to_be(true)
	expect(shows(app, "Wavex couldn't back up its data")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Try again"`)).to_be(true)
	-- Not "up to date", nor an offer as if nothing had happened.
	expect(shows(app, "Wavex is up to date")).to_be(false)
	expect(shows(app, "is available")).to_be(false)
	-- The other way on: the installer of the version that didn't take.
	app:click(`{PAGE} >> role:button "Download installer"`)
	app:frames(6)
	local asked = false
	for _, c in (app:state("settings_stub_calls") :: any) or {} do
		asked = asked or c == "open_url:https://github.com/lucabmn/wavex/releases/tag/v4.4.0"
	end
	expect(asked).to_be(true)
end)

test("without a reason it says where Wavex stayed, and offers to check again", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.update_missed_quietly")
	about(app)
	expect(shows(app, "Wavex 4.4.0 didn't install")).to_be(true)
	expect(shows(app, "Wavex stayed on 4.2.0.")).to_be(true)
	expect(app:has(`{PAGE} >> role:button "Check again"`)).to_be(true)
end)
