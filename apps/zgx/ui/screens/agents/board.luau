-- The board: the tasks handed to agents, a column per lane. A task is a chat, so pressing one opens it. Dragging one to another lane puts it there by hand, and dropping it on a card gives it a place among that lane's cards. Its menu and Alt with the arrow keys do the same without a mouse.

local ds = require("@ds")
local ContextMenu = require("@ds/context_menu")
local TaskBoard = ds.TaskBoard
local LANE_LEAST = 150
local toast = require("@ds/toast")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local rank = require("@app/screens/agents/rank")

local M = {}

export type Props = {
	-- Only this agent's tasks, without the choice of agent (an agent's own page).
	agent: (() -> string?)?,
	on_open: (chat: string) -> (),
}

-- The states of a task's chat that show as a dot on its card.
local DOT: { [string]: boolean } = { working = true, waiting = true, input = true, failed = true, done = true }

local function handed_by(card: model.Card): string?
	local from = (card.chat :: any).assigned_by
	if not from then
		return nil
	end
	for _, c in sessions.now:get().chats do
		if c.id == from then
			return c.title
		end
	end
	return nil
end

local function couldnt_move(err: any)
	toast.show { title = ui.t("agents.board.couldnt_move"):get(), body = parts.why(err), tone = "danger" }
end

local function moved() end

-- Every task in the lane, in the board's order, whoever it belongs to: a place is a place among all of them.
local function in_lane(name: roster.Lane): { model.Card }
	local out: { model.Card } = {}
	for _, card in model.tasks:peek() do
		if model.lane(card.chat) == name then
			table.insert(out, card)
		end
	end
	return out
end

local function where_is(list: { model.Card }, id: string): number?
	for i, card in list do
		if card.chat.id == id then
			return i
		end
	end
	return nil
end

-- Puts the task in the lane at place `at` among the lane's other cards. Next to a card that has a place, that is one write: a rank between its neighbours'. Among cards nobody has placed, which are in the order of their last word, the ones above it are given the places they already show in, and it the next; the ones below stay as they are. `lane` is what is written as its hand-picked lane.
local function put(id: string, name: roster.Lane, lane: roster.Lane?, at: number)
	local others: { model.Card } = {}
	for _, card in in_lane(name) do
		if card.chat.id ~= id then
			table.insert(others, card)
		end
	end
	at = math.clamp(at, 1, #others + 1)
	local below = others[at]
	local last: string? = nil
	local unplaced: { model.Card } = {}
	for i = 1, at - 1 do
		local r = model.rank(others[i].chat)
		if r then
			last = r
		else
			table.insert(unplaced, others[i])
		end
	end
	local next = if below then model.rank(below.chat) else nil
	if next and #unplaced == 0 and (last == nil or last < next) then
		roster.set_task(id, lane, rank.between(last, next)):after(moved, couldnt_move)
		return
	end
	local keys = rank.after(last, #unplaced + 1)
	for i, card in unplaced do
		-- Its lane is written with its rank, so it keeps the one it had, hand-picked or not.
		roster.set_task(card.chat.id, (card.chat :: any).task_lane, keys[i]):after(moved, couldnt_move)
	end
	roster.set_task(id, lane, keys[#keys]):after(moved, couldnt_move)
end

-- Moves the task up or down by one among the cards `shown` in its lane, which may be one agent's only.
local function step(card: model.Card, shown: { model.Card }, by: number)
	local id = card.chat.id
	local name = model.lane(card.chat)
	local at = where_is(shown, id)
	local beside = if at then shown[at + by] else nil
	if not beside then
		return
	end
	local others: { model.Card } = {}
	for _, each in in_lane(name) do
		if each.chat.id ~= id then
			table.insert(others, each)
		end
	end
	local there = where_is(others, beside.chat.id)
	if there then
		put(id, name, (card.chat :: any).task_lane, if by < 0 then there else there + 1)
	end
end

-- Puts the task in another lane by hand, with no place among its cards.
local function to_lane(id: string, name: roster.Lane)
	roster.set_task(id, name):after(moved, couldnt_move)
end

local function task(on_open: (chat: string) -> (), named: boolean, shown_in: (name: roster.Lane) -> { model.Card })
	return function(_c: model.Card, _i: number, now: State<model.Card>): Node
		local id = now:peek().chat.id
		local function lane_now(): roster.Lane
			return model.lane(now:peek().chat)
		end
		local function beside(by: number): boolean
			local shown = shown_in(lane_now())
			local at = where_is(shown, id)
			return at ~= nil and shown[at + by] ~= nil
		end
		local function step_by(by: number)
			step(now:peek(), shown_in(lane_now()), by)
		end
		local function lane_by(by: number)
			local at = table.find(model.LANES, lane_now())
			local name = if at then model.LANES[at + by] else nil
			if name then
				to_lane(id, name)
			end
		end
		local function menu(): { ContextMenu.Entry }
			local entries: { ContextMenu.Entry } = {
				{
					label = ui.t("common.open"),
					icon = "arrow-up-right",
					on_select = function()
						on_open(id)
					end,
				},
				{ heading = ui.t("agents.board.move_to") },
			}
			local here = lane_now()
			for _, name in model.LANES do
				table.insert(entries, {
					label = ui.t(`agents.board.lane.{name}`),
					checked = function(): boolean
						return name == here
					end,
					disabled = name == here,
					on_select = function()
						to_lane(id, name)
					end,
				})
			end
			table.insert(entries, { separator = true })
			table.insert(entries, {
				label = ui.t("agents.board.move_up"),
				icon = "arrow-up",
				shortcut = "alt+up",
				disabled = not beside(-1),
				on_select = function()
					step_by(-1)
				end,
			})
			table.insert(entries, {
				label = ui.t("agents.board.move_down"),
				icon = "arrow-down",
				shortcut = "alt+down",
				disabled = not beside(1),
				on_select = function()
					step_by(1)
				end,
			})
			return entries
		end
		local card = TaskBoard.TaskCard {
			class = "agent-task",
			title = function(): string
				return now:get().chat.title
			end,
			note = function(): string
				local card = now:get()
				local from = handed_by(card)
				if not named then
					return if from then ui.t("agents.board.from", { name = from }):get() else ""
				end
				return if from then `{card.agent.name} · {ui.t("agents.board.from", { name = from }):get()}` else card.agent.name
			end,
			face = if named
				then parts.Face {
					size = 18,
					mood = false,
					agent = function(): roster.Agent?
						return now:get().agent
					end,
				}
				else nil,
			-- Only what its lane doesn't already say: a task put by hand in another lane than its chat's state would give, e.g. one that failed but sits in To do.
			status = function(): string
				local chat = now:get().chat
				local status = chat.status or ""
				if not DOT[status] then
					return ""
				end
				local lane = model.lane(chat)
				if (status == "failed" and lane ~= "blocked") or (status == "done" and lane ~= "done") then
					return status
				end
				return ""
			end,
			on_open = function()
				on_open(id)
			end,
			-- Alt and an arrow: up and down among the lane's cards, left and right to the lane beside it.
			on_key = function(e: KeyEvent): boolean?
				if not e.alt or e.cmd or e.ctrl then
					return nil
				end
				if e.key == "ArrowUp" then
					step_by(-1)
				elseif e.key == "ArrowDown" then
					step_by(1)
				elseif e.key == "ArrowLeft" then
					lane_by(-1)
				elseif e.key == "ArrowRight" then
					lane_by(1)
				else
					return nil
				end
				return true
			end,
			drag = function(): any
				return { task = id, lane = model.lane(now:peek().chat) }
			end,
			-- Dropped on a card, a task takes the place before it; one from higher up in the same lane, the place after.
			accepts = function(payload: any): boolean
				return type(payload) == "table" and payload.task ~= nil and payload.task ~= id
			end,
			on_drop = function(payload: any)
				local name = lane_now()
				local all = in_lane(name)
				local from, onto = where_is(all, payload.task), where_is(all, id)
				if not onto then
					return
				end
				local lane: roster.Lane? = name
				if from then
					-- Within its lane it keeps the lane it had, hand-picked or not.
					lane = (all[from].chat :: any).task_lane
				end
				-- Counted among the lane's other cards, both places are the one this card holds now.
				put(payload.task, name, lane, onto)
			end,
		}
		return ContextMenu {
			w_full = true,
			label = function(): string
				return ui.t("agents.board.menu", { title = now:get().chat.title }):get()
			end,
			items = menu,
			card,
		}
	end
end

M.Board = ui.component(function(props: Props): Node
	local picked = ui.use_state("")
	-- The lanes share the board's width, side by side down to a narrowest lane; under it they wrap.
	local across = ui.use_state(0)
	local function lane_w(): number
		local w = across:get()
		if w <= 0 then
			return TaskBoard.LANE_W
		end
		local n = #model.LANES
		local gap = (ui.theme.get("space.3") :: number?) or 12
		-- Keep the five states together on a laptop. At smaller sizes
		-- distribute lanes evenly across rows, without a lone final lane.
		if w < n * LANE_LEAST + (n - 1) * gap then
			n = if w >= 3 * 188 + gap * 2 then 3 elseif w >= 2 * 166 + gap then 2 else 1
		end
		return math.max(1, math.floor((w - gap * (n - 1)) / n) - 1)
	end
	local function only(): string?
		if props.agent then
			return props.agent()
		end
		local id = picked:get()
		return if id ~= "" then id else nil
	end
	local shown = ui.computed(function(): { model.Card }
		local id = only()
		if not id then
			return model.tasks:get()
		end
		local out: { model.Card } = {}
		for _, card in model.tasks:get() do
			if card.agent.id == id then
				table.insert(out, card)
			end
		end
		return out
	end)
	local function shown_in(name: roster.Lane): { model.Card }
		local out: { model.Card } = {}
		for _, card in shown:peek() do
			if model.lane(card.chat) == name then
				table.insert(out, card)
			end
		end
		return out
	end
	local function lane(name: roster.Lane): Node
		local cards = ui.computed(function(): { model.Card }
			local out: { model.Card } = {}
			for _, card in shown:get() do
				if model.lane(card.chat) == name then
					table.insert(out, card)
				end
			end
			return out
		end)
		return TaskBoard.Lane {
			id = `agents-lane-{name}`,
			w = lane_w :: any,
			class = "agent-lane",
			mark = parts.LaneMark(name),
			title = ui.t(`agents.board.lane.{name}`),
			count = function(): number
				return #cards:get()
			end,
			accepts = function(payload: any): boolean
				return type(payload) == "table" and payload.task ~= nil and payload.lane ~= name
			end,
			on_drop = function(payload: any)
				to_lane(payload.task, name)
			end,
			empty = ui.t("agents.board.empty_lane"),
			ui.each(cards :: any, task(props.on_open, props.agent == nil, shown_in), {
				key = function(card: model.Card): string
					return card.chat.id
				end,
				w_full = true,
				gap = "$space.2",
			}),
		}
	end
	local lanes: { Node } = {}
	for _, name in model.LANES do
		table.insert(lanes, lane(name))
	end
	return ui.column {
		id = "agents-board",
		w_full = true,
		on_resize = function(size)
			if math.abs(across:peek() - size.w) > 0.5 then
				across:set(size.w)
			end
		end,
		grow = 1,
		min_h = 0,
		-- On its own page, the title stands 24 over the lanes, as every page's does.
		gap = if props.agent then "$space.3" else "$space.5",
		if props.agent
			then nil
			else ui.row {
				w_full = true,
				items = "center", gap = "$space.3",
				ui.text { ui.t("agents.nav.tasks"), heading = 1, text_size = "$font.size.xl", line_height = "$font.line.xl", weight = "$font.weight.semibold", color = "$text.primary", min_w = 0, grow = 1, truncate = true },
				ds.Select {
					value = picked,
					name = ui.t("agents.board.filter"),
					size = "sm",
					w = 164,
					options = function(): { any }
						local options: { any } = { { value = "", label = ui.t("agents.board.all") } }
						for _, a in model.live:get() do
							table.insert(options, { value = a.id, label = a.name })
						end
						return options
					end,
				},
			},
		-- The lanes wrap in a narrow window, and the board scrolls as a whole.
		TaskBoard.Board { table.unpack(lanes) },
	}
end)

return M
