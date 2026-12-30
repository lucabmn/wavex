-- The main window's sidebar: the design system's (ds.Sidebar) on the engine's sessions (@account/sessions).

local ds = require("@ds")
local sessions = require("@account/sessions")
local boxes = require("@account/boxes")
local project_calls = require("@account/projects")
local project_editor_used = ui.state("shell_project_editor_used", false)
local function project_editor(): any
	return require("@app/screens/shell/project_editor")
end
local auth = require("@account/auth")
local PrivateText = require("@ds/private_text")
local status = require("@ds/status")
local route = require("@app/screens/shell/route")
local view = require("@app/screens/shell/view")
local fit = require("@app/screens/shell/fit")
local motion = require("@ds/motion")
local boundary = require("@app/screens/shell/boundary")
local control = require("@ds/control")
local locale = require("@ds/locale")
local ds_session_row = require("@ds/session_row")
local activity = require("@app/screens/shell/activity")
local box_menu = require("@app/screens/shell/box_menu")
local compare_rows = require("@app/screens/shell/compare_rows")
local move = require("@app/screens/chat/move")
local agents = require("@app/screens/agents/model")
local agent_parts = require("@app/screens/agents/parts")
local agent_head = require("@app/screens/agents/head")
local shortcuts = require("@app/screens/agents/shortcuts")
local roster = require("@account/roster")
local team = require("@account/team")
local team_pages = require("@app/screens/agents/team")
local AgentRow = require("@ds/agent_row")
local Menu = require("@ds/menu")

-- Wavex's own pages lead the plugins' among the sidebar's top rows: the office (with how much needs the person), the tasks, the devices.
local OWN = "::wavex"
local plugin_pages = ui.shared("plugins.pages", {} :: { any })
local OWN_PAGES = {
	{ id = "office", key = "agents.work.overview", icon = "widget" },
	{ id = "tasks", key = "agents.nav.tasks", icon = "checklist" },
	{ id = "routines", key = "agents.routines.overview.title", icon = "calendar" },
	{ id = "devices", key = "agents.tabs.devices", icon = "laptop" },
	{ id = "agent_apps", key = "agents.runs.tools", icon = "plug-circle" },
}
-- Route changes and the switch establish the same view.
local function side(): string
	return if route.side:get() == "agents" then "agents" else "chats"
end
local function on_agents(): boolean
	return side() == "agents"
end
local pages = ui.computed(function(): { any }
	local out: { any } = {}
	-- Wavex's own pages are the agents' view's; a plugin's stand in both.
	for _, p in if on_agents() then OWN_PAGES else {} do
		table.insert(out, {
			plugin = OWN,
			id = p.id,
			title = ui.t(p.key):get(),
			icon = p.icon,
			count = 0,
		})
	end
	for _, p in plugin_pages:get() or {} do
		table.insert(out, p)
	end
	return out
end)
local function page_open(page: any): boolean
	if page.plugin ~= OWN then
		local c = route.current:get()
		return c.name == "plugin" and c.plugin == page.plugin and c.page == page.id
	end
	local name = route.current:get().name
	return name == page.id or (page.id == "office" and name == "needs")
end
local function open_page(page: any)
	if page.plugin ~= OWN then
		route.plugin_page(page.plugin, page.id)
	elseif page.id == "tasks" then
		route.tasks()
	elseif page.id == "routines" then
		route.routines()
	elseif page.id == "agent_apps" then
		route.agent_apps()
	elseif page.id == "devices" then
		route.devices()
	else
		route.office()
	end
end

-- The agents, as the sidebar lists them: the chief first, then those in no group, then each group, then the team's.
local TASK_STATUS: { [string]: boolean } = { working = true, waiting = true, input = true, approval = true, failed = true, done = true }
local function task_status(c: sessions.Chat): ds.StatusKind?
	if agents.asks(c) then
		return "input"
	end
	local s = c.status
	return if s and TASK_STATUS[s] then s :: any else nil
end
local function one_line(s: string?): string?
	if not s then
		return nil
	end
	local flat = string.gsub(s, "%s+", " ")
	flat = string.match(flat, "^%s*(.-)%s*$") or ""
	return if flat ~= "" then flat else nil
end
local function agent_item(a: roster.Agent, chats: { sessions.Chat }): ds.AgentRowAgent
	local st = agents.standing_of(a.id)
	local latest: sessions.Chat? = nil
	local main: sessions.Chat? = nil
	local asking: sessions.Chat? = nil
	local busy: sessions.Chat? = nil
	for _, c in chats do
		if latest == nil or c.updated > (latest :: sessions.Chat).updated then
			latest = c
		end
		if c.id == a.mainChatId then
			main = c
		end
		if agents.asks(c) and (asking == nil or c.updated > (asking :: sessions.Chat).updated) then
			asking = c
		end
		if (c.status == "working" or c.status == "waiting") and (busy == nil or c.updated > (busy :: sessions.Chat).updated) then
			busy = c
		end
	end
	-- What it is on, or the last it said: what it needs the person for, the task it works at, then the last words of its latest chat.
	local line: string? = nil
	if asking then
		line = one_line(agents.note(asking)) or one_line(asking.preview) or one_line(asking.title)
	elseif busy and busy ~= main then
		line = one_line(busy.title)
	end
	line = line or one_line((latest and latest.preview) or nil) or one_line((main and main.preview) or nil)
	line = line or agent_parts.mood_words(st.mood, st.offline)
	-- Unfolded, its tasks say what it is on: the line is then the last it said in its own chat, or how it is.
	local said = one_line((main and main.preview) or nil) or agent_parts.mood_words(st.mood, st.offline)
	local tasks: { ds.AgentRowTask } = {}
	for _, c in st.tasks do
		if agents.lane(c) ~= "done" then
			table.insert(tasks, { id = c.id, title = if c.title ~= "" then c.title else locale.s("shell.sidebar.session.new_session"), status = task_status(c), time = c.updated })
		end
	end
	return {
		id = a.id,
		name = a.name,
		role = a.role,
		hue = agents.hue(a),
		emoji = if a.icon then a.icon.emoji else nil,
		image = if a.icon then a.icon.image else nil,
		chief = a.chief,
		status = agent_parts.status(a.id),
		time = if latest then latest.updated else nil,
		line = line,
		said = said,
		needs = st.needs,
		tasks = tasks,
	}
end
local agent_groups = ui.computed(function(): { ds.AgentRowGroup }
	local by: { [string]: { sessions.Chat } } = {}
	for _, c in sessions.now:get().chats do
		local of = c.agent_id
		if of then
			by[of] = by[of] or {}
			table.insert(by[of], c)
		end
	end
	local first: ds.AgentRowGroup = { key = "own", agents = {} }
	local named: { [string]: ds.AgentRowGroup } = {}
	local out: { ds.AgentRowGroup } = { first }
	for _, g in agents.groups:get() do
		local group: ds.AgentRowGroup = { key = `group:{g.id}`, title = g.name, agents = {} }
		named[g.id] = group
		table.insert(out, group)
	end
	for _, a in agents.live:get() do
		local item = agent_item(a, by[a.id] or {})
		local group = if a.chief then first else (a.groupId and named[a.groupId]) or first
		table.insert(group.agents, item)
	end
	local kept: { ds.AgentRowGroup } = {}
	for _, g in out do
		if #g.agents > 0 then
			table.insert(kept, g)
		end
	end
	return kept
end)
-- The team's agents, under their own heading below the person's: those with no group of the team's first, then each of the team's groups. Only while the team shows a list (`team_pages.kind`).
local team_groups = ui.computed(function(): { ds.AgentRowGroup }
	if team_pages.kind() ~= "list" then
		return {}
	end
	local first: ds.AgentRowGroup = { key = "team:own", agents = {} }
	local named: { [string]: ds.AgentRowGroup } = {}
	local out: { ds.AgentRowGroup } = { first }
	for _, g in team.groups:get() do
		local group: ds.AgentRowGroup = { key = `team-group:{g.id}`, title = g.name, agents = {} }
		named[g.id] = group
		table.insert(out, group)
	end
	for _, a in team_pages.listed:get() do
		local latest = 0
		for _, c in a.chats or {} do
			if not c.archived and (c.updated or 0) > latest then
				latest = c.updated or 0
			end
		end
		local group = (a.groupId and named[a.groupId]) or first
		table.insert(group.agents, {
			id = `team:{a.id}`,
			name = a.name,
			role = a.role,
			hue = agents.hue(a),
			emoji = if a.icon then a.icon.emoji else nil,
			image = if a.icon then a.icon.image else nil,
			status = team_pages.status_of(a),
			time = if latest > 0 then latest else nil,
			line = team_pages.standing(a),
			needs = team_pages.needing(a),
		})
	end
	local kept: { ds.AgentRowGroup } = {}
	for _, g in out do
		if #g.agents > 0 then
			table.insert(kept, g)
		end
	end
	return kept
end)
local agents_open = ui.persist("shell_sidebar_agents_open", {} :: { [string]: boolean })
local shared_compact = ui.persist("shell_sidebar_compact", true)
-- What of the agents is folded: the whole section, or one of its groups (`ds.AgentRow.ALL`, a group key).
local agents_folded = ui.persist("shell_sidebar_agents_folded", {} :: { [string]: boolean })
local function open_agent(id: string)
	local of_team = string.match(id, "^team:(.+)$")
	if of_team then
		route.team_agent(of_team)
	else
		route.agent(id)
	end
end
local function agent_selected(): string?
	local c = route.current:get()
	if c.name == "team_agent" and c.agent then
		return `team:{c.agent}`
	end
	return route.agent_open:get()
end
local function agent_menu(id: string): { any }?
	if string.match(id, "^team:") then
		return nil
	end
	local function to(tab: string?)
		return function()
			route.agent(id, tab)
		end
	end
	return {
		{ label = ui.t("agents.nav.tab.chat"):get(), icon = "chat-round-line", on_select = to(nil) },
		{ label = shortcuts.pin_label(id), icon = "pin", on_select = function() shortcuts.toggle(id) end },
		{ label = ui.t("agents.detail.new_task"):get(), icon = "plus", on_select = function()
			agent_head.hand_over(id)
		end },
		{ separator = true },
		{ label = ui.t("agents.detail.tasks"):get(), icon = "checklist", on_select = to("tasks") },
		{ label = ui.t("agents.detail.routines"):get(), icon = "clock-circle", on_select = to("routines") },
		{ label = ui.t("agents.nav.tab.profile"):get(), icon = "user-rounded", on_select = to("profile") },
	}
end
local agent_words = {
	title = function(): string
		return ui.t("agents.work.people"):get()
	end,
	new = function(): string
		return ui.t("agents.new"):get()
	end,
	empty = function(): string
		return ui.t("agents.nav.empty"):get()
	end,
	create = function(): string
		return ui.t("agents.empty.action"):get()
	end,
	says = function(a: ds.AgentRowAgent): string
		if string.match(a.id, "^team:") then
			return ""
		end
		return agent_head.says(a.id)
	end,
}
local RING = "$wavex.sidebar.solid"
local function agents_lead(compact: () -> boolean): Node
	return AgentRow.List {
		groups = function(): { ds.AgentRowGroup }
			return agent_groups:get()
		end,
		words = agent_words,
		selected = agent_selected,
		chat = function(): string?
			local c = route.current:get()
			return if c.name == "session" then c.session else nil
		end,
		compact = compact,
		expanded = agents_open,
		folded = agents_folded,
		fixed = true,
		on_open = open_agent,
		on_task = route.open_session,
		on_new = agent_head.new_agent,
		menu = agent_menu,
		ring = RING,
		loading = function(): boolean
			return roster.now:get().state ~= "ready"
		end,
	}
end
-- The key the team's section folds under, beside the person's own (`AgentRow.ALL`).
local TEAM_ALL = "team"
local function team_admin(): boolean
	local now = team.now:get()
	return now.access == "member" and now.admin
end
-- What an admin of the team does from its heading: its groups, behind "…", and a new agent of the team's, behind "+".
local function team_trail(): Node
	local menu_open = ui.use_state(false)
	team.watch_admin(function()
		menu_open:set(false)
	end)
	local more = ds.IconButton {
		id = "team-agents-more",
		icon = "more-horizontal",
		label = ui.t("common.more"),
		-- The xs step, 24 square: as tall as the heading's line.
		size = "md",
		tone = "quiet",
		on_click = function()
			menu_open:set(not menu_open:peek())
		end,
	}
	local menu = ui.menu(Menu.panel {
		open = menu_open,
		anchor = more,
		placement = { side = "bottom", align = "end", offset = 6 },
		w = 200,
		Menu.Group {
			Menu.Row {
				icon = "users-group-rounded",
				label = ui.t("agents.team.groups.title"),
				on_click = function()
					menu_open:set(false)
					team_pages.open_groups()
				end,
			},
		},
	})
	return ui.show(team_admin, function(): Node
		return ui.row {
			shrink = 0,
			items = "center",
			menu,
			ds.IconButton {
				id = "team-new-agent",
				icon = "plus",
				label = ui.t("agents.team.new"),
				size = "md",
				tone = "quiet",
				on_click = team_pages.new_agent,
			},
		}
	end)
end
local team_words = {
	title = team_pages.heading,
	new = function(): string
		return ui.t("agents.team.new"):get()
	end,
	empty = function(): string
		return ""
	end,
	create = function(): string
		return ""
	end,
	says = agent_words.says,
}
-- The team's agents under their own heading: the team by its name, how it stands beside it, what an admin starts there; in place of the agents, why there are none. Away without a team.
local function team_lead(compact: () -> boolean): Node
	return ui.show(team_pages.shown, function(): Node
		return ui.column { w_full = true, shrink = 0, pt = "$space.3", AgentRow.List {
			ids = { root = "team-agents", head = "team-agents-head", list = "team-agents-list", empty = "team-agents-empty" },
			all = TEAM_ALL,
			groups = function(): { ds.AgentRowGroup }
				return team_groups:get()
			end,
			words = team_words,
			selected = agent_selected,
			compact = compact,
			expanded = agents_open,
			folded = agents_folded,
			on_open = open_agent,
			on_task = route.open_session,
			ring = RING,
			loading = function(): boolean
				return team_pages.kind() == "loading"
			end,
			note = team_pages.note,
			trail = team_trail(),
			message = team_pages.message,
		} }
	end)
end
-- Where the row of agent `id` stands in the agents' view, from its top, and how tall it is: the person's own first, the team's under them with a gap between. Nothing while it isn't shown.
local function row_place(id: string, compact: boolean): (number?, number)
	local own = agent_groups:peek()
	local y, h = AgentRow.place_of(own, compact, agents_open:peek(), agents_folded:peek(), false, id)
	if y or not team_pages.shown() then
		return y, h
	end
	local top = AgentRow.height(own, compact, agents_open:peek(), roster.now:peek().state ~= "ready", agents_folded:peek(), false)
	top += ((ui.theme.get("space.3") :: number?) or 12)
	local ty, th = AgentRow.place_of(team_groups:peek(), compact, agents_open:peek(), agents_folded:peek(), TEAM_ALL, id)
	return if ty then top + ty else nil, th
end
-- The agents' view: the person's agents and the team's, scrolled on its own (the chats keep where they were), with the agent open in sight whenever another opens or the view comes back.
local agents_offset = ui.state("shell_sidebar_agents_offset", 0)
local function agents_view(): Node
	-- When the first-agent invitation fills the page there is no second
	-- invitation or empty heading to show in the sidebar.
	local function show_personal(): boolean
		return #agent_groups:get() > 0 or roster.now:get().state ~= "ready" or team_pages.shown()
	end
	local function compact(): boolean
		return shared_compact:get()
	end
	local box = ui.ref()
	-- How tall the view stands, as laid out: nothing while it is hidden, so coming back is heard.
	local view_h = ui.use_state(0)
	local shown_for: string? = nil
	ui.effect(function()
		local id = agent_selected()
		local key = if on_agents() and id then id else nil
		local view = view_h:get()
		if key == shown_for then
			return
		end
		if not key then
			shown_for = nil
			return
		end
		if view <= 0 then
			return
		end
		local y, h = row_place(key :: string, shared_compact:peek())
		if not y then
			-- Not listed yet (or folded away): tried again once it is.
			agent_groups:get()
			team_groups:get()
			return
		end
		shown_for = key
		local o = agents_offset:peek()
		if (y :: number) < o then
			agents_offset:set(y :: number)
		elseif (y :: number) + h > o + view then
			agents_offset:set((y :: number) + h - view)
		end
	end)
	-- How tall both sections stand, for the fades at its edges: the team's under the person's own with a gap between.
	local function tall(): number
		local c = shared_compact:get()
		if not show_personal() then return 0 end
		local h = AgentRow.height(agent_groups:get(), c, agents_open:get(), roster.now:get().state ~= "ready", agents_folded:get(), false)
		if team_pages.shown() then
			h += ((ui.theme.get("space.3") :: number?) or 12)
			h += AgentRow.height(team_groups:get(), c, agents_open:get(), team_pages.kind() == "loading", agents_folded:get(), TEAM_ALL)
		end
		return h
	end
	local FADE = 12
	return ui.scroll {
		id = "sidebar-agents-view",
		ref = box,
		on_resize = function(size: { w: number, h: number })
			if math.abs(view_h:peek() - size.h) >= 1 then
				view_h:set(size.h)
			end
		end,
		w_full = true,
		h_full = true,
		offset = agents_offset,
		-- As the chats' list fades where more is above or below.
		fade = function(): { number }
			local o = agents_offset:get()
			local el = box:peek()
			local over = math.max(0, tall() - (if el then el.height or 0 else 0))
			return { math.min(o, FADE), math.min(math.max(0, over - o), FADE) }
		end,
		ui.column {
			w_full = true,
			shrink = 0,
			pb = "$space.2",
			ui.show(show_personal, function() return agents_lead(compact) end),
			team_lead(compact),
		},
	}
end
local function agents_rail(): Node
	return AgentRow.Rail {
		groups = function(): { ds.AgentRowGroup }
			local all = table.clone(agent_groups:get())
			for _, g in team_groups:get() do
				table.insert(all, g)
			end
			return all
		end,
		selected = agent_selected,
		on_open = open_agent,
		ring = RING,
		says = agent_words.says,
	}
end

-- Top-level navigation shared by both workspaces. The keyboard focus
-- stays on the switch while the page and the sidebar change together.
local function side_switch(): Node
	local refs = { chats = ui.ref(), agents = ui.ref() } :: { [string]: any }
	local function tab(which: string, icon: any, key: string): Node
		local function selected(): boolean
			return side() == which
		end
		local function ink(): string
			return if selected() then "$text.primary" else "$text.secondary"
		end
		local function activate(to: string)
			route.switch_view(to)
			local el = refs[to]:peek()
			if el then el:focus() end
		end
		return ui.div {
			ref = refs[which], id = "sidebar-switch-" .. which, role = "radio",
			checked = selected, focusable = true,
			label = function(): string
				local n = agents.needing:get()
				return if which == "agents" and n > 0 then ui.t("shell.sidebar.side.agents_needing", { n = n }):get() else ui.t(key):get()
			end,
			-- Neutral: the chosen half wears the fill a chosen sidebar row wears, the other is quiet ink. No accent underline.
			grow = 1, min_w = 0, basis = 0, h = 28, relative = true, items = "center", justify = "center",
			cursor = "pointer", rounded = "$radius.lg",
			bg = function() return if selected() then "$wavex.selected.flat.bg" else "#00000000" end,
			hover = { bg = "$hover", color = "$text.primary" }, active = { bg = "$pressed" },
			focus = control.ring,
			on_click = function() activate(which) end,
			on_key = function(e)
				if e.key == "Enter" or e.key == " " then
					activate(which)
				elseif e.key == "Home" or e.key == "End" then
					activate(if e.key == "Home" then "chats" else "agents")
				elseif e.key == "ArrowRight" or e.key == "ArrowLeft" or e.key == "ArrowDown" or e.key == "ArrowUp" then
					activate(if which == "chats" then "agents" else "chats")
				else
					return false
				end
				return true
			end,
			ui.row {
				items = "center", justify = "center", gap = "$space.2", min_w = 0, w_full = true, color = ink,
				ds.Icon { name = icon, size = 14 },
				ui.text { ui.t(key), text_size = "$font.size.sm", weight = function() return if selected() then "$font.weight.medium" else "$font.weight.regular" end, color = ink, truncate = true, min_w = 0 },
				if which == "agents" then ui.show(function() return agents.needing:get() > 0 end, function()
					return ds.Count { n = function() return agents.needing:get() end, tone = "warning" }
				end) else nil,
			},
		}
	end
	return ui.column {
		w_full = true, shrink = 0, pb = "$space.2",
		ui.row {
			id = "sidebar-switch", role = "radiogroup", label = ui.t("shell.sidebar.side.label"),
			w_full = true, items = "center", gap = "$space.1",
			tab("chats", "chat-round-line", "shell.sidebar.chats"),
			tab("agents", "bot", "shell.sidebar.agents"),
		},
	}
end
-- The rail's: one button for each view, the one showing lit.
local function rail_switch(): Node
	local function one(which: string, icon: string, key: string): Node
		return ds.IconButton {
			id = `rail-switch-{which}`,
			icon = icon :: any,
			label = ui.t(key),
			tooltip = ui.t(key):get(),
			size = "md",
			tone = "quiet",
			lit = function(): boolean
				return side() == which
			end,
			on_click = function()
				route.switch_view(which)
			end,
		}
	end
	return ui.column {
		items = "center",
		gap = "$wavex.island.gap",
		role = "group",
		label = ui.t("shell.sidebar.side.label"),
		one("chats", "chat-round-line", "shell.sidebar.chats"),
		one("agents", "bot", "shell.sidebar.agents"),
	}
end

export type Props = {
	collapsed: State<boolean>,
	limit: (() -> number)?,
	direct: (() -> boolean)?,
	island: boolean?,
	top: number?,
	card: boolean?,
}

local shared = {
	compact = shared_compact,
	organize = ui.persist("shell_sidebar_organize", { "project", "device" } :: any),
	organize_order = ui.persist("shell_sidebar_organize_order", { "project", "device" }),
	sort = ui.persist("shell_sidebar_sort", "updated"),
	width = ui.persist("shell_sidebar_width", fit.SIDEBAR_DEFAULT),
	details = {
		branch = ui.persist("shell_sidebar_show_branch", true),
		pr = ui.persist("shell_sidebar_show_pr", true),
		harness = ui.persist("shell_sidebar_show_harness", true),
		project_icon = ui.persist("shell_sidebar_show_project_icon", true),
		location = ui.persist("shell_sidebar_show_location", true),
		archived = ui.persist("shell_sidebar_show_archived", false),
		project_filter = ui.persist("shell_sidebar_show_project_filter", false),
		empty_projects = ui.persist("shell_sidebar_show_empty_projects", false),
		keep_active = ui.persist("shell_sidebar_keep_active", true),
	},
	expanded = ui.state("shell_sidebar_expanded", {} :: { [string]: boolean }),
	project = ui.persist("shell_sidebar_project", nil :: string?),
	places = ui.state("shell_places", { pinned = {}, sections = {} } :: sessions.Places),
	selected = ui.state("shell_selected", nil :: string?),
	marked = ui.state("shell_sidebar_marked", {} :: { [string]: boolean }),
	offset = ui.state("shell_sidebar_offset", 0),
	folded = ui.persist("shell_sidebar_folded", {} :: { [string]: boolean }),
}

local function same(a: any, b: any): boolean
	if type(a) ~= "table" or type(b) ~= "table" then
		return a == b
	end
	for k, v in a do
		if not same(v, b[k]) then
			return false
		end
	end
	for k in b do
		if a[k] == nil then
			return false
		end
	end
	return true
end

local function plain(p: sessions.Places): sessions.Places
	local sections = {}
	for _, s in p.sections do
		table.insert(sections, { id = s.id, name = s.name, sessions = table.clone(s.sessions) })
	end
	return { pinned = table.clone(p.pinned), sections = sections }
end

local heard: sessions.Places? = nil
local sent: sessions.Places? = nil
local sent_at = 0
local ANSWER_MS = 5000
ui.effect(function()
	local theirs = plain(sessions.places:get())
	if heard and same(theirs, heard) then
		return
	end
	heard = theirs
	if sent then
		if same(theirs, sent) then
			sent = nil
		elseif ui.now() - sent_at < ANSWER_MS then
			return
		else
			sent = nil
		end
	end
	if not same(theirs, plain(shared.places:peek())) then
		shared.places:set(theirs)
	end
end)
local last_placed: sessions.Places? = nil
ui.effect(function()
	local mine = plain(shared.places:get())
	if sessions.now:peek().state ~= "ready" then
		return
	end
	if (heard and same(mine, heard)) or (last_placed and same(mine, last_placed)) then
		return
	end
	sent, sent_at, last_placed = mine, ui.now(), mine
	sessions.place(mine)
end)
ui.effect(function()
	local sections = sessions.places:get().sections
	local mine = shared.folded:peek()
	local next: { [string]: boolean }? = nil
	for _, s in sections do
		local folded = s.collapsed == true
		if (mine[s.id] == true) ~= folded then
			next = next or table.clone(mine)
			;(next :: any)[s.id] = if folded then true else nil
		end
	end
	if next then
		shared.folded:set(next)
	end
end)
ui.effect(function()
	local mine = shared.folded:get()
	for _, s in sessions.now:peek().places.sections do
		local folded = mine[s.id] == true
		if folded ~= (s.collapsed == true) then
			sessions.collapse(s.id, folded)
		end
	end
end)
local made = false
ui.effect(function()
	local id = shared.selected:get()
	if not made then
		made = true
		return
	end
	local compared = compare_rows.id_of(id)
	if compared then
		compare_rows.toggle(compared, true)
		route.compare(compared)
		return
	end
	if id and id ~= route.chat:peek().session then
		route.open_session(id)
	end
end)
ui.effect(function()
	local here = route.chat:get()
	local s = if here.name == "compare" and here.page then `{compare_rows.PREFIX}{here.page}` else here.session
	if shared.selected:peek() ~= s then
		shared.selected:set(s)
	end
end)

local settled = false
ui.effect(function()
	route.current:get()
	if settled and next(shared.marked:peek()) ~= nil then
		shared.marked:set({})
	end
	settled = true
end)

local function devices(): ({ [string]: string }, string?)
	local names: { [string]: string } = {}
	local here: string? = nil
	local here_id = sessions.here:get()
	for _, d in sessions.devices:get() do
		names[d.id] = boxes.called(d)
		if d.here or d.id == here_id then
			here = d.name
		end
	end
	return names, here
end

local function name_of(names: { [string]: string }, device: string): string
	-- A Box just made is on no list of devices yet.
	return names[device] or (if boxes.is_box(device) then boxes.device_name(device) else locale.s("shell.sidebar.unknown_device"))
end

local function device_named(name: string, project: string?): string?
	local now = sessions.now:peek()
	-- Beside chats that run in Boxes a new one gets a Box too, its own, on the same computer.
	local place = boxes.place_named(name, project)
	if place then
		return place
	end
	local own: string? = nil
	for _, p in now.projects do
		if p.id == project then
			own = p.device
		end
	end
	local first, cloud = nil :: string?, nil :: string?
	for _, d in now.devices do
		if d.name == name then
			if d.id == own then
				return d.id
			elseif d.cloud then
				cloud = cloud or d.id
			else
				first = first or d.id
			end
		end
	end
	return first or cloud
end

local NO_PROJECT = "none"
local asks = ui.shared("chat.asks", {} :: { [string]: string })
local ASKED: { [string]: string } = { approval = "approval", question = "input" }
local function asked_under(c: sessions.Chat, asked: { [string]: string }): string?
	if next(asked) == nil then
		return nil
	end
	local found: string? = nil
	for _, child in sessions.children(c.id) do
		local ask = asked[child.id]
		if child.child_kind == "subagent" and ask then
			if ask == "approval" then
				return "approval"
			elseif c.status == nil or c.status == "done" or c.status == "waiting" then
				found = "input"
			end
		end
	end
	return found
end

local KNOWN = { working = true, waiting = true, input = true, approval = true, failed = true, done = true, woke = true, idle = true }
local filter = ui.shared("sidebar.filter", nil :: any)
local filter_by = ui.shared("sidebar.filter_by", nil :: any)
type Narrow = { statuses: { [string]: boolean }, words: { string }, by: string }
local narrow = ui.computed(function(): Narrow?
	local f = filter:get()
	if type(f) ~= "table" or type(f.statuses) ~= "table" then
		return nil
	end
	local statuses: { [string]: boolean } = {}
	local words: { string } = {}
	for _, w in f.statuses do
		if type(w) == "string" and KNOWN[w] and not statuses[w] then
			statuses[w] = true
			table.insert(words, w)
		end
	end
	if #words == 0 then
		return nil
	end
	local named = filter_by:get()
	local by = if type(named) == "string" and named ~= "" then string.sub(named, 1, 40) else locale.s("shell.sidebar.filter.a_plugin")
	return { statuses = statuses, words = words, by = by }
end)
local function say(word: string): string
	return locale.s(`shell.sidebar.filter.state.{word}`)
end

local function only_project(): string?
	if not shared.details.project_filter:get() then
		return nil
	end
	local id = shared.project:get()
	if not id then
		return nil
	end
	for _, p in sessions.projects:get() do
		if p.id == id then
			return id
		end
	end
	return nil
end
ui.effect(function()
	if not shared.details.project_filter:get() and shared.project:peek() ~= nil then
		shared.project:set(nil)
	end
end)

local made_rows: { [string]: { [string]: any } } = {}
local function kept(row: { [string]: any }): { [string]: any }
	local was = made_rows[row.id]
	if was then
		local same = true
		for k, v in row do
			if was[k] ~= v then
				same = false
				break
			end
		end
		if same then
			for k in was do
				if row[k] == nil then
					same = false
					break
				end
			end
		end
		if same then
			return was
		end
	end
	made_rows[row.id] = row
	return row
end

local function checkouts_of(p: any, all: { any }): { any }
	local out: { any } = {}
	for _, q in all do
		if q.id == p.id or (p.repository and q.repository == p.repository) then
			table.insert(out, q)
		end
	end
	table.sort(out, function(a: any, b: any): boolean
		local x, y = a.created or math.huge, b.created or math.huge
		if x ~= y then
			return x < y
		end
		return a.id < b.id
	end)
	return out
end
local function oldest_checkout(p: any, all: { any }): any
	return checkouts_of(p, all)[1]
end
local function checkout_here(id: string?): string?
	local now = sessions.now:peek()
	for _, p in now.projects do
		if p.id == id then
			for _, q in checkouts_of(p, now.projects) do
				if q.device == now.here then
					return q.id
				end
			end
		end
	end
	return id
end

route.narrowed_project(function(): string?
	if not shared.details.project_filter:peek() then
		return nil
	end
	local id = shared.project:peek()
	for _, p in sessions.now:peek().projects do
		if p.id == id then
			return checkout_here(id)
		end
	end
	return nil
end)

type Groups = { list: { ds.SidebarProject }, of: { [string]: string } }
local groups = ui.computed(function(): Groups
	local all = sessions.now:get().projects
	local out: Groups = { list = {}, of = {} }
	local seen: { [string]: boolean } = {}
	for _, p in all do
		local first = oldest_checkout(p, all)
		out.of[p.id] = first.id
		if not seen[first.id] then
			seen[first.id] = true
			local l = route.look(first.id) or { hue = route.hue(first.id) }
			table.insert(out.list, { id = first.id, name = first.name, hue = l.hue, src = l.src, emoji = l.emoji, sessions = {} })
		end
	end
	table.insert(out.list, { id = NO_PROJECT, name = locale.s("shell.sidebar.chats"), icon = "side-chat", sessions = {} })
	return out
end)

local servers = require("@app/screens/shell/project_servers").for_groups(function()
	return groups:get().of
end)

local shelf = ui.computed(function(): { any }
	local names = devices()
	local of = groups:get().of
	local out = {}
	for _, c in sessions.archived:get() do
		table.insert(out, {
			id = c.id,
			title = c.title,
			time = c.updated,
			created = c.created,
			agent = c.agent,
			harness = c.harness,
			agent_icon = c.agent_icon,
			device = name_of(names, c.device),
			branch = c.branch,
			project = (c.project and of[c.project]) or NO_PROJECT,
		})
	end
	return out
end)

local projects = ui.computed(function(): { ds.SidebarProject }
	local now = sessions.now:get()
	local asked = asks:get()
	local only = narrow:get()
	local just = only_project()
	local names = devices()
	local out: { ds.SidebarProject } = {}
	local by: { [string]: ds.SidebarProject } = {}
	local made: { [string]: ds.SidebarProject } = {}
	local all = groups:get()
	for _, g in all.list do
		local group = table.clone(g)
		group.sessions = {}
		made[g.id] = group
		if g.id ~= NO_PROJECT then
			table.insert(out, group)
		end
	end
	for id, group in all.of do
		by[id] = made[group]
	end
	local loose = made[NO_PROJECT]
	local just_group = if just then by[just] else nil
	-- An agent's chats stand under its row in the agents' section, not again among the projects'.
	local of_agent: { [string]: boolean } = {}
	for _, a in agents.live:get() do
		of_agent[a.id] = true
	end
	local listed: { [any]: boolean } = {}
	for _, c in now.chats do
		local group = if c.project then by[c.project] else nil
		if group then
			listed[group] = true
		end
	end
	local archived: { [any]: boolean } = {}
	for _, c in now.archived or {} do
		local group = if c.project then by[c.project] else nil
		if group then
			archived[group] = true
			if not listed[group] and group ~= just_group then
				group.empty = true
			end
		end
	end
	for _, group in out do
		if not listed[group] and not archived[group] and group ~= just_group then
			group.unused = true
		end
	end
	-- A comparison's chats stand under its one row.
	local compared = compare_rows.pass(now.chats)
	for _, c in now.chats do
		if c.agent_id and of_agent[c.agent_id] then
			continue
		end
		if just and not (just_group and c.project and by[c.project] == just_group) then
			continue
		end
		local group = (c.project and by[c.project]) or loose
		local status = ASKED[asked[c.id] or ""] or asked_under(c, asked) or c.status
		local act = activity.on:get()
		if act and c.woke and (status == nil or status == "done") then
			status = "woke"
		end
		if only and not only.statuses[status or "idle"] then
			continue
		end
		local on_shelf = activity.shelf(c, status)
		local rank = if act then activity.rank(c, on_shelf) else nil
		for _, r in compared:rows(c, {
			id = c.id,
			title = c.title,
			status = status :: any,
			time = if on_shelf == "asleep" and c.sleep_until then activity.wakes_in(c.sleep_until) else c.updated,
			shelf = on_shelf,
			rank = rank,
			created = c.created,
			agent = c.agent :: any,
			device = name_of(names, c.device),
			box = if boxes.is_box(c.device) then boxes.device_name(c.device) else nil,
			branch = c.branch,
			subagents = (c.running_subagents or 0) + (c.working_side_chats or 0),
		}) do
			table.insert(group.sessions, kept(r) :: any)
		end
	end
	if #loose.sessions > 0 then
		table.insert(out, loose)
	end
	if only then
		local kept: { ds.SidebarProject } = {}
		for _, g in out do
			if #g.sessions > 0 then
				table.insert(kept, g)
			end
		end
		return kept
	end
	return out
end)

local ALL = "::all"
local function project_filter(): Node
	local chosen = ui.computed(function(): string
		return only_project() or ALL
	end)
	local value = {
		get = function(_): string
			return chosen:get()
		end,
		peek = function(_): string
			return chosen:peek()
		end,
		set = function(_, v: string)
			shared.project:set(if v == ALL then nil else v)
		end,
	}
	return ui.show(
		function(): boolean
			return shared.details.project_filter:get()
		end,
		ui.div {
			id = "sidebar-project-filter",
			w_full = true,
			shrink = 0,
			ds.Dropdown {
				value = value :: any,
				icon = "folder",
				search = function(): string
					return locale.s("shell.sidebar.project_filter.search")
				end,
				actions = {
					{
						label = ui.t("shell.sidebar.project_filter.new_project") :: any,
						icon = "plus",
						on_click = function()
							local add: any = boundary.load("@app/screens/shell/add_project")
							if add then
								add.open()
							end
						end,
					},
				},
				items = function(): { any }
					local out: { any } = { { value = ALL, label = locale.s("shell.sidebar.project_filter.all_projects"), icon = "folder-with-files" } }
					local all = sessions.projects:get()
					local seen: { [string]: boolean } = {}
					for _, p in all do
						local first = oldest_checkout(p, all)
						if not seen[first.id] then
							seen[first.id] = true
							local l = route.look(first.id) or { hue = route.hue(first.id) }
							table.insert(out, { value = first.id, label = first.name, hue = l.hue, src = l.src, emoji = l.emoji, project = first.id })
						end
					end
					return out
				end,
			},
		}
	)
end

local function filter_notice(): Node
	local function says(): string
		local only = narrow:get()
		if not only then
			return ""
		end
		local names: { string } = {}
		for _, w in only.words do
			table.insert(names, say(w))
		end
		local list = if #names == 1
			then names[1]
			else locale.s("shell.sidebar.filter.list_last", {
				rest = table.concat(names, locale.s("shell.sidebar.filter.list_sep"), 1, #names - 1),
				last = names[#names],
			})
		return locale.s("shell.sidebar.filter.notice", { by = only.by, list = list })
	end
	return ui.show(
		function(): boolean
			return narrow:get() ~= nil
		end,
		ui.row {
			id = "sidebar-filter",
			w_full = true,
			shrink = 0,
			px = "$space.2",
			gap = "$space.2",
			items = "start",
			ui.text { says, grow = 1, min_w = 0, wrap = true, text_size = "$font.size.xs", color = "$text.tertiary" },
			ds.Link {
				ui.t("shell.sidebar.filter.show_all") :: any,
				tone = "quiet",
				size = "sm",
				on_click = function()
					filter:set(nil)
				end,
			},
		}
	)
end

type User = { id: string?, name: string }
local function user(): User
	local u = auth.user:get()
	if u then
		local name = if u.first_name then (u.first_name :: string):match("^%s*(.-)%s*$") else nil
		local fallback = if PrivateText.hidden:get() then locale.s("shell.sidebar.you") else u.email
		local settings_store: any = boundary.load("@app/screens/settings/store")
		local avatar = if settings_store then settings_store.photo_file(settings_store.photo()) else ""
		return { id = u.id, name = if name and name ~= "" then name else fallback, avatar = if avatar ~= "" then avatar else nil }
	end
	if auth.state:get() == "restoring" then
		return { name = "" }
	end
	return { name = locale.s("shell.sidebar.local") }
end

local star: () -> Node
local CONNECTION: { [string]: string } = {
	unsaved = "shell.sidebar.connection.unsaved",
	offline = "shell.sidebar.connection.offline",
	reconnecting = "shell.sidebar.connection.reconnecting",
}
local function connection(): string?
	local c: any = sessions.connection:get()
	return if type(c) == "string" and CONNECTION[c] then c else nil
end
local function connection_line(): Node
	return ui.show(
		function(): boolean
			return connection() ~= nil
		end,
		ui.row {
			id = "connection-line",
			w_full = true,
			shrink = 0,
			pr = "$space.2",
			pb = "$space.2",
			items = "center",
			-- Its sign in the rows' glyph slot, its words where every row's start.
			ui.row {
				shrink = 0,
				w = ui.raw(30, "a sidebar row's glyph slot (ds/sidebar's SLOT)"),
				items = "center",
				justify = "center",
				ui.presence(function(): string
					return if connection() == "reconnecting" then "ring" else "dot"
				end, function(glyph: string): Node
					if glyph == "ring" then
						return ui.div { shrink = 0, status.StatusIcon { kind = "connecting", size = 10 } }
					end
					return ui.div { shrink = 0, w = 5, h = 5, rounded = "$radius.full", bg = "$warning" }
				end),
			},
			ds.FadeText {
				function(): string
					local key = CONNECTION[connection() or ""]
					return if key then locale.s(key) else ""
				end,
				grow = 1,
				text_size = "$font.size.xs",
				color = "$text.tertiary",
			},
		}
	)
end

local function foot_notes(): Node
	local notice_h = ui.use_state(0)
	return ui.column {
		w_full = true,
		shrink = 0,
		connection_line(),
		boundary.screen(boundary.named("shell.boundary.screen.voice"), "@app/screens/shell/voice", function(voice): Node
			return voice.Row()
		end, { pass = true }),
		ui.div {
			w_full = true,
			on_resize = function(size)
				if notice_h:peek() ~= size.h then
					notice_h:set(size.h)
				end
			end,
			boundary.screen(boundary.named("shell.boundary.screen.update_notice"), "@app/screens/engine/update", function(update): Node
				return update.Notice()
			end, { pass = true }),
		},
		ui.div {
			w_full = true,
			mt = function(): any
				return if notice_h:get() > 0 then "$wavex.list.gap" else 0
			end,
			star(),
		},
	}
end

local REPO = "https://github.com/lucabmn/wavex"
local starred = ui.persist("shell_star_banner_dismissed", false)
function star(): Node
	local function away()
		starred:set(true)
	end
	return ui.show(
		function(): boolean
			return not starred:get()
		end,
		ui.row {
			id = "star-banner",
			role = "link",
			label = ui.t("shell.sidebar.star"),
			-- A quiet row like the sidebar's own: glyph in the row's 30 slot, words where every row's start, tertiary ink. No wash.
			w_full = true,
			h = ui.raw(30, "a sidebar row's height (ds/sidebar's SLOT)"),
			shrink = 0,
			pr = "$space.1",
			items = "center",
			rounded = "$radius.lg",
			hover = { bg = "$hover", color = "$text.secondary" },
			color = "$text.tertiary",
			cursor = "pointer",
			focusable = true,
			focus = control.ring,
			on_key = function(e)
				if e.key == "Enter" or e.key == " " then
					ui.invoke("open_url", REPO)
					away()
					return true
				end
				return false
			end,
			on_click = function()
				ui.invoke("open_url", REPO)
				away()
			end,
			context_menu = require("@ds/links").outside_menu(function(): string
				return REPO
			end, function()
				ui.invoke("open_url", REPO)
				away()
			end),
			ui.row { shrink = 0, w = ui.raw(30, "a sidebar row's glyph slot (ds/sidebar's SLOT)"), h_full = true, items = "center", justify = "center", ds.Icon { name = "star", size = 16 } },
			ui.text { ui.t("shell.sidebar.star"), grow = 1, min_w = 0, truncate = true, text_size = "$font.size.sm" },
			ui.div {
				theme = { wavex = { icon_button = { radius = control.nest("$radius.lg", 3) } } },
				ds.IconButton { icon = "close", label = ui.t("common.dismiss"), tooltip = locale.s("common.dismiss"), size = "md", tone = "quiet", on_click = away },
			},
		}
	)
end

local renaming = ui.state("shell_renaming", nil :: string?)
local rename_open = ui.state("shell_rename_open", false)
local renaming_row = ui.state("shell_renaming_row", nil :: string?)
local deleting = ui.state("shell_deleting_ids", {} :: { string })
local delete_open = ui.state("shell_delete_open", false)
local delete_of = ui.state("shell_delete_of", 1)
local delete_subagents = ui.state("shell_delete_subagents", 0)
local delete_sides = ui.state("shell_delete_sides", 0)
local sleep_custom = ui.state("shell_sleep_custom_ids", {} :: { string })
local sleep_custom_at = ui.state("shell_sleep_custom_at", nil :: number?)
local sleep_custom_open = ui.state("shell_sleep_custom_open", false)
local new_title = ui.state("shell_rename_title", "")

local function chat(id: string): sessions.Chat?
	local now = sessions.now:peek()
	for _, c in now.chats do
		if c.id == id then
			return c
		end
	end
	for _, list in (now :: any).children or {} do
		for _, c in list do
			if c.id == id then
				return c :: any
			end
		end
	end
	return nil
end

local function is_side(id: string): boolean
	for _, c in sessions.now:peek().chats do
		if c.id == id then
			return false
		end
	end
	return chat(id) ~= nil
end

local function put(ids: { string }, where: string?)
	local p = plain(shared.places:peek())
	local function after(list: { string }, here: boolean): { string }
		local out: { string } = {}
		for _, id in list do
			if here or not table.find(ids, id) then
				table.insert(out, id)
			end
		end
		for _, id in if here then ids else {} do
			if not table.find(out, id) then
				table.insert(out, id)
			end
		end
		return out
	end
	p.pinned = after(p.pinned, where == "pinned")
	for _, s in p.sections do
		s.sessions = after(s.sessions, where == s.id)
	end
	shared.places:set(p)
end
local function all_in(ids: { string }, list: { string }): boolean
	for _, id in ids do
		if not table.find(list, id) then
			return false
		end
	end
	return true
end

local M = {}

M.user = user
M.account = {
	on_user = function()
		route.settings("profile")
	end,
	user_open = function(): boolean
		local c = route.current:get()
		return c.name == "settings" and c.page == "profile"
	end,
	on_settings = function()
		local c = route.current:peek()
		if c.name == "settings" and c.page ~= "profile" then
			route.leave_settings()
		else
			route.settings(if c.name == "settings" then "general" else nil)
		end
	end,
	settings_open = function(): boolean
		local c = route.current:get()
		return c.name == "settings" and c.page ~= "profile"
	end,
	on_usage = function()
		route.toggle_usage()
	end,
	usage_open = function(): boolean
		return route.usage_open()
	end,
}


M.options = shared
local sidebar_view = ui.shared("sidebar.view", {} :: { [string]: any })
ui.effect(function()
	local v = shared.organize:get()
	if type(v) ~= "table" then
		shared.organize:set(ds_session_row.levels(v))
	end
end)
ui.effect(function()
	local details: { [string]: any } = {}
	for name, st in shared.details :: any do
		details[name] = (st :: any):get()
	end
	local v = {
		compact = shared.compact:get(),
		organize = ds_session_row.levels(shared.organize:get()),
		sort = shared.sort:get(),
		details = details,
	}
	if not same(v, sidebar_view:peek()) then
		sidebar_view:set(v)
	end
end)
M.order = ui.state("shell_sidebar_order", {} :: { string })
local held = ui.modifiers
local mac = string.find(ui.shortcut_text("cmd"), "⌘", 1, true) ~= nil
local primary = if mac then held.meta else held.control
local other = if mac then held.control else held.meta
local pressed = ui.state("shell_jump_hints_pressed", false)
ui.effect(function()
	local _ = { held.meta:get(), held.shift:get(), held.control:get(), held.alt:get() }
	if pressed:peek() then
		pressed:set(false)
	end
end)
function M.key_pressed(digit: boolean?)
	if primary:peek() and not digit and not pressed:peek() then
		pressed:set(true)
	end
end
M.jump_hints = ui.state("shell_jump_hints", false)
ui.effect(function()
	local alone = primary:get() and not (held.shift:get() or other:get() or held.alt:get())
	local show = alone
		and not pressed:get()
		and ui.window.active:get() ~= false
		and not view.palette:get()
	if not show then
		if M.jump_hints:peek() then
			M.jump_hints:set(false)
		end
		return
	end
	if not M.jump_hints:peek() then
		M.jump_hints:set(true)
	end
end)
export type Card = { id: string, x: number, y: number, w: number, h: number }
M.card = ui.state("shell_session_card", nil :: Card?)
fit.sidebar_width(function(): number
	return shared.width:get()
end)

function M.archive(id: string)
	-- A comparison's row is no chat: its chats are put away from its page.
	if compare_rows.id_of(id) then
		return
	end
	if route.current:peek().session == id then
		route.new_chat()
	end
	sessions.archive(id)
end

local function copy(text: string?, what: string)
	if text then
		ui.clipboard.write(text)
		ds.toast.show { title = locale.s("shell.sidebar.copied", { what = what }), tone = "success" }
	end
end
local function encoded(v: string): string
	return (string.gsub(v, "[^%w%-_%.~]", function(c: string): string
		return string.format("%%%02X", string.byte(c))
	end))
end

M.pin = function(id: string)
	local pinned = table.find(shared.places:peek().pinned, id) ~= nil
	put({ id }, if pinned then nil else "pinned")
end

local function sections_menu(ids: { string }): { any }
	local into: { any } = { { heading = locale.s("shell.sidebar.menu.sections") } }
	for _, s in shared.places:peek().sections do
		local here = all_in(ids, s.sessions)
		table.insert(into, {
			label = s.name,
			icon = "folder",
			checked = function(): boolean
				return here
			end,
			on_select = function()
				put(ids, if here then nil else s.id)
			end,
		})
	end
	table.insert(into, { separator = true })
	table.insert(into, {
		label = locale.s("shell.sidebar.menu.new_section"),
		icon = "plus",
		on_select = function()
			local sid = `section-{os.time()}-{math.random(1, 1e6)}`
			local now = plain(shared.places:peek())
			table.insert(now.sections, { id = sid, name = locale.s("shell.sidebar.menu.new_section"), sessions = {} })
			shared.places:set(now)
			put(ids, sid)
		end,
	})
	return into
end
local function copies_menu(c: sessions.Chat): { any }
	local copies: { any } = {
		{
			label = locale.s("shell.sidebar.menu.path"),
			icon = "folder",
			disabled = if c.cwd then nil else locale.s("shell.sidebar.menu.no_folder"),
			on_select = function()
				copy(c.cwd, locale.s("shell.sidebar.menu.path"))
			end,
		},
	}
	table.insert(copies, {
		label = locale.s("shell.sidebar.menu.wavex_link"),
		icon = "arrow-up-right",
		on_select = function()
			sessions.link(c.id):after(function(link: any)
				copy(if type(link) == "string" then link else nil, locale.s("shell.sidebar.menu.wavex_link"))
			end, function()
				ds.toast.show { title = locale.s("shell.sidebar.menu.link_not_ready"), tone = "danger" }
			end)
		end,
	})
	if c.harness == "codex" and c.harness_session then
		table.insert(copies, {
			label = locale.s("shell.sidebar.menu.codex_link"),
			icon = "arrow-up-right",
			on_select = function()
				copy(`codex://threads/{encoded(c.harness_session :: string)}`, locale.s("shell.sidebar.menu.codex_link"))
			end,
		})
	end
	if c.harness_session then
		table.insert(copies, {
			label = locale.s("shell.sidebar.menu.harness_session_id"),
			icon = "document",
			on_select = function()
				copy(c.harness_session, locale.s("shell.sidebar.menu.harness_session_id"))
			end,
		})
	end
	table.insert(copies, {
		label = locale.s("shell.sidebar.menu.session_id"),
		icon = "document",
		on_select = function()
			copy(c.id, locale.s("shell.sidebar.menu.session_id"))
		end,
	})
	return copies
end
local function sleep_entry(chats: { sessions.Chat }): any
	local ids: { string } = {}
	local awake = false
	for _, c in chats do
		table.insert(ids, c.id)
		awake = awake or not c.sleep_until
	end
	if not awake then
		return {
			label = locale.s("shell.activity.wake"),
			icon = "sun",
			on_select = function()
				for _, id in ids do
					activity.wake(id)
				end
			end,
		}
	end
	local times: { any } = {}
	for _, p in activity.presets() do
		table.insert(times, {
			label = locale.s("shell.activity.sleep.choice", { name = p.label, when = p.detail }),
			on_select = function()
				for _, id in ids do
					activity.sleep(id, p.until_at)
				end
			end,
		})
	end
	table.insert(times, { separator = true })
	table.insert(times, {
		label = locale.s("shell.activity.sleep.custom"),
		on_select = function()
			local d = os.date("*t") :: any
			sleep_custom:set(ids)
			sleep_custom_at:set(activity.local_time({ year = d.year, month = d.month, day = d.day + 1, hour = 9, min = 0, sec = 0 }))
			sleep_custom_open:set(true)
		end,
	})
	return { label = locale.s("shell.activity.sleep.title"), icon = "moon", submenu = times }
end
local function stop_waiting_entry(chats: { sessions.Chat }): any
	local waiting: { string } = {}
	for _, c in chats do
		if c.status == "waiting" then
			for _, w in c.waiting or {} do
				if w.kind == "process" then
					table.insert(waiting, c.id)
					break
				end
			end
		end
	end
	if #waiting == 0 then
		return false
	end
	return {
		label = locale.s("shell.activity.stop_waiting"),
		icon = "close-circle",
		on_select = function()
			for _, id in waiting do
				sessions.stop_waiting(id):after(function() end, function()
					ds.toast.show { title = locale.s("shell.activity.stop_waiting_failed"), tone = "danger" }
				end)
			end
		end,
	}
end
local function stop_delegated_entry(chats: { sessions.Chat }): any
	local waiting: { string } = {}
	for _, c in chats do
		if c.status == "waiting" then
			for _, w in c.waiting or {} do
				if w.kind == "chat" then
					table.insert(waiting, c.id)
					break
				end
			end
		end
	end
	if #waiting == 0 then
		return false
	end
	return {
		label = locale.s("shell.activity.stop_delegated"),
		icon = "stop",
		on_select = function()
			for _, id in waiting do
				sessions.stop(id):after(function() end, function()
					ds.toast.show { title = locale.s("shell.activity.stop_delegated_failed"), tone = "danger" }
				end)
			end
		end,
	}
end
local function ask_delete(ids: { string })
	local subagents, sides, left = 0, 0, #ids
	local function heard(with: any)
		subagents += tonumber(with and with.subagents) or 0
		sides += tonumber(with and with.sides) or 0
		left -= 1
		if left == 0 then
			delete_subagents:set(subagents)
			delete_sides:set(sides)
			deleting:set(ids)
			delete_of:set(#ids)
			delete_open:set(true)
		end
	end
	for _, id in ids do
		sessions.deleted_with(id):after(heard, function()
			heard(nil)
		end)
	end
end

local function menu_of(wanted: { string }): { any }?
	local compared = if #wanted == 1 then compare_rows.id_of(wanted[1]) else nil
	if compared then
		return compare_rows.menu(compared, route.compare)
	end
	local ids: { string } = {}
	local chats: { sessions.Chat } = {}
	local busy = 0
	for _, id in wanted do
		local c = chat(id)
		if c then
			table.insert(ids, id)
			table.insert(chats, c)
			busy += if c.status == "working" or c.status == "waiting" then 1 else 0
		end
	end
	if #ids == 0 then
		return nil
	end
	local one = if #ids == 1 then chats[1] else nil
	local side = one ~= nil and is_side(one.id)
	local pinned = all_in(ids, shared.places:peek().pinned)
	local all: { any } = {
		one ~= nil and {
			label = locale.s("common.rename"),
			icon = "pen",
			on_select = function()
				M.rename(ids[1])
			end,
		},
		not side and {
			label = locale.s(if pinned then "shell.sidebar.menu.unpin" else "shell.sidebar.menu.pin"),
			icon = "pin",
			shortcut = if one then "cmd+shift+p" else nil,
			on_select = function()
				put(ids, if pinned then nil else "pinned")
			end,
		},
		one ~= nil and {
			label = locale.s("common.copy"),
			icon = "copy",
			submenu = copies_menu(one),
		},
		not side and not activity.on:peek() and {
			label = locale.s("shell.sidebar.menu.move_to"),
			icon = "folder-with-files",
			submenu = sections_menu(ids),
		},
		not side and activity.on:peek() and sleep_entry(chats),
		stop_waiting_entry(chats),
		stop_delegated_entry(chats),
	}
	local in_box = if one then box_menu.entries(one.id, one.device) else {}
	-- "Move to…" another of the person's devices, for one chat of theirs.
	for _, e in (if one and not side then move.entries(one.id, one.device) else {}) do
		table.insert(in_box, e)
	end
	if #in_box > 0 then
		table.insert(all, { separator = true })
		for _, e in in_box do
			table.insert(all, e)
		end
	end
	local with_box = false
	for _, id in ids do
		with_box = with_box or boxes.of_chat(id) ~= nil
	end
	for _, e in {
		{ separator = true },
		{
			label = locale.s("common.archive"),
			icon = "archive-minimalistic",
			disabled = if busy == 0
				then nil
				elseif one then locale.s("shell.sidebar.menu.archive_working")
				else locale.s("shell.sidebar.menu.archive_working_some", { n = busy }),
			on_select = function()
				for _, id in ids do
					M.archive(id)
				end
			end,
		},
		{
			label = locale.s(if with_box then "boxes.menu.delete" else "shell.sidebar.menu.delete"),
			icon = "trash-bin-minimalistic",
			danger = true,
			on_select = function()
				ask_delete(ids)
			end,
		},
	} :: { any } do
		table.insert(all, e)
	end
	local entries: { any } = {}
	for _, e in all do
		if e then
			table.insert(entries, e)
		end
	end
	local menus: { extend: ((entries: { any }, kind: string, context: { [string]: any }) -> { any })? }? =
		boundary.load("@app/screens/plugins/menus")
	local extend = menus and menus.extend
	if extend and one then
		return extend(entries, "session", { id = one.id })
	end
	return entries
end
local function menu(id: string): { any }?
	return menu_of({ id })
end

M.session_menu = menu

local project_acting = ui.state("shell_project_acting", nil :: string?)
local project_remove_open = ui.state("shell_project_remove_open", false)
local project_remove_chosen = ui.state("shell_project_remove_chosen", {} :: { [string]: boolean })
local function project_of(id: string?): sessions.Project?
	for _, p in sessions.projects:get() do
		if p.id == id then
			return p
		end
	end
	return nil
end
local function project_menu(id: string): { any }?
	local p = project_of(id)
	if not p then
		return nil
	end
	local entries: { any } = {
		{
			label = locale.s("settings.projects.git.share"),
			icon = "laptop",
			on_select = function()
				require("@app/screens/settings/project_git").open(p, true)
			end,
		},
		{
			label = locale.s("shell.sidebar.menu.edit_project"),
			icon = "pen",
			on_select = function()
				M.edit_project(id)
			end,
		},
		{
			label = locale.s("shell.sidebar.menu.remove"),
			icon = "trash-bin-minimalistic",
			danger = true,
			on_select = function()
				local now = sessions.now:peek()
				local chosen: { [string]: boolean } = {}
				for _, q in checkouts_of(p, now.projects) do
					if q.device == now.here then
						chosen[q.id] = true
					end
				end
				project_remove_chosen:set(chosen)
				project_acting:set(id)
				project_remove_open:set(true)
			end,
		},
	}
	servers.add_entries(id, entries)
	return entries
end
local function project_dialogs(): Node
	local function acting_checkouts(): { any }
		local p = project_of(project_acting:get())
		return if p then checkouts_of(p, sessions.projects:get()) else {}
	end
	local function device_of(q: any): string
		for _, d in sessions.now:peek().devices do
			if d.id == q.device then
				return d.name
			end
		end
		return locale.s("shell.sidebar.project.its_device")
	end
	local function chats_in(id: string): number
		local n = 0
		for _, c in sessions.now:peek().chats do
			if c.project == id then
				n += 1
			end
		end
		return n
	end
	local function removing(): string
		local id = project_acting:get()
		local p = project_of(id)
		local name = if p then p.name else locale.s("shell.sidebar.project.this_project")
		local n = 0
		for _, c in sessions.now:get().chats do
			if c.project == id then
				n += 1
			end
		end
		local device = locale.s("shell.sidebar.project.its_device")
		for _, d in sessions.devices:get() do
			if p and d.id == p.device then
				device = d.name
			end
		end
		return locale.s("shell.sidebar.project.removing", { name = name, n = n, device = device })
	end
	return ui.column {
		ui.presence(function(): string?
			return if project_editor_used:get() then "editor" else nil
		end, function(): Node
			return project_editor().Dialog()
		end),
		require("@app/screens/settings/project_git").dialog(true),
		ds.Dialog {
			open = project_remove_open,
			title = ui.t("shell.sidebar.project.remove_title") :: any,
			tone = "danger",
			size = "sm",
			confirm = {
				label = ui.t("common.remove") :: any,
				on_click = function()
					local id = project_acting:peek()
					project_acting:set(nil)
					if not id then
						return
					end
					local going: { string } = { id }
					local list = acting_checkouts()
					if #list > 1 then
						going = {}
						for _, q in list do
							if project_remove_chosen:peek()[q.id] then
								table.insert(going, q.id)
							end
						end
					end
					for _, gone in going do
						local shown = route.session:peek()
						if route.chat:peek().project == gone or (shown and shown.project == gone) then
							route.new_chat()
						end
						project_calls.delete(gone):after(function() end, function(err: any)
							ds.toast.show { title = locale.s("shell.sidebar.project.couldnt_remove"), body = if type(err) == "string" then err else nil, tone = "danger" }
						end)
					end
				end,
			},
			ui.presence(function(): string
				return if #acting_checkouts() > 1 then "several" else "one"
			end, function(kind: string): Node
				if kind == "one" then
					return ui.text { removing, w_full = true, wrap = true, text_size = "$font.size.md", line_height = 20, color = "$text.secondary" }
				end
				return ui.column {
					w_full = true,
					gap = "$space.3",
					ui.text {
						function(): string
							local p = project_of(project_acting:get())
							return locale.s("shell.sidebar.project.removing_where", { name = if p then p.name else "" })
						end,
						w_full = true,
						wrap = true,
						text_size = "$font.size.md",
						line_height = 20,
						color = "$text.secondary",
					},
					ui.each(ui.computed(acting_checkouts), function(q: any): Node
						return ds.Checkbox {
							label = device_of(q),
							description = locale.s("shell.sidebar.project.checkout", { n = chats_in(q.id), path = q.path }),
							value = function(): boolean
								return project_remove_chosen:get()[q.id] == true
							end,
							on_change = function(on: boolean)
								local next = table.clone(project_remove_chosen:peek())
								next[q.id] = if on then true else nil
								project_remove_chosen:set(next)
							end,
						}
					end, {
						key = function(q: any): string
							return q.id
						end,
					}),
				}
			end, { w_full = true }),
		},
	}
end

local function title_of(c: sessions.Chat?): string
	return if c and c.title ~= "" then (string.gsub(c.title, "%s+", " ")) else locale.s("shell.sidebar.session.new_session")
end
local function delete_dialog(): Node
	local function says(): string
		local first, of = deleting:get()[1], delete_of:get()
		local will = if of == 1
			then locale.s("shell.sidebar.session.will_delete", { title = title_of(if first then chat(first) else nil) })
			else locale.s("shell.sidebar.session.will_delete_some", { n = of })
		local subagents, sides = delete_subagents:get(), delete_sides:get()
		local also = if subagents > 0 and sides > 0
			then locale.s("shell.sidebar.session.also_deletes_both", { of = of, subagents = subagents, sides = sides })
			elseif subagents > 0 then locale.s("shell.sidebar.session.also_deletes_subagents", { of = of, n = subagents })
			elseif sides > 0 then locale.s("shell.sidebar.session.also_deletes_side", { of = of, n = sides })
			else nil
		local said = if also then locale.s("shell.sidebar.session.will_delete_with", { will = will, also = also }) else will
		local lost = box_menu.lost(deleting:get())
		return if lost then `{said}\n\n{lost}` else said
	end
	return ds.Dialog {
		open = delete_open,
		title = function(): string
			local of = delete_of:get()
			if of == 1 and box_menu.lost(deleting:get()) then
				return locale.s("boxes.delete.title")
			end
			return if of == 1 then locale.s("shell.sidebar.session.delete_title") else locale.s("shell.sidebar.session.delete_title_some", { n = of })
		end,
		tone = "danger",
		size = "sm",
		confirm = {
			label = ui.t("common.delete") :: any,
			on_click = function()
				local ids = deleting:peek()
				deleting:set({})
				for _, id in ids do
					local title = title_of(chat(id))
					if route.current:peek().session == id then
						route.new_chat()
					end
					sessions.delete(id):after(function() end, function(err: any)
						ds.toast.show {
							title = locale.s("shell.sidebar.session.couldnt_delete", { title = title }),
							body = if type(err) == "string" and err ~= "" then err else nil,
							tone = "warning",
						}
					end)
				end
			end,
		},
		ui.text { says, w_full = true, wrap = true, text_size = "$font.size.md", line_height = 20, color = "$text.secondary" },
	}
end

local function sleep_dialog(): Node
	return ds.Dialog {
		open = sleep_custom_open,
		title = ui.t("shell.activity.sleep.custom_title") :: any,
		body = function(): string
			local at = sleep_custom_at:get()
			if not at then
				return ""
			end
			return locale.s("shell.activity.sleep.until_when", {
				day = locale.weekday(at),
				date = locale.month_day(at),
				time = locale.clock(at),
			})
		end,
		size = "sm",
		confirm = {
			label = ui.t("shell.activity.sleep.title") :: any,
			on_click = function()
				local ids, at = sleep_custom:peek(), sleep_custom_at:peek()
				sleep_custom:set({})
				sleep_custom_open:set(false)
				if at and at > os.time() then
					for _, id in ids do
						activity.sleep(id, at)
					end
				end
			end,
		},
		build = function(): Node
			return ds.DatePicker {
				id = "sleep-custom",
				value = sleep_custom_at,
				min = function(): number
					return os.time() + 60
				end,
				label = ui.t("shell.activity.sleep.custom_title") :: any,
			}
		end,
	}
end

local function rename_dialog(): Node
	local function done()
		local id = renaming:peek()
		local title = string.match(new_title:peek(), "^%s*(.-)%s*$") or ""
		renaming:set(nil)
		rename_open:set(false)
		if id and title ~= "" then
			sessions.rename(id, string.sub(title, 1, 200))
		end
	end
	return ds.Dialog {
		open = rename_open,
		title = ui.t("shell.sidebar.session.rename_title") :: any,
		size = "sm",
		confirm = { label = ui.t("common.rename") :: any, on_click = done },
		ds.TextField { value = new_title, label = ui.t("shell.sidebar.session.name"), placeholder = function(): string
			return locale.s("shell.sidebar.session.name_placeholder")
		end, select_on_focus = true, w_full = true },
	}
end

M.Sidebar = ui.component(function(props: Props): Node
	if not props.island then
		M.card:set(nil)
	end
	local card = not props.island and props.card ~= false
	local bar = ds.Sidebar {
		compact = shared.compact,
		organize = shared.organize :: any,
		organize_order = shared.organize_order,
		sort = shared.sort :: any,
		details = shared.details,
		places = shared.places :: any,
		width = shared.width,
		default_width = fit.SIDEBAR_DEFAULT,
		shown = if card then view.sidebar_shown else nil,
		before = if card then 5 else nil,
		on_reset = function()
			view.seam_reset:set(view.seam_reset:peek() + 1)
		end,
		collapsed = props.collapsed,
		limit = props.limit,
		direct = props.direct,
		loading = function(): boolean
			return sessions.state:get() ~= "ready"
		end,
		unreachable = function(): boolean
			return sessions.state:get() == "offline"
		end,
		-- The list comes from the engine: when it hasn't answered for long, starting it again is the way to ask again.
		on_retry = function()
			local update: any = boundary.load("@app/screens/engine/update")
			if update then
				update.call_restart():after(function() end, function(err: any)
					print(`wavex-zgx: the engine didn't restart: {err}`)
				end)
			end
		end,
		island = props.island,
		selected = shared.selected,
		projects = projects,
		here = function(): string?
			local _, here = devices()
			return here
		end :: any,
		user = user,
		top = props.top,
		card = card,
		on_new = function(project: string?, device: string?)
			route.new_chat(if device then project else checkout_here(project), if device then device_named(device, project) else nil)
		end,
		on_archive = M.archive,
		archived = shelf,
		known = function(): { ds.SidebarProject }
			return groups:get().list
		end :: any,
		activity = activity.on,
		on_activity_settings = function()
			route.settings("activity")
		end,
		on_unarchive = function(id: string)
			sessions.unarchive(id)
		end,
		pages = pages,
		on_page = open_page,
		page_open = page_open,
		lead = shortcuts.Lead,
		lead_height = shortcuts.height,
		switch = side_switch,
		alt = agents_view,
		alt_shown = on_agents,
		rail_switch = if props.island then rail_switch else nil,
		rail_lead = if props.island then agents_rail else nil,
		on_search = function()
			view.palette:set(true)
		end,
		on_user = M.account.on_user,
		user_open = M.account.user_open,
		on_settings = M.account.on_settings,
		settings_open = M.account.settings_open,
		on_usage = M.account.on_usage,
		usage_open = M.account.usage_open,
		menu = menu,
		marked = if props.island then nil else shared.marked,
		menu_many = menu_of,
		project_menu = project_menu,
		project_server = servers.badge,
		narrowed = function(): boolean
			return narrow:get() ~= nil
		end,
		notice = if props.island
			then nil
			else ui.column { w_full = true, gap = "$wavex.list.gap", project_filter(), filter_notice() },
		tip = if props.island then nil else foot_notes(),
		offset = if props.island then nil else shared.offset,
		folded = if props.island then nil else shared.folded,
		expanded = if props.island then nil else shared.expanded,
		order =if props.island then nil else M.order,
		jump_hints = if props.island
			then nil
			else function(): boolean
				return M.jump_hints:get()
			end,
		renaming_session = if props.island then nil else renaming_row,
		on_card = if props.island
			then nil
			else function(c: Card?)
				M.card:set(c)
			end,
		on_rename = function(id: string, title: string)
			sessions.rename(id, string.sub(title, 1, 200))
		end,
	}
	if props.island then
		return bar
	end
	local holder: { [any]: any } = {
		id = "shell-sidebar",
		hook = "shell.sidebar",
		h_full = true,
		shrink = 0,
		relative = true,
		pl = if card
			then function(): number
				local shown = view.sidebar_shown:get()
				return ui.raw(math.min(5, shown), "the window's gap before its card")
			end
			else nil,
	}
	if card then
		table.insert(holder, ui.div { absolute = true, left = 0, top = 0, w = ui.raw(5, "the window's gap"), h = ui.raw(42, "the top bar"), window_drag = true })
	end
	table.insert(holder, bar)
	table.insert(holder, rename_dialog())
	table.insert(holder, delete_dialog())
	table.insert(holder, sleep_dialog())
	table.insert(holder, project_dialogs())
	-- An agent's dialogs (a new one, a task for one), at hand wherever the sidebar is.
	table.insert(holder, agent_head.Dialogs())
	table.insert(holder, move.Dialog())
	table.insert(holder, require("@app/screens/chat/goal").Dialog())
	return ui.div(holder)
end)

function M.edit_project(id: string, start: { [string]: any }?, also: { string }?)
	project_editor().open(id, start, also)
	project_editor_used:set(true)
end

function M.rename(id: string)
	if table.find(M.order:peek(), id) then
		renaming_row:set(id)
		return
	end
	local c = chat(id)
	if c then
		new_title:set(c.title)
		renaming:set(id)
		rename_open:set(true)
	end
end
M.width = shared.width

return setmetatable(M, {
	__call = function(_, props: Props): Node
		return M.Sidebar(props)
	end,
})
