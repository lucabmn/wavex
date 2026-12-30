-- The pull request list's building block (ui/ds/pr_list.luau) on ui/github_list_fixture.luau:
-- stacks, where each one stands, search, the filters and opening one. Made-up data only.

local function list(case: string?, width: number?): any
	local app = mount("github_list_fixture.luau")
	app:resize(width or 1000, 1000)
	if case then
		app:set_state("github_list_fixture.case", case)
	end
	app:frames(20)
	return app
end

local function heard(app: any): { string }
	return app:state("github_list_fixture.heard") or {}
end

test("github list: pull requests built on one another get their place in the stack", function()
	local app = list()
	local a = app:state("github_list_fixture.answers")
	expect(a.stacks).to_be("41:1/3,42:2/3 on 41,43:3/3 on 42")
	expect(a.status).to_be("Draft · Changes requested · Merge conflicts · CI failing")
	expect(app:has('"Stacked: 2 of 3, on #41"')).to_be(true)
	-- Merged and closed ones are in no stack.
	expect(app:has('"Pull request 39, merged"')).to_be(true)
	expect(app:has('"Pull request 37, closed"')).to_be(true)
end)

test("github list: a row opens its pull request, and search and filters narrow the list", function()
	local app = list()
	app:click('role:button "#42 Merge edits field by field"')
	app:frames(5)
	expect(heard(app)).to_contain("open:42")
	app:click('#github-board-narrow >> role:button "Checks"')
	app:frames(10)
	app:click('"Checks failing"')
	app:frames(10)
	expect(heard(app)).to_contain("checks:failing")
	app:click('#github-board-filters >> role:tab "Reviewing"')
	app:frames(5)
	expect(heard(app)).to_contain("whose:reviewing")
	local none = list("nomatch")
	expect(none:has('~"Nothing matches “billing”"')).to_be(true)
	local filtered = list("filtered")
	expect(filtered:has('~"Nothing with these filters"')).to_be(true)
end)

test("github list: the three filters stay side by side in a narrow pane", function()
	local app = list(nil, 420)
	local function box(sel: string): { x: number, y: number, w: number }
		local x, y, w = app:tree(sel):match(" (%-?%d+),(%-?%d+) (%d+)x%d+")
		return { x = tonumber(x) :: number, y = tonumber(y) :: number, w = tonumber(w) :: number }
	end
	local state, review = box('#github-board-narrow >> role:button "State"'), box('#github-board-narrow >> role:button "Review"')
	expect(state.y).to_be(review.y)
	expect(review.x + review.w <= 420).to_be(true)
end)
