-- The editor's hard cases: a file renamed under unsaved edits, a save the device can't take, files too big or not text.

local function eventually(app: any, ok: () -> boolean, ms: number?): boolean
	local tries = math.ceil((ms or 15000) / 50)
	for _ = 1, tries do
		if ok() then
			return true
		end
		app:wait('"never shown, only waited past"', { timeout_ms = 50 })
	end
	return ok()
end

local function open_pane(): any
	local app = mount("files_fixture.luau")
	app:resize(900, 600)
	app:frames(30)
	expect(app:error()).to_be_nil()
	expect(app:wait('role:treeitem "src"', { timeout_ms = 15000 })).to_be(true)
	return app
end

local function calls(app: any): string
	return app:state("test_files_calls") or ""
end

local EDITOR = 'role:textbox "long.txt"'

local function open_long(app: any)
	app:click('role:treeitem "long.txt"')
	expect(app:wait(EDITOR, { timeout_ms = 15000 })).to_be(true)
	app:frames(30)
end

local function type_in(app: any, text: string)
	app:scroll('"10"', 1200)
	app:frames(30)
	app:type(EDITOR, text)
	app:frames(5)
end

test("a file renamed on disk under unsaved edits keeps them, under its new name", function()
	local app = open_pane()
	open_long(app)
	type_in(app, "Q")
	expect(app:has('"Unsaved changes"')).to_be(true)
	app:command("disk_rename")
	local renamed = 'role:textbox "longer.txt"'
	expect(app:wait(renamed, { timeout_ms = 15000 })).to_be(true)
	app:frames(30)
	expect(eventually(app, function(): boolean
		return app:has('"Unsaved changes"')
	end)).to_be(true)
	app:click(renamed)
	app:frames(5)
	app:key("cmd+s")
	expect(eventually(app, function(): boolean
		return string.find(calls(app), "write:longer.txt", 1, true) ~= nil
	end)).to_be(true)
	expect(app:state("test_files_last_write")).to_contain("Q")
	expect(eventually(app, function(): boolean
		return not app:has('"Unsaved changes"')
	end)).to_be(true)
	expect(app:has('"Changed on disk"')).to_be(false)
end)

test("a save the device can't take keeps the edits, says why, and Try again saves", function()
	local app = open_pane()
	open_long(app)
	type_in(app, "Q")
	app:set_state("test_files_write_fail", "The device is offline.")
	app:key("cmd+s")
	expect(app:wait('"long.txt couldn\'t be saved"', { timeout_ms = 15000 })).to_be(true)
	expect(app:has('"The device is offline."')).to_be(true)
	expect(app:text(EDITOR)).to_contain("Q")
	expect(eventually(app, function(): boolean
		return app:has('"Unsaved changes"')
	end)).to_be(true)
	-- Kept as unsaved, the edits outlive a visit to another file.
	app:click('role:treeitem "notes.md"')
	expect(app:wait(EDITOR, { gone = true, timeout_ms = 15000 })).to_be(true)
	app:frames(30)
	app:set_state("test_files_last_write", "")
	open_long(app)
	expect(eventually(app, function(): boolean
		return app:has('"Unsaved changes"')
	end)).to_be(true)
	app:set_state("test_files_write_fail", "")
	app:click('role:button "Try again"')
	expect(eventually(app, function(): boolean
		return not app:has('"Unsaved changes"') and not app:has('"long.txt couldn\'t be saved"')
	end)).to_be(true)
	expect(app:state("test_files_last_write")).to_contain("Q")
	expect(app:has('"Changed on disk"')).to_be(false)
end)

test("a file too big to edit, and one that isn't text, say so and offer a way on", function()
	local app = open_pane()
	app:command("disk_odd")
	expect(app:wait('role:treeitem "big.log"', { timeout_ms = 15000 })).to_be(true)
	app:click('role:treeitem "big.log"')
	expect(app:wait('"big.log is too big to show here"', { timeout_ms = 15000 })).to_be(true)
	expect(app:has('role:textbox "big.log"')).to_be(false)
	app:click('role:treeitem "blob.bin"')
	expect(app:wait('"blob.bin isn\'t text"', { timeout_ms = 15000 })).to_be(true)
	expect(app:has('role:textbox "blob.bin"')).to_be(false)
end)
