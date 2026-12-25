-- The office: one fixed stage seen from above, the chief's glass office in the middle and a pod per group on the ring around it, after dontbemichael's studio (MIT, see THIRD_PARTY_NOTICES.md). The stage is drawn at 1060 by 816 points and fitted to its room, never panned or zoomed. Over it float real nodes, placed where the stage puts them and kept at their own size: a chip over each quiet pod, a card over each pod where someone works or needs the person, with a dashed stem down to it, and the chief's name plate. A chip rolls out into its card while the pointer or the focus is on it. What moves (scrolling screens, breathing light, swaying plants, an envelope flying from desk to desk) is a node the engine runs, and stands still with motion reduced or the window out of sight.

local Draw = require("@self/office_draw")
local EmptyState = require("@self/empty_state")
local Motion = require("@self/motion")
local prefers = require("@self/prefers")
local Plan = require("@self/office_plan")
local Seat = require("@self/agent_seat")
local Status = require("@self/status")
local Tile = require("@self/tile")
local control = require("@self/control")
local locale = require("@self/locale")

-- The office's own measures and inks, after dontbemichael's studio and GESTALTUNG: kept as they are, off the spacing scale on purpose.
local function R(v: any): any
	return ui.raw(v, "the office's own measure, after its reference")
end

local M = {}

-- A pod's colour, faint: the disc a picture sits on.
local function tinted(ink: string, dark: boolean): string
	return if #ink == 7 then ink .. (if dark then "38" else "24") else ink
end

export type Person = {
	id: string,
	name: string,
	-- The group it sits with; none, or one the office doesn't have, is the team's pod.
	group: string?,
	chief: boolean?,
	hue: string?,
	emoji: string?,
	image: string?,
	status: Status.Kind,
	-- How it is doing in the page's own words, read after its name.
	words: string?,
	-- The same, short, as its pill says it.
	pill: string?,
	-- What it is for: its role.
	line: string?,
	-- What it is on now.
	task: string?,
	-- How much of its work is done, from 0 to 1.
	progress: number?,
	-- How many things wait for the person.
	needs: number?,
	-- How many of its tasks run now.
	doing: number?,
	call: Seat.Call?,
}
export type Group = { id: string, name: string, hue: string? }
-- Something that just happened: a task handed to `to` (by `from`, or by the person when there is none), or `to` now needing the person or having finished.
export type Signal = { kind: "handoff" | "needs" | "done", to: string, from: string? }
-- What to show next: the stage plays `list` each time `seq` changes.
export type Signals = { seq: number, list: { Signal } }
-- What the chief says over its glass office: what the person just sent it, that it is writing, or what it answered.
export type Bubble = { kind: "said" | "typing" | "reply", text: string }
-- Two at work together: `from` handed `to` the `n` tasks between them still at work, or quiet less than a minute. The stage draws a flowing arc between their desks with `n` at its middle, and each one's row says it ("from Maya", "with Felix").
export type Link = { from: string, to: string, n: number }

export type Props = {
	people: () -> { Person },
	groups: () -> { Group },
	-- The five lanes of every task, for the board on the chief's wall; and the chief's own three numbers.
	board: (() -> Draw.Board)?,
	stats: (() -> Draw.Stats?)?,
	signals: State<Signals>?,
	on_open: (id: string) -> (),
	-- Calls an agent from its row on a card, where its `call` allows; and how that button is named.
	on_call: ((id: string) -> ())?,
	call_label: ((name: string) -> string)?,
	-- How a card says that `n` things wait for the person, and that `n` tasks run.
	needs_words: ((n: number) -> string)?,
	doing_words: ((n: number) -> string)?,
	-- An agent's own picture, in place of the tile drawn from its name.
	face: ((id: string, size: number) -> Node)?,
	-- Whether the office is drawn for a dark room; the theme's without it.
	dark: (() -> boolean)?,
	-- What the page floats along the stage's foot.
	bar: Node?,
	-- The chief's speech bubble over its glass office; pressed, it opens the chief.
	bubble: (() -> Bubble?)?,
	-- Who works with whom now.
	links: (() -> { Link })?,
	empty: { title: string | Message | () -> string, body: (string | Message | () -> string)? }?,
	id: string?,
	h: Length?,
}

-- Statuses at which a pod shows its card rather than its chip: someone works, or needs the person.
local OPEN: { [string]: boolean } = { working = true, connecting = true, waiting = true, input = true, approval = true, plan = true, failed = true, limited = true }
M.OPEN = OPEN

-- How long the pointer may be off a chip and its card before the card rolls back.
local LINGER = 220
-- How long the pointer rests on a chip before its card rolls out.
local INTENT = 140
local MARK = 22
local RING = 40
local RING_MS = 820
-- The chief's light onto a group's floor, and the check over a desk where a task finished, after dontbemichael's: how long each shows, and the check's size.
local BEAM_MS = 1300
local BURST = 36
local BURST_MS = 1400
local SKEW = math.deg(math.atan(0.5))

-- Whether the theme is a dark one, by how light its text is.
function M.dark_theme(): boolean
	local _ = ui.theme.current:get()
	local v = ui.theme.get("text.primary")
	local r, g, b = string.match(if type(v) == "string" then v else "", "^#(%x%x)(%x%x)(%x%x)")
	if not r then
		return true
	end
	return 0.2126 * (tonumber(r, 16) :: number) + 0.7152 * (tonumber(g, 16) :: number) + 0.0722 * (tonumber(b, 16) :: number) > 128
end

-- The colour of the room's floor around the stage, for what a page sets beside the office on the same ground.
function M.ground(dark: boolean?): string
	local d = if dark == nil then M.dark_theme() else dark
	return Draw.tokens(d).back_room
end

-- The room's ground under a page that sets something beside the office: drawn as the office draws its own, with the light where the office's stands (`center`, across), so both read as one floor.
M.Room = ui.component(function(props: { center: () -> number }): Node
	-- zgx gives a canvas its place in the theme only when a property of it is eased: an eased opacity that never changes gives it that.
	local held = ui.tween(ui.use_state(1))
	return ui.canvas {
		class = "office-ground",
		absolute = true,
		left = 0,
		top = 0,
		right = 0,
		bottom = 0,
		opacity = held,
		aria_hidden = true,
		pointer_events = "none",
		draw = function(c: any, w: number, h: number)
			Draw.backdrop(c, w, h, M.dark_theme(), props.center())
		end,
	}
end)

-- A pod as the cards show it.
type PodView = {
	key: string,
	n: number,
	group: string?,
	name: string,
	hue: string?,
	-- Who sits there, in the order of their desks; and as the card lists them: those at work or needing the person first, `busy` of them, then the `rest`, who share one line until it rolls out.
	members: { Person },
	shown: { Person }?,
	busy: number?,
	rest: number?,
	slot: Plan.Slot,
	gx: number,
	gy: number,
	open: boolean,
	doing: number,
	needs: number,
	-- Drawn back to its sign, its card lying where another's stays open: how its people stand, as the sign's dot.
	stand: Status.Kind?,
}
type Fly = { n: number, kind: string, x: number, y: number, d: string?, ms: number, a: Plan.Point?, b: Plan.Point? }

-- How a card is shown. `hover` and `focus` hear the pointer and the focus on it; `bare`, without its tab; `still`, only to be read; `all`, a full row for everyone; `wide`, whether the line those at rest share has rolled out, and `widen` rolls it out or back.
type CardOpts = {
	hover: ((inside: boolean) -> ())?,
	focus: ((on: boolean) -> ())?,
	bare: boolean?,
	still: boolean?,
	all: boolean?,
	wide: (() -> boolean)?,
	widen: ((on: boolean) -> ())?,
}
-- What the office tells every card: who an agent works with now, and that the pointer or the focus is on an agent's row.
type Ctx = {
	partner: (id: string) -> Seat.Partner?,
	near: (id: string, on: boolean) -> (),
}

-- Who a card lists, in its order, and how many of them have a full row while the rest line is rolled up.
local function listed(v: PodView): { Person }
	return v.shown or v.members
end
local function busy_of(v: PodView): number
	return v.busy or #v.members
end
local function rest_of(v: PodView): number
	return v.rest or 0
end

-- How tall a card is: a full row for each of `busy`, and for the rest one line, or a row each while it is rolled out.
local function card_tall(v: PodView, wide: boolean, all: boolean?): number
	local n, rest = #listed(v), rest_of(v)
	if all or rest == 0 then
		return Plan.CARD_H + Plan.CARD_ROW_H * (n - 1)
	end
	local full = if wide then n else busy_of(v)
	return Plan.CARD_H + Plan.CARD_ROW_H * (math.max(1, full) - 1) + Plan.REST_H
end

-- The tab over a card: the group's name as written on a quiet pill edged in its colour, how many tasks run as a yellow sticky, and how much waits for the person. On a card rolled out of its chip it lies where the chip was, and a press on it does what a press on the chip does.
local function tab(pod: () -> PodView, props: Props, dark: () -> boolean, open: (() -> ())?): Node
	return ui.row {
		absolute = true,
		left = 9,
		top = -Plan.TAB,
		h = 17,
		gap = R(5),
		items = "center",
		cursor = if open then "pointer" else nil,
		on_click = open,
		ui.row {
			h = 16,
			px = R(6),
			gap = R(4),
			items = "center",
			rounded = R(6),
			bg = function(): string
				return R(Draw.tokens(dark()).card)
			end,
			border = 1,
			border_color = function(): string
				return R(Draw.family(pod().hue, dark()).m)
			end,
			ui.div {
				w = 5,
				h = 5,
				rounded = "$radius.full",
				bg = function(): string
					return R(Draw.family(pod().hue, dark()).acc)
				end,
				aria_hidden = true,
			},
			ui.text {
				function(): string
					return pod().name
				end,
				literal = true,
				text_size = R(12),
				weight = "$font.weight.medium",
				color = "$text.secondary",
				max_w = 120,
				truncate = true,
			},
			-- How many sit in the group, every one of them, at work or not.
			ui.text {
				function(): string
					return tostring(#pod().members)
				end,
				class = "office-tab-count",
				literal = true,
				text_size = R(11),
				weight = "$font.weight.semibold",
				tabular = true,
				color = "$text.tertiary",
				label = function(): string
					return locale.s("ds.office.count", { n = #pod().members })
				end,
			},
		},
		ui.show(function(): boolean
			return pod().doing > 0
		end, ui.row {
			class = "office-sticky",
			w = 17,
			h = 17,
			items = "center",
			justify = "center",
			rotate = -5,
			bg = R("#ffe58a"),
			rounded = R(2),
			shadow = "$shadow.sm",
			label = function(): string
				local n = pod().doing
				return if props.doing_words then (props.doing_words :: (number) -> string)(n) else tostring(n)
			end,
			ui.text {
				function(): string
					return tostring(math.min(pod().doing, 99))
				end,
				literal = true,
				text_size = R(10),
				weight = "$font.weight.semibold",
				font = "$font.mono",
				color = R("#6b5200"),
				aria_hidden = true,
			},
		}),
		ui.show(function(): boolean
			return pod().needs > 0
		end, function(): Node
			return ui.row {
				class = "office-for-you",
				h = 16,
				pl = R(5),
				pr = R(7),
				gap = R(4),
				items = "center",
				rounded = "$radius.full",
				bg = "$wavex.tone.warning.wash",
				ui.div { w = 5, h = 5, rounded = "$radius.full", bg = "$wavex.tone.warning.ink", aria_hidden = true },
				ui.text {
					function(): string
						local n = pod().needs
						return if props.needs_words then (props.needs_words :: (number) -> string)(n) else tostring(n)
					end,
					literal = true,
					text_size = R(11),
					weight = "$font.weight.semibold",
					color = "$wavex.tone.warning.ink",
				},
			}
		end),
	}
end

-- The one flat line those at rest share on a card where others work: their faces overlapping and how many they are. The pointer or the focus on it rolls it out into a row each, above it; it stays at the card's foot, so the pointer stays on it.
local function rest_line(pod: () -> PodView, props: Props, dark: () -> boolean, o: CardOpts): Node
	local first = pod()
	local faces: { Node } = {}
	local list = listed(first)
	for i = busy_of(first) + 1, #list do
		local p = list[i]
		table.insert(faces, ui.div {
			w = 20,
			h = 20,
			ml = if i > busy_of(first) + 1 then R(-6) else 0,
			p = R(1),
			rounded = "$radius.full",
			bg = function(): string
				return R(Draw.tokens(dark()).card)
			end,
			shrink = 0,
			if props.face then props.face(p.id, 18) else Tile { label = p.name, hue = p.hue, emoji = p.emoji, size = 18 },
		})
	end
	local function wide(): boolean
		return if o.wide then o.wide() else false
	end
	local function widen(on: boolean)
		if o.widen then
			(o.widen :: (boolean) -> ())(on)
		end
	end
	local function said(): string
		return locale.s("ds.office.resting", { n = rest_of(pod()) })
	end
	return ui.column {
		class = "office-rest",
		w_full = true,
		shrink = 0,
		h = Plan.REST_H,
		pt = R(Seat.RULE),
		relative = true,
		Seat.Rule {
			ink = function(): string
				return Draw.tokens(dark()).card_rule
			end,
			top = R(math.floor(Seat.RULE / 2)),
		},
		ui.row {
			class = "office-rest-line",
			w_full = true,
			h = 22,
			gap = R(8),
			items = "center",
			rounded = "$radius.md",
			cursor = "pointer",
			role = "button",
			focusable = true,
			focus = control.ring,
			label = function(): string
				local names: { string } = {}
				local v = pod()
				local l = listed(v)
				for i = busy_of(v) + 1, #l do
					table.insert(names, l[i].name)
				end
				return `{said()}: {table.concat(names, ", ")}`
			end,
			on_hover = function(inside: boolean)
				if inside then
					widen(true)
				end
			end,
			on_focus = function()
				widen(true)
				if o.focus then
					(o.focus :: (boolean) -> ())(true)
				end
			end,
			on_blur = function()
				if o.focus then
					(o.focus :: (boolean) -> ())(false)
				end
			end,
			on_click = function()
				widen(true)
			end,
			on_key = function(e: KeyEvent): boolean?
				if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
					widen(not wide())
					return true
				end
				return nil
			end,
			ui.row { items = "center", shrink = 0, aria_hidden = true, faces },
			ui.text {
				said,
				literal = true,
				grow = 1,
				min_w = 0,
				text_size = R(11.5),
				color = "$text.tertiary",
				truncate = true,
				aria_hidden = true,
			},
		},
	}
end

-- A pod's card: its tab, unless it is bare in a list headed by its group, and a row per agent in it; those at rest share one line, unless `o.all` gives everyone a row.
local function card(pod: () -> PodView, props: Props, dark: () -> boolean, o: CardOpts, ctx: Ctx?): Node
	local first = pod()
	local hover, focus, bare, still = o.hover, o.focus, o.bare, o.still
	local w = Plan.card_size(#first.members)
	local folds = not o.all and rest_of(first) > 0
	local rows: { Node } = {}
	for i, p in listed(first) do
		local id = p.id
		local function now(): Person
			for _, m in pod().members do
				if m.id == id then
					return m
				end
			end
			return p
		end
		local row = Seat.Row {
			name = function(): string
				return now().name
			end,
			face = if props.face then props.face(id, Seat.PICTURE) else nil,
			hue = function(): string?
				return now().hue
			end,
			emoji = function(): string?
				return now().emoji
			end,
			status = function(): Status.Kind
				return now().status
			end,
			words = function(): string
				local s = now()
				return s.words or Seat.words(s.status)
			end,
			pill = function(): string
				local s = now()
				return s.pill or Status.KINDS[s.status].label
			end,
			line = function(): string
				return now().line or ""
			end,
			task = function(): string
				return now().task or ""
			end,
			progress = function(): number?
				return now().progress
			end,
			ink = function(): string
				return Draw.family(pod().hue, dark()).acc
			end,
			tint = function(): string
				return tinted(Draw.family(pod().hue, dark()).acc, dark())
			end,
			rule = function(): string
				return Draw.tokens(dark()).card_rule
			end,
			partner = if ctx
				then function(): Seat.Partner?
					return (ctx :: Ctx).partner(id)
				end
				else nil,
			partner_face = if props.face then props.face else nil,
			on_near = if ctx
				then function(on: boolean)
					(ctx :: Ctx).near(id, on)
				end
				else nil,
			on_open = function()
				props.on_open(id)
			end,
			on_focus = if focus
				then function()
					(focus :: (boolean) -> ())(true)
				end
				else nil,
			on_blur = if focus
				then function()
					(focus :: (boolean) -> ())(false)
				end
				else nil,
			divider = i > 1,
			still = still,
			call = if still or not props.on_call
				then nil
				else function(): Seat.Call
					return now().call or "none"
				end,
			call_label = if props.call_label
				then function(): string
					return (props.call_label :: (string) -> string)(now().name)
				end
				else nil,
			on_call = if still or not props.on_call
				then nil
				else function()
					(props.on_call :: (string) -> ())(id)
				end,
		}
		-- Of those at rest, a row each only while their line has rolled out.
		if folds and i > busy_of(first) then
			table.insert(rows, ui.show(function(): boolean
				return if o.wide then o.wide() else false
			end, row))
		else
			table.insert(rows, row)
		end
	end
	return ui.column {
		-- A card over a pod is named after its pod, for whoever needs to find that one.
		id = if bare then nil else "office-card-" .. (string.gsub(first.key, "[^%w]", "-")),
		class = "office-card",
		relative = true,
		w = w,
		shrink = 0,
		pt = R(Plan.CARD_PT),
		px = R(11),
		pb = R(Plan.CARD_PB),
		rounded = R(14),
		-- The scene's own surface with a thin edge: the card belongs to the stage.
		bg = function(): string
			return R(Draw.tokens(dark()).card)
		end,
		border = 1,
		border_color = function(): string
			return R(Draw.tokens(dark()).card_bd)
		end,
		shadow = "$shadow.md",
		role = "group",
		label = function(): string
			local names: { string } = {}
			for _, m in listed(pod()) do
				table.insert(names, m.name)
			end
			return `{pod().name}: {table.concat(names, ", ")}`
		end,
		on_hover = hover,
		if bare then nil else tab(pod, props, dark, if hover and o.all then function()
			props.on_open(pod().members[1].id)
		end else nil),
		rows,
		if folds then rest_line(pod, props, dark, o) else nil,
	}
end

-- A quiet pod's chip: who sits there, overlapping faces and their names, and what waits for the person. A group of more than one shows its sign instead: its faces, its name and how many sit in it.
local function chip(pod: () -> PodView, props: Props, dark: () -> boolean, hover: (inside: boolean) -> (), focus: (on: boolean) -> ()): Node
	local first = pod()
	local sign = #first.members > 1
	local faces: { Node } = {}
	for i, p in first.members do
		table.insert(faces, ui.div {
			w = 22,
			h = 22,
			ml = if i > 1 then R(-7) else 0,
			p = R(1),
			rounded = "$radius.full",
			bg = function(): string
				return R(Draw.tokens(dark()).card)
			end,
			shrink = 0,
			if props.face then props.face(p.id, 20) else Tile { label = p.name, hue = p.hue, emoji = p.emoji, size = 20 },
		})
	end
	local said: Node = if sign
		then ui.row {
			class = "office-sign",
			gap = R(5),
			items = "center",
			aria_hidden = true,
			ui.text {
				function(): string
					return pod().name
				end,
				literal = true,
				text_size = R(12),
				weight = "$font.weight.medium",
				color = "$text.secondary",
				max_w = 150,
				truncate = true,
			},
			ui.text {
				function(): string
					return tostring(#pod().members)
				end,
				class = "office-sign-count",
				literal = true,
				text_size = R(11),
				weight = "$font.weight.semibold",
				tabular = true,
				color = "$text.tertiary",
			},
		}
		else ui.text {
			function(): string
				local names: { string } = {}
				for _, m in pod().members do
					table.insert(names, m.name)
				end
				return table.concat(names, ", ")
			end,
			literal = true,
			text_size = "$font.size.sm",
			weight = "$font.weight.semibold",
			color = "$text.secondary",
			max_w = 260,
			truncate = true,
			aria_hidden = true,
		}
	return ui.row {
		class = if sign then "office-chip office-sign-chip" else "office-chip",
		h = Plan.CHIP_H,
		pl = R(3),
		pr = R(10),
		gap = R(6),
		items = "center",
		rounded = "$radius.full",
		bg = function(): string
			return R(Draw.tokens(dark()).card)
		end,
		border = 1,
		border_color = function(): string
			return R(Draw.tokens(dark()).card_bd)
		end,
		shadow = "$shadow.sm",
		cursor = "pointer",
		pointer_events = "auto",
		role = "button",
		focusable = true,
		focus = control.ring,
		hover = { shadow = "$shadow.md", y = -1 },
		label = function(): string
			local names: { string } = {}
			for _, m in pod().members do
				table.insert(names, m.name)
			end
			local stand = pod().stand
			local how = if stand then `, {Status.KINDS[stand].label}` else ""
			if sign then
				return `{pod().name}, {locale.s("ds.office.count", { n = #pod().members })}{how}: {table.concat(names, ", ")}`
			end
			return `{pod().name}{how}: {table.concat(names, ", ")}`
		end,
		on_hover = hover,
		on_focus = function()
			focus(true)
		end,
		on_blur = function()
			focus(false)
		end,
		on_click = function()
			props.on_open(pod().members[1].id)
		end,
		on_key = function(e: KeyEvent): boolean?
			if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
				props.on_open(pod().members[1].id)
				return true
			end
			return nil
		end,
		ui.row { items = "center", aria_hidden = true, faces },
		said,
		-- Drawn back from its card: how its people stand, as a small dot.
		ui.show(function(): boolean
			return pod().stand ~= nil
		end, function(): Node
			return ui.div {
				class = "office-stand",
				shrink = 0,
				aria_hidden = true,
				Seat.Dot {
					kind = function(): Status.Kind
						return pod().stand or "working"
					end,
					size = 8,
				},
			}
		end),
		ui.show(function(): boolean
			return pod().needs > 0
		end, function(): Node
			return ui.row {
				h = 16,
				pl = "$space.1",
				pr = "$space.2",
				gap = "$space.1",
				items = "center",
				rounded = "$radius.full",
				bg = "$wavex.tone.warning.wash",
				ui.div { w = 5, h = 5, rounded = "$radius.full", bg = "$wavex.tone.warning.ink" },
				ui.text {
					function(): string
						local n = pod().needs
						return if props.needs_words then (props.needs_words :: (number) -> string)(n) else tostring(n)
					end,
					literal = true,
					text_size = "$font.size.xs",
					weight = "$font.weight.medium",
					color = "$wavex.tone.warning.ink",
				},
			}
		end),
	}
end

-- An envelope, for what is handed over.
local function envelope(c: any, w: number, h: number)
	c:rect(0.5, 0.5, w - 1, h - 1, "#ffffff", 2)
	c:stroke(ui.path():rect(0.5, 0.5, w - 1, h - 1, 2), "#8f89f2", 1)
	c:stroke(ui.path():move(1.5, 1.5):line(w / 2, h * 0.58):line(w - 1.5, 1.5), "#8f89f2", 1, { join = "round", cap = "round" })
end

M.Office = ui.component(function(props: Props): Node
	local size = ui.use_state({ w = 0, h = 0 })
	local flying = ui.use_state({} :: { Fly })
	local peek = ui.use_state(nil :: string?)
	local lit = ui.use_state(false)
	local clock = ui.use_state(os.date("*t") :: any)
	local function dark(): boolean
		return if props.dark then props.dark() else M.dark_theme()
	end
	-- What moves runs only while it can be seen, and motion is not reduced.
	local function moving(): boolean
		local shown = true
		local ok, v = pcall(function(): any
			return ui.window.shown:get()
		end)
		if ok and v == false then
			shown = false
		end
		-- Drawn without a GPU, every frame costs the whole window: there nothing moves on its own.
		return shown and not Motion.reduced() and not prefers.software
	end
	-- The clock on the chief's wall moves on each minute, for as long as the office shows.
	local alive = true
	ui.on_cleanup(function()
		alive = false
	end)
	local function tick()
		if not alive then
			return
		end
		local t = os.date("*t") :: any
		clock:set(t)
		ui.after((60 - (t.sec or 0)) * 1000 + 50, tick)
	end
	ui.after((60 - ((os.date("*t") :: any).sec or 0)) * 1000 + 50, tick)

	local plan = ui.computed(function(): Plan.Plan
		return Plan.arrange(props.groups() :: any, props.people() :: any)
	end)
	-- How tall what floats along the foot is, with its margins: the stage keeps clear of it.
	local foot_h = ui.use_state(0)
	local people = ui.computed(function(): { [string]: Person }
		local out: { [string]: Person } = {}
		for _, p in props.people() do
			out[p.id] = p
		end
		return out
	end)
	local function chief(): Person?
		local id = plan:get().chief
		return if id then people:get()[id] else nil
	end
	local base = ui.computed(function(): { PodView }
		local p = plan:get()
		local by = people:get()
		local groups: { [string]: Group } = {}
		for _, g in props.groups() do
			groups[g.id] = g
		end
		local out: { PodView } = {}
		for n, pod in p.pods do
			local members: { Person } = {}
			local busy: { Person } = {}
			local rest: { Person } = {}
			local open, doing, needs = false, 0, 0
			for _, id in pod.members do
				local m = by[id]
				table.insert(members, m)
				local at_it = OPEN[m.status] == true or (m.needs or 0) > 0
				table.insert(if at_it then busy else rest, m)
				open = open or OPEN[m.status] == true
				doing += m.doing or 0
				needs += m.needs or 0
			end
			-- One at rest keeps its row: a line to share takes two.
			if #rest < 2 then
				for _, m in rest do
					table.insert(busy, m)
				end
				rest = {}
			end
			local shown = table.clone(busy)
			for _, m in rest do
				table.insert(shown, m)
			end
			local g = if pod.group then groups[pod.group] else nil
			table.insert(out, {
				key = `{pod.key}:{pod.part}`,
				n = n,
				group = pod.group,
				name = if g then g.name else locale.s("ds.office.team"),
				hue = if g then g.hue else nil,
				members = members,
				shown = shown,
				busy = #busy,
				rest = #rest,
				slot = pod.slot,
				gx = pod.gx,
				gy = pod.gy,
				open = open,
				doing = doing,
				needs = needs,
			})
		end
		return out
	end)
	-- The stage fits the cards over their pods as they stand with the rest line rolled up: rolling it out never moves the stage.
	local fit = ui.computed(function(): Plan.Fit
		local s = size:get()
		local f = foot_h:get()
		local talls: { [number]: number } = {}
		for i, v in base:get() do
			talls[i] = if v.open then card_tall(v, false) else 0
		end
		return Plan.fit(s.w, s.h, plan:get(), if f > 0 then f else nil, talls)
	end)

	-- Where a pod's card lies on the room, its tab included, as the card's own place puts it.
	local function card_box(v: PodView, wide: boolean): { x: number, y: number, w: number, h: number }
		local f, s = fit:get(), size:get()
		local r = Plan.card_rect(v.slot, #v.members, card_tall(v, wide))
		local left = math.clamp(f.x + (r.left + r.w / 2) * f.k - r.w / 2, 8, math.max(8, s.w - r.w - 8))
		local top = if v.slot.mode == "above" then f.y + (r.top + r.h) * f.k - r.h else f.y + r.top * f.k
		top = math.max(8, math.min(top, s.h - foot_h:get() - r.h - 8))
		return { x = left, y = top - Plan.TAB, w = r.w, h = r.h + Plan.TAB }
	end
	-- Two open cards never lie over each other: of two that would, the one whose people stand worse stays open (needing the person, over gone wrong, over at work; the one in front where they stand alike), and the other draws back to its sign, with how its people stand as a dot, and rolls out over the first under the pointer or the focus.
	local function stand_of(v: PodView): (number, Status.Kind)
		local worst, kind = 1, "working" :: Status.Kind
		for _, m in v.members do
			if m.status == "input" or m.status == "approval" or m.status == "plan" or (m.needs or 0) > 0 then
				if worst < 3 then
					worst, kind = 3, if m.status == "approval" or m.status == "plan" then m.status else "input"
				end
			elseif (m.status == "failed" or m.status == "limited") and worst < 2 then
				worst, kind = 2, m.status
			end
		end
		return worst, kind
	end
	local pods = ui.computed(function(): { PodView }
		local list = base:get()
		local open: { PodView } = {}
		for _, v in list do
			if v.open then
				table.insert(open, v)
			end
		end
		table.sort(open, function(a: PodView, b: PodView): boolean
			local sa, sb = stand_of(a), stand_of(b)
			if sa ~= sb then
				return sa > sb
			end
			if a.slot.y ~= b.slot.y then
				return a.slot.y > b.slot.y
			end
			return a.n < b.n
		end)
		local kept: { { x: number, y: number, w: number, h: number } } = {}
		local back: { [string]: Status.Kind } = {}
		for _, v in open do
			local box = card_box(v, false)
			local clear = true
			for _, k in kept do
				if box.x < k.x + k.w + 4 and k.x < box.x + box.w + 4 and box.y < k.y + k.h + 4 and k.y < box.y + box.h + 4 then
					clear = false
					break
				end
			end
			if clear then
				table.insert(kept, box)
			else
				local _, kind = stand_of(v)
				back[v.key] = kind
			end
		end
		if next(back) == nil then
			return list
		end
		-- Those drawn back come last, so what rolls out of them lies over the card that stayed.
		local out: { PodView } = {}
		local later: { PodView } = {}
		for _, v in list do
			local kind = back[v.key]
			if kind then
				local copy = table.clone(v)
				copy.open = false
				copy.stand = kind
				table.insert(later, copy)
			else
				table.insert(out, v)
			end
		end
		for _, v in later do
			table.insert(out, v)
		end
		return out
	end)

	-- Whose rest line has rolled out, by pod; whose row the pointer or the focus is on.
	local unfold = ui.use_state({} :: { [string]: boolean })
	local hot = ui.use_state(nil :: string?)

	-- Who works with whom: each pair once, both at a desk here, the arc's ends where the stage puts their desks.
	type LinkView = Link & { k: string, hop: Plan.Hop }
	local links = ui.computed(function(): { LinkView }
		local out: { LinkView } = {}
		if not props.links then
			return out
		end
		local p = plan:get()
		local by = people:get()
		for _, l in (props.links :: () -> { Link })() do
			if l.from ~= l.to and by[l.from] and by[l.to] then
				-- Two of one pod: a short line over the floor between their desks; else an arc from desk to desk.
				local flat = Plan.same_pod(p, l.from, l.to)
				local z = if flat then Plan.FLOOR_Z else Plan.LINK_Z
				local a = Plan.desk_at(p, l.from, z)
				local b = Plan.desk_at(p, l.to, z)
				if a and b then
					table.insert(out, { from = l.from, to = l.to, n = l.n, k = `{l.from}>{l.to}`, hop = Plan.hop(a, b, flat) })
				end
			end
		end
		table.sort(out, function(x: LinkView, y: LinkView): boolean
			return x.k < y.k
		end)
		return out
	end)
	-- What an agent's row says of who it works with: who handed it what it is on, else whom it handed work; one more each says how many.
	local function partner(id: string): Seat.Partner?
		local by = people:get()
		local from: { string } = {}
		local with: { string } = {}
		for _, l in links:get() do
			if l.to == id then
				table.insert(from, l.from)
			elseif l.from == id then
				table.insert(with, l.to)
			end
		end
		local list, key = from, "ds.office.from"
		if #list == 0 then
			list, key = with, "ds.office.with"
		end
		if #list == 0 then
			return nil
		end
		local who = by[list[1]]
		if not who then
			return nil
		end
		local text = locale.s(key, { name = who.name })
		if #list > 1 then
			text = `{text} +{#list - 1}`
		end
		return { id = who.id, text = text, name = who.name }
	end
	local ctx: Ctx = {
		partner = partner,
		near = function(id: string, on: boolean)
			if on then
				hot:set(id)
			elseif hot:peek() == id then
				hot:set(nil)
			end
		end,
	}

	-- The arcs' dashes flow while what moves can be seen: a step each 90 milliseconds, and they stand still otherwise.
	local phase = ui.use_state(0)
	local flowing = false
	local function seen_now(): boolean
		local ok, v = pcall(function(): any
			return ui.window.shown:peek()
		end)
		return not (ok and v == false)
	end
	local function flow()
		if not alive or #links:peek() == 0 or Motion.reduced_now() or not seen_now() then
			flowing = false
			return
		end
		phase:set((phase:peek() + 1) % 11)
		ui.after(90, flow)
	end
	ui.effect(function()
		local go = moving() and #links:get() > 0
		if go and not flowing then
			flowing = true
			ui.after(90, flow)
		end
	end)

	-- Which plants' leaves sway: those nothing stands in front of.
	local function swaying(list: { PodView }): { [number]: boolean }
		local out: { [number]: boolean } = {}
		for i, d in Plan.DECOR do
			if d.kind == "plant" then
				local x, y = Plan.P(d.gx, d.gy, 30)
				local clear = true
				for _, pod in list do
					if pod.gx + pod.gy > d.gx + d.gy then
						local pad = Plan.pad(#pod.members, pod.name)
						local lx = Plan.P(pod.gx - pad.hw, pod.gy + pad.hd + pad.front)
						local rx = Plan.P(pod.gx + pad.hw, pod.gy - pad.hd)
						local _, ty = Plan.P(pod.gx - pad.hw, pod.gy - pad.hd, 96)
						local _, by = Plan.P(pod.gx + pad.hw, pod.gy + pad.hd + pad.front)
						if x + 18 > lx and x - 18 < rx and y + 14 > ty and y - 18 < by then
							clear = false
						end
					end
				end
				if d.gx + d.gy < 0 and math.abs(x - Plan.CX) < 140 and y > 280 then
					clear = false
				end
				out[i] = clear
			end
		end
		return out
	end
	-- Whether anyone is at work: only then do screens scroll, glows breathe and plants sway. An office at rest is drawn once and left alone.
	local function stirring(): boolean
		if not moving() then
			return false
		end
		for _, pod in pods:get() do
			for _, m in pod.members do
				if Draw.desk_state(m.status) == "working" then
					return true
				end
			end
		end
		local c = chief()
		return c ~= nil and Draw.desk_state(c.status) == "working"
	end
	local scene = ui.computed(function(): Draw.Scene
		local list = pods:get()
		local scrolls = stirring()
		local drawn: { Draw.PodDraw } = {}
		for _, pod in list do
			local states: { Draw.DeskState } = {}
			for _, m in pod.members do
				table.insert(states, Draw.desk_state(m.status))
			end
			table.insert(drawn, { gx = pod.gx, gy = pod.gy, states = states, hue = pod.hue, label = pod.name, scrolls = scrolls })
		end
		local c = chief()
		local t = clock:get()
		return {
			pods = drawn,
			hub = {
				name = if c then c.name else nil,
				board = if props.board then props.board() else { todo = 0, doing = 0, waiting = 0, blocked = 0, done = 0 },
				stats = if props.stats then props.stats() else nil,
				busy = c ~= nil and Draw.desk_state(c.status) == "working",
				scrolls = scrolls,
				lit = lit:get(),
				hour = t.hour or 0,
				minute = t.min or 0,
			},
			sway = if scrolls then swaying(list) else {},
		}
	end)
	local screens = ui.computed(function(): { Draw.Screen & { k: string } }
		local out: { any } = {}
		if not stirring() then
			return out
		end
		for i, s in Draw.screens(scene:get(), dark()) do
			local item = table.clone(s) :: any
			item.k = `{i}:{math.floor(s.x)}:{math.floor(s.y)}:{s.ink}`
			table.insert(out, item)
		end
		return out
	end)
	local glows = ui.computed(function(): { Draw.Glow & { k: string } }
		local out: { any } = {}
		for _, pod in scene:get().pods do
			local g = Draw.pod_glow(pod, dark())
			if g then
				local item = table.clone(g) :: any
				item.k = `{g.gx}:{g.gy}:{g.colors[1]}`
				table.insert(out, item)
			end
		end
		return out
	end)
	local plants = ui.computed(function(): { { k: string, x: number, y: number } }
		local out = {}
		for i, on in scene:get().sway do
			if on then
				local d = Plan.DECOR[i]
				local x, y = Plan.P(d.gx, d.gy, 30)
				table.insert(out, { k = tostring(i), x = x, y = y })
			end
		end
		return out
	end)
	local function empty(): boolean
		return #props.people() == 0
	end
	local function compact(): boolean
		return plan:get().compact
	end

	-- A chip's card rolls out while the pointer is on the chip or the card, or the focus is in them, and back a moment after.
	local hovered: { [string]: boolean } = {}
	local focused: { [string]: boolean } = {}
	local function settle(key: string)
		if focused[key] or hovered[key] then
			-- The pointer or the focus rests a moment first: one that only passes, or presses the chip (which focuses it), leaves it a chip, so the press lands where it began.
			if peek:peek() ~= key then
				ui.after(INTENT, function()
					if (hovered[key] or focused[key]) and peek:peek() ~= key then
						peek:set(key)
					end
				end)
			end
			return
		end
		ui.after(LINGER, function()
			if not hovered[key] and not focused[key] and peek:peek() == key then
				peek:set(nil)
			end
		end)
	end

	-- What flies and what rings. Each is one node that takes no pointer and no focus, and goes when its time is up.
	local count = 0
	local function launch(list: { Signal })
		local p = plan:peek()
		local now = table.clone(flying:peek())
		local added = false
		for _, s in list do
			local to = Plan.desk_top(p, s.to)
			if #now >= Plan.MOST then
				break
			elseif to then
				count += 1
				local fly: Fly
				if s.kind == "handoff" then
					local from = if s.from then Plan.desk_top(p, s.from) else nil
					local a = from or Plan.entry(to)
					local z = to
					local a2 = { x = a.x - MARK / 2, y = a.y - MARK / 2 }
					local z2 = { x = z.x - MARK / 2, y = z.y - MARK / 2 }
					fly = { n = count, kind = s.kind, x = 0, y = 0, d = Plan.arc(a2, z2), ms = math.floor(Plan.flight_ms(a2, z2)) }
					-- The chief hands work to a group: a soft wedge of light from its glass office down onto that group's floor, as the envelope flies.
					local floor = Plan.pod_floor(p, s.to)
					if s.from and s.from == p.chief and floor then
						count += 1
						local beam: Fly = { n = count, kind = "beam", x = 0, y = 0, ms = BEAM_MS, a = Plan.beam_from(), b = floor }
						table.insert(now, beam)
						local bn = beam.n
						ui.after(BEAM_MS + 120, function()
							local left: { Fly } = {}
							for _, f in flying:peek() do
								if f.n ~= bn then
									table.insert(left, f)
								end
							end
							flying:set(left)
						end)
					end
				elseif s.kind == "done" then
					-- A check bursting over the desk of the one who finished.
					-- Low over the desk, clear of the chip above the pod.
				local at = Plan.desk_at(p, s.to, 30) or to
				fly = { n = count, kind = "done", x = at.x - BURST / 2, y = at.y - BURST / 2, ms = BURST_MS }
				else
					fly = { n = count, kind = s.kind, x = to.x - RING / 2, y = to.y - RING / 2, ms = RING_MS }
				end
				table.insert(now, fly)
				added = true
				local n = fly.n
				ui.after(fly.ms + 120, function()
					local left: { Fly } = {}
					for _, f in flying:peek() do
						if f.n ~= n then
							table.insert(left, f)
						end
					end
					flying:set(left)
				end)
			end
		end
		if added then
			flying:set(now)
		end
	end
	local signals = props.signals
	if signals then
		local seen = signals:peek().seq
		ui.effect(function()
			local s = signals:get()
			if s.seq == seen then
				return
			end
			seen = s.seq
			-- With motion reduced nothing flies and nothing rings: the desk and its card say it.
			if not Motion.reduced_now() then
				launch(s.list)
			end
		end)
	end

	local function mark(fly: Fly): Node
		if fly.kind == "handoff" then
			local path = anime.svg.createMotionPath(fly.d or "M0 0")
			local rest = math.max(1, fly.ms - 300)
			return ui.div {
				class = "office-mark",
				absolute = true,
				left = 0,
				top = 0,
				w = MARK,
				h = 16,
				opacity = 0,
				pointer_events = "none",
				aria_hidden = true,
				shadow = "$shadow.md",
				rounded = R(2),
				on_mount = function(el: Element)
					anime.animate(el, {
						x = path.translateX,
						y = path.translateY,
						opacity = { { to = 1, duration = 140, ease = "linear" }, { to = 1, duration = rest }, { to = 0, duration = 160, ease = "linear" } },
						duration = fly.ms,
						ease = "inOut(2)",
					})
				end,
				ui.canvas { w = MARK, h = 16, draw = envelope },
			}
		end
		if fly.kind == "beam" and fly.a and fly.b then
			local a, b = fly.a :: Plan.Point, fly.b :: Plan.Point
			local RX, RY = 50, 25
			local left = math.min(a.x, b.x - RX) - 4
			local top = math.min(a.y, b.y - RY) - 4
			local w = math.max(a.x, b.x + RX) + 4 - left
			local h = math.max(a.y, b.y + RY) + 4 - top
			return ui.canvas {
				class = "office-beam",
				absolute = true,
				left = left,
				top = top,
				w = w,
				h = h,
				opacity = 0,
				pointer_events = "none",
				aria_hidden = true,
				on_mount = function(el: Element)
					anime.animate(el, {
						opacity = { { to = 1, duration = 220, ease = "out(2)" }, { to = 1, duration = BEAM_MS - 620 }, { to = 0, duration = 400, ease = "in(2)" } },
						duration = BEAM_MS,
					})
				end,
				draw = function(c: any)
					local ink = Draw.tokens(dark()).req
					local ax, ay = a.x - left, a.y - top
					local bx, by = b.x - left, b.y - top
					c:fill(ui.path():move(ax - 3, ay):line(bx - RX, by):line(bx + RX, by):line(ax + 3, ay):close(), ink .. (if dark() then "47" else "33"))
					c:fill(ui.path():ellipse(bx - RX, by - RY, RX * 2, RY * 2), ink .. "29")
					c:stroke(ui.path():ellipse(bx - RX, by - RY, RX * 2, RY * 2), ink .. "99", 1.2)
				end,
			}
		end
		if fly.kind == "done" then
			return ui.canvas {
				class = "office-burst",
				absolute = true,
				left = fly.x,
				top = fly.y,
				w = BURST,
				h = BURST,
				opacity = 0,
				scale = 0.6,
				origin = { 0.5, 0.5 },
				pointer_events = "none",
				aria_hidden = true,
				on_mount = function(el: Element)
					anime.animate(el, {
						scale = { { to = 1, duration = 320, ease = "out(3)" }, { to = 1, duration = BURST_MS - 320 } },
						y = { 0, -10 },
						opacity = { { to = 1, duration = 160 }, { to = 1, duration = BURST_MS - 560 }, { to = 0, duration = 400 } },
						duration = BURST_MS,
					})
				end,
				draw = function(c: any)
					local g = Draw.tokens(dark()).green
					local m = BURST / 2
					for i = 0, 5 do
						local t = i * math.pi / 3 - math.pi / 2
						c:line(m + math.cos(t) * 14, m + math.sin(t) * 14, m + math.cos(t) * 17, m + math.sin(t) * 17, g, 2, { cap = "round" })
					end
					c:circle(m, m, 11, g)
					c:stroke(ui.path():move(m - 5, m + 0.5):line(m - 1.5, m + 4):line(m + 5.5, m - 4), "#ffffff", 2.2, { cap = "round", join = "round" })
				end,
			}
		end
		-- A ring on the floor at the desk of the agent that now needs the person.
		return ui.div {
			class = "office-ring",
			absolute = true,
			left = fly.x,
			top = fly.y + RING / 4,
			w = RING,
			h = RING / 2,
			opacity = 0,
			rounded = "$radius.full",
			border = 2,
			border_color = if fly.kind == "needs" then "$wavex.status.input" else "$wavex.status.done",
			pointer_events = "none",
			aria_hidden = true,
			on_mount = function(el: Element)
				anime.animate(el, { scale = { 0.9, 1.5 }, opacity = { 0.7, 0 }, duration = fly.ms, ease = "out(3)" })
			end,
		}
	end

	-- zgx gives a canvas its place in the theme only when a property of it is eased (zgx-asks/canvas-subtree-theme): an eased opacity that never changes gives it that.
	local function held(at: number): any
		return ui.tween(ui.use_state(at))
	end

	-- A pod's chip or card, where the stage puts it.
	local function pod_node(_p: PodView, _i: number, now: State<PodView>): Node
		local key = now:peek().key
		local function pod(): PodView
			return now:get()
		end
		local function hover(inside: boolean)
			hovered[key] = inside
			settle(key)
		end
		local function focus(on: boolean)
			focused[key] = on
			settle(key)
		end
		-- The rest line on its card rolls out under the pointer or the focus, and back a moment after both have left the card.
		local over_card, in_card = false, false
		local function wide(): boolean
			return unfold:get()[key] == true
		end
		local function widen(on: boolean)
			if (unfold:peek()[key] == true) ~= on then
				unfold:set_key({ key }, on)
			end
		end
		local function fold_later()
			ui.after(LINGER, function()
				if not over_card and not in_card then
					widen(false)
				end
			end)
		end
		local opts: CardOpts = {
			hover = function(inside: boolean)
				over_card = inside
				if not inside then
					fold_later()
				end
			end,
			focus = function(on: boolean)
				in_card = on
				if not on then
					fold_later()
				end
			end,
			wide = wide,
			widen = widen,
		}
		local function rect(): Plan.CardRect
			local p = now:get()
			return Plan.card_rect(p.slot, #p.members, card_tall(p, wide()))
		end
		-- The foot of the chip, on the room's points.
		local function chip_x(): number
			local f = fit:get()
			return f.x + now:get().slot.x * f.k
		end
		local function chip_y(): number
			local f = fit:get()
			return f.y + (now:get().slot.y - Plan.CHIP_LIFT) * f.k
		end
		return ui.switch(function(): string
			return if now:get().open then "card" else "chip"
		end, {
			card = function(): Node
				return ui.div {
					absolute = true,
					-- Kept at its own size, so it is centred where the stage puts its middle, and never past the room's sides.
					left = function(): number
						local f, r = fit:get(), rect()
						return math.clamp(f.x + (r.left + r.w / 2) * f.k - r.w / 2, 8, math.max(8, size:get().w - r.w - 8))
					end,
					top = function(): number
						local f, r = fit:get(), rect()
						-- A card above its pod keeps its foot where the stage puts it, and grows up, away from the pod.
						local top = if now:get().slot.mode == "above" then f.y + (r.top + r.h) * f.k - r.h else f.y + r.top * f.k
						-- Never under what floats along the foot.
						return math.max(8, math.min(top, size:get().h - foot_h:get() - r.h - 8))
					end,
					card(pod, props, dark, opts, ctx),
				}
			end,
			chip = function(): Node
				return ui.div {
					absolute = true,
					left = 0,
					top = 0,
					w = 0,
					h = 0,
					ui.row {
						absolute = true,
						left = function(): number
							return chip_x() - 200
						end,
						top = function(): number
							return chip_y() - Plan.CHIP_H
						end,
						w = 400,
						justify = "center",
						pointer_events = "none",
						opacity = function(): number
							return if peek:get() == key then 0 else 1
						end,
						chip(pod, props, dark, hover, focus),
					},
					ui.show(function(): boolean
						return peek:get() == key
					end, function(): Node
						return ui.div {
							class = "office-rolled",
							-- It lies over the chip: a press on it, but for on a row, does what a press on the chip does.
							cursor = "pointer",
							on_click = function()
								props.on_open(now:peek().members[1].id)
							end,
							absolute = true,
							left = function(): number
								local w = Plan.card_size(#now:get().members)
								return math.clamp(chip_x() - w / 2, 8, math.max(8, size:get().w - w - 8))
							end,
							top = function(): number
								return chip_y() - Plan.ROLL_TOP
							end,
							on_mount = function(el: Element)
								if not Motion.reduced_now() then
									anime.animate(el, { opacity = { 0, 1 }, y = { -6, 0 }, duration = 180, ease = "out(3)" })
								end
							end,
							card(pod, props, dark, { hover = hover, focus = focus, all = true }, ctx),
						}
					end),
				}
			end,
		})
	end

	-- The stage itself: the floor, the light under each pod at work, everything on the floor, and what moves over it.
	local function stage(): Node
		return ui.div {
			class = "office-world",
			absolute = true,
			left = function(): number
				return fit:get().x
			end,
			top = function(): number
				return fit:get().y
			end,
			w = Plan.W,
			h = Plan.H,
			origin = { 0, 0 },
			scale = function(): number
				return fit:get().k
			end,
			pointer_events = "none",
			ui.canvas {
				class = "office-floor",
				absolute = true,
				left = 0,
				top = 0,
				w = Plan.W,
				h = Plan.H,
				opacity = held(1),
				aria_hidden = true,
				draw = function(c: any)
					Draw.platform(c, dark())
				end,
			},
			ui.each(glows :: any, function(_g: any, _i: number, now: State<any>): Node
				local g = now:peek()
				local b = Draw.glow_box(g)
				return ui.canvas {
					class = "office-glow",
					absolute = true,
					left = b.x,
					top = b.y,
					w = b.w,
					h = b.h,
					aria_hidden = true,
					opacity = if stirring() then ui.loop { from = 0.7, to = 1, duration = 1200 } else held(1),
					draw = function(c: any)
						Draw.draw_glow(c, now:get())
					end,
				}
			end, {
				key = function(g: any): string
					return `{g.k}:{if stirring() then 1 else 0}`
				end,
			}),
			ui.canvas {
				class = "office-scene",
				absolute = true,
				left = 0,
				top = 0,
				w = Plan.W,
				h = Plan.H,
				opacity = held(1),
				aria_hidden = true,
				draw = function(c: any)
					Draw.scene(c, scene:get(), dark())
				end,
			},
			-- Lines of work scrolling up a screen, in the screen's own slanted plane.
			ui.each(screens :: any, function(_s: any, _i: number, now: State<any>): Node
				local s = now:peek()
				local lines: { Node } = {}
				for k = 0, 6 do
					local span = ({ 0.665, 0.775, 0.525 })[k % 3 + 1]
					table.insert(lines, ui.div {
						absolute = true,
						left = s.w * 0.14,
						top = 6.4 + k * 5 - 0.8,
						w = s.w * (span - 0.14),
						h = 1.6,
						rounded = "$radius.full",
						bg = R(s.ink),
						opacity = 0.85,
					})
				end
				return ui.div {
					class = "office-screen",
					absolute = true,
					left = s.x,
					top = s.y,
					w = s.w,
					h = s.h,
					origin = { 0, 0 },
					skew_y = SKEW,
					overflow = "hidden",
					aria_hidden = true,
					ui.div {
						absolute = true,
						left = 0,
						top = 0,
						w = s.w,
						h = 50,
						y = ui.loop { from = 0, to = -15, duration = 2600, ease = "linear", yoyo = false },
						lines,
					},
				}
			end, {
				key = function(s: any): string
					return s.k
				end,
			}),
			ui.each(plants :: any, function(_p: any, _i: number, now: State<any>): Node
				local p = now:peek()
				return ui.canvas {
					class = "office-leaves",
					absolute = true,
					left = p.x - 20,
					top = p.y - 24,
					w = 40,
					h = 40,
					origin = { 0.5, 1 },
					rotate = ui.loop { from = -2.5, to = 2.5, duration = 2750 },
					aria_hidden = true,
					draw = function(c: any)
						Draw.leaves(c, 20, 24)
					end,
				}
			end, {
				key = function(p: any): string
					return p.k
				end,
			}),
			-- Who works with whom: a dashed arc flowing from the one who handed the work to the one on it, and, with the pointer or the focus on either one's row, light on the floor under both desks.
			ui.canvas {
				class = "office-links",
				absolute = true,
				left = 0,
				top = 0,
				w = Plan.W,
				h = Plan.H,
				opacity = held(1),
				aria_hidden = true,
				draw = function(c: any)
					local list = links:get()
					if #list == 0 then
						return
					end
					local t = Draw.tokens(dark())
					local lit = hot:get()
					local p = plan:get()
					local offset = -phase:get()
					for _, l in list do
						local on = lit ~= nil and (l.from == lit or l.to == lit)
						if on then
							for _, id in { l.from, l.to } do
								local f = Plan.desk_floor(p, id)
								if f then
									c:fill(ui.path():ellipse(f.x - 34, f.y - 17, 68, 34), t.link_floor)
								end
							end
						end
						local h = l.hop
						local path = ui.path():move(h.a.x, h.a.y):quad(h.c.x, h.c.y, h.b.x, h.b.y)
						c:stroke(path, t.link .. (if on then "f2" elseif lit then "40" else "8c"), if on then 2.5 else 2, { dash = { 5, 6 }, dash_offset = offset, cap = "round" })
						c:circle(h.a.x, h.a.y, 2.5, t.link)
						c:circle(h.b.x, h.b.y, 2.5, t.link)
					end
				end,
			},
			-- How many tasks are between the two, at the arc's middle.
			ui.each(links :: any, function(_l: any, _i: number, now: State<any>): Node
				return ui.row {
					class = "office-link-count",
					absolute = true,
					left = function(): number
						return now:get().hop.mid.x - 10
					end,
					top = function(): number
						return now:get().hop.mid.y - 10
					end,
					w = 20,
					h = 20,
					justify = "center",
					items = "center",
					rounded = "$radius.full",
					bg = function(): string
						return R(Draw.tokens(dark()).card)
					end,
					border = 1,
					border_color = function(): string
						return R(Draw.tokens(dark()).link)
					end,
					pointer_events = "none",
					aria_hidden = true,
					opacity = function(): number
						local lit = hot:get()
						local l = now:get()
						return if lit == nil or l.from == lit or l.to == lit then 1 else 0.45
					end,
					ui.text {
						function(): string
							return tostring(math.min(now:get().n, 99))
						end,
						literal = true,
						text_size = R(10),
						weight = "$font.weight.semibold",
						tabular = true,
						color = function(): string
							return R(Draw.tokens(dark()).link)
						end,
					},
				}
			end, {
				key = function(l: any): string
					return l.k
				end,
			}),
			ui.each(flying :: any, mark, {
				key = function(f: Fly): number
					return f.n
				end,
			}),
		}
	end

	-- The dashed stems from each open card down to its pod.
	local stems = ui.canvas {
		class = "office-stems",
		absolute = true,
		left = 0,
		top = 0,
		right = 0,
		bottom = 0,
		opacity = held(1),
		aria_hidden = true,
		pointer_events = "none",
		draw = function(c: any)
			local f = fit:get()
			local ink = Draw.tokens(dark()).stem
			for _, pod in pods:get() do
				if pod.open then
					local r = Plan.card_rect(pod.slot, #pod.members, card_tall(pod, unfold:get()[pod.key] == true))
					local left = math.clamp(f.x + (r.left + r.w / 2) * f.k - r.w / 2, 8, math.max(8, size:get().w - r.w - 8))
					local x = math.clamp(f.x + pod.slot.x * f.k, left + 16, left + r.w - 16)
					local y1 = if pod.slot.mode == "above" then f.y + (r.top + r.h) * f.k else f.y + r.top * f.k
					local y2 = f.y + r.stem.y2 * f.k
					-- A card that sits close on its pod has no room for a stem.
					local reaches = if pod.slot.mode == "above" then y2 > y1 + 2 else y2 < y1 - 2
					if reaches then
						c:line(x, y1, x, y2, ink, 1, { dash = { 2, 3 } })
						c:circle(x, y2, 2.2, ink)
					end
				end
			end
		end,
	}

	-- The chief's name plate on the glass is the way to the chief.
	local plate = ui.show(function(): boolean
		return chief() ~= nil and not compact()
	end, function(): Node
		return ui.div {
			class = "office-plate",
			absolute = true,
			left = function(): number
				local c, f = chief(), fit:get()
				return f.x + Plan.plate_box(if c then c.name else "").x * f.k
			end,
			top = function(): number
				local c, f = chief(), fit:get()
				return f.y + Plan.plate_box(if c then c.name else "").y * f.k
			end,
			w = function(): number
				local c = chief()
				return Plan.plate_box(if c then c.name else "").w * fit:get().k
			end,
			h = function(): number
				local c = chief()
				return Plan.plate_box(if c then c.name else "").h * fit:get().k
			end,
			rounded = "$radius.sm",
			cursor = "pointer",
			role = "button",
			focusable = true,
			focus = control.ring,
			label = function(): string
				local c = chief()
				if not c then
					return ""
				end
				return `{c.name}, {c.words or Seat.words(c.status)}`
			end,
			on_hover = function(inside: boolean)
				lit:set(inside)
			end,
			on_focus = function()
				lit:set(true)
			end,
			on_blur = function()
				lit:set(false)
			end,
			on_click = function()
				local c = chief()
				if c then
					props.on_open(c.id)
				end
			end,
			on_key = function(e: KeyEvent): boolean?
				local c = chief()
				if c and (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
					props.on_open(c.id)
					return true
				end
				return nil
			end,
		}
	end)

	-- While the plate is pointed at or focused, what the chief is on shows over the glass office as a pod's card says it: only to be read, since the plate is what opens the chief.
	local hub_card = ui.show(function(): boolean
		return chief() ~= nil and not compact() and lit:get()
	end, function(): Node
		local first = chief() :: Person
		local function view(): PodView
			local c = chief() or first
			return {
				key = "chief",
				n = 0,
				name = locale.s("ds.office.chief"),
				members = { c },
				slot = Plan.SLOTS[1],
				gx = 0,
				gy = 0,
				open = true,
				doing = c.doing or 0,
				needs = c.needs or 0,
			}
		end
		return ui.div {
			class = "office-hub-card",
			absolute = true,
			pointer_events = "none",
			left = function(): number
				local f, b = fit:get(), Plan.plate_box((chief() or first).name)
				return f.x + (b.x + b.w / 2) * f.k - Plan.CARD_W_WIDE / 2
			end,
			top = function(): number
				local f, b = fit:get(), Plan.plate_box((chief() or first).name)
				return f.y + b.y * f.k - Plan.CARD_H - 10
			end,
			card(view, props, dark, { bare = true, still = true, all = true }, ctx),
		}
	end)

	-- What the chief says, over its glass office: the person's own words a moment, then three dots while it writes, then the start of its answer. Pressed, it opens the chief.
	local function said(): Bubble?
		return if props.bubble and chief() ~= nil and not compact() then props.bubble() else nil
	end
	local bubble = ui.show(function(): boolean
		return said() ~= nil
	end, function(): Node
		local function kind(): string
			local b = said()
			return if b then b.kind else "typing"
		end
		local function words(): string
			local b = said()
			return if b then b.text else ""
		end
		local function dot(i: number): Node
			return ui.div {
				w = 6,
				h = 6,
				rounded = "$radius.full",
				bg = "$text.tertiary",
				opacity = function(): any
					-- Out of step with each other, so they read as writing.
					return if moving() then ui.loop { from = if i == 2 then 1 else 0.3, to = if i == 2 then 0.3 else 1, duration = 560 + (i - 1) * 140, yoyo = true, fps = 30 } else 0.6
				end,
			}
		end
		return ui.row {
			class = "office-bubble-room",
			absolute = true,
			w = Plan.BUBBLE_W,
			justify = "center",
			pointer_events = "none",
			left = function(): number
				local f, t = fit:get(), Plan.hub_top()
				return f.x + t.x * f.k - Plan.BUBBLE_W / 2
			end,
			bottom = function(): number
				local f, t = fit:get(), Plan.hub_top()
				return size:get().h - (f.y + t.y * f.k) + 8
			end,
			-- Its point, down to the glass office: behind the bubble, so only its lower half shows.
			ui.div {
				absolute = true,
				left = R(Plan.BUBBLE_W / 2 - 5),
				bottom = R(-5),
				w = 10,
				h = 10,
				rotate = 45,
				bg = "$popover.bg",
				border = 1,
				border_color = "$border",
				aria_hidden = true,
			},
			ui.column {
				id = "office-bubble",
				class = "office-bubble",
				max_w = Plan.BUBBLE_W,
				px = R(12),
				py = R(8),
				rounded = "$radius.lg",
				bg = "$popover.bg",
				border = 1,
				border_color = "$border",
				shadow = "$shadow.md",
				pointer_events = "auto",
				cursor = "pointer",
				role = "button",
				focusable = true,
				focus = control.ring,
				label = function(): string
					local c = chief()
					local who = if c then c.name else ""
					return if kind() == "typing" then locale.s("ds.office.bubble.typing", { name = who }) else `{who}: {words()}`
				end,
				on_mount = function(el: Element)
					if not Motion.reduced_now() then
						anime.animate(el, { opacity = { 0, 1 }, y = { 4, 0 }, duration = 200, ease = "out(3)" })
					end
				end,
				on_click = function()
					local c = chief()
					if c then
						props.on_open(c.id)
					end
				end,
				on_key = function(e: KeyEvent): boolean?
					local c = chief()
					if c and (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
						props.on_open(c.id)
						return true
					end
					return nil
				end,
				ui.switch(kind, {
					typing = function(): Node
						return ui.row { h = 18, gap = R(4), items = "center", aria_hidden = true, dot(1), dot(2), dot(3) }
					end,
					said = function(): Node
						return ui.text {
							function(): string
								return `“{words()}”`
							end,
							literal = true,
							lines = 2,
							text_size = "$font.size.sm",
							color = "$text.secondary",
						}
					end,
					reply = function(): Node
						return ui.text {
							words,
							literal = true,
							lines = 2,
							text_size = "$font.size.sm",
							color = "$text.primary",
						}
					end,
				}),
			},
		}
	end)

	-- Too many for the ring: a card per agent, under a head per group, the chief's first.
	type Section = { key: string, name: string, hue: string?, views: { PodView } }
	local function grid(): Node
		local function sections(): { Section }
			local p = plan:get()
			local by = people:get()
			local groups: { [string]: Group } = {}
			for _, g in props.groups() do
				groups[g.id] = g
			end
			local out: { Section } = {}
			local n = 0
			local function section(key: string, name: string, hue: string?, ids: { string })
				local views: { PodView } = {}
				for _, id in ids do
					local m = by[id]
					if m then
						n += 1
						table.insert(views, {
							key = id,
							n = n,
							group = if key ~= "chief" and key ~= Plan.LOOSE then key else nil,
							name = name,
							hue = hue,
							members = { m },
							slot = Plan.SLOTS[1],
							gx = 0,
							gy = 0,
							open = true,
							doing = m.doing or 0,
							needs = m.needs or 0,
						})
					end
				end
				if #views > 0 then
					table.insert(out, { key = key, name = name, hue = hue, views = views })
				end
			end
			if p.chief then
				section("chief", locale.s("ds.office.chief"), nil, { p.chief })
			end
			for _, g in p.groups do
				local group = if g.group then groups[g.group] else nil
				section(if group then group.id else Plan.LOOSE, if group then group.name else locale.s("ds.office.team"), if group then group.hue else nil, g.members)
			end
			return out
		end
		local list = ui.computed(sections)
		return ui.scroll {
			class = "office-grid",
			absolute = true,
			left = 0,
			top = 0,
			right = 0,
			bottom = 0,
			ui.each(list :: any, function(_s: Section, _i: number, now: State<Section>): Node
				local views = ui.computed(function(): { PodView }
					return now:get().views
				end)
				return ui.column {
					class = "office-grid-group",
					w_full = true,
					gap = R(10),
					role = "group",
					label = function(): string
						return now:get().name
					end,
					-- The group's head: its colour, its name and how many sit in it.
					ui.row {
						h = 22,
						items = "center",
						gap = R(6),
						ui.div {
							w = 6,
							h = 6,
							rounded = "$radius.full",
							bg = function(): string
								local hue = now:get().hue
								return if hue then `$palette.{hue}.500` else "$text.tertiary"
							end,
						},
						ui.text {
							function(): string
								return now:get().name
							end,
							literal = true,
							text_size = R(12),
							weight = "$font.weight.medium",
							color = "$text.secondary",
						},
						ui.text {
							function(): string
								return tostring(#now:get().views)
							end,
							literal = true,
							text_size = R(11),
							tabular = true,
							color = "$text.tertiary",
						},
					},
					ui.each(views :: any, function(_v: PodView, _j: number, view: State<PodView>): Node
						return card(function(): PodView
							return view:get()
						end, props, dark, { bare = true, all = true }, ctx)
					end, {
						key = function(v: PodView): string
							return v.key
						end,
						w_full = true,
						direction = "row",
						flex_wrap = true,
						gap = R(14),
					}),
				}
			end, {
				key = function(s: Section): string
					return s.key
				end,
				w_full = true,
				gap = R(26),
				px = R(24),
				pt = R(24),
				pb = function(): any
					local h = foot_h:get() + 24
					return R(h)
				end,
			}),
		}
	end

	return ui.div {
		id = props.id,
		class = "office",
		w_full = true,
		grow = if props.h then nil else 1,
		h = props.h,
		min_h = 0,
		min_w = 0,
		relative = true,
		overflow = "hidden",
		rounded = "$radius.xl",
		role = "group",
		label = locale.t("ds.office.label"),
		on_resize = function(to: Size)
			size:set({ w = to.w, h = to.h })
		end,
		ui.canvas {
			class = "office-room",
			absolute = true,
			left = 0,
			top = 0,
			right = 0,
			bottom = 0,
			opacity = held(1),
			aria_hidden = true,
			pointer_events = "none",
			draw = function(c: any, w: number, h: number)
				Draw.backdrop(c, w, h, dark())
			end,
		},
		ui.switch(function(): string
			return if empty() then "empty" elseif compact() then "grid" else "stage"
		end, {
			empty = function(): Node
				local words = props.empty
				return EmptyState {
					icon = "users-group-rounded",
					title = if words then words.title else locale.t("ds.office.empty.title"),
					body = if words then words.body else locale.t("ds.office.empty.body"),
					size = "sm",
					fill = true,
				}
			end,
			grid = grid,
			stage = function(): Node
				return ui.div {
					absolute = true,
					left = 0,
					top = 0,
					right = 0,
					bottom = 0,
					stage(),
					stems,
					ui.each(pods :: any, pod_node, {
						key = function(p: PodView): string
							-- Who sits there, by id, in the card's order, and how many have a full row: a card builds a row per member, so another member, or another at work, is another card.
							local ids: { string } = {}
							for _, m in listed(p) do
								table.insert(ids, m.id)
							end
							return `{p.key}:{table.concat(ids, ",")}:{busy_of(p)}`
						end,
					}),
					plate,
					bubble,
					hub_card,
				}
			end,
		}),
		-- Along the stage's foot: what the page floats there. Over the list it stands on the room's own ground, which the list fades into above it; over the stage, the stage keeps clear of it.
		ui.column {
			class = "office-foot",
			absolute = true,
			left = 0,
			right = 0,
			bottom = 0,
			pointer_events = "none",
			hidden = empty,
			on_resize = function(to: Size)
				foot_h:set(to.h)
			end,
			ui.div {
				class = "office-foot-fade",
				w_full = true,
				h = R(28),
				aria_hidden = true,
				gradient = function(): any
					local g = M.ground(dark())
					return { angle = 180, stops = { { 0, g .. "00" }, { 1, g } } }
				end,
				opacity = function(): number
					return if compact() then 1 else 0
				end,
			},
			ui.row {
				w_full = true,
				px = R(16),
				pb = R(16),
				gap = "$space.3",
				items = "end",
				pointer_events = "none",
				bg = function(): string?
					return if compact() then R(M.ground(dark())) else nil
				end,
				ui.row { grow = 1, min_w = 0, pointer_events = "none", props.bar },
			},
		},
	}
end)

return M
