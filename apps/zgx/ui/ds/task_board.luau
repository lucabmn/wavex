-- A board of tasks: a lane per state, a card per task. A card opens its task on a press and can be carried to another lane, or onto another card for a place beside it; whichever would take it shows so at its edge.

local Status = require("@self/status")
local Surface = require("@self/surface")
local Text = require("@self/text")
local locale = require("@self/locale")

local M = {}

M.LANE_W = 252

export type CardProps = {
	title: () -> string,
	-- Who has it and who handed it over, under the title.
	note: (() -> string)?,
	-- The picture of the agent that has it, before the note.
	face: Node?,
	-- How its chat stands, as a dot at the card's end; "" for none.
	status: (() -> string)?,
	on_open: () -> (),
	-- What the card carries when it is dragged; a card without it stays where it is.
	drag: (() -> any)?,
	-- Whether it takes what is carried over it, for a place beside it; a card without `on_drop` takes nothing.
	accepts: ((payload: any) -> boolean)?,
	on_drop: ((payload: any) -> ())?,
	-- Keys of its own (moving it without a mouse), asked before the ones that open it; true for a key it took.
	on_key: ((e: KeyEvent) -> boolean?)?,
	class: string?,
	id: string?,
	-- What stands at its end, after the dot.
	[number]: Child,
}

local DOTS: { Status.Kind } = { "working", "connecting", "waiting", "input", "approval", "failed", "limited", "done", "asleep", "offline" }

function M.TaskCard(props: CardProps): Node
	local status = props.status
	local cases: { [string]: any } = {}
	for _, kind in DOTS do
		cases[kind] = function(): Node
			return Status.StatusDot { kind = kind, size = 8 }
		end
	end
	local trailing: { Child } = {}
	for _, child in ipairs(props :: any) do
		table.insert(trailing, child)
	end
	local drag = props.drag
	local on_drop, on_key = props.on_drop, props.on_key
	local card: { [any]: any } = {
		kind = "plain", depth = "flat", bg = "$surface.raised", rounded = "$radius.xl",
		class = props.class or "task-card",
		id = props.id,
		w_full = true,
		p = "$space.3",
		gap = "$space.2",
		role = "button",
		focusable = true,
		label = props.title,
		on_click = props.on_open,
		on_key = function(e: KeyEvent): boolean?
			if on_key and on_key(e) then
				return true
			end
			if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
				props.on_open()
				return true
			end
			return nil
		end,
		on_drag = drag,
		drag_preview = if drag
			then function(): Node
				return Surface {
					kind = "overlay",
					px = "$space.3",
					py = "$space.2",
					max_w = M.LANE_W,
					Text { props.title(), style = "body", truncate = true, literal = true },
				}
			end
			else nil,
		Text { props.title, style = "body", weight = "$font.weight.medium", wrap = true, literal = true, w_full = true },
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.2",
			props.face,
			Text {
				function(): string
					return if props.note then props.note() else ""
				end,
				style = "caption",
				tone = "tertiary",
				truncate = true,
				literal = true,
				grow = 1,
				min_w = 0,
			},
			if status then ui.switch(function(): string
				return status()
			end, cases) else nil,
			table.unpack(trailing),
		},
	}
	if on_drop then
		-- A card that would take what is carried over it says so at its edge, as a lane does.
		local over = ui.use_state(false)
		card.border_color = function(): string
			return if over:get() then "$accent" else "$wavex.edge"
		end
		card.drop_when = function(payload: any): boolean
			return if props.accepts then props.accepts(payload) == true else true
		end
		card.on_drag_over = function()
			over:set(true)
		end
		card.on_drag_leave = function()
			over:set(false)
		end
		card.on_drop = function(payload: any)
			over:set(false)
			on_drop(payload)
		end
	end
	return Surface(card :: any)
end

export type LaneProps = {
	title: string | Message | () -> string,
	count: () -> number,
	-- Whether it takes what is carried over it; a lane without `on_drop` takes nothing.
	accepts: ((payload: any) -> boolean)?,
	on_drop: ((payload: any) -> ())?,
	-- What an empty lane says.
	empty: (string | Message | () -> string)?,
	w: number?,
	class: string?,
	id: string?,
	mark: Node?,
	-- Its cards.
	[number]: Child,
}

M.Lane = ui.component(function(props: LaneProps): Node
	local over = ui.use_state(false)
	local on_drop = props.on_drop
	local lane: { [any]: any } = {
		kind = "plain", depth = "flat",
		id = props.id,
		class = props.class or "task-lane",
		w = props.w or M.LANE_W,
		shrink = 0,
		p = 0,
		gap = "$space.2",
		role = "group",
		label = props.title,
		-- A lane that would take what is carried over it says so at its edge.
		border_color = function(): string
			return if over:get() then "$accent" else "#00000000"
		end,
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.2",
			px = "$space.1",
			h = 32,
			props.mark,
			Text { props.title, style = "body", weight = "$font.weight.semibold", grow = 1, min_w = 0, truncate = true },
			Text {
				function(): string
					return tostring(props.count())
				end,
				style = "caption",
				tone = "tertiary",
			},
		},
	}
	for _, child in ipairs(props :: any) do
		table.insert(lane, child)
	end
	table.insert(
		lane,
		ui.show(
			function(): boolean
				return props.count() == 0
			end,
			ui.column {
				w_full = true,
				py = "$space.4",
				items = "center",
				Text { props.empty or locale.t("ds.task_board.empty"), style = "caption", tone = "tertiary" },
			}
		)
	)
	if on_drop then
		lane.drop_when = function(payload: any): boolean
			return if props.accepts then props.accepts(payload) == true else true
		end
		lane.on_drag_over = function()
			over:set(true)
		end
		lane.on_drag_leave = function()
			over:set(false)
		end
		lane.on_drop = function(payload: any)
			over:set(false)
			on_drop(payload)
		end
	end
	return Surface(lane :: any)
end)

-- The lanes side by side, wrapping in a narrow window; the board scrolls as a whole.
function M.Board(props: { id: string?, [number]: Child }): Node
	local lanes: { Child } = {}
	for _, child in ipairs(props :: any) do
		table.insert(lanes, child)
	end
	return ui.scroll {
		id = props.id,
		w_full = true,
		grow = 1,
		min_h = 0,
		ui.row {
			w_full = true,
			flex_wrap = true,
			gap = "$space.3",
			items = "start",
			pb = "$space.6",
			table.unpack(lanes),
		},
	}
end

return M
