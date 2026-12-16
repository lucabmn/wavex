-- Local fixture only. No account connections, plugin installs or remote calls.
local shell = require("@app/agents_page_fixture")
local integrations = require("@account/integrations")
local mcp = require("@account/mcp")
local plugins = require("@app/screens/plugins/state")
local route = require("@app/screens/shell/route")
local function resolved(): any
	return { after = function(_self: any, ok: (any) -> ()) ok({}) end }
end
local stub_roster = require("@account/roster") :: any
stub_roster.device_stats = resolved
stub_roster.servers = resolved
local stub_mcp = mcp :: any
local stub_plugins = plugins :: any
local stub_integrations = integrations :: any
stub_mcp.refresh = resolved
stub_plugins.check_updates = resolved
stub_integrations.load = function() end
ui.command {
	id = "catalog.open", title = "catalog.open",
	run = function()
		integrations.now:set({
			state = "ready", available = true,
			apps = {
				{ id = "outlook", name = "Outlook", connection = { id = "fixture", state = "connected" } },
				{ id = "sharepoint", name = "SharePoint" },
			},
		} :: any)
		mcp.now:set({
			loaded = true, storage = "local", vaultAvailable = false, servers = {},
			presets = {
				{ id = "linear", icon = "linear", name = "Linear", description = "Issues and projects", category = "Project Management", authKind = "oauth", transport = "http", url = "https://mcp.linear.app/mcp" },
				{ id = "netlify", icon = "netlify", name = "Netlify", description = "Sites and deployments", category = "Deployment", authKind = "oauth", transport = "http", url = "https://mcp.netlify.com/mcp" },
			},
		} :: any)
		plugins.now:set({ state = "ready", list = {} } :: any)
		route.agent_apps()
	end,
}
ui.command {
	id = "catalog.preview", title = "catalog.preview",
	run = function()
		ui.shared("project_servers", nil :: any):set({ { chat = "a2", device = "mac", port = 5173, https = false } })
	end,
}
return shell
