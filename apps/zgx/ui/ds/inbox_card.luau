-- One thing that waits for the person: whose it is, what it is called, what its agent said it needs, and how it stands. The card opens it; what was only read can be put away beside it.

local Button = require("@self/button")
local Seat = require("@self/agent_seat")
local Status = require("@self/status")
local Surface = require("@self/surface")
local Text = require("@self/text")

local M = {}

export type Action = { label: string | Message | () -> string, on_click: () -> (), busy: (State<boolean> | () -> boolean)? }
export type Props = {
	title: () -> string,
	-- Whose it is, under the title.
	from: () -> string,
	-- What the agent said it needs, in its own words; "" for nothing.
	note: (() -> string)?,
	-- "input", "failed" or "done"; anything else shows no status.
	status: () -> string,
	-- The word on its status pill, as the page around it says that status; the status's own word without one.
	pill: ((kind: string) -> string)?,
	-- The picture of the agent it belongs to.
	face: Node?,
	-- What a reader hears for it; its owner and title without one.
	label: (() -> string)?,
	on_open: () -> (),
	-- What can be done beside it while it carries a note: putting it away.
	action: Action?,
	class: string?,
	id: string?,
	max_w: number?,
}

function M.InboxCard(props: Props): Node
	local function note(): string
		return if props.note then props.note() else ""
	end
	local function noted(): boolean
		return note() ~= ""
	end
	-- How it stands, as the office's column says it: the same pill, its glyph and its word.
	local function pill(kind: Status.Kind): () -> Node
		return function(): Node
			return Seat.Pill {
				kind = function(): Status.Kind
					return kind
				end,
				text = function(): string
					return if props.pill then props.pill(kind) else Status.KINDS[kind].label
				end,
			}
		end
	end
	local action = props.action
	local ask = Surface {
		kind = "raised",
		class = props.class or "inbox-card",
		id = props.id,
		grow = 1,
		min_w = 0,
		px = "$space.3",
		py = "$space.3",
		role = "button",
		focusable = true,
		label = function(): string
			return if props.label then props.label() else `{props.from()}: {props.title()}`
		end,
		on_click = props.on_open,
		on_key = function(e: KeyEvent): boolean?
			if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
				props.on_open()
				return true
			end
			return nil
		end,
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.3",
			props.face,
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$space.1",
				Text { props.title, style = "body", truncate = true, literal = true },
				Text { props.from, style = "caption", tone = "tertiary", truncate = true, literal = true },
				ui.show(noted, Text { note, style = "body", tone = "secondary", wrap = true, truncate = true, lines = 3, literal = true }),
			},
			ui.switch(props.status, {
				input = pill("input"),
				failed = pill("failed"),
				done = pill("done"),
			}),
			-- Putting it away, in the card beside how it stands: every card of the list keeps the list's width.
			if action
				then ui.show(noted, Button { action.label :: any, tone = "ghost", size = "sm", busy = action.busy, on_click = action.on_click })
				else nil,
		},
	}
	return ui.row {
		w_full = true,
		max_w = props.max_w,
		items = "center",
		ask,
	}
end

return M
