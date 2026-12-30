-- Settings → General → Pull requests (ui/screens/settings/pull_requests.luau): what chats on this
-- computer do with their pull requests by default, and each GitHub project's automatic review, on
-- the shell fixture with ui/pr_care_stub.luau answering for the host. Made-up data only.

local PAGE = "#settings-page"
local NAV = "#settings-nav"
local SECTION = "#settings-pull-requests"

local function open(command: string?, width: number?): any
	local app = mount("shell_fixture.luau")
	app:resize(width or 1200, 900)
	app:frames(30)
	if command then
		app:command(command)
		app:frames(5)
	end
	app:command("shell.settings")
	app:frames(30)
	return app
end

-- Scrolls the page down to the section.
local function down(app: any)
	app:set_state("shell_settings_scroll", 5000)
	app:frames(20)
end

local function calls(app: any): { string }
	return app:state("pr_care_stub_calls") or {}
end

local function called(app: any, entry: string): boolean
	for _, c in calls(app) do
		if c == entry then
			return true
		end
	end
	return false
end

test("pull requests: a computer without them shows nothing of it, and search doesn't find it", function()
	local app = open()
	expect(app:state("shell_route_path")).to_be("/settings/general")
	expect(app:has(SECTION)).to_be(false)
	app:type(`{NAV} >> #settings-search`, "automatic review")
	app:frames(10)
	expect(app:has(`#settings-search-results >> "Automatic review"`)).to_be(false)
	-- One that says it lacks them is never asked.
	local no = open("pr_care_stub.says_no")
	expect(no:has(SECTION)).to_be(false)
	expect(called(no, "pr_care.get_settings:[]")).to_be(false)
end)

test("pull requests: new chats, what wakes a chat and the wakes are this computer's defaults, saved as they change", function()
	local app = open("pr_care_stub.ok")
	down(app)
	expect(app:has(SECTION)).to_be(true)
	expect(app:text(`{SECTION} >> role:button "Look after pull requests"`)).to_contain("Ask")
	app:click(`{SECTION} >> role:button "Look after pull requests"`)
	app:frames(15)
	app:click('role:menuitem "Always"')
	app:frames(15)
	expect(called(app, 'pr_care.set_settings:{"default":"always"}')).to_be(true)
	expect(app:text(`{SECTION} >> role:button "Look after pull requests"`)).to_contain("Always")
	-- The same words as in the chat: Wake it, Tell it next time, Ignore.
	expect(app:has(`{SECTION} >> role:button "Reviews and comments"`)).to_be(true)
	app:click(`{SECTION} >> role:button "Conflicts"`)
	app:frames(15)
	expect(app:has('role:menuitem "Tell it next time"')).to_be(true)
	app:click('role:menuitem "Ignore"')
	app:frames(15)
	expect(called(app, 'pr_care.set_settings:{"reactions":{"conflicts":"ignore"}}')).to_be(true)
	-- Steps of the stepper write once, where they came to rest.
	app:click(`{SECTION} >> role:button "Increase"`)
	app:click(`{SECTION} >> role:button "Increase"`)
	app:frames(40)
	expect(called(app, 'pr_care.set_settings:{"wake_limit":7}')).to_be(true)
	expect(called(app, 'pr_care.set_settings:{"wake_limit":6}')).to_be(false)
end)

test("pull requests: a change that doesn't save goes back and says so", function()
	local app = open("pr_care_stub.ok")
	down(app)
	app:command("pr_care_stub.refuse_set")
	app:click(`{SECTION} >> role:button "Look after pull requests"`)
	app:frames(15)
	app:click('role:menuitem "Off"')
	app:frames(20)
	expect(app:text(`{SECTION} >> role:button "Look after pull requests"`)).to_contain("Ask")
	expect(app:has('~"Couldn\'t save"')).to_be(true)
end)

test("pull requests: each GitHub project here has its automatic review, the same choice as on its pull requests", function()
	local app = open("pr_care_stub.ok")
	down(app)
	expect(app:has(`{SECTION} >> role:button "Automatic review for Atlas"`)).to_be(true)
	expect(app:has(`{SECTION} >> role:button "Automatic review for Quarry"`)).to_be(true)
	-- Borealis is on another computer.
	expect(app:has(`{SECTION} >> ~"Borealis"`)).to_be(false)
	app:click(`{SECTION} >> role:button "Automatic review for Quarry"`)
	app:frames(15)
	app:click('role:menuitem "Every push"')
	app:frames(15)
	expect(called(app, 'reviews.set_settings:{"auto":"everyPush","project_id":"quarry"}')).to_be(true)
	-- None here: said so.
	local none = open("pr_care_stub.ok")
	none:command("pr_care_stub.no_projects")
	down(none)
	expect(none:has(`{SECTION} >> ~"No GitHub projects on this computer"`)).to_be(true)
end)

test("pull requests: loading, a failure with Try again, and a project whose choice didn't load", function()
	local slow = open("pr_care_stub.slow")
	down(slow)
	expect(slow:has(`{SECTION} >> ~"Loading pull request settings…"`)).to_be(true)
	local failed = open("pr_care_stub.failed")
	down(failed)
	expect(failed:has(`{SECTION} >> ~"Couldn't load pull request settings"`)).to_be(true)
	failed:command("pr_care_stub.ok")
	failed:click("#settings-pr-retry")
	failed:frames(20)
	expect(failed:has(`{SECTION} >> role:button "Look after pull requests"`)).to_be(true)
	local one = mount("shell_fixture.luau")
	one:resize(1200, 900)
	one:frames(30)
	one:command("pr_care_stub.ok")
	one:command("pr_care_stub.quarry_fails")
	one:command("shell.settings")
	one:frames(30)
	down(one)
	expect(one:has(`{SECTION} >> ~"Couldn't load this project's choice."`)).to_be(true)
	expect(one:has(`{SECTION} >> role:button "Try again for Quarry"`)).to_be(true)
	expect(one:has(`{SECTION} >> role:button "Automatic review for Atlas"`)).to_be(true)
end)

test("pull requests: settings search finds them where this computer has them, and opens General at the row", function()
	local app = open("pr_care_stub.ok")
	app:type(`{NAV} >> #settings-search`, "automatic review")
	app:frames(10)
	expect(app:has(`#settings-search-results >> "Automatic review"`)).to_be(true)
	app:fill(`{NAV} >> "Search settings"`, "")
	app:type(`{NAV} >> #settings-search`, "wakes")
	app:frames(10)
	expect(app:has(`#settings-search-results >> "Pause after this many wakes"`)).to_be(true)
	-- Answered by a computer that didn't say it has them: found once it answered.
	local quiet = open("pr_care_stub.quiet_device")
	quiet:type(`{NAV} >> #settings-search`, "automatic review")
	quiet:frames(10)
	expect(quiet:has(`#settings-search-results >> "Automatic review"`)).to_be(true)
	expect(quiet:has(PAGE)).to_be(true)
end)

test("pull requests: in Chinese the words are the chat's own", function()
	local app = open("pr_care_stub.ok")
	app:click(`{PAGE} >> role:button "Language"`)
	app:frames(10)
	app:click('role:menuitem "简体中文"')
	app:frames(20)
	down(app)
	expect(app:has(`{SECTION} >> ~"拉取请求"`)).to_be(true)
	expect(app:has(`{SECTION} >> ~"下次告诉它"`) or app:has(`{SECTION} >> ~"唤醒它"`)).to_be(true)
end)
