-- What stands over the composer (the limit card, a plugin's line placed before it, the card of what the chat asks), one large card at a time, counted in the room the transcript keeps at its foot.

local function settle(app: any)
	app:frames(30)
end

local function chat(): any
	local app = mount("chat_fixture.luau")
	app:resize(900, 760)
	app:command("go_s1")
	settle(app)
	return app
end

-- The first shown line's place: x, y, width, height.
local function rect(app: any, selector: string): (number, number, number, number)
	for line in app:tree(selector):gmatch("[^\n]+") do
		local x, y, w, h = line:match(" (%-?%d+),(%-?%d+) (%d+)x(%d+)")
		if x and not line:find(" hidden", 1, true) then
			return tonumber(x) :: number, tonumber(y) :: number, tonumber(w) :: number, tonumber(h) :: number
		end
	end
	return 0, 0, 0, 0
end

-- Where the transcript's last words end, and where what stands over the composer begins.
local function last_words_end(app: any): number
	local bottom = 0
	for line in app:tree("#transcript"):gmatch("[^\n]+") do
		local y, h = line:match(" %-?%d+,(%-?%d+) %d+x(%d+)")
		if line:find('text "', 1, true) and y and not line:find(" hidden", 1, true) then
			bottom = math.max(bottom, tonumber(y) :: number + tonumber(h) :: number)
		end
	end
	return bottom
end

local function frame_top(app: any): number
	local _, y = rect(app, "#chat-composer-frame")
	return y
end

local function y_of(app: any, words: string): number
	local _, y = rect(app, `~"{words}"`)
	return y
end

test("a plan limit stands over the composer and the run's error that says the same is left out until it's over", function()
	local app = chat()
	app:command("limit_hit")
	settle(app)
	expect(app:has("#chat-limit-card")).to_be(true)
	expect(app:has('~"Work is at its limit"')).to_be(true)
	expect(app:has('~"You\'ve reached your plan\'s usage limit"')).to_be(false)
	expect(last_words_end(app) <= frame_top(app)).to_be(true)
	app:command("limit_clear")
	settle(app)
	expect(app:has("#chat-limit-card")).to_be(false)
	expect(app:has('~"You\'ve reached your plan\'s usage limit"')).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("the limit card takes its keys from the composer while nothing is typed", function()
	local app = chat()
	app:command("limit_hit")
	settle(app)
	app:click('role:textbox "Message"')
	app:type('role:textbox "Message"', "x")
	app:key("2")
	settle(app)
	expect((app:state("calls") or ""):find("limit_resolve", 1, true)).to_be(nil)
	app:fill('role:textbox "Message"', "")
	settle(app)
	app:key("2")
	settle(app)
	expect(app:state("calls")).to_contain("limit_resolve:s1:wait:-")
	expect(app:wait('~"Waiting for Work to reset"', { timeout_ms = 2000 })).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("what the chat asks comes first: the limit card waits behind it, and the pull request's line stays narrow, under the card and on the composer", function()
	local app = chat()
	app:command("limit_hit")
	app:command("pr_line")
	app:command("ask_always")
	settle(app)
	expect(app:has('~"pnpm test"')).to_be(true)
	expect(app:has("#chat-limit-card")).to_be(false)
	expect(app:has("#pr-care")).to_be(true)
	local _, line_y, _, line_h = rect(app, "#pr-care")
	expect(line_h <= 32).to_be(true)
	local _, composer_y = rect(app, "#chat-composer")
	expect(line_y + line_h <= composer_y).to_be(true)
	app:click('role:button "Allow"')
	settle(app)
	expect(app:wait("#chat-limit-card", { timeout_ms = 2000 })).to_be(true)
	-- The card stands over the plugins' lines, and they sit on the composer (its rows' order, top down).
	local _, card_y, _, card_h = rect(app, "#chat-limit-card")
	_, line_y = rect(app, "#pr-care")
	_, composer_y = rect(app, "#chat-composer")
	expect(card_y + card_h <= line_y).to_be(true)
	expect(line_y + line_h <= composer_y).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("at the end, the transcript stays at its end as what stands over the composer comes and goes", function()
	local app = chat()
	local alone = app:state("chat_dock_h")
	-- The pull request's line alone counts its own height in the dock, and its gap to what stands under it.
	app:command("pr_line")
	settle(app)
	expect(math.abs(app:state("chat_dock_h") - alone - 32) < 1).to_be(true)
	app:command("pr_line")
	settle(app)
	for _, step in { "pr_line", "limit_hit", "ask_always", "limit_clear", "pr_line" } do
		app:command(step)
		settle(app)
		local words, top = last_words_end(app), frame_top(app)
		expect(`{step}: {words <= top}`).to_be(`{step}: true`)
		expect(`{step}: {top - words <= 72}`).to_be(`{step}: true`)
	end
	expect(app:error()).to_be(nil)
end)

test("scrolled up, nothing in the transcript moves as what stands over the composer comes and goes", function()
	local app = chat()
	app:scroll("#transcript", -900)
	settle(app)
	local was = y_of(app, "Question number 28")
	expect(was > 38).to_be(true)
	for _, step in { "pr_line", "limit_hit", "limit_clear", "pr_line" } do
		app:command(step)
		settle(app)
		expect(`{step}: {y_of(app, "Question number 28")}`).to_be(`{step}: {was}`)
	end
	expect(app:error()).to_be(nil)
end)

test("Settings → Shortcuts: Enter steers as it comes; off, Enter queues, as the send menu does, and back", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.sign_in")
	app:command("shell.settings")
	app:frames(20)
	app:click('#settings-nav >> role:tab "Shortcuts"')
	app:frames(30)
	local switch = '#settings-page >> role:switch "Enter steers"'
	expect(app:has(switch)).to_be(true)
	expect(app:tree("#settings-page"):find("While an agent works", 1, true) ~= nil).to_be(true)
	expect(app:tree(switch)).never.to_contain("unchecked")
	app:click(switch)
	app:frames(20)
	local map = app:state("shell_keymap") or {}
	expect(`{map["chat.send_steer"]}|{map["chat.send_queue"]}`).to_be("alt+enter|enter")
	app:click(switch)
	app:frames(20)
	map = app:state("shell_keymap") or {}
	expect(`{map["chat.send_steer"]}|{map["chat.send_queue"]}`).to_be("nil|nil")
	expect(app:error()).to_be(nil)
end)

test("a chat moving to another device says so first, holds the composer with its draft, and the limit card waits behind it", function()
	local app = chat()
	app:command("limit_hit")
	app:command("type_words")
	settle(app)
	app:command("move_sending")
	settle(app)
	expect(app:has('#chat-composer-frame >> ~"Moving to"')).to_be(true)
	expect(app:has("#chat-limit-card")).to_be(false)
	expect(app:tree('#chat-composer >> role:button "Send message"'):find(" disabled", 1, true) ~= nil).to_be(true)
	expect(last_words_end(app) <= frame_top(app)).to_be(true)
	app:command("move_none")
	settle(app)
	expect(app:has('~"Moving to"')).to_be(false)
	expect(app:wait("#chat-limit-card", { timeout_ms = 2000 })).to_be(true)
	expect(app:tree('#chat-composer >> role:button "Send message"'):find(" disabled", 1, true) ~= nil).to_be(false)
	expect(app:tree('role:textbox "Message"'):find("Also check the docs folder", 1, true) ~= nil).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("the composer's Work in menu moves the chat to another device, where there is one", function()
	local app = chat()
	app:click('#composer-toolbar >> role:button ~"Branch"')
	settle(app)
	expect(app:wait('~"Move to…"', { timeout_ms = 2000 })).to_be(true)
	app:click('~"Move to…"')
	settle(app)
	expect(app:state("chat_move_open")).to_be(true)
	expect(app:state("chat_move_to")).to_be("studio")
	expect(app:error()).to_be(nil)
end)
