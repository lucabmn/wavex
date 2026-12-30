-- Usage hubs (CLIProxyAPI): their accounts' limits on the Usage page, and connecting, changing and removing them in Settings → Providers. On ui/usage_hubs_fixture.luau's stand-in for the `usage_hubs.*` host actions; every test is named "usage hubs: …".

local function calls(app: any): string
	return app:state("usage_hubs_fixture_calls") or ""
end

local function said(app: any, entry: string): boolean
	return string.find("," .. calls(app) .. ",", "," .. entry .. ",", 1, true) ~= nil
end

local function shows(app: any, scope: string, text: string): boolean
	return app:tree(scope):find(text, 1, true) ~= nil
end

local function page(...: string): any
	local app = mount("usage_hubs_fixture.luau")
	app:resize(1400, 2600)
	app:frames(20)
	for _, c in { ... } do
		app:command(`hubs.{c}`)
	end
	app:command("usage.open")
	app:frames(40)
	expect(app:has("#usage-page")).to_be(true)
	return app
end

local function settings(...: string): any
	local app = mount("usage_hubs_fixture.luau")
	app:resize(1280, 2400)
	app:frames(20)
	for _, c in { ... } do
		app:command(`hubs.{c}`)
	end
	app:command("hubs.settings")
	app:frames(40)
	expect(app:has("#settings-usage-hubs")).to_be(true)
	return app
end

local HUB = "#usage-hub-hub-home"
local CODEX = "#usage-hub-hub-home-codex"

test("usage hubs: without hubs the Usage page shows nothing of them", function()
	local app = page("none")
	expect(string.find(calls(app), "list::", 1, true)).never.to_be_nil()
	expect(app:has("#usage-hubs")).to_be(true)
	expect(shows(app, "#usage-hubs", "CLIProxyAPI")).to_be(false)
	expect(app:has("#usage-limits")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("usage hubs: a hub's accounts stand by provider, each window with its share and reset", function()
	local app = page("ok")
	expect(shows(app, HUB, "CLIProxyAPI · Home hub")).to_be(true)
	-- Read minutes ago: not said, it is what the page shows anyway.
	expect(shows(app, HUB, "5 accounts")).to_be(true)
	expect(shows(app, HUB, "Read 2 minutes ago")).to_be(false)
	for _, p in { "codex", "claude", "grok", "qwen" } do
		expect(app:has(`#usage-hub-hub-home-{p}`)).to_be(true)
	end
	expect(shows(app, "#usage-hub-hub-home-claude", "Week (Opus)")).to_be(true)
	expect(shows(app, "#usage-hub-hub-home-claude", "88%")).to_be(true)
	-- Near or at its limit: the mark says it, in words to a screen reader.
	expect(app:has(`#usage-hub-hub-home-claude >> role:img "Near its limit"`)).to_be(true)
	expect(app:has(`{CODEX} >> role:img "At its limit"`)).to_be(true)
	expect(shows(app, CODEX, "Resets in 38 minutes")).to_be(true)
	expect(shows(app, "#usage-hub-hub-home-grok", "Grok")).to_be(true)
	expect(shows(app, "#usage-hub-hub-home-grok", "22%")).to_be(true)
	-- Codex first, then Claude, then Grok, then the one without limits.
	local tree = app:tree(HUB)
	local at = function(words: string): number
		return (tree:find(words, 1, true)) or 0
	end
	expect(at("Codex") < at("Claude")).to_be(true)
	expect(at("Claude") < at("Grok")).to_be(true)
	expect(at("Grok") < at("Qwen")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("usage hubs: an account turned off at the hub is said and kept quiet, one without limits lists its models", function()
	local app = page("ok")
	expect(shows(app, "#usage-hub-account-hub-home-codex-lab.json", "Off at the hub")).to_be(true)
	expect(shows(app, "#usage-hub-account-hub-home-codex-lab.json", "Use a reset")).to_be(false)
	expect(shows(app, "#usage-hub-hub-home-qwen", "Wavex doesn't read limits for Qwen")).to_be(true)
	expect(shows(app, "#usage-hub-hub-home-qwen", "2 models")).to_be(true)
end)

test("usage hubs: an account's models open on asking", function()
	local app = page("ok")
	expect(shows(app, CODEX, "gpt-6.3-astra-mini")).to_be(false)
	app:click(`{CODEX} >> role:button "3 models"`)
	app:frames(20)
	expect(shows(app, CODEX, "gpt-6.3-astra-mini")).to_be(true)
	app:click(`{CODEX} >> role:button "3 models"`)
	app:frames(20)
	expect(shows(app, CODEX, "gpt-6.3-astra-mini")).to_be(false)
end)

test("usage hubs: Use a reset spends the chosen banked reset at the hub", function()
	local app = page("ok")
	expect(shows(app, CODEX, "2 resets in the bank")).to_be(true)
	app:click(`{CODEX} >> role:button "Use a reset"`)
	app:frames(20)
	expect(app:has("role:dialog")).to_be(true)
	app:click('role:dialog >> role:button "Use reset"')
	app:frames(30)
	expect(said(app, "use_reset::hub-home:codex-ada.json:credit-1")).to_be(true)
	expect(shows(app, CODEX, "1 reset in the bank")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("usage hubs: a reset the hub refuses is said", function()
	local app = page("ok")
	app:click(`{CODEX} >> role:button "Use a reset"`)
	app:frames(20)
	app:command("hubs.refuse_unreachable")
	app:click('role:dialog >> role:button "Use reset"')
	app:frames(30)
	expect(app:has(`~"Couldn't use the reset"`)).to_be(true)
	expect(shows(app, CODEX, "2 resets in the bank")).to_be(true)
end)

test("usage hubs: a hub that can't be read says why and offers to try again", function()
	local app = page("both")
	expect(shows(app, "#usage-hub-hub-lab", "CLIProxyAPI · Lab hub")).to_be(true)
	expect(shows(app, "#usage-hub-hub-lab-failed", "The hub refused the management key")).to_be(true)
	app:click('#usage-hub-hub-lab-failed >> role:button "Try again"')
	app:frames(20)
	expect(said(app, "list::true")).to_be(true)
	-- The hub that reads stands as it did.
	expect(app:has(CODEX)).to_be(true)
end)

test("usage hubs: a hub read before keeps its accounts while it can't be read now", function()
	local app = page("stale")
	expect(shows(app, HUB, "Couldn't read the hub · Last read 2 hours ago")).to_be(true)
	expect(shows(app, "#usage-hub-hub-home-failed", "Couldn't reach the hub")).to_be(true)
	expect(app:has(CODEX)).to_be(true)
end)

test("usage hubs: the page's refresh reads the hubs again", function()
	local app = page("ok")
	expect(said(app, "list::true")).to_be(true)
	local before = #string.split(calls(app), ",")
	app:click("#usage-refresh")
	app:frames(20)
	local after = string.split(calls(app), ",")
	expect(#after > before).to_be(true)
	expect(after[#after]).to_be("list::true")
end)

test("usage hubs: another device shown asks that device's hubs", function()
	local app = page("ok", "desk")
	app:set_state("usage_device", "desk")
	app:frames(30)
	expect(said(app, "list:desk:false")).to_be(true)
	expect(shows(app, "#usage-hubs", "CLIProxyAPI · Desk hub")).to_be(true)
	expect(shows(app, "#usage-hubs", "Home hub")).to_be(false)
	app:set_state("usage_device", "")
	app:frames(30)
	expect(shows(app, "#usage-hubs", "CLIProxyAPI · Home hub")).to_be(true)
end)

-- Settings --------------------------------------------------------------------

local SECTION = "#settings-usage-hubs"

-- A hub's row keeps its switch out and its other actions behind "⋯".
local function act(app: any, hub: string, item: string)
	app:click(`#settings-usage-hubs >> role:button "Actions for {hub}"`)
	app:frames(20)
	app:click(`role:menu >> role:button "{item}"`)
	app:frames(20)
end

-- The form's fold: the name, where the hub runs, chats and the client key.
local function advanced(app: any)
	app:click("#settings-hubs-form-advanced")
	app:frames(10)
end

test("usage hubs: Settings lists each hub with its address, accounts and state, never a key", function()
	local app = settings("both")
	expect(shows(app, SECTION, "CLIProxyAPI hubs")).to_be(true)
	expect(shows(app, SECTION, "Home hub")).to_be(true)
	-- Read minutes ago is what a row shows anyway: not said.
	expect(shows(app, SECTION, "http://127.0.0.1:8317 · 5 accounts · Limits only")).to_be(true)
	expect(shows(app, SECTION, "Read 2 minutes ago")).to_be(false)
	expect(shows(app, SECTION, "Lab hub")).to_be(true)
	-- What's wrong in a sentence, the rest folded under Details.
	expect(shows(app, SECTION, "The hub refused the management key.")).to_be(true)
	expect(app:has(`{SECTION} >> ~"not the hash the hub keeps"`)).to_be(false)
	app:click(`#settings-hub-status-hub-lab >> role:button "Details"`)
	app:frames(10)
	expect(app:has(`{SECTION} >> ~"not the hash the hub keeps"`)).to_be(true)
	expect(app:has(`{SECTION} >> role:button "Change key"`)).to_be(true)
	act(app, "Lab hub", "Remove")
	expect(shows(app, "role:dialog", "Remove Lab hub?")).to_be(true)
	expect(app:error()).to_be_nil()
end)

local function form_open(app: any): boolean
	return app:state("settings_hubs_form_open") == true
end

local function add_form(app: any)
	app:click("#settings-usage-hubs-add >> role:button")
	app:frames(20)
	expect(form_open(app)).to_be(true)
	advanced(app)
	app:fill('role:dialog >> role:textbox "Name"', "Office hub")
	app:fill('role:dialog >> role:textbox "Address"', "http://127.0.0.1:8318")
	app:fill('role:dialog >> role:textbox "Management key"', "made-up-key")
	app:frames(5)
end

test("usage hubs: connecting a hub checks it first and says plainly why it can't", function()
	local app = settings("none")
	for reason, words in {
		unreachable = "Couldn't reach the hub at this address",
		unauthorized = "The hub refused the management key",
		not_a_hub = "not as a CLIProxyAPI hub",
	} do
		add_form(app)
		app:command(`hubs.refuse_{reason}`)
		app:click('role:dialog >> role:button "Connect"')
		app:frames(20)
		expect(form_open(app)).to_be(true)
		expect(app:text("#settings-hubs-form-error")).to_contain(words)
		app:click('role:dialog "Connect a CLIProxyAPI hub" >> role:button "Cancel"')
		app:frames(20)
		expect(form_open(app)).to_be(false)
	end
	expect(said(app, "add::Office hub:http://127.0.0.1:8318:key")).to_be(true)
	expect(shows(app, SECTION, "Office hub")).to_be(false)
end)

test("usage hubs: without a hub the section is one row that connects one, no heading", function()
	local app = settings("none")
	expect(app:has("#settings-usage-hubs-add >> role:button \"Connect a CLIProxyAPI hub\"")).to_be(true)
	expect(shows(app, SECTION, "CLIProxyAPI hubs")).to_be(false)
end)

test("usage hubs: a hub that reads is kept and listed", function()
	local app = settings("none")
	add_form(app)
	app:click('role:dialog >> role:button "Connect"')
	app:frames(30)
	expect(form_open(app)).to_be(false)
	expect(shows(app, SECTION, "Office hub")).to_be(true)
	expect(app:has(`~"Connected Office hub"`)).to_be(true)
end)

test("usage hubs: an address and, for a new hub, a key are asked for", function()
	local app = settings("none")
	app:click("#settings-usage-hubs-add >> role:button")
	app:frames(20)
	app:fill('role:dialog >> role:textbox "Address"', "http://127.0.0.1:8318")
	app:frames(5)
	app:click('role:dialog >> role:button "Connect"')
	app:frames(20)
	expect(said(app, "add::")).to_be(false)
	expect(string.find(calls(app), "add:", 1, true)).to_be_nil()
end)

test("usage hubs: editing shows the key only as set, and an empty key keeps it", function()
	local app = settings("ok")
	act(app, "Home hub", "Edit…")
	expect(app:has("role:dialog")).to_be(true)
	expect(shows(app, "role:dialog", "Set. Leave empty to keep it.")).to_be(true)
	advanced(app)
	app:fill('role:dialog >> role:textbox "Name"', "Home server")
	app:frames(5)
	app:click('role:dialog >> role:button "Save"')
	app:frames(30)
	expect(said(app, "update::hub-home:Home server:http://127.0.0.1:8317:kept")).to_be(true)
	expect(shows(app, SECTION, "Home server")).to_be(true)
end)

test("usage hubs: removing a hub asks first", function()
	local app = settings("ok")
	act(app, "Home hub", "Remove")
	expect(app:has("role:dialog")).to_be(true)
	expect(shows(app, "role:dialog", "Remove Home hub?")).to_be(true)
	expect(string.find(calls(app), "remove:", 1, true)).to_be_nil()
	app:click('role:dialog >> role:button "Remove"')
	app:frames(30)
	expect(said(app, "remove::hub-home")).to_be(true)
	expect(shows(app, SECTION, "Home hub")).to_be(false)
end)

-- Chats through a hub ----------------------------------------------------------

local CHATS = 'role:dialog >> role:switch "Use for chats"'

test("usage hubs: the form asks for the address and key, and folds the rest under Advanced, Use for chats on", function()
	local app = settings("none")
	app:click("#settings-usage-hubs-add >> role:button")
	app:frames(20)
	expect(app:has('role:dialog >> role:textbox "Address"')).to_be(true)
	expect(app:has('role:dialog >> role:textbox "Management key"')).to_be(true)
	expect(app:has('role:dialog >> role:textbox "Name"')).to_be(false)
	expect(app:has(CHATS)).to_be(false)
	advanced(app)
	expect(app:has(CHATS)).to_be(true)
	expect(app:state("settings_hubs_form_chats")).to_be(true)
	-- The client key only while chats go through the hub; empty, the hub's own is read.
	expect(app:has('role:dialog >> role:textbox "Client key"')).to_be(true)
	expect(shows(app, "role:dialog", "Read from the hub")).to_be(true)
	app:click(CHATS)
	app:frames(10)
	expect(app:has('role:dialog >> role:textbox "Client key"')).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("usage hubs: a hub connected runs the next chats, leaves the client key to the hub, and says so", function()
	local app = settings("none")
	add_form(app)
	app:click('role:dialog >> role:button "Connect"')
	app:frames(30)
	expect(form_open(app)).to_be(false)
	expect(said(app, "add::Office hub:http://127.0.0.1:8318:key")).to_be(true)
	expect(said(app, "chats:true:kept")).to_be(true)
	expect(app:has(`{SECTION} >> ~"Runs Claude Code and Codex chats"`)).to_be(true)
	expect(app:has(`~"Your next Claude Code and Codex chats run through it."`)).to_be(true)
end)

test("usage hubs: a hub kept though its chats can't run yet says why at once, and offers the fix", function()
	local app = settings("none")
	add_form(app)
	app:command("hubs.next_no_client_key")
	app:click('role:dialog >> role:button "Connect"')
	app:frames(30)
	expect(form_open(app)).to_be(false)
	expect(app:has(`~"Your next Claude Code and Codex chats"`)).to_be(false)
	expect(shows(app, SECTION, "The hub has no client key for chats.")).to_be(true)
	app:click(`{SECTION} >> role:button "Add client key"`)
	app:frames(20)
	expect(form_open(app)).to_be(true)
	expect(app:has('role:dialog >> role:textbox "Client key"')).to_be(true)
	expect(app:state("settings_hubs_form_chats")).to_be(true)
end)

test("usage hubs: a client key given under Advanced goes with the change, never shown back", function()
	local app = settings("ok")
	expect(app:has(`{SECTION} >> ~"Limits only"`)).to_be(true)
	act(app, "Home hub", "Edit…")
	advanced(app)
	app:click(CHATS)
	app:frames(10)
	app:fill('role:dialog >> role:textbox "Client key"', "made-up-client-key")
	app:frames(5)
	app:click('role:dialog >> role:button "Save"')
	app:frames(30)
	expect(said(app, "chats:true:key")).to_be(true)
	expect(string.find(calls(app), "made-up-client-key", 1, true)).to_be_nil()
	expect(app:has(`{SECTION} >> ~"Runs Claude Code and Codex chats"`)).to_be(true)
	act(app, "Home hub", "Edit…")
	expect(app:state("settings_hubs_form_chats")).to_be(true)
	expect(app:state("settings_hubs_form_client_key")).to_be("")
end)

test("usage hubs: turning chats off is sent as off", function()
	local app = settings("chats")
	expect(app:has(`{SECTION} >> ~"Runs Claude Code and Codex chats"`)).to_be(true)
	act(app, "Home hub", "Edit…")
	expect(app:state("settings_hubs_form_chats")).to_be(true)
	advanced(app)
	app:click(CHATS)
	app:frames(10)
	app:click('role:dialog >> role:button "Save"')
	app:frames(30)
	expect(said(app, "chats:false:kept")).to_be(true)
	expect(app:has(`{SECTION} >> ~"Limits only"`)).to_be(true)
end)

test("usage hubs: the engine's words for a hub that won't take chats stand in the form as they are", function()
	local app = settings("ok")
	act(app, "Home hub", "Edit…")
	advanced(app)
	app:click(CHATS)
	app:frames(10)
	app:command("hubs.refuse_client_key")
	app:click('role:dialog >> role:button "Save"')
	app:frames(20)
	expect(form_open(app)).to_be(true)
	expect(app:text("#settings-hubs-form-error")).to_contain("The hub refused the client key.")
end)

local HUB_ACCOUNT = "#account-row-hub-claude-code-hub-home"

test("usage hubs: a hub's chat account stands under its agent with the hub's mark, to switch to but not rename or remove", function()
	local app = settings("chats", "chat_accounts")
	expect(app:has(HUB_ACCOUNT)).to_be(true)
	expect(app:has(`{HUB_ACCOUNT} >> ~"CLIProxyAPI · Home hub"`)).to_be(true)
	expect(app:has(`{HUB_ACCOUNT} >> ~"Models and limits come from the hub"`)).to_be(true)
	app:click(`{HUB_ACCOUNT} >> role:button "Account actions"`)
	app:frames(20)
	expect(app:has('role:menu >> ~"Switch to this account"')).to_be(true)
	expect(app:has('role:menu >> ~"Remove account"')).to_be(false)
	expect(app:has('role:menu >> ~"Rename"')).to_be(false)
end)

test("usage hubs: a hub's chat account in use has no actions left", function()
	local app = settings("chats", "chat_accounts_on")
	expect(app:has(`{HUB_ACCOUNT} >> ~"In use"`)).to_be(true)
	expect(app:has(`{HUB_ACCOUNT} >> role:button "Account actions"`)).to_be(false)
end)

test("usage hubs: every change to a hub asks the device's accounts again", function()
	local app = settings("ok")
	act(app, "Home hub", "Edit…")
	advanced(app)
	app:click(CHATS)
	app:frames(10)
	app:click('role:dialog >> role:button "Save"')
	app:frames(30)
	local asked = table.concat(app:state("usage_fixture_calls") or {}, ",")
	expect(asked).to_contain("agents.load")
	expect(asked).to_contain("agents.refresh_device:")
end)

-- Connecting: what goes wrong, said before and after --------------------------------

test("usage hubs: a key copied as its hash out of the hub's config is caught as it is typed, and never sent", function()
	local app = settings("none")
	add_form(app)
	app:fill('role:dialog >> role:textbox "Management key"', "$2a$10$abcdefghijklmnopqrstuv")
	app:frames(10)
	expect(shows(app, "role:dialog", "This is the hash from the hub's config, not the key.")).to_be(true)
	app:click('role:dialog >> role:button "Connect"')
	app:frames(20)
	expect(string.find(calls(app), "add:", 1, true)).to_be_nil()
	app:fill('role:dialog >> role:textbox "Management key"', "the-key-itself")
	app:frames(10)
	expect(shows(app, "role:dialog", "This is the hash")).to_be(false)
	app:click('role:dialog >> role:button "Connect"')
	app:frames(30)
	expect(said(app, "add::Office hub:http://127.0.0.1:8318:key")).to_be(true)
end)

test("usage hubs: a refused management key says to use the key, not its hash", function()
	local app = settings("none")
	add_form(app)
	app:command("hubs.refuse_unauthorized")
	app:click('role:dialog >> role:button "Connect"')
	app:frames(20)
	expect(app:text("#settings-hubs-form-error")).to_contain("not the hash the hub keeps in its config")
end)

test("usage hubs: a hub can run on another of the person's computers, offline and old ones held back", function()
	local app = settings("devices", "none")
	add_form(app)
	expect(app:has('role:dialog >> ~"Hub runs on"')).to_be(true)
	app:click('role:dialog >> role:button "Hub runs on"')
	app:frames(20)
	-- This computer first, then the others: the desk, the laptop too old for it, the mini offline.
	expect(app:has('#select-option-2 >> ~"Desk"')).to_be(true)
	expect(app:has('#select-option-3 >> ~"Needs a newer Wavex"')).to_be(true)
	expect(app:has('#select-option-4 >> ~"Offline"')).to_be(true)
	-- A phone and a cloud machine run no hub for it.
	expect(app:has('#select-option-5')).to_be(false)
	app:click('#select-option-2')
	app:frames(20)
	expect(shows(app, "role:dialog", "Enter the address as Desk reaches the hub.")).to_be(true)
	app:click('role:dialog >> role:button "Connect"')
	app:frames(30)
	expect(said(app, "via:desk")).to_be(true)
	expect(shows(app, SECTION, "http://127.0.0.1:8318 on Desk")).to_be(true)
end)

test("usage hubs: without another computer the hub runs where the page is, and isn't asked", function()
	local app = settings("alone", "none")
	add_form(app)
	expect(app:has('role:dialog >> ~"Hub runs on"')).to_be(false)
	app:click('role:dialog >> role:button "Connect"')
	app:frames(30)
	expect(string.find(calls(app), "via:", 1, true)).to_be_nil()
end)

test("usage hubs: a refused hub through another device names that device", function()
	local app = settings("devices", "none")
	add_form(app)
	app:set_state("settings_hubs_form_via", "desk")
	app:frames(10)
	app:command("hubs.refuse_unreachable")
	app:click('role:dialog >> role:button "Connect"')
	app:frames(20)
	expect(app:text("#settings-hubs-form-error")).to_contain("Desk couldn't reach the hub at this address")
end)

-- A hub's row ----------------------------------------------------------------------------

test("usage hubs: a hub for limits only turns chats on from its row, without a dialog", function()
	local app = settings("ok")
	expect(shows(app, SECTION, "Limits only")).to_be(true)
	app:click(`{SECTION} >> role:switch "Use Home hub for chats"`)
	app:frames(30)
	expect(form_open(app)).to_be(false)
	expect(said(app, "update::hub-home:Home hub:http://127.0.0.1:8317:kept")).to_be(true)
	expect(said(app, "chats:true:kept")).to_be(true)
	expect(app:has(`{SECTION} >> ~"Runs Claude Code and Codex chats"`)).to_be(true)
	local accounts = table.concat(app:state("usage_fixture_calls") or {}, ",")
	expect(accounts).to_contain("agents.refresh_device:")
end)

test("usage hubs: a switch the hub refuses goes back and says why", function()
	local app = settings("ok")
	app:command("hubs.refuse_unreachable")
	app:click(`{SECTION} >> role:switch "Use Home hub for chats"`)
	app:frames(30)
	expect(app:has(`~"Couldn't run chats through Home hub"`)).to_be(true)
	expect(shows(app, SECTION, "Limits only")).to_be(true)
	expect(app:tree(`{SECTION} >> role:switch "Use Home hub for chats"`)).to_contain("unchecked")
end)

test("usage hubs: why a hub's chats stopped stands in its row, with the one fix for it", function()
	for reason, fix in { unauthorized = "Change key", unreachable = "Try again", no_client_key = "Add client key" } do
		local app = settings(`chat_error_{reason}`)
		expect(app:has(`{SECTION} >> role:button "{fix}"`)).to_be(true)
		expect(shows(app, SECTION, "Runs Claude Code")).to_be(false)
	end
	local app = settings("chat_error_words")
	expect(shows(app, SECTION, "The hub answered chats with 502.")).to_be(true)
	app:click(`{SECTION} >> role:button "Try again"`)
	app:frames(20)
	expect(said(app, "list::true")).to_be(true)
end)

test("usage hubs: a hub reached through another device names it in its row", function()
	local app = settings("devices", "via")
	expect(shows(app, SECTION, "http://127.0.0.1:8317 on Desk")).to_be(true)
	-- The desk runs it; set up there, it would use it as its own.
	act(app, "Home hub", "Use on other devices")
	expect(shows(app, "#settings-hub-share-hub-home", "Runs the hub, but doesn't use it yet")).to_be(true)
end)

-- Other devices ------------------------------------------------------------------------


test("usage hubs: a hub's other devices are listed with what each can do, and one is set up in a click", function()
	local app = settings("devices", "ok")
	act(app, "Home hub", "Use on other devices")
	app:frames(10)
	local list = "#settings-hub-share-hub-home"
	expect(shows(app, list, "Desk")).to_be(true)
	expect(shows(app, list, "Doesn't use it yet")).to_be(true)
	expect(shows(app, list, "Needs a newer Wavex to use it")).to_be(true)
	expect(shows(app, list, "Offline")).to_be(true)
	expect(shows(app, list, "Phone")).to_be(false)
	expect(shows(app, list, "Cloud")).to_be(false)
	expect(said(app, "list:desk:false")).to_be(true)
	-- An offline or old device isn't asked.
	expect(said(app, "list:mini:false")).to_be(false)
	app:click(`{list} >> role:button "Set up on Desk"`)
	app:frames(30)
	expect(said(app, "share::hub-home:desk")).to_be(true)
	expect(shows(app, list, "Uses this hub")).to_be(true)
	expect(app:has(`{list} >> role:button "Set up on Desk"`)).to_be(false)
	expect(app:has(`~"Home hub is set up on Desk"`)).to_be(true)
end)

test("usage hubs: without other computers there is nothing to share a hub with", function()
	local app = settings("alone", "ok")
	app:click(`{SECTION} >> role:button "Actions for Home hub"`)
	app:frames(20)
	expect(app:has('role:menu >> role:button "Edit…"')).to_be(true)
	expect(app:has('role:menu >> role:button "Use on other devices"')).to_be(false)
end)

test("usage hubs: a device without a hub is offered another device's, and takes it in a click", function()
	local app = settings("devices", "none", "desk")
	app:frames(20)
	expect(said(app, "list:desk:false")).to_be(true)
	expect(shows(app, SECTION, "Use the hub from Desk here")).to_be(true)
	app:click(`{SECTION} >> role:button "Use the hub from Desk here"`)
	app:frames(30)
	expect(said(app, "share:desk:hub-desk:pc")).to_be(true)
	expect(shows(app, SECTION, "Desk hub")).to_be(true)
	expect(shows(app, SECTION, "Use the hub from Desk here")).to_be(false)
end)

test("usage hubs: a device with a hub of its own is offered none", function()
	local app = settings("devices", "ok", "desk")
	expect(shows(app, SECTION, "Use the hub from Desk here")).to_be(false)
end)
