-- "Try on several models" for a new chat (screens/chat/compare_pick), on ui/compare_pick_fixture.luau with ui/compare_stub.luau; every test is named "compare: …".

local ROW = "#compare-pick-row"
local CHIP = "#compare-chip"
local SEND = 'role:button "Send message"'

local function calls(app: any): string
	return (app:state("compare_calls") or "") :: any
end

local function open(...: string): any
	local app = mount("compare_pick_fixture.luau")
	app:resize(1000, 760)
	app:frames(10)
	for _, c in { ... } do
		app:command(`pick.{c}`)
	end
	app:frames(20)
	return app
end

local function disabled(app: any, sel: string): boolean
	return app:tree(sel):find("disabled", 1, true) ~= nil
end

local function dialog(app: any)
	app:command("pick.models")
	app:frames(20)
	app:click(ROW)
	app:frames(30)
end

test("compare: a new chat's model picker offers Try on several models where the device compares", function()
	local app = open("models")
	expect(app:has(ROW)).to_be(true)
	expect(app:tree(ROW)).to_contain("Try on several models")
	expect(app:error()).to_be_nil()
end)

test("compare: where the device's Wavex doesn't compare, nothing of it shows", function()
	local app = open("old", "models")
	expect(app:has(ROW)).to_be(false)
	app:command("pick.three")
	app:frames(20)
	expect(app:has(CHIP)).to_be(false)
end)

test("compare: the dialog starts from the composer's model and says each works in its own copy", function()
	local app = open()
	dialog(app)
	expect(app:has("#compare-pick-dialog")).to_be(true)
	expect(app:tree("role:dialog")).to_contain("its own copy of the project")
	expect(app:text("#compare-pick-count")).to_be("1 of 4 picked")
	expect(app:has('role:dialog >> role:button "Pick at least 2"')).to_be(true)
	expect(disabled(app, 'role:dialog >> role:button "Pick at least 2"')).to_be(true)
	app:click('role:checkbox "GPT 6.3"')
	app:frames(20)
	expect(app:text("#compare-pick-count")).to_be("2 of 4 picked")
	expect(disabled(app, 'role:dialog >> role:button "Use 2 models"')).to_be(false)
end)

test("compare: no more than four can be ticked", function()
	local app = open()
	dialog(app)
	for _, m in { "GPT 6.3", "GPT 6.3 mini", "Composer 2" } do
		app:click(`role:checkbox "{m}"`)
		app:frames(15)
	end
	expect(app:text("#compare-pick-count")).to_be("4 picked, as many as one comparison takes")
	expect(disabled(app, 'role:checkbox "Claude Sonnet 5.6"')).to_be(true)
	app:click('role:checkbox "Claude Sonnet 5.6"')
	app:frames(15)
	expect(app:text("#compare-pick-count")).to_be("4 picked, as many as one comparison takes")
	app:click('role:dialog >> role:button "Use 4 models"')
	app:frames(30)
	expect(app:text("#compare-chip-words")).to_be("On Claude Opus 5.5, GPT 6.3, GPT 6.3 mini, Composer 2")
end)

test("compare: with several ticked, a line over the composer names them, and Back to one model undoes it", function()
	local app = open("three")
	expect(app:has(CHIP)).to_be(true)
	expect(app:text("#compare-chip-words")).to_be("On Claude Opus 5.5, GPT 6.3, Composer 2")
	-- One line: that each works in its own copy is in the tooltip.
	expect(app:has("#compare-chip-note")).to_be(false)
	app:hover("#compare-chip-words")
	expect(app:wait('"Each works in its own copy of the project."', { timeout_ms = 5000 })).to_be(true)
	app:click(`{CHIP} >> role:button "Back to one model"`)
	app:frames(30)
	expect(app:has(CHIP)).to_be(false)
end)

test("compare: sending starts one comparison with every model ticked, and opens it", function()
	local app = open("three")
	app:click(SEND)
	app:frames(30)
	expect(calls(app)).to_contain("start:atlas:claude-code/opus+codex/gpt-6+cursor/composer:Make the date helpers pass the slow suite")
	expect(app:state("pick_fixture_opened")).to_be("cmp1")
	expect(app:state("pick_fixture_sent")).to_be("")
	expect(app:has(CHIP)).to_be(false)
end)

test("compare: the comparison starts with the composer's access", function()
	local app = open("three")
	app:click(SEND)
	app:frames(30)
	expect(calls(app)).to_contain("access:edits")
end)

test("compare: with several ticked, the model button says how many, and its one model again after", function()
	local app = open()
	expect(app:tree('role:button "Model"')).to_contain("Claude Opus 5.5")
	expect(app:has('role:button "Model" >> role:img')).to_be(true)
	app:command("pick.three")
	app:frames(20)
	local tree = app:tree('role:button "Model"')
	expect(tree).to_contain("3 models")
	expect(tree).never.to_contain("Claude Opus 5.5")
	-- No one provider's mark beside words that name three.
	expect(app:has('role:button "Model" >> role:img')).to_be(false)
	app:click(`{CHIP} >> role:button "Back to one model"`)
	app:frames(30)
	expect(app:tree('role:button "Model"')).to_contain("Claude Opus 5.5")
end)

test("compare: a start refused says nothing was sent, and keeps the models ticked", function()
	local app = open("three", "start_fails")
	app:click(SEND)
	app:frames(30)
	expect(app:text("#compare-chip-note")).to_contain("nothing was sent")
	expect(app:has(CHIP)).to_be(true)
	expect(app:state("pick_fixture_opened")).to_be("")
end)

test("compare: with one model, the composer sends as always", function()
	local app = open()
	app:click(SEND)
	app:frames(30)
	expect(app:state("pick_fixture_sent")).to_be("Make the date helpers pass the slow suite")
	expect(calls(app)).never.to_contain("start:")
end)
