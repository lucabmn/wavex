-- One agent's profile: what it is told, where it works, how it is set up, and what it can use (tools.luau). What its editor changes, to read at a glance; what it may use is changed here too, a flip at a time.

local ds = require("@ds")
local roster = require("@account/roster")
local model = require("@app/screens/agents/model")
local head = require("@app/screens/agents/head")
local machine = require("@app/screens/agents/machine")
local private = require("@app/screens/agents/private_cloud")
local tools = require("@app/screens/agents/tools")

local M = {}

local function setting(label: any, value: () -> string): Node
	return ui.row {
		w_full = true,
		h = 36,
		items = "center",
		gap = "$space.4",
		ds.Text { label, style = "body", tone = "secondary", w = 160, shrink = 0 },
		ds.Text { value, style = "body", truncate = true, literal = true, grow = 1, min_w = 0 },
	}
end

local function section(title: any, ...: Node): Node
	return ui.column {
		w_full = true,
		gap = "$space.2",
		ds.SectionTitle { title },
		...,
	}
end

-- The agent `agent`'s profile, scrolling on its own under its head.
function M.Page(props: { agent: string }): Node
	local id = props.agent
	local function agent(): roster.Agent?
		return roster.agent(id)
	end
	local function config(key: string): string?
		local a = agent()
		local v = if a and a.config then a.config[key] else nil
		return if type(v) == "string" and v ~= "" then v else nil
	end
	return ui.scroll {
		w_full = true,
		grow = 1,
		min_h = 0,
		ui.column {
			id = "agent-profile",
			w_full = true,
			max_w = 760,
			gap = "$space.6",
			pb = "$space.6",
			section(
				ui.t("agents.detail.instructions"),
				ds.Surface {
					kind = "plain",
					depth = "flat",
					border = 1,
					border_color = "$border",
					rounded = "$radius.lg",
					w_full = true,
					p = "$space.3",
					ds.Text {
						function(): string
							local a = agent()
							local words = if a then a.instructions or "" else ""
							return if words ~= "" then words else ui.t("agents.detail.no_instructions"):get()
						end,
						style = "body",
						tone = "secondary",
						wrap = true,
						literal = true,
						selectable = true,
						w_full = true,
					},
				}
			),
			section(
				ui.t("agents.nav.profile.place"),
				ds.Text {
					function(): string
						local a = agent()
						return if a then head.place_words(a) else ""
					end,
					style = "body",
					literal = true,
				},
				machine.Row { agent = id },
				private.Row { agent = id }
			),
			section(
				ui.t("agents.nav.profile.settings"),
				ui.column {
					w_full = true,
					setting(ui.t("agents.nav.profile.group"), function(): string
						local a = agent()
						local g = if a then model.group(a.groupId) else nil
						return if g then g.name else ui.t("agents.nav.profile.no_group"):get()
					end),
					setting(ui.t("agents.nav.profile.harness"), function(): string
						return config("harness") or ui.t("agents.nav.profile.default"):get()
					end),
					setting(ui.t("agents.nav.profile.model"), function(): string
						return config("model") or ui.t("agents.nav.profile.default"):get()
					end),
					setting(ui.t("agents.nav.profile.voice"), function(): string
						local a = agent()
						return if a and a.voice and a.voice ~= "" then a.voice else ui.t("agents.nav.profile.default"):get()
					end),
				},
				ui.row {
					ds.Button {
						id = "agent-profile-edit",
						tone = "secondary",
						size = "md",
						disabled = function(): boolean
							return private.locked(id)
						end,
						on_click = function()
							require("@app/screens/agents/editor").open(id)
						end,
						ds.Icon { name = "pen", size = 14 },
						ui.t("common.edit") :: any,
					},
				}
			),
			section(
				ui.t("agents.tools.title"),
				ds.Text { ui.t("agents.tools.line"), style = "caption", tone = "tertiary", wrap = true, w_full = true },
				tools.Section { agent = id }
			),
		},
	}
end

return M
