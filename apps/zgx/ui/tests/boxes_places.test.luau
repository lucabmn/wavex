-- Boxes seen from the rest of the app: tabs that work inside one, pages that list devices. On ui/boxes_fixture.luau with ui/boxes_stub.luau; src/boxes.rs runs every test named "boxes: …".

local function settle(app: any)
	app:frames(30)
end

local function shell(commands: { string }?): any
	local app = mount("boxes_fixture.luau")
	app:resize(1280, 900)
	settle(app)
	app:command("boxes.fill")
	for _, c in commands or {} do
		app:command(`boxes.{c}`)
	end
	settle(app)
	return app
end

local function open(app: any, chat: string, tab: string)
	app:click(`#shell-sidebar >> role:button ~"{chat}"`)
	settle(app)
	if not app:has("#panel-empty") then
		app:click('#titlebar >> role:button "Panel"')
	end
	expect(app:wait("#panel-empty", { timeout_ms = 15000 })).to_be(true)
	settle(app)
	app:click(`#panel-open-{tab}`)
	settle(app)
end

local function terminals(app: any): number
	return (app:state("fixture_terms") :: any) or 0
end

test("boxes: a terminal waits for its Box, can start it, and opens by itself", function()
	local app = shell()
	open(app, "Upgrade the date library", "terminal")
	expect(app:has('"The Box is stopped"')).to_be(true)
	expect(app:has('"The terminal didn\'t open"')).to_be(false)
	expect(terminals(app)).to_be(0)
	app:click('#box-away >> role:button "Start"')
	settle(app)
	expect(app:state("box_calls")).to_contain("start:sbx-b2")
	expect(app:has('"The Box is stopped"')).to_be(false)
	expect(terminals(app)).to_be(1)
	expect(app:error()).to_be_nil()
end)

test("boxes: a terminal says what its Box is doing, and why it failed", function()
	local app = shell()
	open(app, "Draft the import page", "terminal")
	expect(app:has('~"Copying your project into the Box…"')).to_be(true)
	expect(terminals(app)).to_be(0)
	app:command("boxes.fail")
	settle(app)
	expect(app:has('#box-away >> "The Box didn\'t start"')).to_be(true)
	app:click('#box-away >> role:button "Try again"')
	settle(app)
	expect(app:state("box_calls")).to_contain("retry:sbx-b4")
	expect(terminals(app)).to_be(0)
end)

test("boxes: a running one's terminal opens at once", function()
	local app = shell()
	open(app, "Fix the flaky login test", "terminal")
	expect(terminals(app)).to_be(1)
end)

test("boxes: the files of a stopped one wait for it and load once it runs", function()
	local app = shell()
	open(app, "Upgrade the date library", "files")
	expect(app:has('#box-away >> "The Box is stopped"')).to_be(true)
	app:click('#box-away >> role:button "Start"')
	settle(app)
	expect(app:has('#box-away >> "The Box is stopped"')).to_be(false)
	expect(app:has('~"Can\'t reach"')).to_be(false)
	expect(app:has('role:treeitem "README.md"')).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("boxes: a chat whose Box is asked for has no folder on this computer", function()
	local app = shell { "look" }
	local said = app:state("box_places") :: any
	expect(said.asked.device).to_be(nil)
	expect(said.asked.root).to_be(nil)
	expect(said.asked.box).to_be("local")
	expect(said.made.device).to_be("sbx-c1")
	expect(said.made.root).to_be("/work/atlas")
	expect(said.made.box).to_be(nil)
end)

test("boxes: deleting an archived chat says what is lost with its Box", function()
	local app = shell { "archive" }
	app:command("shell.settings")
	settle(app)
	app:click('#settings-nav >> "Archived"')
	settle(app)
	app:click('#settings-page >> role:button ~"Delete"')
	settle(app)
	expect(app:has('role:dialog >> ~"Work in it that was neither pushed nor copied to this computer is lost."')).to_be(true)
end)

test("boxes: a stopped one isn't away, and is called a Box", function()
	local app = shell()
	app:command("boxes.devices_off")
	app:click('#shell-sidebar >> role:button ~"Upgrade the date library"')
	settle(app)
	app:click('#titlebar >> role:button "Panel"')
	expect(app:wait("#panel-home-device", { timeout_ms = 15000 })).to_be(true)
	expect(app:has('#panel-home-device >> "Box"')).to_be(true)
	expect(app:has('#panel-home-device >> role:img "Away: it can\'t be reached now"')).to_be(false)
	app:type('role:textbox "Message"', "Go on")
	settle(app)
	expect(app:has('~"Can\'t reach"')).to_be(false)
	expect(app:has('~"The Box is stopped. It starts when you send."')).to_be(true)
end)

test("boxes: usage lists none, and plugins and the agents' pages call them by name", function()
	local app = shell { "agent_in_box" }
	app:set_state("shell_fixture.plugins", true)
	settle(app)
	app:command("boxes.look")
	local said = app:state("box_places") :: any
	expect(said.usage).to_contain("Build box")
	expect(said.usage).never.to_contain("wavex-b1")
	expect(said.plugins).to_be("MacBook Pro,Box,Build box")
	expect(said.agent).to_be("Box")
end)

test("boxes: the agents' devices don't ask one how it is doing", function()
	local app = shell { "agent_in_box", "agents_devices" }
	expect(app:state("box_calls")).to_contain("stats:mac")
	expect(app:state("box_calls")).to_contain("stats:box")
	expect(app:state("box_calls")).never.to_contain("stats:sbx-")
end)

test("boxes: an agent mentioned from a chat lives in a Box by that name", function()
	local app = shell { "agent_in_box" }
	app:click('#shell-sidebar >> role:button ~"Write the release notes"')
	settle(app)
	app:type('role:textbox "Message"', "@Sco")
	expect(app:wait('~"Research · Box"', { timeout_ms = 15000 })).to_be(true)
end)
