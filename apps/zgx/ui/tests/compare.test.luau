-- A comparison of one task on several models: its page (screens/compare) and its row in the sidebar (shell/compare_rows), on ui/compare_fixture.luau with ui/compare_stub.luau; every test is named "compare: …".

local SIDE = "#shell-sidebar"
local TITLE = "Make the date helpers pass the slow suite"

local function settle(app: any)
	app:frames(30)
end

local function calls(app: any): string
	return (app:state("compare_calls") or "") :: any
end

local function shell(...: string): any
	local app = mount("compare_fixture.luau")
	app:resize(1440, 1000)
	settle(app)
	for _, c in { ... } do
		app:command(`compare.{c}`)
		settle(app)
	end
	return app
end

-- Its page, in the states named.
local function page(...: string): any
	local states = { ... }
	local app = shell(table.unpack(states))
	app:command("compare.go")
	settle(app)
	return app
end

local function box(app: any, sel: string): { x: number, y: number, w: number, h: number }?
	local line = string.match(app:tree(sel), "[^\n]+")
	if not line then
		return nil
	end
	local x, y, w, h = string.match(line, "(%-?[%d%.]+),(%-?[%d%.]+) ([%d%.]+)x([%d%.]+)")
	if not x then
		return nil
	end
	return { x = tonumber(x) :: number, y = tonumber(y) :: number, w = tonumber(w) :: number, h = tonumber(h) :: number }
end

local function count(text: string, words: string): number
	local _, n = string.gsub(text, words, "")
	return n
end

local function disabled(app: any, sel: string): boolean
	return app:tree(sel):find("disabled", 1, true) ~= nil
end

test("compare: the sidebar shows one row for the comparison in place of its three chats", function()
	local app = shell()
	local side = app:tree(SIDE)
	expect(count(side, TITLE)).to_be(1)
	expect(app:has(`{SIDE} >> role:button "{TITLE}"`)).to_be(true)
	expect(side).never.to_contain("Claude Opus 5.5")
	expect(app:error()).to_be_nil()
end)

test("compare: choosing its row opens the comparison and unfolds its chats, each by its model", function()
	local app = shell()
	app:click(`{SIDE} >> role:button "{TITLE}"`)
	settle(app)
	expect(app:has("#compare-page")).to_be(true)
	local side = app:tree(SIDE)
	expect(side).to_contain("Claude Opus 5.5")
	expect(side).to_contain("GPT 6.3")
	expect(side).to_contain("Composer 2")
	-- Its menu folds them again.
	app:right_click(`{SIDE} >> role:button "{TITLE}"`)
	settle(app)
	expect(app:has('role:menuitem "Open comparison"')).to_be(true)
	app:click('role:menuitem "Hide its chats"')
	settle(app)
	expect(app:tree(SIDE)).never.to_contain("Claude Opus 5.5")
end)

test("compare: where this Wavex doesn't compare, its chats stand as they are", function()
	local app = shell("old_here")
	local side = app:tree(SIDE)
	expect(count(side, TITLE)).to_be(3)
end)

test("compare: the entries stand side by side, each with its changes, time, cost where known and last words", function()
	local app = page()
	expect(app:text("#compare-title")).to_be(TITLE)
	expect(app:text("#compare-caption")).to_be("3 models, each in its own copy of the project")
	local a, b, c = box(app, "#compare-entry-c1"), box(app, "#compare-entry-c2"), box(app, "#compare-entry-c3")
	expect(a and b and c).never.to_be_nil()
	expect((a :: any).y).to_be((b :: any).y)
	expect((b :: any).x > (a :: any).x).to_be(true)
	expect(app:tree("#compare-entry-c1-facts")).to_contain("3 files · 6 min · $0.84")
	expect(app:tree("#compare-entry-c2-facts")).to_contain("6 files · 9 min")
	expect(app:tree("#compare-entry-c2-facts")).never.to_contain("$")
	expect(app:tree("#compare-entry-c1-summary")).to_contain("Both failures came from")
	expect(app:text("#compare-entry-c1-name")).to_be("Claude Opus 5.5")
end)

test("compare: narrow, the entries stand one under another", function()
	local app = page()
	app:resize(760, 900)
	settle(app)
	local a, b = box(app, "#compare-entry-c1"), box(app, "#compare-entry-c2")
	expect(a and b).never.to_be_nil()
	expect((b :: any).y >= (a :: any).y + (a :: any).h).to_be(true)
	local v = box(app, "#compare-verdict")
	expect(v).never.to_be_nil()
	local c = box(app, "#compare-entry-c3") :: any
	expect((v :: any).y >= c.y + c.h).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("compare: the first entry's changes show under the cards, and each entry's on request", function()
	local app = page()
	expect(calls(app)).to_contain("diff:c1")
	expect(app:has("#compare-diff")).to_be(true)
	expect(app:tree("#compare-diff")).to_contain("zone.ts")
	app:click("#compare-diff-of-c2")
	settle(app)
	expect(calls(app)).to_contain("diff:c2")
	expect(app:tree("#compare-diff")).to_contain("parse.ts")
	app:click("#compare-diff-of-c3")
	settle(app)
	expect(app:has("#compare-diff-none")).to_be(true)
end)

test("compare: with the cards side by side, the first file's lines show too, and the changes stand as tall as they are", function()
	local app = page()
	-- Wide, the list once showed only file names: their lines could be read nowhere on the page.
	expect(app:tree("#compare-diff")).to_contain("never the machine's own")
	local one = box(app, "#compare-diff") :: any
	expect(one).never.to_be_nil()
	expect(one.h <= 560).to_be(true)
	app:click("#compare-diff-of-c2")
	settle(app)
	local two = box(app, "#compare-diff") :: any
	expect(two.h < one.h).to_be(true)
	expect(app:tree("#compare-diff")).to_contain("fromIso")
	expect(app:error()).to_be_nil()
end)

test("compare: each entry has one line of actions, and the reviewer is one line without a card", function()
	local app = page()
	expect(app:has("#compare-entry-c1-changes")).to_be(false)
	local open, pick = box(app, "#compare-entry-c1-open") :: any, box(app, "#compare-entry-c1-pick") :: any
	expect(open.y).to_be(pick.y)
	local select, ask = box(app, '#compare-verdict >> role:button "Reviewer"') :: any, box(app, "#compare-verdict-ask") :: any
	expect(select.y).to_be(ask.y)
	expect(app:tree("#compare-verdict")).never.to_contain("A reviewer reads every change")
end)

test("compare: the changes list every file the engine names, with its own state, the patch's lines where it has them", function()
	local app = page()
	local tree = app:tree("#compare-diff")
	expect(tree).to_contain("zone.ts")
	expect(tree).to_contain("dates.slow.test.ts")
	expect(tree).to_contain("zones.png")
	expect(app:has("#compare-diff-cut")).to_be(false)
	app:click("#compare-diff-of-c2")
	app:frames(30)
	expect(app:tree("#compare-diff")).to_contain("parse.ts")
	expect(app:error()).to_be_nil()
end)

test("compare: a patch the engine cut short says so over the changes", function()
	local app = page("cut")
	expect(app:has("#compare-diff")).to_be(true)
	expect(app:text("#compare-diff-cut")).to_contain("Only part of the changes")
end)

test("compare: changes that can't be loaded say so and load again", function()
	local app = page("fail.diff")
	expect(app:has("#compare-diff-failed")).to_be(true)
	app:click('#compare-diff-failed >> role:button "Try again"')
	settle(app)
	expect(app:has("#compare-diff")).to_be(true)
end)

test("compare: Open chat goes into the entry's chat", function()
	local app = page()
	app:click("#compare-entry-c2-open")
	settle(app)
	expect(app:state("compare_opened_chat")).to_be("c2")
end)

test("compare: while models work, each says how it stands and the verdict waits", function()
	local app = page("state.running")
	expect(app:tree("#compare-entry-c1")).to_contain("At work…")
	expect(app:tree("#compare-entry-c2-summary")).to_contain("keep the old names")
	-- Nothing changed yet: no "+0 −0", no "0 files".
	expect(app:tree("#compare-entry-c3-facts")).never.to_contain("files")
	expect(app:tree("#compare-entry-c3-facts")).to_contain("Under a minute")
	expect(app:error()).to_be_nil()
	expect(app:text("#compare-verdict-words")).to_be("Once every model has finished, a reviewer can compare them.")
	expect(disabled(app, "#compare-verdict-ask")).to_be(true)
end)

test("compare: a verdict is asked of the reviewer picked, and its recommendation comes with reasons", function()
	local app = page()
	expect(disabled(app, "#compare-verdict-ask")).to_be(true)
	app:click('#compare-verdict >> role:button "Reviewer"')
	settle(app)
	app:click('role:menuitem "GPT 6.3"')
	settle(app)
	app:click("#compare-verdict-ask")
	settle(app)
	expect(calls(app)).to_contain("judge:codex/gpt-6")
	expect(app:has("#compare-verdict-running")).to_be(true)
	expect(app:tree("#compare-verdict-running")).to_contain("GPT 6.3 is reading the changes…")
	app:command("compare.state.verdict_done")
	settle(app)
	expect(app:text("#compare-verdict-words")).to_be("GPT 6.3 recommends Claude Opus 5.5.")
	expect(app:tree("#compare-entry-c1")).to_contain("Recommended")
	expect(app:tree("#compare-entry-c3-reason")).to_contain("Weaker: Hides the bug")
	expect(app:tree("#compare-entry-c2-reason")).to_contain("Good: Adds tests")
end)

test("compare: a verdict that fails says why and can be asked again", function()
	local app = page("state.verdict_failed")
	expect(app:text("#compare-verdict-words")).to_be("No verdict: The reviewer's account is at its limit.")
	expect(app:tree("#compare-verdict")).to_contain("Ask again")
end)

test("compare: continuing with one asks whether to archive the others, says nothing is deleted, and goes on in it", function()
	local app = page()
	app:click("#compare-entry-c2-pick")
	settle(app)
	expect(app:has("#compare-pick-dialog")).to_be(true)
	expect(app:has('role:dialog >> ~"Continue with GPT 6.3"')).to_be(true)
	expect(app:text("#compare-pick-note")).to_contain("Nothing is deleted")
	app:click('role:radio "Archive the other chats"')
	settle(app)
	app:click('role:dialog >> role:button "Continue"')
	settle(app)
	expect(calls(app)).to_contain("pick:c2:archive")
	expect(app:state("compare_opened_chat")).to_be("c2")
end)

test("compare: continuing keeps the others unless asked, and a failure leaves the dialog with what to do", function()
	local app = page("fail.pick")
	app:click("#compare-entry-c1-pick")
	settle(app)
	app:click('role:dialog >> role:button "Continue"')
	settle(app)
	expect(calls(app)).to_contain("pick:c1:keep")
	expect(app:has("#compare-pick-failed")).to_be(true)
	expect(app:state("compare_opened_chat")).to_be("")
end)

test("compare: once one is continued, it says so and the others step back", function()
	local app = page("state.picked")
	expect(app:tree("#compare-entry-c1")).to_contain("Continued")
	expect(app:has("#compare-entry-c1-pick")).to_be(false)
	expect(app:has("#compare-entry-c2-pick")).to_be(false)
end)

test("compare: an entry that failed says why, and can't be continued", function()
	local app = page("state.failed_one")
	expect(app:tree("#compare-entry-c3-summary")).to_contain("Stopped: Its copy of the project couldn't be made")
	expect(app:has("#compare-entry-c3-pick")).to_be(false)
end)

test("compare: a comparison that isn't there says so", function()
	local app = page("none")
	expect(app:has("#compare-page")).to_be(true)
	expect(app:tree("#compare-page")).to_contain("This comparison isn't here")
	expect(app:error()).to_be_nil()
end)
