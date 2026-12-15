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
		return ui.button {
			id = "work-thread-" .. t.id,
			w_full = true, items = "center", gap = "$space.3",
			px = "$space.2", py = "$space.2", rounded = "$radius.lg",
			bg = "#00000000", hover = { bg = "$hover" }, active = { bg = "$pressed" },
			focus = control.ring, cursor = "pointer",
			label = function(): string
				return now:get().who .. " · " .. now:get().title
			end,
			on_click = function() open(now:peek()) end,
			parts.Face { size = 30, mood = false, agent = function() return now:get().agent end },
			ui.column {
				grow = 1, min_w = 0, gap = "$wavex.space.hair",
				ds.Text {
					function() return now:get().title end,
					style = "body", weight = "$font.weight.medium", literal = true, truncate = true, w_full = true,
				},
				ds.Text {
					function(): string
						local item = now:get()
						local who = if item.sender then item.sender .. " → " .. item.who else item.who
						local device = model.device_name(item.device)
						return if device then who .. "  ·  " .. device else who
					end,
					style = "caption", tone = "tertiary", literal = true, truncate = true, w_full = true,
				},
			},
			ds.Text {
				function() return ui.t(`agents.board.lane.{now:get().lane}`):get() end,
				style = "caption", tone = "secondary",
			},
			ds.Text {
				function() return locale.ago_short(os.time() - now:get().at) end,
				style = "caption", tone = "tertiary",
			},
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

local function section(title: any, list: any): Node
	return ui.show(function() return #list:get() > 0 end, function()
		return ui.column {
			w_full = true, gap = "$space.2",
			ui.row {
				items = "center", gap = "$space.2", px = "$space.2",
				ds.Text { title, style = "body", weight = "$font.weight.semibold" },
				ds.Count { n = function() return #list:get() end },
			},
			rows(list),
		}
	end)
end

function M.Feed(): Node
	local list = ui.computed(function() return collect(nil) end)
	local function filtered(lane: string)
		return ui.computed(function()
			local out = {}
			for _, t in list:get() do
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
	return ui.scroll {
		id = "team-feed", grow = 1, min_h = 0, w_full = true,
		ui.column {
			w_full = true, gap = "$space.5", pb = "$space.4",
			section(ui.t("agents.board.lane.doing"), filtered("doing")),
			section(ui.t("agents.work.stalled"), filtered("waiting")),
			section(ui.t("agents.board.lane.todo"), filtered("todo")),
			section(ui.t("agents.work.recent"), recent),
			ui.show(function() return #done:get() > more:get() end, function()
				return ds.Button {
					ui.t("common.more") :: any, tone = "ghost", size = "sm",
					on_click = function() more:set(more:peek() + 25) end,
				}
			end),
			ui.show(function() return #list:get() == 0 end, function()
				return ds.EmptyState {
					icon = "users-group-rounded", title = ui.t("agents.work.start"),
					body = ui.t("agents.work.hint"), size = "sm",
					action = { label = ui.t("agents.nav.tasks"), on_click = route.tasks },
				}
			end),
		},
	}
end

local stage = require("@app/screens/agents/stage")
local toast = require("@ds/toast")
local goal = ui.state("team_goal", "")
local busy = ui.state("team_dispatching", false)

local function dispatch()
	local a = stage.chief()
	local raw = goal:peek()
	local text = string.match(raw, "^%s*(.-)%s*$") or ""
	if not a or not a.mainChatId or busy:peek() or text == "" then return end
	local id = a.mainChatId :: string
	busy:set(true)
	ui.call("chat.send", { session = id, text = text }):after(function()
		busy:set(false)
		if goal:peek() == raw then goal:set("") end
		if route.current:peek().name == "office" and not M.office:peek() then
			require("@app/screens/agents/head").open_chat(id)
		end
	end, function(err: any)
		busy:set(false)
		toast.show { title = ui.t("agents.office.talk_failed"):get(), body = parts.why(err), tone = "danger" }
	end)
end

function M.Overview(menu: Node): Node
	local function hire()
		require("@app/screens/agents/head").new_agent(if stage.chief() then nil else "chief")
	end
	return ui.column {
		id = "agents-overview", w_full = true, h_full = true, min_h = 0,
		px = "$space.5", pt = "$space.3", gap = "$space.5",
		ui.row {
			w_full = true, items = "center", gap = "$space.2",
			ds.Text { ui.t("agents.work.overview"), style = "heading", weight = "$font.weight.semibold", grow = 1, min_w = 0, truncate = true },
			ds.Button {
				id = "add-agent", size = "lg", tone = "secondary", on_click = hire,
				ds.Icon { name = "plus", size = 14 }, ui.t("agents.office.hire") :: any,
			},
			ui.div { menu },
		},
		ui.presence(function(): string
			local a = stage.chief()
			return if a and a.mainChatId then a.id else ""
		end, function(id: string): Node
			if id == "" then
				return ds.Button { ui.t("agents.office.create_chief") :: any, tone = "primary", on_click = hire }
			end
			return ds.Surface {
				kind = "plain", depth = "flat", border = 1, border_color = "$border", rounded = "$radius.xl",
				w_full = true, p = "$space.3", gap = "$space.3",
				ui.row {
					w_full = true, items = "center", gap = "$space.3",
					parts.Face { size = 36, agent = stage.chief },
					ui.column {
						grow = 1, min_w = 0, gap = "$wavex.space.hair",
						ds.Text { function()
							local a = stage.chief()
							return if a then a.name else ""
						end, style = "body", weight = "$font.weight.semibold", literal = true, truncate = true },
						ds.Text { ui.t("agents.work.lead"), style = "caption", tone = "secondary" },
					},
					ds.Button {
						id = "open-lead", tone = "ghost", size = "sm", on_click = function() route.agent(id) end,
						ui.t("agents.detail.open_chat") :: any, ds.Icon { name = "arrow-right", size = 14 },
					},
				},
				ui.row {
					w_full = true, items = "center", gap = "$space.2",
					ds.TextField {
						value = goal, name = ui.t("agents.work.goal"),
						placeholder = function() return ui.t("agents.work.goal"):get() end,
						size = "sm", grow = 1, min_w = 0, on_commit = dispatch,
					},
					ds.Button {
						id = "dispatch", tone = "primary", size = "sm", busy = busy,
						disabled = function() return not string.match(goal:get(), "%S") end,
						on_click = dispatch, ui.t("agents.office.send") :: any,
						ds.Icon { name = "arrow-right", size = 14 },
					},
				},
			}
		end, { w_full = true, shrink = 0 }),
		M.Feed(),
	}
end

return M
