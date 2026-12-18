-- Boxes outside their chats: Settings → Boxes with the token, the sidebar and a chat's menu. On ui/boxes_fixture.luau with ui/boxes_stub.luau; src/boxes.rs runs every test named "boxes: …".

local function settle(app: any)
	app:frames(30)
end

local function shell(commands: { string }?): any
	local app = mount("boxes_fixture.luau")
	app:resize(1280, 1600)
	settle(app)
	app:command("boxes.fill")
	for _, c in commands or {} do
		app:command(`boxes.{c}`)
	end
	settle(app)
	return app
end

local function page(...: string): any
	local app = shell { ... }
	app:command("boxes.settings")
	settle(app)
	return app
end

local TOKEN = 'role:textbox "Token"'
local SECRET = "cbk_made_up_for_this_test"

local function says(app: any, words: string): boolean
	return app:has(`~"{words}"`)
end

test("boxes: Settings says this computer is ready, and how big a Box is", function()
	local app = page()
	expect(says(app, "Ready")).to_be(true)
	expect(app:has('role:button "Prepare"')).to_be(false)
	for _, label in { "vCPU", "Memory", "Stop when idle" } do
		expect(says(app, label)).to_be(true)
	end
	expect(app:error()).to_be_nil()
end)

test("boxes: Settings offers to prepare, then says how far it is", function()
	local app = page("first")
	app:click('role:button "Prepare"')
	settle(app)
	expect(app:state("box_calls")).to_contain("prepare")
	expect(app:has('role:button "Prepare"')).to_be(false)
	expect(says(app, "40")).to_be(true)
end)

test("boxes: Settings says why this computer can't, and then offers no sizes", function()
	local app = page("unavailable")
	expect(says(app, "Turn on virtualization")).to_be(true)
	expect(says(app, "For each new Box.")).to_be(false)
	expect(says(app, "Cubicle")).to_be(true)
end)

test("boxes: an engine from before Boxes is said, and one that hasn't answered is waited for", function()
	local app = page("outdated")
	expect(says(app, "Update it in About.")).to_be(true)
	app:command("boxes.offer")
	settle(app)
	expect(says(app, "Update it in About.")).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("boxes: a size chosen is saved with every other choice", function()
	local app = page()
	app:click('role:button "Memory"')
	settle(app)
	app:click('#select-option-4')
	settle(app)
	expect(app:state("box_calls")).to_contain("settings:4|8192|30|true|false")
end)

local function offered(app: any, label: string): { [string]: boolean }
	app:click(`role:button "{label}"`)
	settle(app)
	local out = {}
	for _, value in { "1 vCPU", "2 vCPU", "4 vCPU", "8 vCPU", "12 vCPU", "16 vCPU", "2 GB", "4 GB", "8 GB", "12 GB", "16 GB" } do
		for i = 1, 8 do
			if app:has(`#select-option-{i} >> ~"{value}"`) then
				out[value] = true
			end
		end
	end
	app:key("Escape")
	settle(app)
	return out
end

test("boxes: no size is offered above what this computer can give", function()
	local app = page("limits")
	local cpus, memory = offered(app, "vCPU"), offered(app, "Memory")
	expect(cpus["8 vCPU"]).to_be(true)
	expect(cpus["12 vCPU"]).to_be_nil()
	expect(memory["8 GB"]).to_be(true)
	expect(memory["12 GB"]).to_be_nil()
end)

test("boxes: without limits every size is offered", function()
	local app = page()
	expect(offered(app, "vCPU")["16 vCPU"]).to_be(true)
	expect(offered(app, "Memory")["16 GB"]).to_be(true)
end)

test("boxes: a size set above the limit still reads as what is set", function()
	local app = page("small")
	local cpus = offered(app, "vCPU")
	expect(cpus["2 vCPU"]).to_be(true)
	expect(cpus["4 vCPU"]).to_be(true)
	expect(cpus["8 vCPU"]).to_be_nil()
end)

test("boxes: a choice that isn't saved goes back, and says so", function()
	local app = page("refuse")
	app:click('role:switch "Bring local env files"')
	settle(app)
	expect(app:state("box_calls")).to_contain("settings:4|4096|30|false|false")
	expect(app:state("settings_boxes_carryEnvFiles")).to_be(true)
	expect(says(app, "Couldn't save")).to_be(true)
end)

test("boxes: env files are named, and logins stay here until the person says otherwise", function()
	local app = page()
	for _, name in { ".env", ".env.*", ".dev.vars" } do
		expect(says(app, name)).to_be(true)
	end
	expect(app:state("settings_boxes_carryLoginsToCubicle")).to_be(false)
	expect(says(app, "To Cubicle only with the switch below.")).to_be(true)
	expect(app:has('role:switch "Bring logins and env files to Cubicle"')).to_be(true)
	expect(says(app, "Agent logins, your Git sign-in and env files are then on a machine at Cubicle, where everyone in your organization with write access can read them.")).to_be(true)
end)

test("boxes: a token goes in once and is never shown again", function()
	local app = page("no_token")
	app:type(TOKEN, SECRET)
	expect(app:tree()).never.to_contain(SECRET)
	app:click('role:button "Connect"')
	settle(app)
	expect(app:state("box_calls")).to_contain(`token:{#SECRET}`)
	expect(app:has(TOKEN)).to_be(false)
	expect(says(app, "Example team")).to_be(true)
	expect(says(app, "cbk_••••••••")).to_be(true)
	expect(app:tree()).never.to_contain(SECRET)
	expect(app:error()).to_be_nil()
end)

test("boxes: a refused token says why and stays to be put right", function()
	local app = page("no_token")
	app:type(TOKEN, SECRET)
	app:command("boxes.refuse")
	app:click('role:button "Connect"')
	settle(app)
	expect(app:has('#boxes-token-refused >> ~"Cubicle didn\'t accept this token."')).to_be(true)
	expect(app:has(TOKEN)).to_be(true)
	expect(app:tree()).never.to_contain(SECRET)
end)

test("boxes: removing the token is asked first", function()
	local app = page()
	app:click('role:button "Remove"')
	settle(app)
	expect(app:state("box_calls")).never.to_contain("remove_token")
	app:click('role:dialog >> role:button "Remove"')
	settle(app)
	expect(app:state("box_calls")).to_contain("remove_token")
	expect(app:has(TOKEN)).to_be(true)
end)

test("boxes: each is listed with its chat and how it stands, and can be started, stopped and deleted", function()
	local app = page()
	expect(says(app, "Fix the flaky login test")).to_be(true)
	expect(says(app, "Box · Running")).to_be(true)
	expect(says(app, "Cubicle has no room for another Box on your plan.")).to_be(true)
	app:click('role:button "Stop the Box of Fix the flaky login test"')
	settle(app)
	app:click('role:button "Start the Box of Upgrade the date library"')
	settle(app)
	expect(app:state("box_calls")).to_contain("stop:sbx-b1,start:sbx-b2")
end)

test("boxes: deleting one deletes its chat, which takes the Box along", function()
	local app = page()
	app:click('role:button "Delete Upgrade the date library and its Box"')
	settle(app)
	expect(app:has('role:dialog "Delete chat and Box?"')).to_be(true)
	expect(app:has('role:dialog >> ~"“Upgrade the date library” and its Box are deleted."')).to_be(true)
	expect(app:has('role:dialog >> ~"neither pushed nor copied to this computer is lost"')).to_be(true)
	expect(app:state("box_calls")).never.to_contain("delete")
	app:click('role:dialog >> role:button "Delete"')
	settle(app)
	expect(app:state("box_calls")).to_be("delete_chat:b2")
	expect(app:has('role:button "Delete Upgrade the date library and its Box"')).to_be(false)
	expect(app:has('role:button "Delete the Box of Chat no longer here"')).to_be(false)
	expect(app:state("shell_settings_page")).to_be("boxes")
	expect(app:error()).to_be_nil()
end)

test("boxes: one whose chat is gone is deleted by itself", function()
	local app = page("orphan")
	app:click('role:button "Delete the Box of Chat no longer here"')
	settle(app)
	expect(app:has('role:dialog "Delete this Box?"')).to_be(true)
	expect(app:has('role:dialog >> ~"Its chat is already gone."')).to_be(true)
	app:click('role:dialog >> role:button "Delete"')
	settle(app)
	expect(app:state("box_calls")).to_be("delete:sbx-b2")
	expect(app:has('role:button "Delete the Box of Chat no longer here"')).to_be(false)
end)

test("boxes: one that runs with a notice reads as running", function()
	local app = page("notice")
	expect(says(app, "Box · Running")).to_be(true)
	expect(says(app, "Didn't start")).to_be(false)
	expect(says(app, "Git isn't signed in")).to_be(false)
end)

test("boxes: with none the list says how to get one", function()
	local app = page("none")
	expect(says(app, "No Boxes yet")).to_be(true)
end)

local function menu(app: any, title: string)
	app:right_click(`#shell-sidebar >> role:button "{title}"`)
	settle(app)
end

test("boxes: a running one can be stopped and copied from its chat's menu", function()
	local app = shell()
	menu(app, "Fix the flaky login test")
	expect(app:has('role:menuitem "Start Box"')).to_be(false)
	app:click('role:menuitem "Copy to this computer"')
	settle(app)
	expect(app:state("box_calls")).to_contain("copy:b1")
	expect(says(app, "wavex/fix-the-build")).to_be(true)
	expect(says(app, "3 commits")).to_be(true)
	menu(app, "Fix the flaky login test")
	app:click('role:menuitem "Stop Box"')
	settle(app)
	expect(app:state("box_calls")).to_contain("stop:sbx-b1")
	menu(app, "Fix the flaky login test")
	expect(app:has('role:menuitem "Start Box"')).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("boxes: a chat on this computer has nothing of a Box in its menu", function()
	local app = shell()
	menu(app, "Write the release notes")
	for _, item in { "Stop Box", "Start Box", "Copy to this computer", "Delete chat and Box…" } do
		expect(app:has(`role:menuitem "{item}"`)).to_be(false)
	end
end)

test("boxes: deleting a chat says what is lost with its Box", function()
	local app = shell()
	menu(app, "Upgrade the date library")
	app:click('role:menuitem "Delete chat and Box…"')
	settle(app)
	expect(app:has('role:dialog "Delete chat and Box?"')).to_be(true)
	expect(app:has('role:dialog >> ~"Work in it that was neither pushed nor copied to this computer is lost."')).to_be(true)
end)

test("boxes: the sidebar names them by their own two names, never Cloud", function()
	local app = shell { "by_device" }
	local side = app:tree("#shell-sidebar")
	expect(side).to_contain("Cubicle Box")
	expect(app:error()).to_be_nil()
	expect(side).never.to_contain("Cloud machine")
	expect(side).never.to_contain("wavex-b1")
	expect(side).never.to_contain("sbx-")
	expect(app:error()).to_be_nil()
end)
