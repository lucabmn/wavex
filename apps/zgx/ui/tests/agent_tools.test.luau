-- What an agent can use (screens/agents/tools), on its profile, in its line for the overview and in Settings → Agent access (agent_tools_fixture.luau).

local function open(page: string?): any
	local app = mount("agent_tools_fixture.luau")
	app:resize(1100, 2200)
	app:command("agents_page.configured")
	app:command("tools.setup")
	app:command(page or "tools.profile_scout")
	app:frames(30)
	expect(app:error()).to_be_nil()
	return app
end

local function row(section: string, name: string): string
	return `#agent-tools-{section} >> "{name}"`
end

test("Agent tools: the profile shows every kind of thing an agent can use", function()
	local app = open()
	for _, section in { "apps", "servers", "skills", "plugins" } do
		expect(app:has(`#agent-tools-{section}`)).to_be(true)
	end
end)

test("Agent tools: each app says whether the agent can work there and what is missing", function()
	local app = open()
	-- Allowed and connected.
	expect(app:has(`#agent-tools-apps >> "Connected. It can work here."`)).to_be(true)
	-- Connected but not allowed: nothing is allowed for the person.
	expect(app:has(`#agent-tools-apps >> "Connected, but it isn't allowed to work here."`)).to_be(true)
	-- Neither: Gmail's connection broke, Slack was never made; each has its way to Integrations.
	expect(app:count(`#agent-tools-apps >> "Not connected, and not allowed."`)).to_be(2)
	expect(app:has(`#agent-tools-apps >> role:button "Connect again"`)).to_be(true)
	expect(app:has(`#agent-tools-apps >> role:button "Connect"`)).to_be(true)
	expect(app:text("#agent-tools-apps")).never.to_contain("Allowed, but")
end)

test("Agent tools: allowing an app saves its list and nothing else", function()
	local app = open()
	app:click(`#agent-tools-apps >> role:switch "Outlook"`)
	app:frames(10)
	expect(app:state("tools_saved")).to_be("scout:allowedIntegrations=sharepoint,outlook")
	-- Taking one away saves the list without it.
	app:click(`#agent-tools-apps >> role:switch "SharePoint"`)
	app:frames(10)
	expect(app:state("tools_saved")).to_contain("scout:allowedIntegrations=outlook")
	expect(app:state("tools_saved")).never.to_contain("allowedServers")
end)

test("Agent tools: an app allowed before it works says why, and leads to Integrations", function()
	local app = open()
	app:click(`#agent-tools-apps >> role:switch "Gmail"`)
	app:frames(10)
	expect(app:has(`#agent-tools-apps >> "Allowed, but the connection stopped working: connect it again."`)).to_be(true)
	app:click(`#agent-tools-apps >> role:button "Connect again"`)
	app:frames(10)
	expect(app:text("#fixture-route")).to_be("route:settings:integrations")
end)

test("Agent tools: a save the registry refuses puts back what was shown", function()
	local app = open()
	app:command("tools.fail_saves")
	app:click(`#agent-tools-apps >> role:switch "Outlook"`)
	app:frames(20)
	expect(app:state("tools_saved")).to_be("scout:allowedIntegrations=sharepoint,outlook")
	expect(app:count(`#agent-tools-apps >> "Connected. It can work here."`)).to_be(1)
	expect(app:has(`#agent-tools-apps >> "Connected, but it isn't allowed to work here."`)).to_be(true)
end)

test("Agent tools: each MCP server says whether its chats can call it", function()
	local app = open()
	expect(app:has(row("servers", "Connected. Its chats can call it."))).to_be(true)
	expect(app:has(row("servers", "Scopes: read, write"))).to_be(true)
	-- Scout names Linear and one this computer doesn't have; Notion and Sentry aren't named.
	expect(app:has(row("servers", "Allowed, but there's no such server on this computer."))).to_be(true)
	expect(app:count(row("servers", "Its chats can't call it."))).to_be(2)
	app:click(`#agent-tools-servers >> role:switch "Sentry"`)
	app:frames(10)
	expect(app:state("tools_saved")).to_be("scout:allowedServers=linear,elsewhere,sentry")
	expect(app:has(row("servers", "Allowed, but it needs you to sign in."))).to_be(true)
	app:click(`#agent-tools-servers >> role:button "Sign in"`)
	app:frames(10)
	expect(app:text("#fixture-route")).to_be("route:settings:mcp")
end)

test("Agent tools: every server is one flip, and the servers' own flips go while it is on", function()
	local app = open()
	app:click(`#agent-tools-servers >> role:switch "Every server"`)
	app:frames(10)
	expect(app:state("tools_saved")).to_be("scout:allowedServers=all")
	expect(app:has(`#agent-tools-servers >> role:switch "Linear"`)).to_be(false)
	-- Notion is off in Settings: allowed with every server, it still can't be called.
	expect(app:has(row("servers", "Allowed, but turned off in Settings."))).to_be(true)
end)

test("Agent tools: its skills are the ones its harness offers where it works", function()
	local app = open()
	expect(app:state("tools_asked_skills")).to_be("claude-code|scout-main|mac")
	expect(app:has(row("skills", "Review code"))).to_be(true)
	expect(app:has(row("skills", "/compact"))).to_be(false)
	-- Skills are the harness's: nothing to flip here.
	expect(app:has(`#agent-tools-skills >> role:switch`)).to_be(false)
end)

test("Agent tools: an agent with no harness said has no skills to list yet", function()
	local app = open("tools.profile_otto")
	expect(app:has(row("skills", "Its skills show here once it has a chat to work in."))).to_be(true)
end)

test("Agent tools: plugin tools say whether they are ready and lead to their review", function()
	local app = open()
	expect(app:has(row("plugins", "On. Its tools are ready."))).to_be(true)
	expect(app:has(row("plugins", "Tools: count"))).to_be(true)
	expect(app:has(row("plugins", "Waiting for you to review it."))).to_be(true)
	-- A plugin that gives agents nothing isn't listed.
	expect(app:has(row("plugins", "Focus"))).to_be(false)
	app:click(`#agent-tools-plugins >> role:button "Review"`)
	app:frames(5)
	expect(app:state("tools_reviewed")).to_be("clock")
end)

test("Agent tools: an agent on another computer is told this computer's lists may not be its own", function()
	local app = open("tools.profile_otto")
	expect(app:has(`#agent-tools >> ~"Otto works on devbox."`)).to_be(true)
	local scout = open()
	expect(scout:has(`#agent-tools >> ~"works on"`)).to_be(false)
end)

test("Agent tools: an agent put away can't be changed", function()
	local app = open("tools.profile_old")
	expect(app:has(`#agent-tools >> "It's put away: bring it back to change what it may use."`)).to_be(true)
	expect(app:has(`#agent-tools >> role:switch`)).to_be(false)
end)

test("Agent tools: a sandboxed agent's apps say accounts don't reach it yet", function()
	local app = mount("agent_tools_fixture.luau")
	app:resize(1100, 1400)
	app:command("agents_page.boxed_running")
	app:command("tools.setup")
	app:command("tools.profile_boxed")
	app:frames(30)
	expect(app:error()).to_be_nil()
	expect(app:has(`#agent-tools-apps >> ~"which connected accounts don't reach yet"`)).to_be(true)
	app:click(`#agent-tools-apps >> role:switch "Outlook"`)
	app:frames(10)
	expect(app:has(row("apps", "Allowed, but connected accounts don't reach a sandbox yet."))).to_be(true)
end)

test("Agent tools: the overview's line counts what it can use and what needs setup, and opens the rest", function()
	local app = open("tools.summary_ada")
	-- Every server: Linear works, Notion and Sentry need setup; Word count's tools work, Clock waits for review.
	expect(app:text("#agent-tools-summary-ada")).to_contain("2 things it can use · 3 need setup")
	app:click(`#agent-tools-summary-ada >> role:button "Manage"`)
	app:frames(30)
	expect(app:has(`role:dialog "What Ada can use"`)).to_be(true)
	expect(app:has(`#agent-tools-dialog >> #agent-tools-apps`)).to_be(true)
end)

test("Agent tools: the editor says why a server can't be called, picked or not", function()
	local app = open()
	app:command("agents_page.edit_scout")
	app:frames(30)
	app:click(`role:dialog >> role:button "More options"`)
	app:frames(20)
	expect(app:error()).to_be_nil()
	expect(app:has(`#agent-edit-servers >> "Turned off in Settings, under MCP."`)).to_be(true)
	expect(app:has(`#agent-edit-servers >> "Needs you to sign in: in Settings, under MCP."`)).to_be(true)
	expect(app:text("#agent-edit-servers")).never.to_contain("Allowed")
	-- Gmail's connection broke: said as Settings says it.
	expect(app:has(`#agent-edit-integrations >> "No longer works: connect it again"`)).to_be(true)
	expect(app:has(`#agent-edit-integrations >> "Not connected yet: connect it in Settings, under Integrations."`)).to_be(true)
end)

test("Agent tools: Settings lists every agent with its line and opens what it can use", function()
	local app = open("tools.settings")
	expect(app:has(`role:button "Scout"`)).to_be(true)
	expect(app:has(`role:button "Retired"`)).to_be(false)
	app:click(`role:button "Ada"`)
	app:frames(30)
	expect(app:has(`role:dialog "What Ada can use"`)).to_be(true)
	-- Ada may call every server, Notion among them, which is off in Settings.
	app:click(`role:dialog >> role:button "Open MCP settings"`)
	app:frames(30)
	expect(app:text("#fixture-route")).to_be("route:settings:mcp")
	-- Going there closes it.
	expect(app:state("agent_tools_open")).to_be(false)
end)
