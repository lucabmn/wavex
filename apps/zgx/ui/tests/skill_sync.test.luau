-- Settings → Skills (screens/settings/skills), on the shell with ui/skills_fixture.luau's stand-in for the engine's SkillSync. Every test is named "skill sync: …" (src/skill_sync.rs runs them).

local PAGE = "#settings-page"

local function open(before: { string }?): any
	local app = mount("skills_fixture.luau")
	app:resize(1280, 2400)
	app:frames(30)
	for _, c in before or {} do
		app:command(c)
	end
	app:command("skills.open")
	app:frames(40)
	expect(app:error()).to_be_nil()
	return app
end

-- Whether the page shows these words somewhere, however deep.
local function shows(app: any, words: string, within: string?): boolean
	return app:has(`{within or PAGE} >> ~"{words}"`)
end

local function pass(app: any, ms: number)
	app:wait('"never shown, only waited past"', { timeout_ms = ms })
end

local function count(text: string, what: string): number
	local n = 0
	for _ in string.gmatch(text, what) do
		n += 1
	end
	return n
end

test("skill sync: every skill shows under its folder, its state in words and where it last changed", function()
	local app = open()
	expect(app:state("skill_calls")).to_contain("status:mac:")
	for _, folder in { "~/.claude/skills", "~/.codex/skills", "~/.agents/skills" } do
		expect(shows(app, folder)).to_be(true)
	end
	for _, words in {
		"Sync skills on this computer",
		"3 changes waiting",
		"Last synced 2 minutes ago",
		"release-notes",
		"Changed on laptop, 5 minutes ago",
		"Uploading",
		"Downloading",
		"Changed on devbox, 1 minute ago",
		"This device only",
		"Changed on this computer, 2 days ago",
		"Not synced",
		"Larger than 16 MB",
		"Waiting until Codex is installed here",
		"Waiting for a connection",
		"Couldn't sync",
		"Upload failed: the connection was reset.",
		"More than 2,000 files",
		"Links to a folder outside your skills",
		"Waiting for the skill it links to",
		"Can't be read",
		"Skill storage is full",
		"Plugin and project skills aren't synced",
		"Recently deleted",
		"old-helper",
		"Deleted on laptop, 2 days ago",
	} do
		if not shows(app, words) then
			error(`the page doesn't show {words}`)
		end
	end
	-- Synced is the usual state: release-notes says only where it changed.
	expect(app:has(`{PAGE} >> "Synced"`)).to_be(false)
end)

test("skill sync: with sync off, the rows say nothing of sync", function()
	local app = open()
	app:click(`{PAGE} >> role:switch "Sync skills on this computer"`)
	app:frames(10)
	for _, words in { "Uploading", "Downloading", "Not synced", "Waiting until Codex is installed here", "Couldn't sync" } do
		if shows(app, words) then
			error(`with sync off the page still shows {words}`)
		end
	end
	-- Where each last changed stays.
	expect(shows(app, "Changed on laptop, 5 minutes ago")).to_be(true)
end)

test("skill sync: the switch and Sync now ask this computer and show the answer at once", function()
	local app = open()
	app:click(`{PAGE} >> role:switch "Sync skills on this computer"`)
	app:frames(10)
	expect(app:state("skill_calls")).to_contain("setEnabled:mac::false:")
	-- Off, the switch says it: no status line, no Sync now to press.
	expect(shows(app, "Off on this computer")).to_be(false)
	expect(shows(app, "Sync now")).to_be(false)
	app:click(`{PAGE} >> role:switch "Sync skills on this computer"`)
	app:frames(10)
	expect(app:state("skill_calls")).to_contain("setEnabled:mac::true:")
	app:click(`{PAGE} >> role:button "Sync now"`)
	app:frames(10)
	expect(app:state("skill_calls")).to_contain("syncNow:mac:")
	-- Nothing waits any more; the one skill that failed still says so.
	expect(shows(app, "changes waiting")).to_be(false)
	expect(shows(app, "1 skill couldn't sync")).to_be(true)
	expect(shows(app, "Last synced just now")).to_be(true)
end)

test("skill sync: a skill's menu keeps it on this device", function()
	local app = open()
	app:click(`{PAGE} >> role:button "More for release-notes"`)
	app:frames(10)
	app:click('role:menu >> "Only this device"')
	app:frames(10)
	expect(app:state("skill_calls")).to_contain("setLocalOnly:mac:claude/release-notes:true:")
	app:click(`{PAGE} >> role:button "More for sql-helper"`)
	app:frames(10)
	app:click('role:menu >> "Only this device"')
	app:frames(10)
	expect(app:state("skill_calls")).to_contain("setLocalOnly:mac:claude/sql-helper:false:")
	expect(app:error()).to_be_nil()
end)

test("skill sync: earlier versions list where each came from and restore one", function()
	local app = open()
	app:click(`{PAGE} >> role:button "More for release-notes"`)
	app:frames(10)
	app:click('role:menu >> "Earlier versions…"')
	app:frames(30)
	local dialog = 'role:dialog "Earlier versions of release-notes"'
	expect(app:has(dialog)).to_be(true)
	expect(app:state("skill_calls")).to_contain("versions:mac:claude/release-notes::")
	for _, words in { "Current", "From laptop", "From this computer", "3 files" } do
		expect(shows(app, words, dialog)).to_be(true)
	end
	expect(app:count(`{dialog} >> role:button "Restore"`)).to_be(2)
	app:click(`{dialog} >> role:button "Restore"[1]`)
	app:frames(30)
	expect(app:state("skill_calls")).to_contain("restore:mac:claude/release-notes::v2")
	expect(app:has('"Restored release-notes"')).to_be(true)
	app:click(`{dialog} >> role:button "Done"`)
	app:frames(60)
	-- Closed: it stays in the tree, hidden.
	expect(string.match(app:tree(dialog), "^[^\n]*hidden") ~= nil).to_be(true)
end)

test("skill sync: a deleted skill comes back with Restore", function()
	local app = open()
	app:click(`{PAGE} >> role:button "Restore old-helper"`)
	app:frames(20)
	-- The engine restores a named version: the newest one it kept.
	expect(app:state("skill_calls")).to_contain("versions:mac:claude/old-helper::")
	expect(app:state("skill_calls")).to_contain("restore:mac:claude/old-helper::v3")
	expect(app:has(`#skills-removed >> "old-helper"`)).to_be(false)
	expect(app:has(`#skills-list >> "old-helper"`)).to_be(true)
end)

test("skill sync: where it can't run, one sentence says why and nothing else is offered", function()
	for reason, words in {
		signedOut = "Sign in to sync your skills across your devices.",
		team = "This is a team device. Skills sync only between your personal devices.",
		cloud = "Cloud machines don't take part.",
		["local"] = "Wavex runs without an account here",
	} do
		local app = open({ `skills.reason.{reason}` })
		expect(app:has("#skills-unavailable")).to_be(true)
		expect(shows(app, words)).to_be(true)
		expect(app:has(`{PAGE} >> role:switch "Sync skills on this computer"`)).to_be(false)
		expect(app:has("#skills-list")).to_be(false)
	end
end)

test("skill sync: with no skills the page says where to add one", function()
	local app = open({ "skills.empty" })
	expect(shows(app, "No personal skills yet")).to_be(true)
	expect(shows(app, "~/.claude/skills")).to_be(true)
	expect(app:has("#skills-removed")).to_be(false)
end)

test("skill sync: an unreachable sync says the engine's words and tries again", function()
	local app = open({ "skills.broken" })
	expect(shows(app, "The engine is restarting.")).to_be(true)
	app:command("skills.mended")
	app:click(`{PAGE} >> role:button "Try again"`)
	app:frames(20)
	expect(shows(app, "release-notes")).to_be(true)
end)

test("skill sync: the open page asks again every few seconds and stops once it closes", function()
	local app = open()
	local before = count(app:state("skill_calls"), "status:")
	pass(app, 3500)
	local open_more = count(app:state("skill_calls"), "status:")
	expect(open_more > before).to_be(true)
	app:click('#settings-nav >> role:tab "Devices"')
	app:frames(30)
	local left = count(app:state("skill_calls"), "status:")
	pass(app, 7000)
	expect(count(app:state("skill_calls"), "status:")).to_be(left)
end)

test("skill sync: an agent's skills lead to the Skills page", function()
	local app = mount("agent_tools_fixture.luau")
	app:resize(1100, 2200)
	app:command("agents_page.configured")
	app:command("tools.setup")
	app:command("tools.profile_scout")
	app:frames(30)
	expect(app:has(`#agent-tools-skills >> "Your personal skills sync across your devices."`)).to_be(true)
	app:click(`#agent-tools-skill-sync >> role:button "Skill sync"`)
	app:frames(40)
	expect(app:has('#fixture-route >> "route:settings:skills"')).to_be(true)
	expect(app:error()).to_be_nil()
end)
