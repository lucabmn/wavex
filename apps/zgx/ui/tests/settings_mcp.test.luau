local PAGE = "#settings-page"
local NAV = "#settings-nav"
-- The page's words to its first group: 24 (POL3; it was 32).
local STEP, SLACK = 24, 2

local function span(app: any, words: string): (number, number)
	for line in app:tree(PAGE):gmatch("[^\n]+") do
		if line:find(words, 1, true) then
			local y, h = line:match(" %-?[%d.]+,(%-?[%d.]+) [%d.]+x([%d.]+)")
			if y then
				return tonumber(y) :: number, (tonumber(y) :: number) + (tonumber(h) :: number)
			end
		end
	end
	error(`no "{words}" on the page:\n{app:tree(PAGE)}`)
end

local function below(app: any, title: string): number
	-- The page's one line, synced or kept here.
	local ok, _, foot = pcall(span, app, "Sign-ins sync")
	if not ok then
		_, foot = span(app, "Kept on this device")
	end
	local top = span(app, title)
	return top - foot
end

local function open(): any
	local app = mount("mcp_page_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.sign_in")
	app:command("shell.settings")
	app:frames(20)
	app:click(`{NAV} >> role:tab "MCP"`)
	app:frames(30)
	return app
end

test("MCP: with no server and nothing asked for, the list to add from is right under the page's words", function()
	local app = open()
	expect(app:has(`{PAGE} >> "Your servers"`)).to_be(false)
	local gap = below(app, "Add a server")
	expect(`{math.abs(gap - STEP) <= SLACK} ({gap})`).to_be(`true ({gap})`)
	expect(app:error()).to_be_nil()
end)

test("MCP: a server added, or a change asked for, shows there, and its room goes with it", function()
	local app = open()
	for _, case in { { "mcp_page.add", "Your servers" }, { "mcp_page.ask", "Waiting for you" } } do
		app:command(case[1])
		app:frames(30)
		local gap = below(app, case[2])
		expect(`{case[2]}: {math.abs(gap - STEP) <= SLACK} ({gap})`).to_be(`{case[2]}: true ({gap})`)
		app:command("mcp_page.none")
		app:frames(30)
		expect(app:has(`{PAGE} >> "{case[2]}"`)).to_be(false)
		local back = below(app, "Add a server")
		expect(`{math.abs(back - STEP) <= SLACK} ({back})`).to_be(`true ({back})`)
	end
	expect(app:error()).to_be_nil()
end)

test("MCP: an agent's request to add a preset says the verb once, and its address and computer, not its kind or preset", function()
	local app = open()
	app:command("mcp_page.ask")
	app:frames(30)
	local tree = app:tree(PAGE)
	-- The engine titles a request with the server's name alone; the page puts the verb before it.
	expect(tree:find('"Add Notion"', 1, true) ~= nil).to_be(true)
	expect(tree:find("Add Add", 1, true)).to_be_nil()
	-- Where it reaches and on which computer stay in sight; the kind names the address's line.
	expect(tree:find('"Computer"', 1, true) ~= nil).to_be(true)
	expect(tree:find('"Remote server (HTTP)"', 1, true) ~= nil).to_be(true)
	expect(tree:find('"Kind"', 1, true)).to_be_nil()
	expect(tree:find('"Preset"', 1, true)).to_be_nil()
	expect(app:error()).to_be_nil()
end)
