-- The office as drawn, on the fixed stage of ds/office_plan: the floating floor with its grid, a pod per group (pad, desks, glass screens, keyboards, mugs, chairs, a plant, the group's plate lying on the pad), the chief's glass office with its desk, screens, chair, floor rings, the board of the five lanes and the clock on its back walls and the plate with the chief's name, and plants and a water cooler about the floor. Everything is boxes and ellipses on the grid, as in dontbemichael's studio (MIT, see THIRD_PARTY_NOTICES.md). Paint only: what moves (scrolling screens, breathing glows, swaying plants) is laid over it by ds/office as nodes.

local Palette = require("@self/palette")
local Plan = require("@self/office_plan")

local M = {}

local P = Plan.P
local S = Plan.S

-- The scene's own neutrals, light and dark: illustration faces, not the interface's tokens.
export type Tokens = { [string]: any }
local LIGHT: Tokens = {
	rim = "#ffffffbf",
	plat_sh = "#8a82c938",
	plat_l = "#d7d3ef",
	plat_r = "#c6c0e6",
	band = "#ffffff73",
	floor0 = "#f1effb",
	floor1 = "#e4e1f5",
	grid = "#ffffffb3",
	edge_f = "#ffffff",
	edge_b = "#d9d5ef",
	pap_sh = "#3a317021",
	desk = "#ffffff",
	metal = { "#5a5570", "#4a4560", "#3c3852" },
	kbase = "#6a6582",
	kb = "#eceaf5",
	kb_bd = "#d5d1e8",
	mug = "#ffffff",
	seat = { "#ffffff", "#dad6ee", "#c4bfe0" },
	back = { "#ffffff", "#e6e3f4", "#cfcae6" },
	pot = { "#ffffff", "#e7e4f3", "#d1cce7" },
	spill = "1a",
	inset = "#ffffffcc",
	hb_base = { "#f4f2fd", "#cfc9f0", "#bdb6ea" },
	hb_floor = { "#fdfdff", "#d9d4f5", "#c6bfef" },
	ring = "#7c6cf2",
	board = "#ffffff",
	board_bd = "#d7d2f2",
	wall = "#ffffff",
	hdesk = { "#ffffff", "#cfc8f7", "#b5acef" },
	tray = { "#ffffff", "#dcd7f6", "#c8c1f1" },
	tray2 = { "#ffffff", "#eeebfb", "#e0dbf8" },
	hseat = { "#ffffff", "#cfc8f7", "#b5acef" },
	hback = { "#ffffff", "#dcd6fa", "#c4bcf3" },
	refl = { "47", "40" },
	mbg = "#1e1b2e",
	glass_b = { "#ffffffc7", "#dcd7fa6b" },
	glass_f = { "#ffffff6b", "#e9e5ff1f" },
	glow = { "6b", "24" },
	tok_bg = "#ffffff",
	stem = "#a9a3cf",
	pole = "#b9b4d3",
	req = "#5b55c9",
	coral = "#ff5a5f",
	green = "#1fb872",
	blue = "#4c6fff",
	violet = "#8b5cf6",
	amber = "#f2a93b",
	indigo = "#6c5ce7",
	todo = "#9c97cc",
	room = "#ffffff",
	back_room = "#f6f5fb",
	-- A card over the stage: the scene's own surface and its thin edge, so it belongs to the stage, and the dashed rule between its rows.
	card = "#fdfcff",
	card_bd = "#e4e1f3",
	card_rule = "#dcd8ee",
	-- Two at work together: the arc between their desks, and the light on the floor under each.
	link = "#7c6cf2",
	link_floor = "#7c6cf22e",
}
local DARK: Tokens = table.clone(LIGHT)
for k, v in
	{
		rim = "#ffffff21",
		plat_sh = "#0000008c",
		plat_l = "#231f36",
		plat_r = "#1c1a2c",
		band = "#ffffff14",
		floor0 = "#302b49",
		floor1 = "#26223b",
		grid = "#ffffff0d",
		edge_f = "#4e4870",
		edge_b = "#2c2842",
		pap_sh = "#00000059",
		desk = "#433f5e",
		metal = { "#6c6786", "#57526f", "#47425e" },
		kbase = "#6c6786",
		kb = "#56526f",
		kb_bd = "#6b6788",
		mug = "#d8d5e6",
		seat = { "#4c4868", "#3a3653", "#2f2b45" },
		back = { "#55516f", "#423e5a", "#36324c" },
		pot = { "#4c4868", "#3a3653", "#2f2b45" },
		spill = "38",
		inset = "#ffffff1a",
		hb_base = { "#2f2b47", "#25223a", "#1e1b2f" },
		hb_floor = { "#38335a", "#2b2745", "#231f39" },
		ring = "#9d90ff",
		board = "#1f1e2b",
		board_bd = "#3c3a55",
		wall = "#7a70c8",
		hdesk = { "#46406a", "#34304f", "#2a2742" },
		tray = { "#4c4868", "#3a3653", "#2f2b45" },
		tray2 = { "#5a5578", "#46425f", "#3a3653" },
		hseat = { "#4c4868", "#3a3653", "#2f2b45" },
		hback = { "#55516f", "#423e5a", "#36324c" },
		refl = { "0f", "0d" },
		mbg = "#0f0e17",
		glass_b = { "#a99ff533", "#6c5ce714" },
		glass_f = { "#b8aeff1a", "#6c5ce708" },
		glow = { "9e", "38" },
		tok_bg = "#1f1e2b",
		stem = "#5e5a7c",
		pole = "#6c6786",
		req = "#8f89f2",
		green = "#34cd8a",
		blue = "#8fa3ff",
		violet = "#b69cff",
		amber = "#f2b45a",
		indigo = "#9d90ff",
		room = "#211f31",
		back_room = "#16151f",
		card = "#1f1c30",
		card_bd = "#ffffff17",
		card_rule = "#ffffff1f",
		link = "#a99ff5",
		link_floor = "#a99ff533",
	} :: { [string]: any }
do
	DARK[k] = v
end
M.LIGHT, M.DARK = LIGHT, DARK
function M.tokens(dark: boolean): Tokens
	return if dark then DARK else LIGHT
end

-- Frameless glass screens: a faint clear pane at rest, tinted with lines at work.
local GLASS_TOP, GLASS_LEFT, GLASS_RIGHT = "#dce4f659", "#e2eafa33", "#c8d2ec59"
local GLASS_IDLE, GLASS_SHINE = "#e2eafa61", "#ffffff8c"
local LEAVES = { "#4db97e", "#3fa463", "#6bcb94", "#86d9a8" }

-- Colour arithmetic, on #rrggbb and #rrggbbaa.
local function parse(hex: string): (number, number, number, string)
	local r, g, b = string.match(hex, "^#(%x%x)(%x%x)(%x%x)")
	if not r then
		return 128, 128, 128, ""
	end
	return tonumber(r, 16) :: number, tonumber(g, 16) :: number, tonumber(b, 16) :: number, string.sub(hex, 8, 9)
end
local function hex(r: number, g: number, b: number, a: string?): string
	local function to(v: number): string
		return string.format("%02x", math.clamp(math.floor(v + 0.5), 0, 255))
	end
	return "#" .. to(r) .. to(g) .. to(b) .. (a or "")
end
function M.mix(a: string, b: string, t: number): string
	local r1, g1, b1, al = parse(a)
	local r2, g2, b2 = parse(b)
	return hex(r1 + (r2 - r1) * t, g1 + (g2 - g1) * t, b1 + (b2 - b1) * t, al)
end
-- `a` (#rrggbb) at opacity `o`, 0 to 1.
function M.alpha(a: string, o: number): string
	return string.sub(a, 1, 7) .. string.format("%02x", math.clamp(math.floor(o * 255 + 0.5), 0, 255))
end
local alpha = M.alpha

-- A colour taken to lightness `L` and saturation `s`, keeping its hue (the dark twins of the groups' colours).
local function hls(color: string, L: number, s: number): string
	local r, g, b = parse(color)
	r, g, b = r / 255, g / 255, b / 255
	local mx, mn = math.max(r, g, b), math.min(r, g, b)
	local h = 0
	if mx ~= mn then
		local d = mx - mn
		if mx == r then
			h = ((g - b) / d) % 6
		elseif mx == g then
			h = (b - r) / d + 2
		else
			h = (r - g) / d + 4
		end
		h /= 6
		if h < 0 then
			h += 1
		end
	end
	local q = if L < 0.5 then L * (1 + s) else L + s - L * s
	local p = 2 * L - q
	local function f(t: number): number
		local x = t
		if x < 0 then
			x += 1
		end
		if x > 1 then
			x -= 1
		end
		if x < 1 / 6 then
			return p + (q - p) * 6 * x
		elseif x < 1 / 2 then
			return q
		elseif x < 2 / 3 then
			return p + (q - p) * (2 / 3 - x) * 6
		end
		return p
	end
	return hex(f(h + 1 / 3) * 255, f(h) * 255, f(h - 1 / 3) * 255)
end

-- A group's family of colours in a theme: its pad's top, sides and accent, and the lit screen's colours. From the group's own hue in the palette; the team's is a quiet violet grey.
export type Family = { l: string, m: string, d: string, acc: string, lit: string, lit_m: string }
local TEAM = { l = "#edebf6", m = "#d8d5ea", d = "#c4c0de", acc = "#6c6884" }
function M.family(hue: string?, dark: boolean): Family
	local h = if hue then (Palette :: any)[hue] else nil
	local c = if h then { l = h["100"], m = h["200"], d = h["300"], acc = h["500"] } else TEAM
	if not dark then
		return { l = c.l, m = c.m, d = c.d, acc = c.acc, lit = c.l, lit_m = c.m }
	end
	return { l = hls(c.m, 0.36, 0.34), m = hls(c.m, 0.28, 0.3), d = hls(c.m, 0.22, 0.28), acc = hls(c.acc, 0.7, 0.8), lit = c.l, lit_m = c.m }
end

-- How a desk shows its agent's state.
export type DeskState = "working" | "needs" | "done" | "failed" | "idle" | "away"
function M.desk_state(status: string): DeskState
	if status == "working" or status == "connecting" or status == "waiting" then
		return "working"
	elseif status == "input" or status == "approval" or status == "plan" then
		return "needs"
	elseif status == "done" then
		return "done"
	elseif status == "failed" or status == "limited" then
		return "failed"
	elseif status == "asleep" or status == "offline" then
		return "away"
	end
	return "idle"
end

-- A pen: the canvas, the scene's colours, and what every colour goes through (a quiet pod's is greyed, an away desk's dimmed).
type Pen = { c: any, T: Tokens, dark: boolean, fx: ((string) -> string)? }

local function ink(p: Pen, color: string): string
	local f = p.fx
	return if f then f(color) else color
end

-- Colours greyed (`s` of their saturation left) and lightened or darkened toward `toward` by `t`.
local function quieted(s: number, toward: string, t: number): (string) -> string
	return function(color: string): string
		local r, g, b, a = parse(color)
		local l = 0.2126 * r + 0.7152 * g + 0.0722 * b
		local q = hex(l + (r - l) * s, l + (g - l) * s, l + (b - l) * s, a)
		return M.mix(q, toward, t)
	end
end
local function idle_fx(p: Pen): (string) -> string
	return if p.dark then quieted(0.45, "#3a3653", 0.05) else quieted(0.25, "#e4e1f5", 0.18)
end
local function away_fx(p: Pen): (string) -> string
	return quieted(0.3, "#000000", 0.34)
end

local function path(points: { number }): any
	local pa = ui.path():move(points[1], points[2])
	for k = 3, #points, 2 do
		pa = pa:line(points[k], points[k + 1])
	end
	return pa:close()
end
local function grid_path(list: { { number } }): any
	local flat: { number } = {}
	for _, g in list do
		local x, y = P(g[1], g[2], g[3])
		table.insert(flat, x)
		table.insert(flat, y)
	end
	return path(flat)
end

-- A filled face; the stroke in its own colour closes the seams anti-aliasing leaves between neighbours.
local function poly(p: Pen, list: { { number } }, fill: string)
	local pa = grid_path(list)
	local f = ink(p, fill)
	p.c:fill(pa, f)
	p.c:stroke(pa, f, 0.6, { join = "round" })
end

-- A box on the grid: corner (gx, gy), size (w, d, h), standing at height z0. Its left and right faces, its top, and the near rim of its top.
local function box(p: Pen, gx: number, gy: number, w: number, d: number, h: number, z0: number, top: string, left: string, right: string, rim: boolean?)
	local z1 = z0 + h
	poly(p, { { gx, gy + d, z0 }, { gx + w, gy + d, z0 }, { gx + w, gy + d, z1 }, { gx, gy + d, z1 } }, left)
	poly(p, { { gx + w, gy, z0 }, { gx + w, gy + d, z0 }, { gx + w, gy + d, z1 }, { gx + w, gy, z1 } }, right)
	poly(p, { { gx, gy, z1 }, { gx + w, gy, z1 }, { gx + w, gy + d, z1 }, { gx, gy + d, z1 } }, top)
	if rim ~= false then
		local ax, ay = P(gx, gy + d, z1)
		local bx, by = P(gx + w, gy + d, z1)
		local cx, cy = P(gx + w, gy, z1)
		p.c:stroke(ui.path():move(ax, ay):line(bx, by):line(cx, cy), p.T.rim, 1, { join = "round" })
	end
end

-- A flat ellipse of grid radius r at (gx, gy, z): its box on the stage.
local function ellipse(gx: number, gy: number, z: number, r: number): (number, number, number, number)
	local x, y = P(gx, gy, z)
	local rx = r * S * math.sqrt(2)
	return x, y, rx, rx / 2
end
local function ellipse_fill(p: Pen, gx: number, gy: number, z: number, r: number, fill: string)
	local x, y, rx, ry = ellipse(gx, gy, z, r)
	p.c:fill(ui.path():ellipse(x - rx, y - ry, 2 * rx, 2 * ry), ink(p, fill))
end
local function ellipse_line(p: Pen, gx: number, gy: number, z: number, r: number, color: string, width: number, dash: { number }?)
	local x, y, rx, ry = ellipse(gx, gy, z, r)
	p.c:stroke(ui.path():ellipse(x - rx, y - ry, 2 * rx, 2 * ry), ink(p, color), width, if dash then { dash = dash } else nil)
end

-- A soft glow on the floor: `colors` from its middle out.
local function glow(c: any, gx: number, gy: number, r: number, colors: { string })
	local x, y, rx, ry = ellipse(gx, gy, 0, r)
	c:fill(ui.path():ellipse(x - rx, y - ry, 2 * rx, 2 * ry), ui.radial(x, y, rx, colors, { ry = ry }))
end

-- A matrix mapping a flat drawing into a plane of the stage: (a, b, c, d, e, f) as SVG's.
type Matrix = { a: number, b: number, c: number, d: number, e: number, f: number }
local function at_m(m: Matrix, x: number, y: number): (number, number)
	return m.a * x + m.c * y + m.e, m.b * x + m.d * y + m.f
end
local function m_rect(m: Matrix, x: number, y: number, w: number, h: number): any
	local ax, ay = at_m(m, x, y)
	local bx, by = at_m(m, x + w, y)
	local cx, cy = at_m(m, x + w, y + h)
	local dx, dy = at_m(m, x, y + h)
	return path({ ax, ay, bx, by, cx, cy, dx, dy })
end
local function m_circle(m: Matrix, cx: number, cy: number, r: number): any
	local flat: { number } = {}
	for k = 0, 23 do
		local t = k / 24 * math.pi * 2
		local x, y = at_m(m, cx + math.cos(t) * r, cy + math.sin(t) * r)
		table.insert(flat, x)
		table.insert(flat, y)
	end
	return path(flat)
end
local function m_line(c: any, m: Matrix, x1: number, y1: number, x2: number, y2: number, color: string, width: number)
	local ax, ay = at_m(m, x1, y1)
	local bx, by = at_m(m, x2, y2)
	c:line(ax, ay, bx, by, color, width, { cap = "round" })
end

-- The floor: its shadow, its two sides with a band of light, its top in a gradient with the grid on it, and its edges.
function M.platform(c: any, dark: boolean)
	local T = M.tokens(dark)
	local p: Pen = { c = c, T = T, dark = dark }
	local A, TH = 5, 22
	local function at(gx: number, gy: number, z: number?): (number, number)
		return P(gx, gy, z)
	end
	local s = {}
	for _, g in { { -A, -A }, { A, -A }, { A, A }, { -A, A } } do
		local x, y = at(g[1], g[2], -TH - 10)
		table.insert(s, x)
		table.insert(s, y + 26)
	end
	c:shadow(path(s), { blur = 28, color = T.plat_sh })
	poly(p, { { -A, A, 0 }, { A, A, 0 }, { A, A, -TH }, { -A, A, -TH } }, T.plat_l)
	poly(p, { { A, -A, 0 }, { A, A, 0 }, { A, A, -TH }, { A, -A, -TH } }, T.plat_r)
	local b1x, b1y = at(-A, A, -TH + 6)
	local b2x, b2y = at(A, A, -TH + 6)
	local b3x, b3y = at(A, -A, -TH + 6)
	c:stroke(ui.path():move(b1x, b1y):line(b2x, b2y):line(b3x, b3y), T.band, 1)
	local x0 = at(-A, A)
	local x1 = at(A, -A)
	local _, y0 = at(-A, -A)
	local _, y1 = at(A, A)
	c:fill(grid_path({ { -A, -A }, { A, -A }, { A, A }, { -A, A } }), ui.linear(x0, y0, x1, y1, { T.floor0, T.floor1 }))
	for i = -4, 4 do
		local ax, ay = at(i, -A)
		local bx, by = at(i, A)
		c:line(ax, ay, bx, by, T.grid, 1)
		local cx, cy = at(-A, i)
		local dx, dy = at(A, i)
		c:line(cx, cy, dx, dy, T.grid, 1)
	end
	local fx, fy = at(-A, A)
	local gx, gy = at(A, A)
	local hx, hy = at(A, -A)
	local kx, ky = at(-A, -A)
	c:stroke(ui.path():move(fx, fy):line(gx, gy):line(hx, hy), T.edge_f, 1.6, { join = "round" })
	c:stroke(ui.path():move(fx, fy):line(kx, ky):line(hx, hy), T.edge_b, 1, { join = "round" })
end

-- The light of the room behind the floor, in the stage's colours; `w` by `h` around it.
-- `cx`: where the light stands across, for a page that draws the room wider than the office; the middle without it.
function M.backdrop(c: any, w: number, h: number, dark: boolean, cx: number?)
	local T = M.tokens(dark)
	c:rect(0, 0, w, h, T.back_room)
	c:rect(0, 0, w, h, ui.radial(cx or w / 2, h * 0.48, 900, { T.room, alpha(T.room, 0) }, { ry = 520 }))
end

-- A desk: its block in the group's colour, the stand, the keyboard base, the glass screen and what it shows when nothing on it moves, the keyboard, a mug, the chair, and a plant beside the first desk of a small pod. Returns the screen, for what scrolls over it.
export type Screen = { x: number, y: number, w: number, h: number, ink: string }
local function station(p: Pen, gx: number, gy: number, st: DeskState, sc: number, plant: boolean, fam: Family, scrolls: boolean): Screen?
	local T = p.T
	local mz0 = 33
	local mh = if sc >= 1 then 24 else 21
	local mw = 0.36 * sc
	local iw = mw - 0.008
	local inset = 0.6
	local scr = {
		{ gx - iw, gy - 0.37, mz0 + inset },
		{ gx + iw, gy - 0.37, mz0 + inset },
		{ gx + iw, gy - 0.37, mz0 + mh - inset },
		{ gx - iw, gy - 0.37, mz0 + mh - inset },
	}
	local on = st ~= "idle" and st ~= "away"
	local fill = if st == "working" then fam.acc .. "22"
		elseif st == "needs" or st == "failed" then "#ff5a5f29"
		elseif st == "done" then alpha(T.green, 0.14)
		else GLASS_IDLE
	local line_ink = if st == "needs" or st == "failed" then T.coral elseif st == "done" then T.green else fam.acc
	box(p, gx - 0.5 * sc, gy - 0.48, 1.0 * sc, 0.56, 22, 6, T.desk, fam.m, fam.d)
	box(p, gx - 0.04, gy - 0.38, 0.08, 0.05, 5, 28, T.metal[1], T.metal[2], T.metal[3], false)
	box(p, gx - 0.14 * sc, gy - 0.42, 0.28 * sc, 0.12, 1.5, 28, T.kbase, T.metal[2], T.metal[3], false)
	box(p, gx - mw, gy - 0.4, 2 * mw, 0.02, mh, mz0, GLASS_TOP, GLASS_LEFT, GLASS_RIGHT, false)
	local face = grid_path(scr)
	if p.dark and on then
		p.c:shadow(face, { blur = 12, spread = 2, color = alpha(ink(p, line_ink), 0.3) })
	end
	p.c:fill(face, ink(p, fill))
	if not on then
		poly(p, {
			{ gx - iw * 0.55, gy - 0.37, mz0 + mh - inset },
			{ gx - iw * 0.2, gy - 0.37, mz0 + mh - inset },
			{ gx - iw * 0.75, gy - 0.37, mz0 + inset },
			{ gx - iw, gy - 0.37, mz0 + inset },
		}, GLASS_SHINE)
	elseif not scrolls then
		for i, span in { { -0.72, 0.33 }, { -0.72, 0.55 }, { -0.72, 0.05 } } do
			local zz = mz0 + mh - 7 - (i - 1) * 5
			local ax, ay = P(gx + span[1] * iw, gy - 0.37, zz)
			local bx, by = P(gx + span[2] * iw, gy - 0.37, zz)
			p.c:line(ax, ay, bx, by, alpha(ink(p, line_ink), 0.9 - (i - 1) * 0.2), 1.6, { cap = "round" })
		end
	end
	if on then
		poly(p, {
			{ gx - 0.34 * sc, gy - 0.3, 28.2 },
			{ gx + 0.34 * sc, gy - 0.3, 28.2 },
			{ gx + 0.3 * sc, gy + 0.02, 28.2 },
			{ gx - 0.3 * sc, gy + 0.02, 28.2 },
		}, line_ink .. T.spill)
	end
	local kb = grid_path({ { gx - 0.2 * sc, gy - 0.12, 28.3 }, { gx + 0.18 * sc, gy - 0.12, 28.3 }, { gx + 0.18 * sc, gy, 28.3 }, { gx - 0.2 * sc, gy, 28.3 } })
	p.c:fill(kb, ink(p, T.kb))
	p.c:stroke(kb, ink(p, T.kb_bd), 0.8)
	box(p, gx + 0.38 * sc - 0.08, gy - 0.08, 0.1, 0.1, 7, 28, T.mug, fam.acc, fam.d, false)
	-- The chair, turned to the desk.
	local cw = 0.19 * math.min(sc, 1)
	box(p, gx - 0.03, gy + 0.3, 0.06, 0.06, 12, 6, T.metal[1], T.metal[2], T.metal[3], false)
	box(p, gx - cw, gy + 0.2, 2 * cw, 0.32, 4, 16, T.seat[1], T.seat[2], T.seat[3])
	box(p, gx - cw, gy + 0.46, 2 * cw, 0.07, 20, 20, T.back[1], T.back[2], T.back[3])
	if plant then
		local px, py = gx - 0.47 * sc, gy - 0.45
		box(p, px, py, 0.12, 0.12, 7, 28, T.pot[1], T.pot[2], T.pot[3], false)
		local x, y = P(px + 0.06, py + 0.06, 42)
		p.c:circle(x - 3, y + 2, 5.2, ink(p, LEAVES[3]))
		p.c:circle(x + 3, y, 5.5, ink(p, LEAVES[1]))
		p.c:circle(x, y - 4, 4.8, ink(p, LEAVES[4]))
	end
	if st == "done" then
		local x, y = P(gx, gy - 0.4, 74)
		p.c:circle(x, y, 11, T.green)
		p.c:stroke(ui.path():move(x - 4.5, y):line(x - 1.5, y + 3):line(x + 4.5, y - 3), "#ffffff", 2, { cap = "round", join = "round" })
	elseif st == "failed" then
		local x, y = P(gx, gy - 0.4, 78)
		p.c:line(x, y + 10, x, y + 18, T.coral, 1.5)
		local tri = path({ x, y - 9, x + 9.5, y + 7, x - 9.5, y + 7 })
		p.c:fill(tri, T.coral)
		p.c:stroke(tri, T.coral, 2, { join = "round" })
		p.c:text("!", x, y + 1.5, { size = 10, color = "#ffffff", align = "center", baseline = "middle", weight = 700 })
	end
	if on and scrolls then
		local ax, ay = P(gx - iw, gy - 0.37, mz0 + mh - inset)
		local bx = P(gx + iw, gy - 0.37, mz0 + mh - inset)
		return { x = ax, y = ay, w = bx - ax, h = mh - 2 * inset, ink = line_ink }
	end
	return nil
end

-- The coral light on a pole at the back of a pod whose agent needs the person.
local function beacon(p: Pen, gx: number, gy: number)
	local T = p.T
	local ax, ay = P(gx, gy, 28)
	local bx, by = P(gx, gy, 76)
	p.c:line(ax, ay, bx, by, T.pole, 2, { cap = "round" })
	p.c:stroke(ui.path():ellipse(bx - 16, by - 16, 32, 32), alpha(T.coral, 0.5), 1.6)
	p.c:circle(bx, by, 13, alpha(T.coral, 0.18))
	p.c:circle(bx, by, 7.5, T.coral)
	p.c:circle(bx - 2.2, by - 2.4, 2.4, "#ffffffbf")
end

-- A group's plate, lying flat on its pad in the floor's plane, in the group's colour.
local function plate(p: Pen, x: number, y: number, word: string, w: number, latin: boolean, fam: Family)
	local m: Matrix = { a = 1, b = 0.5, c = -1, d = 0.5, e = x, f = y }
	local face = m_rect(m, -w / 2, -4.5, w, 9)
	p.c:fill(face, ink(p, if p.dark then "#24222feb" else "#ffffffeb"))
	p.c:stroke(face, ink(p, fam.acc), 0.7, { join = "round" })
	p.c:text(word, 0, 0.3, {
		size = 5.8,
		weight = 700,
		color = ink(p, fam.acc),
		align = "center",
		baseline = "middle",
		letter_spacing = if latin then 0.5 else 0,
		transform = { m.a, m.b, m.c, m.d, m.e, m.f },
	})
end

export type PodDraw = { gx: number, gy: number, states: { DeskState }, hue: string?, label: string?, scrolls: boolean }

-- A pod: its pad with the inset line, its desks, its plate and, when someone in it needs the person, the light on its pole. Returns the screens that scroll.
function M.pod(c: any, pod: PodDraw, dark: boolean): { Screen }
	local T = M.tokens(dark)
	local fam = M.family(pod.hue, dark)
	local n = #pod.states
	local all_idle, all_away, needs = true, true, false
	for _, s in pod.states do
		all_idle = all_idle and (s == "idle" or s == "away")
		all_away = all_away and s == "away"
		needs = needs or s == "needs"
	end
	local p: Pen = { c = c, T = T, dark = dark }
	if all_away then
		p.fx = away_fx(p)
	elseif all_idle then
		p.fx = idle_fx(p)
	end
	local gx, gy = pod.gx, pod.gy
	local pad = Plan.pad(n, pod.label)
	box(p, gx - pad.hw, gy - pad.hd, 2 * pad.hw, 2 * pad.hd + pad.front, 6, 0, fam.l, fam.m, fam.d)
	local il = grid_path({
		{ gx - pad.hw + 0.1, gy - pad.hd + 0.1, 6 },
		{ gx + pad.hw - 0.1, gy - pad.hd + 0.1, 6 },
		{ gx + pad.hw - 0.1, gy + pad.hd + pad.front - 0.1, 6 },
		{ gx - pad.hw + 0.1, gy + pad.hd + pad.front - 0.1, 6 },
	})
	c:stroke(il, ink(p, T.inset), 1)
	local screens: { Screen } = {}
	for i, sp in Plan.desk_spots(n) do
		local st = pod.states[i]
		local desk: Pen = p
		if not all_idle and st == "idle" then
			desk = { c = c, T = T, dark = dark, fx = idle_fx(p) }
		elseif not all_away and st == "away" then
			desk = { c = c, T = T, dark = dark, fx = away_fx(p) }
		end
		local s = station(desk, gx + sp.dx, gy + sp.dy, st, sp.sc, i == 1 and n <= 2, fam, pod.scrolls)
		if s then
			table.insert(screens, s)
		end
	end
	if pad.word then
		local x, y = P(gx, gy + pad.plate, 6)
		local _, _, latin = Plan.plate_size(pod.label :: string)
		plate(p, x, y, pad.word, pad.plate_w, latin, fam)
	end
	if needs then
		beacon(p, gx + 0.42, gy - pad.hd + 0.2)
	end
	return screens
end

-- The light on the floor under a pod: coral where someone needs the person, the group's colour where someone works or just finished. Its box on the stage and how to draw it there.
export type Glow = { gx: number, gy: number, r: number, colors: { string } }
function M.pod_glow(pod: PodDraw, dark: boolean): Glow?
	local T = M.tokens(dark)
	local working, needs = false, false
	for _, s in pod.states do
		working = working or s == "working" or s == "done"
		needs = needs or s == "needs"
	end
	if needs then
		return { gx = pod.gx, gy = pod.gy, r = 1.3, colors = { alpha(T.coral, 0.4), alpha(T.coral, 0.12), alpha(T.coral, 0) } }
	elseif working then
		local acc = M.family(pod.hue, dark).acc
		return { gx = pod.gx, gy = pod.gy, r = 1.25, colors = { acc .. T.glow[1], acc .. T.glow[2], acc .. "00" } }
	end
	return nil
end
-- A glow's box on the stage.
function M.glow_box(g: Glow): Plan.Rect
	local x, y, rx, ry = ellipse(g.gx, g.gy, 0, g.r)
	return { x = x - rx, y = y - ry, w = 2 * rx, h = 2 * ry }
end
-- A glow drawn in its own box.
function M.draw_glow(c: any, g: Glow)
	local b = M.glow_box(g)
	c:fill(ui.path():ellipse(0, 0, b.w, b.h), ui.radial(b.w / 2, b.h / 2, b.w / 2, g.colors, { ry = b.h / 2 }))
end

-- A plant on the floor: its pot, and its leaves unless they are drawn apart to sway.
function M.plant(c: any, gx: number, gy: number, dark: boolean, leaves: boolean)
	local T = M.tokens(dark)
	local p: Pen = { c = c, T = T, dark = dark }
	ellipse_fill(p, gx, gy, 0, 0.24, T.pap_sh)
	box(p, gx - 0.13, gy - 0.13, 0.26, 0.26, 16, 0, T.pot[1], T.pot[2], T.pot[3])
	if leaves then
		local x, y = P(gx, gy, 30)
		M.leaves(c, x, y)
	end
end
-- A floor plant's leaves around (x, y).
function M.leaves(c: any, x: number, y: number)
	c:circle(x - 7, y + 2, 8, LEAVES[1])
	c:circle(x + 7, y, 8.5, LEAVES[2])
	c:circle(x, y - 7, 8, LEAVES[3])
	c:circle(x + 1, y + 4, 6.5, LEAVES[4])
end

local function cooler(c: any, gx: number, gy: number, dark: boolean)
	local T = M.tokens(dark)
	local p: Pen = { c = c, T = T, dark = dark }
	ellipse_fill(p, gx, gy, 0, 0.26, T.pap_sh)
	box(p, gx - 0.14, gy - 0.14, 0.28, 0.28, 34, 0, T.seat[1], T.seat[2], T.seat[3])
	box(p, gx + 0.1, gy - 0.06, 0.02, 0.12, 4, 20, "#3d8be6", "#3d8be6", "#2f6fbf", false)
	local bx, by = P(gx, gy, 34)
	c:rect(bx - 9, by - 25, 18, 24, "#b4d5f8eb", 7)
	c:rect(bx - 4, by - 22, 3, 16, "#ffffffa6", 1.5)
end

-- The board's five lanes and the chief's three numbers.
export type Board = { todo: number, doing: number, waiting: number, blocked: number, done: number }
export type Stats = { delegated: number, to_you: number, kept: number }
export type Hub = { name: string?, board: Board, stats: Stats?, busy: boolean, scrolls: boolean?, lit: boolean, hour: number, minute: number }

-- The clock on the chief's back wall, at the real time, in the wall's plane.
local function clock(p: Pen, x: number, y: number, hour: number, minute: number)
	local T = p.T
	local m: Matrix = { a = 1, b = -0.5, c = 0, d = 1, e = x, f = y }
	local face = m_circle(m, 0, 0, 12)
	p.c:fill(face, T.tok_bg)
	p.c:stroke(face, alpha(T.req, 0.55), 1.8)
	for k = 0, 3 do
		local t = k * math.pi / 2
		m_line(p.c, m, math.sin(t) * 8, -math.cos(t) * 8, math.sin(t) * 10, -math.cos(t) * 10, T.stem, 1.2)
	end
	local h = (hour % 12) + minute / 60
	local ha, ma = math.rad(h * 30), math.rad(minute * 6)
	m_line(p.c, m, 0, 0, math.sin(ha) * 5.5, -math.cos(ha) * 5.5, T.req, 1.9)
	m_line(p.c, m, 0, 0, math.sin(ma) * 8.5, -math.cos(ma) * 8.5, T.req, 1.3)
	p.c:fill(m_circle(m, 0, 0, 1.2), T.req)
end

-- The chief's numbers on the right glass wall: handed out today, waiting on the person, kept.
local function stats_sign(p: Pen, x: number, y: number, s: Stats)
	local T = p.T
	local m: Matrix = { a = 1, b = 0.5, c = 0, d = 1, e = x, f = y }
	local W, H = 80, 17
	p.c:fill(m_rect(m, 0, 0, W, H), if p.dark then "#0f0e17" else "#1e1b2e")
	p.c:stroke(m_rect(m, 0, 0, W, H), alpha(T.req, 0.6), 0.8)
	local items = {
		{ s.delegated, "#c9c3ff", "out" },
		{ s.to_you, if s.to_you > 0 then "#ff8c90" else "#c9c3ff", "bell" },
		{ s.kept, "#c9c3ff", "pin" },
	}
	for i, it in items do
		local ox = 4 + (i - 1) * 25.5
		local col = it[2] :: string
		local function l(x1: number, y1: number, x2: number, y2: number)
			m_line(p.c, m, ox + x1, 3 + y1, ox + x2, 3 + y2, col, 1.1)
		end
		if it[3] == "out" then
			l(2, 7, 7, 2)
			l(4, 2, 7, 2)
			l(7, 2, 7, 5)
			l(1, 3, 1, 8)
			l(1, 8, 6, 8)
		elseif it[3] == "bell" then
			l(2, 6, 2.5, 3)
			l(2.5, 3, 4.5, 2)
			l(4.5, 2, 6.5, 3)
			l(6.5, 3, 7, 6)
			l(1, 7, 8, 7)
			l(3.6, 8.5, 5.4, 8.5)
		else
			l(4.5, 1, 7, 3.5)
			l(7, 3.5, 4, 6.5)
			l(4, 6.5, 2.5, 5)
			l(2.5, 5, 4.5, 1)
			l(3, 6, 1, 8)
		end
		p.c:text(tostring(it[1]), ox + 11, 3 + 8.5, { size = 10, color = col, weight = 600, font = "$font.mono", baseline = "bottom", transform = { m.a, m.b, m.c, m.d, m.e, m.f } })
	end
end

-- The plate with the chief's name, on the front glass by the door: dark, the name in white, a light that glows while the chief works.
local function name_plate(p: Pen, name: string, busy: boolean, lit: boolean)
	local T = p.T
	local x, y = P(Plan.plate_at(name))
	local w = Plan.plate_width(name)
	local m: Matrix = { a = 1, b = 0.5, c = 0, d = 1, e = x, f = y }
	if lit then
		p.c:fill(m_rect(m, -w / 2 - 2.5, -8.5, w + 5, 17), alpha(T.indigo, 0.22))
	end
	p.c:fill(m_rect(m, -w / 2, -6, w, 12), if p.dark then "#0f0e17" else T.mbg)
	p.c:stroke(m_rect(m, -w / 2, -6, w, 12), if lit then T.indigo else alpha(T.req, 0.55), if lit then 1.2 else 0.7)
	p.c:fill(m_circle(m, -w / 2 + 5.5, 0, 1.8), if busy then "#7cf0b4" else "#8a86a3")
	p.c:text(Plan.plate_name(name), -w / 2 + 10, 0.4, { size = 8, color = "#ffffff", weight = 600, baseline = "middle", transform = { m.a, m.b, m.c, m.d, m.e, m.f } })
end

-- The chief's glass office in the middle of the floor. Empty, with no plate, when there is no chief. Returns its two screens, for what scrolls over them.
function M.hub(c: any, hub: Hub, dark: boolean): { Screen }
	local T = M.tokens(dark)
	local p: Pen = { c = c, T = T, dark = dark }
	local a, ph, wh = 1.05, 14, 72
	local z0, z1 = ph, ph + wh
	local bz0, bz1 = z0 + 18, z0 + 62
	glow(c, 0, 0, 2.2, { "#7c6cf24d", "#7c6cf214", "#7c6cf200" })
	box(p, -a - 0.12, -a - 0.12, 2 * a + 0.24, 2 * a + 0.24, 5, 0, T.hb_base[1], T.hb_base[2], T.hb_base[3])
	box(p, -a, -a, 2 * a, 2 * a, ph - 5, 5, T.hb_floor[1], T.hb_floor[2], T.hb_floor[3])
	ellipse_line(p, 0, 0, ph, 0.92, alpha(T.ring, 0.35), 1.5)
	ellipse_line(p, 0, 0, ph, 0.72, alpha(T.ring, 0.18), 1, { 2, 4 })
	local function wall(list: { { number } }, colors: { string })
		local pa = grid_path(list)
		local _, top = P(list[3][1], list[3][2], list[3][3])
		local _, bottom = P(list[1][1], list[1][2], list[1][3])
		c:fill(pa, ui.linear(0, top, 0, bottom, colors))
	end
	wall({ { -a, -a, z0 }, { -a, a, z0 }, { -a, a, z1 }, { -a, -a, z1 } }, T.glass_b)
	wall({ { -a, -a, z0 }, { a, -a, z0 }, { a, -a, z1 }, { -a, -a, z1 } }, T.glass_b)
	-- The board on the back glass: each lane's count at its head and a sticky per task, up to four.
	local board = grid_path({ { -a + 0.01, -0.97, bz0 }, { -a + 0.01, 0.47, bz0 }, { -a + 0.01, 0.47, bz1 }, { -a + 0.01, -0.97, bz1 } })
	c:fill(board, T.board)
	c:stroke(board, T.board_bd, 1)
	local cw = 0.8
	local b = hub.board
	local lanes = { { T.todo, b.todo }, { T.blue, b.doing }, { T.amber, b.waiting }, { T.coral, b.blocked }, { T.green, b.done } }
	for i, lane in lanes do
		local g0 = 0.47 - 0.32 * cw - (i - 1) * 0.36 * cw
		local col, n = lane[1] :: string, lane[2] :: number
		local tx, ty = P(-a + 0.02, g0 + 0.155 * cw, bz1 - 13)
		c:text(tostring(n), 0, 0, {
			size = 11,
			color = col,
			weight = 600,
			font = "$font.mono",
			align = "center",
			baseline = "bottom",
			transform = { 1, -0.5, 0, 1, tx, ty },
		})
		for j = 0, math.min(n, 4) - 1 do
			local zz = bz1 - 19 - j * 6
			c:fill(grid_path({ { -a + 0.02, g0 + 0.03 * cw, zz - 4.2 }, { -a + 0.02, g0 + 0.28 * cw, zz - 4.2 }, { -a + 0.02, g0 + 0.28 * cw, zz }, { -a + 0.02, g0 + 0.03 * cw, zz } }), alpha(col, 0.9))
		end
	end
	local cx, cy = P(-a + 0.01, 0.8, z1 - 30)
	clock(p, cx, cy, hub.hour, hub.minute)
	if hub.stats and hub.name then
		local sx, sy = P(-0.6, -a + 0.01, z1 - 3)
		stats_sign(p, sx, sy, hub.stats :: Stats)
	end
	for _, e in { { -a, a }, { -a, -a }, { a, -a } } do
		local x0, y0 = P(e[1], e[2], z0)
		local x1, y1 = P(e[1], e[2], z1)
		c:line(x0, y0, x1, y1, T.wall, 1.4)
	end
	local r1x, r1y = P(-a, a, z1)
	local r2x, r2y = P(-a, -a, z1)
	local r3x, r3y = P(a, -a, z1)
	c:stroke(ui.path():move(r1x, r1y):line(r2x, r2y):line(r3x, r3y), T.wall, 1.6)
	-- The desk, its two screens, keyboard, tray and chair: none in an office with no chief in it.
	local screens: { Screen } = {}
	if hub.name then
		box(p, -0.62, -0.5, 1.24, 0.6, 22, ph, T.hdesk[1], T.hdesk[2], T.hdesk[3])
		for _, ox in { -0.36, 0.12 } do
			box(p, ox + 0.1, -0.42, 0.06, 0.05, 5, ph + 22, T.metal[1], T.metal[2], T.metal[3], false)
			box(p, ox - 0.07, -0.43, 0.46, 0.02, 22, ph + 27, GLASS_TOP, GLASS_LEFT, GLASS_RIGHT, false)
			local scr = grid_path({ { ox - 0.065, -0.4, ph + 27.6 }, { ox + 0.385, -0.4, ph + 27.6 }, { ox + 0.385, -0.4, ph + 48.4 }, { ox - 0.065, -0.4, ph + 48.4 } })
			if dark and hub.name then
				c:shadow(scr, { blur = 12, spread = 2, color = "#8c80f040" })
			end
			c:fill(scr, if hub.busy then "#6c5ce724" else GLASS_IDLE)
			if hub.busy and hub.scrolls then
				local ax, ay = P(ox - 0.04, -0.4, ph + 46.5)
				local bx = P(ox + 0.36, -0.4, ph + 46.5)
				table.insert(screens, { x = ax, y = ay, w = bx - ax, h = 17, ink = "#6c5ce7" })
			elseif hub.name then
				for i = 0, if hub.busy then 2 else 1 do
					local zz = ph + 42 - i * 5
					local ax, ay = P(ox + 0.01, -0.4, zz)
					local bx, by = P(ox + 0.24 - i * 0.08, -0.4, zz)
					c:line(ax, ay, bx, by, "#6c5ce7cc", 1.5, { cap = "round" })
				end
			end
		end
		local kb = grid_path({ { -0.2, -0.16, ph + 22.3 }, { 0.2, -0.16, ph + 22.3 }, { 0.2, -0.04, ph + 22.3 }, { -0.2, -0.04, ph + 22.3 } })
		c:fill(kb, T.kb)
		c:stroke(kb, T.kb_bd, 0.8)
		box(p, 0.36, -0.2, 0.2, 0.16, 3, ph + 22, T.tray[1], T.tray[2], T.tray[3], false)
		box(p, 0.38, -0.18, 0.16, 0.12, 2, ph + 25, T.tray2[1], T.tray2[2], T.tray2[3], false)
		box(p, -0.03, 0.28, 0.06, 0.06, 12, ph, T.metal[1], T.metal[2], T.metal[3], false)
		box(p, -0.2, 0.18, 0.4, 0.34, 4, ph + 10, T.hseat[1], T.hseat[2], T.hseat[3])
		box(p, -0.2, 0.46, 0.4, 0.07, 20, ph + 14, T.hback[1], T.hback[2], T.hback[3])
	end
	-- The front glass, its reflections, the plate and the crown.
	wall({ { -a, a, z0 }, { a, a, z0 }, { a, a, z1 }, { -a, a, z1 } }, T.glass_f)
	wall({ { a, -a, z0 }, { a, a, z0 }, { a, a, z1 }, { a, -a, z1 } }, T.glass_f)
	for _, g in { { -0.7, -0.45 }, { -0.3, -0.2 } } do
		c:fill(grid_path({ { g[1], a, z0 + 6 }, { g[2], a, z0 + 6 }, { g[2] + 0.25, a, z1 - 6 }, { g[1] + 0.25, a, z1 - 6 } }), "#ffffff" .. T.refl[1])
	end
	c:fill(grid_path({ { a, 0.2, z0 + 6 }, { a, 0.38, z0 + 6 }, { a, 0.13, z1 - 6 }, { a, -0.05, z1 - 6 } }), "#ffffff" .. T.refl[2])
	if hub.name then
		name_plate(p, hub.name :: string, hub.busy, hub.lit)
	end
	local f1x, f1y = P(-a, a, z1)
	local f2x, f2y = P(a, a, z1)
	local f3x, f3y = P(a, -a, z1)
	c:stroke(ui.path():move(f1x, f1y):line(f2x, f2y):line(f3x, f3y), T.wall, 1.8)
	local cx0, cy0 = P(a, a, z0)
	local cx1, cy1 = P(a, a, z1)
	c:line(cx0, cy0, cx1, cy1, T.wall, 1.6)
	local d0x, d0y = P(-0.25, a, z0)
	local d1x, d1y = P(0.25, a, z0)
	c:line(d0x, d0y, d1x, d1y, "#7c6cf280", 2, { cap = "round" })
	return screens
end

-- What stands on the floor, back to front: the pods, the chief's office and the decor, each by how deep it lies. `sway` names the plants whose leaves are drawn apart. Returns every screen that scrolls.
export type Scene = { pods: { PodDraw }, hub: Hub, sway: { [number]: boolean } }
function M.scene(c: any, scene: Scene, dark: boolean): { Screen }
	type Thing = { depth: number, draw: () -> () }
	local things: { Thing } = {}
	local screens: { Screen } = {}
	for i, d in Plan.DECOR do
		table.insert(things, {
			depth = d.gx + d.gy,
			draw = function()
				if d.kind == "plant" then
					M.plant(c, d.gx, d.gy, dark, not scene.sway[i])
				else
					cooler(c, d.gx, d.gy, dark)
				end
			end,
		})
	end
	for _, pod in scene.pods do
		table.insert(things, {
			depth = pod.gx + pod.gy,
			draw = function()
				for _, s in M.pod(c, pod, dark) do
					table.insert(screens, s)
				end
			end,
		})
	end
	table.insert(things, {
		depth = 0,
		draw = function()
			for _, s in M.hub(c, scene.hub, dark) do
				table.insert(screens, s)
			end
		end,
	})
	table.sort(things, function(x: Thing, y: Thing): boolean
		return x.depth < y.depth
	end)
	for _, t in things do
		t.draw()
	end
	return screens
end

-- Where each pod's screens that scroll are, without drawing: the same walk as `scene`, on a canvas that draws nothing.
local NULL = setmetatable({}, {
	__index = function(): any
		return function() end
	end,
})
function M.screens(scene: Scene, dark: boolean): { Screen }
	return M.scene(NULL, scene, dark)
end

return M
