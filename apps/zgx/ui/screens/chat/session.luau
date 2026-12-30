-- A session's page: its conversation, virtualized (ds/transcript), a reply streaming into it in place, and room at its foot for the composer, which docks there (s

local ds = require("@ds")
local T = require("@ds/transcript")
local store = require("@app/screens/chat/store")
local route = require("@app/screens/shell/route")
local lanes = require("@app/screens/chat/lanes")
local TurnGlue = require("@app/screens/chat/turn_glue")
local shared = require("@app/screens/chat/shared")
local prefs = require("@app/screens/settings/prefs")
local ReplyImages = require("@app/screens/chat/reply_images")
local FileLinks = require("@app/screens/chat/file_links")
local LinkChips = require("@app/screens/chat/link_chips")
local LinkMenu = require("@app/screens/chat/link_menu")
local Find = require("@app/screens/chat/find")
local boundary = require("@app/screens/shell/boundary")

local pictures = ReplyImages.for_session(function(): any
	local s = store.session:get()
	return if s and s.state ~= "missing" then s else nil
end)
local sessions = require("@account/sessions")
local limits = require("@account/limits")
local seams = require("@app/screens/chat/seams")
local Rewind = require("@app/screens/chat/rewind")
local team = require("@account/team")
local team_bar = require("@app/screens/chat/team_bar")
local agent_head = require("@app/screens/agents/head")
local sent_pictures = ReplyImages.for_attachments(function(): any
	local s = store.session:get()
	if not s or s.state == "missing" then
		return nil
	end
	return { id = s.id, device = s.device, cwd = s.cwd, here = sessions.here:get() }
end)

export type Id = string | () -> string? | State<string?> | nil

local Dock = require("@app/screens/chat/dock")

local function resolve(id: Id): () -> string?
	if type(id) == "string" then
		return function()
			return id
		end
	elseif type(id) == "function" then
		return id :: () -> string?
	elseif id ~= nil then
		local s = id :: any
		return function()
			return s:get()
		end
	end
	return function()
		local now = route.current:get()
		return if now.name == "session" then now.session else nil
	end
end

local SKELETON_AFTER = 400
local made = 0

local function loading(): Node
	return ui.column {
		id = "chat-session-loading",
		w_full = true,
		h_full = true,
		items = "center",
		pt = "$space.8",
		px = "$space.5",
		ui.column {
			w_full = true,
			max_w = function(): number
				return prefs.conversation_width:get()
			end,
			gap = "$space.3",
			ui.row { w_full = true, justify = "end", ds.Skeleton { w = 220, h = 36, rounded = "$wavex.prose.bubble.radius" } },
			ds.Skeleton { w = 120 },
			ds.Skeleton { w_full = true },
			ds.Skeleton { w = "80%" },
			ds.Skeleton { w = "60%" },
		},
	}
end

local function Session(id: Id?): Node
	local which = resolve(id :: any)
	local function open_link(target: string)
		local chat = string.match(target, "^wavex%-chat:([%w%-_]+)$")
		if chat then
			route.open_session(chat)
			return
		end
		local id = which()
		-- A file a team's agent names is on the team's device: there is none to open here.
		if route.team_chat(id) ~= nil then
			return
		end
		local s = store.session:peek()
		local r = FileLinks.resolve(target, if s then s.cwd else nil)
		local panel: any = boundary.load("@app/screens/panel")
		if r and not r.outside and panel and panel.open_file and id then
			(panel.open_file :: any)(id, r.path, route.project:peek(), { line = r.line, column = r.column, end_line = r.end_line })
		end
	end
	ui.effect(function()
		store.open(which())
	end)
	ui.on_cleanup(function()
		ui.after(0, function()
			if route.current:peek().name ~= "session" then
				store.open(nil)
			end
		end)
	end)
	local offset = shared.offset
	local room = Dock.room(function(): number
		return shared.dock_h:get()
	end, function(): number
		return shared.dock_target:get()
	end)
	local entering: { id: string, at_end: boolean }? = nil
	ui.effect(function()
		local s = which()
		local left = shared.shown:peek()
		if s and s ~= left then
			ui.batch(function()
				local places = table.clone(shared.places:peek())
				if left then
					places[left] = shared.anchor:peek()
				end
				local back = places[s]
				shared.places:set(places)
				entering = { id = s, at_end = back == nil }
				offset:set(T.PAST_END)
				shared.anchor:set(back)
				shared.shown:set(s)
			end)
		end
	end)
	made += 1
	local waited = ui.state(`chat_session_waited_{made}`, "")
	ui.effect(function()
		local want = which()
		waited:set("")
		if want then
			ui.after(SKELETON_AFTER, function()
				if which() == want then
					waited:set(want)
				end
			end)
		end
	end)
	local kind = ui.computed(function(): string
		local s = store.session:get()
		local want = which()
		if not want then
			return "missing"
		end
		-- A chat with a team's agent is the team's to show: once it was heard from and shows it no more, the chat is shared no longer, whatever this device still keeps of it.
		local of_team = route.team_chat(want) ~= nil
		if of_team then
			local now = team.now:get()
			if now.state == "ready" and (now.synced or now.access ~= "member") and team.chat(want) == nil then
				return "unshared"
			end
			-- One whose agent the person may only see now: the team opens its chats to who may use it, so there is nothing to show, and the chat is theirs to put away.
			-- The engine says so of a chat itself (`noRight`) also where the person keeps the agent without being given it to use: an admin's, or its keeper's.
			local c, a = team.chat(want)
			if now.state == "ready" and c and c.readOnlyReason == "noRight" then
				return "no_right"
			end
			if now.state == "ready" and now.access == "member" and a and not a.canChat and not a.canManage and a.archived ~= true and not team.homeless(a) then
				return "no_right"
			end
		end
		if not s or s.id ~= want or s.state == "loading" then
			return if waited:get() == want then "loading" else "waiting"
		end
		-- Until the team has been heard from, one of its chats isn't known to be gone.
		if of_team and s.state == "missing" then
			return "loading"
		end
		return s.state
	end)
	local session = ui.computed(function(): string?
		return which()
	end)
	local zone = shared.drop_zone("session")
	-- A message of yours edited where it stands, where the chat's device can (screens/chat/rewind).
	local edit = Rewind.edit(Rewind.props_for(which))
	return ui.column {
		id = "chat-session",
		provide = { session = session },
		on_file_hover = zone.on_file_hover,
		on_file_drop = zone.on_file_drop,
		drop_when = zone.drop_when,
		on_drag_over = zone.on_drag_over,
		on_drag_leave = zone.on_drag_leave,
		on_hover = zone.on_hover,
		on_drop = zone.on_drop,
		w_full = true,
		h_full = true,
		min_h = 0,
		on_key = function(e): boolean
			if e.key == "Escape" and not e.shift and not e.cmd and not e.alt then
				return store.escape()
			end
			return false
		end,
		team_bar.Bar { chat = which },
		-- An agent's main chat is headed by the agent: who it is, how it is doing, and its other pages.
		agent_head.ChatHead { chat = which },
		ui.presence(kind, function(k: string): Node
			if k == "waiting" then
				return ui.div { w_full = true, h_full = true }
			elseif k == "loading" then
				return loading()
			elseif k == "unshared" then
				return ds.EmptyState {
					icon = "users-group-rounded",
					title = ui.t("agents.team.chat.unshared_title") :: any,
					body = function(): string
						local now = team.now:get()
						return if now.access == "closed" and now.reason then now.reason else ui.t("agents.team.chat.unshared_body"):get()
					end,
					action = {
						label = ui.t("agents.detail.back") :: any,
						on_click = route.office,
					},
					fill = true,
				}
			elseif k == "no_right" then
				local id = which()
				local c, a = team.chat(id)
				local own = c ~= nil and not team.started_by_agent(c)
				local agent = if a then a.id else nil
				local function back()
					if agent and team.agent(agent) then
						route.team_agent(agent)
					else
						route.office()
					end
				end
				return ds.EmptyState {
					icon = "users-group-rounded",
					title = ui.t("agents.team.chat.no_right_title") :: any,
					body = function(): string
						local chat, now = team.chat(id)
						local name = if now then now.name else ""
						-- Who keeps the agent, or runs the team, still sees it whole: what they lack is the right to use it.
						if own and chat and chat.readOnlyReason == "noRight" and now and (now.canManage or team.now:get().admin) then
							return ui.t("agents.team.chat.no_right_body_keeper", { name = name }):get()
						end
						return ui.t(if own then "agents.team.chat.no_right_body" else "agents.team.chat.no_right_body_started", { name = name }):get()
					end,
					-- Their own chat is theirs to put away or delete; one the agent started goes with it.
					action = if own and id and c and not c.archived
						then {
							label = ui.t("agents.team.chat.archive") :: any,
							on_click = function()
								team_bar.set_archived(id, true, back)
							end,
						}
						else { label = ui.t("agents.detail.back") :: any, on_click = back },
					secondary = if own and id
						then {
							label = ui.t("agents.team.chat.delete") :: any,
							on_click = function()
								team_bar.ask_delete(id)
							end,
						}
						else nil,
					fill = true,
				}
			elseif k == "missing" then
				return ds.EmptyState {
					icon = "chat-round-line",
					title = ui.t("chat.session.missing_title") :: any,
					body = ui.t("chat.session.missing_body") :: any,
					action = {
						label = ui.t("chat.session.new_chat") :: any,
						on_click = function()
							route.new_chat(nil)
						end,
					},
					fill = true,
				}
			elseif k == "offline" then
				return ds.EmptyState {
					icon = "wifi-off",
					title = ui.t("chat.session.offline_title") :: any,
					body = ui.t("chat.session.offline_body") :: any,
					action = {
						label = ui.t("common.retry") :: any,
						on_click = function()
							store.open(nil)
							store.open(which())
						end,
					},
					fill = true,
				}
			end
			return ui.column {
				hook = "chat.transcript",
				w_full = true,
				h_full = true,
				min_h = 0,
				pb = Dock.page_pad(),
				ui.column {
					w_full = true,
					grow = 1,
					min_h = 0,
					relative = true,
					T.Transcript {
						measure = function(): number
							return prefs.conversation_width:get()
						end,
						side = Dock.SIDE,
						fade_lead = 12,
						messages = store.messages,
						offset = offset,
						keep = shared.anchor,
						session = shared.shown,
						was_at_end = function(id: string): boolean?
							return if entering and entering.id == id then entering.at_end else nil
						end,
						foot = room.foot,
						foot_target = room.foot_target,
						beside = function(): number?
							return shared.pill_width_of("waiting", "window"):get()
						end,
						on_jump_width = shared.pill_teller("jump", "page"),
						draft = store.draft,
						compact = function(): boolean
							return prefs.compact_transcript:get()
						end,
						on_mention = shared.mention,
						chat_of = shared.chat_of,
						open_sender = function(chat: string, title: string)
							local s = which()
							if s then
								lanes.open(s, { kind = "side_chat", id = chat, title = title })
							end
						end,
						turn_state = TurnGlue.of(function(): any
							return store.session:get()
						end, store.messages),
						on_retry = function(message: string)
							local s = which()
							if s then
								store.retry(s, message)
							end
						end,
						on_attach = shared.attach_quote,
						-- An account changed at its limit, or the chat moved: their own line where the engine noted it.
						seam = seams.of,
						-- While the limit card stands over the composer, the last reply's error saying the same is left out.
						hide_error = function(_b: any, m: any): boolean
							local l = limits.of(which())
							if not l or (l.state ~= "asking" and l.state ~= "waiting") then
								return false
							end
							local n = store.messages:len()
							local last = if n > 0 then store.messages:at(n) else nil
							return last ~= nil and last.id == m.id
						end,
						on_reuse = function(m: store.Message)
							shared.lay { text = ds.AgentMentions.plain(m.copy or m.text or ""), atoms = {}, cargo = {}, quotes = {} }
						end,
						edit = edit,
						pictures = pictures,
						sent_pictures = sent_pictures,
						on_open_subagent = function(sub: any)
							local s = which()
							if s then
								lanes.open_subagent(s, sub)
							end
						end,
						open_link = open_link,
						link_chip = LinkChips(function(): any
							return store.session:peek()
						end),
						link_menu = LinkMenu(open_link, function(): any
							return store.session:peek()
						end),
						find = Find.marks(),
					},
					Find.Bar(),
				},
			}
		end, { w_full = true, grow = 1, min_h = 0 }),
		lanes.Overlay(),
	}
end

return Session
