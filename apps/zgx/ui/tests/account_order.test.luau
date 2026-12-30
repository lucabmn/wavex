-- Accounts in order and what happens at a limit, in Settings → Providers (screens/settings/account_order, account/limits). On ui/account_order_fixture.luau's stand-in for the `limits.*` host actions; every test is named "account order: …".

local CLAUDE = "#settings-at-limit-claude-code"
local CODEX = "#settings-at-limit-codex"

local function calls(app: any): string
	return (app:state("order_calls") :: any) or ""
end

local function open(...: string): any
	local app = mount("account_order_fixture.luau")
	app:resize(1100, 1600)
	app:frames(20)
	for _, c in { ... } do
		app:command(`order.{c}`)
	end
	app:frames(30)
	return app
end

-- Where a node stands, from the top of the window.
local function top(app: any, selector: string): number
	local tree = app:tree(selector)
	local _, y = string.match(tree, "(%-?[%d%.]+),(%-?[%d%.]+)%s")
	return tonumber(y) or -1
end

-- `scope` "" is the whole window. The tree shortens long lines: look for their starts.
local function shows(app: any, scope: string, text: string): boolean
	local said = if scope == "" then app:tree() else app:tree(scope)
	return string.find(said or "", text, 1, true) ~= nil
end

-- The rows' order, top down, by their ids.
local function order(app: any, ids: { string }): string
	local placed = {}
	for _, id in ids do
		table.insert(placed, { id = id, y = top(app, `#account-row-{id}`) })
	end
	table.sort(placed, function(a, b)
		return a.y < b.y
	end)
	local out = {}
	for _, p in placed do
		table.insert(out, p.id)
	end
	return table.concat(out, ",")
end

local CLAUDE_ROWS = { "cl-work", "cl-home", "hub-claude-code-hub-home" }

test("account order: the device is asked once, and each agent with an account says what it does at a limit", function()
	local app = open()
	expect(calls(app)).to_contain("policies:")
	expect(app:has(CLAUDE)).to_be(true)
	expect(shows(app, CLAUDE, "At a limit")).to_be(true)
	expect(shows(app, CLAUDE, "Ask me")).to_be(true)
	-- More than one account: where the next one comes from.
	expect(shows(app, CLAUDE, "Next account from the order above; drag to reorder.")).to_be(true)
	-- One account: no order to set, and still a choice; the choices say what they do.
	expect(app:has(CODEX)).to_be(true)
	expect(shows(app, CODEX, "Ask me")).to_be(true)
	expect(shows(app, CODEX, "drag to reorder")).to_be(false)
	-- No account: nothing to choose.
	expect(app:has("#settings-at-limit-grok")).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("account order: own and hub accounts stand in the saved order, the rest after as they came", function()
	local app = open("saved")
	expect(order(app, CLAUDE_ROWS)).to_be("hub-claude-code-hub-home,cl-work,cl-home")
	expect(shows(app, CLAUDE, "Use the next account")).to_be(true)
	expect(shows(app, CLAUDE, "Next account from the order above")).to_be(true)
end)

test("account order: an account moved with Alt+arrow keeps the whole order on the device", function()
	local app = open()
	expect(order(app, CLAUDE_ROWS)).to_be("cl-work,cl-home,hub-claude-code-hub-home")
	app:click("#account-row-cl-work")
	app:key("alt+ArrowDown")
	app:frames(30)
	expect(order(app, CLAUDE_ROWS)).to_be("cl-home,cl-work,hub-claude-code-hub-home")
	expect(calls(app)).to_contain("set:claude-code:cl-home+cl-work+hub-claude-code-hub-home:-")
end)

test("account order: an account dragged onto another takes its place", function()
	local app = open()
	app:drag("#account-row-hub-claude-code-hub-home", "#account-row-cl-work")
	app:frames(30)
	expect(string.sub(order(app, CLAUDE_ROWS), 1, #"hub-claude-code-hub-home")).to_be("hub-claude-code-hub-home")
	expect(calls(app)).to_contain("set:claude-code:hub-claude-code-hub-home+")
end)

test("account order: a refused order goes back and says so", function()
	local app = open("refuse")
	app:click("#account-row-cl-work")
	app:key("alt+ArrowDown")
	app:frames(30)
	expect(order(app, CLAUDE_ROWS)).to_be("cl-work,cl-home,hub-claude-code-hub-home")
	expect(shows(app, "", "Couldn't keep the order of Claude Code's accounts")).to_be(true)
end)

test("account order: the choice at a limit is kept", function()
	local app = open()
	app:click(`{CLAUDE} >> role:button "What Claude Code does at a limit"`)
	app:frames(10)
	expect(app:has('role:menuitem "Use the next account"')).to_be(true)
	app:click('role:menuitem "Use the next account"')
	app:frames(20)
	expect(calls(app)).to_contain("set:claude-code:-:switch")
	expect(shows(app, CLAUDE, "Use the next account")).to_be(true)
end)

test("account order: with one account the next account isn't offered, waiting is", function()
	local app = open()
	app:click(`{CODEX} >> role:button "What Codex does at a limit"`)
	app:frames(10)
	expect(app:has('role:menuitem "Wait for the reset"')).to_be(true)
	expect(app:has('role:menuitem "Use the next account"')).to_be(false)
	app:click('role:menuitem "Wait for the reset"')
	app:frames(20)
	expect(calls(app)).to_contain("set:codex:-:wait")
	expect(shows(app, CODEX, "Wait for the reset")).to_be(true)
end)

test("account order: a refused choice goes back and says so", function()
	local app = open("refuse")
	app:click(`{CLAUDE} >> role:button "What Claude Code does at a limit"`)
	app:frames(10)
	app:click('role:menuitem "Wait for the reset"')
	app:frames(20)
	expect(shows(app, CLAUDE, "Ask me")).to_be(true)
	expect(shows(app, "", "Couldn't change what Claude Code does at a limit")).to_be(true)
end)

test("account order: an engine without it shows the card as it was, and nothing moves", function()
	local app = open("old")
	expect(calls(app)).to_contain("limits.policies:unknown")
	expect(app:has(CLAUDE)).to_be(false)
	expect(app:has("#account-row-cl-work")).to_be(true)
	app:click("#account-row-cl-work")
	app:key("alt+ArrowDown")
	app:frames(20)
	expect(order(app, CLAUDE_ROWS)).to_be("cl-work,cl-home,hub-claude-code-hub-home")
	expect(string.find(calls(app), "set:", 1, true)).to_be_nil()
	expect(app:error()).to_be_nil()
end)

test("account order: an account metered by credit names its meter, never a raw key", function()
	local app = open("credit")
	expect(app:has("#account-row-cu1")).to_be(true)
	expect(shows(app, "#account-row-cu1", "Credit")).to_be(true)
	expect(shows(app, "", "ds.provider_card")).to_be(false)
end)
