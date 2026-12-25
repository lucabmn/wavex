local PAGE = "#settings-page"

local function claims(app: any): number
	local n = 0
	for _, c in (app:state("settings_stub_calls") :: any) or {} do
		if string.find(c, "account.claim_username:", 1, true) == 1 then
			n += 1
		end
	end
	return n
end

test("Claim asked twice while the first is on its way claims once", function()
	local app = mount("shell_fixture.luau")
	app:resize(1200, 900)
	app:frames(30)
	app:command("settings_stub.sign_in")
	app:command("shell.settings")
	app:frames(20)
	app:click('#settings-nav >> role:tab "Account"')
	app:frames(30)
	app:set_state("settings_stub_hold_claim", true)
	app:click(`{PAGE} >> role:button "Claim a username"`)
	app:frames(10)
	app:fill("role:dialog >> role:textbox", "ada")
	app:frames(30)
	app:click('role:dialog >> role:button "Claim"')
	app:frames(4)
	app:click('role:dialog >> role:button "Claim"')
	app:frames(4)
	app:key("Enter")
	app:frames(10)
	expect(claims(app)).to_be(1)
	-- Still open, saying it's on its way, until the answer comes.
	expect(app:has("role:dialog")).to_be(true)
end)
