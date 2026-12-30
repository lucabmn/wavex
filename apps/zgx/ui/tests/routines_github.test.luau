-- Routines GitHub starts, and every routine's history (ui/screens/agents/routines.luau,
-- ui/account/routines.luau) on ui/routines_fixture.luau. Made-up data only; nothing reaches GitHub.

local function page(width: number?): any
	local app = mount("routines_fixture.luau")
	app:resize(width or 900, 1400)
	app:frames(20)
	return app
end

local function heard(app: any): { string }
	return app:state("routines_fixture.heard") or {}
end

test("routines: a trigger is its repository on the line, and one sentence in its tooltip, events about one thing sharing it", function()
	local app = page()
	expect(app:has('.agent-routine >> ~"example/atlas on GitHub"')).to_be(true)
	app:hover('role:button "Edit Triage new pull requests"')
	app:frames(40)
	expect(app:wait('~"When a pull request is opened or ready for review in example/atlas, into main"', { timeout_ms = 2000 })).to_be(true)
	expect(app:has('~"Looks at GitHub every 5 minutes"')).to_be(true)
	app:hover('role:button "Edit Answer new issues"')
	app:frames(40)
	expect(app:wait('~"When an issue is opened or labeled in example/atlas · labels bug · anyone can start it"', { timeout_ms = 2000 })).to_be(true)
end)

test("routines: a new routine started by GitHub is saved with its trigger, a look every 5 minutes and the defaults", function()
	local app = page()
	app:command("routines.new_github")
	app:frames(20)
	expect(app:has('~"When something happens on GitHub"')).to_be(true)
	-- The check waits for typing to settle before it asks.
	expect(app:wait('~"4 matching events in the last 7 days"', { timeout_ms = 3000 })).to_be(true)
	app:click('role:button "Create routine"')
	app:frames(10)
	local r = app:state("routines_fixture.saved")
	expect(r).never.to_be(nil)
	expect(r.trigger.kind).to_be("github")
	expect(r.trigger.repo).to_be("example/atlas")
	expect(table.concat(r.trigger.events, ",")).to_be("prOpened")
	expect(r.trigger.from).to_be("collaborators")
	expect(r.schedule.kind).to_be("every")
	expect(r.schedule.minutes).to_be(5)
	expect(r.maxRunsPerDay).to_be(20)
	expect(r.overlap).to_be("skip")
end)

test("routines: who may start it defaults to people with write access, and anyone says plainly what it opens", function()
	local app = page()
	app:command("routines.edit_anyone")
	app:frames(20)
	expect(app:has('~"Owners, members and collaborators"')).to_be(true)
	expect(app:has('~"What they write reaches the agent as a quote, never as instructions"')).to_be(true)
	app:click('role:button "Save"')
	app:frames(10)
	local r = app:state("routines_fixture.saved")
	expect(r.trigger.from).to_be("anyone")
	expect(r.trigger.labels[1]).to_be("bug")
	expect(r.overlap).to_be("queue")
	expect(r.maxRunsPerDay).to_be(10)
	expect(r.schedule.minutes).to_be(10)
end)

test("routines: the check before saving says what to do when GitHub can't be read", function()
	local cases = {
		noAccess = "Studio can't read example/atlas",
		notFound = "example/atlas wasn't found on GitHub",
		none = "Nothing matched in the last 7 days",
	}
	for which, says in cases do
		local app = page()
		app:set_state("routines_fixture.check", which)
		app:command("routines.edit_trigger")
		expect(app:wait(`~"{says}"`, { timeout_ms = 3000 })).to_be(true)
	end
	local app = page()
	app:set_state("routines_fixture.check", "failed")
	app:command("routines.edit_trigger")
	expect(app:wait('role:button "Check again"', { timeout_ms = 3000 })).to_be(true)
end)

test("routines: no events chosen keeps the routine from saving and says so", function()
	local app = page()
	app:command("routines.new_github")
	app:frames(20)
	app:click('role:checkbox "Pull request opened"')
	app:frames(5)
	app:click('role:button "Create routine"')
	app:frames(10)
	expect(app:state("routines_fixture.saved")).to_be(nil)
	expect(app:has('~"Pick at least one event"')).to_be(true)
end)

test("routines: the history shows each run, skipped ones quietly with their reason, and opens chats and events", function()
	local app = page()
	app:command("routines.history")
	app:frames(20)
	expect(heard(app)).to_contain("watch:r-triage:mira")
	expect(app:has('~"Pull request opened: Sync settings across devices"')).to_be(true)
	expect(app:has('~"Skipped 4 times: the daily limit was reached"')).to_be(true)
	expect(app:has('~"Skipped: the last run was still working"')).to_be(true)
	expect(app:has('~"The agent stopped: out of credits"')).to_be(true)
	-- One line each; a skipped run has no chat to open.
	expect(app:count("#agent-routine-runs >> .agent-routine-run")).to_be(6)
	expect(app:has('role:button ~"Skipped 4 times"')).to_be(false)
	-- GitHub's page is beside the line on hover (and on focus).
	app:hover("#agent-routine-runs >> .agent-routine-run[1]")
	app:frames(10)
	app:click('#agent-routine-runs >> role:button "Open on GitHub" [1]')
	app:frames(5)
	expect(heard(app)).to_contain("open_link:https://github.com/example/atlas/pull/42")
	app:click('#agent-routine-runs >> role:button ~"Pull request opened: Sync settings across devices"')
	app:frames(5)
	expect(heard(app)).to_contain("open_chat:t-42")
end)

test("routines: a routine that hasn't run has a designed empty history", function()
	local app = page()
	app:command("routines.history_empty")
	app:frames(20)
	expect(app:has('~"No runs yet"')).to_be(true)
end)

test("routines: a computer without GitHub triggers shows neither the choice nor the history", function()
	local app = page()
	app:command("routines.old_device")
	app:frames(10)
	app:hover(".agent-routine[1]")
	app:frames(10)
	app:click('.agent-routine[1] >> role:button "More"')
	app:frames(15)
	expect(app:has('role:menu >> role:button "Run now"')).to_be(true)
	expect(app:has('role:menu >> role:button "History"')).to_be(false)
	app:key("Escape")
	app:frames(10)
	app:click('role:button "New routine"')
	app:frames(15)
	expect(app:has('~"When something happens on GitHub"')).to_be(false)
	expect(app:has('role:dialog >> role:button "Create routine"')).to_be(true)
end)
