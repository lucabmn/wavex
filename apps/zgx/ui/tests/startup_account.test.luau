local SIDE = "#shell-sidebar"
local SIGNED_OUT_PAGE = "Sign in to show up as yourself across Wavex."

local function open(command: string): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 1000)
	app:frames(30)
	app:command(command)
	app:frames(20)
	return app
end

local function shows(app: any, scope: string, text: string): boolean
	return app:tree(scope):find(text, 1, true) ~= nil
end

test("restoring: the sidebar's foot says no workspace of its own", function()
	local app = open("settings_stub.restoring")
	expect(shows(app, SIDE, "Local")).to_be(false)
end)

test("signed out, said by the engine: the sidebar's foot says Local", function()
	local app = open("settings_stub.signed_out")
	expect(shows(app, SIDE, "Local")).to_be(true)
end)

test("restoring: the Account page isn't the signed-out one", function()
	local app = open("settings_stub.restoring")
	app:command("shell.settings")
	app:frames(20)
	app:click(`#settings-nav >> role:tab "Account"`)
	app:frames(30)
	expect(shows(app, "#settings-page", SIGNED_OUT_PAGE)).to_be(false)
end)

test("signed out, said by the engine: the Account page offers signing in", function()
	local app = open("settings_stub.signed_out")
	app:command("shell.settings")
	app:frames(20)
	app:click(`#settings-nav >> role:tab "Account"`)
	app:frames(30)
	expect(shows(app, "#settings-page", SIGNED_OUT_PAGE)).to_be(true)
end)

test("loading: the sidebar doesn't say there are no sessions", function()
	local app = open("fixture.sessions_loading")
	expect(app:has("#sidebar-empty")).to_be(false)
end)

-- Where a line of the sidebar's tree stands: its left edge and top.
local function at(app: any, needle: string): (number?, number?)
	for line in app:tree(SIDE, { all = true }):gmatch("[^\n]+") do
		if line:find(needle, 1, true) then
			local x, y = line:match("(%-?%d+),(%-?%d+) %d+x%d+")
			return tonumber(x), tonumber(y)
		end
	end
	return nil, nil
end

test("loading: the wait is said under the list's title, in its rows' words column; a long wait says why and restarts the engine", function()
	local app = open("fixture.sessions_loading")
	local title_x, title_y = at(app, 'button "Projects"')
	local note_x, note_y = at(app, '"Loading chats…"')
	expect(title_y).never.to_be_nil()
	expect(note_y).never.to_be_nil()
	expect((note_y :: number) > (title_y :: number)).to_be(true)
	expect((note_x :: number) - (title_x :: number)).to_be(30)
	expect(app:has("#sidebar-retry")).to_be(false)
	app:wait("#never-shown", { timeout_ms = 10500 })
	app:frames(30)
	expect(shows(app, SIDE, "Wavex's engine hasn't answered yet.")).to_be(true)
	expect(app:has("#sidebar-retry")).to_be(true)
	expect(app:state("test_shell_engine_restarts")).to_be(0)
	app:click("#sidebar-retry")
	app:frames(20)
	expect(app:state("test_shell_engine_restarts")).to_be(1)
	expect(shows(app, SIDE, "Loading chats…")).to_be(true)
	expect(app:has("#sidebar-retry")).to_be(false)
end)

test("no engine to ask: the waiting row says so at once and offers the restart", function()
	local app = open("fixture.engine_offline")
	expect(shows(app, SIDE, "Can't reach Wavex's engine.")).to_be(true)
	expect(app:has("#sidebar-retry")).to_be(true)
	app:click("#sidebar-retry")
	app:frames(20)
	expect(app:state("test_shell_engine_restarts")).to_be(1)
	expect(shows(app, SIDE, "Can't reach Wavex's engine.")).to_be(true)
end)

test("answered with none: the sidebar says so", function()
	local app = open("fixture.no_sessions")
	expect(app:has("#sidebar-empty")).to_be(true)
end)
