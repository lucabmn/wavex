-- A dialog's fields and its foot's buttons end on one right edge: the scroll
-- that holds the fields gives a focus ring's reach back on both sides.

local function box(app: any, target: string): { number }?
	local first = app:tree(target):match("[^\n]+")
	if not first then
		return nil
	end
	local x, y, w, h = first:match(" (%-?%d+),(%-?%d+) (%d+)x(%d+)")
	if not x then
		return nil
	end
	return { tonumber(x) :: number, tonumber(y) :: number, tonumber(w) :: number, tonumber(h) :: number }
end

test("a dialog's fields end where its foot's buttons end", function()
	local app = mount("agents_page_fixture.luau")
	app:resize(1440, 900)
	app:frames(30)
	app:command("agents_page.studio")
	app:frames(20)
	app:command("agents_page.edit_scout")
	app:frames(40)
	local body = box(app, "#agent-edit")
	local confirm = box(app, 'role:dialog "New agent" >> role:button "Create agent"')
	expect(body).never.to_be_nil()
	expect(confirm).never.to_be_nil()
	assert(body and confirm)
	expect(body[1] + body[3]).to_be(confirm[1] + confirm[3])
end)
