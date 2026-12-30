-- Moving a chat to another of the person's devices (screens/chat/move): "Move to…" in the chat's menus and the palette, and the dialog, on ui/move_chat_fixture.luau with ui/move_chat_stub.luau; every test is named "move chat: …".

local SIDE = "#shell-sidebar"
local CHAT = "Tidy the tests"
local DIALOG = "#chat-move-dialog"
local CONFIRM = 'role:dialog >> role:button "Move to Studio"'

local function settle(app: any)
	app:frames(30)
end

local function calls(app: any): string
	return (app:state("move_calls") or "") :: any
end

local function shell(...: string): any
	local app = mount("move_chat_fixture.luau")
	app:resize(1280, 900)
	settle(app)
	for _, c in { ... } do
		app:command(`move.{c}`)
	end
	settle(app)
	return app
end

-- The dialog for "Tidy the tests", to Studio, with the plan named.
local function dialog(plan: string?, ...: string): any
	local app = shell(`plan.{plan or "ready"}`, ...)
	app:command("move.open")
	settle(app)
	return app
end

local function shows(app: any, scope: string, text: string): boolean
	return app:tree(scope):find(text, 1, true) ~= nil
end

local function disabled(app: any, sel: string): boolean
	return app:tree(sel):find("disabled", 1, true) ~= nil
end

local function menu(app: any)
	app:right_click(`{SIDE} >> role:button "{CHAT}"`)
	settle(app)
end

test("move chat: the chat's menu offers Move to… with the person's devices, and says why one can't take it", function()
	local app = shell()
	menu(app)
	expect(app:has('role:menuitem "Move to…"')).to_be(true)
	app:click('role:menuitem "Move to…"')
	settle(app)
	expect(app:has('role:menuitem "Studio"')).to_be(true)
	expect(disabled(app, 'role:menuitem "Studio"')).to_be(false)
	expect(disabled(app, 'role:menuitem "Travel laptop"')).to_be(true)
	expect(disabled(app, 'role:menuitem "devbox"')).to_be(true)
	local tree = app:tree()
	expect(tree).to_contain("Offline")
	expect(tree).to_contain("Needs a newer Wavex")
	-- Not the device it is on, a phone or an agent's sandbox.
	expect(app:has('role:menuitem "MacBook Pro"')).to_be(false)
	expect(app:has('role:menuitem "Phone"')).to_be(false)
	expect(app:has('role:menuitem "wavex-sbx"')).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("move chat: where this Wavex doesn't move chats, its menus and palette show nothing of it", function()
	local app = shell("old_here", "go")
	menu(app)
	expect(app:has('role:menuitem "Close"') or app:has('role:menuitem "Archive"')).to_be(true)
	expect(app:has('role:menuitem "Move to…"')).to_be(false)
	app:key("Escape")
	app:command("shell.palette")
	settle(app)
	app:fill('role:textbox "Search"', "move chat")
	settle(app)
	expect(app:has('#palette-list >> role:option "Move chat to Studio"')).to_be(false)
end)

test("move chat: picking a device opens one look at the move: where, what goes along, what happens", function()
	local app = shell()
	menu(app)
	app:click('role:menuitem "Move to…"')
	settle(app)
	app:click('role:menuitem "Studio"')
	settle(app)
	expect(calls(app)).to_contain("plan:a3:studio")
	expect(app:has(DIALOG)).to_be(true)
	expect(app:has(`role:dialog >> ~"Move “{CHAT}”"`)).to_be(true)
	-- A short list of facts: where it works there, what goes along, what stays here.
	expect(app:text("#chat-move-folder")).to_be("Its own copy of /work/atlas")
	expect(app:text("#chat-move-changes")).to_be("The chat, 3 commits and 7 changed files,")
	-- The branch in one piece, never broken at its slash.
	expect(app:text("#chat-move-branch")).to_be("on tidy/tests")
	expect(app:text("#chat-move-stays-folder")).to_be("This folder, as it is")
	expect(app:text("#chat-move-warning-freshSession")).to_be("Claude Code starts afresh and reads this chat so far")
	expect(app:has(CONFIRM)).to_be(true)
	expect(disabled(app, CONFIRM)).to_be(false)
	-- No word of bundles or worktrees.
	local words = app:tree("role:dialog")
	expect(words).never.to_contain("bundle")
	expect(words).never.to_contain("worktree")
	expect(words).never.to_contain("chat.move.")
end)

test("move chat: what stays here is folded, and unfolds with why each stays", function()
	local app = dialog()
	expect(app:has('role:button "2 files stay here"')).to_be(true)
	expect(app:has("#chat-move-skipped-list")).to_be(false)
	app:click("#chat-move-stays")
	settle(app)
	local list = app:tree("#chat-move-skipped-list")
	expect(list).to_contain(".env.local")
	expect(list).to_contain("Looks like a secret")
	expect(list).to_contain("fixtures/tiles-large.bin")
	expect(list).to_contain("Too large")
	-- A fold, said so: the same words, open.
	app:click("#chat-move-stays")
	settle(app)
	expect(app:has("#chat-move-skipped-list")).to_be(false)
end)

test("move chat: a reply under way stops only once ticked, and the start says so", function()
	local app = dialog("busy")
	local stop = 'role:checkbox "Stop the reply under way, then move"'
	expect(app:has(stop)).to_be(true)
	expect(app:has("#chat-move-warning-turnStops")).to_be(false)
	expect(disabled(app, CONFIRM)).to_be(true)
	app:click(stop)
	settle(app)
	expect(disabled(app, CONFIRM)).to_be(false)
	app:click(CONFIRM)
	settle(app)
	expect(calls(app)).to_contain("start:a3:studio:-:stop")
	-- Without a reply under way, nothing is asked and the start doesn't say so.
	app = dialog()
	expect(app:has(stop)).to_be(false)
	app:click(CONFIRM)
	settle(app)
	expect(calls(app)).to_contain("start:a3:studio:-:-")
end)

test("move chat: a reply begun since the plan is asked about before the move goes", function()
	local app = dialog("ready", "turn_began")
	app:click(CONFIRM)
	settle(app)
	expect(app:state("chat_move_open")).to_be(true)
	expect(app:text("#chat-move-start-error")).to_contain("A reply began in the meantime.")
	local stop = 'role:checkbox "Stop the reply under way, then move"'
	expect(app:has(stop)).to_be(true)
	expect(disabled(app, CONFIRM)).to_be(true)
	app:click(stop)
	settle(app)
	app:click(CONFIRM)
	settle(app)
	expect(calls(app)).to_contain("start:a3:studio:-:stop")
end)

test("move chat: what stands in the way in the project says what to do, file by file where it can", function()
	local app = dialog("reasons")
	expect(shows(app, "#chat-move-reason-unsupportedFile", "tools/build.lnk can't be moved.")).to_be(true)
	expect(shows(app, "#chat-move-reason-detachedHead", "isn't on a branch.")).to_be(true)
	expect(disabled(app, CONFIRM)).to_be(true)
	-- One look again for them all, not one each.
	expect(app:has('#chat-move-reasons >> role:button "Check again"')).to_be(false)
	expect(app:has('#chat-move-check-again')).to_be(true)
	app = dialog("no_space")
	expect(shows(app, "#chat-move-reason-noSpace", "Studio has no room left for the project.")).to_be(true)
	expect(app:tree("role:dialog")).never.to_contain("chat.move.")
end)

test("move chat: another model says so, and what stays is said once", function()
	local app = dialog("model")
	expect(app:text("#chat-move-warning-modelChanges")).to_be("Claude Code there uses another model")
	-- What stays here is said in the fold, not twice.
	app = dialog("left")
	expect(app:has("#chat-move-warning-changesLeft")).to_be(false)
end)

test("move chat: nothing to take along, or only files, is said plainly", function()
	local app = dialog("clean")
	expect(app:text("#chat-move-changes")).to_be("The chat")
	-- That the folder here stays is said even with nothing else to take.
	expect(app:text("#chat-move-stays-folder")).to_be("This folder, as it is")
	expect(app:has("#chat-move-stays")).to_be(false)
	app = dialog("files_only")
	expect(app:text("#chat-move-changes")).to_be("The chat, 2 changed files,")
	expect(app:text("#chat-move-branch")).to_be("on tidy/tests")
end)

test("move chat: where the project is elsewhere on the device, it says where it goes", function()
	local app = dialog("found")
	expect(app:text("#chat-move-folder")).to_be("Its own copy of /Users/example/code/atlas")
	expect(app:has("#chat-move-folder-field")).to_be(false)
	expect(disabled(app, CONFIRM)).to_be(false)
end)

test("move chat: a project that isn't there is copied from where it lives, into a folder to confirm", function()
	local app = dialog("clone")
	expect(app:text("#chat-move-folder")).to_be("A new copy from github.com/example/atlas")
	expect(app:has("#chat-move-folder-field")).to_be(true)
	expect(disabled(app, CONFIRM)).to_be(false)
	app:click(CONFIRM)
	settle(app)
	expect(calls(app)).to_contain("start:a3:studio:/Users/example/code/atlas")
end)

test("move chat: with no folder found, it asks for one, and moving waits for it", function()
	local app = dialog("none")
	expect(app:has("#chat-move-blocker-noFolder")).to_be(true)
	expect(shows(app, "#chat-move-blocker-noFolder", "The project isn't on Studio. Enter the folder it's in there.")).to_be(true)
	expect(disabled(app, CONFIRM)).to_be(true)
	app:fill('role:textbox "Folder on Studio"', "/Users/example/atlas")
	settle(app)
	expect(app:has("#chat-move-blocker-noFolder")).to_be(false)
	expect(disabled(app, CONFIRM)).to_be(false)
	app:click(CONFIRM)
	settle(app)
	expect(calls(app)).to_contain("start:a3:studio:/Users/example/atlas")
end)

test("move chat: an agent signed out there says so, offers to sign in, and moving waits", function()
	local app = dialog("signed_out")
	expect(shows(app, "#chat-move-blocker-agentSignedOut", "Claude Code isn't signed in on Studio.")).to_be(true)
	expect(disabled(app, CONFIRM)).to_be(true)
	app:click('role:dialog >> role:button "Sign in on Studio"')
	settle(app)
	expect(app:state("chat_move_open")).to_be(false)
	expect(app:has("#settings-nav")).to_be(true)
end)

test("move chat: an unpicked comparison is not a project conflict", function()
	local app = dialog("comparison")
	expect(shows(app, "#chat-move-reason-comparison", "Choose a result from the comparison first.")).to_be(true)
	expect(app:has("#chat-move-blocker-conflict")).to_be(false)
	expect(disabled(app, CONFIRM)).to_be(true)
end)

test("move chat: every blocker says what to do, in words of its own", function()
	local said: { [string]: string } = {
		missing = "Claude Code isn't set up on Studio.",
		dirty = "The project on Studio has unsaved changes.",
		conflict = "This chat's work clashes with the project on Studio.",
		children = "Chats this one started are still working.",
		not_yours = "Only the person who started this chat can move it.",
		-- What to do, without "then check again": the one button under them says that.
		offline = "Studio is offline. Open Wavex there.",
	}
	local codes: { [string]: string } = { missing = "agentMissing", dirty = "targetDirty", conflict = "conflict", children = "childChats", not_yours = "notYours", offline = "offline" }
	for plan, words in said do
		local app = dialog(plan)
		local row = `#chat-move-blocker-{codes[plan]}`
		expect(app:has(row)).to_be(true)
		expect(shows(app, row, words)).to_be(true)
		expect(disabled(app, CONFIRM)).to_be(true)
		expect(app:tree("role:dialog")).never.to_contain("chat.move.")
	end
end)

test("move chat: Check again asks the device anew, and a cleared blocker lets the move go", function()
	local app = dialog("dirty")
	expect(calls(app)).to_contain("plan:a3:studio")
	app:command("move.plan.ready")
	expect(app:has('#chat-move-blocker-targetDirty >> role:button "Check again"')).to_be(false)
	app:click("#chat-move-check-again")
	settle(app)
	local _, asked = string.gsub(calls(app), "plan:a3:studio", "")
	expect(asked).to_be(2)
	expect(app:has("#chat-move-blockers")).to_be(false)
	expect(disabled(app, CONFIRM)).to_be(false)
end)

test("move chat: while it looks, it says so and the move waits", function()
	local app = dialog("ready", "slow")
	expect(app:has("#chat-move-planning")).to_be(true)
	expect(shows(app, "#chat-move-planning", "Looking at what goes along to Studio…")).to_be(true)
	expect(disabled(app, CONFIRM)).to_be(true)
end)

test("move chat: when the plan can't be had, it says so and tries again", function()
	local app = dialog("ready", "plan_fails")
	expect(app:has("#chat-move-plan-error")).to_be(true)
	expect(shows(app, "#chat-move-plan-error", "Couldn't work out what")).to_be(true)
	expect(disabled(app, CONFIRM)).to_be(true)
	app:click('#chat-move-plan-error >> role:button "Try again"')
	settle(app)
	expect(app:has("#chat-move-plan-error")).to_be(false)
	expect(app:has("#chat-move-changes")).to_be(true)
	app = dialog("ready", "plan_offline")
	expect(shows(app, "#chat-move-plan-error", "is offline")).to_be(true)
end)

test("move chat: the dialog's device list says why the others can't take it", function()
	local app = dialog()
	app:click('role:dialog >> role:button "Move to"')
	settle(app)
	expect(disabled(app, 'role:menuitem "Travel laptop"')).to_be(true)
	expect(disabled(app, 'role:menuitem "devbox"')).to_be(true)
	expect(app:has('role:menuitem "MacBook Pro"')).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("move chat: moving starts it and closes the dialog; a refused start says nothing here changed", function()
	local app = dialog()
	app:click(CONFIRM)
	settle(app)
	expect(calls(app)).to_contain("start:a3:studio:-")
	expect(app:state("chat_move_open")).to_be(false)
	app = dialog("ready", "start_fails")
	app:click(CONFIRM)
	settle(app)
	expect(app:has(DIALOG)).to_be(true)
	expect(app:text("#chat-move-start-error")).to_contain("Everything here is as it was.")
end)

test("move chat: the palette offers the open chat to each device that can take it", function()
	local app = shell("go")
	app:command("shell.palette")
	settle(app)
	app:fill('role:textbox "Search"', "move chat")
	settle(app)
	expect(app:has('#palette-list >> role:option "Move chat to Studio"')).to_be(true)
	expect(app:has('#palette-list >> role:option "Move chat to Travel laptop"')).to_be(false)
	app:click('#palette-list >> role:option "Move chat to Studio"')
	settle(app)
	expect(app:has(DIALOG)).to_be(true)
	expect(calls(app)).to_contain("plan:a3:studio")
end)

test("move chat: the chat's tab offers it too, and nothing while it already moves", function()
	local app = shell("go")
	app:right_click("#session-tab-a3")
	settle(app)
	expect(app:has('role:menuitem "Move to…"')).to_be(true)
	app:key("Escape")
	settle(app)
	app:command("move.under_way")
	settle(app)
	app:right_click("#session-tab-a3")
	settle(app)
	expect(app:has('role:menuitem "Move to…"')).to_be(false)
	app:key("Escape")
	menu(app)
	expect(app:has('role:menuitem "Move to…"')).to_be(false)
end)
