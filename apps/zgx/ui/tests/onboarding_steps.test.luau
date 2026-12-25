-- Setup's steps as the person meets them (onboarding_fixture.luau: every service answers from the settings stub).

test("a card that won't load can be skipped, so setup never ends on it", function()
	local app = mount("onboarding_fixture.luau")
	app:resize(1100, 760)
	app:command("fixture.signed_in")
	-- The stub has no username, so the card can't be fetched: the step says so.
	app:set_state("step", "card")
	expect(app:wait('#footer >> role:button "Try again"', { timeout_ms = 5000 })).to_be(true)
	expect(app:wait('#footer >> role:button "Skip for now"', { timeout_ms = 5000 })).to_be(true)
	app:click('#footer >> role:button "Skip for now"')
	app:frames(10)
	expect(app:state("step")).never.to_be("card")
end)

