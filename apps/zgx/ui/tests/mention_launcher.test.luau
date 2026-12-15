-- The list `@`, `/` and `$` open in the chat's field. Every test's name starts "mention list: ", which `composer_atoms_tests::mention_launcher_luau_suite_passes` runs them by.
local BOX = 'role:textbox "Message"'

local function settle(app: any)
	app:frames(30)
end

-- A chat of the fixture; `fixture` the one with the person's agents in it.
local function chat(fixture: string?): any
	local app = mount(fixture or "chat_fixture.luau")
	app:resize(1000, 800)
	app:command("go_s2")
	settle(app)
	return app
end

-- The list's lines in order: each row's name, and "# Heading" for a group's heading.
local function rows(app: any): { string }
	local out = {}
	for line in app:tree("#mention-launcher"):gmatch("[^\n]+") do
		local option = line:match('option "([^"]+)"')
		local heading = line:match('^%s*@%d+ text "(%u%a+)" %-?%d+,%-?%d+ %d+x16$')
		if option then
			table.insert(out, option)
		elseif heading then
			table.insert(out, `# {heading}`)
		end
	end
	return out
end

local function open_now(app: any): boolean
	for line in app:tree():gmatch("[^\n]+") do
		if line:find("#mention-popover", 1, true) then
			return not line:find(" hidden", 1, true)
		end
	end
	return false
end

local function field_has_keys(app: any): boolean
	for line in app:tree():gmatch("[^\n]+") do
		if line:find(" focused", 1, true) then
			return line:find('textbox "Message"', 1, true) ~= nil
		end
	end
	return false
end

local function expect_mention(app: any, label: string, link: string)
	expect(app:text(BOX)).to_be(label .. " ")
	local atoms = app:state("chat.composer.atoms")
	expect(#atoms).to_be(1)
	expect(atoms[1].data.trigger).to_be("@")
	expect(atoms[1].data.link).to_be(link)
end

-- Each row's box ("x,y wxh") by its name.
local function boxes(app: any): { [string]: string }
	local out: { [string]: string } = {}
	for line in app:tree("#mention-launcher"):gmatch("[^\n]+") do
		local name, box = line:match('option "([^"]+)" (%-?%d+,%-?%d+ %d+x%d+)')
		if name then
			out[name] = box
		end
	end
	return out
end

test("mention list: `@` opens one quiet list, its groups headed in order, with keyboard hints and no tabs or count", function()
	local app = chat()
	app:command("drop_pictures")
	settle(app)
	app:type(BOX, "@")
	settle(app)
	local shown = rows(app)
	local files, chats, attached = table.find(shown, "# Files"), table.find(shown, "# Chats"), table.find(shown, "# Attachments")
	expect(files ~= nil and chats ~= nil and attached ~= nil).to_be(true)
	expect((files :: number) < (chats :: number) and (chats :: number) < (attached :: number)).to_be(true)
	expect(shown).to_contain("zgx.png")
	local tree = app:tree("#mention-launcher")
	expect(tree).never.to_contain(" tab ")
	expect(tree).to_contain("Navigate")
	expect(tree).to_contain("Insert")
	for _, words in { "results", "Switch tab" } do
		expect(tree).never.to_contain(words)
	end
end)

test("mention list: the person's agents come first, before the files", function()
	local app = chat("composer_chat_fixture.luau")
	app:type(BOX, "@")
	settle(app)
	local shown = rows(app)
	expect(shown[1]).to_be("# Agents")
	expect(shown[2]).to_be("Maya")
	expect((table.find(shown, "# Agents") :: number) < (table.find(shown, "# Files") :: number)).to_be(true)
	expect(app:tree("#mention-1")).to_contain("Frontend")
end)

test("mention list: an `@` before what's written, the caret back past it, lists the other chats too; a draft with none lists them once one is typed", function()
	local app = chat()
	app:fill(BOX, "@ please look")
	settle(app)
	app:key("cmd+ArrowUp")
	app:key("ArrowRight")
	settle(app)
	expect(rows(app)).to_contain("# Chats")
	expect(rows(app)).to_contain("Long chat")
	app:fill(BOX, "")
	settle(app)
	app:type(BOX, "see @")
	settle(app)
	expect(rows(app)).to_contain("Long chat")
end)

test("mention list: what's typed narrows every group at once, and a group left with nothing loses its heading", function()
	local app = chat()
	app:command("drop_pictures")
	settle(app)
	app:type(BOX, "@long")
	settle(app)
	local shown = rows(app)
	expect(shown).to_contain("Long chat")
	expect(shown).to_contain("Long messages")
	expect(shown).never.to_contain("chat.rs")
	expect(shown).never.to_contain("zgx.png")
	expect(shown).never.to_contain("# Attachments")
end)

test("mention list: late results preserve a keyboard selection", function()
	local app = chat("composer_chat_fixture.luau")
	app:type(BOX, "@")
	settle(app)
	app:key("ArrowDown")
	settle(app)
	app:command("composer.agent_arrives")
	settle(app)
	expect(rows(app)[2]).to_contain("Ada")
	app:key("Enter")
	settle(app)
	expect(app:text(BOX)).to_be("Jonas ")
end)

test("mention list: an empty search keeps the query visible and Escape dismisses it without changing the draft", function()
	local app = chat()
	app:type(BOX, "@zzzz")
	settle(app)
	expect(open_now(app)).to_be(true)
	expect(field_has_keys(app)).to_be(true)
	app:key("Escape")
	settle(app)
	expect(open_now(app)).to_be(false)
	expect(app:text(BOX)).to_be("@zzzz")
	app:fill(BOX, "")
	settle(app)
	app:type(BOX, "@ch")
	settle(app)
	expect(open_now(app)).to_be(true)
	app:key("Escape")
	settle(app)
	expect(open_now(app)).to_be(false)
	expect(app:text(BOX)).to_be("@ch")
end)

test("mention list: a file picked goes as its mention, a chat as Wavex's chat link", function()
	local app = chat()
	app:type(BOX, "@chat.r")
	settle(app)
	app:key("Enter")
	settle(app)
	app:type(BOX, "and @long-c")
	settle(app)
	app:key("Enter")
	settle(app)
	expect(app:text(BOX)).to_contain("Long chat")
	app:key("Enter")
	settle(app)
	expect(app:wait('~"and"', { timeout_ms = 2000 })).to_be(true)
	local calls = app:state("calls")
	expect(calls).to_contain("wavex-file:")
	expect(calls).to_contain("[Long chat](wavex-chat:s1)")
end)

test("mention list: what's attached, picked, goes as its mention by name; removing it deletes its inline chip", function()
	local app = chat()
	app:command("drop_pictures")
	app:command("attach_passage")
	settle(app)
	app:type(BOX, "look at @zgx")
	settle(app)
	app:key("Enter")
	settle(app)
	expect(app:text(BOX)).to_contain("zgx.png")
	app:key("Enter")
	settle(app)
	expect(app:wait('~"look at"', { timeout_ms = 2000 })).to_be(true)
	expect(app:state("calls")).to_contain("look at [zgx.png](wavex-attachment:3)")
	app:command("drop_pictures")
	settle(app)
	app:type(BOX, "then @photo")
	settle(app)
	app:key("Enter")
	settle(app)
	app:hover('role:button "photo.heic"')
	app:frames(10)
	app:click('role:button "Remove photo.heic"')
	settle(app)
	app:type(BOX, "")
	app:key("End")
	app:key("Enter")
	settle(app)
	expect(app:wait('~"then"', { timeout_ms = 2000 })).to_be(true)
	local calls = app:state("calls")
	local second = string.match(calls, "send:s2:then.*$") or ""
	expect(second).to_contain("send:s2:then")
	expect(second).never.to_contain("photo.heic")
	expect(second).never.to_contain("](wavex-attachment:2)")
end)

local function said(app: any, id: string): string
	return app:tree(`#{id}`):match('text "([^"]*Look at[^"]*)"') or app:tree(`#{id}`)
end

test("mention list: an older prompt's \"(attachment: <name>)\" for what it carries is that one's chip; for what it doesn't, or other words, words", function()
	local app = chat()
	app:command("attachment_turn")
	settle(app)
	local words = said(app, "au1")
	expect(words).to_be("Look at zgx.png not (attachment: gone.png)")
	expect(said(app, "au2")).to_be("Also Look at (attachment: zgx.png) here")
end)

test("mention list: round trip: an attachment picked in the draft goes as its mention, and the sent bubble draws it as its chip", function()
	local app = chat()
	app:command("drop_pictures")
	settle(app)
	app:type(BOX, "Look at @zgx")
	settle(app)
	app:key("Enter")
	settle(app)
	app:key("Enter")
	settle(app)
	expect(app:wait('~"Look at"', { timeout_ms = 2000 })).to_be(true)
	expect(app:state("calls")).to_contain("Look at [zgx.png](wavex-attachment:3)")
	local tree = app:tree("#transcript")
	expect(tree).to_contain("Look at zgx.png")
	expect(tree).never.to_contain("wavex-attachment")
end)

test("mention list: a click on a group's heading keeps it and the field's keys; a click on a row inserts it", function()
	local app = chat()
	app:type(BOX, "@")
	settle(app)
	app:click('#mention-launcher >> "Chats"')
	settle(app)
	expect(open_now(app)).to_be(true)
	expect(field_has_keys(app)).to_be(true)
	app:click('role:option "Long chat"')
	settle(app)
	expect_mention(app, "Long chat", "[Long chat](wavex-chat:s1)")
	expect(field_has_keys(app)).to_be(true)
end)

test("mention list: every row is one line of the same height, and lighting a row moves nothing", function()
	local app = chat()
	app:type(BOX, "@")
	settle(app)
	local before = boxes(app)
	local height: string? = nil
	for name, box in before do
		local h = box:match("x(%d+)$")
		height = height or h
		expect(`{name} is {h} high`).to_be(`{name} is {height} high`)
	end
	expect(height ~= nil).to_be(true)
	app:key("ArrowDown")
	app:key("ArrowDown")
	settle(app)
	local after = boxes(app)
	for name, box in before do
		expect(`{name}: {after[name]}`).to_be(`{name}: {box}`)
	end
end)

test("mention list: `/` and `$` open the same list, `/` headed by its groups", function()
	local app = chat()
	app:type(BOX, "/")
	settle(app)
	local shown = rows(app)
	expect(shown).to_contain("# Commands")
	expect(shown).to_contain("/review")
	app:fill(BOX, "")
	settle(app)
	app:type(BOX, "Use $")
	settle(app)
	expect(open_now(app)).to_be(true)
	expect(app:tree("#mention-launcher")).to_contain("option")
end)
