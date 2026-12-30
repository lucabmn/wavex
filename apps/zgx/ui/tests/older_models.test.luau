-- Models a newer one has replaced stay out of the pickers until asked for (ds/older_models), and a new chat moves on with the model its agent recommends (screens/chat/composer).

local EFFORTS = { { value = "low", label = "Low" }, { value = "high", label = "High" } }

local function model(id: string, label: string, more: { [string]: any }?): any
	local m: { [string]: any } = { value = `claude-code/{id}`, label = label, harness = "claude-code", efforts = EFFORTS, effort = "high" }
	for k, v in more or {} do
		m[k] = v
	end
	return m
end

local function catalog(models: { any }): any
	return {
		state = "ready",
		complete = true,
		harnesses = {
			{ id = "claude-code", label = "Claude", mark = "claude" },
			{ id = "codex", label = "Codex", mark = "openai" },
		},
		models = models,
	}
end

local CATALOG = catalog({
	model("opus-6", "Opus 6", { default = true }),
	model("opus-5", "Opus 5", { old = true }),
	model("opus-4", "Opus 4", { old = true }),
	model("sonnet-6", "Sonnet 6"),
	model("sonnet-5", "Sonnet 5", { old = true }),
	{ value = "codex/astra", label = "Astra", harness = "codex" },
})

local function settle(app: any)
	app:frames(30)
end

local function start(chosen: string?): any
	local app = mount("chat_fixture.luau")
	app:resize(900, 760)
	app:command("go_new")
	settle(app)
	app:set_state("chat.catalog", CATALOG)
	app:set_state("chat_model", chosen or "claude-code/opus-6")
	settle(app)
	return app
end

local function open(app: any)
	app:click('role:button "Model"')
	settle(app)
	app:click(".folded")
	settle(app)
end

local function listed(app: any): string
	local out: { string } = {}
	for _, name in { "Opus 6", "Opus 5", "Opus 4", "Sonnet 6", "Sonnet 5", "Astra" } do
		if app:has(`role:option "{name}"`) then
			table.insert(out, name)
		end
	end
	return table.concat(out, ", ")
end

test("older models: they stay out of the list until asked for, and go again", function()
	local app = start()
	open(app)
	expect(listed(app)).to_be("Opus 6, Sonnet 6")
	app:click('"Show older models"')
	settle(app)
	expect(listed(app)).to_be("Opus 6, Opus 5, Opus 4, Sonnet 6, Sonnet 5")
	expect(app:has('"Show older models"')).to_be(false)
	app:click('"Hide older models"')
	settle(app)
	expect(listed(app)).to_be("Opus 6, Sonnet 6")
	expect(app:error()).to_be_nil()
end)

test("older models: once shown they stay shown, for that agent, after a relaunch", function()
	local app = start()
	open(app)
	app:click('"Show older models"')
	settle(app)
	app = start()
	open(app)
	expect(listed(app)).to_be("Opus 6, Opus 5, Opus 4, Sonnet 6, Sonnet 5")
	expect(app:state("model_older_shown")).to_equal({ ["claude-code"] = true })
end)

test("older models: an agent without any has no row for them", function()
	local app = start()
	open(app)
	app:click('role:tab "Codex"')
	settle(app)
	expect(listed(app)).to_be("Astra")
	expect(app:has('"Show older models"')).to_be(false)
end)

test("older models: the chosen one and starred ones stay in the list", function()
	local app = start("claude-code/opus-5")
	app:set_state("model_favorites", { ["claude-code/sonnet-5"] = true })
	open(app)
	expect(listed(app)).to_be("Opus 6, Opus 5, Sonnet 6, Sonnet 5")
	app:click('role:tab "Starred"')
	settle(app)
	expect(listed(app)).to_be("Sonnet 5")
	expect(app:has('"Show older models"')).to_be(false)
end)

test("older models: a search finds them by name", function()
	local app = start()
	open(app)
	app:type('role:textbox "Search"', "opus")
	settle(app)
	expect(listed(app)).to_be("Opus 6, Opus 5, Opus 4")
end)

test("older models: the row folds away with the rest until the list opens", function()
	local app = start()
	app:click('role:button "Model"')
	settle(app)
	expect(app:tree()).never.to_contain("Hide older models")
	app:click(".folded")
	settle(app)
	app:click('"Show older models"')
	settle(app)
	app:click('role:option "Opus 4"')
	settle(app)
	expect(app:state("chat_model")).to_be("claude-code/opus-4")
end)

local function fresh(): any
	local app = mount("chat_fixture.luau")
	app:resize(900, 760)
	app:command("go_new")
	settle(app)
	app:set_state("chat_model", nil)
	app:set_state("chat.catalog", catalog({ model("opus-5", "Opus 5", { default = true }), model("sonnet-5", "Sonnet 5") }))
	settle(app)
	expect(app:state("chat_model")).to_be("claude-code/opus-5")
	return app
end

test("older models: a new chat nobody chose a model for moves on with the agent's default", function()
	local app = fresh()
	app:set_state("chat.catalog", CATALOG)
	settle(app)
	expect(app:state("chat_model")).to_be("claude-code/opus-6")
	expect(app:state("chat_effort")).to_be("high")
end)

test("older models: it moves on after a relaunch too", function()
	fresh()
	local app = mount("chat_fixture.luau")
	app:resize(900, 760)
	app:set_state("chat.catalog", CATALOG)
	app:command("go_new")
	settle(app)
	expect(app:state("chat_model")).to_be("claude-code/opus-6")
end)

test("older models: a model the person chose stays when a newer one comes", function()
	local app = fresh()
	app:set_state("chat_model", "claude-code/sonnet-5")
	settle(app)
	app:set_state("chat.catalog", CATALOG)
	settle(app)
	expect(app:state("chat_model")).to_be("claude-code/sonnet-5")
	app:set_state("chat_model", "claude-code/opus-5")
	settle(app)
	app:set_state("chat.catalog", catalog({ model("opus-7", "Opus 7", { default = true }), model("opus-5", "Opus 5", { old = true }) }))
	settle(app)
	expect(app:state("chat_model")).to_be("claude-code/opus-5")
end)

test("older models: a chat already begun keeps its model", function()
	local app = fresh()
	app:command("go_s1")
	settle(app)
	local before = app:state("chat_model")
	app:set_state("chat.catalog", CATALOG)
	settle(app)
	expect(app:state("chat_model")).to_be(before)
end)
