-- What an agent can use, for tests of screens/agents/tools: the agents pages' team (agents_page_fixture) with three apps in three standings, three MCP servers, a skill catalog and two plugins that give agents tools; saves are kept for the test to read, and fail on demand. It shows one agent's profile, its line for the overview, or Settings → Agent access, with where the last way out led.

local ds = require("@ds")
local integrations = require("@account/integrations")
local mcp = require("@account/mcp")
local roster = require("@account/roster")
local route = require("@app/screens/shell/route")
local invocations = require("@app/screens/chat/invocations")
local plugins = require("@app/screens/plugins/state")
require("@app/agents_page_fixture")
local tools = require("@app/screens/agents/tools")
local profile = require("@app/screens/agents/profile")
local settings_agents = require("@app/screens/settings/agents")

local view = ui.state("agent_tools_fixture.view", "profile")
local agent = ui.state("agent_tools_fixture.agent", "scout")

-- What was saved, one line a save: `agent:field=a,b` (a list), `agent:field=all`.
local saved = ui.state("tools_saved", "")
local asked_skills = ui.state("tools_asked_skills", "")
local failing = false

local function answer(ok: boolean, value: any): any
	return {
		after = function(_self: any, done: (any) -> (), failed: ((any) -> ())?)
			if ok then
				done(value)
			elseif failed then
				failed({ message = "The registry turned it away" })
			end
		end,
	}
end

local stub_roster = roster :: any
stub_roster.save = function(id: string?, patch: any, _home: string?): any
	local lines: { string } = {}
	for field, value in patch do
		table.insert(lines, `{id or "new"}:{field}={if type(value) == "table" then table.concat(value, ",") else tostring(value)}`)
	end
	table.sort(lines)
	local was = saved:peek()
	saved:set(if was == "" then table.concat(lines, ";") else `{was}\n{table.concat(lines, ";")}`)
	return answer(not failing, { id = id })
end

local stub_integrations = integrations :: any
stub_integrations.load = function() end

local stub_invocations = invocations :: any
stub_invocations.read = function(harness: string, target: any): any
	asked_skills:set(`{harness}|{target.chat or ""}|{target.device or ""}`)
	return answer(true, {
		rows = {
			{ kind = "skill", name = "review", label = "Review code", detail = "Reads a diff and says what to fix.", link = "" },
			{ kind = "command", name = "compact", label = "/compact", detail = "", link = "" },
		},
	})
end

local reviewed = ui.state("tools_reviewed", "")
local stub_plugins = plugins :: any
stub_plugins.review = function(id: string)
	reviewed:set(id)
end

local function server(id: string, name: string, enabled: boolean, status: string, scopes: { string }?): any
	return {
		id = id,
		name = name,
		transport = "http",
		args = {},
		envKeys = {},
		authKind = "oauth",
		headerKeys = {},
		enabled = enabled,
		storage = "local",
		status = status,
		scopes = scopes or {},
		updatedAt = 0,
	}
end

local function plugin(id: string, name: string, status: string, allowed: { string }, tools_list: { any }): any
	return {
		id = id,
		name = name,
		version = "1.0.0",
		author = { kind = "you" },
		status = status,
		permissions = { "tools" },
		allowed = allowed,
		ask = if status == "pending" then { "tools" } else {},
		tools = tools_list,
	}
end

ui.command {
	id = "tools.setup",
	title = "tools.setup",
	run = function()
		integrations.now:set({
			state = "ready",
			available = true,
			apps = {
				{ id = "outlook", name = "Outlook", connection = { id = "c-outlook", state = "connected" } },
				{ id = "sharepoint", name = "SharePoint", connection = { id = "c-sp", state = "connected" } },
				{ id = "gmail", name = "Gmail", connection = { id = "c-gmail", state = "broken" } },
				{ id = "slack", name = "Slack" },
			},
		} :: any)
		mcp.now:set({
			loaded = true,
			storage = "local",
			vaultAvailable = false,
			presets = {},
			servers = {
				server("linear", "Linear", true, "connected", { "read", "write" }),
				server("notion", "Notion", false, "disabled"),
				server("sentry", "Sentry", true, "needsAuth"),
			},
		} :: any)
		plugins.now:set({
			state = "ready",
			list = {
				plugin("words", "Word count", "on", { "tools" }, { { name = "count", description = "Counts words" } }),
				plugin("clock", "Clock", "pending", {}, { { name = "now" } }),
				{ id = "focus", name = "Focus", version = "1.0.0", author = { kind = "you" }, status = "on", permissions = { "ui.add" }, allowed = { "ui.add" }, ask = {} },
			},
		} :: any)
	end,
}

ui.command { id = "tools.fail_saves", title = "tools.fail_saves", run = function()
	failing = true
end }

for _, id in { "scout", "ada", "otto", "old", "boxed" } do
	ui.command { id = `tools.profile_{id}`, title = `tools.profile_{id}`, run = function()
		ui.batch(function()
			agent:set(id)
			view:set("profile")
		end)
	end }
	ui.command { id = `tools.summary_{id}`, title = `tools.summary_{id}`, run = function()
		ui.batch(function()
			agent:set(id)
			view:set("summary")
		end)
	end }
end
ui.command { id = "tools.settings", title = "tools.settings", run = function()
	view:set("settings")
end }

return ui.column {
	w_full = true,
	h_full = true,
	min_h = 0,
	px = "$space.6",
	pt = "$space.4",
	ds.Text {
		function(): string
			local r = route.current:get() :: any
			return `route:{r.name or ""}:{r.page or (r.params and r.params.page) or ""}`
		end,
		id = "fixture-route",
		style = "caption",
		literal = true,
	},
	ui.presence(function(): string
		return `{view:get()}|{agent:get()}`
	end, function(shown: string): Node
		local kind, id = string.match(shown, "^([^|]+)|(.*)$")
		if kind == "settings" then
			return ui.scroll { w_full = true, grow = 1, min_h = 0, settings_agents.view() }
		elseif kind == "summary" then
			return ui.column { w_full = true, max_w = 420, tools.Summary { agent = id :: string } }
		end
		return ui.column { w_full = true, grow = 1, min_h = 0, profile.Page { agent = id :: string } }
	end, { w_full = true, grow = 1, min_h = 0 }),
	-- Settings → Agent access holds its own; the agents pages hold one beside their other dialogs.
	ui.show(function(): boolean
		return view:get() ~= "settings"
	end, tools.Dialog),
	require("@app/screens/agents/editor").Dialog(),
}
