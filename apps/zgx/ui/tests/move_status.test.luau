-- A chat while it moves to another device (screens/chat/move): the line above the composer, the held composer, the end of a move; on ui/move_status_fixture.luau with ui/move_chat_stub.luau; every test is named "move chat: …".

local STATUS = "#chat-move-status"
local DRAFT = "Then run the slow tests too"

local function calls(app: any): string
	return (app:state("move_calls") or "") :: any
end

local function open(...: string): any
	local app = mount("move_status_fixture.luau")
	app:resize(1000, 760)
	app:frames(10)
	for _, c in { ... } do
		app:command(`move.{c}`)
	end
	app:frames(20)
	return app
end

local function held(app: any): boolean
	-- With a draft typed, only a held composer won't send.
	return app:tree('role:button "Send message"'):find("disabled", 1, true) ~= nil
end

test("move chat: nothing stands above the composer while the chat stays, and its move is watched", function()
	local app = open()
	expect(app:has(STATUS)).to_be(false)
	expect(app:has("#chat-move-moved")).to_be(false)
	expect(calls(app)).to_contain("move.watch:a3:")
	expect(held(app)).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("move chat: while it moves, a calm line says how far with Cancel, and the composer waits with its draft", function()
	local app = open("at.preparing")
	expect(app:text("#chat-move-words")).to_be("Getting ready to move to Studio…")
	expect(app:has(`{STATUS} >> role:button "Cancel"`)).to_be(true)
	expect(held(app)).to_be(true)
	expect(app:tree()).to_contain(DRAFT)
	app:command("move.at.sending")
	app:frames(20)
	expect(app:text("#chat-move-words")).to_be("Moving to Studio · 18.0 MB of 40.0 MB")
	expect(app:tree(STATUS)).to_contain("Move progress")
	app:command("move.at.applying")
	app:frames(20)
	expect(app:text("#chat-move-words")).to_be("Setting the chat up on Studio…")
	expect(held(app)).to_be(true)
end)

test("move chat: Cancel stops it, says nothing here changed, and the composer is free again", function()
	local app = open("at.sending")
	app:click(`{STATUS} >> role:button "Cancel"`)
	app:frames(20)
	expect(calls(app)).to_contain("cancel:a3")
	expect(app:text("#chat-move-words")).to_be("The move to Studio was cancelled.")
	expect(app:text("#chat-move-detail")).to_be("Everything here is as it was.")
	expect(app:has(`{STATUS} >> role:button "Try again"`)).to_be(false)
	expect(held(app)).to_be(false)
	expect(app:tree()).to_contain(DRAFT)
end)

test("move chat: a failed move says so plainly, that all here is unchanged, and offers Try again", function()
	local app = open("at.failed")
	expect(app:text("#chat-move-words")).to_be("Couldn't move the chat to Studio.")
	expect(app:text("#chat-move-detail")).to_be("Everything here is as it was.")
	expect(held(app)).to_be(false)
	app:click(`{STATUS} >> role:button "Try again"`)
	app:frames(30)
	expect(calls(app)).to_contain("plan:a3:studio")
	expect(app:has("#chat-move-dialog")).to_be(true)
end)

test("move chat: the device's own words of a failure come first", function()
	local app = open("failed_detail")
	expect(app:text("#chat-move-detail")).to_be("Studio has no room left for the project. Everything here is as it was.")
end)

test("move chat: a failure's reasons say what to do instead of the device's raw words", function()
	local app = open("failed_reasons")
	expect(app:text("#chat-move-detail")).to_be("Studio has no room left for the project. Free some space there, then check again. Everything here is as it was.")
end)

test("move chat: a failed move put away stays away", function()
	local app = open("at.failed")
	app:click(`{STATUS} >> role:button "Dismiss"`)
	app:frames(30)
	expect(app:has(STATUS)).to_be(false)
	expect(app:error()).to_be_nil()
end)

test("move chat: once moved, the line goes and the transcript says Moved to Studio", function()
	local app = open("at.sending", "at.done")
	app:frames(20)
	expect(app:has(STATUS)).to_be(false)
	expect(app:tree("#chat-move-moved")).to_contain("Moved to Studio")
	expect(held(app)).to_be(false)
	expect(app:tree()).to_contain(DRAFT)
end)

test("move chat: the line keeps its room on the composer's width when narrow", function()
	local app = open("at.failed")
	app:resize(760, 700)
	app:frames(20)
	expect(app:has(`{STATUS} >> role:button "Try again"`)).to_be(true)
	expect(app:tree()).to_contain("Couldn't move the chat to Studio.")
end)

test("move chat: the transcript says Moved to Studio and Went on with Home where the engine noted them, and keeps the agent switch as it was", function()
	local app = mount("seams_fixture.luau")
	app:resize(1000, 900)
	app:frames(30)
	expect(app:tree("#chat-move-moved")).to_contain("Moved to Studio")
	expect(app:has("#chat-limit-seam-limit:7f2")).to_be(true)
	expect(app:tree("#chat-limit-seam-limit:7f2")).to_contain("Went on with Home: Work is at its limit.")
	local all = app:tree()
	expect(all).to_contain("Claude Code")
	expect(all).to_contain("Codex")
	-- Neither of the two reads as a change of agent.
	expect(all).never.to_contain("MacBook Pro")
	expect(app:error()).to_be_nil()
end)
