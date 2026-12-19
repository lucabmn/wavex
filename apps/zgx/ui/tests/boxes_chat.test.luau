-- Boxes in a chat: choosing one under Work in, what is remembered and sent, and what the chat says while its Box is made, fails or has stopped. On ui/chat_fixture.luau with ui/boxes_stub.luau; src/boxes.rs runs every test named "boxes: …".

local function settle(app: any)
	app:frames(30)
end

local function rested(app: any)
	app:wait("#never-shown", { timeout_ms = 900 })
	settle(app)
end

local function showing(app: any, sel: string): boolean
	if not app:has(sel) then
		return false
	end
	local first = string.match(app:tree(sel), "[^\n]+") or ""
	return string.find(first, " hidden", 1, true) == nil
end

local function home(before: { string }?): any
	local app = mount("chat_fixture.luau")
	app:resize(960, 760)
	app:command("go_home")
	settle(app)
	for _, c in before or { "boxes.offer" } do
		app:command(c)
	end
	settle(app)
	return app
end

local function panel(app: any)
	if not showing(app, 'role:menuitem "Device"') then
		app:click('role:button "Branch"')
		settle(app)
	end
end

local function open_row(app: any, row: string)
	panel(app)
	app:click(`role:menuitem "{row}"`)
	settle(app)
end

local function pick_in(app: any, row: string, option: string)
	open_row(app, row)
	app:click(`role:option ~"{option}"`)
	settle(app)
end

local function close(app: any)
	app:key("Escape")
	app:key("Escape")
	settle(app)
end

local function chosen(app: any, row: string): string
	rested(app)
	panel(app)
	local words = {}
	for line in app:tree(`role:menuitem "{row}"`):gmatch("[^\n]+") do
		local t = line:match('text "([^"]*)"')
		if t then
			table.insert(words, t)
		end
	end
	return table.concat(words, " ")
end

local HERE, THERE = "Box on this computer", "Cubicle Box"

local function send(app: any, words: string)
	app:type('role:textbox "Message"', words)
	app:key("Enter")
end

local function in_box(app: any, provider: string?)
	pick_in(app, "Device", provider or HERE)
	close(app)
end

-- On a computer that had its first Box: what that one downloaded and prepared is only looked at again.
local STEPS = {
	step_runtime = "Making a Box…",
	step_template = "Making a Box…",
	step_machine = "Starting the Box…",
	step_project = "Copying your project into the Box…",
	step_engine = "Getting the agent ready…",
}

local FAILURE = "Not enough memory for another Box. Stop an idle one and try again."

test("boxes: both stand after the devices, each with one line", function()
	local app = home()
	open_row(app, "Device")
	expect(app:has(`role:option ~"{HERE}" >> ~"Keeps the agent apart from your files."`)).to_be(true)
	expect(app:has(`role:option ~"{THERE}" >> ~"Runs at Cubicle, on your account."`)).to_be(true)
	expect(app:has('role:option ~"Set up"')).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("boxes: none is offered before the engine has said so", function()
	local app = home({})
	open_row(app, "Device")
	expect(app:has(`role:option ~"{HERE}"`)).to_be(false)
	expect(app:has(`role:option ~"{THERE}"`)).to_be(false)
end)

test("boxes: the first one says it takes about five minutes", function()
	local app = home({ "boxes.first" })
	open_row(app, "Device")
	expect(app:has(`role:option ~"{HERE}" >> ~"about five minutes"`)).to_be(true)
end)

test("boxes: this computer can't run one, and says why, and the choice stays", function()
	local app = home({ "boxes.unavailable" })
	open_row(app, "Device")
	expect(app:has(`role:option ~"{HERE}" >> ~"Turn on virtualization"`)).to_be(true)
	expect(app:has(`role:option ~"{HERE}" >> ~"Set up"`)).to_be(true)
	app:click(`role:option ~"{HERE}"`)
	settle(app)
	app:command("go_home")
	settle(app)
	expect(chosen(app, "Device")).to_contain("MacBook Pro")
end)

test("boxes: without a Cubicle token the choice leads to Settings, Boxes", function()
	local app = home({ "boxes.no_token" })
	open_row(app, "Device")
	expect(app:has(`role:option ~"{THERE}" >> ~"Needs your Cubicle token."`)).to_be(true)
	app:click(`role:option ~"{THERE}"`)
	settle(app)
	expect(app:state("chat_device")).to_be("mac")
	expect(app:state("shell_settings_page")).to_be("boxes")
end)

test("boxes: with one chosen the branch can be chosen and the checkout is gone", function()
	local app = home()
	pick_in(app, "Device", HERE)
	panel(app)
	expect(showing(app, 'role:menuitem "Checkout"')).to_be(false)
	expect(app:has('role:switch "Bring uncommitted changes"')).to_be(true)
	expect(app:has('role:option ~"main"')).to_be(true)
	app:click('role:menuitem "Project"')
	settle(app)
	expect(app:has('role:option ~"Atlas"')).to_be(true)
	expect(app:has('role:option ~"Borealis"')).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("boxes: uncommitted changes can only come from the branch that is checked out", function()
	local app = home()
	pick_in(app, "Device", HERE)
	panel(app)
	expect(showing(app, 'role:switch "Bring uncommitted changes"')).to_be(true)
	local other: string? = nil
	for line in app:tree("role:listbox"):gmatch("[^\n]+") do
		local name = line:match('option "([^"]+)"')
		if name and not name:find("Current", 1, true) then
			other = other or name
		end
	end
	expect(other).never.to_be_nil()
	app:click(`role:option "{other}"`)
	settle(app)
	panel(app)
	expect(showing(app, 'role:switch "Bring uncommitted changes"')).to_be(false)
	close(app)
	send(app, "Fix the flaky test")
	settle(app)
	expect(app:state("calls")).to_contain("|box:local:false")
end)

test("boxes: a send asks for the Box and takes the changes along", function()
	local app = home()
	in_box(app)
	send(app, "Fix the flaky test")
	settle(app)
	local calls = app:state("calls")
	expect(calls).to_contain("made:atlas|-|main|-|box:local:true")
	expect(calls).to_contain("creating:")
	expect(calls).to_contain("created:")
	expect(calls).to_contain("run:/home/wavex/atlas|")
	expect(app:has("#chat-session")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("boxes: the switch off leaves the changes behind", function()
	local app = home()
	pick_in(app, "Device", THERE)
	panel(app)
	app:click('role:switch "Bring uncommitted changes"')
	settle(app)
	close(app)
	send(app, "Fix the flaky test")
	settle(app)
	expect(app:state("calls")).to_contain("made:atlas|-|main|-|box:cubicle:false")
end)

test("boxes: a chat without a project says it can't use one, and keeps the words", function()
	local app = home()
	open_row(app, "Project")
	app:click(`role:button "Don't work in a project"`)
	settle(app)
	in_box(app)
	expect(app:has('~"A Box works in a project. Pick one to use it."')).to_be(true)
	send(app, "Fix the flaky test")
	settle(app)
	expect(app:has("#chat-home")).to_be(true)
	expect(app:text('role:textbox "Message"')).to_contain("Fix the flaky test")
	expect(app:state("calls")).never.to_contain("made:")
end)

test("boxes: a project without Git can't use one", function()
	local app = home()
	pick_in(app, "Project", "Notes")
	in_box(app)
	expect(app:has('~"A Box needs a project with Git. Pick another, or this computer."')).to_be(true)
end)

test("boxes: one that can't be used any more stays chosen and never becomes this computer", function()
	local app = home()
	in_box(app)
	app:command("boxes.unavailable")
	settle(app)
	expect(app:state("chat_device")).to_be("box:local")
	expect(app:has('~"Turn on virtualization"')).to_be(true)
	send(app, "Fix the flaky test")
	settle(app)
	expect(app:state("calls")).never.to_contain("made:")
	expect(app:text('role:textbox "Message"')).to_contain("Fix the flaky test")
	app:click('role:button "Open Settings"')
	settle(app)
	expect(app:state("shell_settings_page")).to_be("boxes")
end)

test("boxes: the choice is remembered with its project", function()
	local app = home({ "boxes.offer", "fixture.second_project" })
	pick_in(app, "Project", "Atlas")
	in_box(app)
	pick_in(app, "Project", "Harbor")
	pick_in(app, "Device", "MacBook Pro")
	expect(app:state("chat_project")).to_be("harbor")
	pick_in(app, "Project", "Atlas")
	expect(app:state("chat_device")).to_be("box:local")
	pick_in(app, "Project", "Harbor")
	expect(app:state("chat_device")).to_be("mac")
	expect(app:state("chat_project")).to_be("harbor")
	expect(app:error()).to_be_nil()
end)

test("boxes: choosing this computer again stands", function()
	local app = home()
	in_box(app)
	pick_in(app, "Device", "MacBook Pro")
	rested(app)
	expect(app:state("chat_device")).to_be("mac")
	expect(app:state("chat_project")).to_be("atlas")
	close(app)
	app:command("go_s2")
	settle(app)
	app:command("go_home")
	settle(app)
	expect(app:state("chat_device")).to_be("mac")
end)

test("boxes: a new chat after one in a Box is in a Box again", function()
	local app = home()
	in_box(app)
	app:command("go_s2")
	settle(app)
	app:command("go_home")
	settle(app)
	expect(app:state("chat_device")).to_be("box:local")
	expect(app:state("chat_project")).to_be("atlas")
end)

test("boxes: Cubicle without the logins is said in one line, with the way to Settings, and can be sent to", function()
	local LINE = `#composer-banner >> ~"Your logins don't go to Cubicle."`
	local app = home()
	in_box(app)
	rested(app)
	expect(showing(app, "#composer-banner")).to_be(false)
	in_box(app, THERE)
	rested(app)
	expect(app:has(LINE)).to_be(true)
	app:command("boxes.logins")
	rested(app)
	expect(showing(app, "#composer-banner")).to_be(false)
	app:command("boxes.offer")
	rested(app)
	app:click('#composer-banner >> role:button "Open Settings"')
	settle(app)
	expect(app:state("shell_settings_page")).to_be("boxes")
	send(app, "Fix the flaky test")
	settle(app)
	expect(app:has("#chat-session")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("boxes: what a running one had to do without is said until it's put away, and again when it changes", function()
	local GIT, FILES = `#composer-banner >> ~"Git isn't signed in for git.example.com here"`, '#composer-banner >> ~"2 of your personal files"'
	local app = home()
	in_box(app)
	send(app, "Fix the flaky test")
	settle(app)
	app:command("boxes.notice")
	app:command("fixture.answered")
	rested(app)
	expect(app:has(GIT)).to_be(true)
	expect(app:has('~"The Box didn\'t start"')).to_be(false)
	expect(app:has('role:button "Try again"')).to_be(false)
	app:click('#composer-banner >> role:button "Dismiss"')
	rested(app)
	expect(showing(app, "#composer-banner")).to_be(false)
	app:command("boxes.stop_all")
	app:command("boxes.notice")
	rested(app)
	expect(showing(app, "#composer-banner")).to_be(false)
	app:command("boxes.notice_other")
	rested(app)
	expect(app:has(FILES)).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("boxes: the chat opens at once and says each step under the message", function()
	local app = home()
	in_box(app)
	app:command("slow_cloud_create")
	send(app, "Fix the flaky test")
	app:frames(3)
	expect(app:has("#chat-session")).to_be(true)
	expect(app:has('#transcript >> ~"Fix the flaky test"')).to_be(true)
	expect(app:has('#transcript >> ~"Making a Box…"')).to_be(true)
	app:command("cloud_create_lands")
	settle(app)
	for step, words in STEPS do
		app:command(`boxes.{step}`)
		settle(app)
		expect(app:has(`#transcript >> ~"{words}"`)).to_be(true)
		expect(app:has('role:button "Open Alerts"')).to_be(false)
	end
	expect(app:has('~"Cloud"')).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("boxes: the very first one says how long it takes", function()
	local app = home({ "boxes.first" })
	in_box(app)
	send(app, "Fix the flaky test")
	settle(app)
	app:command("boxes.step_template")
	settle(app)
	expect(app:has('#transcript >> ~"This takes about five minutes, only the first time."')).to_be(true)
	app:command("boxes.step_engine")
	settle(app)
	expect(app:has('~"about five minutes"')).to_be(false)
end)

test("boxes: one that fails says why, and Try again makes it once more", function()
	local app = home()
	in_box(app)
	send(app, "Fix the flaky test")
	settle(app)
	app:command("boxes.fail")
	rested(app)
	expect(app:has(`#composer-banner >> ~"{FAILURE}"`)).to_be(true)
	expect(app:has('#composer-banner >> ~"The Box didn\'t start"')).to_be(true)
	expect(app:has('#transcript >> ~"Waiting for the Box"')).to_be(true)
	expect(app:has('role:button "Open Alerts"')).to_be(false)
	app:click('role:button "Try again"')
	settle(app)
	expect(app:state("box_calls")).to_contain("retry:sbx-")
	expect(app:has(`~"{FAILURE}"`)).to_be(false)
	expect(app:has('#transcript >> ~"Starting the Box…"')).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("boxes: a refused one goes back to the new chat, the words kept, and says why", function()
	local app = home()
	in_box(app)
	app:command("create_fails")
	send(app, "Fix the flaky test")
	rested(app)
	expect(app:has("#chat-home")).to_be(true)
	expect(app:text('role:textbox "Message"')).to_contain("Fix the flaky test")
	expect(showing(app, "#composer-banner")).to_be(true)
	expect(app:has(`#composer-banner >> ~"{FAILURE}"`)).to_be(true)
	expect(app:state("calls")).never.to_contain("run:")
end)

test("boxes: a stopped one offers Start, and a message would start it too", function()
	local app = home()
	in_box(app)
	send(app, "Fix the flaky test")
	settle(app)
	app:command("boxes.run")
	app:command("fixture.answered")
	settle(app)
	expect(app:has('~"The Box is stopped"')).to_be(false)
	app:command("boxes.stop_all")
	settle(app)
	expect(app:has('~"The Box is stopped. It starts when you send."')).to_be(true)
	app:click('role:button "Start"')
	settle(app)
	expect(app:state("box_calls")).to_contain("start:sbx-")
	expect(app:has('~"The Box is stopped"')).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("boxes: one that won't start says why, and the line can be put away", function()
	local app = home()
	in_box(app)
	send(app, "Fix the flaky test")
	settle(app)
	app:command("boxes.run")
	app:command("fixture.answered")
	app:command("boxes.stop_all")
	app:command("boxes.refuse")
	settle(app)
	app:click('role:button "Start"')
	settle(app)
	expect(app:has('#composer-banner >> ~"That didn\'t work"')).to_be(true)
	expect(app:has('role:button "Try again"')).to_be(true)
	app:click('#composer-banner >> role:button "Dismiss"')
	settle(app)
	expect(app:has('#composer-banner >> ~"The Box is stopped. It starts when you send."')).to_be(true)
end)

test("boxes: the chat's place reads Box and has no way to change it", function()
	local app = home()
	in_box(app, THERE)
	send(app, "Fix the flaky test")
	settle(app)
	expect(app:text("#composer-place-device[1]")).to_contain(THERE)
	expect(app:has("#composer-place-lead >> .place-lead-box")).to_be(true)
end)
