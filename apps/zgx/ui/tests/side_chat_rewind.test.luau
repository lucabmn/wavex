-- A side chat's message edited where it stands, as in the chat's page (screens/chat/rewind wired in screens/chat/lane_tab), on ui/lanes_fixture.luau.

local TAB = ".side-chat-tab"
local FIELD = `{TAB} >> role:textbox "Your message"`
local BOX = `{TAB} >> role:textbox "Message"`

local function settle(app: any)
	app:frames(30)
end

local function calls(app: any): string
	return tostring(app:state("calls") or "")
end

-- x, y, w, h of the first shown node the selector finds.
local function rect(app: any, selector: string): (number, number, number, number)
	for line in app:tree(selector):gmatch("[^\n]+") do
		local x, y, w, h = line:match(" (%-?[%d%.]+),(%-?[%d%.]+) ([%d%.]+)x([%d%.]+)")
		if x and not line:find(" hidden", 1, true) then
			return tonumber(x) :: number, tonumber(y) :: number, tonumber(w) :: number, tonumber(h) :: number
		end
	end
	error(`nothing shown for {selector}`)
end

local function open(width: number?): any
	local app = mount("lanes_fixture.luau")
	app:resize(width or 1200, 900)
	app:frames(30)
	app:click('#session-lanes >> role:button "Open side chat Looking at the tests"')
	settle(app)
	app:command("side_rewind")
	settle(app)
	return app
end

local function edit(app: any, words: string)
	app:hover(`{TAB} >> ~"{words}"`)
	settle(app)
	app:click(`{TAB} >> role:button "Edit message"`)
	settle(app)
end

test("side chat rewind: a message of yours edits where it stands, Edited and Undo after, and Undo says where the reply went", function()
	local app = open()
	edit(app, "Fix the lexer")
	expect(app:text(FIELD)).to_be("Fix the lexer and run the suite.")
	expect(calls(app)).to_contain("rewind:rewind.plan:side-a:su2:")
	app:fill(FIELD, "Fix the lexer only.")
	app:key("Enter")
	settle(app)
	expect(calls(app)).to_contain("rewind:rewind.start:side-a:su2:Fix the lexer only.")
	expect(app:has(`{TAB} >> ~"Only that test, then."`)).to_be(true)
	expect(app:has(`{TAB} >> #chat-rewind-line >> ~"Edited."`)).to_be(true)
	app:click(`{TAB} >> #chat-rewind-line >> role:button "Undo"`)
	settle(app)
	expect(calls(app)).to_contain("rewind:rewind.undo:side-a:side-a-before:")
	expect(app:has(`{TAB} >> ~"Fixed. The suite passes."`)).to_be(true)
	expect(app:has(`{TAB} >> #chat-rewind-taken >> ~"Taken back."`)).to_be(true)
	app:click(`{TAB} >> #chat-rewind-taken >> role:button "Open that version"`)
	settle(app)
	-- Beside it, in the same side area.
	expect(calls(app)).to_contain("watch:side-a-taken-back")
	expect(app:error()).to_be(nil)
end)

test("side chat rewind: See how it went before opens the chat as it was in the same side area", function()
	local app = open()
	edit(app, "Fix the lexer")
	app:fill(FIELD, "Fix the lexer only.")
	app:key("Enter")
	settle(app)
	local tabs = app:count("#panel-strip >> role:tab")
	app:click(`{TAB} >> #chat-rewind-line >> role:button "See how it went before"`)
	settle(app)
	expect(calls(app)).to_contain("watch:side-a-before")
	expect(app:count("#panel-strip >> role:tab")).to_be(tabs + 1)
	expect(app:error()).to_be(nil)
end)

test("side chat rewind: Shift+Up in the side chat's empty composer edits your last message there", function()
	local app = open()
	app:click(BOX)
	app:key("shift+ArrowUp")
	settle(app)
	expect(app:has(`{TAB} >> #chat-rewind-editor`)).to_be(true)
	expect(app:text(FIELD)).to_be("Fix the lexer and run the suite.")
	expect(app:error()).to_be(nil)
end)

test("side chat rewind: in a side area about 320 wide the field, its details and Send stay inside it", function()
	local app = open()
	-- The panel takes what the row leaves: narrow the window until the side chat is about 320 wide.
	local _, _, tab_w = rect(app, TAB)
	app:resize(1200 - (tab_w - 320), 900)
	settle(app)
	local tab_x, _, now_w = rect(app, TAB)
	expect(math.abs(now_w - 320) <= 4).to_be(true)
	app:command("side_rewind_files")
	edit(app, "Fix the lexer")
	app:click(`{TAB} >> #chat-rewind-details-toggle`)
	settle(app)
	expect(app:has(`{TAB} >> #chat-rewind-file-list`)).to_be(true)
	local right = tab_x + now_w
	for _, sel in { FIELD, `{TAB} >> #chat-rewind-send`, `{TAB} >> #chat-rewind-cancel`, `{TAB} >> #chat-rewind-choice` } do
		local x, _, w = rect(app, sel)
		expect(x >= tab_x and x + w <= right + 0.5).to_be(true)
	end
	-- Send stays over the side chat's own composer, and the field in sight.
	local _, send_y, _, send_h = rect(app, `{TAB} >> #chat-rewind-send`)
	local _, box_y = rect(app, BOX)
	local _, field_y = rect(app, FIELD)
	expect(send_y + send_h <= box_y).to_be(true)
	expect(field_y >= 0).to_be(true)
	local _, _, _, list_h = rect(app, `{TAB} >> #chat-rewind-file-list`)
	expect(list_h <= 150).to_be(true)
	expect(app:error()).to_be(nil)
end)
