-- Settings → Agent access: each of the person's agents with what it can use and what waits on setting up (screens/agents/tools), and a way into the whole of it. Apps, MCP servers and plugins are set up on their own pages; here is who may use them.

local ds = require("@ds")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local integrations = require("@account/integrations")
local route = require("@app/screens/shell/route")
local search = require("@app/screens/settings/search")
local model = require("@app/screens/agents/model")
local tools = require("@app/screens/agents/tools")

local M = {}

M.ID = "agents"
M.TITLE = "Agent access"
M.TERMS = ui.t("settings.agents.terms")
M.ROWS = {
	{ key = "agents", title = ui.t("settings.agents.list"), terms = ui.t("settings.agents.terms") },
}

search.index(M.ID, ui.t("settings.agents.title"), M.TERMS, M.ROWS)

local function kind(): string
	if roster.now:get().state ~= "ready" then
		return if sessions.state:get() == "offline" then "offline" else "loading"
	end
	return if #model.live:get() > 0 then "agents" else "none"
end

local function agent_row(_a: roster.Agent, _i: number, now: State<roster.Agent>): Node
	local id = now:peek().id
	local function line(): string
		local n = tools.count(id)
		if n.ready == 0 and n.blocked == 0 then
			return ui.t("agents.tools.summary.none"):get()
		elseif n.blocked == 0 then
			return ui.t("agents.tools.summary.ready", { n = n.ready }):get()
		end
		return ui.t("agents.tools.summary.both", {
			ready = ui.t("agents.tools.summary.ready", { n = n.ready }):get(),
			blocked = ui.t("agents.tools.summary.blocked", { n = n.blocked }):get(),
		}):get()
	end
	return ds.Settings.Row {
		label = function(): string
			return now:get().name
		end,
		lead = ds.Tile {
			size = 28,
			label = function(): string?
				return now:get().name
			end,
			hue = function(): string
				return model.hue(now:get())
			end,
			emoji = function(): string?
				local icon = now:get().icon
				return if icon then icon.emoji else nil
			end,
		},
		badge = ui.show(function(): boolean
			return tools.count(id).blocked > 0
		end, function(): Node
			return ds.Badge { ui.t("agents.tools.state.blocked"), tone = "warning", dot = true }
		end),
		description = line,
		on_click = function()
			tools.open(id)
		end,
	}
end

function M.view(): Node
	ui.on_mount(function()
		if integrations.now:peek().state ~= "loading" then
			integrations.load()
		end
	end)
	return ui.column {
		w_full = true,
		items = "center",
		ds.Settings.Page {
			title = ui.t("settings.agents.title"),
			description = ui.t("settings.agents.description"),
			search.anchor(
				"agents",
				ds.Settings.Section {
					title = ui.t("settings.agents.list"),
					description = ui.t("settings.agents.list_hint"),
					ui.presence(kind, function(shown: string): Node
						if shown == "offline" then
							return ds.Callout { tone = "danger", title = ui.t("agents.offline_title") :: any, body = ui.t("settings.engine.offline") :: any }
						elseif shown == "loading" then
							return ui.column {
								w_full = true,
								label = ui.t("common.loading"),
								live = "polite",
								ds.Settings.Group { ds.SkeletonRow { title = 110, line = 180 } },
							}
						elseif shown == "none" then
							return ds.EmptyState {
								icon = "users-group-rounded",
								title = ui.t("agents.empty.title"),
								body = ui.t("agents.empty.body"),
								action = { label = ui.t("settings.agents.go_office"), on_click = route.office },
								size = "sm",
							}
						end
						return ds.Settings.Each(model.live, agent_row, {
							key = function(a: roster.Agent): string
								return a.id
							end,
							wash = true,
						})
					end, { w_full = true }),
				}
			),
			ds.Settings.Section {
				title = ui.t("settings.agents.setup"),
				description = ui.t("settings.agents.setup_hint"),
				ds.Settings.Group {
					ds.Settings.Row {
						icon = "plug-circle",
						label = ui.t("settings.integrations.title"),
						on_click = function()
							route.settings("integrations")
						end,
					},
					ds.Settings.Row {
						icon = "remote-server",
						label = ui.t("settings.mcp.title"),
						on_click = function()
							route.settings("mcp")
						end,
					},
					ds.Settings.Row {
						icon = "widget",
						label = ui.t("agents.tools.plugins.settings"),
						on_click = function()
							route.settings("plugins")
						end,
					},
				},
			},
		},
		tools.Dialog(),
	}
end

return M
