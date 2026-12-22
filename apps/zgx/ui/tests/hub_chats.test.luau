-- Chats through a CLIProxyAPI hub, in the model picker: the hub's account among the agent's own, and, while it is in use, the hub's models in place of the agent's. On ui/chat_fixture.luau, with what the engine and the hub say set as states; every test is named "hub chats: …".

local EFFORT = { { value = "low", label = "Low" }, { value = "high", label = "High" } }

local CATALOG = {
	state = "ready",
	complete = true,
	harnesses = { { id = "claude-code", label = "Claude", mark = "claude" }, { id = "codex", label = "Codex", mark = "openai" } },
	models = {
		{ value = "claude-code/opus", label = "Opus", harness = "claude-code", efforts = EFFORT, effort = "high" },
		{ value = "codex/gpt", label = "GPT", harness = "codex" },
	},
}

local HUB = "hub-claude-code-h1"

local function accounts(on_hub: boolean): any
	return {
		["claude-code"] = {
			{ id = "own", email = "ada@claude.test", plan = "Max", active = not on_hub, can_switch = true, windows = {} },
			{ id = HUB, email = "CLIProxyAPI · Home hub", plan = "", active = on_hub, can_switch = true, windows = {} },
		},
	}
end

local function calls(app: any): string
	return app:state("calls") or ""
end

local function asked_hub(app: any): boolean
	return string.find(calls(app), "hub_models:", 1, true) ~= nil
end

local function with(on_hub: boolean, hub: any?): any
	local app = mount("chat_fixture.luau")
	app:resize(900, 700)
	app:frames(30)
	app:set_state("private_text_hidden", false)
	app:set_state("chat.catalog", CATALOG)
	app:set_state("agents.on_device", { [""] = accounts(on_hub) })
	app:set_state("chat_fixture_hub_models", hub or { ids = { "hub-model-a", "hub-model-b" } })
	app:set_state("chat_model", "claude-code/opus")
	app:frames(10)
	return app
end

local function open_panel(app: any)
	app:click('role:button "Model"')
	app:frames(30)
end

local function close_panel(app: any)
	app:key("Escape")
	app:frames(20)
	app:key("Escape")
	app:frames(30)
end

test("hub chats: on a hub account the picker asks the hub and lists its models by their ids", function()
	local app = with(true)
	open_panel(app)
	expect(string.find(calls(app), `hub_models:claude-code:{HUB}`, 1, true)).never.to_be_nil()
	local tree = app:tree()
	expect(tree).to_contain("hub-model-a")
	expect(tree).to_contain("hub-model-b")
	expect(app:error()).to_be_nil()
end)

test("hub chats: off a hub account nothing is asked of a hub and the agent's own models stay", function()
	local app = with(false)
	open_panel(app)
	expect(asked_hub(app)).to_be(false)
	expect(string.find(app:tree(), "hub-model-a", 1, true)).to_be_nil()
end)

test("hub chats: a failed ask keeps the list the hub gave before", function()
	local app = with(true)
	open_panel(app)
	expect(app:tree()).to_contain("hub-model-a")
	close_panel(app)
	app:set_state("chat_fixture_hub_models", { fail = true })
	open_panel(app)
	app:frames(10)
	expect(app:tree()).to_contain("hub-model-a")
	expect(app:error()).to_be_nil()
end)

test("hub chats: while the hub is asked the picker says so lightly", function()
	local app = with(true, { hold = true })
	open_panel(app)
	expect(app:state("chat_hub_models")[`|claude-code|{HUB}`].loading).to_be(true)
	expect(app:tree()).to_contain("Loading the hub's models…")
end)

test("hub chats: the hub's account stands among the agent's accounts, marked as a hub's", function()
	local app = with(false)
	open_panel(app)
	app:click("#model-picker-account")
	app:frames(30)
	local tree = app:tree()
	expect(tree).to_contain("CLIProxyAPI · Home hub")
	expect(tree).to_contain("Hub")
	expect(tree).to_contain("ada@claude.test")
end)
