-- An agent in a line: its picture with how it is doing at the corner, its name, and a line under it (its role, where it runs). A card that is given something to do on a click is a button, with the keys of one.

local Badge = require("@self/badge")
local Icon = require("@self/icon")
local Seat = require("@self/agent_seat")
local Status = require("@self/status")
local Surface = require("@self/surface")
local Text = require("@self/text")
local Tile = require("@self/tile")

local M = {}

export type Size = "sm" | "md" | "lg"
export type Props = {
	name: () -> string,
	-- Its own picture, in place of the tile drawn from its name.
	face: Node?,
	hue: (() -> string?)?,
	emoji: (() -> string?)?,
	image: (() -> string?)?,
	chief: (() -> boolean)?,
	line: (() -> string)?,
	-- How it is doing: a dot at its picture's corner, none while it is idle.
	status: (() -> Status.Kind)?,
	-- The status in words too, at the card's end.
	named: boolean?,
	-- How many things wait for the person.
	needs: (() -> number)?,
	size: Size?,
	kind: Surface.Kind?,
	on_click: (() -> ())?,
	-- What a reader hears for it; its name and line without one.
	label: (() -> string)?,
	class: string?,
	id: string?,
	w: Length?,
	w_full: boolean?,
	-- What stands at its end, after the status and the count.
	[number]: Child,
}

M.FACE = { sm = 28, md = 32, lg = 40 } :: { [Size]: number }

-- A picture with a status at its corner, as every list of agents shows one.
function M.Face(props: {
	name: () -> string,
	face: Node?,
	hue: (() -> string?)?,
	emoji: (() -> string?)?,
	image: (() -> string?)?,
	status: (() -> Status.Kind)?,
	size: number?,
}): Node
	local size = props.size or 40
	local status = props.status
	return ui.div {
		w = size,
		h = size,
		shrink = 0,
		relative = true,
		props.face or Tile {
			size = size,
			label = function(): string?
				return props.name()
			end,
			hue = props.hue,
			emoji = props.emoji,
			src = props.image,
		},
		if status
			then ui.div {
				absolute = true,
				right = -2,
				bottom = -2,
				p = ui.raw(2, "a hair of the page around the dot, to part it from the picture"),
				rounded = "$radius.full",
				bg = "$background",
				hidden = function(): boolean
					return status() == "idle"
				end,
				Seat.Dot { kind = status },
			}
			else nil,
	}
end

function M.AgentCard(props: Props): Node
	local size: Size = props.size or "sm"
	local on_click = props.on_click
	local status, needs = props.status, props.needs
	local trailing: { Child } = {}
	for _, child in ipairs(props :: any) do
		table.insert(trailing, child)
	end
	local card: { [any]: any } = {
		kind = props.kind or "plain",
		class = props.class or "agent-card",
		id = props.id,
		w = props.w,
		w_full = props.w_full,
		px = "$space.2",
		py = "$space.2",
		label = function(): string
			if props.label then
				return props.label()
			end
			local line = if props.line then props.line() else ""
			return if line ~= "" then `{props.name()}, {line}` else props.name()
		end,
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.3",
			M.Face {
				name = props.name,
				face = props.face,
				hue = props.hue,
				emoji = props.emoji,
				image = props.image,
				status = status,
				size = M.FACE[size],
			},
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$space.1",
				ui.row {
					items = "center",
					gap = "$space.1",
					min_w = 0,
					ui.show(function(): boolean
						return props.chief ~= nil and props.chief()
					end, ui.div { color = "$accent", shrink = 0, aria_hidden = true, Icon { name = "star-bold", size = 12 } }),
					Text { props.name, style = "body", truncate = true, literal = true },
				},
				if props.line then Text { props.line, style = "caption", tone = "tertiary", truncate = true, literal = true } else nil,
			},
			if props.named and status
				then ui.switch(function(): string
					return status()
				end, (function(): { [string]: any }
					local cases: { [string]: any } = {}
					for kind in Status.KINDS :: { [string]: any } do
						cases[kind] = function(): Node
							return Status.StatusTag { kind = kind :: Status.Kind }
						end
					end
					return cases
				end)())
				else nil,
			if needs
				then ui.div {
					shrink = 0,
					hidden = function(): boolean
						return needs() < 1
					end,
					Badge.Count { n = needs, tone = "warning", solid = true },
				}
				else nil,
			table.unpack(trailing),
		},
	}
	if on_click then
		card.role = "button"
		card.focusable = true
		card.on_click = on_click
		card.on_key = function(e: KeyEvent): boolean?
			if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
				on_click()
				return true
			end
			return nil
		end
	end
	return Surface(card :: any)
end

return M
