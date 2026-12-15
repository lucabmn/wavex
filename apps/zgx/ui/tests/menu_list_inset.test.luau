local BOX = 'role:textbox "Message"'

local function settle(app: any)
	app:frames(30)
end

local function chat(): any
	local app = mount("chat_fixture.luau")
	app:resize(1000, 900)
	app:command("go_s2")
	settle(app)
	return app
end

local function box(line: string): (number, number, number, number)
	local x, y, w, h = line:match(" (%-?[%d.]+),(%-?[%d.]+) ([%d.]+)x([%d.]+)")
	return tonumber(x) :: number, tonumber(y) :: number, tonumber(w) :: number, tonumber(h) :: number
end

local function indent(line: string): number
	return #(line:match("^(%s*)") :: string)
end

local function room(app: any): (number, number, string)
	local list_y, list_b, list_in = nil, nil, -1
	local view_b, view_in = nil, -1
	local first: number? = nil
	local last: number? = nil
	local what = ""
	for line in app:tree("#mention-popover"):gmatch("[^\n]+") do
		local d = indent(line)
		if list_y and d <= list_in then
			break
		end
		if line:find("#mention-list", 1, true) then
			local _, y, _, h = box(line)
			list_y, list_b, list_in = y, y + h, d
		elseif list_y and d == list_in + 2 and line:find(" listbox ", 1, true) then
			local _, y, _, h = box(line)
			view_b, view_in = y + h, d
		elseif list_y and (d == list_in + 2 or d == view_in + 2) and not line:find(" hidden", 1, true) then
			local _, y, _, h = box(line)
			local bottom = y + h
			if view_b and d == view_in + 2 then
				if y >= view_b then
					continue
				end
				bottom = math.min(bottom, view_b)
			end
			first = first or y
			last = bottom
			what ..= `\n{line}`
		end
	end
	if not list_y or not first or not last then
		error(`no list lines in:\n{app:tree("#mention-popover")}`)
	end
	return first - (list_y :: number), (list_b :: number) - last, what
end

local function even(app: any, case: string)
	local over, under, what = room(app)
	expect(`{case}: over {over}, under {under}`).to_be(`{case}: over {over}, under {over}`)
	expect(math.abs(over - under) <= 0.5).to_be(true)
	if over > 8 then
		error(`{case}: {over} over the first line{what}`)
	end
end

test("the @ launcher's list: as much room over the first line as under the last, one row, a full list, none", function()
	local app = chat()
	app:command("drop_pictures")
	settle(app)
	app:type(BOX, "@")
	settle(app)
	even(app, "all")
	app:type(BOX, "zgx")
	settle(app)
	even(app, "one row")
	app:type(BOX, "qqqq")
	settle(app)
	expect(app:has("#mention-empty")).to_be(true)
	even(app, "empty")
	app:fill(BOX, "@chat.rs")
	settle(app)
	even(app, "a few files")
end)

test("the / and $ lists: the same, their heading first", function()
	local app = chat()
	app:type(BOX, "/")
	settle(app)
	even(app, "/ full")
	app:type(BOX, "comp")
	settle(app)
	even(app, "/ one")
	app:type(BOX, "qqqq")
	settle(app)
	even(app, "/ none")
	app:fill(BOX, "$")
	settle(app)
	even(app, "$")
end)

local function edges(tree: string, needle: string): (number?, number?)
	for line in tree:gmatch("[^\n]+") do
		if line:find(needle, 1, true) then
			local x, _, w = box(line)
			return x, x + w
		end
	end
	return nil, nil
end

test("the launcher's rows and keyboard hints share the list's edges", function()
	local app = chat()
	app:command("drop_pictures")
	settle(app)
	app:type(BOX, "@")
	settle(app)
	local tree = app:tree("#mention-launcher")
	local panel, right = edges(tree, "#mention-list")
	local footer, finish = edges(tree, "#mention-keys")
	expect(footer).to_be(panel)
	expect(finish).to_be(right)
	local heading = edges(tree, 'text "Files"') :: number
	local option = edges(tree, 'option "chat.rs"') :: number
	expect(option - (panel :: number)).to_be(4)
	expect(heading - option).to_be(8)
	for _, label in { "Insert", "Navigate", "Close" } do
		local x, last = edges(tree, `text "{label}"`)
		expect((x :: number) > (footer :: number) and (last :: number) < (finish :: number)).to_be(true)
	end
end)

test("a long file name is cut before its extension, never clipped; a narrow window narrows the panel to its least", function()
	local app = chat()
	app:command("attach_odd")
	settle(app)
	app:type(BOX, "@very")
	settle(app)
	local tree = app:tree("#mention-launcher")
	local _, row_end = edges(tree, "option \"a-very-long")
	local ext, ext_end = edges(tree, 'text ".txt"')
	expect(ext).never.to_be_nil()
	expect((ext_end :: number) <= (row_end :: number)).to_be(true)
	app:key("Escape")
	app:resize(380, 900)
	settle(app)
	app:fill(BOX, "")
	app:type(BOX, "@")
	settle(app)
	local x, right = edges(app:tree("#mention-popover"), "#mention-popover")
	expect(`width {(right :: number) - (x :: number)}`).to_be("width 348")
end)

local function find(tree: string, needle: string): (number, number, number, number)
	for line in tree:gmatch("[^\n]+") do
		if line:find(needle, 1, true) then
			return box(line)
		end
	end
	error(`no {needle} in:\n{tree}`)
end

local function centred(what: string, y: number, h: number, mid: number)
	local c = y + h / 2
	expect(`{what} centre {c} on {mid}: {math.abs(c - mid) <= 0.5}`).to_be(`{what} centre {c} on {mid}: true`)
end

test("the launcher's keyboard hints sit on the middle of the footer", function()
	local app = chat()
	app:type(BOX, "@")
	settle(app)
	local tree = app:tree("#mention-launcher")
	local _, top, _, h = find(tree, "#mention-keys")
	for _, label in { "Insert", "Navigate", "Close" } do
		local _, y, _, hh = find(tree, `text "{label}"`)
		centred(label, y, hh, top + h / 2)
	end
end)
