-- What one of the person's agents can use, and what it may: the apps it may work in (account/integrations), the MCP servers its chats may call (account/mcp), the skills its harness offers where it works (chat/invocations), and the tools Wavex plugins lend agents (plugins/state). Each says whether the agent can use it now, may but can't yet (and what is missing, with the way to set that up), or may not. Only what the agent's own record names is allowed: nothing is granted for the person, and a grant changes only when they flip it.
--
-- `Section { agent }` is the whole of it, for the agent's profile; `Summary { agent }` one line of it with a way in, for the overview; `open(id)` shows the section in a dialog, which `Dialog()` holds (mounted once, beside the agents pages' other dialogs).

local ds = require("@ds")
local toast = require("@ds/toast")
local integrations = require("@account/integrations")
local mcp = require("@account/mcp")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local route = require("@app/screens/shell/route")
local invocations = require("@app/screens/chat/invocations")
local plugins = require("@app/screens/plugins/state")
local private = require("@app/screens/agents/private_cloud")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")

local M = {}

export type Standing = "ready" | "blocked" | "off"
-- One thing as the agent stands to it: whether it can use it, and the words (a key under `agents.tools`) for why.
export type Said = { standing: Standing, key: string, why: string? }
export type Count = { ready: number, blocked: number }

-- What the person flipped and the registry hasn't said back yet, by agent: the apps it may work in, and the servers it may call (`"all"` for every one). Shown in place of the record's until the save is answered and a moment after, so a second flip builds on the first.
local pending_apps = ui.state("agent_tools_pending_apps", {} :: { [string]: { string } })
local pending_servers = ui.state("agent_tools_pending_servers", {} :: { [string]: { string } | string })
-- How long what was saved stands in for the record once the save is answered, while the registry says it back.
local SETTLE_MS = 1500

local function words(key: string, args: { [string]: any }?): string
	return ui.t(`agents.tools.{key}`, args):get()
end

-- The agent as the roster has it, without following it.
local function peek_agent(id: string): roster.Agent?
	for _, a in roster.now:peek().agents or {} do
		if a.id == id then
			return a
		end
	end
	return nil
end

-- The computer the agent works on: where it runs, else its home.
local function works_on(a: roster.Agent): string
	return if a.runDeviceId and a.runDeviceId ~= "" then a.runDeviceId else a.homeDeviceId
end

-- Whether what this computer lists (its servers, its plugins) may not be what the agent's own computer has.
function M.elsewhere(a: roster.Agent): boolean
	if a.place == "cloud" then
		return true
	end
	local here = sessions.here:get()
	local on = works_on(a)
	return here ~= nil and on ~= "" and on ~= here
end

local function device_words(a: roster.Agent): string
	if a.place == "cloud" then
		return ui.t("agents.place.cloud"):get()
	end
	return model.device_name(works_on(a)) or works_on(a)
end

-- Why nothing about it can change from here, or nil when it can.
function M.fixed(id: string): string?
	local a = roster.agent(id)
	if not a then
		return ""
	elseif a.archived then
		return words("fixed.archived")
	elseif private.locked(id) or private.pending(a) then
		return words("fixed.cloud")
	end
	return nil
end

-- The apps the agent may work in, as last flipped here or as its record says.
function M.allowed_apps(id: string): { string }
	local flipped = pending_apps:get()[id]
	if flipped then
		return flipped
	end
	local a = roster.agent(id)
	return if a then a.allowedIntegrations or {} else {}
end

-- The servers it may call by id, or nil for every one.
function M.allowed_servers(id: string): { string }?
	local flipped = pending_servers:get()[id]
	if flipped ~= nil then
		return if type(flipped) == "table" then flipped else nil
	end
	local a = roster.agent(id)
	return if a then a.allowedServers else nil
end

local function connection(app: integrations.App): string
	return if app.connection then app.connection.state else "none"
end

-- Where the agent stands to one app.
function M.app(a: roster.Agent, app: integrations.App, allowed: boolean): Said
	local state = connection(app)
	if not allowed then
		return { standing = "off", key = if state == "connected" then "apps.off_connected" else "apps.off" }
	elseif a.place == "cloud" then
		return { standing = "blocked", key = "apps.blocked_cloud" }
	elseif state ~= "connected" then
		return { standing = "blocked", key = `apps.blocked_{state}` }
	elseif a.place == "sandbox" then
		return { standing = "blocked", key = "apps.blocked_sandbox" }
	end
	return { standing = "ready", key = "apps.ready" }
end

-- Where it stands to one MCP server; `server` is nil for one its record names that this computer doesn't have.
function M.server(server: mcp.Server?, allowed: boolean): Said
	if not allowed then
		return { standing = "off", key = "servers.off" }
	elseif server == nil then
		return { standing = "blocked", key = "servers.missing" }
	elseif not server.enabled or server.status == "disabled" then
		return { standing = "blocked", key = "servers.blocked_off" }
	elseif server.status == "needsAuth" or server.status == "reauthRequired" then
		return { standing = "blocked", key = "servers.blocked_auth" }
	elseif server.status == "authorizing" then
		return { standing = "blocked", key = "servers.blocked_authorizing" }
	elseif server.status == "error" then
		return { standing = "blocked", key = "servers.blocked_error", why = server.lastError }
	end
	return { standing = "ready", key = "servers.ready" }
end

local function gives_tools(p: plugins.Item): boolean
	return table.find(p.permissions or {}, "tools") ~= nil or (p.tools ~= nil and #p.tools > 0)
end

-- Where agents stand to one plugin's tools. A plugin's tools reach every agent working where it is: there is nothing to allow per agent.
function M.plugin(p: plugins.Item): Said
	if p.status == "broken" then
		return { standing = "blocked", key = "plugins.broken", why = p.error }
	elseif p.status == "pending" or p.status == "tampered" then
		return { standing = "blocked", key = "plugins.review" }
	elseif p.status == "off" then
		return { standing = "off", key = "plugins.off" }
	elseif p.status == "on" and table.find(p.allowed or {}, "tools") == nil then
		return { standing = "blocked", key = "plugins.not_allowed" }
	elseif p.status ~= "on" then
		return { standing = "blocked", key = "plugins.unknown" }
	end
	return { standing = "ready", key = "plugins.ready" }
end

-- The plugins here that lend agents tools.
M.tool_plugins = ui.computed(function(): { plugins.Item }
	local out: { plugins.Item } = {}
	for _, p in plugins.list:get() do
		if gives_tools(p) then
			table.insert(out, p)
		end
	end
	return out
end)

-- What the agent's skills are asked of: its harness, and where it works (its main chat, on its device).
function M.skill_source(a: roster.Agent): (string?, invocations.Target?)
	local chat: sessions.Chat? = nil
	for _, c in sessions.now:get().chats do
		if c.id == a.mainChatId then
			chat = c
		end
	end
	local config = a.config
	local harness: string? = if config and type(config.harness) == "string" and config.harness ~= "" then config.harness else nil
	if not harness and chat then
		harness = if chat.agent and chat.agent ~= "" then chat.agent else chat.harness
	end
	if not a.mainChatId or a.mainChatId == "" or roster.pending_cloud(a) then
		return harness, nil
	end
	return harness, { chat = a.mainChatId, device = if chat then chat.device else works_on(a) }
end

local function skills_catalog(a: roster.Agent): invocations.Catalog?
	local harness, target = M.skill_source(a)
	return invocations.catalog(invocations.key(harness, target))
end

-- Asks for the agent's skills, once: a catalog already asked for is kept.
function M.load_skills(id: string)
	local a = peek_agent(id)
	if not a then
		return
	end
	local harness, target = M.skill_source(a)
	local key = invocations.key(harness, target)
	if key and harness and target and invocations.catalog(key) == nil then
		invocations.load(harness, target)
	end
end

-- Asks for the agent's skills while what shows them is up, once there is somewhere to ask: a chat of its, on its harness.
local function watch_skills(id: string)
	ui.effect(function()
		local a = roster.agent(id)
		if not a then
			return
		end
		local harness, target = M.skill_source(a)
		local key = invocations.key(harness, target)
		if key and invocations.catalog(key) == nil then
			ui.after(0, function()
				M.load_skills(id)
			end)
		end
	end)
end

local function skill_rows(a: roster.Agent): { invocations.Row }
	local out: { invocations.Row } = {}
	local catalog = skills_catalog(a)
	for _, r in if catalog then catalog.rows else {} do
		if r.kind == "skill" then
			table.insert(out, r)
		end
	end
	return out
end

-- How many things the agent can use now, and how many it may use once something is set up.
function M.count(id: string): Count
	local n: Count = { ready = 0, blocked = 0 }
	local a = roster.agent(id)
	if not a then
		return n
	end
	local function add(said: Said)
		if said.standing == "ready" then
			n.ready += 1
		elseif said.standing == "blocked" then
			n.blocked += 1
		end
	end
	local apps = integrations.now:get()
	if apps.available and a.place ~= "cloud" then
		local listed: { [string]: boolean } = {}
		for _, app in apps.apps do
			listed[app.id] = true
		end
		for _, app_id in M.allowed_apps(id) do
			if listed[app_id] then
				add(M.app(a, integrations.app(app_id) :: integrations.App, true))
			end
		end
	end
	local servers = mcp.now:get()
	if servers.loaded then
		local named = M.allowed_servers(id)
		for _, s in servers.servers do
			if named == nil or table.find(named, s.id) then
				add(M.server(s, true))
			end
		end
	end
	if not M.elsewhere(a) then
		for _, p in M.tool_plugins:get() do
			add(M.plugin(p))
		end
	end
	n.ready += #skill_rows(a)
	return n
end

-- Which flip of an agent's list is the latest: only its answer clears what is shown in the record's place.
local turns: { [string]: number } = {}
local function next_turn(key: string): number
	turns[key] = (turns[key] or 0) + 1
	return turns[key]
end

-- Saves what changed; `done` hears whether the registry took it (a refusal is said in a toast).
local function save(id: string, patch: roster.AgentPatch, done: (ok: boolean) -> ())
	local a = peek_agent(id)
	local home = if a and a.place == "cloud" then a.homeDeviceId else nil
	local ok, asked = pcall(roster.save, id, patch, home)
	if not ok or asked == nil then
		done(false)
		toast.show { title = words("save_failed"), body = parts.why(nil), tone = "danger" }
		return
	end
	asked:after(function()
		done(true)
	end, function(err: any)
		done(false)
		toast.show { title = words("save_failed"), body = parts.why(err), tone = "danger" }
	end)
end

-- Lets the agent work in `app`, or stops it.
function M.set_app(id: string, app: string, on: boolean)
	if M.fixed(id) then
		return
	end
	local list = table.clone(pending_apps:peek()[id] or (function(): { string }
		local a = peek_agent(id)
		return if a then a.allowedIntegrations or {} else {}
	end)())
	local at = table.find(list, app)
	if on and not at then
		table.insert(list, app)
	elseif not on and at then
		table.remove(list, at)
	else
		return
	end
	pending_apps:set_key({ id }, list)
	local turn = next_turn(`apps:{id}`)
	save(id, { allowedIntegrations = list }, function(ok: boolean)
		local function clear()
			if turns[`apps:{id}`] == turn then
				pending_apps:set_key({ id }, nil)
			end
		end
		if ok then
			ui.after(SETTLE_MS, clear)
		else
			clear()
		end
	end)
end

-- Lets the agent call every server, or the ones named (`{}` for none).
function M.set_servers(id: string, servers: { string } | string)
	if M.fixed(id) then
		return
	end
	pending_servers:set_key({ id }, servers)
	local turn = next_turn(`servers:{id}`)
	save(id, { allowedServers = servers :: any }, function(ok: boolean)
		local function clear()
			if turns[`servers:{id}`] == turn then
				pending_servers:set_key({ id }, nil)
			end
		end
		if ok then
			ui.after(SETTLE_MS, clear)
		else
			clear()
		end
	end)
end

-- Lets the agent call one more server, or one fewer, of those named.
function M.set_server(id: string, server: string, on: boolean)
	local had = pending_servers:peek()[id]
	local named: { string }
	if type(had) == "table" then
		named = table.clone(had)
	elseif had == nil then
		local a = peek_agent(id)
		named = table.clone(if a and a.allowedServers then a.allowedServers else {})
	else
		named = {}
	end
	local at = table.find(named, server)
	if on and not at then
		table.insert(named, server)
	elseif not on and at then
		table.remove(named, at)
	else
		return
	end
	M.set_servers(id, named)
end

local open = ui.state("agent_tools_open", false)
local showing = ui.state("agent_tools_agent", "")

-- Goes to one of the settings' pages, out of the dialog when it is open.
local function to_settings(page: string)
	open:set(false)
	route.settings(page)
end

local function standing_badge(said: () -> Said): Node
	return ui.switch(function(): string
		return said().standing
	end, {
		ready = function(): Node
			return ds.Badge { words("state.ready"), tone = "success", dot = true }
		end,
		blocked = function(): Node
			return ds.Badge { words("state.blocked"), tone = "warning", dot = true }
		end,
		off = function(): Node
			return ds.Badge { words("state.off"), tone = "neutral" }
		end,
	})
end

local function said_words(said: Said, args: { [string]: any }?): string
	local shown = words(said.key, args)
	if said.why and said.why ~= "" then
		return `{shown} {said.why}`
	end
	return shown
end

local function setup_button(label: () -> string, on_click: () -> ()): Node
	return ds.Button { label :: any, tone = "secondary", size = "sm", on_click = on_click }
end

-- A note over a section: what holds for all of it.
local function note(key: string): Node
	return ds.Callout { tone = "info", title = ui.t(`agents.tools.{key}`) :: any }
end

local function apps_section(id: string): Node
	local list = ui.computed(function(): { integrations.App }
		return integrations.now:get().apps
	end)
	local function fixed(): boolean
		return M.fixed(id) ~= nil
	end
	local function app_row(_app: integrations.App, _i: number, now: State<integrations.App>): Node
		local app_id = now:peek().id
		local on = ui.state(`agent_tools_app_{id}_{app_id}`, false)
		ui.effect(function()
			local want = table.find(M.allowed_apps(id), app_id) ~= nil
			if on:peek() ~= want then
				on:set(want)
			end
		end)
		local function said(): Said
			local a = roster.agent(id)
			if not a then
				return { standing = "off", key = "apps.off" }
			end
			return M.app(a, now:get(), table.find(M.allowed_apps(id), app_id) ~= nil)
		end
		local function setup(): string?
			local state = connection(now:get())
			return if state == "none" then "connect" elseif state == "pending" then "sign_in" elseif state == "broken" then "reconnect" else nil
		end
		return ds.Settings.Row {
			label = function(): string
				return now:get().name
			end,
			badge = standing_badge(said),
			description = function(): string
				return said_words(said())
			end,
			control = ui.row {
				gap = "$space.2",
				items = "center",
				ui.show(function(): boolean
					return setup() ~= nil
				end, function(): Node
					return setup_button(function(): string
						return ui.t(`settings.integrations.{setup() or "connect"}`):get()
					end, function()
						to_settings("integrations")
					end)
				end),
				ui.show(function(): boolean
					return not fixed()
				end, function(): Node
					return ds.Switch {
						value = on,
						label = function(): string
							return now:get().name
						end,
						on_change = function(now_on: boolean)
							M.set_app(id, app_id, now_on)
						end,
					}
				end),
			},
		}
	end
	local function kind(): string
		local a = roster.agent(id)
		local now = integrations.now:get()
		if a and a.place == "cloud" then
			return "cloud"
		elseif now.state == "failed" then
			return "failed"
		elseif now.state ~= "ready" then
			return "loading"
		elseif not now.available then
			return "unavailable"
		end
		return if #now.apps > 0 then "apps" else "none"
	end
	return ui.column {
		id = "agent-tools-apps",
		w_full = true,
		ds.Settings.Section {
			title = ui.t("agents.tools.apps.title"),
			description = ui.t("agents.tools.apps.hint"),
			ui.show(function(): boolean
				local a = roster.agent(id)
				return a ~= nil and a.place == "sandbox"
			end, function(): Node
				return note("apps.sandbox")
			end),
			ui.presence(kind, function(shown: string): Node
				if shown == "cloud" then
					return note("apps.cloud")
				elseif shown == "failed" then
					return ds.Callout {
						tone = "warning",
						title = ui.t("settings.integrations.failed_title") :: any,
						body = function(): string
							return tostring(integrations.now:get().error or "")
						end,
						action = { label = ui.t("common.retry") :: any, on_click = integrations.load },
					}
				elseif shown == "loading" then
					return ui.column {
						w_full = true,
						label = ui.t("common.loading"),
						live = "polite",
						ds.Settings.Group { ds.SkeletonRow { title = 110, line = 180, trail = 72 } },
					}
				elseif shown == "unavailable" then
					return ds.EmptyState {
						icon = "plug-circle",
						title = ui.t("settings.integrations.unavailable_title"),
						body = ui.t("settings.integrations.unavailable_body"),
						size = "sm",
					}
				elseif shown == "none" then
					return ds.EmptyState {
						icon = "plug-circle",
						title = ui.t("agents.tools.apps.none"),
						action = { label = ui.t("agents.tools.apps.open"), on_click = function()
							to_settings("integrations")
						end },
						size = "sm",
					}
				end
				return ds.Settings.Each(list, app_row, {
					key = function(app: integrations.App): string
						return app.id
					end,
				})
			end, { w_full = true }),
		},
	}
end

type ServerEntry = { id: string, name: string, server: mcp.Server? }

local function servers_section(id: string): Node
	local every = ui.state(`agent_tools_every_{id}`, true)
	ui.effect(function()
		local want = M.allowed_servers(id) == nil
		if every:peek() ~= want then
			every:set(want)
		end
	end)
	local function fixed(): boolean
		return M.fixed(id) ~= nil
	end
	-- This computer's servers, and any its record names that this computer doesn't have.
	local list = ui.computed(function(): { ServerEntry }
		local out: { ServerEntry } = {}
		local known: { [string]: boolean } = {}
		for _, s in mcp.now:get().servers do
			known[s.id] = true
			table.insert(out, { id = s.id, name = s.name, server = s })
		end
		for _, named in M.allowed_servers(id) or {} do
			if not known[named] then
				table.insert(out, { id = named, name = named })
			end
		end
		return out
	end)
	local function server_row(_e: ServerEntry, _i: number, now: State<ServerEntry>): Node
		local server_id = now:peek().id
		local on = ui.state(`agent_tools_server_{id}_{server_id}`, false)
		local function allowed(): boolean
			local named = M.allowed_servers(id)
			return named == nil or table.find(named, server_id) ~= nil
		end
		ui.effect(function()
			local want = allowed()
			if on:peek() ~= want then
				on:set(want)
			end
		end)
		local function said(): Said
			return M.server(now:get().server, allowed())
		end
		local function setup(): string?
			local s = now:get().server
			if not allowed() or s == nil then
				return nil
			elseif not s.enabled or s.status == "disabled" then
				return "servers.open"
			elseif s.status == "needsAuth" or s.status == "reauthRequired" or s.status == "error" then
				return "servers.sign_in"
			end
			return nil
		end
		return ds.Settings.Row {
			label = function(): string
				return now:get().name
			end,
			badge = standing_badge(said),
			description = function(): string
				return said_words(said())
			end,
			detail = function(): string?
				local s = now:get().server
				if s and #s.scopes > 0 then
					return words("servers.scopes", { list = table.concat(s.scopes, ", ") })
				end
				return nil
			end,
			control = ui.row {
				gap = "$space.2",
				items = "center",
				ui.show(function(): boolean
					return setup() ~= nil
				end, function(): Node
					return setup_button(function(): string
						return words(setup() or "servers.open")
					end, function()
						to_settings("mcp")
					end)
				end),
				ui.show(function(): boolean
					return not fixed() and not every:get()
				end, function(): Node
					return ds.Switch {
						value = on,
						label = function(): string
							return now:get().name
						end,
						on_change = function(now_on: boolean)
							M.set_server(id, server_id, now_on)
						end,
					}
				end),
			},
		}
	end
	local function kind(): string
		local now = mcp.now:get()
		if not now.loaded then
			return "loading"
		end
		return if #list:get() > 0 then "servers" else "none"
	end
	return ui.column {
		id = "agent-tools-servers",
		w_full = true,
		ds.Settings.Section {
			title = ui.t("agents.tools.servers.title"),
			description = ui.t("agents.tools.servers.hint"),
			ui.presence(kind, function(shown: string): Node
				if shown == "loading" then
					return ui.column {
						w_full = true,
						label = ui.t("common.loading"),
						live = "polite",
						ds.Settings.Group { ds.SkeletonRow { title = 110, line = 180, trail = 72 } },
					}
				elseif shown == "none" then
					return ds.EmptyState {
						icon = "remote-server",
						title = ui.t("agents.tools.servers.none_title"),
						body = ui.t("agents.tools.servers.none_body"),
						action = { label = ui.t("agents.tools.servers.add"), on_click = function()
							to_settings("mcp")
						end },
						size = "sm",
					}
				end
				return ui.column {
					w_full = true,
					gap = "$space.2",
					ds.Settings.Group {
						ds.Settings.Row {
							label = ui.t("agents.tools.servers.every"),
							description = ui.t("agents.tools.servers.every_hint"),
							control = ui.show(function(): boolean
								return not fixed()
							end, function(): Node
								return ds.Switch {
									value = every,
									label = ui.t("agents.tools.servers.every"),
									on_change = function(now_on: boolean)
										M.set_servers(id, if now_on then "all" else {})
									end,
								}
							end, function(): Node
								return ds.Text {
									function(): string
										return words(if every:get() then "servers.every_on" else "servers.every_off")
									end,
									style = "body",
									tone = "secondary",
								}
							end),
						},
					},
					ds.Settings.Each(list, server_row, {
						key = function(e: ServerEntry): string
							return e.id
						end,
					}),
				}
			end, { w_full = true }),
		},
	}
end

local function skills_section(id: string): Node
	local function catalog(): invocations.Catalog?
		local a = roster.agent(id)
		return if a then skills_catalog(a) else nil
	end
	local list = ui.computed(function(): { invocations.Row }
		local a = roster.agent(id)
		return if a then skill_rows(a) else {}
	end)
	local function kind(): string
		local a = roster.agent(id)
		if not a then
			return "none"
		end
		local harness, target = M.skill_source(a)
		if not harness or not target then
			return "no_chat"
		end
		local c = catalog()
		if c == nil or (c.state == "loading" and #c.rows == 0) then
			return "loading"
		elseif c.state == "failed" and #c.rows == 0 then
			return "failed"
		end
		return if #list:get() > 0 then "skills" else "none"
	end
	watch_skills(id)
	local function skill_row(_r: invocations.Row, _i: number, now: State<invocations.Row>): Node
		return ds.Settings.Row {
			label = function(): string
				local r = now:get()
				return if r.label ~= "" then r.label else r.name
			end,
			badge = ds.Badge { words("state.ready"), tone = "success", dot = true },
			description = function(): string
				return now:get().detail
			end,
			truncate = true,
		}
	end
	return ui.column {
		id = "agent-tools-skills",
		w_full = true,
		ds.Settings.Section {
			title = ui.t("agents.tools.skills.title"),
			description = ui.t("agents.tools.skills.hint"),
			ui.presence(kind, function(shown: string): Node
				if shown == "no_chat" then
					return ds.Text { ui.t("agents.tools.skills.no_chat"), style = "caption", tone = "tertiary", wrap = true }
				elseif shown == "loading" then
					return ui.column {
						w_full = true,
						label = ui.t("common.loading"),
						live = "polite",
						ds.Settings.Group { ds.SkeletonRow { title = 110, line = 180 } },
					}
				elseif shown == "failed" then
					return ds.Callout {
						tone = "warning",
						title = ui.t("agents.tools.skills.failed") :: any,
						body = function(): string
							local c = catalog()
							return if c and c.error then c.error else ""
						end,
						action = { label = ui.t("common.retry") :: any, on_click = function()
							local a = peek_agent(id)
							if a then
								local harness, target = M.skill_source(a)
								if harness and target then
									invocations.load(harness, target)
								end
							end
						end },
					}
				elseif shown == "none" then
					return ds.Text { ui.t("agents.tools.skills.none"), style = "caption", tone = "tertiary", wrap = true }
				end
				return ds.Settings.Each(list, skill_row, {
					key = function(r: invocations.Row): string
						return r.name
					end,
				})
			end, { w_full = true }),
			-- The person's own skills are the same on all their devices: where that is set.
			ui.row {
				id = "agent-tools-skill-sync",
				w_full = true,
				gap = "$space.2",
				items = "center",
				ds.Text { ui.t("agents.tools.skills.synced_hint"), style = "caption", tone = "tertiary", grow = 1, min_w = 0, wrap = true },
				ds.Button {
					ui.t("agents.tools.skills.synced_link"),
					size = "sm",
					tone = "ghost",
					on_click = function()
						to_settings("skills")
					end,
				},
			},
		},
	}
end

local function plugins_section(id: string): Node
	local function plugin_row(_p: plugins.Item, _i: number, now: State<plugins.Item>): Node
		local function said(): Said
			return M.plugin(now:get())
		end
		return ds.Settings.Row {
			label = function(): string
				return now:get().name
			end,
			badge = standing_badge(said),
			description = function(): string
				return said_words(said())
			end,
			detail = function(): string?
				local names: { string } = {}
				for _, t in now:get().tools or {} do
					if type(t) == "table" and type(t.name) == "string" then
						table.insert(names, t.name)
					end
				end
				return if #names > 0 then words("plugins.tools", { list = table.concat(names, ", ") }) else nil
			end,
			control = ui.show(function(): boolean
				return said().standing ~= "ready"
			end, function(): Node
				return setup_button(function(): string
					local s = now:get().status
					return words(if s == "pending" or s == "tampered" or s == "on" then "plugins.review_action" else "plugins.open")
				end, function()
					local p = now:peek()
					if p.status == "pending" or p.status == "tampered" or p.status == "on" then
						open:set(false)
						plugins.review(p.id)
					else
						to_settings("plugins")
					end
				end)
			end),
		}
	end
	return ui.column {
		id = "agent-tools-plugins",
		w_full = true,
		ds.Settings.Section {
			title = ui.t("agents.tools.plugins.title"),
			description = ui.t("agents.tools.plugins.hint"),
			ui.show(function(): boolean
				return #M.tool_plugins:get() > 0
			end, function(): Node
				return ds.Settings.Each(M.tool_plugins, plugin_row, {
					key = function(p: plugins.Item): string
						return p.id
					end,
				})
			end, function(): Node
				return ui.row {
					w_full = true,
					items = "center",
					gap = "$space.3",
					ds.Text { ui.t("agents.tools.plugins.none"), style = "caption", tone = "tertiary", wrap = true, grow = 1, min_w = 0 },
					ds.Button {
						ui.t("agents.tools.plugins.browse") :: any,
						tone = "ghost",
						size = "sm",
						on_click = function()
							to_settings("plugins")
						end,
					},
				}
			end),
		},
	}
end

-- What the agent can use, and may: the whole of it, for its profile.
function M.Section(props: { agent: string }): Node
	local id = props.agent
	ui.on_mount(function()
		if integrations.now:peek().state ~= "loading" then
			integrations.load()
		end
	end)
	return ui.column {
		id = "agent-tools",
		w_full = true,
		gap = "$space.6",
		ui.show(function(): boolean
			return M.fixed(id) ~= nil and M.fixed(id) ~= ""
		end, function(): Node
			return ds.Callout {
				tone = "info",
				title = function(): string
					return M.fixed(id) or ""
				end,
			}
		end),
		ui.show(function(): boolean
			local a = roster.agent(id)
			return a ~= nil and M.elsewhere(a)
		end, function(): Node
			return ds.Callout {
				tone = "info",
				title = function(): string
					local a = roster.agent(id)
					return if a then words("elsewhere", { name = a.name, device = device_words(a) }) else ""
				end,
			}
		end),
		apps_section(id),
		servers_section(id),
		skills_section(id),
		plugins_section(id),
	}
end

-- One line of it, for the overview: how much it can use, how much waits on setting up, and a way in (`on_manage`, else the dialog).
function M.Summary(props: { agent: string, on_manage: (() -> ())? }): Node
	local id = props.agent
	watch_skills(id)
	local function line(): string
		local n = M.count(id)
		if n.ready == 0 and n.blocked == 0 then
			return words("summary.none")
		elseif n.blocked == 0 then
			return words("summary.ready", { n = n.ready })
		end
		return words("summary.both", { ready = words("summary.ready", { n = n.ready }), blocked = words("summary.blocked", { n = n.blocked }) })
	end
	return ui.row {
		id = `agent-tools-summary-{id}`,
		w_full = true,
		items = "center",
		gap = "$space.2",
		ui.row { shrink = 0, color = "$text.tertiary", aria_hidden = true, ds.Icon { name = "magic-stick", size = 14 } },
		ds.Text { line, style = "caption", tone = "secondary", literal = true, truncate = true, grow = 1, min_w = 0 },
		ds.Button {
			ui.t("agents.tools.manage") :: any,
			tone = "ghost",
			size = "sm",
			-- Its word ends where the line's edge is; the button's inset hangs past it.
			mr = ui.raw(-10, "a small button's inset, hung outside the line's edge"),
			on_click = function()
				if props.on_manage then
					props.on_manage()
				else
					M.open(id)
				end
			end,
		},
	}
end

-- Shows what the agent `id` can use in a dialog (held by `Dialog`).
function M.open(id: string)
	ui.batch(function()
		showing:set(id)
		open:set(true)
	end)
end

-- The dialog `open` shows. Mount it once, on a page that opens it; two pages that are up at once share one.
function M.Dialog(): Node
	return ds.Dialog {
		open = open,
		title = function(): string
			local a = roster.agent(showing:get())
			return words("dialog_title", { name = if a then a.name else "" })
		end,
		size = "lg",
		cancel = ui.t("common.close"),
		ui.column {
			id = "agent-tools-dialog",
			w_full = true,
			ui.presence(function(): string
				return if open:get() then showing:get() else ""
			end, function(id: string): Node
				return if id ~= "" then M.Section { agent = id } else ui.column {}
			end, { w_full = true }),
		},
	}
end

return M
