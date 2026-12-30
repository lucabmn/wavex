-- Every agent's routines on one page (route "routines", screens/agents/routines `Overview`) on ui/agents_page_fixture.luau:
-- what failed last time, then what was skipped, then the rest; a row opens its editor, Run now and the switch act on it.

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

test("routines overview: every live agent's routines, failed and skipped apart from the rest, each with its agent and device", function()
	local app = overview("routines_box_history")
	expect(app:has("#routines-overview")).to_be(true)
	expect(calls(app)).to_contain("list:scout")
	expect(calls(app)).to_contain("list:otto")
	expect(calls(app)).to_contain("last:r-nightly:otto")
	expect(calls(app)).to_contain("list:ada")
	-- The put-away agent isn't asked.
	expect(calls(app):find("list:old", 1, true)).to_be(nil)
	expect(app:has('#routines-overview-failed >> ~"Nightly build check"')).to_be(true)
	expect(app:has('#routines-overview-failed >> ~"The build machine ran out of disk"')).to_be(true)
	-- Scout's computer keeps no history: its routine that couldn't fire is among the failed by what it says itself.
	expect(app:has('#routines-overview-failed >> ~"Year-end report"')).to_be(true)
	expect(app:has('#routines-overview-skipped >> ~"Triage new pull requests"')).to_be(true)
	expect(app:has('#routines-overview-skipped >> ~"When a pull request is opened or ready for review in example/atlas"')).to_be(true)
	expect(app:has('#routines-overview-rest >> ~"Morning brief"')).to_be(true)
	expect(app:has('#routines-overview-rest >> ~"Inbox sweep"')).to_be(true)
	expect(app:has('#routines-overview-rest >> ~"Scout · MacBook Pro"')).to_be(true)
	expect(app:has('#routines-overview-failed >> ~"Otto · devbox"')).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("routines overview: a row opens its routine in the editor", function()
	local app = overview()
	app:click('role:button "Edit Morning brief"')
	app:frames(20)
	expect(app:has('role:dialog >> role:textbox "Name"') or app:has('role:dialog >> ~"Morning brief"')).to_be(true)
end)

test("routines overview: Run now runs that routine of that agent", function()
	local app = overview()
	app:click('#routines-overview-failed >> role:button "Run now"')
	app:frames(20)
	expect(calls(app)).to_contain("run:")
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
