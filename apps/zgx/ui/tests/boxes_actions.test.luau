-- A project's actions in a chat that is in a Box. On ui/boxes_fixture.luau with ui/boxes_stub.luau; src/boxes.rs runs every test named "boxes: …".

local function settle(app: any)
	app:frames(30)
end

local function home(chat: string): any
	local app = mount("boxes_fixture.luau")
	app:resize(1280, 900)
	settle(app)
	app:command("boxes.fill")
	settle(app)
	app:click(`#shell-sidebar >> role:button ~"{chat}"`)
	settle(app)
	if not app:has("#panel-empty") then
		app:click('#titlebar >> role:button "Panel"')
	end
	expect(app:wait('role:button "Run Tests"', { timeout_ms = 15000 })).to_be(true)
	settle(app)
	return app
end

local function calls(app: any): string
	return app:state("box_calls") :: any
end

local function count(text: string, what: string): number
	local n, at = 0, 1
	while true do
		local from, to = string.find(text, what, at, true)
		if not from then
			return n
		end
		n += 1
		at = (to :: number) + 1
	end
end

local STOPPED, RUNNING, MAKING, FAILED = "Upgrade the date library", "Fix the flaky login test", "Draft the import page", "Try the new search index"
local RUN = "run:atlas:b2:mac:sbx-b2:a1"

test("boxes: an action runs in the Box and its terminal is asked of the Box", function()
	local app = home(RUNNING)
	expect(calls(app)).to_contain("actions:atlas:mac:sbx-b1")
	app:click('role:button "Run Tests"')
	settle(app)
	expect(calls(app)).to_contain("run:atlas:b1:mac:sbx-b1:a1")
	expect(calls(app)).to_contain("terminal_command:term-action:sbx-b1")
	expect(calls(app)).never.to_contain("npm test")
	expect(app:has('#panel-strip >> role:tab "Tests"')).to_be(true)
	expect(app:has('"Starting the Box…"')).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("boxes: an action starts a stopped Box, once, however often it is pressed", function()
	local app = home(STOPPED)
	app:command("boxes.hold")
	app:click('role:button "Run Tests"')
	settle(app)
	expect(app:has('#panel-strip >> role:tab "Tests"')).to_be(true)
	expect(app:has('"Tests runs once it\'s ready."')).to_be(true)
	expect(app:has('~"The Box is stopped"')).to_be(false)
	-- Once more from a new tab, and after a look at another chat.
	app:click('role:button "New Tab"')
	settle(app)
	app:click('role:button "Run Tests"')
	settle(app)
	app:click(`#shell-sidebar >> role:button ~"{RUNNING}"`)
	settle(app)
	app:click(`#shell-sidebar >> role:button ~"{STOPPED}"`)
	settle(app)
	expect(count(calls(app), RUN)).to_be(1)
	expect(app:has('"Tests runs once it\'s ready."')).to_be(true)
	app:command("boxes.release")
	settle(app)
	expect(calls(app)).to_contain("terminal_command:term-action:sbx-b2")
	expect(calls(app)).never.to_contain("start:sbx-b2")
	expect(app:has('"Tests runs once it\'s ready."')).to_be(false)
	expect(app:has('~"Starting the Box"')).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("boxes: an action whose tab was closed meanwhile leaves no terminal behind", function()
	local app = home(STOPPED)
	app:command("boxes.hold")
	app:click('role:button "Run Tests"')
	settle(app)
	app:hover('#panel-strip >> role:tab "Tests"')
	app:frames(5)
	app:click('#panel-strip >> role:button "Close Tab"')
	settle(app)
	expect(app:has('#panel-strip >> role:tab "Tests"')).to_be(false)
	app:command("boxes.release")
	settle(app)
	expect(count(calls(app), RUN)).to_be(1)
	expect(calls(app)).to_contain("terminal_close:term-action:sbx-b2")
end)

test("boxes: an action pressed again after its tab was closed is the same run in a new tab", function()
	local app = home(STOPPED)
	app:command("boxes.hold")
	app:click('role:button "Run Tests"')
	settle(app)
	app:hover('#panel-strip >> role:tab "Tests"')
	app:frames(5)
	app:click('#panel-strip >> role:button "Close Tab"')
	settle(app)
	if not app:has('role:button "Run Tests"') then
		app:click('#titlebar >> role:button "Panel"')
		settle(app)
	end
	app:click('role:button "Run Tests"')
	settle(app)
	expect(app:has('"Tests runs once it\'s ready."')).to_be(true)
	app:command("boxes.release")
	settle(app)
	expect(count(calls(app), RUN)).to_be(1)
	expect(calls(app)).to_contain("terminal_command:term-action:sbx-b2")
	expect(calls(app)).never.to_contain("terminal_close")
end)

test("boxes: an action that couldn't run says why and can be tried again", function()
	local app = home(STOPPED)
	app:command("boxes.refuse_run")
	app:click('role:button "Run Tests"')
	settle(app)
	expect(app:has('"Tests didn\'t run"')).to_be(true)
	expect(app:has('"Wavex couldn\'t start this Box to run the action."')).to_be(true)
	app:click('role:button "Try again"')
	settle(app)
	expect(count(calls(app), RUN)).to_be(2)
	expect(app:has('"Tests didn\'t run"')).to_be(false)
	expect(calls(app)).to_contain("terminal_command:term-action:sbx-b2")
end)

test("boxes: actions are shown while a Box is made and can't run yet", function()
	local app = home(MAKING)
	expect(app:has('"The Box is still being made. Actions can run once it\'s ready."')).to_be(true)
	-- Its machine isn't among the devices yet.
	expect(app:has('"Unknown device"')).to_be(false)
	app:click('role:button "Run Tests"')
	settle(app)
	expect(calls(app)).never.to_contain("run:")
	expect(app:has('#panel-strip >> role:tab "Tests"')).to_be(false)
	app:command("boxes.run")
	settle(app)
	expect(app:has('~"still being made"')).to_be(false)
	app:click('role:button "Run Tests"')
	settle(app)
	expect(calls(app)).to_contain("run:harbor:b4:mac:sbx-b4:a1")
end)

test("boxes: actions can't run in a Box that didn't start", function()
	local app = home(FAILED)
	expect(app:has('"The Box didn\'t start, so actions can\'t run."')).to_be(true)
	app:click('role:button "Run Tests"')
	settle(app)
	expect(calls(app)).never.to_contain("run:")
end)

test("boxes: actions are added, changed and deleted from a chat in one", function()
	local app = home(STOPPED)
	app:click('role:button "Add action"')
	expect(app:wait('role:dialog >> "Add action"', { timeout_ms = 15000 })).to_be(true)
	settle(app)
	app:type('role:textbox "Name"', "Lint")
	app:type('role:textbox "Command"', "npm run lint")
	app:click('role:button "Save action"')
	expect(app:wait('role:button "Run Lint"', { timeout_ms = 15000 })).to_be(true)
	expect(calls(app)).to_contain("save:atlas:mac:sbx-b2:new:Lint")
	settle(app)
	settle(app)
	app:hover('role:button "Run Lint"')
	app:frames(5)
	app:click('role:button "Edit Lint"')
	expect(app:wait('role:dialog >> "Edit action"', { timeout_ms = 15000 })).to_be(true)
	settle(app)
	app:type('role:textbox "Name"', " 2")
	app:click('role:button "Save action"')
	expect(app:wait('role:button "Run Lint 2"', { timeout_ms = 15000 })).to_be(true)
	expect(calls(app)).to_contain("save:atlas:mac:sbx-b2:a2:Lint 2")
	settle(app)
	settle(app)
	app:hover('role:button "Run Lint 2"')
	app:frames(5)
	app:click('role:button "Edit Lint 2"')
	expect(app:wait('role:button "Delete action"', { timeout_ms = 15000 })).to_be(true)
	settle(app)
	app:click('role:button "Delete action"')
	expect(app:wait('"Delete action?"', { timeout_ms = 15000 })).to_be(true)
	settle(app)
	app:click('role:button "Delete"')
	settle(app)
	settle(app)
	expect(calls(app)).to_contain("delete_action:atlas:mac:sbx-b2:a2")
	expect(app:has('role:button "Run Lint 2"')).to_be(false)
	expect(app:has('role:button "Run Tests"')).to_be(true)
end)
