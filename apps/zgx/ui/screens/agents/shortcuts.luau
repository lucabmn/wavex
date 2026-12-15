-- The chats list has a virtualized lead slot. Keep it a fixed height for
-- a given set of rows so a status update cannot move the scroll target.
local ds = require("@ds")
local Menu = require("@ds/menu")
local control = require("@ds/control")
local toast = require("@ds/toast")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local needs = require("@app/screens/agents/needs")
local roster = require("@account/roster")
local route = require("@app/screens/shell/route")

local M = {}
M.together = ui.persist("agent_shortcuts_enabled", true)
-- Until the user picks their own shortcuts, put the coordinator first.
-- Never persist auto-selected ids during a partial roster update.
local pins = ui.persist("agent_shortcuts_pins", nil :: { string }?)
local favorites = ui.computed(function(): { string }
	local chosen = pins:get()
	local ids = {} :: { string }
	if chosen then
		for _, id in chosen do
			local a = roster.agent(id)
			if a and not a.archived and not table.find(ids, id) then table.insert(ids, id) end
			if #ids == 3 then break end
		end
	else
		for _, a in model.live:get() do
			if a.chief then table.insert(ids, a.id) break end
		end
		for _, a in model.live:get() do
			if not table.find(ids, a.id) then table.insert(ids, a.id) end
			if #ids == 3 then break end
		end
	end
	return ids
end)

local function pinned(id: string): boolean
	return table.find(favorites:get(), id) ~= nil
end

function M.pin_label(id: string): string
	return ui.t(if pinned(id) then "agents.shortcuts.unpin" else "agents.shortcuts.pin"):get()
end

function M.toggle(id: string)
	local next_ids = table.clone(favorites:peek())
	local at = table.find(next_ids, id)
	if at then
		table.remove(next_ids, at)
	elseif #next_ids < 3 then
		table.insert(next_ids, id)
	else
		toast.show { title = ui.t("agents.shortcuts.limit"):get() }
		return
	end
	ui.batch(function()
		pins:set(next_ids)
		M.together:set(true)
	end)
end

local function picker(): Node
	local open = ui.use_state(false)
	local anchor = ds.IconButton {
		id = "agent-pins", label = ui.t("agents.shortcuts.manage"),
		icon = "more-horizontal", size = "md", tone = "quiet", lit = open,
		on_click = function() open:set(not open:peek()) end,
	}
	return ui.menu(Menu.panel {
		open = open, anchor = anchor, placement = { side = "bottom", align = "end", offset = 4 }, w = 224,
		ui.scroll {
			w_full = true, h = function()
				return math.min(7, #model.live:get()) * ((ui.theme.get("wavex.menu.row") :: number?) or 28)
			end,
			ui.each(model.live :: any, function(a: roster.Agent, _i: number, now: State<roster.Agent>): Node
				return Menu.Row {
					id = "pin-agent-" .. a.id,
					lead = parts.Face { size = 20, agent = function() return now:get() end, mood = false },
					label = function() return now:get().name end,
					checked = function() return pinned(a.id) end,
					on_click = function() M.toggle(a.id) end,
				}
			end, { w_full = true, key = function(a: roster.Agent) return a.id end }),
		},
		Menu.Row {
			id = "hide-agent-pins", icon = "users-group-rounded", label = ui.t("agents.shortcuts.hide"),
			on_click = function() open:set(false) M.together:set(false) end,
		},
	})
end

local function favorite(index: number): Node
	local function id(): string? return favorites:get()[index] end
	local function agent(): roster.Agent? return roster.agent(id()) end
	local function name(): string
		local a = agent()
		return if a then a.name else ""
	end
	return ui.show(function() return id() ~= nil end, function()
		return ui.button {
			id = "agent-shortcut-" .. tostring(index), label = function() return ui.t("agents.shortcuts.show", { name = name() }):get() end,
			h = 68, direction = "column", items = "center", justify = "center", gap = "$space.1",
			min_w = 0, grow = 1, basis = 0, rounded = "$radius.lg", bg = "#00000000",
			hover = { bg = "$hover" }, focus = control.ring, cursor = "pointer",
			on_click = function()
				local a = agent()
				if a and not a.archived then route.agent(a.id) end
			end,
			parts.Face { size = 36, agent = agent, ring = "$wavex.sidebar.solid" },
			ds.Text { name, style = "caption", weight = "$font.weight.medium", literal = true, align = "center", w_full = true, truncate = true },
		}
	end)
end

local function visible(): boolean
	return M.together:get() and #model.live:get() > 0
end

function M.height(): number
	if not visible() then return 0 end
	return 28 + (if #favorites:get() > 0 then 68 else 0) + (if #needs.items:get() > 0 then 44 else 0)
end

function M.Lead(): Node
	return ui.show(visible, function()
		return ui.column {
			id = "agents-above-chats", w_full = true, shrink = 0,
			ui.row {
				w_full = true, h = 28, items = "center", px = "$space.2",
				ui.button {
					grow = 1, min_w = 0, h = 28, items = "center", label = ui.t("agents.shortcuts.more"),
					bg = "#00000000", cursor = "pointer", focus = control.ring,
					on_click = route.office,
					ds.Text { ui.t("agents.work.people"), style = "caption", tone = "secondary", weight = "$font.weight.medium" },
				},
				picker(),
			},
			ui.show(function() return #favorites:get() > 0 end, function()
				return ui.row { h = 68, w_full = true, items = "center", favorite(1), favorite(2), favorite(3) }
			end),
			ui.show(function() return #needs.items:get() > 0 end, function()
				local function summary(): string
					local item = needs.items:get()[1]
					return if item then (if item.kind == "chat" then item.note or item.title else item.title) else ""
				end
				return ui.button {
					id = "agent-shortcut-question", label = summary, h = 44, w_full = true, items = "center",
					px = "$space.2", gap = "$space.2", rounded = "$radius.lg", cursor = "pointer",
					bg = "#00000000", hover = { bg = "$hover" }, focus = control.ring, on_click = route.needs_you,
					ds.Icon { name = "chat-round-line", size = 15, color = "$accent" },
					ds.Text { summary, grow = 1, min_w = 0, tone = "accent", style = "caption", literal = true, lines = 2, truncate = true, wrap = true },
					ds.Icon { name = "alt-arrow-right", size = 12, color = "$text.tertiary" },
				}
			end),
		}
	end)
end

return M
