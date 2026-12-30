-- Where the main window is: a new chat (`home`), a session (`session/:id`) or a page of settings (`settings/:page`), in one `ui.router` with the history behind an

local sessions = require("@account/sessions")
local roster = require("@account/roster")
local team = require("@account/team")
local boxes = require("@account/boxes")
local look = require("@app/screens/shell/project_look")

local M = {}

export type Current = { name: string, project: string?, session: string?, page: string?, plugin: string?, agent: string? }
export type Project = { id: string, device: string?, path: string?, name: string? }
export type Session = { id: string, device: string?, cwd: string?, title: string?, project: string? }
export type Choice = { value: string, label: string, hue: string?, src: string?, emoji: string?, project: string? }

local ROUTES = {
	home = "/",
	session = "/session/:id",
	settings = "/settings/:page",
	plugin = "/plugin/:plugin/:page",
	-- Kept for links made before the office had a page of its own: it leads there.
	agents = "/agents",
	office = "/office",
	needs = "/office/needs",
	tasks = "/tasks",
	-- Every agent's routines on one page.
	routines = "/routines",
	devices = "/devices",
	agent_apps = "/agent_apps",
	agent = "/agent/:id",
	agent_tab = "/agent/:id/:tab",
	team_agent = "/team-agent/:id",
	usage = "/usage",
	-- The same task on several models, side by side (screens/compare).
	compare = "/compare/:id",
}
-- An agent's own pages beside its chat.
M.AGENT_TABS = { tasks = true, routines = true, profile = true }
type Route = { name: string, params: { [string]: string }, path: string }
local router: any = nil
local made = ui.state("shell_route_made", 0)

local function parse(path: string): Route
	local id = string.match(path, "^/session/([^/]+)$")
	if id then
		return { name = "session", params = { id = id }, path = path }
	end
	local page = string.match(path, "^/settings/([^/]+)$")
	if page then
		return { name = "settings", params = { page = page }, path = path }
	end
	local plugin, ppage = string.match(path, "^/plugin/([^/]+)/([^/]+)$")
	if plugin then
		return { name = "plugin", params = { plugin = plugin, page = ppage }, path = path }
	end
	if path == "/agents" or path == "/office" then
		return { name = "office", params = {}, path = "/office" }
	end
	if path == "/office/needs" or path == "/tasks" or path == "/routines" or path == "/devices" or path == "/agent_apps" or path == "/usage" then
		local name = if path == "/office/needs" then "needs" else string.sub(path, 2)
		return { name = name, params = {}, path = path }
	end
	local agent = string.match(path, "^/agent/([^/]+)$")
	if agent then
		return { name = "agent", params = { id = agent }, path = path }
	end
	local tabbed, tab = string.match(path, "^/agent/([^/]+)/([^/]+)$")
	if tabbed and M.AGENT_TABS[tab] then
		return { name = "agent_tab", params = { id = tabbed, tab = tab }, path = path }
	end
	local compared = string.match(path, "^/compare/([^/]+)$")
	if compared then
		return { name = "compare", params = { id = compared }, path = path }
	end
	local team_agent = string.match(path, "^/team%-agent/([^/]+)$")
	if team_agent then
		return { name = "team_agent", params = { id = team_agent }, path = path }
	end
	return { name = "home", params = {}, path = "/" }
end
local last = ui.persist("shell_last_route", nil :: string?)
local function saved(): string?
	local p = last:peek()
	if type(p) ~= "string" then
		return nil
	end
	local r = parse(p)
	return if r.name == "settings" then nil else r.path
end
local start = ui.state("shell_launch_start", saved() or "")
local kept = ui.state("shell_route_path", if start:peek() ~= "" then start:peek() else "/")
local function here(): Route
	made:get()
	return if router then router.route:get() else parse(kept:get())
end
local function at(): Route
	return if router then router.route:peek() else parse(kept:peek())
end
type History = { entries: { string }, at: number }
local history = ui.state("shell_route_history", { entries = { kept:peek() }, at = 1 } :: History)
local HISTORY_MAX = 100
local replacing = false
local replaying = false

local function go(name: string, params: { [string]: string }?, replace: boolean?)
	if router then
		if replace then
			replacing = true
			router.replace(name, params)
		else
			router.navigate(name, params)
		end
		return
	end
	local path = (ROUTES :: any)[name] :: string
	for k, v in params or {} do
		path = string.gsub(path, `:{k}`, v)
	end
	kept:set(path)
end

function M.make()
	local h = history:peek()
	local entries = h.entries
	if #entries == 0 or entries[h.at] ~= kept:peek() then
		entries, h = { kept:peek() }, { entries = { kept:peek() }, at = 1 }
		history:set(h)
	end
	router = ui.router {
		routes = ROUTES,
		initial = entries[1],
		scheme = "wavex",
		history = math.huge,
	}
	replaying = true
	ui.batch(function()
		for i = 2, #entries do
			router.open(entries[i])
		end
		for _ = h.at + 1, #entries do
			router.back()
		end
	end)
	replaying = false
	made:set(made:peek() + 1)
end
ui.effect(function()
	local path = here().path
	if not router or replaying then
		return
	end
	local h = history:peek()
	local entries, at = table.clone(h.entries), h.at
	if entries[at] == path then
		return
	end
	if replacing then
		replacing = false
		entries[at] = path
	elseif at > 1 and entries[at - 1] == path and router.can_forward:peek() then
		at -= 1
	elseif at < #entries and entries[at + 1] == path then
		at += 1
	else
		for i = #entries, at + 1, -1 do
			table.remove(entries, i)
		end
		table.insert(entries, path)
		at = #entries
		while #entries > HISTORY_MAX do
			table.remove(entries, 1)
			at -= 1
		end
	end
	history:set({ entries = entries, at = at })
end)
ui.effect(function()
	local path = here().path
	if kept:peek() ~= path then
		kept:set(path)
	end
end)
function M.can_back(): boolean
	made:get()
	return router ~= nil and router.can_back:get()
end
function M.can_forward(): boolean
	made:get()
	return router ~= nil and router.can_forward:get()
end

local chosen = ui.persist("shell_project", nil :: string?)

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
local function steady<T>(f: () -> T): any
	local last: any = nil
	return ui.computed(function(): T
		local next = f()
		if last ~= nil and same(last, next) then
			return last
		end
		last = next
		return next
	end)
end

local function chat_of(id: string?): sessions.Chat?
	if not id then
		return nil
	end
	local now = sessions.now:get()
	for _, c in now.chats do
		if c.id == id then
			return c
		end
	end
	for _, c in now.archived or {} do
		if c.id == id then
			return c
		end
	end
	return nil
end
local function project_of(id: string?): sessions.Project?
	if not id or id == "none" then
		return nil
	end
	for _, p in sessions.projects:get() do
		if p.id == id then
			return p
		end
	end
	return nil
end

local where = steady(function(): Current
	local r = here()
	if r.name == "session" then
		local c = chat_of(r.params.id)
		return { name = "session", session = r.params.id, project = if c then c.project else nil }
	elseif r.name == "settings" then
		return { name = "settings", page = r.params.page }
	elseif r.name == "plugin" then
		return { name = "plugin", plugin = r.params.plugin, page = r.params.page }
	elseif r.name == "agents" or r.name == "office" then
		return { name = "office" }
	elseif r.name == "needs" or r.name == "tasks" or r.name == "routines" or r.name == "devices" or r.name == "agent_apps" or r.name == "usage" then
		return { name = r.name }
	elseif r.name == "agent_tab" then
		return { name = "agent", agent = r.params.id, page = if M.AGENT_TABS[r.params.tab] then r.params.tab else "profile" }
	elseif r.name == "agent" or r.name == "team_agent" then
		return { name = r.name, agent = r.params.id }
	elseif r.name == "compare" then
		return { name = "compare", page = r.params.id }
	end
	local p = chosen:get()
	if p and p ~= "none" and sessions.state:get() == "ready" and not project_of(p) then
		p = nil
	end
	return { name = "home", project = p }
end)
M.current = where

-- The agents' pages: the office, what needs the person, the tasks, the devices, and an agent's own.
local AGENT_PAGES = { agents = true, office = true, needs = true, tasks = true, routines = true, devices = true, agent_apps = true, agent = true, team_agent = true }
function M.is_agents_page(name: string): boolean
	return AGENT_PAGES[name] == true
end

-- Whether a route is a page that isn't a chat (a plugin's, the agents', activity and usage): nothing of a chat shows on one, the composer least of all.
function M.is_page(name: string): boolean
	return name == "plugin" or name == "usage" or name == "compare" or AGENT_PAGES[name] == true
end

-- The chats the person opened with a team's agents, by id, each with its agent. A team's chat is in none of the person's own lists, so this is how one is still known for what it was once the team shows it no more, and after a restart before the team has been heard from.
local team_chats = ui.persist("shell_team_chats", {} :: { [string]: string })
local TEAM_CHATS_MOST = 200

-- The agent of a team's whose chat `id` is, by what the team shows now or what was opened before; nothing for a chat of the person's own.
function M.team_chat(id: string?): string?
	if not id then
		return nil
	end
	local _, agent = team.chat(id)
	if agent then
		return agent.id
	end
	return team_chats:get()[id]
end

-- Whether the chat on the page (the one under the settings too) is one with a team's agent.
function M.in_team_chat(): boolean
	local c = M.chat:get()
	return c.name == "session" and M.team_chat(c.session) ~= nil
end
function M.on_page(): boolean
	return M.is_page(where:get().name)
end

local held = ui.state("shell_chat_route", { name = "home" } :: Current)
ui.effect(function()
	local now = where:get()
	if now.name ~= "settings" and not same(now, held:peek()) then
		held:set(now)
	end
end)
M.chat = steady(function(): Current
	local now = where:get()
	if now.name ~= "settings" then
		return now
	end
	return held:get()
end)

M.page = steady(function(): { plugin: string, id: string }?
	local c = M.chat:get()
	if c.name ~= "plugin" or not c.plugin or not c.page then
		return nil
	end
	return { plugin = c.plugin, id = c.page }
end)

M.new_chat_project = ui.state("shell_new_chat_project", nil :: string?)
M.project = steady(function(): Project?
	local c = M.chat:get()
	local p = project_of(if c.name == "home" then (M.new_chat_project:get() or c.project) else c.project)
	if not p then
		return nil
	end
	return { id = p.id, device = p.device, path = p.path, name = p.name }
end)

M.session = steady(function(): Session?
	local c = chat_of(M.chat:get().session)
	if not c then
		return nil
	end
	return { id = c.id, device = c.device, cwd = c.cwd, title = c.title, project = c.project }
end)

M.device = steady(function(): string?
	local s = M.session:get()
	if s and s.device then
		return s.device
	end
	local p = M.project:get()
	if p and p.device then
		return p.device
	end
	return sessions.here:get()
end)

M.needs_project = ui.computed(function(): boolean
	return sessions.state:get() == "ready" and #sessions.projects:get() == 0 and M.chat:get().name == "home" and chosen:get() ~= "none"
end)

M.hue = look.hue
M.look = look.by_id

M.projects = steady(function(): { Choice }
	local out: { Choice } = {}
	for _, p in sessions.projects:get() do
		local l = look.of(p)
		table.insert(out, { value = p.id, label = p.name, hue = l.hue, src = l.src, emoji = l.emoji, project = p.id })
	end
	return out
end)

M.opening = nil :: ((id: string) -> ())?

function M.open_session(id: string)
	local r = at()
	if r.name == "session" and r.params.id == id then
		return
	end
	local opening = M.opening
	if not opening then
		go("session", { id = id })
		return
	end
	ui.batch(function()
		opening(id)
		go("session", { id = id })
	end)
end

M.launched = ui.state("shell_launch_opened", false)
local GRACE_MS = 2000
local awaiting = ui.state("shell_launch_awaiting", false)
local given_up = ui.state("shell_launch_given_up", false)
ui.effect(function()
	if awaiting:get() and not given_up:peek() then
		ui.after(GRACE_MS, function()
			given_up:set(true)
		end)
	end
end)
ui.effect(function()
	local now = sessions.now:get()
	local late = given_up:get()
	if M.launched:peek() then
		return
	end
	if now.state ~= "ready" then
		return
	end
	local from = start:peek()
	if at().path ~= (if from ~= "" then from else "/") then
		M.launched:set(true)
		return
	end
	local r = parse(from)
	if from ~= "" and r.name ~= "session" then
		M.launched:set(true)
		return
	end
	if r.name == "session" then
		local id = r.params.id
		for _, c in now.chats do
			if c.id == id then
				M.launched:set(true)
				return
			end
		end
		-- A chat with a team's agent is in none of these lists: it stays where it was, and says so itself if the team shows it no more.
		if team_chats:peek()[id] ~= nil or (team.chat(id)) ~= nil then
			M.launched:set(true)
			return
		end
		local archived = false
		for _, c in now.archived or {} do
			if c.id == id then
				archived = true
			end
		end
		if not archived and not late then
			if not awaiting:peek() then
				awaiting:set(true)
			end
			return
		end
	end
	M.launched:set(true)
	local latest: sessions.Chat? = nil
	for _, c in now.chats do
		if latest == nil or c.updated > (latest :: sessions.Chat).updated then
			latest = c
		end
	end
	if latest then
		go("session", { id = latest.id }, true)
	elseif r.name == "session" then
		go("home", nil, true)
	end
end)
ui.effect(function()
	local r = here()
	if not M.launched:get() or r.name == "settings" then
		return
	end
	if last:peek() ~= r.path then
		last:set(r.path)
	end
end)

local settings_page = ui.persist("shell_settings_page", nil :: string?)
ui.effect(function()
	local r = here()
	local page: string = r.params.page
	if r.name ~= "settings" or page == "profile" then
		return
	end
	if settings_page:peek() ~= page then
		settings_page:set(page)
	end
end)

M.device_pick = ui.state("shell_device_pick", nil :: { device: string }?)
M.project_pick = ui.state("shell_project_pick", nil :: { project: string? }?)
function M.take_project(): { project: string? }?
	local pick = M.project_pick:peek()
	if pick then
		M.project_pick:set(nil)
	end
	return pick
end
local keys_kept = false
function M.keep_keys()
	keys_kept = true
	ui.after(0, function()
		keys_kept = false
	end)
end
function M.take_keys_kept(): boolean
	local kept = keys_kept
	keys_kept = false
	return kept
end
function M.take_device(): string?
	local pick = M.device_pick:peek()
	if pick then
		M.device_pick:set(nil)
		return pick.device
	end
	return nil
end

local function placed(project: string?, device: string): (string?, string)
	local now = sessions.now:peek()
	for _, d in now.devices do
		if d.id == device and d.cloud then
			return project, "cloud"
		end
	end
	-- A Box works in a project of the computer it is on.
	local computer = boxes.computer_at(device) or device
	local p = project_of(project)
	if p == nil or p.device == computer then
		return project, device
	end
	local named: sessions.Project? = nil
	for _, q in now.projects do
		if q.device == computer then
			if p.repository and q.repository == p.repository then
				return q.id, device
			elseif p.github and q.github == p.github then
				return q.id, device
			elseif q.name == p.name or q.path == p.path then
				named = named or q
			end
		end
	end
	return if named then named.id else nil, device
end

local narrowed_to: () -> string? = function(): string?
	return nil
end
function M.narrowed_project(get: () -> string?)
	narrowed_to = get
end

local last_chat = ui.state("shell_last_chat", nil :: string?)
ui.effect(function()
	local c = M.chat:get()
	if c.name == "session" and c.session and c.session ~= last_chat:peek() then
		last_chat:set(c.session)
	end
end)

-- Starting afresh in the same project can leave the route unchanged.
M.draft_number = ui.state("shell_draft_number", 0)
function M.new_chat(project: string?, device: string?)
	M.draft_number:set(M.draft_number:peek() + 1)
	if project == nil and device == nil then
		project = narrowed_to()
		if project == nil then
			local c = chat_of(last_chat:peek())
			if c and c.device then
				project, device = c.project or "none", boxes.place_beside(c.device) or c.device
			end
		end
	end
	last_chat:set(nil)
	local on: string? = nil
	local unchosen = false
	if device then
		local asked = project
		project, on = placed(project, device)
		unchosen = asked ~= nil and project == nil
	end
	ui.batch(function()
		if project then
			chosen:set(project)
		elseif unchosen then
			chosen:set(nil)
		end
		if project or unchosen then
			M.project_pick:set({ project = project })
		end
		if on then
			M.device_pick:set({ device = on })
		end
		if at().name ~= "home" then
			go("home")
		end
	end)
end

function M.choose_project(id: string?)
	chosen:set(id)
end

local function reopened(): string
	local list: any = (require :: any)("@app/screens/shell/settings")
	local shown = settings_page:peek()
	return if shown and list.page(shown) then shown else "general"
end

function M.settings(page: string?)
	local r = at()
	local to = page or (if r.name == "settings" then r.params.page else nil) or reopened()
	if r.name == "settings" then
		if r.params.page ~= to then
			go("settings", { page = to }, true)
		end
		return
	end
	go("settings", { page = to })
end

local link = ui.shared("app.link", { seq = 0 } :: { seq: number, chat: string?, settings: string?, agent: string?, needs_you: boolean? })
local followed = ui.state("shell_link_followed", 0)
ui.effect(function()
	local l = link:get()
	if l.seq == 0 or l.seq == followed:peek() then
		return
	end
	followed:set(l.seq)
	if l.chat then
		-- A link to a chat with a team's agent opens it as what it is, never as one of the person's own.
		local _, of_team = team.chat(l.chat)
		if of_team then
			M.open_team_chat(l.chat, of_team.id)
		else
			M.open_session(l.chat)
		end
	elseif l.settings then
		M.settings(l.settings)
	elseif l.agent then
		M.agent(l.agent)
	elseif l.needs_you then
		M.needs_you()
	end
end)

function M.plugin_page(plugin: string, page: string)
	local r = at()
	if r.name == "plugin" then
		if r.params.plugin ~= plugin or r.params.page ~= page then
			go("plugin", { plugin = plugin, page = page }, true)
		end
		return
	end
	go("plugin", { plugin = plugin, page = page })
end

local function page(name: string)
	if at().name ~= name then
		go(name)
	end
end

-- The office: everyone at work, with what needs the person beside them.
function M.office()
	page("office")
end
-- Where the agents were before the office had a page of its own: the office.
M.agents = M.office
-- Everything that needs the person, in full.
function M.needs_you()
	page("needs")
end
-- The board of every task handed to an agent.
function M.tasks()
	page("tasks")
end
-- Every agent's routines, on whichever device each runs.
function M.routines()
	page("routines")
end
function M.agent_apps()
	page("agent_apps")
end
-- A comparison of one task on several models.
function M.compare(id: string)
	local c = at()
	if c.name ~= "compare" or c.params.id ~= id then
		go("compare", { id = id })
	end
end
-- The devices the agents run on.
function M.devices()
	page("devices")
end
-- Activity and usage: the providers' plan limits, and what ran, when and on what. It leaves the sidebar's view as it is.
function M.usage()
	page("usage")
end
function M.usage_open(): boolean
	return where:get().name == "usage"
end
-- Back to where the person was before it, as leaving the settings does: the chat or page before, or a new chat.
function M.leave_usage()
	if at().name ~= "usage" then
		return
	end
	if router and router.can_back:peek() then
		router.back()
		return
	end
	go("home")
end
function M.toggle_usage()
	if at().name == "usage" then
		M.leave_usage()
	else
		M.usage()
	end
end

-- An agent's main chat, while it has one to open: a private cloud's that is still being made has none yet.
function M.main_chat_of(id: string?): string?
	local a = roster.agent(id)
	if not a or a.archived or not a.mainChatId or a.mainChatId == "" or roster.pending_cloud(a) then
		return nil
	end
	return a.mainChatId
end

-- One agent: its main chat, with its head over it, or (without one to open) its profile. `tab` opens one of its own pages instead: `tasks`, `routines` or `profile`.
function M.agent(id: string, tab: string?)
	if tab == nil or tab == "chat" then
		local main = M.main_chat_of(id)
		if main then
			M.open_session(main)
			return
		end
		tab = "profile"
	end
	local r = at()
	if r.name ~= "agent_tab" or r.params.id ~= id or r.params.tab ~= tab then
		go("agent_tab", { id = id, tab = tab :: string })
	end
end

-- The agent whose page or main chat is open, if one is.
M.agent_open = steady(function(): string?
	local c = M.chat:get()
	if c.name == "agent" then
		return c.agent
	elseif c.name == "session" and c.session then
		for _, a in roster.agents:get() do
			if a.mainChatId == c.session and not a.archived then
				return a.id
			end
		end
	end
	return nil
end)

-- A link to `/agents` or to an agent without a page named lands where these lead now: the office, and the agent's chat (or its profile).
ui.effect(function()
	local r = here()
	if not router then
		return
	end
	if r.name == "agents" then
		ui.after(0, function()
			if at().name == "agents" then
				go("office", nil, true)
			end
		end)
	elseif r.name == "agent" then
		local id = r.params.id
		if roster.now:get().state ~= "ready" then
			return
		end
		local main = M.main_chat_of(id)
		ui.after(0, function()
			local now = at()
			if now.name ~= "agent" or now.params.id ~= id then
				return
			end
			if main then
				go("session", { id = main }, true)
			else
				go("agent_tab", { id = id, tab = "profile" }, true)
			end
		end)
	end
end)

-- The page of one of the team's agents.
function M.team_agent(id: string)
	local r = at()
	if r.name ~= "team_agent" or r.params.id ~= id then
		go("team_agent", { id = id })
	end
end

-- Keeps the chat `id` known as one with the team's agent `agent`.
local function remember_team_chat(id: string, agent: string)
	local known = team_chats:peek()
	if known[id] ~= agent then
		local next = table.clone(known)
		local n = 0
		for _ in next do
			n += 1
		end
		-- Kept small: past the most, the ones the team shows no more go first.
		if n >= TEAM_CHATS_MOST then
			for old in known do
				if not team.chat(old) then
					next[old] = nil
				end
			end
		end
		next[id] = agent
		team_chats:set(next)
	end
end

-- Opens one of the person's chats with a team's agent, in the chat view.
function M.open_team_chat(id: string, agent: string)
	remember_team_chat(id, agent)
	M.open_session(id)
end

-- A team's chat on the page is known for one from then on, however it was opened (a link that came before the team was heard from, a chat named in a transcript): after a restart it opens again as what it is.
ui.effect(function()
	local c = M.chat:get()
	if c.name ~= "session" or not c.session then
		return
	end
	local _, agent = team.chat(c.session)
	if agent then
		remember_team_chat(c.session, agent.id)
	end
end)

-- A chat with a team's agent that is gone for good (deleted) is known for one no more.
function M.forget_team_chat(id: string)
	if team_chats:peek()[id] ~= nil then
		local next = table.clone(team_chats:peek())
		next[id] = nil
		team_chats:set(next)
	end
end

function M.leave_settings()
	if at().name ~= "settings" then
		return
	end
	if router and router.can_back:peek() then
		router.back()
		return
	end
	local c = M.chat:peek()
	if c.name == "session" and c.session then
		go("session", { id = c.session })
	else
		go("home")
	end
end

function M.back()
	if router then
		router.back()
	end
end

function M.forward()
	if router then
		router.forward()
	end
end

-- Retain the last sidebar while a saved chat is loading.
M.side = ui.persist("shell_sidebar_side", nil :: string?)
function M.show_side(which: string)
	if M.side:peek() ~= which then
		M.side:set(which)
	end
end

-- Remember destinations for this window only. Landing back on the draft must
-- not start a fresh chat, which would reset its text and chosen computer.
local last_view: { [string]: Current } = {}
local function mode_of(c: Current): string?
	if AGENT_PAGES[c.name] then return "agents" end
	if c.name == "home" then return "chats" end
	if c.name == "session" and c.session then
		local session = chat_of(c.session)
		if session then return if session.agent_id then "agents" else "chats" end
		if M.team_chat(c.session) then return "agents" end
	end
	return nil
end

function M.switch_view(which: string)
	if which ~= "agents" and which ~= "chats" then return end
	local current = M.chat:peek()
	local target = last_view[which]
	ui.batch(function()
		M.show_side(which)
		if mode_of(current) == which and where:peek().name ~= "settings" then return end
		if target and target.session and mode_of(target) == which then
			M.open_session(target.session)
		elseif which == "chats" then
			page("home")
		elseif target and target.name == "agent" and target.agent and roster.agent(target.agent) then
			M.agent(target.agent, target.page)
		elseif target and target.name == "team_agent" and target.agent and team.agent(target.agent) then
			M.team_agent(target.agent)
		elseif target and (target.name == "tasks" or target.name == "devices" or target.name == "agent_apps" or target.name == "needs") then
			page(target.name)
		else
			M.office()
		end
	end)
end

-- Links, history and the dock also establish a return destination. If a
-- session has not arrived yet, wait for the workspace before classifying it.
ui.effect(function()
	local current = M.chat:get()
	local which = mode_of(current)
	if which then
		last_view[which] = current
		M.show_side(which)
	end
end)

function M.aux_click(e: { button: any }): boolean
	if e.button == 4 then
		M.back()
		return true
	elseif e.button == 5 then
		M.forward()
		return true
	end
	return false
end

return M
