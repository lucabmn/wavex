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

-- Whole rows, as the engine gives them now ------------------------------------------

local LEVELS = { { value = "low", label = "Low" }, { value = "medium", label = "Medium" }, { value = "high", label = "High" } }

local function row(id: string, label: string, provider: any?, default: boolean?): any
	return { value = `claude-code/{id}`, label = label, harness = "claude-code", provider = provider, efforts = LEVELS, effort = "high", default = default }
end

-- As a hub might give them: its own provider's and others' mixed, and the provider of its own named too.
local ROWS = {
	row("gemini-3-pro", "Gemini 3 Pro", { id = "gemini", name = "Gemini" }),
	row("claude-opus-5-5", "Claude Opus 5.5", { id = "anthropic", name = "Anthropic" }, true),
	row("grok-5", "Grok 5", { id = "xai", name = "xAI" }),
	row("claude-sonnet-5-5", "Claude Sonnet 5.5"),
	row("gemini-3-flash", "Gemini 3 Flash", { id = "gemini", name = "Gemini" }),
}

-- Where a model stands in the open list, top to bottom: its row's y.
local function y(app: any, words: string): number
	local tree = app:tree(`role:option ~"{words}"`)
	local _, top = string.match(tree, '"[^"]*"%s+(%-?[%d%.]+),(%-?[%d%.]+)%s')
	return tonumber(top) or -1
end

test("hub chats: a hub's models are named, its own provider's first, the others' grouped after with their provider", function()
	-- A model the hub doesn't offer: the list opens whole.
	local app = with(true, { rows = ROWS })
	open_panel(app)
	expect(y(app, "Claude Opus 5.5") >= 0).to_be(true)
	expect(y(app, "Claude Opus 5.5") < y(app, "Claude Sonnet 5.5")).to_be(true)
	expect(y(app, "Claude Sonnet 5.5") < y(app, "Gemini 3 Pro")).to_be(true)
	expect(y(app, "Gemini 3 Pro") < y(app, "Gemini 3 Flash")).to_be(true)
	expect(y(app, "Gemini 3 Flash") < y(app, "Grok 5")).to_be(true)
	-- A provider the name doesn't say stands beside it; one it says, and the agent's own, don't.
	expect(app:has('role:option "Grok 5 xAI"')).to_be(true)
	expect(app:has('role:option "Gemini 3 Pro"')).to_be(true)
	expect(app:has('role:option "Claude Opus 5.5"')).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("hub chats: a hub's model has its reasoning levels, as the agent's own do", function()
	local app = with(true, { rows = ROWS })
	app:set_state("chat_model", "claude-code/claude-sonnet-5-5")
	open_panel(app)
	expect(app:tree()).to_contain("Reasoning")
end)

test("hub chats: ids alone from an older engine stand newest first, by provider", function()
	local app = with(true, { ids = { "claude-opus-4-1", "gemini-3-pro", "claude-haiku-5-5", "claude-opus-5-5" } })
	open_panel(app)
	expect(y(app, "claude-haiku-5-5") < y(app, "claude-opus-4-1")).to_be(true)
	expect(y(app, "claude-opus-5-5") < y(app, "claude-opus-4-1")).to_be(true)
	expect(y(app, "claude-opus-4-1") < y(app, "gemini-3-pro")).to_be(true)
end)

test("hub chats: the account row names the hub in use, never hidden as private", function()
	local app = with(true, { rows = ROWS })
	app:set_state("private_text_hidden", true)
	app:set_state("chat_model", "claude-code/claude-opus-5-5")
	open_panel(app)
	expect(app:text("#model-picker-hub")).to_be("CLIProxyAPI · Home hub")
end)

test("hub chats: a model the hub doesn't offer leaves the agent's accounts in reach", function()
	local app = with(true, { rows = ROWS })
	app:set_state("chat_model", "claude-code/opus")
	open_panel(app)
	expect(app:has("#model-picker-account")).to_be(true)
end)

test("hub chats: a hub that can't run chats says why in the picker, and one click goes back to the own account", function()
	local app = with(true, { rows = ROWS })
	app:set_state("chat_fixture_hubs", {
		{ id = "h1", name = "Home hub", url = "http://127.0.0.1:8317", use_for_chats = true, chat_error = "no_client_key", accounts = {} },
	})
	app:set_state("chat_model", "claude-code/claude-opus-5-5")
	open_panel(app)
	app:frames(20)
	expect(calls(app)).to_contain("hubs_list:")
	expect(app:text("#model-picker-hub-problem")).to_contain("The hub has no client key for chats.")
	app:click('#model-picker-hub-problem >> role:button "Use own account"')
	app:frames(20)
	expect(calls(app)).to_contain("switch_on::claude-code:own")
end)

test("hub chats: a hub whose models can't be asked says so too, and a working one says nothing", function()
	local app = with(true, { fail = true })
	open_panel(app)
	app:frames(20)
	expect(app:text("#model-picker-hub-problem")).to_contain("Couldn't reach the hub")
	local fine = with(true, { rows = ROWS })
	fine:set_state("chat_model", "claude-code/claude-opus-5-5")
	open_panel(fine)
	expect(fine:has("#model-picker-hub-problem")).to_be(false)
end)
