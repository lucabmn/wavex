-- The team's agents on the agents pages: the list of them under the person's own, and one agent's page with the person's chats with it and what it may read of theirs. A team's agent runs on one of the team's devices, so it has no seat in the office, no board and no call.
-- What the person may do (`canChat`, `canManage`, `admin`) is the team's to say (account/team); nothing here works a right out.

local ds = require("@ds")
local Menu = require("@ds/menu")
local status = require("@ds/status")
local toast = require("@ds/toast")
local integrations = require("@account/integrations")
local sessions = require("@account/sessions")
local team = require("@account/team")
local route = require("@app/screens/shell/route")
local editor = require("@app/screens/agents/editor")
local grants = require("@app/screens/agents/team_grants")
local groups = require("@app/screens/agents/team_groups")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")

local M = {}

local starting = ui.state("team_agent_starting", "")
local deleting_open = ui.state("team_agent_delete_open", false)
local deleting = ui.state("team_agent_delete_id", "")
local deleting_busy = ui.state("team_agent_delete_busy", false)
local archiving_open = ui.state("team_agent_archive_open", false)
local archiving = ui.state("team_agent_archive_id", "")
local show_archived = ui.state("team_agent_show_archived", false)

-- Agents still in use first, each kind by name.
local listed = ui.computed(function(): { team.Agent }
	local out = table.clone(team.agents:get())
	table.sort(out, function(x: team.Agent, y: team.Agent): boolean
		local a, b = x.archived == true, y.archived == true
		if a ~= b then
			return b
		end
		local m, n = string.lower(x.name), string.lower(y.name)
		if m ~= n then
			return m < n
		end
		return x.id < y.id
	end)
	return out
end)

-- How an agent is doing, by the person's own chats with it: what waits for them first.
local function status_of(a: team.Agent?): ds.StatusKind
	local worst, rank = "idle", 0
	local order: { [string]: number } = { done = 1, waiting = 2, working = 3, failed = 4, input = 5 }
	for _, c in (if a then a.chats else nil) or {} do
		local r = if c.archived then nil else order[c.status or ""]
		if r and r > rank then
			worst, rank = c.status :: string, r
		end
	end
	return worst :: ds.StatusKind
end

-- The same status in the words an agent of the person's own is said to be in (parts.mood_words): a chat waiting on something else is still at work.
local MOOD: { [string]: string } = { input = "needs", failed = "failed", working = "working", waiting = "working", done = "done", idle = "idle" }

local function needing(a: team.Agent?): number
	local n = 0
	for _, c in (if a then a.chats else nil) or {} do
		if not c.archived and c.status == "input" then
			n += 1
		end
	end
	return n
end

local function new_agent()
	editor.open_team(nil, function(id: string)
		route.team_agent(id)
	end)
end

-- What the section shows: nothing without a team, and nothing for a member the team shares no agent with.
local function section_kind(): string
	local now = team.now:get()
	if now.state ~= "ready" or now.access == "none" then
		return "none"
	elseif now.access == "closed" then
		return "closed"
	elseif #now.agents > 0 then
		return "list"
	elseif not now.synced then
		-- Not heard from yet, and nothing kept from before: whether there is anything to show isn't known.
		return if sessions.state:get() == "offline" then "none" else "loading"
	end
	return if now.admin then "empty" else "none"
end

-- Whether the agents page has anything of a team's to show.
function M.shown(): boolean
	return section_kind() ~= "none"
end

-- What the section is headed: the team, by its organization's name where that is known.
local function heading(): string
	local name = team.name()
	return if name then ui.t("agents.team.title_named", { name = name }):get() else ui.t("agents.team.title"):get()
end

-- What the sidebar shows of the team (shell/sidebar.luau), from the same words and rules as this page: whether there is anything (`shown`), in which state ("closed", "loading", "empty", "list"), under which title, how each agent is doing, and what an admin may start there.
M.kind = section_kind
M.heading = heading
M.listed = listed
M.status_of = status_of
M.needing = needing
M.new_agent = new_agent
M.open_groups = groups.open

-- What stands under a team's agent's name: why nobody chats with it where that is so (put away, no device, not the person's to use), else its latest chat with the person, else that there is none.
function M.standing(a: team.Agent): string
	if a.archived then
		return ui.t("agents.detail.archived"):get()
	elseif team.homeless(a) then
		return ui.t("agents.team.no_device"):get()
	elseif not a.canChat then
		return ui.t("agents.team.view_only"):get()
	end
	local latest: team.Chat? = nil
	for _, c in a.chats or {} do
		if not c.archived and (latest == nil or (c.updated or 0) > (latest.updated or 0)) then
			latest = c
		end
	end
	return if latest and latest.title ~= "" then latest.title else ui.t("agents.team.detail.no_chats"):get()
end

-- How the team stands, for the heading's line: kept from before while the team isn't heard from.
function M.note(): string?
	local now = team.now:get()
	if now.access == "member" and not now.synced and #now.agents > 0 then
		return ui.t("agents.team.saved_state"):get()
	end
	return nil
end

-- What shows in place of the team's agents while there are none: that the person is out of the team and why, or (to an admin) that there are none yet.
function M.message(): { title: string?, body: string? }?
	local k = section_kind()
	if k == "closed" then
		return { title = ui.t("agents.team.closed_title"):get(), body = team.now:get().reason or "" }
	elseif k == "empty" then
		return { body = ui.t("agents.team.empty"):get() }
	end
	return nil
end

local function open_chat(chat: string, agent: string)
	route.open_team_chat(chat, agent)
end

local function start_chat(agent: string)
	if starting:peek() ~= "" then
		return
	end
	starting:set(agent)
	team.start_chat(agent):after(function(chat: any)
		starting:set("")
		if type(chat) == "string" and chat ~= "" then
			open_chat(chat, agent)
		end
	end, function(err: any)
		starting:set("")
		toast.show { title = ui.t("agents.team.detail.start_failed"):get(), body = parts.why(err), tone = "danger" }
	end)
end

local function delete_agent()
	local id = deleting:peek()
	if id == "" or deleting_busy:peek() then
		return
	end
	deleting_busy:set(true)
	team.delete_agent(id):after(function()
		ui.batch(function()
			deleting_busy:set(false)
			deleting_open:set(false)
		end)
		route.agents()
	end, function(err: any)
		ui.batch(function()
			deleting_busy:set(false)
			deleting_open:set(false)
		end)
		toast.show { title = ui.t("agents.delete.failed"):get(), body = parts.why(err), tone = "danger" }
	end)
end

-- The dialogs the team's part of the agents pages opens. The editor's own is the agents pages' (init.luau).
function M.Dialogs(): Node
	team.watch_admin(function()
		deleting_open:set(false)
		deleting:set("")
	end)
	ui.effect(function()
		if archiving_open:get() then
			local a = team.agent(archiving:get())
			if team.now:get().access ~= "member" or not a or not a.canManage then
				archiving_open:set(false)
				archiving:set("")
			end
		end
	end)
	return ui.column {
		grants.Dialog(),
		groups.Dialog(),
		ds.Dialog {
			open = deleting_open,
			title = (function(): string
				local a = team.agent(deleting:get())
				return ui.t("agents.delete.title", { name = if a then a.name else "" }):get()
			end) :: any,
			body = ui.t("agents.team.delete_body"),
			tone = "danger",
			size = "sm",
			confirm = {
				label = ui.t("agents.delete.confirm"),
				keep_open = true,
				busy = function(): boolean
					return deleting_busy:get()
				end,
				on_click = delete_agent,
			},
		},
		-- Putting one away takes back every member's yes to it reading their connected accounts: that is said before, since each has to say it again.
		ds.Dialog {
			open = archiving_open,
			title = (function(): string
				local a = team.agent(archiving:get())
				return ui.t("agents.archive.title", { name = if a then a.name else "" }):get()
			end) :: any,
			body = ui.t("agents.team.archive_body"),
			size = "sm",
			confirm = {
				label = ui.t("common.archive"),
				on_click = function()
					team.set_agent_archived(archiving:peek(), true):after(function() end, function(err: any)
						toast.show { title = ui.t("agents.archive_failed"):get(), body = parts.why(err), tone = "danger" }
					end)
				end,
			},
		},
	}
end

-- An app by the name the person knows it under, where this computer lists it.
local function app_names(ids: { string }?): string
	local known: { [string]: string } = {}
	for _, app in integrations.now:get().apps do
		known[app.id] = app.name
	end
	local out: { string } = {}
	for _, id in ids or {} do
		table.insert(out, known[id] or id)
	end
	return table.concat(out, ", ")
end

-- One of the person's chats with the agent, or one the agent started from it: that one is read, never written to.
local function chat_row(agent: string)
	return function(_c: team.Chat, _i: number, now: State<team.Chat>): Node
		local id = now:peek().id
		local function child(): boolean
			return team.started_by_agent(now:get())
		end
		return ds.Settings.Row {
			label = function(): string
				local title = now:get().title
				return if title ~= "" then title else ui.t("agents.team.chat.untitled"):get()
			end,
			description = function(): string?
				local c = now:get()
				if not team.started_by_agent(c) then
					-- When something was last said in it.
					return if c.updated > 0 then status.ago(math.max(0, os.time() - c.updated)) else nil
				end
				local a = team.agent(agent)
				return ui.t("agents.team.detail.started_by", { name = if a then a.name else "" }):get()
			end,
			truncate = true,
			-- One the agent started stands under the person's own chat it came from, set in.
			lead = ui.show(
				child,
				ui.row { shrink = 0, items = "center", color = "$text.tertiary", pl = "$space.5", ds.Icon { name = "eye", size = 16 } },
				ui.row { shrink = 0, items = "center", color = "$text.tertiary", ds.Icon { name = "chat-round-line", size = 16 } }
			),
			badge = ui.switch(function(): string
				return now:get().status or ""
			end, {
				working = function(): Node
					return ds.StatusTag { kind = "working" }
				end,
				waiting = function(): Node
					return ds.StatusTag { kind = "waiting" }
				end,
				input = function(): Node
					return ds.StatusTag { kind = "input" }
				end,
				failed = function(): Node
					return ds.StatusTag { kind = "failed" }
				end,
				done = function(): Node
					return ds.StatusTag { kind = "done" }
				end,
			}),
			on_click = function()
				open_chat(id, agent)
			end,
		}
	end
end

local function chat_key(c: team.Chat): string
	return c.id
end

-- What the agent may read of the person's: their word, said here, for their own chats with it alone.
local function accounts(id: string): Node
	local function agent(): team.Agent?
		return team.agent(id)
	end
	local consent = ui.state(`team_agent_consent_{id}`, false)
	local saving = ui.state(`team_agent_consent_busy_{id}`, false)
	ui.effect(function()
		local a = agent()
		local want = a ~= nil and a.consented
		if not saving:get() and consent:peek() ~= want then
			consent:set(want)
		end
	end)
	local function say(on: boolean, apps: { string }?)
		saving:set(true)
		team.set_consent(id, on, apps):after(function()
			saving:set(false)
		end, function(err: any)
			saving:set(false)
			toast.show { title = ui.t("agents.team.accounts.failed"):get(), body = parts.why(err), tone = "danger" }
		end)
	end
	local function pending(): { string }
		local a = agent()
		return (if a and a.consented then a.unconsentedApps else nil) or {}
	end
	local function may_read(): Node
		return ds.Settings.Row {
			label = ui.t("agents.team.accounts.may_read"),
			description = function(): string
				local a = agent()
				return ui.t("agents.team.accounts.what", { name = if a then a.name else "" }):get()
			end,
			control = ds.Switch {
				value = consent,
				label = ui.t("agents.team.accounts.may_read"),
				on_change = function(on: boolean)
					-- A yes is for the apps shown beside it, and for no app the agent is given later.
					local a = agent()
					say(on, if on and a and a.integrationsKnown then a.allowedIntegrations else nil)
				end,
			},
		}
	end
	local function apps(): Node
		return ds.Settings.Row {
			label = ui.t("agents.team.accounts.apps"),
			description = function(): string
				local a = agent()
				if not a or not a.integrationsKnown then
					return ui.t("agents.team.accounts.not_known"):get()
				end
				-- Where the team says which of them the person agreed to, those; otherwise what the agent may read at all.
				local list = if a.consented and a.consentedApps then a.consentedApps else a.allowedIntegrations
				local names = app_names(list)
				return if names ~= "" then names else ui.t("agents.team.accounts.none"):get()
			end,
		}
	end
	return ds.Settings.Section {
		title = ui.t("agents.team.accounts.title"),
		-- The word is theirs to give where they may use the agent, and theirs to take back wherever they gave it: the team takes no yes from who may only see it.
		ui.show(function(): boolean
			local a = agent()
			return a ~= nil and ((a.canChat and not a.archived) or a.consented)
		end, function(): Node
			return ds.Settings.Group { may_read(), apps() }
		end, function(): Node
			return ds.Settings.Group { apps() }
		end),
		-- What the agent was given since the person agreed: theirs to allow too, never taken as agreed.
		ui.show(
			function(): boolean
				return #pending() > 0
			end,
			ds.Settings.Group {
				ds.Settings.Row {
					label = ui.t("agents.team.accounts.pending"),
					description = function(): string
						return ui.t("agents.team.accounts.pending_what", { apps = app_names(pending()) }):get()
					end,
					control = ds.Button {
						ui.t("agents.team.accounts.pending_allow") :: any,
						tone = "secondary",
						size = "sm",
						busy = saving,
						on_click = function()
							local a = agent()
							local all = table.clone((if a then a.consentedApps else nil) or {})
							for _, app in pending() do
								table.insert(all, app)
							end
							say(true, all)
						end,
					},
				},
			}
		),
	}
end

-- How the agent is set up, for who keeps it: the team tells nobody else.
local function setup(id: string): Node
	local function agent(): team.Agent?
		return team.agent(id)
	end
	local function listed_or_none(list: { string }?, names: boolean): string
		local words = if names then app_names(list) else table.concat(list or {}, ", ")
		return if words ~= "" then words else ui.t("agents.team.accounts.none"):get()
	end
	return ds.Settings.Section {
		title = ui.t("agents.team.setup.title"),
		ds.Settings.Group {
			ds.Settings.Row {
				label = ui.t("agents.team.edit.device"),
				description = function(): string
					local a = agent()
					if not a then
						return ""
					elseif team.homeless(a) then
						return ui.t("agents.team.setup.device_gone"):get()
					end
					return team.device_name(a.homeDeviceId) or a.homeDeviceId
				end,
			},
			ds.Settings.Row {
				label = ui.t("agents.team.setup.model"),
				description = function(): string
					local a = agent()
					local config = if a then a.config else nil
					if not config or type(config.harness) ~= "string" then
						return ui.t("agents.team.edit.device_default"):get()
					end
					return if type(config.model) == "string" and config.model ~= "" then `{config.harness} · {config.model}` else config.harness
				end,
			},
			ds.Settings.Row {
				label = ui.t("agents.team.edit.apps"),
				description = function(): string
					local a = agent()
					return listed_or_none(if a then a.allowedIntegrations else nil, true)
				end,
			},
			ds.Settings.Row {
				label = ui.t("agents.team.edit.servers"),
				description = function(): string
					local a = agent()
					return listed_or_none(if a then a.allowedServers else nil, false)
				end,
			},
			ds.Settings.Row {
				label = ui.t("agents.detail.instructions"),
				description = function(): string
					local a = agent()
					local words = if a then a.instructions or "" else ""
					return if words ~= "" then words else ui.t("agents.detail.no_instructions"):get()
				end,
			},
		},
	}
end

local function found(id: string): Node
	local function agent(): team.Agent?
		return team.agent(id)
	end
	local function archived(): boolean
		local a = agent()
		return a ~= nil and a.archived == true
	end
	local function may_manage(): boolean
		local a = agent()
		return a ~= nil and a.canManage
	end
	local function may_chat(): boolean
		return team.can_write(agent())
	end
	local function homeless(): boolean
		local a = agent()
		return a ~= nil and not a.archived and team.homeless(a)
	end
	local open_chats = ui.computed(function(): { team.Chat }
		local out: { team.Chat } = {}
		local a = agent()
		for _, c in (if a then a.chats else nil) or {} do
			if not c.archived then
				table.insert(out, c)
			end
		end
		return out
	end)
	local put_away = ui.computed(function(): { team.Chat }
		local out: { team.Chat } = {}
		local a = agent()
		for _, c in (if a then a.chats else nil) or {} do
			if c.archived then
				table.insert(out, c)
			end
		end
		return out
	end)
	local menu_open = ui.use_state(false)
	local more = ds.IconButton {
		icon = "more-horizontal",
		label = ui.t("common.more"),
		size = "lg",
		-- As tall as the head's button beside it: the md step, square.
		w = "$control.height",
		h = "$control.height",
		tone = "quiet",
		on_click = function()
			menu_open:set(not menu_open:peek())
		end,
	}
	local function set_archived(to: boolean)
		menu_open:set(false)
		team.set_agent_archived(id, to):after(function() end, function(err: any)
			toast.show { title = ui.t("agents.archive_failed"):get(), body = parts.why(err), tone = "danger" }
		end)
	end
	local menu = ui.menu(Menu.panel {
		open = menu_open,
		anchor = more,
		placement = { side = "bottom", align = "end", offset = 4 },
		w = 220,
		Menu.Group {
			Menu.Row {
				icon = "pen",
				label = ui.t("common.edit"),
				on_click = function()
					menu_open:set(false)
					editor.open_team(id)
				end,
			},
			Menu.Row {
				icon = "users-group-rounded",
				label = ui.t("agents.team.menu.rights"),
				on_click = function()
					menu_open:set(false)
					grants.open(id)
				end,
			},
			ui.show(
				archived,
				Menu.Row {
					icon = "archive-up-minimalistic",
					label = ui.t("agents.detail.unarchive"),
					on_click = function()
						set_archived(false)
					end,
				},
				Menu.Row {
					icon = "archive-minimalistic",
					label = ui.t("common.archive"),
					on_click = function()
						menu_open:set(false)
						ui.batch(function()
							archiving:set(id)
							archiving_open:set(true)
						end)
					end,
				}
			),
		},
		-- Deleting one is an admin's alone: who only keeps it can put it away.
		ui.show(function(): boolean
			return team.now:get().admin
		end, Menu.Rule {}),
		ui.show(
			function(): boolean
				return team.now:get().admin
			end,
			Menu.Group {
				Menu.Row {
					icon = "trash-bin-minimalistic",
					label = ui.t("common.delete"),
					danger = true,
					on_click = function()
						menu_open:set(false)
						ui.batch(function()
							deleting:set(id)
							deleting_busy:set(false)
							deleting_open:set(true)
						end)
					end,
				},
			}
		),
	})
	-- How it stands, in the words an agent of the person's own has under its name (head.luau): what its chats with them are at, where it runs, the group it is in.
	local function standing(): string
		local a = agent()
		if not a then
			return ""
		end
		local words = { parts.mood_words(MOOD[status_of(a)] or "idle", false) }
		local where = team.device_name(a.homeDeviceId)
		if where and not team.homeless(a) then
			table.insert(words, where)
		end
		if a.groupName and a.groupName ~= "" then
			table.insert(words, a.groupName)
		end
		return table.concat(words, " · ")
	end
	return ui.column {
		w_full = true,
		h_full = true,
		min_h = 0,
		gap = "$space.5",
		-- The head, as an agent of the person's own has it: face, name, role and how it stands; starting a chat is the one thing to do here, the rest is in More.
		ui.row {
			id = "team-agent-head",
			w_full = true,
			shrink = 0,
			items = "center",
			gap = "$space.3",
			ds.AgentCard.Face {
				size = 40,
				name = function(): string
					local a = agent()
					return if a then a.name else ""
				end,
				hue = function(): string?
					local a = agent()
					return if a then model.hue(a) else nil
				end,
				emoji = function(): string?
					local a = agent()
					return if a and a.icon then a.icon.emoji else nil
				end,
				status = function(): ds.StatusKind
					return status_of(agent())
				end,
			},
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$wavex.space.hair",
				ui.row {
					items = "center",
					gap = "$space.2",
					min_w = 0,
					ds.Text {
						function(): string
							local a = agent()
							return if a then a.name else ""
						end,
						style = "heading",
						weight = "$font.weight.semibold",
						truncate = true,
						literal = true,
						shrink = 0,
					},
					ui.show(function(): boolean
						local a = agent()
						return a ~= nil and a.role ~= nil and a.role ~= ""
					end, function(): Node
						return ds.Badge {
							function(): string
								local a = agent()
								return if a and a.role then a.role else ""
							end,
							size = "md",
							shape = "pill",
						}
					end),
					ds.Badge { ui.t("agents.team.badge"), size = "md", shape = "pill", icon = "users-group-rounded" },
					ui.show(archived, function(): Node
						return ds.Badge { ui.t("agents.detail.archived"), size = "md", shape = "pill" }
					end),
					ui.show(function(): boolean
						local a = agent()
						-- One put away or without a device takes no chat from anyone: that is said in its own words, not as a right the person lacks.
						return a ~= nil and not a.canChat and not a.archived and not team.homeless(a)
					end, function(): Node
						return ds.Badge { ui.t("agents.team.view_only"), size = "md", shape = "pill", icon = "eye" }
					end),
					ui.show(homeless, function(): Node
						return ds.Badge { ui.t("agents.team.no_device"), tone = "warning", size = "md", shape = "pill", icon = "wifi-off" }
					end),
				},
				ui.row {
					items = "center",
					gap = "$space.2",
					min_w = 0,
					ds.StatusIcon {
						kind = function(): ds.StatusKind
							return status_of(agent())
						end,
						size = 14,
					},
					ds.Text { standing, style = "caption", tone = "secondary", truncate = true, literal = true },
				},
			},
			ui.show(
				may_chat,
				ds.Button {
					id = "team-agent-start",
					tone = "primary",
					size = "md",
					busy = function(): boolean
						return starting:get() == id
					end,
					on_click = function()
						start_chat(id)
					end,
					ds.Icon { name = "chat-round-line", size = 16 },
					ui.t("agents.team.detail.start_chat") :: any,
				}
			),
			ui.show(function(): boolean
				return may_manage() and team.now:get().access == "member"
			end, ui.div { menu }),
		},
		ui.scroll {
			id = "team-agent-body",
			w_full = true,
			grow = 1,
			min_h = 0,
			ui.column {
				w_full = true,
				max_w = 760,
				gap = "$space.5",
				pb = "$space.6",
				ui.show(function(): boolean
					return team.now:get().access == "closed"
				end, ds.Callout {
					tone = "warning",
					title = ui.t("agents.team.closed_title") :: any,
					body = function(): string
						return team.now:get().reason or ""
					end,
				}),
				ui.show(function(): boolean
					local now = team.now:get()
					return now.access == "member" and not now.synced
				end, ds.Callout { tone = "neutral", icon = "clock-circle", title = ui.t("agents.team.saved_state") :: any }),
				ui.show(function(): boolean
					local a = agent()
					return a ~= nil and not a.canChat and not a.archived and not team.homeless(a) and team.now:get().access == "member"
				end, ds.Callout { tone = "info", icon = "eye", title = ui.t("agents.team.view_only") :: any, body = ui.t("agents.team.detail.no_right") :: any }),
				-- One put away takes no new chat from anyone, and its chats are read only.
				ui.show(function(): boolean
					return archived() and team.now:get().access == "member"
				end, ds.Callout { tone = "neutral", icon = "archive-minimalistic", title = ui.t("agents.detail.archived") :: any, body = ui.t("agents.team.detail.archived_body") :: any }),
				-- Its device was removed from the team: nothing runs it until who keeps it picks another.
				ui.show(function(): boolean
					return homeless() and team.now:get().access == "member"
				end, ds.Callout {
					tone = "warning",
					icon = "wifi-off",
					title = ui.t("agents.team.no_device") :: any,
					body = function(): string
						return ui.t(if may_manage() then "agents.team.detail.no_device_manage" else "agents.team.detail.no_device_body"):get()
					end,
				}),
				ds.Settings.Section {
					title = ui.t("agents.team.detail.chats"),
					ui.show(
						function(): boolean
							return #open_chats:get() == 0
						end,
						ds.Settings.Group {
							ds.Settings.Row {
								label = ui.t("agents.team.detail.no_chats"),
								description = function(): string
									return ui.t(if may_chat() then "agents.team.detail.no_chats_body" else "agents.team.detail.no_chats_view"):get()
								end,
							},
						}
					),
					ds.Settings.Each(open_chats :: any, chat_row(id), { key = chat_key }),
					ui.show(
						function(): boolean
							return #put_away:get() > 0
						end,
						ui.row {
							w_full = true,
							ds.Button {
								(function(): string
									return if show_archived:get()
										then ui.t("agents.team.detail.hide_archived"):get()
										else ui.t("agents.team.detail.show_archived", { n = #put_away:get() }):get()
								end) :: any,
								tone = "ghost",
								size = "sm",
								on_click = function()
									show_archived:set(not show_archived:peek())
								end,
							},
						}
					),
					ui.show(function(): boolean
						return show_archived:get()
					end, ds.Settings.Each(put_away :: any, chat_row(id), { key = chat_key })),
				},
				accounts(id),
				ui.show(may_manage, setup(id)),
			},
		},
	}
end

-- The page of one of the team's agents.
function M.Detail(props: { id: string, waiting: (kind: string) -> Node }): Node
	local id = props.id
	integrations.load()
	return ui.presence(function(): string
		if team.agent(id) then
			return "found"
		end
		local now = team.now:get()
		if now.state == "ready" and (now.synced or now.access ~= "member") then
			return "missing"
		end
		return if sessions.state:get() == "offline" then "offline" else "loading"
	end, function(kind: string): Node
		if kind == "found" then
			return found(id)
		elseif kind == "missing" then
			return ds.EmptyState {
				icon = "users-group-rounded",
				title = ui.t("agents.team.detail.missing_title"),
				body = function(): string
					local now = team.now:get()
					return if now.access == "closed" and now.reason then now.reason else ui.t("agents.team.detail.missing_body"):get()
				end,
				action = { label = ui.t("agents.detail.back"), on_click = route.agents },
				fill = true,
			}
		end
		return props.waiting(kind)
	end, { w_full = true, grow = 1, min_h = 0 })
end

return M
