-- An agent in a line: its picture with how it is doing at the corner, its name, and a line under it (its role, where it runs). A card that is given something to do on a click is a button, with the keys of one.

local Badge = require("@self/badge")
local Icon = require("@self/icon")
local Palette = require("@self/palette")
local Status = require("@self/status")
local Surface = require("@self/surface")
local Text = require("@self/text")
local motion = require("@self/motion")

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

-- How a status shows at a picture's corner: a dark pill whose dots hop while it works, a coloured disc with a sign when it asks, finishes or fails, nothing otherwise (an agent asleep or away is greyed out instead).
export type Mark = "work" | "ask" | "approve" | "done" | "failed" | "none"
function M.mark(kind: Status.Kind?): Mark
	if kind == "working" or kind == "connecting" or kind == "waiting" then
		return "work"
	elseif kind == "input" then
		return "ask"
	elseif kind == "approval" or kind == "plan" then
		return "approve"
	elseif kind == "done" or kind == "woke" then
		return "done"
	elseif kind == "failed" or kind == "limited" then
		return "failed"
	end
	return "none"
end

-- An agent asleep or out of reach: its picture greyed out.
function M.greyed(kind: Status.Kind?): boolean
	return kind == "asleep" or kind == "offline"
end

local function dark(): boolean
	local _ = ui.theme.current:get()
	local v = ui.theme.get("text.primary")
	local r, g, b = string.match(if type(v) == "string" then v else "", "^#(%x%x)(%x%x)(%x%x)")
	if not r then
		return true
	end
	return 0.2126 * (tonumber(r, 16) :: number) + 0.7152 * (tonumber(g, 16) :: number) + 0.0722 * (tonumber(b, 16) :: number) > 128
end

local function shade(hue: string?, step: number): string
	local h = (Palette :: any)[hue or "violet"] or Palette.violet
	return h[tostring(step)]
end

-- A number a name always lands on, for the figure's shape and eyes.
local function seed_of(s: string): number
	local n = 2166136261
	for i = 1, #s do
		n = bit32.band(bit32.bxor(n, string.byte(s, i)) * 16777619, 0xffffffff)
	end
	return n
end

M.SHAPES = 14
M.EYES = 4
M.seed_of = seed_of
local INK = "#25222c"
local WHITE = "#fffdf8"

-- The shape each agent was given, by its seed (its id), so two agents of one list are told apart by their outline: who keeps the agents fills it (screens/agents/model.luau). A seed not in it lands on a shape of its own.
M.figures = ui.state("agent_figures", {} :: { [string]: number })

-- The figure an agent without a picture or an emoji is drawn as, in a circle `s` across: a body rising from the bottom in its own colour, of one of fourteen outlines (`shape`, else the one its seed lands on), with one of four kinds of eyes (from its seed), its face following how it is doing.
function M.draw_figure(c: any, s: number, seed: string, hue: string?, kind: Status.Kind?, is_dark: boolean, shape: number?)
	local u = s / 100
	local n = seed_of(seed)
	local shape = (shape or n) % M.SHAPES
	local eyes = (n // M.SHAPES) % M.EYES
	local grey = M.greyed(kind)
	local h = if grey then "gray" else hue
	local small = s < 26
	local mood = M.mark(kind)
	local function P(x: number, y: number): (number, number)
		return x * u, y * u
	end
	c:clip(ui.path():ellipse(0, 0, s, s))
	if is_dark then
		c:rect(0, 0, s, s, ui.linear(0, 0, 0, s, { shade(h, 800), shade(h, 900) }))
	else
		c:rect(0, 0, s, s, ui.linear(0, 0, 0, s, { shade(h, 100), shade(h, 200) }))
	end
	local body = ui.linear(0, 18 * u, 0, s, { shade(h, if is_dark then 400 else 400), shade(h, if is_dark then 600 else 500) })
	local tip = shade(h, if is_dark then 300 else 600)
	-- A round-topped body from `l` to `r` whose crown is at `t`.
	local function dome(l: number, r: number, t: number): any
		local k = (r - l) / 68
		local m = (l + r) / 2
		local sh = t + 34 * k
		return ui.path():move(P(l, 110)):line(P(l, sh)):cubic(l * u, (t + 10 * k) * u, (m - 18 * k) * u, t * u, m * u, t * u):cubic((m + 18 * k) * u, t * u, r * u, (t + 10 * k) * u, r * u, sh * u):line(P(r, 110)):close()
	end
	-- The body: its top differs, its foot runs out of the circle.
	local top = 28
	if shape == 6 then
		-- Long ears.
		c:fill(ui.path():ellipse(27 * u, 2 * u, 14 * u, 42 * u):ellipse(59 * u, 2 * u, 14 * u, 42 * u), body)
		c:fill(dome(16, 84, 32), body)
		top = 32
	elseif shape == 7 then
		-- A crown of three points.
		c:fill(ui.path():move(P(16, 110)):line(P(16, 24)):line(P(33, 40)):line(P(50, 18)):line(P(67, 40)):line(P(84, 24)):line(P(84, 110)):close(), body)
		top = 30
	elseif shape == 8 then
		-- Horns.
		c:fill(ui.path():move(P(22, 44)):quad(8 * u, 30 * u, 12 * u, 8 * u):quad(24 * u, 24 * u, 38 * u, 32 * u):close(), tip)
		c:fill(ui.path():move(P(78, 44)):quad(92 * u, 30 * u, 88 * u, 8 * u):quad(76 * u, 24 * u, 62 * u, 32 * u):close(), tip)
		c:fill(dome(16, 84, 30), body)
		top = 30
	elseif shape == 9 then
		-- A sprout of two leaves.
		c:line(50 * u, 32 * u, 50 * u, 19 * u, tip, math.max(1, 3 * u), { cap = "round" })
		c:fill(ui.path():move(P(50, 21)):quad(38 * u, 4 * u, 26 * u, 12 * u):quad(36 * u, 26 * u, 50 * u, 21 * u):close(), tip)
		c:fill(ui.path():move(P(50, 21)):quad(62 * u, 4 * u, 74 * u, 12 * u):quad(64 * u, 26 * u, 50 * u, 21 * u):close(), tip)
		c:fill(dome(16, 84, 30), body)
		top = 30
	elseif shape == 10 then
		-- Round ears.
		c:circle(26 * u, 30 * u, 12 * u, body)
		c:circle(74 * u, 30 * u, 12 * u, body)
		if not small then
			c:circle(26 * u, 30 * u, 5.5 * u, tip)
			c:circle(74 * u, 30 * u, 5.5 * u, tip)
		end
		c:fill(dome(16, 84, 30), body)
		top = 30
	elseif shape == 11 then
		-- Broad and low.
		c:fill(ui.path():rect(5 * u, 38 * u, 90 * u, 80 * u, 14 * u), body)
		top = 38
	elseif shape == 12 then
		-- Narrow and tall.
		c:fill(ui.path():rect(29 * u, 14 * u, 42 * u, 100 * u, 21 * u), body)
		top = 14
	elseif shape == 13 then
		-- Two feelers.
		if not small then
			c:line(40 * u, 34 * u, 29 * u, 16 * u, tip, math.max(1, 3 * u), { cap = "round" })
			c:line(60 * u, 34 * u, 71 * u, 16 * u, tip, math.max(1, 3 * u), { cap = "round" })
		end
		c:circle(28 * u, 14 * u, math.max(1.5, 5.5 * u), tip)
		c:circle(72 * u, 14 * u, math.max(1.5, 5.5 * u), tip)
		c:fill(dome(18, 82, 32), body)
		top = 32
	elseif shape == 0 then
		c:fill(ui.path():move(P(16, 110)):line(P(16, 58)):cubic(16 * u, 34 * u, 32 * u, 24 * u, 50 * u, 24 * u):cubic(68 * u, 24 * u, 84 * u, 34 * u, 84 * u, 58 * u):line(P(84, 110)):close(), body)
		top = 24
	elseif shape == 1 then
		c:fill(ui.path():rect(17 * u, 27 * u, 66 * u, 90 * u, 12 * u), body)
		top = 27
	elseif shape == 2 then
		c:fill(ui.path():move(P(22, 46)):quad(20 * u, 22 * u, 26 * u, 17 * u):quad(31 * u, 16 * u, 44 * u, 31 * u):close(), body)
		c:fill(ui.path():move(P(78, 46)):quad(80 * u, 22 * u, 74 * u, 17 * u):quad(69 * u, 16 * u, 56 * u, 31 * u):close(), body)
		c:fill(ui.path():move(P(16, 110)):line(P(16, 60)):cubic(16 * u, 38 * u, 32 * u, 29 * u, 50 * u, 29 * u):cubic(68 * u, 29 * u, 84 * u, 38 * u, 84 * u, 60 * u):line(P(84, 110)):close(), body)
		top = 29
	elseif shape == 3 then
		if not small then
			c:line(50 * u, 33 * u, 50 * u, 17 * u, shade(h, if is_dark then 400 else 500), math.max(1, 3.5 * u), { cap = "round" })
		end
		c:circle(50 * u, 15 * u, math.max(1.5, 6 * u), shade(h, if is_dark then 300 else 400))
		c:fill(ui.path():rect(18 * u, 32 * u, 64 * u, 90 * u, 18 * u), body)
		top = 32
	elseif shape == 4 then
		c:fill(ui.path():ellipse(16 * u, 30 * u, 34 * u, 34 * u):ellipse(33 * u, 21 * u, 34 * u, 34 * u):ellipse(50 * u, 30 * u, 34 * u, 34 * u):rect(16 * u, 47 * u, 68 * u, 70 * u), body)
		top = 22
	else
		c:fill(ui.path():move(P(16, 110)):line(P(16, 62)):cubic(16 * u, 42 * u, 38 * u, 34 * u, 50 * u, 18 * u):cubic(62 * u, 34 * u, 84 * u, 42 * u, 84 * u, 62 * u):line(P(84, 110)):close(), body)
		top = 22
	end
	-- The face, set a little lower under a tall top.
	local ey = 56 + (if top < 26 then 2 else 0)
	local ex = 13
	local grow = if small then 1.2 else 1
	if mood == "ask" or mood == "approve" then
		grow *= 1.12
	end
	local lid = math.max(1, 3.6 * u)
	local light = eyes == 0 or eyes == 2
	local stroke = if light then WHITE else INK
	local look = if mood == "work" then 2.5 else 0
	local closed = kind == "asleep"
	local happy = mood == "done"
	for side = -1, 1, 2 do
		local x = (50 + side * ex) * u
		local y = ey * u
		if closed then
			c:stroke(ui.path():move(x - 5 * u * grow, y):quad(x, y + 4 * u, x + 5 * u * grow, y), stroke, lid, { cap = "round" })
		elseif happy then
			c:stroke(ui.path():move(x - 5 * u * grow, y + 2 * u):quad(x, y - 5 * u, x + 5 * u * grow, y + 2 * u), stroke, lid, { cap = "round" })
		elseif eyes == 0 then
			local w, hh = 7 * u * grow, 13 * u * grow
			c:rect(x - w / 2 + look * u, y - hh / 2 + look * 0.4 * u, w, hh, WHITE, w / 2)
		elseif eyes == 1 then
			c:circle(x + look * u, y + look * 0.4 * u, 5.2 * u * grow, INK)
		elseif eyes == 2 then
			c:circle(x, y, 8 * u * grow, WHITE)
			c:circle(x + (1 + look) * u, y + (0.5 + look * 0.4) * u, 4 * u * grow, INK)
		else
			c:fill(ui.path():ellipse(x - 6.5 * u * grow + look * u, y - 3.6 * u * grow, 13 * u * grow, 7.2 * u * grow), INK)
		end
	end
	if small then
		c:restore()
		return
	end
	-- Brows, when it waits on the person or something went wrong.
	local brow = if is_dark then "#00000066" else "#00000040"
	if mood == "ask" or mood == "approve" then
		for side = -1, 1, 2 do
			local x = (50 + side * ex) * u
			c:line(x - 5 * u, (ey - 13) * u, x + 5 * u, (ey - 14) * u, brow, math.max(1, 2.6 * u), { cap = "round" })
		end
	elseif mood == "failed" then
		for side = -1, 1, 2 do
			local x = (50 + side * ex) * u
			c:line(x - 5 * u * side, (ey - 14) * u, x + 5 * u * side, (ey - 11) * u, brow, math.max(1, 2.6 * u), { cap = "round" })
		end
	end
	-- The mouth.
	local my = (ey + 15) * u
	local mw = math.max(1, 2.8 * u)
	local mouth = "#00000070"
	if mood == "ask" or mood == "approve" then
		c:circle(50 * u, my + 1 * u, 3.2 * u, mouth)
	elseif mood == "failed" then
		c:stroke(ui.path():move(44 * u, my + 3 * u):quad(50 * u, my - 3 * u, 56 * u, my + 3 * u), mouth, mw, { cap = "round" })
	elseif mood == "work" then
		c:line(46 * u, my, 54 * u, my, mouth, mw, { cap = "round" })
	elseif happy then
		c:stroke(ui.path():move(42 * u, my - 2 * u):quad(50 * u, my + 7 * u, 58 * u, my - 2 * u), mouth, mw, { cap = "round" })
	elseif not closed then
		c:stroke(ui.path():move(45 * u, my - 1 * u):quad(50 * u, my + 3 * u, 55 * u, my - 1 * u), mouth, mw, { cap = "round" })
	end
	c:restore()
end

local function read(v: (() -> string?)?): string?
	if v then
		local s = v()
		return if s and s ~= "" then s else nil
	end
	return nil
end

-- How big the sign at a picture's corner is, and the ring of the surface around it.
local function mark_size(size: number): (number, number)
	local b = math.clamp(math.floor(size * 0.34 + 0.5), 8, 18)
	return b, if size < 28 then 1.5 else 2
end

local GLYPH = { ask = "$palette.amber.500", approve = "$palette.amber.500", done = "$palette.emerald.500", failed = "$palette.red.500" }

local function sign(which: Mark, b: number): Node
	return ui.canvas {
		w = b,
		h = b,
		draw = function(c: any, w: number, h: number)
			local u = w / 10
			local lw = math.max(1.1, 1.5 * u)
			if which == "done" then
				c:stroke(ui.path():move(2.8 * u, 5.2 * u):line(4.4 * u, 6.8 * u):line(7.3 * u, 3.6 * u), WHITE, lw, { cap = "round", join = "round" })
			elseif which == "failed" then
				c:line(3.3 * u, 3.3 * u, 6.7 * u, 6.7 * u, WHITE, lw, { cap = "round" })
				c:line(6.7 * u, 3.3 * u, 3.3 * u, 6.7 * u, WHITE, lw, { cap = "round" })
			elseif which == "ask" then
				c:stroke(ui.path():move(3.5 * u, 3.9 * u):cubic(3.5 * u, 2.2 * u, 6.6 * u, 2.2 * u, 6.6 * u, 3.9 * u):cubic(6.6 * u, 5.0 * u, 5 * u, 5.0 * u, 5 * u, 6.0 * u), WHITE, lw, { cap = "round", join = "round" })
				c:circle(5 * u, 7.9 * u, lw * 0.62, WHITE)
			else
				-- A shield: what asks to be let through.
				c:fill(ui.path():move(5 * u, 2 * u):line(7.6 * u, 3 * u):line(7.6 * u, 5 * u):cubic(7.6 * u, 6.6 * u, 6.4 * u, 7.6 * u, 5 * u, 8.2 * u):cubic(3.6 * u, 7.6 * u, 2.4 * u, 6.6 * u, 2.4 * u, 5 * u):line(2.4 * u, 3 * u):close(), WHITE)
			end
		end,
	}
end

local function hops(b: number): Node
	local dot = math.max(2, math.floor(b * 0.2 + 0.5))
	local dots: { Node } = {}
	for i = 1, 3 do
		local playing = false
		table.insert(dots, ui.div {
			w = dot,
			h = dot,
			shrink = 0,
			rounded = "$radius.full",
			bg = "$palette.gray.50",
			on_visible = function(visible: boolean, el: Element)
				if visible then
					if not playing and not motion.reduced_now() then
						playing = true
						anime.animate(el, {
							keyframes = { { y = -dot * 0.7, duration = 260 }, { y = 0, duration = 260 }, { y = 0, duration = 380 } },
							delay = (i - 1) * 140,
							loop = true,
							ease = "inOut(2)",
							frameRate = 30,
						})
					end
				elseif playing then
					playing = false
					anime.utils.remove(el)
				end
			end,
		})
	end
	return ui.row {
		h = b,
		px = ui.raw(math.max(2, math.floor(b * 0.22)), "the pill's ends, in proportion to it"),
		gap = ui.raw(math.max(1, math.floor(b * 0.13)), "between the hopping dots, in proportion to them"),
		items = "center",
		rounded = "$radius.full",
		bg = "$palette.gray.900",
		table.unpack(dots),
	}
end

-- The sign at a picture's corner for a status, ringed in the surface it stands on.
function M.Mark(props: { status: () -> Status.Kind, size: number, ring: string? }): Node
	local b, edge = mark_size(props.size)
	local function which(): string
		return M.mark(props.status())
	end
	local cases: { [string]: any } = { none = ui.div {} }
	for _, m in { "ask", "approve", "done", "failed" } do
		cases[m] = function(): Node
			return ui.div {
				w = b,
				h = b,
				rounded = "$radius.full",
				bg = GLYPH[m],
				sign(m :: Mark, b),
			}
		end
	end
	cases.work = function(): Node
		return hops(b)
	end
	return ui.div {
		class = "agent-mark",
		absolute = true,
		right = ui.raw(math.floor(props.size * 0.146 - (b / 2 + edge) + 0.5), "the sign's centre on the circle's edge, a quarter turn below its right"),
		bottom = ui.raw(math.floor(props.size * 0.146 - (b / 2 + edge) + 0.5), "the sign's centre on the circle's edge, a quarter turn below its right"),
		p = ui.raw(edge, "a ring of the surface around the sign, to part it from the picture"),
		rounded = "$radius.full",
		bg = props.ring or "$background",
		hidden = function(): boolean
			return which() == "none"
		end,
		label = function(): string
			return Status.KINDS[props.status()].long
		end,
		ui.switch(which, cases),
	}
end

-- A round picture with a status at its corner, as every list of agents shows one: its own picture, else its emoji on its colour, else a figure drawn for it (its shape and eyes from `seed`, its id, or its name; its face following its status).
function M.Face(props: {
	name: () -> string,
	face: Node?,
	hue: (() -> string?)?,
	emoji: (() -> string?)?,
	image: (() -> string?)?,
	status: (() -> Status.Kind)?,
	size: number?,
	seed: (() -> string?)?,
	-- Which of the figure's outlines it is drawn with, in place of the one given to its seed (`M.figures`): the gallery's, to show them all.
	shape: number?,
	-- The surface it stands on, for the ring around its sign: `$background` without one.
	ring: string?,
}): Node
	local size = props.size or 40
	local status = props.status
	local function kind(): Status.Kind?
		return if status then status() else nil
	end
	local function hue(): string?
		return if props.hue then props.hue() else nil
	end
	local function which(): string
		return if read(props.image) then "image" elseif read(props.emoji) then "emoji" else "figure"
	end
	local picture = props.face
		or ui.switch(which, {
			image = function(): Node
				return ui.div {
					w = size,
					h = size,
					rounded = "$radius.full",
					overflow = "hidden",
					bg = "$wavex.secondary.bg",
					ui.image {
						src = function(): string
							return read(props.image) or ""
						end,
						w_full = true,
						h_full = true,
						fit = "cover",
					},
				}
			end,
			emoji = function(): Node
				return ui.div {
					w = size,
					h = size,
					rounded = "$radius.full",
					items = "center",
					justify = "center",
					bg = function(): string
						local h = hue()
						return if h then `$palette.{h}.{if dark() then 800 else 100}` else "$wavex.secondary.bg"
					end,
					ui.text {
						function(): string
							return read(props.emoji) or ""
						end,
						text_size = ui.raw(math.floor(size * (if size < 32 then 0.7 else 0.56) + 0.5), "an emoji's glyph, in proportion to its circle"),
						line_height = size,
						h = size,
						align = "center",
						aria_hidden = true,
					},
				}
			end,
			figure = function(): Node
				return ui.canvas {
					w = size,
					h = size,
					draw = function(c: any, w: number, _h: number)
						local seed = read(props.seed) or (props.name() :: string?) or ""
						M.draw_figure(c, w, seed, hue(), kind(), dark(), props.shape or M.figures:get()[seed])
					end,
				}
			end,
		})
	return ui.div {
		w = size,
		h = size,
		shrink = 0,
		relative = true,
		ui.div {
			w = size,
			h = size,
			opacity = function(): number
				return if M.greyed(kind()) and which() ~= "figure" then 0.5 else 1
			end,
			picture,
		},
		if status then M.Mark { status = status, size = size, ring = props.ring } else nil,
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
