local function start(): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(25)
	return app
end

local function publish(app: any, rows: { any })
	app:set_state("fixture_server_rows", rows)
	app:frames(12)
end

local local_badge = 'role:button "Open dev server on MacBook Pro at port 5173"'
local remote_badge = 'role:button "Open dev server on devbox at port 3000"'

test("project server badge follows the live snapshot and only opens on click", function()
	local app = start()
	expect(app:has(local_badge)).to_be(false)
	publish(app, { { chat = "a2", device = "mac", port = 5173, https = false } })
	expect(app:has(local_badge)).to_be(true)
	expect(app:state("fixture_server_open")).to_be("")
	app:click(local_badge)
	app:frames(5)
	expect(app:state("fixture_server_open")).to_be("http://localhost:5173")
	expect(app:has('role:button "Fix the build"')).to_be(true)
	publish(app, {})
	expect(app:has(local_badge)).to_be(false)
end)

test("project server badge keeps simultaneous runs reachable and handles a port change", function()
	local app = start()
	local web = { chat = "a1", device = "mac", hostname = "mac.web.localhost", proxy = 7331, port = 5173 }
	local api = { chat = "a2", device = "mac", port = 8080, https = true }
	publish(app, { web, api })
	expect(app:has(local_badge)).to_be(true)
	app:right_click('#sidebar >> "Atlas"')
	app:frames(15)
	app:click('role:menuitem "Open dev server on MacBook Pro at port 8080"')
	app:frames(10)
	expect(app:state("fixture_server_open")).to_be("https://localhost:8080")
	web.port = 5174
	publish(app, { web })
	expect(app:has(local_badge)).to_be(false)
	expect(app:has('role:button "Open dev server on MacBook Pro at port 5174"')).to_be(true)
end)

test("project server badge refuses unproxied peers and opens a verified preview", function()
	local app = start()
	publish(app, {
		{ chat = "b1", device = "box", port = 3000, https = false },
		{ chat = "b1", device = "box", port = 3000, hostname = "bad.example@web.box.localhost", proxy = 7331 },
		{ chat = "b1", device = "mac", port = 5173, https = false },
		{ chat = "a1", device = "mac", port = 5173, hostname = "evil.com", proxy = 7331 },
	})
	expect(app:has(remote_badge)).to_be(false)
	expect(app:has(local_badge)).to_be(false)
	publish(app, { { chat = "b1", device = "box", port = 3000, hostname = "box.web.localhost", proxy = 7331 } })
	expect(app:state("fixture_server_open")).to_be("")
	app:click(remote_badge)
	app:frames(5)
	expect(app:state("fixture_server_open")).to_be("http://box.web.localhost:7331")
end)
