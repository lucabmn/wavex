local NAV = "#settings-nav"

local function line(app: any, target: string): string
	return (app:tree(target):match("[^\n]+")) :: string
end
local function box(app: any, target: string): { y: number, h: number }
	local _, y, _, h = line(app, target):match("(%-?[%d.]+),(%-?[%d.]+) ([%d.]+)x([%d.]+)")
	return { y = tonumber(y) :: number, h = tonumber(h) :: number }
end

local function open(): any
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.sign_in")
	app:command("cloud_stub.offer")
	app:command("shell.settings")
	app:frames(20)
	return app
end

-- A page chosen without a click (here: search) rolls its row into the
-- list's view, so the list always shows where you are.
test("the active page's row is rolled into the list's view", function()
	local app = open()
	local tab = `{NAV} >> role:tab "Billing"`
	local view = box(app, `{NAV} >> role:scroll`)
	local before = box(app, tab)
	expect(before.y + before.h > view.y + view.h).to_be(true)
	app:type(`{NAV} >> role:textbox "Search settings"`, "extra credits")
	app:frames(10)
	app:key("Enter")
	app:frames(30)
	if not app:has(tab) then
		app:fill(`{NAV} >> role:textbox "Search settings"`, "")
		app:frames(30)
	end
	local after = box(app, tab)
	expect(after.y >= view.y).to_be(true)
	expect(after.y + after.h + 12 <= view.y + view.h).to_be(true)
end)
