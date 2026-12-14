-- An agent at its desk, as the card that floats over it: its picture and name, what it is for, how it is doing, what it is on now, how much of its work is done, how much waits for the person, and the way to call it. The card opens the agent; the button at its corner calls it.

local Icon = require("@self/icon")
local IconButton = require("@self/icon_button")
local Plan = require("@self/office_plan")
local Status = require("@self/status")
local Tile = require("@self/tile")
local control = require("@self/control")
local locale = require("@self/locale")

local M = {}

-- No way to call it, one, or a call with it going on now.
export type Call = "none" | "ready" | "live"

export type Props = {
	name: () -> string,
	-- Its own picture, in place of the tile drawn from its name.
	face: Node?,
	hue: (() -> string?)?,
	emoji: (() -> string?)?,
	image: (() -> string?)?,
	chief: (() -> boolean)?,
	status: () -> Status.Kind,
	-- How it is doing in the page's own words, read after its name; the status's name without them.
	words: (() -> string)?,
	-- The same, short, as the card shows it beside its role; the status's name without it.
	pill: (() -> string)?,
	-- What it is for: its role.
	line: (() -> string)?,
	-- What it is on now: its task, or that it has none.
	task: (() -> string)?,
	-- How much of its work is done, from 0 to 1; none draws the bar empty.
	progress: (() -> number?)?,
	-- The colour its desk is in, for the bar; its own hue without one.
	ink: (() -> string?)?,
	-- How many things wait for the person, and how the card says so.
	needs: (() -> number)?,
	needs_words: ((n: number) -> string)?,
	call: (() -> Call)?,
	call_label: (() -> string)?,
	on_open: () -> (),
	on_call: (() -> ())?,
	on_focus: (() -> ())?,
	id: string?,
}

-- The card's size, as the floor makes room for it (ds/office_plan).
M.W, M.H = Plan.CARD_W, Plan.CARD_H
M.FACE = 18
-- From the card's top to the middle of its picture.
M.RISE = 8 + M.FACE / 2

local KINDS: { Status.Kind } = { "working", "connecting", "waiting", "input", "approval", "plan", "done", "failed", "limited", "woke", "asleep", "offline" }

-- The dot for a status that changes in place. Each is built when it first shows: a floor of seats pays for the dots it has.
function M.Dot(props: { kind: () -> Status.Kind, size: number? }): Node
	local cases: { [string]: any } = {}
	for _, kind in KINDS do
		cases[kind] = function(): Node
			return Status.StatusDot { kind = kind, size = props.size or 10 }
		end
	end
	return ui.switch(function(): string
		return props.kind()
	end, cases)
end

function M.words(kind: Status.Kind): string
	return Status.KINDS[kind].long
end

-- The ink a status is said in: the quiet ones in the theme's own quiet inks.
local function ink_of(kind: Status.Kind): string
	return Status.ink(kind)
end

function M.Seat(props: Props): Node
	local function status(): Status.Kind
		return props.status()
	end
	local function words(): string
		return if props.words then props.words() else M.words(status())
	end
	local function needs(): number
		return if props.needs then props.needs() else 0
	end
	local function call(): Call
		return if props.call then props.call() else "none"
	end
	local function callable(): boolean
		return call() ~= "none" and props.on_call ~= nil
	end
	local function bar_ink(): string
		local hue = if props.ink then props.ink() else nil
		hue = hue or (if props.hue then props.hue() else nil)
		return if hue then `$palette.{hue}.500` else "$accent"
	end
	local card = ui.column {
		class = "agent-seat",
		w_full = true,
		h_full = true,
		relative = true,
		px = "$space.3",
		pt = "$space.2",
		gap = "$space.1",
		rounded = "$radius.lg",
		bg = "$popover.bg",
		border = 1,
		border_color = "$border",
		shadow = "$shadow.md",
		overflow = "hidden",
		cursor = "pointer",
		role = "button",
		focusable = true,
		hover = { border_color = "$border.strong" },
		active = { bg = "$surface.raised" },
		focus = control.ring,
		label = function(): string
			local n = needs()
			local said = `{props.name()}, {words()}`
			return if n > 1 then `{said}, {locale.s("ds.seat.needs", { n = n })}` else said
		end,
		on_click = props.on_open,
		on_focus = props.on_focus,
		on_key = function(e: KeyEvent): boolean?
			if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
				props.on_open()
				return true
			end
			return nil
		end,
		-- Who: its picture and its name, with room at the end for the call button over it.
		ui.row {
			w_full = true,
			h = M.FACE,
			gap = "$space.2",
			items = "center",
			ui.div {
				w = M.FACE,
				h = M.FACE,
				shrink = 0,
				-- An agent away is still there: its picture steps back, its name stays readable.
				opacity = function(): number
					return if status() == "offline" then 0.5 else 1
				end,
				props.face or Tile {
					size = M.FACE,
					label = function(): string?
						return props.name()
					end,
					hue = props.hue,
					emoji = props.emoji,
					src = props.image,
				},
			},
			ui.text {
				props.name,
				text_size = "$font.size.sm",
				line_height = "$font.line.sm",
				weight = "$font.weight.semibold",
				color = "$text.primary",
				truncate = true,
				literal = true,
				shrink = 1,
				min_w = 0,
			},
			ui.show(function(): boolean
				return props.chief ~= nil and props.chief()
			end, ui.div { color = "$accent", shrink = 0, aria_hidden = true, Icon { name = "star-bold", size = 12 } }),
			ui.div { grow = 1 },
			ui.show(callable, ui.div { w = "$wavex.icon_button.sm", shrink = 0 }),
		},
		-- What it is for and how it is doing, then what it is on now: two lines held close, under its name.
		ui.column {
			w_full = true,
			gap = 0,
			-- What it is for, and how it is doing.
			ui.row {
				w_full = true,
				gap = "$space.2",
				items = "center",
				ui.text {
					function(): string
						return if props.line then props.line() else ""
					end,
					text_size = "$font.size.xs",
					line_height = "$font.line.xs",
					color = "$text.tertiary",
					truncate = true,
					literal = true,
					grow = 1,
					min_w = 0,
				},
				ui.row {
					class = "agent-seat-status",
					shrink = 0,
					gap = "$space.1",
					items = "center",
					aria_hidden = true,
					M.Dot { kind = status, size = 6 },
					ui.text {
						function(): string
							return if props.pill then props.pill() else Status.KINDS[status()].label
						end,
						text_size = "$font.size.xs",
						line_height = "$font.line.xs",
						weight = "$font.weight.medium",
						color = function(): string
							return ink_of(status())
						end,
						literal = true,
					},
				},
			},
			-- What it is on now, and what waits for the person.
			ui.row {
				w_full = true,
				gap = "$space.2",
				items = "center",
				ui.text {
					function(): string
						return if props.task then props.task() else ""
					end,
					class = "agent-seat-task",
					text_size = "$font.size.xs",
					line_height = "$font.line.xs",
					color = "$text.secondary",
					truncate = true,
					literal = true,
					grow = 1,
					min_w = 0,
				},
				ui.show(
					function(): boolean
						return needs() > 0
					end,
					ui.row {
						class = "agent-seat-needs",
						shrink = 0,
						gap = "$space.1",
						items = "center",
						aria_hidden = true,
						-- How many, on a ring of its own, then what they are.
						ui.row {
							h = 14,
							min_w = 14,
							px = "$space.1",
							rounded = "$radius.full",
							border = 1,
							border_color = "$wavex.status.input",
							items = "center",
							justify = "center",
							ui.text {
								function(): string
									return tostring(needs())
								end,
								text_size = "$font.size.xs",
								line_height = "$font.line.xs",
								weight = "$font.weight.semibold",
								color = "$wavex.status.input",
								tabular = true,
								literal = true,
							},
						},
						ui.text {
							function(): string
								return if props.needs_words then props.needs_words(needs()) else ""
							end,
							text_size = "$font.size.xs",
							line_height = "$font.line.xs",
							weight = "$font.weight.medium",
							color = "$wavex.status.input",
							literal = true,
						},
					}
				),
			},
		},
		-- How much of its work is done.
		ui.div {
			absolute = true,
			left = 12,
			right = 12,
			bottom = 5,
			h = 3,
			rounded = "$radius.full",
			bg = "$surface.sunken",
			aria_hidden = true,
			ui.div {
				h_full = true,
				rounded = "$radius.full",
				bg = bar_ink,
				w = function(): any
					local done = if props.progress then props.progress() else nil
					return if done and done > 0 then `{math.floor(math.clamp(done, 0, 1) * 100 + 0.5)}%` else 0
				end,
			},
		},
	}
	-- Two controls side by side: a card that opens its agent can't hold the button that calls it.
	return ui.div {
		id = props.id,
		w = M.W,
		h = M.H,
		relative = true,
		card,
		ui.show(
			callable,
			ui.div {
				absolute = true,
				right = 6,
				top = 4,
				IconButton.IconButton {
					class = "agent-seat-call",
					size = "sm",
					tone = "quiet",
					icon = "waveform",
					lit = function(): boolean
						return call() == "live"
					end,
					label = function(): string
						return if props.call_label then props.call_label() else locale.s("ds.seat.call", { name = props.name() })
					end,
					on_click = function()
						if props.on_call then
							props.on_call()
						end
					end,
					-- Reached by the keyboard either way, the button brings its card into view as the card itself does.
					on_focus = props.on_focus,
				},
			}
		),
	}
end

return M
