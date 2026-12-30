-- A chat whose account hit its plan limit: the calm card above the composer (screens/chat/limit_card), on ui/limit_card_fixture.luau's stand-in for the `limits.*` host actions; every test is named "limit card: …".

local CARD = "#chat-limit-card"

local function calls(app: any): string
	return (app:state("limit_calls") :: any) or ""
end

local function open(...: string): any
	local app = mount("limit_card_fixture.luau")
	app:resize(1000, 760)
	app:frames(10)
	for _, c in { ... } do
		app:command(`limit.{c}`)
	end
	app:frames(20)
	return app
end

local function shows(app: any, scope: string, text: string): boolean
	return app:tree(scope):find(text, 1, true) ~= nil
end

test("limit card: nothing stands while the chat has no limit, and the chat's limit is watched", function()
	local app = open()
	expect(app:has(CARD)).to_be(false)
	expect(calls(app)).to_contain("watch:chat-1:")
	expect(app:error()).to_be_nil()
end)

test("limit card: it says which account, what's left until it resets, and the three ways on, one line each", function()
	local app = open("asking")
	expect(app:has(CARD)).to_be(true)
	expect(shows(app, CARD, "Work is at its limit")).to_be(true)
	expect(app:text("#chat-limit-when")).to_contain("in 1 h 12 min")
	expect(app:text("#chat-limit-when")).to_contain("Resets in ")
	expect(app:has('role:button "Use Home"')).to_be(true)
	expect(shows(app, "#chat-limit-wait", "Wait until ")).to_be(true)
	expect(app:has('role:button "Switch model…"')).to_be(true)
	-- What a way does beyond its words is in its tooltip, not a second line.
	expect(shows(app, CARD, "Goes on where it stopped.")).to_be(false)
	app:hover('role:button "Use Home"')
	expect(app:wait('"Goes on where it stopped."', { timeout_ms = 5000 })).to_be(true)
end)

test("limit card: Use the next account goes on with it and the card goes", function()
	local app = open("asking")
	app:click('role:button "Use Home"')
	app:frames(20)
	expect(calls(app)).to_contain("resolve:chat-1:switch:cl-home")
	expect(app:has(CARD)).to_be(false)
end)

test("limit card: Wait says the chat goes on by itself, with Use now and Don't wait", function()
	local app = open("asking")
	app:click("#chat-limit-wait")
	app:frames(20)
	expect(calls(app)).to_contain("resolve:chat-1:wait:-")
	expect(shows(app, CARD, "Waiting for Work to reset")).to_be(true)
	expect(app:text("#chat-limit-when")).to_contain("goes on by itself")
	expect(app:has('role:button "Use Home now"')).to_be(true)
	app:click('role:button "Don\'t wait"')
	app:frames(20)
	expect(calls(app)).to_contain("resolve:chat-1:cancel:-")
	expect(shows(app, CARD, "Work is at its limit")).to_be(true)
end)

test("limit card: with more than one account, a quiet link opens their order in Settings", function()
	local app = open("asking")
	expect(app:has("#chat-limit-order")).to_be(false)
	app:command("limit.two_accounts")
	app:frames(20)
	expect(app:has('#chat-limit-order >> "Order of accounts…"')).to_be(true)
	app:click("#chat-limit-order")
	app:frames(10)
	expect(calls(app)).to_contain("target:,settings:providers")
	expect(app:error()).to_be_nil()
end)

test("limit card: Switch model opens the picker and leaves the limit as it is", function()
	local app = open("asking")
	app:click('role:button "Switch model…"')
	app:frames(10)
	expect(calls(app)).to_contain("switch_model")
	expect(string.find(calls(app), "resolve:", 1, true)).to_be_nil()
	expect(app:has(CARD)).to_be(true)
end)

test("limit card: the keys are the question card's, a number takes its way", function()
	local app = open("asking")
	app:key("2")
	app:frames(20)
	expect(calls(app)).to_contain("resolve:chat-1:wait:-")
	-- Waiting: the first is Use now.
	app:key("1")
	app:frames(20)
	expect(calls(app)).to_contain("resolve:chat-1:switch:cl-home")
end)

test("limit card: the arrows walk the ways and Enter takes the one walked to", function()
	local app = open("asking")
	app:key("ArrowDown")
	app:key("ArrowDown")
	app:key("ArrowDown")
	app:frames(5)
	app:key("Enter")
	app:frames(10)
	expect(calls(app)).to_contain("switch_model")
	app:key("ArrowUp")
	app:key("ArrowUp")
	app:frames(5)
	app:key("Enter")
	app:frames(20)
	expect(calls(app)).to_contain("resolve:chat-1:switch:cl-home")
end)

test("limit card: without a next account it offers waiting and another model only", function()
	local app = open("no_next")
	expect(app:has('role:button "Use Home"')).to_be(false)
	expect(app:has("#chat-limit-wait")).to_be(true)
	app:key("1")
	app:frames(20)
	expect(calls(app)).to_contain("resolve:chat-1:wait:-")
end)

test("limit card: a message not worked on yet is said to go with the next account", function()
	local app = open("unsent")
	app:hover('role:button "Use Home"')
	expect(app:wait('"Works on your last message with it."', { timeout_ms = 5000 })).to_be(true)
end)

test("limit card: a reset days away names its day, an unknown one says so", function()
	local app = open("far")
	expect(app:text("#chat-limit-when")).to_contain("in 49 h")
	app:command("limit.unknown")
	app:frames(20)
	expect(app:text("#chat-limit-when")).to_be("The agent didn't say when it resets.")
	expect(app:has('role:button "Wait for the reset"')).to_be(true)
end)

test("limit card: a refused answer keeps the card and says what to do", function()
	local app = open("asking", "refuse")
	app:click('role:button "Use Home"')
	app:frames(20)
	expect(app:has(CARD)).to_be(true)
	expect(app:has("#chat-limit-refused")).to_be(true)
	app:click('role:button "Use Home"')
	app:frames(20)
	expect(app:has(CARD)).to_be(false)
end)

test("limit card: a chat that went on by itself has a line, not a card", function()
	local app = open("switched")
	expect(app:has(CARD)).to_be(false)
	expect(app:has("#chat-limit-switched-chat-1")).to_be(true)
	expect(shows(app, "#chat-limit-switched-chat-1", "Went on with Home: Work is at its limit.")).to_be(true)
end)

test("limit card: moved to another agent, the card steps aside", function()
	local app = open("asking", "other")
	expect(app:has(CARD)).to_be(false)
end)

-- A node's box from the tree: x, y, w, h.
local function box(app: any, selector: string): (number, number, number, number)
	local line = string.match(app:tree(selector), "[^\n]+") or ""
	local x, y, w, h = string.match(line, "(%-?[%d%.]+),(%-?[%d%.]+) ([%d%.]+)x([%d%.]+)")
	return tonumber(x) or 0, tonumber(y) or 0, tonumber(w) or 0, tonumber(h) or 0
end

test("limit card: the last way keeps the card's own room below it, as above and at its sides", function()
	for _, state in { "asking", "waiting", "no_next" } do
		local app = open(state)
		local cx, cy, cw, ch = box(app, CARD)
		local last = if state == "waiting" then "#chat-limit-cancel" else "#chat-limit-model"
		local rx, ry, rw, rh = box(app, last)
		expect(cy + ch - (ry + rh) >= 15).to_be(true)
		expect(rx - cx >= 15).to_be(true)
		expect(cx + cw - (rx + rw) >= 15).to_be(true)
	end
end)
