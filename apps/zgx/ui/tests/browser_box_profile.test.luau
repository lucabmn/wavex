-- Two Boxes this computer keeps, one another computer keeps, and a computer of the person's.
local DEVICES = {
	{ id = "pc", name = "Desk", platform = "windows", here = true, online = true },
	{ id = "server", name = "Server", platform = "windows", here = false, online = true },
	{ id = "sbx-one", name = "box", platform = "linux", here = false, online = true },
	{ id = "sbx-two", name = "box", platform = "linux", here = false, online = true },
	{ id = "sbx-far", name = "box", platform = "linux", here = false, online = true },
}

local function boxes(known: boolean, ids: { string }): any
	local list = {}
	for _, id in ids do
		table.insert(list, { deviceId = id, provider = if id == "sbx-two" then "cubicle" else "local", state = "running", chatId = if id == "sbx-one" then "chat-2" else nil })
	end
	return { known = known, outdated = false, ["local"] = {}, cubicle = {}, settings = {}, boxes = list }
end

local function open_browser(device: string, known: boolean?): any
	local app = mount("panel_fixture.luau")
	app:resize(900, 640)
	app:set_state("sessions", {
		state = "ready",
		here = "pc",
		devices = DEVICES,
		projects = {},
		chats = {
			{ id = "chat-1", title = "Chat", device = device, updated = 1, created = 1 },
			{ id = "chat-2", title = "Fix the login", device = "sbx-one", updated = 1, created = 1 },
		},
		archived = {},
		places = { pinned = {}, sections = {} },
		places_ready = true,
	})
	app:set_state("boxes", boxes(known ~= false, if known ~= false then { "sbx-one", "sbx-two" } else {}))
	app:frames(10)
	expect(app:error()).to_be_nil()
	expect(app:wait("#panel-empty", { timeout_ms = 15000 })).to_be(true)
	app:click("#panel-open-browser")
	if known ~= false then
		expect(app:wait('role:combobox "Address"', { timeout_ms = 15000 })).to_be(true)
	end
	return app
end

local function eventually(app: any, ok: () -> boolean): boolean
	for _ = 1, 100 do
		if ok() then
			return true
		end
		app:wait('"never shown, only waited past"', { timeout_ms = 50 })
	end
	return ok()
end

local function go(app: any, text: string)
	app:click("#outside")
	app:type('role:combobox "Address"', text)
	app:key("Enter")
	app:frames(10)
end

-- Every address a page was told to load, with the profile it loaded in.
local function loads(app: any): string
	return app:state("test_web_loads") or ""
end

local function loaded(app: any, want: string)
	eventually(app, function(): boolean
		return loads(app) == want
	end)
	expect(loads(app)).to_be(want)
end

local function said(app: any, ports: { [string]: any })
	app:set_state("device_ports", ports)
	app:frames(10)
end

local function history(app: any): { [string]: any }
	return app:state("browser_history") or {}
end

test("a Box's tab has the Box's own profile, for its ports and for every website", function()
	local app = open_browser("sbx-one")
	go(app, "localhost:3101")
	expect(loads(app)).to_be("")
	said(app, { ["sbx-one:3101"] = { state = "open", port = 3101 } })
	loaded(app, "wavex-box-sbx-one|http://localhost:3101/")
	go(app, "example.com")
	loaded(app, "wavex-box-sbx-one|http://localhost:3101/,wavex-box-sbx-one|https://example.com/")
	expect(app:has('role:button "Box"')).to_be(true)
	expect(eventually(app, function(): boolean
		return history(app)["wavex-box-sbx-one"] ~= nil
	end)).to_be(true)
	expect(history(app)["wavex-local"]).to_be_nil()
	expect(app:error()).to_be_nil()
end)

test("this computer and the person's others go on sharing one profile", function()
	local app = open_browser("server")
	go(app, "localhost:3101")
	said(app, { ["server:3101"] = { state = "open", port = 3101 } })
	loaded(app, "wavex-local|http://localhost:3101/")
	app:click('role:button "localhost on Server"')
	app:frames(10)
	app:click('~"This computer"')
	loaded(app, "wavex-local|http://localhost:3101/,wavex-local|http://localhost:3101/")
	expect(app:error()).to_be_nil()
end)

test("a tab moved to a Box and back loads nothing of either in the other's profile", function()
	local app = open_browser("pc")
	go(app, "localhost:3101")
	loaded(app, "wavex-local|http://localhost:3101/")
	app:click('role:button "localhost on This computer"')
	app:frames(10)
	app:click('~"Box · Fix the login"')
	expect(eventually(app, function(): boolean
		return string.find(app:state("test_ports_calls") or "", "hold:sbx-one:3101", 1, true) ~= nil
	end)).to_be(true)
	expect(loads(app)).to_be("wavex-local|http://localhost:3101/")
	said(app, { ["sbx-one:3101"] = { state = "open", port = 3101 } })
	loaded(app, "wavex-local|http://localhost:3101/,wavex-box-sbx-one|http://localhost:3101/")
	expect(eventually(app, function(): boolean
		return app:has('role:button "localhost on Box"')
	end)).to_be(true)
	app:click('role:button "localhost on Box"')
	app:frames(10)
	said(app, {})
	app:click('~"This computer"')
	loaded(app, "wavex-local|http://localhost:3101/,wavex-box-sbx-one|http://localhost:3101/,wavex-local|http://localhost:3101/")
	expect(app:error()).to_be_nil()
end)

test("another Box's preview opens in that Box's profile, from anywhere", function()
	local app = open_browser("pc")
	go(app, "http://box-one.app.localhost:7331/")
	loaded(app, "wavex-box-sbx-one|http://box-one.app.localhost:7331/")
	go(app, "http://box-two.app.localhost:7331/")
	loaded(app, "wavex-box-sbx-one|http://box-one.app.localhost:7331/,wavex-box-sbx-two|http://box-two.app.localhost:7331/")
	go(app, "http://box-none.app.localhost:7331/")
	expect(app:wait('~"This Box was deleted"', { timeout_ms = 5000 })).to_be(true)
	expect(loads(app)).to_be("wavex-box-sbx-one|http://box-one.app.localhost:7331/,wavex-box-sbx-two|http://box-two.app.localhost:7331/")
	expect(app:error()).to_be_nil()
end)

test("a page opened from a Box's is the Box's from its first request", function()
	local app = open_browser("pc")
	go(app, "http://box-one.app.localhost:7331/")
	loaded(app, "wavex-box-sbx-one|http://box-one.app.localhost:7331/")
	app:set_state("test_web_window", "https://example.com/signin")
	app:command("test.web_new_window")
	loaded(app, "wavex-box-sbx-one|http://box-one.app.localhost:7331/,wavex-box-sbx-one|https://example.com/signin")
	expect(app:state("test_web_made")).never.to_contain("tab2=wavex-local")
	expect(app:error()).to_be_nil()
end)

test("a port a Box's page is at here opens in no other tab, and on the Box with one press", function()
	local app = open_browser("pc")
	said(app, { ["sbx-one:3000"] = { state = "open", port = 3101 } })
	go(app, "localhost:3101")
	expect(app:wait('~"Port 3101 is in use by a page from Box"', { timeout_ms = 5000 })).to_be(true)
	expect(loads(app)).to_be("")
	app:click('role:button "Open on Box"')
	loaded(app, "wavex-box-sbx-one|http://localhost:3101/")
	expect(app:state("test_ports_calls")).to_contain("hold:sbx-one:3000")
	expect(app:error()).to_be_nil()
end)

test("a Box's port just let go of is waited for", function()
	local app = open_browser("pc")
	said(app, { ["sbx-one:3101"] = { state = "opening" } })
	go(app, "localhost:3101")
	expect(loads(app)).to_be("")
	said(app, {})
	loaded(app, "wavex-local|http://localhost:3101/")
end)

test("a deleted Box's page closes, and its tab says so", function()
	local app = open_browser("sbx-one")
	go(app, "example.com")
	loaded(app, "wavex-box-sbx-one|https://example.com/")
	expect(eventually(app, function(): boolean
		return history(app)["wavex-box-sbx-one"] ~= nil
	end)).to_be(true)
	app:set_state("box_web_gone", { "sbx-one" })
	app:set_state("boxes", boxes(true, { "sbx-two" }))
	app:frames(10)
	expect(app:wait('~"This Box was deleted"', { timeout_ms = 5000 })).to_be(true)
	expect(app:state("test_web_calls")).to_contain("close:panel-browser-tab1")
	expect(app:state("test_box_pages")).to_contain("closed:panel-browser-tab1")
	expect(history(app)["wavex-box-sbx-one"]).to_be_nil()
	expect(loads(app)).to_be("wavex-box-sbx-one|https://example.com/")
	app:click('role:button "Use this computer"')
	loaded(app, "wavex-box-sbx-one|https://example.com/,wavex-local|https://example.com/")
	expect(app:error()).to_be_nil()
end)

test("no page is made before it is known whether the Box is kept here", function()
	local app = open_browser("sbx-one", false)
	app:frames(20)
	expect(app:state("test_web_made") or "").to_be("")
	app:set_state("boxes", boxes(true, { "sbx-one" }))
	expect(app:wait('role:combobox "Address"', { timeout_ms = 5000 })).to_be(true)
	expect(app:state("test_web_made")).to_be("panel-browser-tab1=wavex-box-sbx-one")
end)

test("a Box another computer keeps leaves nothing behind here", function()
	local app = open_browser("sbx-far")
	go(app, "example.com")
	loaded(app, "ephemeral|https://example.com/")
	app:frames(20)
	expect(next(history(app))).to_be_nil()
	expect(app:error()).to_be_nil()
end)

test("boxes: what another computer says of its own gives none of them a profile here", function()
	local app = open_browser("sbx-far")
	local far = boxes(true, { "sbx-far" })
	far.reached = true
	app:set_state("boxes_elsewhere", { server = far })
	app:frames(10)
	go(app, "example.com")
	loaded(app, "ephemeral|https://example.com/")
	expect(next(history(app))).to_be_nil()
	expect(app:state("test_web_made") or "").never.to_contain("wavex-box-sbx-far")
	expect(app:error()).to_be_nil()
end)

test("boxes: ports of one whose computer has an older Wavex name that computer as the one to update", function()
	local app = open_browser("sbx-far")
	local far = boxes(true, { "sbx-far" })
	far.reached = true
	app:set_state("boxes_elsewhere", { server = far })
	app:frames(10)
	go(app, "localhost:3101")
	said(app, { ["sbx-far:3101"] = { state = "outdated" } })
	expect(app:wait('"Update Wavex on Server"', { timeout_ms = 5000 })).to_be(true)
	expect(app:has('~"Update Wavex on Box"')).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("an address kept from a page is offered a tab of its own", function()
	local app = open_browser("pc")
	go(app, "example.com")
	loaded(app, "wavex-local|https://example.com/")
	app:set_state("box_web_refused", { web = "panel-browser-tab1", url = "http://box-one.app.localhost:7331/", n = 1 })
	expect(app:wait('~"A page from a Box was kept out of this tab."', { timeout_ms = 5000 })).to_be(true)
	expect(loads(app)).to_be("wavex-local|https://example.com/")
	app:click('role:button "Open in its own tab"')
	loaded(app, "wavex-local|https://example.com/,wavex-box-sbx-one|http://box-one.app.localhost:7331/")
	expect(app:error()).to_be_nil()
end)

test("a stopped Box's address offers to start it, and loads by itself once it runs", function()
	local app = open_browser("sbx-one")
	local stopped = boxes(true, { "sbx-one", "sbx-two" })
	stopped.boxes[1].state = "stopped"
	app:set_state("boxes", stopped)
	app:frames(10)
	go(app, "localhost:3101")
	expect(app:wait('role:button "Start"', { timeout_ms = 5000 })).to_be(true)
	expect(app:state("test_ports_calls") or "").never.to_contain("hold:sbx-one:3101")
	expect(loads(app)).to_be("")
	app:set_state("boxes", boxes(true, { "sbx-one", "sbx-two" }))
	expect(eventually(app, function(): boolean
		return string.find(app:state("test_ports_calls") or "", "hold:sbx-one:3101", 1, true) ~= nil
	end)).to_be(true)
	said(app, { ["sbx-one:3101"] = { state = "open", port = 3101 } })
	loaded(app, "wavex-box-sbx-one|http://localhost:3101/")
	expect(app:error()).to_be_nil()
end)
