local function eventually(app: any, ok: () -> boolean, ms: number?): boolean
	local tries = math.ceil((ms or 5000) / 50)
	for _ = 1, tries do
		if ok() then
			return true
		end
		app:wait('"never shown, only waited past"', { timeout_ms = 50 })
	end
	return ok()
end

-- A chat on `device`, with a browser tab open beside it.
local function open_browser(device: string): any
	local app = mount("panel_fixture.luau")
	app:resize(900, 640)
	app:set_state("sessions", {
		state = "ready",
		here = "pc",
		devices = {
			{ id = "pc", name = "Desk", platform = "windows", here = true, online = true },
			{ id = "server", name = "Server", platform = "windows", here = false, online = true },
			{ id = "attic", name = "Attic", platform = "linux", here = false, online = false },
		},
		projects = {},
		chats = { { id = "chat-1", title = "Chat", device = device, updated = 1, created = 1 } },
		archived = {},
		places = { pinned = {}, sections = {} },
		places_ready = true,
	})
	app:frames(10)
	expect(app:error()).to_be_nil()
	expect(app:wait("#panel-empty", { timeout_ms = 15000 })).to_be(true)
	app:click("#panel-open-browser")
	expect(app:wait('role:combobox "Address"', { timeout_ms = 15000 })).to_be(true)
	return app
end

local function go(app: any, text: string)
	app:click("#outside")
	app:type('role:combobox "Address"', text)
	app:key("Enter")
	app:frames(5)
end

local function calls(app: any): string
	return app:state("test_web_calls") or ""
end

local function said(app: any, ports: { [string]: any })
	app:set_state("device_ports", ports)
	app:frames(10)
end

local function navigates(app: any, kind: string, url: string)
	app:set_state("test_web_nav_kind", kind)
	app:set_state("test_web_nav_url", url)
	app:command("test.web_navigate")
	app:frames(10)
end

local function holds(app: any): string
	local out: { string } = {}
	for _, list in app:state("panel_ports_holds") or {} do
		for _, h in list do
			table.insert(out, `{h.device}:{h.port}`)
		end
	end
	return table.concat(out, ",")
end

test("localhost beside a chat on another computer is that computer's, and opens once its port is here", function()
	local app = open_browser("server")
	go(app, "localhost:3101/login")
	expect(holds(app)).to_be("server:3101")
	expect(calls(app)).to_be("")
	expect(app:wait('~"Connecting to Server"', { timeout_ms = 5000 })).to_be(true)
	said(app, { ["server:3101"] = { state = "open", port = 3101 } })
	expect(calls(app)).to_be("load:http://localhost:3101/login")
	expect(eventually(app, function(): boolean
		return not app:has('~"Connecting to Server"')
	end)).to_be(true)
	expect(app:has('role:button "localhost on Server"')).to_be(true)
	navigates(app, "started", "http://localhost:3101/home")
	expect(calls(app)).to_be("load:http://localhost:3101/login")
	go(app, "example.com")
	expect(calls(app)).to_be("load:http://localhost:3101/login,load:https://example.com/")
	expect(app:error()).to_be_nil()
end)

test("a port taken here is at another one, and the address still reads as it does there", function()
	local app = open_browser("server")
	go(app, "localhost:3101")
	said(app, { ["server:3101"] = { state = "open", port = 50123 } })
	expect(calls(app)).to_be("load:http://localhost:50123/")
	expect(app:tree('role:combobox "Address"')).to_contain("http://localhost:3101/")
	navigates(app, "started", "http://localhost:50123/next")
	expect(calls(app)).to_be("load:http://localhost:50123/")
	navigates(app, "started", "http://localhost:3101/absolute")
	expect(calls(app)).to_be("load:http://localhost:50123/,stop,load:http://localhost:50123/absolute")
end)

test("a page that goes to another port takes it along", function()
	local app = open_browser("server")
	go(app, "localhost:3101")
	said(app, { ["server:3101"] = { state = "open", port = 3101 } })
	navigates(app, "started", "http://localhost:3100/auth")
	expect(holds(app)).to_be("server:3101,server:3100")
	said(app, { ["server:3101"] = { state = "open", port = 3101 }, ["server:3100"] = { state = "open", port = 3100 } })
	expect(calls(app)).to_be("load:http://localhost:3101/,stop,load:http://localhost:3100/auth")
end)

test("what keeps a port shut is said, and this computer's own is one press away", function()
	local app = open_browser("server")
	go(app, "localhost:3101")
	said(app, { ["server:3101"] = { state = "closed" } })
	expect(app:wait('~"Nothing is running on port 3101"', { timeout_ms = 5000 })).to_be(true)
	said(app, { ["server:3101"] = { state = "unreachable" } })
	expect(app:wait('~"Server can\'t be reached"', { timeout_ms = 5000 })).to_be(true)
	said(app, { ["server:3101"] = { state = "outdated" } })
	expect(app:wait('~"Update Wavex on Server"', { timeout_ms = 5000 })).to_be(true)
	expect(calls(app)).to_be("")
	app:click('role:button "Use this computer"')
	expect(eventually(app, function(): boolean
		return calls(app) == "load:http://localhost:3101/"
	end)).to_be(true)
	expect(holds(app)).to_be("")
	expect(app:has('role:button "localhost on This computer"')).to_be(true)
end)

test("beside a chat here localhost is this computer, until another one is picked", function()
	local app = open_browser("pc")
	go(app, "localhost:3101")
	expect(calls(app)).to_be("load:http://localhost:3101/")
	expect(holds(app)).to_be("")
	app:click('role:button "localhost on This computer"')
	app:frames(10)
	expect(app:has('~"Attic"')).to_be(false)
	app:click('~"Server"')
	app:frames(10)
	expect(eventually(app, function(): boolean
		return holds(app) == "server:3101"
	end)).to_be(true)
	said(app, { ["server:3101"] = { state = "open", port = 3101 } })
	expect(calls(app)).to_be("load:http://localhost:3101/,load:http://localhost:3101/")
	app:set_state("test_web_window", "http://localhost:3101/popup")
	app:command("test.web_new_window")
	app:frames(10)
	expect(eventually(app, function(): boolean
		return holds(app) == "server:3101,server:3101"
	end)).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("a preview's own name is left to the proxy", function()
	local app = open_browser("server")
	go(app, "http://web.proj.localhost:7331/")
	expect(calls(app)).to_be("load:http://web.proj.localhost:7331/")
	expect(holds(app)).to_be("")
end)

test("closing the tab lets its ports go", function()
	local app = open_browser("server")
	go(app, "localhost:3101")
	said(app, { ["server:3101"] = { state = "open", port = 3101 } })
	expect(holds(app)).to_be("server:3101")
	app:key("cmd+w")
	app:frames(10)
	expect(holds(app)).to_be("")
end)

test("a page that doesn't answer has the other computer asked once, and Retry asks again", function()
	local app = open_browser("server")
	go(app, "localhost:3101")
	said(app, { ["server:3101"] = { state = "open", port = 3101 } })
	expect(app:state("test_ports_calls")).to_be("hold:server:3101")
	navigates(app, "started", "http://localhost:3101/")
	navigates(app, "failed", "http://localhost:3101/")
	expect(app:state("test_ports_calls")).to_be("hold:server:3101,hold:server:3101:again")
	navigates(app, "started", "http://localhost:3101/")
	navigates(app, "failed", "http://localhost:3101/")
	expect(app:state("test_ports_calls")).to_be("hold:server:3101,hold:server:3101:again")
	said(app, { ["server:3101"] = { state = "closed" } })
	navigates(app, "started", "http://localhost:3101/")
	go(app, "localhost:3101")
	expect(app:wait('role:button "Try again"', { timeout_ms = 5000 })).to_be(true)
	app:click('role:button "Try again"')
	app:frames(3)
	expect(string.match(app:state("test_ports_calls"), "[^,]+$")).to_be("hold:server:3101:again")
end)
