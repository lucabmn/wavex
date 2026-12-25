-- What the agents pages share: an agent's face with how it is doing (the design system's picture, ds/agent_card, drawn for an agent of the roster), a pressable card, and the words for a mood.

local ds = require("@ds")
local State = require("@ds/agent_state")
local roster = require("@account/roster")
local model = require("@app/screens/agents/model")

local M = {}

-- A card or seat that acts on a click, and on Enter or Space when it has the focus.
function M.pressable(props: { [any]: any }): Node
	local p = table.clone(props)
	local on_click = p.on_click
	local on_key = p.on_key
	p.role = p.role or "button"
	p.focusable = true
	p.on_key = function(e: any): boolean?
		if on_key and on_key(e) then
			return true
		end
		if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
			on_click()
			return true
		end
		return nil
	end
	return ds.Surface(p :: any)
end

function M.mood_words(mood: model.Mood, offline: boolean): string
	if offline and mood ~= "needs" and mood ~= "failed" then
		return ui.t("agents.mood.offline"):get()
	end
	return ui.t(`agents.mood.{mood}`):get()
end

-- How an agent is doing, as the one status a list shows at its picture: by its chats, and away when its device can't be reached. (The office's seats also say when an agent is asleep: stage.luau.)
function M.status(id: string): ds.StatusKind
	local st = model.standing_of(id)
	return State.status(st.mood, st.offline)
end

-- An agent's face: its round picture (its own, its emoji, or the figure drawn for it), with its status at the corner unless `mood` is false. `ring` names the surface it stands on, for the ring around that sign; `status` puts one worked out elsewhere (the office's, which also knows sleep) in place of the chats' own.
function M.Face(props: { agent: () -> roster.Agent?, size: number?, mood: boolean?, ring: string?, status: (() -> ds.StatusKind)? }): Node
	local function agent(): roster.Agent?
		return props.agent()
	end
	return ds.AgentCard.Face {
		size = props.size or 40,
		ring = props.ring,
		seed = function(): string?
			local a = agent()
			return if a then a.id else nil
		end,
		image = function(): string?
			local a = agent()
			return if a and a.icon then a.icon.image else nil
		end,
		-- An agent that is gone has no name to draw a letter from.
		name = (function(): string?
			local a = agent()
			return if a then a.name else nil
		end) :: any,
		hue = function(): string?
			local a = agent()
			return if a then model.hue(a) else nil
		end,
		emoji = function(): string?
			local a = agent()
			return if a and a.icon then a.icon.emoji else nil
		end,
		status = if props.mood == false
			then nil
			elseif props.status then props.status
			else function(): ds.StatusKind
				local a = agent()
				return if a then M.status(a.id) else "idle"
			end,
	}
end

-- What several places mount but must show once (an agent's dialogs: the sidebar, a page and a chat each want them at hand): the first of them still mounted shows it, the rest stand by.
local holders = ui.state("agents_once_holders", {} :: { [string]: { number } })
local next_holder = 0
local Once = ui.component(function(props: { key: string, build: () -> Node }): Node
	next_holder += 1
	local me = next_holder
	local key = props.key
	local function first(): boolean
		local list = holders:get()[key]
		return list ~= nil and list[1] == me
	end
	ui.on_mount(function()
		local all = table.clone(holders:peek())
		local list = table.clone(all[key] or {})
		table.insert(list, me)
		all[key] = list
		holders:set(all)
	end)
	ui.on_cleanup(function()
		local all = table.clone(holders:peek())
		local list = table.clone(all[key] or {})
		local at = table.find(list, me)
		if at then
			table.remove(list, at)
			all[key] = list
			holders:set(all)
		end
	end)
	return ui.div { ui.show(first, props.build) }
end)
function M.Once(key: string, build: () -> Node): Node
	return Once { key = key, build = build }
end

-- What went wrong, in words a toast can carry: the engine's own sentence, or why it couldn't be asked.
function M.why(err: any): string
	local word: any = nil
	if type(err) == "string" then
		word = err
	elseif type(err) == "table" then
		word = err.message
	elseif err ~= nil then
		-- A host error carries its message; a script error is no table to read one from, and its trace is nothing to show the person.
		local ok, said = pcall(function()
			return (err :: any).message
		end)
		word = if ok and type(said) == "string" then said else nil
	end
	if word == "offline" or word == "closed" then
		return ui.t("settings.engine.offline"):get()
	elseif type(word) == "string" and word ~= "" then
		return word
	end
	return ui.t("common.something_went_wrong"):get()
end

-- Shared by the inbox, delegated work and the activity list. At narrow
-- widths move the assignee under the title so the action stays readable.
local Status = require("@ds/status")
local control = require("@ds/control")
local STATUS: { [string]: ds.StatusKind } = {
	doing = "working", blocked = "failed", waiting = "input", done = "done", todo = "idle",
}

function M.lane_status(lane: string): ds.StatusKind
	return STATUS[lane] or "idle"
end

function M.LaneMark(lane: string): Node
	if lane == "todo" then
		return ui.div { w = 13, h = 13, shrink = 0, rounded = "$radius.full", border = 1, border_color = "$border.strong" }
	end
	return Status.StatusIcon { kind = M.lane_status(lane), size = 15 }
end

function M.Activity(p: {
	id: string?, title: () -> string, who: () -> string, agent: () -> roster.Agent?,
	status: () -> ds.StatusKind, time: () -> string, detail: ((narrow: boolean) -> string)?,
	expanded: (() -> boolean)?, on_open: () -> (), label: (() -> string)?,
}): Node
	local narrow = ui.use_state(false)
	local function small(): boolean return narrow:get() end
	local function wide(): boolean return not narrow:get() end
	return ui.button {
		id = p.id, class = if p.expanded then "agents-needs-head" else "activity-thread",
		w_full = true, shrink = 0, items = "center", gap = "$space.3",
		px = "$space.2", py = "$space.2", min_h = 44, rounded = "$radius.lg",
		bg = "#00000000", hover = { bg = "$hover" }, active = { bg = "$pressed" },
		focus = control.ring, cursor = "pointer", expanded = p.expanded, label = p.label or p.title,
		on_click = p.on_open,
		on_resize = function(size)
			if (size.w < 480) ~= narrow:peek() then narrow:set(size.w < 480) end
		end,
		ui.div {
			w = 18, h = 20, shrink = 0, items = "center", justify = "center",
			ui.show(function() return p.status() == "idle" end,
				ui.div { w = 13, h = 13, rounded = "$radius.full", border = 1, border_color = "$border.strong" },
				Status.StatusIcon { kind = p.status, size = 16 }),
		},
		ui.column {
			grow = 1, min_w = 0, gap = "$wavex.space.hair",
			ds.Text { p.title, style = "body", weight = "$font.weight.medium", literal = true, w_full = true, truncate = true },
			ui.show(function() return small() or (p.detail ~= nil and p.detail(false) ~= "") end, function()
				return ds.Text {
					function()
						return if p.detail then p.detail(small()) else p.who()
					end,
					style = "caption", tone = "tertiary", literal = true, w_full = true, truncate = true,
				}
			end),
		},
		ui.show(wide, function()
			return ui.row {
				w = 96, items = "center", gap = "$space.2", shrink = 0,
				ui.show(function() return p.agent() ~= nil end, function()
					return M.Face { agent = p.agent, size = 20, mood = false }
				end),
				ds.Text { p.who, style = "caption", tone = "secondary", literal = true, min_w = 0, truncate = true },
			}
		end),
		ui.row {
			w = 42, shrink = 0, justify = "end",
			ds.Text { p.time, style = "caption", tone = "tertiary", tabular = true, truncate = true },
		},
		ui.div {
			w = 14, shrink = 0, color = "$text.tertiary",
			if p.expanded then ds.Icon { name = function() return if (p.expanded :: any)() then "alt-arrow-up" else "alt-arrow-down" end, size = 14 }
				else ds.Icon { name = "alt-arrow-right", size = 13 },
		},
	}
end

return M
