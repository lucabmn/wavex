-- A chat's goal with a budget (screens/chat/goal): the dialog, the line over the composer in each state, the transcript's continuations; on ui/goal_fixture.luau; every test is named "goal: …".

local LINE = "#chat-goal"
local DIALOG = "#chat-goal-dialog"

local function calls(app: any): string
	return (app:state("goal_calls") or "") :: any
end

local function open(...: string): any
	local app = mount("goal_fixture.luau")
	app:resize(1000, 800)
	app:frames(10)
	for _, c in { ... } do
		app:command(`goal.{c}`)
	end
	app:frames(30)
	return app
end

local function shows(app: any, scope: string, text: string): boolean
	return app:tree(scope):find(text, 1, true) ~= nil
end

local function disabled(app: any, sel: string): boolean
	return app:tree(sel):find("disabled", 1, true) ~= nil
end

test("goal: no line stands while the chat has none, and its goal is watched", function()
	local app = open()
	expect(app:has(LINE)).to_be(false)
	expect(calls(app)).to_contain("goal.watch:c1")
	expect(app:error()).to_be_nil()
end)

test("goal: typing the goal and Enter is enough, with ten turns and no command", function()
	local app = open("open")
	expect(app:has(DIALOG)).to_be(true)
	expect(disabled(app, 'role:dialog >> role:button "Start"')).to_be(true)
	app:type('role:textbox "Goal"', "The docs build without warnings")
	app:frames(10)
	expect(disabled(app, 'role:dialog >> role:button "Start"')).to_be(false)
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain("set:c1:The docs build without warnings:-:10:-:-:0")
	expect(app:state("chat_goal_open")).to_be(false)
	expect(app:has(LINE)).to_be(true)
	expect(app:text("#chat-goal-text")).to_be("The docs build without warnings")
end)

test("goal: a command, more turns, time, cost and helpers go along when given", function()
	local app = open("open")
	app:type('role:textbox "Goal"', "The import tests pass")
	app:type('role:textbox "Done when"', "npm test")
	-- The limits folded under what they are now.
	expect(app:has('#chat-goal-more-toggle >> ~"Limits · 10 turns"')).to_be(true)
	expect(app:has("#chat-goal-more-fields")).to_be(false)
	app:click("#chat-goal-more-toggle")
	-- The dialog grows to hold them before anything in it is at hand again.
	app:frames(40)
	-- Leaving the command's field for the fold sets nothing yet.
	expect(app:state("chat_goal_open")).to_be(true)
	expect(calls(app)).never.to_contain("set:")
	expect(app:has("#chat-goal-more-fields")).to_be(true)
	app:click('#chat-goal-helpers >> role:button "Increase"')
	app:click('#chat-goal-turns >> role:button "Increase"')
	app:frames(10)
	-- Enter in the command's field sets the goal too.
	expect(app:has('#chat-goal-more-toggle >> ~"Limits · 11 turns · 1 helper"')).to_be(true)
	app:click('role:textbox "Done when"')
	app:key("Enter")
	app:frames(30)
	expect(calls(app)).to_contain("set:c1:The import tests pass:npm test:11:-:-:1")
end)

test("goal: a refused goal says nothing changed, and the dialog stays", function()
	local app = open("set_fails", "open")
	app:type('role:textbox "Goal"', "Ship the release notes")
	app:key("Enter")
	app:frames(30)
	expect(app:state("chat_goal_open")).to_be(true)
	expect(app:text("#chat-goal-error")).to_contain("Nothing changed")
end)

test("goal: changing a goal opens it as it is, with Save goal", function()
	local app = open("open_edit")
	expect(app:has('role:dialog >> role:button "Save goal"')).to_be(true)
	expect(app:tree('role:textbox "Goal"')).to_contain("The import tests pass on the sample data")
	expect(app:tree('role:textbox "Done when"')).to_contain("npm test -- import")
end)

test("goal: working says what, how far and offers Pause and End", function()
	local app = open("at.working")
	expect(app:text("#chat-goal-text")).to_be("The import tests pass on the sample data")
	expect(app:text("#chat-goal-state")).to_be("Working · 3 of 10 turns")
	expect(app:has(`{LINE} >> role:button "Pause"`)).to_be(true)
	expect(app:has(`{LINE} >> role:button "End goal"`)).to_be(true)
	app:click(`{LINE} >> role:button "Pause"`)
	app:frames(20)
	expect(calls(app)).to_contain("control:c1:pause:-")
	expect(app:text("#chat-goal-state")).to_be("Paused · 3 of 10 turns")
	expect(app:has(`{LINE} >> role:button "Resume"`)).to_be(true)
	app:click(`{LINE} >> role:button "Resume"`)
	app:frames(20)
	expect(calls(app)).to_contain("control:c1:resume:-")
	expect(app:text("#chat-goal-state")).to_be("Working · 3 of 10 turns")
end)

test("goal: each state reads differently at a glance", function()
	local seen: { [string]: string } = {}
	for state, words in {
		checking = "Checking · 3 of 10 turns",
		paused = "Paused · 3 of 10 turns",
		paused_question = "Paused for your answer · 3 of 10 turns",
		done = "Goal reached",
		blocked = "Stuck · 3 of 10 turns",
		outOfBudget = "Out of turns · 10 of 10 turns",
	} do
		local app = open(`at.{state}`)
		expect(app:text("#chat-goal-state")).to_be(words)
		seen[words] = state
	end
	local n = 0
	for _ in seen do
		n += 1
	end
	expect(n).to_be(6)
end)

test("goal: out of turns offers Add 5 turns, which goes on with fifteen", function()
	local app = open("at.outOfBudget")
	expect(app:has(`{LINE} >> role:button "Pause"`)).to_be(false)
	app:click(`{LINE} >> role:button "Add 5 turns"`)
	app:frames(20)
	expect(calls(app)).to_contain("control:c1:resume:15")
	expect(app:text("#chat-goal-state")).to_be("Working · 10 of 15 turns")
end)

test("goal: stuck says so with the agent's note, and Resume tries again", function()
	local app = open("at.blocked")
	app:click("#chat-goal-unfold")
	app:frames(20)
	expect(shows(app, "#chat-goal-note", "The sample file is missing")).to_be(true)
	expect(app:has(`{LINE} >> role:button "Resume"`)).to_be(true)
end)

test("goal: unfolded, it shows the last check with its end, the note and what's spent", function()
	local app = open("at.working")
	expect(app:has("#chat-goal-details")).to_be(false)
	app:click("#chat-goal-unfold")
	app:frames(20)
	expect(app:has("#chat-goal-details")).to_be(true)
	expect(shows(app, "#chat-goal-check", "Last check failed with exit code 1")).to_be(true)
	expect(app:tree("#chat-goal-tail")).to_contain("2 failed, 31 passed")
	expect(app:text("#chat-goal-spent")).to_be("14 minutes so far")
	app:command("goal.at.helpers")
	app:frames(20)
	expect(app:text("#chat-goal-spent")).to_be("20 minutes so far · $1.25 · 2 helpers working")
end)

test("goal: End goal pauses it at once and leaves, with Undo for a moment; Undo resumes it", function()
	local app = open("at.working")
	app:click(`{LINE} >> role:button "End goal"`)
	app:frames(30)
	expect(calls(app)).to_contain("control:c1:pause:-")
	expect(calls(app):find("control:c1:clear", 1, true)).to_be(nil)
	expect(app:has(LINE)).to_be(false)
	expect(app:has(`"Goal ended"`)).to_be(true)
	app:click(`role:button "Undo"`)
	app:frames(30)
	expect(calls(app)).to_contain("control:c1:resume:-")
	expect(app:has(LINE)).to_be(true)
	expect(app:text("#chat-goal-state")).to_be("Working · 3 of 10 turns")
	expect(app:error()).to_be_nil()
end)

test("goal: an ended goal is cleared once its Undo has passed", function()
	local app = open("at.working")
	app:click(`{LINE} >> role:button "End goal"`)
	app:frames(10)
	expect(app:wait("#chat-goal-never", { timeout_ms = 6000 })).to_be(false)
	app:frames(10)
	expect(calls(app)).to_contain("control:c1:clear:-")
	expect(calls(app):find("control:c1:resume", 1, true)).to_be(nil)
	expect(app:has(LINE)).to_be(false)
end)

test("goal: a paused goal ended and undone stays paused", function()
	local app = open("at.paused")
	app:click(`{LINE} >> role:button "End goal"`)
	app:frames(20)
	expect(app:has(LINE)).to_be(false)
	app:click(`role:button "Undo"`)
	app:frames(20)
	expect(calls(app):find("control:c1:resume", 1, true)).to_be(nil)
	expect(app:text("#chat-goal-state")).to_be("Paused · 3 of 10 turns")
end)

test("goal: reached shows the passed check, and Dismiss clears it", function()
	local app = open("at.done")
	expect(app:has(`{LINE} >> role:button "Dismiss"`)).to_be(true)
	app:click("#chat-goal-unfold")
	app:frames(20)
	expect(shows(app, "#chat-goal-check", "Last check passed: npm test -- import")).to_be(true)
	expect(app:has("#chat-goal-tail")).to_be(false)
	app:click(`{LINE} >> role:button "Dismiss"`)
	app:frames(30)
	expect(calls(app)).to_contain("control:c1:clear:-")
	expect(app:has(LINE)).to_be(false)
end)

test("goal: with the limit card over it too, the line stays one row", function()
	local app = open("at.working", "crowded")
	app:click("#chat-goal-unfold")
	app:frames(20)
	expect(app:has("#chat-goal-details")).to_be(false)
	expect(app:has("#fixture-limit-card")).to_be(true)
end)

test("goal: a long goal keeps to one row, narrow too", function()
	local app = open("long")
	app:resize(760, 700)
	app:frames(20)
	local row = app:tree("#chat-goal-row")
	expect(row).to_contain("Working · 3 of 20 turns")
	expect(app:has(`{LINE} >> role:button "Pause"`)).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("goal: the plus menu and the palette offer it, and nothing where the device has no goals", function()
	local app = open("entries")
	expect(app:state("goal_entries")).to_be("Set a goal…|Set a goal for this chat")
	app:command("goal.at.working")
	app:command("goal.entries")
	app:frames(10)
	expect(app:state("goal_entries")).to_be("Change the goal…|Set a goal for this chat")
	app = open("old", "entries")
	expect(app:state("goal_entries")).to_be("")
	expect(app:has(LINE)).to_be(false)
end)

test("goal: the engine's own turns are narrow lines in the transcript, not messages of the person", function()
	local app = open()
	expect(app:has("#chat-goal-went-on-goal:2")).to_be(true)
	expect(app:tree("#chat-goal-went-on-goal:2")).to_contain("Went on toward the goal, turn 2 of 10")
	expect(app:tree("#chat-goal-went-on-goal:3")).to_contain("Went on toward the goal, turn 3 of 10")
end)
