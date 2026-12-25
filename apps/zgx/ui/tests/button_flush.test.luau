-- `flush = "end"` puts a ghost button's words on its row's right edge: the
-- button reaches past the edge by its own padding (sm: 10), so its words end
-- where the row does and its hover fill hangs over. The gallery's buttons
-- page has a 480 wide row with "Providers" on the left and "Manage" flush.

local function box(app: any, target: string): (number, number)
	local first = app:tree(target):match("[^\n]+") or ""
	local x, w = first:match(" (%-?[%d.]+),%-?[%d.]+ ([%d.]+)x")
	return tonumber(x) or -1, tonumber(w) or -1
end

test("a flush ghost button's words sit on the row's edge", function()
	local app = mount("gallery.luau")
	app:resize(1200, 900)
	app:set_state("page", "buttons")
	app:frames(40)
	local left = box(app, '#button-flush >> role:text "Providers"')
	local x, w = box(app, '#button-flush >> role:button "Manage"')
	expect(left > 0 and w > 0).to_be(true)
	expect(x + w).to_be(left + 480 + 10)
end)
