-- An agent at its desk, as a row of the card that floats over its pod: its picture and name, what it is for, how it is doing as a quiet pill, what it is on now and how much of its work is done, and the way to call it. The row opens the agent; the button at its corner calls it. Every row is as tall in every state, so nothing jumps when a status changes.

local Badge = require("@self/badge")
local Icon = require("@self/icon")
local IconButton = require("@self/icon_button")
local Status = require("@self/status")
local Tile = require("@self/tile")
local control = require("@self/control")
local locale = require("@self/locale")

-- The office's own measures and inks, after dontbemichael's studio and GESTALTUNG: kept as they are, off the spacing scale on purpose.
local function R(v: any): any
	return ui.raw(v, "the office's own measure, after its reference")
end

local M = {}

-- No way to call it, one, or a call with it going on now.
export type Call = "none" | "ready" | "live"
-- Who a row's agent works with now, and how its row says it ("from Maya", "with Felix").
export type Partner = { id: string, text: string, name: string? }

export type Props = {
	name: () -> string,
	-- Its own picture, in place of the tile drawn from its name.
	face: Node?,
	hue: (() -> string?)?,
	emoji: (() -> string?)?,
	status: () -> Status.Kind,
	-- How it is doing in the page's own words, read after its name; the status's name without them.
	words: (() -> string)?,
	-- The same, short, as the pill says it.
	pill: (() -> string)?,
	-- What it is for: its role.
	line: (() -> string)?,
	-- What it is on now: its task, or that it has none.
	task: (() -> string)?,
	-- How much of its work is done, from 0 to 1; none leaves the bar empty.
	progress: (() -> number?)?,
	-- The colour of its pod, for the bar; the same, faint, for the disc its picture sits on; and the dashed rule over it.
	ink: (() -> string)?,
	tint: (() -> string)?,
	rule: (() -> string)?,
	-- Who it works with now, as its role's line ends: who handed it what it is on, or whom it handed work; `face` draws their picture, small.
	partner: (() -> Partner?)?,
	partner_face: ((id: string, size: number) -> Node)?,
	-- The pointer or the focus came onto the row, or left it.
	on_near: ((on: boolean) -> ())?,
	needs: (() -> number)?,
	-- Whether it can be called, and is: the button at the row's corner, with `on_call`. Its name, `Call {name}` without `call_label`.
	call: (() -> Call)?,
	call_label: (() -> string)?,
	on_call: (() -> ())?,
	on_open: () -> (),
	on_focus: (() -> ())?,
	on_blur: (() -> ())?,
	-- Only to be read: nothing to press or focus, where something else opens the agent.
	still: boolean?,
	-- A dashed rule over it: it is not its card's first row.
	divider: boolean?,
	id: string?,
}

-- A row's height, and the rule and room over a row after the first: after the reference, 66 points from a card's top to its first bar, and 78 from bar to bar. The disc a picture sits on, and the picture in it.
M.ROW_H = 56
M.RULE = 22
M.FACE = 28
M.PICTURE = 24

local KINDS: { Status.Kind } = { "working", "connecting", "waiting", "input", "approval", "plan", "done", "failed", "limited", "woke", "asleep", "offline" }

-- The dot for a status that changes in place. Each is built when it first shows.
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

-- The tone a status's pill is in: running is info, finished success, wanting the person warning, gone wrong danger, the rest neutral.
function M.tone(kind: Status.Kind): Badge.Tone
	if kind == "working" or kind == "connecting" or kind == "waiting" then
		return "info"
	elseif kind == "input" or kind == "approval" or kind == "plan" then
		return "warning"
	elseif kind == "done" then
		return "success"
	elseif kind == "failed" or kind == "limited" then
		return "danger"
	end
	return "neutral"
end

-- The pill: a word and, besides the colour, a dot for what runs or waits and a glyph for the rest. `short`: where the name needs the room, only that dot or glyph in the pill's colour, the word in its tooltip and for a screen reader; the glyph's shape still tells the states apart, not the colour alone.
function M.Pill(props: { kind: () -> Status.Kind, text: () -> string, short: (() -> boolean)? }): Node
	local cases: { [string]: any } = {}
	for _, kind in { "working", "connecting", "waiting", "input", "approval", "plan", "done", "failed", "limited", "woke", "idle", "asleep", "offline" } :: { Status.Kind } do
		local glyph = Status.KINDS[kind].glyph
		local dotted = M.tone(kind) == "info" or M.tone(kind) == "warning" or kind == "idle" or kind == "woke"
		-- 20 high, its word a step under the name's: the name is the row's strongest line.
		local function pill(short: boolean): Node
			local tone = M.tone(kind)
			return ui.row {
				class = "office-pill",
				shrink = 0,
				relative = true,
				h = 20,
				min_w = 20,
				px = if short then 0 else R(7),
				gap = R(4),
				justify = "center",
				items = "center",
				rounded = "$radius.full",
				color = `$wavex.tone.{tone}.ink`,
				tooltip = if short then props.text() else nil,
				label = if short then props.text() else nil,
				if tone == "neutral"
					then ui.div { absolute = true, left = 0, right = 0, top = 0, bottom = 0, rounded = "$radius.full", bg = "$text.primary", opacity = 0.07, pointer_events = "none" }
					else ui.div { absolute = true, left = 0, right = 0, top = 0, bottom = 0, rounded = "$radius.full", bg = `$wavex.tone.{tone}.wash`, pointer_events = "none" },
				if dotted
					then ui.div { w = 5, h = 5, shrink = 0, rounded = "$radius.full", bg = `$wavex.tone.{tone}.ink` }
					else ui.div { shrink = 0, y = -0.5, Icon { name = glyph, size = 11 } },
				if short
					then nil
					else ui.text {
						props.text :: any,
						text_size = "$font.size.xs",
						weight = "$font.weight.medium",
						wrap = false,
					},
			}
		end
		cases[kind] = function(): Node
			return pill(false)
		end
		cases[`{kind}:short`] = function(): Node
			return pill(true)
		end
	end
	return ui.switch(function(): string
		local short = props.short and props.short()
		return if short then `{props.kind()}:short` else props.kind()
	end, cases)
end

-- The soft dashed rule between two rows of a card, in `ink`, the theme's faint border without it.
M.Rule = ui.component(function(props: { ink: (() -> string)?, top: any }): Node
	-- zgx gives a canvas its place in the theme only when a property of it is eased: an eased opacity that never changes gives it that.
	local held = ui.tween(ui.use_state(1))
	return ui.canvas {
		class = "office-rule",
		absolute = true,
		left = 0,
		right = 0,
		top = props.top,
		h = 1,
		opacity = held,
		aria_hidden = true,
		pointer_events = "none",
		draw = function(c: any, w: number, _h: number)
			local ink: string
			if props.ink then
				ink = props.ink()
			else
				local v = ui.theme.get("border.subtle")
				ink = if type(v) == "string" then v else "#8080803d"
			end
			c:line(0, 0.5, w, 0.5, ink, 1, { dash = { 3, 3 } })
		end,
	}
end)

-- How wide the partner's picture is, alone.
local PARTNER_FACE = 14

-- Who the row's agent works with now, at the end of its task's line: their picture, small, and "from Maya" or "with Felix"; `short`, the picture alone, its words in its tooltip and for a screen reader. `measured` hears its width with its words.
local function partner_node(props: Props, short: () -> boolean, measured: (text: string, w: number) -> ()): Node
	local list = ui.computed(function(): { Partner }
		local p = (props.partner :: () -> Partner?)()
		return if p then { p } else {}
	end)
	return ui.each(list :: any, function(_p: Partner, _i: number, now: State<Partner>): Node
		local first = now:peek()
		local face = props.partner_face
		return ui.row {
			class = "office-row-partner",
			shrink = 0,
			h = 14,
			gap = R(4),
			items = "center",
			label = first.text,
			tooltip = first.text,
			on_resize = function(to: Size)
				if not short() then
					measured(now:peek().text, to.w)
				end
			end,
			ui.div {
				w = PARTNER_FACE,
				h = PARTNER_FACE,
				shrink = 0,
				aria_hidden = true,
				if face then face(first.id, PARTNER_FACE) else Tile { label = first.name or first.text, size = PARTNER_FACE },
			},
			ui.show(function(): boolean
				return not short()
			end, function(): Node
				return ui.text {
					first.text,
					literal = true,
					shrink = 0,
					wrap = false,
					text_size = R(10.5),
					line_height = 12,
					weight = "$font.weight.medium",
					color = "$text.secondary",
					aria_hidden = true,
				}
			end),
		}
	end, {
		-- The words are in the key: a new "with …" is a new node, its tooltip and label plain words.
		key = function(p: Partner): string
			return p.id .. "\n" .. p.text
		end,
		shrink = 0,
		min_w = 0,
	})
end

-- How clear the call button is while it waits to be shown.
local UNSEEN = 0.001

-- The room between the name, the pill and the call button.
local GAP = 6

local Row = ui.component(function(props: Props): Node
	local function status(): Status.Kind
		return props.status()
	end
	local function quiet(): boolean
		local s = status()
		return s == "idle" or s == "asleep" or s == "offline" or s == "woke"
	end
	local function words(): string
		return if props.words then props.words() else M.words(status())
	end
	local function pill_text(): string
		return if props.pill then props.pill() else Status.KINDS[status()].label
	end
	local face = props.face
		or Tile {
			label = props.name,
			hue = props.hue,
			emoji = props.emoji,
			size = M.PICTURE,
		}
	local function call(): Call
		return if props.call then props.call() else "none"
	end
	local function callable(): boolean
		return call() ~= "none" and props.on_call ~= nil
	end

	-- The name comes first. Measured: the line's width, the name's own, the pill's with its word, the pill's short, and the call button's.
	local line_w = ui.use_state(0)
	local name_w = ui.use_state({ name = "", w = 0 })
	local pill_w = ui.use_state({} :: { [string]: number })
	local short_w = ui.use_state(20)
	local call_w = ui.use_state(24)
	-- The pointer or the focus is on the row or its call button: only then the button shows, unless a call with it goes on.
	local near = ui.use_state(false)
	if props.on_near then
		local on_near = props.on_near :: (boolean) -> ()
		local was = false
		ui.effect(function()
			local on = near:get()
			if on ~= was then
				was = on
				on_near(on)
			end
		end)
	end
	local function call_shown(): boolean
		return callable() and (near:get() or call() == "live")
	end
	local function room(): number
		local w = line_w:get()
		return if call_shown() then w - call_w:get() - GAP else w
	end
	local function natural(): number?
		local n = name_w:get()
		return if n.name == props.name() then n.w else nil
	end
	-- The pill gives way first, to its dot or glyph; only a name that would fill the line alone is cut.
	local function short(): boolean
		local n, p = natural(), pill_w:get()[pill_text()]
		if n == nil or p == nil or line_w:get() <= 0 then
			return false
		end
		return n + GAP + p > room()
	end
	local function cut(): boolean
		local n = natural()
		return short() and n ~= nil and n + GAP + short_w:get() > room()
	end

	-- The task's line, the same way: the task comes first; who it works with gives way to its picture alone, and only a task that would then still not fit is cut, before the picture, never under it.
	local task_line_w = ui.use_state(0)
	local task_w = ui.use_state({ text = "", w = 0 })
	local partner_w = ui.use_state({} :: { [string]: number })
	local function task_text(): string
		return if props.task then props.task() else ""
	end
	local function partner(): Partner?
		return if props.partner then props.partner() else nil
	end
	local function task_natural(): number?
		local t = task_w:get()
		return if t.text == task_text() then t.w else nil
	end
	local function partner_short(): boolean
		local p = partner()
		if not p then
			return false
		end
		local n, full, w = task_natural(), partner_w:get()[p.text], task_line_w:get()
		if n == nil or full == nil or w <= 0 then
			return false
		end
		return n + GAP + full > w
	end
	local function task_cut(): boolean
		local n = task_natural()
		if n == nil or task_line_w:get() <= 0 then
			return false
		end
		local p = partner()
		local beside = 0
		if p then
			beside = GAP + (if partner_short() then PARTNER_FACE else (partner_w:get()[p.text] or PARTNER_FACE))
		end
		return n + beside > task_line_w:get()
	end

	local row = ui.column {
		id = props.id,
		class = "office-row",
		w_full = true,
		shrink = 0,
		h = M.ROW_H + (if props.divider then M.RULE else 0),
		pt = if props.divider then R(M.RULE) else 0,
		relative = true,
		rounded = "$radius.md",
		cursor = if props.still then nil else "pointer",
		role = if props.still then nil else "button",
		focusable = not props.still,
		focus = control.ring,
		label = function(): string
			return `{props.name()}, {words()}`
		end,
		on_click = if props.still then nil else props.on_open,
		-- With a call button, the room around both says where the pointer is.
		on_hover = if props.on_call == nil
			then function(inside: boolean)
				near:set(inside)
			end
			else nil,
		on_focus = function()
			near:set(true)
			if props.on_focus then
				props.on_focus()
			end
		end,
		on_blur = function()
			near:set(false)
			if props.on_blur then
				props.on_blur()
			end
		end,
		on_key = function(e: KeyEvent): boolean?
			if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
				props.on_open()
				return true
			end
			return nil
		end,
		if props.divider then M.Rule { ink = props.rule, top = R(math.floor(M.RULE / 2)) } else nil,
		-- Who: picture on its tinted disc, then the name with the pill at its end, and the role under both with the whole width.
		ui.row {
			w_full = true,
			h = M.FACE,
			gap = R(8),
			items = "start",
			ui.row {
				w = M.FACE,
				h = M.FACE,
				shrink = 0,
				items = "center",
				justify = "center",
				rounded = "$radius.full",
				bg = function(): string
					return if props.tint then R(props.tint()) else "$border.subtle"
				end,
				aria_hidden = true,
				face,
			},
			ui.column {
				grow = 1,
				min_w = 0,
				ui.row {
					class = "office-row-line",
					w_full = true,
					h = 16,
					gap = R(GAP),
					items = "center",
					on_resize = function(to: Size)
						line_w:set(to.w)
					end,
					ui.row {
						grow = 1,
						min_w = 0,
						h_full = true,
						items = "center",
						overflow = "hidden",
						ui.text {
							props.name,
							class = "office-row-name",
							literal = true,
							-- At its own width while it fits, so it can be measured; cut only where it would fill the line alone.
							shrink = function(): number
								return if cut() then 1 else 0
							end,
							min_w = 0,
							text_size = "$font.size.sm",
							line_height = 16,
							weight = "$font.weight.semibold",
							color = function(): string
								return if quiet() then "$text.secondary" else "$text.primary"
							end,
							truncate = cut,
							wrap = false,
							on_resize = function(to: Size)
								if not cut() then
									local name = props.name()
									local n = name_w:peek()
									if n.name ~= name or n.w ~= to.w then
										name_w:set({ name = name, w = to.w })
									end
								end
							end,
						},
					},
					ui.div {
						class = "office-row-pill",
						shrink = 0,
						on_resize = function(to: Size)
							if short() then
								if short_w:peek() ~= to.w then
									short_w:set(to.w)
								end
							else
								local text = pill_text()
								if pill_w:peek()[text] ~= to.w then
									pill_w:set_key({ text }, to.w)
								end
							end
						end,
						M.Pill {
							kind = status,
							text = pill_text,
							short = short,
						},
					},
					-- Room for the call button over the row's corner, while it shows.
					ui.show(call_shown, ui.div {
						w = "$wavex.icon_button.sm",
						shrink = 0,
						on_resize = function(to: Size)
							if call_w:peek() ~= to.w then
								call_w:set(to.w)
							end
						end,
					}),
				},
				-- Its role, under the name and the pill with the line's whole width: cut only where it fills the line alone.
				ui.text {
					function(): string
						return if props.line then props.line() else ""
					end,
					class = "office-row-role",
					literal = true,
					w_full = true,
					h = 12,
					text_size = R(11),
					line_height = 12,
					color = "$text.tertiary",
					truncate = true,
				},
			},
		},
		-- What it is on now, and at the line's end who it works with on it.
		ui.row {
			class = "office-row-task-line",
			w_full = true,
			mt = R(5),
			h = 14,
			gap = R(GAP),
			items = "center",
			on_resize = function(to: Size)
				if task_line_w:peek() ~= to.w then
					task_line_w:set(to.w)
				end
			end,
			ui.row {
				grow = 1,
				min_w = 0,
				h_full = true,
				items = "center",
				overflow = "hidden",
				ui.text {
					task_text,
					class = "office-row-task",
					literal = true,
					-- At its own width while it fits, so it can be measured; cut only where it would not fit beside the picture alone.
					shrink = function(): number
						return if task_cut() then 1 else 0
					end,
					min_w = 0,
					text_size = R(11.5),
					line_height = 14,
					color = function(): string
						return if quiet() then "$text.tertiary" else "$text.secondary"
					end,
					truncate = task_cut,
					wrap = false,
					on_resize = function(to: Size)
						if not task_cut() then
							local text = task_text()
							local t = task_w:peek()
							if t.text ~= text or t.w ~= to.w then
								task_w:set({ text = text, w = to.w })
							end
						end
					end,
				},
			},
			if props.partner
				then partner_node(props, partner_short, function(text: string, w: number)
					if partner_w:peek()[text] ~= w then
						partner_w:set_key({ text }, w)
					end
				end)
				else nil,
		},
		-- How much of its work is done: thin, round at both ends, in its pod's colour, with air above and below.
		ui.div {
			class = "office-row-bar",
			mt = R(6),
			w_full = true,
			h = 3,
			rounded = "$radius.full",
			bg = "$border.subtle",
			overflow = "hidden",
			aria_hidden = true,
			ui.div {
				h_full = true,
				rounded = "$radius.full",
				w = function(): any
					local p = if props.progress then props.progress() else nil
					return `{math.floor(math.clamp(p or 0, 0, 1) * 100 + 0.5)}%`
				end,
				bg = function(): string
					return if props.ink then R(props.ink()) else "$accent"
				end,
			},
		},
	}
	if props.on_call == nil then
		return row
	end
	-- Two controls side by side: a row that opens its agent can't hold the button that calls it. The button shows while the pointer or the focus is on either; it is there for the keyboard all along.
	return ui.div {
		w_full = true,
		shrink = 0,
		relative = true,
		on_hover = function(inside: boolean)
			near:set(inside)
		end,
		row,
		ui.show(
			callable,
			ui.div {
				absolute = true,
				right = 0,
				top = R((if props.divider then M.RULE else 0) - 3),
				IconButton.IconButton {
					class = "agent-seat-call",
					-- The xs step, 24 square, as on every card of the stage.
					size = "md",
					tone = "quiet",
					icon = "waveform",
					-- Unseen until the row is pointed at or focused, yet still there to be hit: zgx hits nothing fully clear, and a pointer on the row has shown it by then.
					opacity = function(): number
						return if call_shown() then 1 else UNSEEN
					end,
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
					-- Reached by the keyboard either way, the button keeps its card out as the row does.
					on_focus = function()
						near:set(true)
						if props.on_focus then
							props.on_focus()
						end
					end,
					on_blur = function()
						near:set(false)
						if props.on_blur then
							props.on_blur()
						end
					end,
				},
			}
		),
	}
end)

function M.Row(props: Props): Node
	return Row(props)
end

-- How many things wait for the person, said for a card's tab.
function M.needs_said(n: number): string
	return locale.s("ds.seat.needs", { n = n })
end

return M
