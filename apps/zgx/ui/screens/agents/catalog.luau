-- The catalog uses the same connection, install and review flows as
-- Settings. An adjusted workflow is a new task or routine on its owner.
local ds = require("@ds")
local model = require("@app/screens/agents/model")
local route = require("@app/screens/shell/route")
local tools = require("@app/screens/agents/tools")
local head = require("@app/screens/agents/head")
local routines = require("@app/screens/agents/routines")
local stage = require("@app/screens/agents/stage")
local roster = require("@account/roster")

local M = {}
local tab = ui.state("agent_catalog_page", "workflows")
local chosen = ui.state("workflow_agent", "")

local function entry(key: string, icon: any, source: string): Node
	local title = ui.t(`agents.library.{key}`)
	local prompt = ui.t(`agents.library.{key}_body`)
	local function ready(): boolean
		local agent = roster.agent(chosen:get())
		return agent ~= nil and not agent.archived and route.main_chat_of(agent.id) ~= nil
	end
	return ui.column {
		id = "workflow-" .. key, w_full = true, gap = "$space.2", py = "$space.2",
		ui.row {
			w_full = true, items = "center", gap = "$space.3", wrap = true,
			ds.Icon { name = icon, size = 18, color = "$text.secondary" },
			ui.column {
				min_w = 110, grow = 1, gap = "$space.1",
				ds.Text { title, weight = "$font.weight.medium", wrap = true, w_full = true },
				ds.Text { ui.t(`agents.library.{source}`), style = "caption", tone = "tertiary", wrap = true, w_full = true },
			},
			ui.row {
				items = "center", gap = "$space.2",
				ds.Button {
					id = "schedule-" .. key, ui.t("agents.library.repeatable") :: any, tone = "ghost", size = "sm",
					disabled = function() return not ready() or routines.unable(chosen:get()) end,
					on_click = function()
						if ready() then routines.open(chosen:peek(), nil, prompt:get(), title:get()) end
					end,
				},
				ds.Button {
					id = "draft-" .. key, ui.t("agents.library.run") :: any, tone = "secondary", size = "sm",
					disabled = function() return not ready() end,
					on_click = function()
						if ready() then head.hand_over(chosen:peek(), title:get(), prompt:get()) end
					end,
				},
			},
		},
	}
end

local function workflows(): Node
	if chosen:peek() == "" then
		local lead = stage.chief()
		if lead then chosen:set(lead.id) end
	end
	return ui.column {
		id = "agent-workflows", w_full = true, gap = "$space.4",
		ui.row {
			w_full = true, items = "center", gap = "$space.2", wrap = true,
			ds.Text { ui.t("agents.library.desk"), style = "heading", grow = 1, min_w = 124 },
			ui.show(function() return #model.live:get() > 0 end, function()
				return ds.Select {
					id = "workflow-recipient", value = chosen, size = "sm", w = 170,
					name = ui.t("agents.library.choose"),
					options = function(): { any }
						local rows: { any } = { { value = "", label = ui.t("agents.library.choose") } }
						for _, a in model.live:get() do
							table.insert(rows, { value = a.id, label = a.name, disabled = not route.main_chat_of(a.id) })
						end
						return rows
					end,
				}
			end, function()
				return ds.Button {
					ui.t("agents.empty.action") :: any, size = "sm",
					on_click = function() head.new_agent("chief") end,
				}
			end),
		},
		ds.Text { ui.t("agents.library.hint"), tone = "secondary", w_full = true, wrap = true },
		ui.presence(function()
			local a = roster.agent(chosen:get())
			return if a and not a.archived then a.id else ""
		end, function(id: string): Node
			if id == "" then return ui.div { h = 0 } end
			return tools.Summary { agent = id }
		end, { w_full = true }),
		ui.div { h = 1, bg = "$border", w_full = true },
		entry("review", "file-code", "source"),
		entry("release", "checklist", "source"),
		entry("inbox", "inbox", "messages"),
		entry("issues", "chat-round-line", "tracker"),
		entry("deploy", "remote-server", "monitor"),
	}
end

function M.Page(dialogs: Node): Node
	return ui.column {
		id = "agent-catalog", w_full = true, h_full = true, items = "center", min_h = 0,
		ui.column {
			w_full = true, max_w = 780, gap = "$space.5", px = "$space.5", pt = "$space.6",
			ui.text { ui.t("agents.runs.tools"), heading = 1, text_size = "$font.size.xl", line_height = "$font.line.xl", weight = "$font.weight.semibold", color = "$text.primary" },
			ds.Tabs {
				value = tab, size = "sm", label = ui.t("agents.runs.tools"),
				options = {
					{ value = "workflows", label = ui.t("agents.library.workflows") },
					{ value = "apps", label = ui.t("agents.library.apps") },
					{ value = "mcp", label = ui.t("settings.mcp.title") },
					{ value = "plugins", label = ui.t("agents.library.plugins") },
				},
			},
		},
		ui.presence(function() return tab:get() end, function(page: string): Node
			local content: Node
			if page == "mcp" then
				content = require("@app/screens/settings/mcp").view()
			elseif page == "apps" then
				content = require("@app/screens/settings/integrations").view()
			elseif page == "plugins" then
				content = require("@app/screens/plugins/page").View()
			else
				content = workflows()
			end
			return ui.scroll {
				w_full = true, h_full = true,
				ui.column {
					w_full = true, items = "center", px = "$space.5", py = "$space.5",
					ui.column { w_full = true, max_w = 740, content },
				},
			}
		end, { grow = 1, min_h = 0, w_full = true }),
		dialogs,
	}
end

return M
