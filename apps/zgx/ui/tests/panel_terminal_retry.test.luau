-- A terminal that couldn't open says why and can be asked again, without closing the tab.

local function eventually(app: any, ok: () -> boolean, ms: number?): boolean
	for _ = 1, math.ceil((ms or 5000) / 50) do
		if ok() then
			return true
		end
		app:wait('"never shown, only waited past"', { timeout_ms = 50 })
	end
	return ok()
end

test("a terminal whose device was away opens on Try again once it answers", function()
	local app = mount("panel_fixture.luau")
	app:resize(900, 640)
	app:frames(10)
	app:set_state("test_term_refuse", "offline")
	app:command("test.show_terminal")
	expect(app:wait('"The terminal didn\'t open"', { timeout_ms = 5000 })).to_be(true)
	expect(app:has('"Wavex can\'t reach this session\'s device right now."')).to_be(true)
	expect(app:has('role:button "Try again"')).to_be(true)
	app:set_state("test_term_refuse", "")
	app:click('role:button "Try again"')
	expect(eventually(app, function(): boolean
		return string.find(app:state("test_term_calls") or "", "open:term-1", 1, true) ~= nil
	end)).to_be(true)
	app:frames(20)
	expect(app:has('"The terminal didn\'t open"')).to_be(false)
end)
