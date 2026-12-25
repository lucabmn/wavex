-- A page that didn't load says what went wrong and what helps, not only the engine's own sentence.
local FIELD = 'role:combobox "Address"'
local FAILED = '"Couldn\'t load this page"'

local function eventually(app: any, ok: () -> boolean, ms: number?): boolean
	for _ = 1, math.ceil((ms or 5000) / 50) do
		if ok() then
			return true
		end
		app:wait('"never shown, only waited past"', { timeout_ms = 50 })
	end
	return ok()
end

local function failing(url: string, why: string): any
	local app = mount("panel_fixture.luau")
	app:resize(900, 640)
	app:frames(10)
	expect(app:wait("#panel-empty", { timeout_ms = 15000 })).to_be(true)
	app:click("#panel-open-browser")
	expect(app:wait(FIELD, { timeout_ms = 15000 })).to_be(true)
	app:click("#outside")
	app:frames(2)
	app:type(FIELD, url)
	app:key("Enter")
	app:frames(10)
	expect(eventually(app, function(): boolean
		return app:tree(FIELD):find(string.sub(url, 1, 20), 1, true) ~= nil
	end)).to_be(true)
	app:frames(5)
	local id = app:state("test_web_last_id")
	app:set_state("test_web_nav_kind", "started")
	app:command("test.web_navigate")
	app:frames(5)
	app:set_state(`test_web_error_{id}`, why)
	app:frames(10)
	expect(app:wait(FAILED, { timeout_ms = 3000 })).to_be(true)
	return app
end

test("a site that doesn't exist says so and points at the address", function()
	local app = failing("https://www.example.invalid/x", "A server with the specified hostname could not be found.")
	expect(app:has("\"www.example.invalid wasn't found. Check the address for a typo.\"")).to_be(true)
end)

test("a localhost port with nothing on it says to start the server", function()
	local app = failing("http://localhost:3999/", "Could not connect to the server.")
	expect(app:has('"Nothing is running at localhost:3999. Start the server, then try again."')).to_be(true)
end)

test("a failure with no usual cause keeps the engine's own words", function()
	local app = failing("https://www.example.com/x", "The page could not be loaded.")
	expect(app:has('"The page could not be loaded."')).to_be(true)
end)
