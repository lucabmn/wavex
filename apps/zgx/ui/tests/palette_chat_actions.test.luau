local SIDE = "#shell-sidebar"
local COPY = '#palette-list >> role:option "Copy conversation as Markdown"'
local CLEAR = '#palette-list >> role:option "Clear prompt history"'

local function open(): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 800)
	app:frames(30)
	return app
end

local function search(app: any, text: string)
	if app:state("shell_palette_open") ~= true then
		app:command("shell.palette")
		app:frames(20)
	end
	app:fill('role:textbox "Search"', text)
	app:frames(30)
end

test("a new chat has no conversation to copy, so the palette doesn't offer it", function()
	local app = open()
	search(app, "markdown")
	expect(app:has(COPY)).to_be(false)
end)

test("the palette offers Copy conversation as Markdown for the session open, by markdown and by export", function()
	local app = open()
	app:click(`{SIDE} >> role:button "Write the docs"`)
	app:frames(20)
	search(app, "markdown")
	expect(app:has(COPY)).to_be(true)
	search(app, "export")
	expect(app:has(COPY)).to_be(true)
end)

test("picking it closes the palette and says what became of the conversation", function()
	local app = open()
	app:click(`{SIDE} >> role:button "Write the docs"`)
	app:frames(20)
	search(app, "markdown")
	app:click(COPY)
	app:frames(30)
	expect(app:state("shell_palette_open")).to_be(false)
	expect(app:has('~"Conversation copied as Markdown"') or app:has('~"Nothing in this conversation to copy yet"')).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("the palette clears the prompt history, and says so", function()
	local app = open()
	search(app, "prompt history")
	expect(app:has(CLEAR)).to_be(true)
	app:click(CLEAR)
	app:frames(30)
	expect(app:has('~"Prompt history cleared"')).to_be(true)
	expect(app:error()).to_be(nil)
end)
