-- The command palette's pull requests (screens/shell/palette_prs) on ui/chat_fixture.luau: read from every device that keeps
-- them each time the palette opens, found only by typing, and the open chat's own with Review and Look after.

local function settle(app: any)
	app:frames(30)
end

local function calls(app: any): string
	return (app:state("calls") or "") :: any
end

local function chat(open: string?): any
	local app = mount("chat_fixture.luau")
	app:resize(900, 760)
	app:command("prs_on")
	app:command(`go_{open or "s1"}`)
	settle(app)
	return app
end

local function palette(app: any, words: string?)
	app:command("palette")
	settle(app)
	if words then
		app:fill('role:textbox "Search"', words)
		settle(app)
	end
end

test("palette prs: each device that keeps them is asked once as the palette opens, and one that doesn't answer is left out quietly", function()
	local app = chat()
	expect(calls(app):find("pr_care.list", 1, true)).to_be(nil)
	palette(app)
	expect(calls(app)).to_contain("pr_care.list:here")
	expect(calls(app)).to_contain("pr_care.list:box")
	-- The offline laptop isn't asked; typing asks nobody again.
	expect(calls(app):find("pr_care.list:old", 1, true)).to_be(nil)
	local function asked(): number
		local _, n = string.gsub(calls(app), "pr_care%.list", "")
		return n
	end
	expect(asked()).to_be(2)
	app:fill('role:textbox "Search"', "sync")
	settle(app)
	expect(asked()).to_be(2)
	expect(app:has('~"not supported"')).to_be(false)
	-- Before anything is typed, no pull request stands in the list.
	app:fill('role:textbox "Search"', "")
	settle(app)
	expect(app:has('#palette-list >> role:option ~"#42"')).to_be(false)
end)

test("palette prs: found by number, repo#n, owner/repo#n, title and address; one opens its chat with the page beside it", function()
	for _, words in { "#42", "42", "atlas#42", "acme/atlas#42", "sync settings", "https://github.com/acme/atlas/pull/42" } do
		local app = chat("s2")
		palette(app, words)
		expect(app:has('#palette-list >> role:option ~"#42 Sync settings across devices"')).to_be(true)
	end
	local app = chat("s2")
	palette(app, "acme/atlas#42")
	app:click('#palette-list >> role:option ~"#42 Sync settings across devices"')
	settle(app)
	expect(calls(app)).to_contain("pr_tab:s1:https://github.com/acme/atlas/pull/42")
	expect(app:error()).to_be(nil)
end)

test("palette prs: one no chat has opens as Open pull request, in the browser while the GitHub plugin doesn't take links", function()
	local app = chat()
	palette(app, "https://github.com/acme/atlas/pull/99")
	expect(app:has('#palette-list >> role:option ~"Open pull request acme/atlas#99"')).to_be(true)
	app:click('#palette-list >> role:option ~"Open pull request acme/atlas#99"')
	settle(app)
	expect(calls(app)).to_contain("browser:https://github.com/acme/atlas/pull/99")
	-- One a chat has is found as that chat's, not offered again.
	local again = chat()
	palette(again, "acme/atlas#42")
	expect(again:has('~"Open pull request acme/atlas#42"')).to_be(false)
end)

test("palette prs: the open chat's pull request offers Review and Look after, or Stop looking after once on", function()
	local app = chat("s1")
	palette(app, "review")
	app:click('#palette-list >> role:option "Review this pull request"')
	settle(app)
	expect(calls(app)).to_contain("reviews.start:acme/atlas#42")
	expect(calls(app)).to_contain("pr_tab:s1:https://github.com/acme/atlas/pull/42")
	palette(app, "look after")
	expect(app:has('#palette-list >> role:option "Stop looking after this pull request"')).to_be(false)
	app:click('#palette-list >> role:option "Look after this pull request"')
	settle(app)
	expect(calls(app)).to_contain("pr_care.set:s1:on")
	local on = chat("s2")
	palette(on, "look after")
	expect(on:has('#palette-list >> role:option "Stop looking after this pull request"')).to_be(true)
	on:click('#palette-list >> role:option "Stop looking after this pull request"')
	settle(on)
	expect(calls(on)).to_contain("pr_care.set:s2:off")
end)

test("palette prs: no pull request, or a device without them, offers neither", function()
	local app = mount("chat_fixture.luau")
	app:resize(900, 760)
	app:command("go_s1")
	settle(app)
	palette(app, "pull request")
	expect(app:has('#palette-list >> role:option "Review this pull request"')).to_be(false)
	expect(app:has('#palette-list >> role:option "Look after this pull request"')).to_be(false)
	expect(calls(app):find("pr_care.list", 1, true)).to_be(nil)
end)

test("palette prs: a name a chat shares keeps the chats first, and Enter opens the chat; #42 or repo#42 puts the pull requests first", function()
	local function order(app: any): (number, number)
		local tree = app:tree("#palette-list")
		local pr = tree:find("Pull requests", 1, true) or math.huge
		local chats = tree:find("Chats", 1, true) or math.huge
		return pr, chats
	end
	local app = chat("s2")
	palette(app, "atlas")
	local pr, chats = order(app)
	expect(pr < math.huge and chats < math.huge).to_be(true)
	expect(chats < pr).to_be(true)
	app:key("Enter")
	settle(app)
	expect(calls(app):find("pr_tab:", 1, true)).to_be(nil)
	for _, words in { "#42", "42", "atlas#42", "acme/atlas#42", "https://github.com/acme/atlas/pull/42" } do
		local again = chat("s2")
		palette(again, words)
		local p, c = order(again)
		expect(p < c).to_be(true)
	end
	-- The open chat's own Review stays among the actions, wherever the pull requests stand.
	local own = chat("s1")
	palette(own, "atlas review")
	expect(own:has('#palette-list >> role:option "Review this pull request"')).to_be(false)
	own:fill('role:textbox "Search"', "review this")
	settle(own)
	expect(own:has('#palette-list >> role:option "Review this pull request"')).to_be(true)
end)
