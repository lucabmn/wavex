-- The team feed and the same threads scoped to a coordinator's chat.
-- A delegated chat belongs to its assignee, even when viewed by its sender.
local ds = require("@ds")
local control = require("@ds/control")
local locale = require("@ds/locale")
local sessions = require("@account/sessions")
local roster = require("@account/roster")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local route = require("@app/screens/shell/route")

local M = {}
M.office = ui.persist("agents_show_office", false)

type Thread = {
	id: string, title: string, who: string, agent: roster.Agent, lane: string,
	at: number, sender: string?, device: string?,
}

local function collect(owner: string?): { Thread }
	local now = sessions.now:get()
	local agents: { [string]: roster.Agent } = {}
	for _, a in model.live:get() do
		agents[a.id] = a
	end
	local by_chat: { [string]: roster.Agent } = {}
	for _, c in now.chats do
		local a = agents[c.agent_id or ""]
		if a then by_chat[c.id] = a end
	end
	local out: { Thread } = {}
	local seen: { [string]: boolean } = {}
	for _, c in now.chats do
		local a = by_chat[c.id]
		if not a then continue end
		local main = a.mainChatId == c.id
		local sender = by_chat[c.assigned_by or ""]
		if (not owner or c.assigned_by == owner) and (not main or c.status == "working" or c.status == "waiting" or model.asks(c) or c.status == "failed") then
			seen[c.id] = true
			table.insert(out, {
				id = c.id, title = if main then c.preview or c.title else c.title,
				agent = a, who = a.name, lane = model.lane(c), at = c.updated,
				sender = if sender then sender.name else nil, device = c.device,
			})
		end
		for _, sub in (now.children or {})[c.id] or {} do
			if owner and c.id ~= owner and sub.assigned_by ~= owner then continue end
			if not sub.child_kind or by_chat[sub.id] or seen[sub.id] then continue end
			seen[sub.id] = true
			local st = sub.status
			local assigned = agents[sub.agent_id or ""]
			local source = by_chat[sub.assigned_by or ""] or a
			table.insert(out, {
				id = sub.id, title = sub.title, agent = assigned or a, who = if assigned then assigned.name else sub.harness_name or sub.harness or a.name,
				at = sub.updated, sender = if source.id ~= sub.agent_id then source.name else nil, device = sub.device,
				lane = if model.asks(sub) or sub.task_lane then model.lane(sub) elseif st == "working" or st == "waiting" then "doing" elseif st == "input" then "waiting" elseif st == "failed" then "blocked" else "done",
			})
		end
	end
	local rank = { waiting = 1, blocked = 2, doing = 3, todo = 4, done = 5 }
	table.sort(out, function(a: Thread, b: Thread): boolean
		if owner and a.lane ~= b.lane then return rank[a.lane] < rank[b.lane] end
		if a.at ~= b.at then return a.at > b.at end
		return a.id < b.id
	end)
	return out
end

local function open(t: Thread)
	require("@app/screens/agents/head").open_chat(t.id)
end

local function rows(list: any): Node
	return ui.each(list, function(t: Thread, _i: number, now: State<Thread>): Node
		return parts.Activity {
			id = "work-thread-" .. t.id,
			title = function() return now:get().title end,
			who = function() return now:get().who end,
			agent = function() return now:get().agent end,
			status = function() return parts.lane_status(now:get().lane) end,
			time = function() return locale.ago_short(os.time() - now:get().at) end,
			label = function()
				local item = now:get()
				return item.who .. " · " .. item.title
			end,
			detail = function(narrow: boolean)
				local item = now:get()
				local device = model.device_name(item.device)
				local handoff = if item.sender then item.sender .. " → " .. item.who elseif narrow then item.who else ""
				return if device and handoff ~= "" then handoff .. "  ·  " .. device else device or handoff
			end,
			on_open = function() open(now:peek()) end,
		}
	end, { w_full = true, key = function(t: Thread) return t.id end })
end

-- Keep chat history readable even if a single goal produced many threads.
function M.Crew(chat: () -> string?): Node
	local list = ui.computed(function(): { Thread }
		local id = chat()
		return if id then collect(id) else {}
	end)
	local expanded = ui.use_state(false)
	return ui.show(function() return #list:get() > 0 end, function()
		return ui.column {
			w_full = true, px = "$space.6", shrink = 0,
			ui.row {
				w_full = true, items = "center", gap = "$space.2",
				ds.Button {
					id = "crew-toggle", tone = "ghost", size = "sm",
					on_click = function() expanded:set(not expanded:peek()) end,
					ds.Icon { name = "alt-arrow-down", size = 14 },
					function(): string
						local waiting = 0
						for _, t in list:get() do
							if t.lane == "waiting" or t.lane == "blocked" then waiting += 1 end
						end
						local label = ui.t("agents.work.delegated"):get() .. "  " .. tostring(#list:get())
						return if waiting == 0 then label else label .. "   ·   " .. ui.t("agents.tabs.inbox"):get() .. "  " .. tostring(waiting)
					end,
				},
			},
			ui.show(expanded, function()
				return ui.scroll { w_full = true, max_h = 164, rows(list) }
			end),
		}
	end)
end

local needs = require("@app/screens/agents/needs")

local function section(title: any, list: any, inbox: boolean?, footer: (() -> Node)?): Node
	local closed = ui.use_state(false)
	return ui.show(function() return #list:get() > 0 end, function()
		return ui.column {
			w_full = true, gap = "$space.1",
			ui.row {
				w_full = true, items = "center", gap = "$space.2",
				ui.button {
					items = "center", gap = "$space.2", h = 32, px = "$space.2", label = title,
					expanded = function() return not closed:get() end,
					bg = "#00000000", rounded = "$radius.md", hover = { bg = "$hover" }, focus = control.ring,
					cursor = "pointer", on_click = function() closed:set(not closed:peek()) end,
					ds.Text { title, style = "body", weight = "$font.weight.semibold" },
					ds.Text { function() return tostring(#list:get()) end, style = "caption", tone = "tertiary", tabular = true },
					ds.Icon { name = function() return if closed:get() then "alt-arrow-right" else "alt-arrow-down" end, size = 12, color = "$text.tertiary" },
				},
				-- The rule ends on the page's edge, not where the rows' hover does.
				ui.div { grow = 1, h = 1, bg = "$border", mr = if inbox then nil else "$space.2" },
				if inbox then ds.IconButton {
					id = "open-inbox", size = "md", tone = "quiet", icon = "arrow-up-right",
					label = ui.t("agents.tabs.inbox"),
					on_click = route.needs_you,
				} else nil,
			},
			ui.show(function() return not closed:get() end, function()
				return ui.column {
					w_full = true,
					if inbox then needs.Inline(route.needs_you, require("@app/screens/agents/head").open_chat) else rows(list),
					if footer then footer() else nil,
				}
			end),
		}
	end)
end

local function feed(starters: () -> Node): Node
	local list = ui.computed(function() return collect(nil) end)
	local active = ui.computed(function()
		local inbox: { [string]: boolean } = {}
		for _, item in needs.items:get() do
			if item.chat then inbox[item.chat] = true end
		end
		local out: { Thread } = {}
		for _, t in list:get() do
			if not inbox[t.id] then table.insert(out, t) end
		end
		return out
	end)
	local function filtered(lane: string)
		return ui.computed(function()
			local out = {}
			for _, t in active:get() do
				if t.lane == lane or (lane == "waiting" and t.lane == "blocked") then
					table.insert(out, t)
				end
			end
			return out
		end)
	end
	local done = filtered("done")
	local more = ui.use_state(5)
	local recent = ui.computed(function()
		local out = {}
		local n = math.min(#done:get(), more:get())
		table.move(done:get(), 1, n, 1, out)
		return out
	end)
	return ui.column {
		-- Its rows' hover hangs past the page's edge, so their words start where the title does.
		id = "team-feed", gap = "$space.5",
		ml = ui.raw(-8, "a row's own inset, hung outside the page's edge"), mr = ui.raw(-8, "a row's own inset, hung outside the page's edge"),
		section(ui.t("agents.tabs.inbox"), needs.items, true),
		section(ui.t("agents.board.lane.doing"), filtered("doing")),
		section(ui.t("agents.work.stalled"), filtered("waiting")),
		section(ui.t("agents.board.lane.todo"), filtered("todo")),
		section(ui.t("agents.work.recent"), recent, false, function()
			return ui.show(function() return #done:get() > more:get() end, function()
				return ds.Button {
					ui.t("common.more") :: any, tone = "ghost", size = "sm",
					on_click = function() more:set(more:peek() + 25) end,
				}
			end)
		end),
		-- Ideas for a team with nothing on its plate: a chat of no agent waiting on the person is not the team's.
		ui.show(function()
			if #list:get() > 0 then return false end
			for _, item in needs.items:get() do
				if item.kind ~= "chat" or item.agent then return false end
			end
			return true
		end, function()
			return starters()
		end),
	}
end

local stage = require("@app/screens/agents/stage")
local runs = require("@app/screens/agents/runs")
local routines = require("@app/screens/agents/routines")
local toast = require("@ds/toast")
local goal = ui.state("team_goal", "")
local busy = ui.state("team_dispatching", false)

local Menu = require("@ds/menu")
local material = require("@ds/material")
local recipient = ui.state("overview_recipient", "")
local function target(): roster.Agent?
	local selected = recipient:get()
	if selected == "" then return stage.chief() end
	local a = roster.agent(selected)
	return if a and not a.archived then a else nil
end

local function dispatch()
	if runs.active() or runs.busy() then return end
	local a = target()
	local raw = goal:peek()
	local text = string.match(raw, "^%s*(.-)%s*$") or ""
	if not a or busy:peek() or text == "" then return end
	local id = route.main_chat_of(a.id)
	if not id then return end
	busy:set(true)
	ui.call("chat.send", { session = id, text = text }):after(function()
		busy:set(false)
		local selected = target()
		if not selected or selected.id ~= a.id or goal:peek() ~= raw then return end
		goal:set("")
		if route.current:peek().name == "office" and not M.office:peek() then
			require("@app/screens/agents/head").open_chat(id)
		end
	end, function(err: any)
		busy:set(false)
		toast.show { title = ui.t("agents.office.talk_failed"):get(), body = parts.why(err), tone = "danger" }
	end)
end

local function composer(input: Ref): Node
	local menu = ui.use_state(false)
	local small = ui.use_state(false)
	local focused = ui.use_state(false)
	local function ready(): boolean
		local a = target()
		return a ~= nil and route.main_chat_of(a.id) ~= nil
	end
	local function name(): string
		local a = target()
		return if a then a.name else ui.t("agents.work.choose"):get()
	end
	local pick = ui.button {
		id = "choose-recipient", label = name, expanded = menu, disabled = busy,
		items = "center", gap = "$space.2", h = 28, px = "$space.2",
		min_w = 0, rounded = "$radius.md", bg = "#00000000",
		hover = { bg = "$hover" }, focus = control.ring, cursor = "pointer",
		on_click = function() menu:set(not menu:peek()) end,
		ui.show(function() return target() ~= nil end, function()
			return parts.Face { size = 22, mood = false, agent = target }
		end),
		ds.Text { name, style = "caption", weight = "$font.weight.medium", literal = true, max_w = 112, truncate = true },
		ds.Icon { name = "alt-arrow-down", size = 13, color = "$text.secondary" },
	}
	local choose = ui.menu(Menu.panel {
		open = menu, anchor = pick, placement = { side = "bottom", align = "start", offset = 6 }, w = 224,
		ui.scroll {
			w_full = true, h = function() return math.min(9, #model.live:get()) * ((ui.theme.get("wavex.menu.row") :: number?) or 28) end,
			ui.each(model.live :: any, function(a: roster.Agent, _i: number, now: State<roster.Agent>)
				return Menu.Row {
					id = "recipient-" .. a.id,
					lead = parts.Face { size = 20, agent = function() return now:get() end, mood = false },
					label = function() return now:get().name end,
					disabled = route.main_chat_of(a.id) == nil,
					checked = function()
						local current = target()
						return current ~= nil and current.id == a.id
					end,
					on_click = function()
						if busy:peek() or not route.main_chat_of(a.id) then return end
						recipient:set(a.id)
						menu:set(false)
					end,
				}
			end, { w_full = true, key = function(a: roster.Agent)
				return if route.main_chat_of(a.id) then a.id else "pending:" .. a.id
			end }),
		},
	})
	return ui.column {
		id = "team-composer", w_full = true, p = "$space.3", gap = "$space.4",
		on_resize = function(size) if small:peek() ~= (size.w < 480) then small:set(size.w < 480) end end,
		bg = material.pick("$wavex.composer.tint", "$wavex.composer.solid"),
		border = 1, rounded = "$wavex.composer.radius",
		border_color = function() return if focused:get() then "$border.strong" else "$wavex.composer.edge" end,
		ds.TextField {
			input_ref = input, value = goal, name = ui.t("agents.work.goal"), quiet = true,
			placeholder = function()
				local a = target()
				if a and not a.chief and not runs.active() then return ui.t("agents.work.message", { name = a.name }):get() end
				return ui.t("agents.work.goal"):get()
			end,
			size = "lg", pl = 4, w_full = true,
			-- A text field also commits on blur. Picking a recipient, opening
			-- a schedule or leaving this page must never send a draft.
			on_key = function(e)
				if e.key ~= "Enter" or runs.active() then return false end
				dispatch()
				return true
			end,
			on_focus_change = function(v) focused:set(v) end,
		},
		ui.row {
			w_full = true, items = "center", gap = "$space.1",
			ui.show(function() return not runs.active() end, choose),
			ui.show(function() return not runs.active() and not small:get() end, ds.Button {
				id = "open-lead", tone = "ghost", size = "sm", ui.t("agents.detail.open_chat") :: any,
				disabled = function() return not ready() end,
				on_click = function()
					local a = target()
					if a then route.agent(a.id) end
				end,
			}),
			ui.show(runs.active, function()
				return ui.row {
					items = "center", grow = 1, min_w = 0, gap = "$space.2", px = "$space.1",
					ds.Icon { name = "users-group-rounded", size = 15, color = "$accent" },
					ds.Text { ui.t("agents.runs.parallel"), weight = "$font.weight.medium", truncate = true, min_w = 0 },
				}
			end),
			ui.show(function() return #model.live:get() > 1 or runs.active() end, function()
				return ds.Button {
					id = "toggle-parallel", size = "sm", tone = "ghost",
					disabled = function() return busy:get() or runs.busy() end,
					on_click = function() runs.toggle(target()) end,
					ui.show(function() return not runs.active() end, ds.Icon { name = "users-group-rounded", size = 14 }),
					function() return ui.t(if runs.active() then "agents.runs.one" else "agents.runs.parallel"):get() end,
				}
			end),
			ui.show(function() return not runs.active() end, ui.div { grow = 1 }),
			ui.show(function() return not runs.active() end, function()
				return ds.IconButton {
					id = "schedule-goal", icon = "clock-circle", label = ui.t("agents.runs.schedule"),
					size = "md", tone = "quiet", w = 28, h = 28, rounded = "$radius.full",
					disabled = function()
						local a = target()
						return not a or not ready() or routines.unable(a.id) or busy:get()
					end,
					on_click = function()
						local a = target()
						if a then routines.open(a.id, nil, goal:peek()) end
					end,
				}
			end),
			ui.show(function() return not runs.active() end, ds.Button {
				id = "dispatch", label = ui.t("agents.office.send"), icon = true, shape = "pill",
				tone = "primary", size = "sm", busy = busy,
				disabled = function() return runs.busy() or not ready() or not string.match(goal:get(), "%S") end,
				on_click = dispatch, ds.Icon { name = "arrow-up", size = 17 },
			}),
		},
		runs.Choices(goal),
	}
end

-- Suggestions only fill the draft. The user can edit it and choose a
-- recipient before sending, just like a message they typed themselves.
local function starters(input: Ref): Node
	local function idea(id: string, icon: string, text: any): Node
		return ui.button {
			id = id, label = text, w_full = true, min_h = 40, px = "$space.2", py = "$space.2",
			gap = "$space.3", items = "center", cursor = "pointer", rounded = "$radius.lg",
			bg = "#00000000", hover = { bg = "$hover" }, focus = control.ring,
			on_click = function()
				if goal:peek() ~= "" or busy:peek() then return end
				goal:set(text:get())
				local el = input:peek()
				if el then el:focus() end
			end,
			ds.Icon { name = icon, size = 16, color = "$text.secondary" },
			ds.Text { text, grow = 1, min_w = 0, wrap = true, tone = "secondary" },
			ds.Icon { name = "arrow-up-right", size = 14, color = "$text.tertiary" },
		}
	end
	return ui.show(function() return goal:get() == "" and not busy:get() end, function()
		return ui.column {
			w_full = true, gap = "$space.1",
			ds.Text { ui.t("agents.work.start"), style = "caption", tone = "tertiary", px = "$space.2" },
			idea("suggest-tour", "widget", ui.t("agents.work.tour")),
			idea("suggest-review", "checklist", ui.t("agents.work.review")),
			idea("suggest-report", "clock-circle", ui.t("agents.work.report")),
		}
	end)
end

function M.Overview(menu: Node): Node
	local narrow = ui.use_state(false)
	local input = ui.ref()
	local function hire()
		require("@app/screens/agents/head").new_agent(if stage.chief() then nil else "chief")
	end
	return ui.scroll {
		id = "agents-overview", w_full = true, h_full = true, min_h = 0,
		ui.column {
			w_full = true, items = "center", px = "$space.5", pt = "$space.6", pb = "$space.6",
			ui.column {
				w_full = true, max_w = 740, gap = "$space.5",
				ui.row {
					w_full = true, items = "center", gap = "$space.2",
					on_resize = function(size) if narrow:peek() ~= (size.w < 414) then narrow:set(size.w < 414) end end,
					ui.text { function() return ui.t(if narrow:get() then "agents.work.overview" else "agents.work.title"):get() end,
						heading = 1, text_size = "$font.size.xl", line_height = "$font.line.xl", weight = "$font.weight.semibold", color = "$text.primary", grow = 1, min_w = 0, truncate = true },
					ds.Button {
						id = "add-agent", size = "md", tone = "secondary", on_click = hire,
						ds.Icon { name = "plus", size = 15 }, function()
							return ui.t(if stage.chief() then "agents.work.add" else "agents.office.create_chief"):get()
						end,
					},
					-- Its sign ends on the page's edge; the button's own inset hangs past it.
					ui.div { mr = ui.raw(-8, "an icon button's inset, hung outside the page's edge"), menu },
				},
				composer(input),
				ui.presence(function()
					local a = target()
					return if a and not runs.active() then a.id else ""
				end, function(id: string)
					if id == "" then return ui.div { h = 0 } end
					return require("@app/screens/agents/tools").Summary { agent = id }
				end, { w_full = true }),
				runs.Results(),
				feed(function() return starters(input) end),
			},
		},
	}
end

return M
