local function start(): any
	local app = mount("agent_catalog_fixture.luau")
	app:resize(1280, 900)
	app:command("agents_page.studio")
	app:command("catalog.open")
	app:frames(30)
	expect(app:error()).to_be_nil()
	return app
end

test("workflow catalog manages the selected agent from the full workspace", function()
	local app = start()
	app:click('#agent-tools-summary-maya >> role:button "Manage"')
	app:frames(30)
	expect(app:has('role:dialog "What Maya can use"')).to_be(true)
	expect(app:tree("#agent-tools-dialog")).to_contain("Outlook")
	app:key("Escape")
	app:frames(30)
	expect(app:state("agent_tools_open")).to_be(false)
	expect(app:has("#agent-catalog")).to_be(true)
	expect(app:error()).to_be_nil()
end)

test("workflow catalog access also opens from a profile and the main Settings navigation", function()
	local app = start()
	app:command("agents_page.nav_profile")
	app:frames(30)
	expect(app:tree("#agent-tools")).to_contain("Outlook")
	app:command("shell.settings")
	app:frames(30)
	app:click('#settings-nav >> role:tab "Agent access"')
	app:frames(30)
	app:click('#settings-page >> role:button "Theo"')
	app:frames(30)
	expect(app:has('role:dialog "What Theo can use"')).to_be(true)
	expect(app:tree("#agent-tools-dialog")).to_contain("Outlook")
	expect(app:error()).to_be_nil()
end)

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

test("boxes: an agent's computer says whether it can have one, before the agent is made", function()
	local app = mount("agent_catalog_fixture.luau")
	app:resize(1240, 900)
	app:command("agents_page.studio")
	app:command("agents_page.nav_page_devices")
	for command, words in {
		no_sandboxes_here = "No Boxes here. Turn on virtualization",
		first_box_here = "The first one takes about five minutes.",
		preparing_boxes_here = "Getting ready for Boxes…",
		sandboxes_here = "Can run agents in a Box",
	} do
		app:command(`agents_page.{command}`)
		app:frames(30)
		expect(app:has(`#box-status-mac >> ~"{words}"`) or app:text("#box-status-mac"):find(words, 1, true) ~= nil).to_be(true)
	end
	expect(app:error()).to_be_nil()
end)
