-- The agents' pages, each a page of its own: the office with what needs the person beside it, everything that needs them in full, the board of every task, the devices, and one agent's own pages (its tasks, its routines, its profile) under its head. Its chat is a chat's page, with the same head over it (head.luau).

local ds = require("@ds")
local Menu = require("@ds/menu")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local team = require("@account/team")
local route = require("@app/screens/shell/route")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local head = require("@app/screens/agents/head")
local work = require("@app/screens/agents/work")
local stage = require("@app/screens/agents/stage")
local board = require("@app/screens/agents/board")
local inbox = require("@app/screens/agents/inbox")
local needs = require("@app/screens/agents/needs")
local groups = require("@app/screens/agents/groups")
local routines = require("@app/screens/agents/routines")
local machine = require("@app/screens/agents/machine")
local private = require("@app/screens/agents/private_cloud")
local devices = require("@app/screens/agents/devices")
local team_pages = require("@app/screens/agents/team")

local M = {}

local open_chat = head.open_chat
local new_agent = head.new_agent

-- The dialogs the pages open: an agent's (once, wherever), the groups, the routines and the team's.
local function dialogs(): Node
	return ui.column {
		head.Dialogs(),
		groups.Dialog(),
		routines.Dialogs(),
		team_pages.Dialogs(),
	}
end

local function page_kind(): string
	if roster.now:get().state ~= "ready" then
		return if sessions.state:get() == "offline" then "offline" else "loading"
	end
	return if #model.live:get() == 0 then "empty" else "ready"
end

local function waiting_view(kind: string): Node
	if kind == "offline" then
		return ds.Callout {
			tone = "danger",
			title = ui.t("agents.offline_title") :: any,
			body = ui.t("settings.engine.offline") :: any,
		}
	end
	return ui.column {
		w_full = true,
		gap = "$space.3",
		label = ui.t("common.loading"),
		live = "polite",
		ds.SkeletonRow { trail = 28 },
		ds.SkeletonRow { title = 110, line = 180, trail = 28 },
	}
end

local function empty_view(): Node
	local function portrait(hue: string, shape: number, x: number, size: number): Node
		return ui.div {
			absolute = true, left = x, bottom = 0,
			ds.AgentCard.Face {
				name = function() return "" end, seed = function() return hue end,
				hue = function() return hue end, shape = shape, size = size,
			},
		}
	end
	return ui.column {
		id = "agents-welcome", w_full = true, grow = 1, min_h = 0, items = "center", justify = "center",
		gap = "$space.5",
		ui.div {
			relative = true, w = 134, h = 58, aria_hidden = true,
			portrait("blue", 6, 0, 46), portrait("teal", 2, 88, 46), portrait("violet", 8, 38, 58),
		},
		ui.column {
			items = "center", w_full = true, max_w = 360, gap = "$space.2",
			ds.Text { ui.t("agents.empty.title"), style = "title", align = "center" },
			ds.Text { ui.t("agents.empty.body"), tone = "secondary", wrap = true, align = "center", w_full = true },
		},
		ds.Button {
			id = "first-agent", tone = "primary", size = "lg", on_click = function() new_agent("chief") end,
			ds.Icon { name = "plus", size = 16 }, ui.t("agents.empty.action") :: any,
		},
	}
end

-- A page's head: its name, what it says in a line under it, and what stands at its end.
local function page_head(title: any, line: any?, ...: Node?): Node
	local row: { [any]: any } = {
		w_full = true,
		shrink = 0,
		items = "center",
		gap = "$space.3",
		ui.column {
			grow = 1,
			min_w = 0,
			gap = "$wavex.space.hair",
			ds.Text { title, style = "title", truncate = true },
			if line then ds.Text { line, style = "caption", tone = "tertiary", truncate = true } else nil,
		},
	}
	for i = 1, select("#", ...) do
		local node = select(i, ...)
		if node then
			table.insert(row, node)
		end
	end
	return ui.row(row)
end

-- A page that isn't the office: its head over what it holds, in the page's margins.
local function framed(id: string, top: Node?, body: Node): Node
	return ui.column {
		id = id,
		w_full = true,
		h_full = true,
		min_h = 0,
		px = "$space.6",
		pt = "$space.6",
		pb = "$space.4",
		items = "center",
		ui.column {
			w_full = true, max_w = if id == "tasks-page" then nil else 740,
			grow = 1, min_h = 0, gap = "$space.5",
			top,
			body,
		},
		dialogs(),
	}
end

-- Waits for the roster, shows the invitation while there are no agents, and `ready` once there are.
local function when_ready(ready: () -> Node, empty: (() -> Node)?): Node
	return ui.presence(page_kind, function(kind: string): Node
		if kind == "empty" then
			return (empty or empty_view)()
		elseif kind ~= "ready" then
			return waiting_view(kind)
		end
		return ready()
	end, { w_full = true, grow = 1, min_h = 0 })
end

-- The office: the agents at work, with what needs the person beside them, edge to edge. What makes agents and groups is in its menu.
local function actions(in_header: boolean?): Node
	local menu_open = ui.use_state(false)
	local more = ds.IconButton {
		id = "office-more",
		w = if in_header then 32 else nil, h = if in_header then 32 else nil,
		icon = "more-horizontal",
		label = ui.t("common.more"),
		size = "md",
		tone = "quiet",
		on_click = function()
			menu_open:set(not menu_open:peek())
		end,
	}
	return ui.menu(Menu.panel {
		open = menu_open,
		anchor = more,
		placement = { side = "bottom", align = "start", offset = 6 },
		w = 220,
		Menu.Group {
			Menu.Row {
				icon = "users-group-rounded",
				label = function()
					return if work.office:get() then ui.t("agents.work.overview"):get() else ui.t("agents.tabs.stage"):get()
				end,
				on_click = function()
					menu_open:set(false)
					work.office:set(not work.office:peek())
				end,
			},
			Menu.Row {
				icon = "plus",
				label = ui.t("agents.new"),
				on_click = function()
					menu_open:set(false)
					new_agent()
				end,
			},
			Menu.Row {
				icon = "folder",
				label = ui.t("agents.groups.manage"),
				on_click = function()
					menu_open:set(false)
					groups.open()
				end,
			},
			-- The team's groups too, to an admin of it: the team's heading in the sidebar has the same.
			ui.show(function(): boolean
				local now = team.now:get()
				return now.access == "member" and now.admin
			end, function(): Node
				return Menu.Row {
					icon = "users-group-rounded",
					label = ui.t("agents.team.groups.title"),
					on_click = function()
						menu_open:set(false)
						team_pages.open_groups()
					end,
				}
			end),
		},
	})
end

local function office(): Node
	return ui.column {
		id = "office-page",
		w_full = true,
		h_full = true,
		min_h = 0,
		relative = true,
		when_ready(function(): Node
			return ui.presence(function() return if work.office:get() then "studio" else "work" end, function(mode: string)
				if mode == "work" then return work.Overview(actions(true)) end
				return needs.Beside {
					office = ui.div {
						w_full = true, h_full = true, relative = true,
						stage.Stage { on_open = route.agent, on_task = head.hand_over, on_hire = new_agent },
						ui.div { absolute = true, left = "$space.4", top = "$space.3", actions() },
					},
					on_review = route.needs_you,
					on_open = open_chat,
				}
			end, { w_full = true, h_full = true, min_h = 0 })
		end, function(): Node
			return ui.column {
				w_full = true,
				h_full = true,
				px = "$space.6",
				pt = "$space.5",
				gap = "$space.5",
				empty_view(),
			}
		end),
		dialogs(),
	}
end

local function needs_page(): Node
	return framed(
		"needs-page",
		page_head(ui.t("agents.tabs.inbox"), ui.t("agents.nav.needs_line"), ds.Button {
			ui.t("agents.nav.back_to_office") :: any,
			tone = "ghost",
			size = "md",
			on_click = route.office,
		}),
		when_ready(function(): Node
			return ui.column { w_full = true, grow = 1, min_h = 0, inbox.Inbox { on_open = open_chat } }
		end)
	)
end

local function tasks_page(): Node
	return framed(
		"tasks-page",
		nil,
		when_ready(function(): Node
			return board.Board { on_open = open_chat }
		end)
	)
end

local function devices_page(): Node
	return framed(
		"devices-page",
		page_head(ui.t("agents.tabs.devices"), ui.t("agents.nav.devices_line")),
		ui.column {
			w_full = true,
			grow = 1,
			min_h = 0,
			gap = "$space.6",
			when_ready(function(): Node
				-- Built when it shows: it asks the devices how they are doing while it is open, and only then.
				return devices.Devices { on_open = route.agent }
			end),
		}
	)
end

-- One of the agents' pages: `office`, `needs`, `tasks` or `devices`.
function M.Page(props: { page: string? }?): Node
	local page = if props then props.page else nil
	if page == "needs" then
		return needs_page()
	elseif page == "tasks" then
		return tasks_page()
	elseif page == "devices" then
		return devices_page()
	end
	return office()
end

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

-- What the agent is told, where it works, and how it is set up: what its editor changes, to read at a glance.
local function profile(id: string): Node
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
		},
	}
end

local function found(id: string): Node
	local function tab(): string
		local c = route.current:get()
		local t = if c.name == "agent" then c.page else nil
		return if t == "tasks" or t == "routines" or t == "profile" then t else "profile"
	end
	local function archived(): boolean
		local a = roster.agent(id)
		return a ~= nil and a.archived == true
	end
	return ui.column {
		w_full = true,
		h_full = true,
		min_h = 0,
		head.Head {
			agent = function(): string?
				return id
			end,
			tab = tab,
		},
		ui.column {
			w_full = true,
			grow = 1,
			min_h = 0,
			px = "$space.6",
			pt = "$space.5",
			ui.switch(tab, {
				tasks = function(): Node
					return board.Board {
						agent = function(): string?
							return id
						end,
						on_open = open_chat,
					}
				end,
				routines = function(): Node
					-- The section scrolls its own list and fills what is left under the head.
					return ui.column {
						w_full = true,
						grow = 1,
						min_h = 0,
						max_w = 760,
						routines.Section { agent = id, disabled = function(): boolean
							return archived() or private.pending(roster.agent(id))
						end },
					}
				end,
				profile = function(): Node
					return profile(id)
				end,
			}),
		},
	}
end

-- One agent's own pages under its head: its tasks, its routines, its profile.
function M.Detail(props: { id: string }): Node
	local id = props.id
	return ui.column {
		id = "agent-page",
		w_full = true,
		h_full = true,
		min_h = 0,
		ui.presence(function(): string
			if roster.agent(id) then
				return "found"
			end
			return if roster.now:get().state == "ready" then "missing" elseif sessions.state:get() == "offline" then "offline" else "loading"
		end, function(kind: string): Node
			if kind == "found" then
				return found(id)
			elseif kind == "missing" then
				return ds.EmptyState {
					icon = "users-group-rounded",
					title = ui.t("agents.detail.missing_title"),
					body = ui.t("agents.detail.missing_body"),
					action = { label = ui.t("agents.nav.back_to_office"), on_click = route.office },
					fill = true,
				}
			end
			return ui.column { w_full = true, px = "$space.6", pt = "$space.5", waiting_view(kind) }
		end, { w_full = true, grow = 1, min_h = 0 }),
		dialogs(),
	}
end

-- The page of one of the team's agents.
function M.TeamDetail(props: { id: string }): Node
	return ui.column {
		id = "team-agent-page",
		w_full = true,
		h_full = true,
		min_h = 0,
		px = "$space.6",
		pt = "$space.4",
		team_pages.Detail { id = props.id, waiting = waiting_view },
		dialogs(),
	}
end

M.hand_over = head.hand_over
M.parts = parts

return M
