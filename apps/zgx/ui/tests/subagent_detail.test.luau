-- A chat's subagents, managed from the chat that started them: the dock's Subagents tray unfolds a row into screens/chat/subagents (subagent_detail_fixture.luau).

local function open_tray(app: any)
	app:resize(720, 760)
	app:frames(10)
end

test("unfolded subagent: a running child chat unfolds into its latest words and takes a follow-up", function()
	local app = mount("subagent_detail_fixture.luau")
	open_tray(app)
	app:set_state("test_subagent_children", {
		{ id = "k1", title = "scan repo", status = "working", preview = "Reading src/main.rs", child_kind = "subagent" },
	})
	app:set_state("test_subagent_nested", {
		k1 = {
			{ id = "g1", child_kind = "subagent", status = "working" },
			{ id = "g2", child_kind = "subagent", status = "done" },
		},
	})
	app:set_state("test_subagent_tasks", {
		{ id = "chat:k1", kind = "agent", name = "scan repo", since = os.time() - 30, stops = true },
	})
	app:set_state("test_subagent_tray", "agents")
	app:frames(30)
	expect(app:has('role:button "Show details of scan repo"')).to_be(true)
	expect(app:has('~"Reading src/main.rs"')).to_be(false)
	app:click('role:button "Show details of scan repo"')
	app:frames(30)
	expect(app:has('role:button "Hide details of scan repo"')).to_be(true)
	expect(app:has('~"Latest"')).to_be(true)
	expect(app:has('~"Reading src/main.rs"')).to_be(true)
	expect(app:has('~"2 subagents of its own · 1 running"')).to_be(true)
	-- Nothing failed, so nothing to try again; the row keeps its own Stop.
	expect(app:has('role:button "Try scan repo again"')).to_be(false)
	app:type('role:textbox "Follow up with scan repo"', "also check the tests")
	-- Keep the expanded row and the focused draft when only the preview changes.
	app:set_state("test_subagent_children", {
		{ id = "k1", title = "scan repo", status = "working", preview = "Checking Cargo.toml", child_kind = "subagent" },
	})
	app:frames(10)
	expect(app:has('~"Reading src/main.rs"')).to_be(false)
	expect(app:has('~"Checking Cargo.toml"')).to_be(true)
	app:key("Enter")
	app:frames(10)
	expect(app:state("calls")).to_contain("send:k1:also check the tests")
	expect(app:has('~"also check the tests"')).to_be(false)
	app:click('role:button "Open scan repo\'s chat"')
	app:frames(5)
	expect(app:state("calls")).to_contain("open:chat:k1")
	app:click('role:button "Stop scan repo"')
	app:frames(5)
	expect(app:state("calls")).to_contain("stop:chat:k1")
	app:click('role:button "Hide details of scan repo"')
	app:frames(30)
	expect(app:has('~"Checking Cargo.toml"')).to_be(false)
	expect(app:error()).to_be(nil)
end)

test("unfolded subagent: a failed child chat shows where it stopped and is tried again from the row", function()
	local app = mount("subagent_detail_fixture.luau")
	open_tray(app)
	app:set_state("test_subagent_children", {
		{ id = "k2", title = "fix build", status = "failed", preview = "error: linker failed", child_kind = "subagent" },
	})
	app:set_state("test_subagent_tasks", {
		{ id = "chat:k2", kind = "agent", name = "fix build", ended = "failed", failed = true },
	})
	app:set_state("test_subagent_tray", "agents")
	app:frames(30)
	app:click('role:button "Show details of fix build"')
	app:frames(30)
	expect(app:has('~"Where it stopped"')).to_be(true)
	expect(app:has('~"error: linker failed"')).to_be(true)
	app:click('role:button "Try fix build again"')
	app:frames(10)
	expect(app:state("calls")).to_contain("retry:k2")
	app:click('role:button "Copy what fix build said"')
	app:frames(10)
	expect(app:state("calls")).to_contain("copy:error: linker failed")
	-- A follow-up still goes to a failed chat: it is a chat of its own.
	expect(app:has('role:textbox "Follow up with fix build"')).to_be(true)
	expect(app:error()).to_be(nil)
end)

test("unfolded subagent: a harness subagent's result is its tool's output, and nothing is sent to it", function()
	local app = mount("subagent_detail_fixture.luau")
	open_tray(app)
	app:set_state("test_subagent_natives", { { ref = "r1", title = "explore", status = "done" } })
	app:set_state("test_subagent_messages", {
		{ started = 1, tools = { { id = "t0", output = "not this one" } } },
		{ started = 2, blocks = { { tools = { { id = "t1", subagent = { ref = "r1" }, output = "Found 3 call sites" } } } } },
	})
	app:set_state("test_subagent_tasks", { { id = "r1", kind = "agent", name = "explore", ended = "done" } })
	app:set_state("test_subagent_tray", "agents")
	app:frames(30)
	app:click('role:button "Show details of explore"')
	app:frames(30)
	expect(app:has('~"Result"')).to_be(true)
	expect(app:has('~"Found 3 call sites"')).to_be(true)
	expect(app:has('role:textbox "Follow up with explore"')).to_be(false)
	expect(app:has('role:button "Try explore again"')).to_be(false)
	app:click('role:button "Open explore\'s chat"')
	app:frames(5)
	expect(app:state("calls")).to_contain("open:r1")
	expect(app:error()).to_be(nil)
end)

test("unfolded subagent: a follow-up that doesn't go through keeps its words", function()
	local app = mount("subagent_detail_fixture.luau")
	open_tray(app)
	app:set_state("test_subagent_refuse", true)
	app:set_state("test_subagent_children", {
		{ id = "k3", title = "write docs", status = "done", preview = "Docs written", child_kind = "subagent" },
	})
	app:set_state("test_subagent_tasks", { { id = "chat:k3", kind = "agent", name = "write docs", ended = "done" } })
	app:set_state("test_subagent_tray", "agents")
	app:frames(30)
	app:click('role:button "Show details of write docs"')
	app:frames(30)
	expect(app:has('~"Result"')).to_be(true)
	app:type('role:textbox "Follow up with write docs"', "add an example")
	app:key("Enter")
	app:frames(10)
	expect(app:state("calls")).to_contain("send:k3:add an example")
	expect(app:has('~"Couldn\'t send that to the subagent"')).to_be(true)
	expect(app:has('role:textbox "Follow up with write docs"')).to_be(true)
	expect(app:has('~"add an example"')).to_be(true)
	expect(app:error()).to_be(nil)
end)
