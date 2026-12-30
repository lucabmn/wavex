-- Every agent's routines on one page (route "routines", screens/agents/routines `Overview`) on ui/agents_page_fixture.luau:
-- one list, what failed last time first, then what was skipped, then the rest; a row opens its editor, its "⋯" runs and pauses it.

local function overview(...: string): any
	local app = mount("agents_page_fixture.luau")
	app:resize(1400, 1000)
	app:frames(20)
	app:command("agents_page.team")
	for _, c in { ... } do
		app:command(`agents_page.{c}`)
	end
	app:command("agents_page.nav_page_routines")
	app:frames(40)
	return app
end

local function calls(app: any): string
	return table.concat(app:state("agents_page.routine_calls") or {}, ",")
end

-- Whether the list shows these routines in this order.
local function in_order(app: any, names: { string }): boolean
	for i, name in names do
		if not app:has(`.routine-overview-row[{i}] >> role:button "Edit {name}"`) then
			return false
		end
	end
	return true
end

test("routines overview: every live agent's routines in one list, failed and skipped first, each with its agent and rhythm", function()
	local app = overview("routines_box_history")
	expect(app:has("#routines-overview")).to_be(true)
	expect(calls(app)).to_contain("list:scout")
	expect(calls(app)).to_contain("list:otto")
	expect(calls(app)).to_contain("last:r-nightly:otto")
	expect(calls(app)).to_contain("list:ada")
	-- The put-away agent isn't asked.
	expect(calls(app):find("list:old", 1, true)).to_be(nil)
	expect(app:count(".routine-overview-row")).to_be(5)
	-- Scout's computer keeps no history: its routine that couldn't fire is among the failed by what it says itself.
	expect(in_order(app, { "Nightly build check", "Year-end report", "Triage new pull requests", "Inbox sweep", "Morning brief" })).to_be(true)
	-- How each stands only where that isn't as usual, in a word; the whole of it to a reader and in the tooltip.
	expect(app:has('.routine-overview-row[1] >> "Failed"')).to_be(true)
	expect(app:has('.routine-overview-row[1] >> ~"The build machine ran out of disk"')).to_be(true)
	expect(app:has('.routine-overview-row[2] >> "Couldn\'t run"')).to_be(true)
	expect(app:has('.routine-overview-row[3] >> "Skipped"')).to_be(true)
	expect(app:has('.routine-overview-row[4] >> "Paused"')).to_be(true)
	expect(app:has('.routine-overview-row[5] >> "Paused"')).to_be(false)
	expect(app:has('.routine-overview-row[3] >> "Otto · example/atlas on GitHub"')).to_be(true)
	expect(app:has('.routine-overview-row[5] >> "Scout · Mon, Wed at 09:00"')).to_be(true)
	expect(app:has('.routine-overview-row[5] >> ~"in "')).to_be(true)
	app:hover('.routine-overview-row[3] >> role:button ~"Edit "')
	app:frames(40)
	expect(app:wait('~"When a pull request is opened or ready for review in example/atlas"', { timeout_ms = 2000 })).to_be(true)
	expect(app:has('~"Otto · devbox"')).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("routines overview: a row opens its routine in the editor", function()
	local app = overview()
	app:click('role:button "Edit Morning brief"')
	app:frames(20)
	expect(app:has('role:dialog >> role:textbox "Name"') or app:has('role:dialog >> ~"Morning brief"')).to_be(true)
end)

test("routines overview: its ⋯ runs that routine of that agent, and pauses it", function()
	local app = overview()
	-- Beside the line on hover (and on focus).
	app:hover(".routine-overview-row[1]")
	app:frames(10)
	app:click('.routine-overview-row[1] >> role:button "More"')
	app:frames(20)
	app:click('role:menu >> role:button "Run now"')
	app:frames(20)
	expect(calls(app)).to_contain("run:")
	app:hover(".routine-overview-row[5]")
	app:frames(10)
	app:click('.routine-overview-row[5] >> role:button "More"')
	app:frames(20)
	expect(app:has('role:menu >> role:button "Pause"')).to_be(true)
	expect(app:has('role:menu >> role:button "Delete"')).to_be(true)
end)

test("routines overview: none anywhere is one sentence and New routine, which asks for which agent", function()
	local app = overview("routines_none")
	expect(app:has('"No agent has a routine yet."')).to_be(true)
	expect(app:has("#routines-overview-list")).to_be(false)
	app:click("#routines-overview-new")
	app:frames(20)
	expect(app:has('~"For which agent"')).to_be(true)
	app:click('"Otto · devbox"')
	app:frames(20)
	expect(app:has("role:dialog")).to_be(true)
end)

test("routines overview: an agent whose device doesn't answer is named, and the rest still show", function()
	local app = overview("routines_box_away")
	expect(app:has('~"Couldn\'t read the routines of Otto"')).to_be(true)
	expect(app:has('~"Morning brief"')).to_be(true)
	expect(app:has('~"Nightly build check"')).to_be(false)
end)

test("routines overview: the sidebar and the palette lead there", function()
	local app = mount("agents_page_fixture.luau")
	app:resize(1400, 1000)
	app:frames(20)
	app:command("agents_page.team")
	app:command("agents_page.open")
	app:frames(30)
	expect(app:has('~"Routines"')).to_be(true)
	app:command("shell.palette")
	app:frames(20)
	app:fill('role:textbox "Search"', "skipped")
	app:frames(30)
	app:click('#palette-list >> role:option "Routines"')
	app:frames(40)
	expect(app:has("#routines-overview")).to_be(true)
end)

test("routines overview: the keyboard reaches a line's ⋯ too: tabbing onto the line shows it", function()
	local app = overview()
	local more = '.routine-overview-row[1] >> role:button "More"'
	-- Out of sight before anything is focused or hovered: it can't be clicked.
	expect((pcall(app.click, app, more))).to_be(false)
	local shown = false
	for _ = 1, 60 do
		app:key("Tab")
		app:frames(5)
		if pcall(app.click, app, more) then
			shown = true
			break
		end
	end
	expect(shown).to_be(true)
	app:frames(20)
	app:click('role:menu >> role:button "Run now"')
	app:frames(20)
	expect(calls(app)).to_contain("run:")
end)
