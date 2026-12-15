local function start(): any
	local app = mount("agent_catalog_fixture.luau")
	app:resize(1280, 900)
	app:command("agents_page.studio")
	app:command("catalog.open")
	app:frames(30)
	expect(app:error()).to_be_nil()
	return app
end

test("workflow catalog opens real task drafts and preserves the brief on blur", function()
	local app = start()
	app:click("#draft-release")
	app:frames(20)
	expect(app:state("agent_task_title")).to_be("Release check")
	expect(app:state("agent_task_brief")).to_contain("release checklist")
	app:key("Tab")
	app:frames(10)
	expect(app:state("agent_task_open")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("workflow catalog starts with an editable scheduled task on the chosen agent", function()
	local app = start()
	app:click("#schedule-release")
	app:frames(20)
	expect(app:state("agent_routine_agent")).to_be("maya")
	expect(app:state("agent_routine_title")).to_be("Release check")
	expect(app:state("agent_routine_target")).to_be("task")
	expect(app:state("agent_routine_prompt")).to_contain("release checklist")
	expect(app:error()).to_be_nil()
end)

test("workflow catalog switches between account connections, MCP and plugin installation", function()
	local app = start()
	for _, t in { "Apps", "MCP", "Plugins", "Workflows" } do
		app:click(`role:tab "{t}"`)
		app:frames(30)
		expect(app:error()).to_be_nil()
		if t == "Apps" then
			expect(app:tree("#agent-catalog")).to_contain("Outlook")
		elseif t == "MCP" then
			expect(app:tree("#agent-catalog")).to_contain("Netlify")
		elseif t == "Plugins" then
			expect(app:tree("#agent-catalog")).to_contain("Install")
		end
	end
	app:click("#sidebar-switch-chats")
	app:frames(30)
	app:click("#sidebar-switch-agents")
	app:frames(30)
	expect(app:has("#agent-workflows")).to_be(true)
end)
