-- The agents pages and the dock after the December polish: what they must keep doing.

local function page(): any
	local app = mount("agents_page_fixture.luau")
	app:resize(1440, 900)
	app:frames(30)
	app:command("agents_page.team")
	app:command("agents_page.open")
	app:frames(30)
	return app
end

local function dock(w: number?): any
	local app = mount("dock_fixture.luau")
	app:resize(w or 700, 800)
	app:frames(30)
	return app
end

-- Name first, then what is folded away: the name is kept and the dialog doesn't ask for it again.
test("Agents: a new agent named first keeps its name past More options", function()
	local app = page()
	app:click('role:button "New agent"')
	app:frames(30)
	expect(app:error()).to_be(nil)
	app:fill('role:textbox "Name"', "Mail")
	app:frames(5)
	app:scroll("role:dialog", 2000)
	app:frames(10)
	if not pcall(app.click, app, '#agent-edit >> role:button "More options"') then
		-- Which way a wheel turns the page is the system's to say.
		app:scroll("role:dialog", -4000)
		app:frames(10)
		app:click('#agent-edit >> role:button "More options"')
	end
	app:frames(10)
	app:click('role:button "Create agent"')
	app:frames(20)
	expect(app:has('"Give it a name."')).to_be(false)
	-- The fixture has no engine to save to: the save reaching for it shows it was sent.
	expect(tostring(app:error())).to_contain("roster.save")
end)

test("Agents: the new agent dialog starts at the name, with the face it will have", function()
	local app = page()
	app:click('role:button "New agent"')
	app:frames(30)
	local focused = ""
	for line in app:tree():gmatch("[^\n]+") do
		if line:find(" focused", 1, true) then
			focused = line
		end
	end
	expect(focused).to_contain('textbox "Name"')
	expect(app:has("#agent-edit-look")).to_be(true)
end)

-- Loading ends: an engine that never answers turns the placeholder into words that say so.
test("Agents: the overview stops waiting when nothing comes", function()
	local app = mount("agents_page_fixture.luau")
	app:resize(1440, 900)
	app:command("agents_page.open")
	app:frames(10)
	expect(app:has("#agents-loading")).to_be(true)
	expect(app:has("#agents-slow")).to_be(false)
	expect(app:wait("#agents-slow", { timeout_ms = 45000 })).to_be(true)
	expect(app:has("#agents-loading")).to_be(false)
end)

-- An agent's routines that can't be read say so, rather than load for ever.
test("Agents: routines that can't be read say so", function()
	local app = mount("agents_page_fixture.luau")
	app:resize(1440, 900)
	app:frames(30)
	app:command("agents_page.studio")
	app:command("agents_page.nav_routines")
	app:frames(30)
	expect(app:wait("\"Couldn't read its routines\"", { timeout_ms = 45000 })).to_be(true)
end)

-- An answer that doesn't go through says why, and the question stays to be answered again.
test("Dock: an answer that fails is said, not swallowed", function()
	local app = dock(1100)
	app:command("dock_fixture.open_approval")
	app:frames(30)
	expect(app:has("#dock-panel-approve")).to_be(true)
	app:click("#dock-panel-approve")
	app:frames(30)
	expect(app:text("#dock-panel-said") ~= "").to_be(true)
	expect(app:has("#dock-panel-approve")).to_be(true)
end)

-- A task that waits is under its agent, and a click opens that task, not the agent's own chat.
test("Dock: a waiting task opens its own chat", function()
	local app = dock(1100)
	expect(app:has('#dock-task-t-release >> "Cut the release"')).to_be(true)
	app:click("#dock-task-t-release")
	app:frames(20)
	expect(app:state("dock_task").chat).to_be("t-release")
	app:click("#dock-panel-back")
	app:frames(10)
	app:click("#agent-row-otto")
	app:frames(20)
	expect(app:state("dock_task").chat).to_be("")
end)

-- What went wrong waits for the person too: the failed agent's row counts it, as the Agents tab does.
test("Dock: a failed agent's row counts what waits", function()
	local app = dock()
	expect(app:has('#dock-agent-otto >> "1"')).to_be(true)
	expect(app:has('#dock-agent-ada >> "1"')).to_be(false)
end)

-- The dock lists its agents once: no second list of the same chats under them.
test("Dock: each waiting chat shows once", function()
	local app = dock()
	expect(app:has("#dock-inbox")).to_be(false)
	expect(app:has("#dock-tasks")).to_be(false)
	expect(app:count('"Read the Q3 report"')).to_be(1)
	expect(app:count('"Cut the release"')).to_be(1)
	expect(app:has("#dock-needs")).to_be(true)
	app:command("dock_fixture.calm")
	app:frames(10)
	expect(app:has("#dock-needs")).to_be(false)
end)
