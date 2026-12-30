-- The command palette (⌘K, or the sidebar's Search): the design system's (ds.CommandPalette) over the main window, finding any session across your projects (archi

local CommandPalette = require("@ds/command_palette")
local material = require("@ds/material")
local locale = require("@ds/locale")
local toast = require("@ds/toast")
local sessions = require("@account/sessions")
local boxes = require("@account/boxes")
local team = require("@account/team")
local roster = require("@account/roster")
local route = require("@app/screens/shell/route")
local view = require("@app/screens/shell/view")
local fit = require("@app/screens/shell/fit")
local appearance = require("@app/screens/shell/appearance")
local onboarding_state = require("@app/screens/onboarding/state")
local settings = require("@app/screens/shell/settings")
local boundary = require("@app/screens/shell/boundary")
local paths = require("@app/screens/files/paths")
local files_api = require("@app/screens/files/api")
local templates = require("@app/screens/templates/state")
local themes = require("@app/screens/themes/state")
local keys = require("@app/screens/shell/keys")
local host = require("@app/screens/settings/host")
local prs = require("@app/screens/shell/palette_prs")

local recent = ui.persist("shell_palette_recent", {} :: { string })

type Item = any

local function session_items(): { Item }
	local now = sessions.now:get()
	local projects: { [string]: sessions.Project } = {}
	for _, p in now.projects do
		projects[p.id] = p
	end
	local devices: { [string]: string } = {}
	for _, d in now.devices do
		devices[d.id] = boxes.called(d)
	end
	local pinned: { [string]: boolean } = {}
	for _, id in now.places.pinned do
		pinned[id] = true
	end
	local out: { Item } = {}
	local function add(c: sessions.Chat, archived: boolean)
		local p = if c.project then projects[c.project] else nil
		table.insert(out, {
			id = `session:{c.id}`,
			label = c.title,
			section = locale.s("shell.palette.sessions"),
			session = {
				status = c.status,
				time = c.updated,
				agent = c.agent,
				project = if p then p.name else nil,
				project_id = if p then p.id else nil,
				hue = if p then (route.look(p.id) or { hue = route.hue(p.id) }).hue else nil,
				src = if p then (route.look(p.id) or {}).src else nil,
				emoji = if p then (route.look(p.id) or {}).emoji else nil,
				branch = c.branch,
				device = devices[c.device] or (if boxes.is_box(c.device) then boxes.device_name(c.device) else nil),
				box = boxes.is_box(c.device),
				archived = archived,
			},
			pinned = pinned[c.id],
			verb = locale.s("shell.palette.open"),
			run = function()
				route.open_session(c.id)
			end,
			alt = if archived
				then {
					label = locale.s("shell.palette.unarchive"),
					run = function()
						sessions.unarchive(c.id)
					end,
				}
				else nil,
		})
	end
	for _, c in now.chats do
		add(c, false)
	end
	for _, c in now.archived or {} do
		add(c, true)
	end
	-- The person's chats with the team's agents: named by their agent, and opened as the team's.
	for _, a in team.agents:get() do
		for _, c in a.chats or {} do
			local agent, chat = a, c
			table.insert(out, {
				id = `team:{chat.id}`,
				label = if chat.title ~= "" then chat.title else ui.t("agents.team.chat.untitled"):get(),
				section = locale.s("shell.palette.sessions"),
				session = {
					status = chat.status,
					time = chat.updated,
					project = agent.name,
					hue = if agent.icon then agent.icon.hue else nil,
					emoji = if agent.icon then agent.icon.emoji else nil,
					archived = chat.archived,
				},
				verb = locale.s("shell.palette.open"),
				run = function()
					route.open_team_chat(chat.id, agent.id)
				end,
			})
		end
	end
	return out
end

local function projects_page(): any
	return {
		id = "projects",
		title = locale.s("shell.palette.new_chat_in"),
		placeholder = locale.s("shell.palette.search_projects"),
		items = function(): { Item }
			local out: { Item } = {}
			for _, p in sessions.projects:get() do
				table.insert(out, {
					id = `project:{p.id}`,
					label = p.name,
					section = locale.s("shell.palette.projects"),
					project = p.id,
					hue = (route.look(p.id) or { hue = route.hue(p.id) }).hue,
					src = (route.look(p.id) or {}).src,
					emoji = (route.look(p.id) or {}).emoji,
					keywords = p.path,
					verb = locale.s("shell.palette.start"),
					run = function()
						route.new_chat(p.id)
					end,
				})
			end
			table.insert(out, {
				id = "project:none",
				label = locale.s("shell.palette.no_project"),
				section = locale.s("shell.palette.projects"),
				icon = "chat-round-line",
				verb = locale.s("shell.palette.start"),
				run = function()
					route.new_chat("none")
				end,
			})
			return out
		end,
		empty = { title = locale.s("shell.palette.no_projects") },
	}
end

local function theme_page(): any
	local items: { Item } = {}
	local schemes: { { value: onboarding_state.Appearance, label: string } } = {
		{ value = "system", label = locale.s("shell.palette.scheme.system") },
		{ value = "light", label = locale.s("shell.palette.scheme.light") },
		{ value = "dark", label = locale.s("shell.palette.scheme.dark") },
	}
	for _, o in schemes do
		local value, label = o.value, o.label
		table.insert(items, {
			id = `theme:{value}`,
			label = label,
			section = locale.s("shell.palette.theme"),
			checked = function(): boolean
				return appearance.scheme:get() == value
			end,
			run = function()
				appearance.scheme:set(value)
			end,
		})
	end
	return { id = "theme", title = locale.s("shell.palette.theme"), items = items }
end

local function template_items(): { Item }
	local out: { Item } = {}
	for _, t in templates.list:get() do
		local id = t.id
		table.insert(out, {
			id = `template:{id}`,
			label = locale.s("shell.palette.use_template", { name = t.name }),
			section = locale.s("shell.palette.templates"),
			scope = "settings",
			icon = "gallery",
			keywords = `template interface {t.description or ""}`,
			verb = locale.s("shell.palette.use"),
			checked = function(): boolean
				for _, now in templates.list:get() do
					if now.id == id then
						return now.active
					end
				end
				return false
			end,
			run = function()
				templates.use(id)
			end,
		})
	end
	return out
end

local function theme_items(): { Item }
	local out: { Item } = {}
	for _, e in themes.entries:get() do
		local id = e.id
		local function now(): any
			for _, it in themes.entries:get() do
				if it.id == id then
					return it
				end
			end
			return nil
		end
		table.insert(out, {
			id = `use-theme:{id}`,
			label = locale.s("shell.palette.use_theme", { name = e.name }),
			section = locale.s("shell.palette.themes"),
			scope = "settings",
			icon = "palette-search",
			keywords = "theme colours colors palette",
			verb = locale.s("shell.palette.use"),
			checked = function(): boolean
				local it = now()
				return it ~= nil and themes.full(it)
			end,
			run = function()
				local it = now()
				if it then
					themes.use(it)
				end
			end,
		})
	end
	return out
end

local menu_commands = ui.shared("app.menu_commands", {} :: { any })
local LISTED: { [string]: boolean } = {
	["shell.new_chat"] = true,
	["shell.new_project"] = true,
	["shell.archive"] = true,
	["shell.toggle_sidebar"] = true,
	["shell.settings"] = true,
	["shell.reload"] = true,
	["shell.reload_interface"] = true,
	["shell.palette"] = true,
	["shell.office"] = true,
	["shell.tasks"] = true,
	["shell.devices"] = true,
	["shell.usage"] = true,
}
local DEFAULT_INTERFACE = "wavex.use-wavex-template"
local function command_items(): { Item }
	local out: { Item } = {}
	for _, c in menu_commands:get() do
		local id = c.id :: string
		if not LISTED[id] then
			local default = id == DEFAULT_INTERFACE
			table.insert(out, {
				id = `menu:{id}`,
				label = if default then locale.s("shell.palette.default_interface") else c.title,
				section = locale.s(if default then "shell.palette.templates" else "shell.palette.commands"),
				icon = if default then "gallery" else nil,
				shortcut = c.key,
				keywords = if default then "template interface safe revert" else c.menu,
				verb = locale.s("shell.palette.run"),
				run = function()
					host.invoke("app.run_menu_command", id)
				end,
			})
		end
	end
	return out
end

local function opened_files(session: any, project: any): { string }
	local state: any = boundary.load("@app/screens/panel/state")
	local files: any = boundary.load("@app/screens/files")
	local out: { string } = {}
	if not state or not files then
		return out
	end
	local key = state.key(session, project)
	if not key then
		return out
	end
	local s = state.of(key)
	local by: { [string]: any } = {}
	for _, t in s.tabs do
		by[t.id] = t
	end
	local order: { string } = table.clone(s.visited or {})
	for _, t in s.tabs do
		if not table.find(order, t.id) then
			table.insert(order, t.id)
		end
	end
	for _, id in order do
		local t = by[id]
		if t and t.kind == "files" then
			local path = (files.tab_file and files.tab_file(t.id)) or t.path
			if type(path) == "string" and not table.find(out, path) then
				table.insert(out, path)
			end
		end
	end
	return out
end

local function search_files(query: string): any
	local project, session = route.project:peek(), route.session:peek()
	local target = if session then paths.target_of(project, session) else nil
	if not target then
		return nil
	end
	local opener: any = boundary.load("@app/screens/panel")
	local recent = query == ""
	local function open_at(path: string, at: { line: number, column: number }?)
		if opener and opener.open_file and session then
			opener.open_file(session, path, project, at)
		end
	end
	return {
		after = function(_, ok: (any) -> (), fail: ((any) -> ())?)
			local names: { Item } = {}
			local inside: { Item } = {}
			local function tell()
				local out = table.clone(names)
				for _, it in inside do
					table.insert(out, it)
				end
				ok(out)
			end
			files_api.search(target, query):after(function(found: any)
				local listed: { [string]: boolean } = {}
				local function add(path: string)
					if listed[path] or #names >= 50 then
						return
					end
					listed[path] = true
					table.insert(names, {
						id = `file:{path}`,
						label = paths.base_name(path),
						section = locale.s(if recent then "shell.palette.recent_files" else "shell.palette.files"),
						scope = "files",
						named = true,
						icon = "document",
						hint = string.match(path, "^(.*)/[^/]*$"),
						keywords = path,
						verb = locale.s("shell.palette.open"),
						run = function()
							open_at(path)
						end,
					})
				end
				if recent then
					for _, path in opened_files(session, project) do
						add(path)
					end
				end
				for _, f in (if type(found) == "table" then found else {}) do
					if not f.dir and type(f.path) == "string" then
						add(f.path :: string)
					end
				end
				tell()
			end, function(err: any)
				if fail then
					fail(err)
				end
			end)
			if recent or not files_api.search_content then
				return
			end
			local waits = { 500, 1000, 2000 }
			local function look(tries: number)
				files_api.search_content(target, query, { limit = 100, per_file = 3 }):after(function(found: any)
					inside = {}
					for _, m in (if type(found) == "table" and type(found.matches) == "table" then found.matches else {}) do
						if type(m.path) == "string" and type(m.line) == "number" then
							local path, line, column = m.path :: string, m.line :: number, (m.column or 1) :: number
							table.insert(inside, {
								id = `line:{path}:{line}`,
								label = string.match(tostring(m.text or ""), "^%s*(.-)%s*$") or "",
								section = locale.s("shell.palette.in_files"),
								scope = "files",
								icon = "document",
								hint = `{paths.base_name(path)}:{line}`,
								keywords = path,
								verb = locale.s("shell.palette.open"),
								run = function()
									open_at(path, { line = line, column = column })
								end,
							})
						end
					end
					tell()
					if type(found) == "table" and found.indexing and waits[tries] then
						ui.after(waits[tries], function()
							look(tries + 1)
						end)
					end
				end, function() end)
			end
			look(1)
		end,
	}
end

local function page_title(id: string, title: string): string
	local of = (settings :: any).title_of
	return if type(of) == "function" then of(id, title) else title
end

local function root(): { Item }
	local out: { Item } = {
		{
			id = "a-new",
			label = locale.s("shell.palette.new_chat"),
			section = locale.s("shell.palette.actions"),
			icon = "pen-new-square",
			shortcut = "cmd+n",
			keywords = "session start",
			run = function()
				route.new_chat()
			end,
		},
		{ id = "a-new-in", label = locale.s("shell.palette.new_chat_in"), section = locale.s("shell.palette.actions"), icon = "folder", keywords = "project session start", page = projects_page },
		{
			id = "a-project",
			label = locale.s("shell.palette.new_project"),
			section = locale.s("shell.palette.actions"),
			icon = "folder",
			shortcut = "cmd+shift+n",
			keywords = "add folder repository clone",
			page = function(): any
				local add: any = boundary.load("@app/screens/shell/add_project")
				return if add then add.page() else nil
			end,
		},
		{
			id = "a-sidebar",
			label = locale.s("shell.palette.toggle_sidebar"),
			section = locale.s("shell.palette.actions"),
			icon = "list",
			shortcut = "cmd+b",
			run = function()
				fit.toggle_sidebar()
			end,
		},
		-- The sidebar's two views, without a key of their own: the switch over the list does the same.
		{
			id = "a-show-chats",
			label = locale.s("shell.palette.show_chats"),
			section = locale.s("shell.palette.actions"),
			icon = "chat-round-line",
			keywords = "sidebar projects view",
			run = function()
				route.switch_view("chats")
			end,
		},
		{
			id = "a-show-agents",
			label = locale.s("shell.palette.show_agents"),
			section = locale.s("shell.palette.actions"),
			icon = "users-group-rounded",
			keywords = "sidebar office team view",
			run = function()
				route.switch_view("agents")
			end,
		},
	}
	-- The agents' pages, and each agent: its chat, or its profile while it has none.
	local go = ui.t("agents.nav.go"):get()
	for _, p in {
		{ id = "g-office", key = "agents.work.overview", icon = "users-group-rounded", shortcut = "cmd+shift+o", words = "agents office team", run = route.office },
		{ id = "g-needs", key = "agents.tabs.inbox", icon = "bell", words = "agents inbox review questions", run = route.needs_you },
		{ id = "g-tasks", key = "agents.nav.tasks", icon = "checklist", words = "agents board kanban", run = route.tasks },
		{ id = "g-devices", key = "agents.tabs.devices", icon = "laptop", words = "agents computers machines", run = route.devices },
		{ id = "g-usage", key = "usage.title", icon = "chart", words = "usage activity tokens limits plan quota credits", run = route.usage },
	} do
		table.insert(out, { id = p.id, label = ui.t(p.key):get(), section = go, icon = p.icon, shortcut = p.shortcut, keywords = p.words, run = p.run })
	end
	if #roster.agents:get() > 0 then
		table.insert(out, {
			id = "g-routines",
			label = locale.s("shell.palette.routines"),
			section = go,
			icon = "calendar",
			keywords = "routines schedule automation github trigger every morning cron skipped failed",
			run = function()
				route.routines()
			end,
		})
	end
	for _, a in roster.agents:get() do
		if not a.archived then
			local id = a.id
			table.insert(out, {
				id = `g-agent-{id}`,
				label = a.name,
				section = go,
				hue = if a.icon then a.icon.hue else nil,
				emoji = if a.icon then a.icon.emoji else nil,
				keywords = `agent {a.role or ""}`,
				run = function()
					route.agent(id)
				end,
			})
		end
	end
	local open = route.current:get()
	-- A new chat tried on several models (screens/chat/compare_pick), where its device compares.
	local chat_shared: any = boundary.load("@app/screens/chat/shared")
	if open.name == "home" and chat_shared and chat_shared.compare_offered:get() then
		table.insert(out, {
			id = "a-compare",
			label = locale.s("shell.palette.compare"),
			section = locale.s("shell.palette.actions"),
			icon = "split-columns",
			keywords = "compare several models side by side try",
			run = function()
				chat_shared.compare_ask:set(chat_shared.compare_ask:peek() + 1)
			end,
		})
	end
	if open.name == "session" and open.session then
		local id = open.session :: string
		for _, c in sessions.now:get().chats do
			if c.id == id and c.status ~= "working" then
				table.insert(out, {
					id = "a-archive",
					label = locale.s("shell.palette.archive_session"),
					section = locale.s("shell.palette.actions"),
					icon = "archive-minimalistic",
					shortcut = "cmd+shift+a",
					keywords = "thread",
					run = function()
						local sidebar: any = boundary.load("@app/screens/shell/sidebar")
						if sidebar then
							sidebar.archive(id)
						end
					end,
				})
			end
		end
		table.insert(out, {
			id = "a-copy-markdown",
			label = locale.s("shell.palette.copy_markdown"),
			section = locale.s("shell.palette.actions"),
			icon = "copy",
			keywords = "export transcript thread clipboard md share",
			run = function()
				local export: any = boundary.load("@app/screens/chat/export")
				if export then
					export.copy_open(id)
				end
			end,
		})
		-- Your last message, edited where it stands (screens/chat/rewind), where its device can.
		local rewind: any = boundary.load("@app/screens/chat/rewind")
		if rewind then
			local rp = rewind.props_for(function(): string?
				return id
			end)
			if rewind.last(rp) then
				table.insert(out, {
					id = "a-edit-last",
					label = locale.s("shell.palette.edit_last"),
					section = locale.s("shell.palette.actions"),
					icon = "pen",
					shortcut = "shift+up",
					keywords = "rewind edit change resend undo message",
					run = function()
						rewind.edit_last(rp)
					end,
				})
			end
		end
		-- Its pull request: review it, look after it or stop (screens/shell/palette_prs).
		for _, e in prs.actions(id) do
			table.insert(out, e)
		end
		-- "Move chat to Studio", one row for each device the chat can go to.
		local move: any = boundary.load("@app/screens/chat/move")
		if move then
			for _, c in sessions.now:get().chats do
				if c.id == id then
					for _, e in move.palette(id, c.device) do
						e.section = locale.s("shell.palette.actions")
						table.insert(out, e)
					end
					local goal: any = boundary.load("@app/screens/chat/goal")
					for _, e in (if goal then goal.palette(id, c.device) else {}) do
						e.section = locale.s("shell.palette.actions")
						table.insert(out, e)
					end
				end
			end
		end
	end
	local function key_of(id: string): string?
		local combo = keys.combo(id)
		return if combo ~= "" then combo else nil
	end
	table.insert(out, {
		id = "a-reload",
		label = locale.s("shell.palette.reload_wavex"),
		section = locale.s("shell.palette.app"),
		icon = "restart",
		shortcut = key_of("shell.reload"),
		keywords = "reload restart relaunch refresh quit app",
		run = function()
			host.invoke("app.relaunch")
		end,
	})
	table.insert(out, {
		id = "a-reload-interface",
		label = locale.s("shell.palette.reload_interface"),
		section = locale.s("shell.palette.app"),
		icon = "refresh",
		shortcut = key_of("shell.reload_interface"),
		keywords = "reload refresh scripts ui window",
		run = function()
			host.invoke("app.reload_interface")
		end,
	})
	table.insert(out, {
		id = "a-clear-history",
		label = locale.s("shell.palette.clear_history"),
		section = locale.s("shell.palette.app"),
		icon = "trash-bin-minimalistic",
		keywords = "prompts sent recall arrow up forget privacy",
		run = function()
			local history: any = boundary.load("@app/screens/chat/history")
			if history then
				history.clear()
				toast.show { title = locale.s("shell.palette.history_cleared") }
			end
		end,
	})
	for _, id in settings.pages:get() do
		local page = settings.page(id)
		if page then
			table.insert(out, {
				id = `g-settings-{id}`,
				label = if id == "general"
					then locale.s("shell.palette.settings")
					else locale.s("shell.palette.settings_page", { title = page_title(id, page.title) }),
				section = locale.s("shell.palette.go_to"),
				scope = "settings",
				icon = page.icon or "settings-minimalistic",
				shortcut = if id == "general" then "cmd+," else nil,
				keywords = "preferences",
				verb = locale.s("shell.palette.open"),
				run = function()
					route.settings(id)
				end,
			})
		end
	end
	table.insert(out, { id = "t-theme", label = locale.s("shell.palette.theme"), section = locale.s("shell.palette.settings"), scope = "settings", icon = "palette-search", keywords = "dark light appearance", page = theme_page })
	table.insert(out, { id = "t-frosted", label = locale.s("shell.palette.frosted_glass"), section = locale.s("shell.palette.settings"), icon = "moon", keywords = "material translucent opaque window appearance", toggle = material.frosted })
	for _, t in template_items() do
		table.insert(out, t)
	end
	for _, t in theme_items() do
		table.insert(out, t)
	end
	for _, c in command_items() do
		table.insert(out, c)
	end
	for _, s in session_items() do
		table.insert(out, s)
	end
	for _, p in prs.items() do
		table.insert(out, p)
	end
	return out
end

-- What typed words become when nothing else is what they're after, or with Tab: a new chat in the project at hand, the words in its field to send.
local function new_chat_with(query: string): Item?
	local words = string.match(query, "^%s*(.-)%s*$") or ""
	if words == "" then
		return nil
	end
	local project = route.project:peek()
	return {
		id = "a-new-with",
		label = words,
		said = locale.s("shell.palette.new_chat_with", { words = words }),
		section = locale.s("shell.palette.new_chat"),
		icon = "pen-new-square",
		hint = if project and project.name ~= ""
			then locale.s("shell.palette.new_chat_in_project", { name = project.name })
			else locale.s("shell.palette.new_chat_no_project"),
		shortcut = "tab",
		verb = locale.s("shell.palette.start"),
		run = function()
			if project then
				route.new_chat(project.id)
			else
				route.new_chat()
			end
			-- Into the new chat's draft (its key is ""), after what it already holds.
			local shared: any = boundary.load("@app/screens/chat/shared")
			if shared and shared.set_draft_of and shared.peek_text_of then
				local had = shared.peek_text_of("")
				shared.set_draft_of("", "text", if string.find(had, "%S") then `{had}\n\n{words}` else words)
			end
		end,
	}
end

return function(): Node
	-- The pull requests of every device's chats, asked each time the palette opens; it never waits for them.
	ui.effect(function()
		if view.palette:get() then
			prs.load()
		end
	end)
	return ui.div {
		id = "shell-palette",
		hook = "shell.palette",
		CommandPalette {
			open = view.palette,
			recent = recent,
			start = view.palette_start,
			root = setmetatable({ id = "root", title = "Wavex", items = root, search = search_files, scopes = true, fallback = function(q: string): any
				return prs.fallback(q) or new_chat_with(q)
			end }, {
				__index = function(_, field: string): any
					return if field == "placeholder" then locale.s("shell.palette.search") else nil
				end,
			}) :: any,
		},
	}
end
