-- The office as drawn: the floor with its edges and rule, a room per part, a workplace at every desk (platform, desk, screens, chair, now and then a plant or a lamp), the chief's glass office, and what stands about the room. Paint only: where everything goes is the plan's (ds/office_plan), and what an agent is doing shows on its screens alone, drawn on their own so a change of status draws nothing else.

local Palette = require("@self/palette")
local Plan = require("@self/office_plan")

local M = {}

local A, B = Plan.TILE_W / 2, Plan.TILE_H / 2

-- A workplace as the floor shows it: its tile, its colour, whether it is the chief's.
export type Desk = { id: string, i: number, j: number, hue: string?, chief: boolean }
export type Room = { key: string, kind: string, i: number, j: number, cols: number, rows: number, hue: string?, also: { i: number, j: number, cols: number, rows: number }? }
-- `bounds` is the floor as drawn; on an island, `free` is what no one sits at and `glass` how far the chief's room reaches past its desk.
export type Scene = { desks: { Desk }, rooms: { Room }, grid: Plan.Grid, bounds: Plan.Rect, island: boolean?, free: { Plan.Free }?, glass: number? }

-- The neutral inks of each scheme: the floor's violet tint, wood, metal and glass.
local DARK = {
	back = "#7c5fd038",
	ground = "#17142a",
	ground_low = "#0f0d1a",
	floor = "#23202e",
	floor_hi = "#3b3452",
	grid = "#ffffff0d",
	rim = "#ffffff2e",
	lip = "#c6bbfe24",
	strip = "#ad98fe55",
	side_l = "#1a1822",
	side_l2 = "#121118",
	side_r = "#131119",
	side_r2 = "#0c0b10",
	shadow = "#000000aa",
	desk_t = "#4c4759",
	desk_l = "#373343",
	desk_r = "#2b2834",
	desk_edge = "#ffffff1f",
	mon = "#18161e",
	mon_s = "#0f0e13",
	key = "#5a5568",
	chair = "#2f2c38",
	chair_d = "#232029",
	pot = "#3d3749",
	pot_d = "#2d2836",
	wood_t = "#5b4838",
	wood_l = "#47382c",
	wood_r = "#3a2e24",
	glass = "#ad98fe1a",
	glass_front = "#ad98fe10",
	glass_edge = "#c6bbfeaa",
	glass_floor = "#2c2740",
	cool = "#8bd0f4aa",
	white = "#e8e6ef",
	white_d = "#c9c6d4",
	sofa = "#3a3550",
	sofa_d = "#2c2840",
	sofa_t = "#4a4466",
	shade = 800,
	shade_l = 900,
	shade_r = 950,
	edge = 400,
	glow = "40",
	rug = "16",
	rug_edge = "55",
}
local LIGHT = {
	back = "#9579ee24",
	ground = "#f1eefb",
	ground_low = "#e6e1f6",
	floor = "#f3f1f9",
	floor_hi = "#ffffff",
	grid = "#4d3b8414",
	rim = "#ffffffff",
	lip = "#7c5fd02a",
	strip = "#9579ee66",
	side_l = "#ddd8ea",
	side_l2 = "#cfc9df",
	side_r = "#cbc4dc",
	side_r2 = "#bdb5d1",
	shadow = "#3a2c6438",
	desk_t = "#ffffff",
	desk_l = "#e6e2ee",
	desk_r = "#d4cfe0",
	desk_edge = "#ffffffff",
	mon = "#3a3745",
	mon_s = "#2a2832",
	key = "#c9c4d6",
	chair = "#5e5a6b",
	chair_d = "#4b4757",
	pot = "#eee9f6",
	pot_d = "#dad3e6",
	wood_t = "#ead8c3",
	wood_l = "#d8c1a5",
	wood_r = "#c7ac8c",
	glass = "#9579ee16",
	glass_front = "#9579ee0c",
	glass_edge = "#7c5fd099",
	glass_floor = "#ece8f8",
	cool = "#54b7e6aa",
	white = "#ffffff",
	white_d = "#e2deea",
	sofa = "#c6bbfe",
	sofa_d = "#ad98fe",
	sofa_t = "#dcd6ff",
	shade = 100,
	shade_l = 200,
	shade_r = 300,
	edge = 400,
	glow = "38",
	rug = "1c",
	rug_edge = "66",
}
M.DARK, M.LIGHT = DARK, LIGHT

local function ink(hue: string?, shade: number): string
	local h = (Palette :: any)[hue or "violet"] or Palette.violet
	return h[tostring(shade)]
end
M.ink = ink

-- Leaves, the same in both schemes.
local LEAF = { "#27ac7a", "#039062", "#5dc496", "#86b241" }

-- A stable number for a name, so the same office is furnished the same way every time.
local function seed(text: string): number
	local n = 7
	for k = 1, #text do
		n = (n * 31 + string.byte(text, k)) % 104729
	end
	return n
end
M.seed = seed

-- A pen on a canvas: points of the floor by tile, offset to the canvas.
type Pen = { c: any, ox: number, oy: number, look: typeof(DARK) }

local function at(p: Pen, u: number, v: number, z: number?): (number, number)
	return (u - v) * A - p.ox, (u + v) * B - p.oy - (z or 0)
end

local function quad(x1: number, y1: number, x2: number, y2: number, x3: number, y3: number, x4: number, y4: number): any
	return ui.path():move(x1, y1):line(x2, y2):line(x3, y3):line(x4, y4):close()
end

-- The flat diamond of `u0`..`u1` by `v0`..`v1`, `z` above the floor.
local function flat(p: Pen, u0: number, v0: number, u1: number, v1: number, z: number?): any
	local ax, ay = at(p, u0, v0, z)
	local bx, by = at(p, u1, v0, z)
	local cx, cy = at(p, u1, v1, z)
	local dx, dy = at(p, u0, v1, z)
	return quad(ax, ay, bx, by, cx, cy, dx, dy)
end

-- A block standing on `u0`..`u1` by `v0`..`v1`, from `z0` up by `h`: its two near sides, then its top. Light comes from behind the viewer's left.
local function block(p: Pen, u0: number, v0: number, u1: number, v1: number, z0: number, h: number, top: any?, left: any?, right: any?, edge: string?)
	local c = p.c
	local z1 = z0 + h
	if left then
		local ax, ay = at(p, u0, v1, z0)
		local bx, by = at(p, u1, v1, z0)
		local cx, cy = at(p, u1, v1, z1)
		local dx, dy = at(p, u0, v1, z1)
		c:fill(quad(ax, ay, bx, by, cx, cy, dx, dy), left)
	end
	if right then
		local ax, ay = at(p, u1, v0, z0)
		local bx, by = at(p, u1, v1, z0)
		local cx, cy = at(p, u1, v1, z1)
		local dx, dy = at(p, u1, v0, z1)
		c:fill(quad(ax, ay, bx, by, cx, cy, dx, dy), right)
	end
	if top then
		c:fill(flat(p, u0, v0, u1, v1, z1), top)
	end
	if edge then
		-- The two near edges of its top catch the light.
		local ax, ay = at(p, u0, v1, z1)
		local bx, by = at(p, u1, v1, z1)
		local cx, cy = at(p, u1, v0, z1)
		c:stroke(ui.path():move(ax, ay):line(bx, by):line(cx, cy), edge, 1, { join = "round" })
	end
end

local function glow(p: Pen, u: number, v: number, z: number, r: number, color: string)
	local x, y = at(p, u, v, z)
	p.c:fill(ui.path():ellipse(x - r, y - r / 2, r * 2, r), ui.radial(x, y, r, { color, string.sub(color, 1, 7) .. "00" }, { ry = r / 2 }))
end

local function plant(p: Pen, u: number, v: number, size: number, n: number)
	local L = p.look
	local w = 0.035 * size
	block(p, u - w, v - w, u + w, v + w, 0, 12 * size, L.pot, L.pot, L.pot_d)
	local x, y = at(p, u, v, 12 * size)
	local c = p.c
	local leaves = { { -7, -6, 9 }, { 6, -8, 8 }, { 0, -15, 10 }, { -3, -22, 7 }, { 5, -18, 6 } }
	for k, l in leaves do
		local r = l[3] * size
		local cx, cy = x + l[1] * size, y + l[2] * size
		local tone = LEAF[(n + k) % #LEAF + 1]
		c:circle(cx, cy, r, ui.radial(cx - r * 0.35, cy - r * 0.4, r * 1.3, { tone, LEAF[2] }))
	end
end

local function lamp(p: Pen, u: number, v: number, z: number)
	local L = p.look
	block(p, u - 0.012, v - 0.012, u + 0.012, v + 0.012, z, 16, L.mon, L.mon, L.mon_s)
	local x, y = at(p, u, v, z + 18)
	glow(p, u, v, z + 2, 26, "#f5c28366")
	p.c:circle(x, y, 4.5, "#fbdab3")
end

-- The screens a desk has, each as the face it shows the room: from `u0` to `u1` along the back of the desk, from `zb` up to `zt`.
export type Screen = { u0: number, u1: number, v: number, zb: number, zt: number }
local DESK_Z = 30
function M.screens(d: Desk): { Screen }
	local u, v = d.i, d.j
	local out: { Screen } = {}
	local spans = if d.chief then { { 0.27, 0.41 }, { 0.43, 0.57 }, { 0.59, 0.73 } } else { { 0.27, 0.48 }, { 0.52, 0.73 } }
	for _, s in spans do
		table.insert(out, { u0 = u + s[1], u1 = u + s[2], v = v + 0.285, zb = DESK_Z + 7, zt = DESK_Z + 7 + (if d.chief then 30 else 34) })
	end
	return out
end

-- A workplace: the platform in its part's colour, the desk with its screens' backs and stands, a keyboard, the chair before it, and now and then a plant or a lamp.
local function workplace(p: Pen, d: Desk)
	local L = p.look
	local u, v = d.i, d.j
	local n = seed(d.id)
	local hue = d.hue
	if not d.chief then
		glow(p, u + 0.5, v + 0.5, 0, A * 0.98, ink(hue, 500) .. L.glow)
		block(p, u + 0.08, v + 0.08, u + 0.92, v + 0.92, 0, 9, ink(hue, L.shade), ink(hue, L.shade_l), ink(hue, L.shade_r), ink(hue, L.edge) .. "99")
	end
	local z = if d.chief then 0 else 9
	-- The desk: a top on two side panels.
	local du0, dv0, du1, dv1 = u + 0.2, v + 0.2, u + 0.8, v + 0.44
	block(p, du0, dv0, du0 + 0.03, dv1, z, DESK_Z - z - 4, nil, L.desk_l, L.desk_r)
	block(p, du1 - 0.03, dv0, du1, dv1, z, DESK_Z - z - 4, nil, L.desk_l, L.desk_r)
	block(p, du0 + 0.03, dv0 + 0.02, du1 - 0.03, dv0 + 0.05, z, DESK_Z - z - 8, nil, L.desk_r, L.desk_r)
	block(p, du0, dv0, du1, dv1, DESK_Z - 4, 4, L.desk_t, L.desk_l, L.desk_r, L.desk_edge)
	-- The screens: a stand each, a bezel, and the face the screens drawing fills.
	for _, s in M.screens(d) do
		local mid = (s.u0 + s.u1) / 2
		block(p, mid - 0.015, s.v - 0.035, mid + 0.015, s.v - 0.005, DESK_Z, 7, L.mon, L.mon, L.mon_s)
		block(p, mid - 0.045, s.v - 0.045, mid + 0.045, s.v + 0.0, DESK_Z, 1.5, L.mon_s, L.mon, L.mon_s)
		block(p, s.u0, s.v - 0.02, s.u1, s.v, s.zb, s.zt - s.zb, L.mon, L.mon, L.mon_s)
	end
	-- Keyboard and mouse.
	block(p, u + 0.36, v + 0.34, u + 0.6, v + 0.4, DESK_Z, 1.5, L.key, L.desk_r, L.desk_r)
	local mx, my = at(p, u + 0.66, v + 0.37, DESK_Z + 1.5)
	p.c:fill(ui.path():ellipse(mx - 3, my - 1.8, 6, 3.6), L.key)
	-- A mug or a lamp at the desk's end.
	if n % 3 == 0 then
		lamp(p, u + 0.25, v + 0.33, DESK_Z)
	else
		local cx, cy = at(p, u + 0.73, v + 0.36, DESK_Z + 6)
		p.c:rect(cx - 3, cy, 6, 6, ink(hue, if L == DARK then 400 else 500), 1.5)
		p.c:fill(ui.path():ellipse(cx - 3, cy - 1.5, 6, 3), ink(hue, if L == DARK then 300 else 300))
	end
	-- The chair, turned to the desk: its foot, its seat, its back to the room.
	local cu, cv = u + 0.5, v + 0.6
	local fx, fy = at(p, cu, cv, z)
	p.c:fill(ui.path():ellipse(fx - 16, fy - 6, 32, 12), "#0000002a")
	block(p, cu - 0.01, cv - 0.01, cu + 0.01, cv + 0.01, z, 12, nil, L.chair_d, L.chair_d)
	block(p, cu - 0.075, cv - 0.07, cu + 0.075, cv + 0.07, z + 12, 5, ink(hue, if L == DARK then 600 else 400), L.chair, L.chair_d)
	block(p, cu - 0.075, cv + 0.06, cu + 0.075, cv + 0.085, z + 17, 22, L.chair, L.chair, L.chair_d, L.desk_edge)
	-- A plant in the back corner of some.
	if not d.chief and n % 2 == 1 then
		plant(p, u + 0.86, v + 0.16, 0.9, n)
	end
end

-- The chief's office: a glass room around its desk, reaching `g` past the desk's tile (on the island it is the middle of the floor and the largest room on it), `H` high. Its floor and back walls go first, then what stands inside, then each front wall in its own place among the desks before it.
local function glass_room(p: Pen, d: Desk, part: "back" | "left" | "right", g: number, H: number)
	local L = p.look
	local c = p.c
	local u0, v0, u1, v1 = d.i - g, d.j - g, d.i + 1 + g, d.j + 1 + g
	local panes = math.max(4, math.floor((u1 - u0) / 0.3 + 0.5))
	local function wall(ua: number, va: number, ub: number, vb: number, fill: string, door: boolean?)
		local ax, ay = at(p, ua, va, 0)
		local bx, by = at(p, ub, vb, 0)
		local cx, cy = at(p, ub, vb, H)
		local dx, dy = at(p, ua, va, H)
		c:fill(quad(ax, ay, bx, by, cx, cy, dx, dy), ui.linear(0, dy, 0, ay, { fill, string.sub(fill, 1, 7) .. "05" }))
		-- A sill and a head rail, with mullions between the panes; the door is the pane left open.
		c:line(ax, ay, bx, by, L.glass_edge, 2)
		c:line(dx, dy, cx, cy, L.glass_edge, 1.5)
		local gap = if door then panes // 2 else -1
		for k = 1, panes - 1 do
			if k ~= gap then
				local t = k / panes
				local x1, y1 = ax + (bx - ax) * t, ay + (by - ay) * t
				c:line(x1, y1, x1, y1 - H, L.glass_edge, if door and k == gap + 1 then 1.5 else 1)
			end
		end
		c:line(ax, ay, dx, dy, L.glass_edge, 1.5)
		c:line(bx, by, cx, cy, L.glass_edge, 1.5)
	end
	if part == "back" then
		glow(p, d.i + 0.5, d.j + 0.5, 0, A * (1.15 + 1.4 * g), ink("violet", 500) .. (if g > 0 then "48" else "30"))
		block(p, u0, v0, u1, v1, 0, 6, L.glass_floor, ink("violet", if L == DARK then 900 else 200), ink("violet", if L == DARK then 950 else 300), L.glass_edge)
		local inset = 0.13 + 0.5 * math.max(0, g)
		local p6 = flat(p, u0 + inset, v0 + inset, u1 - inset, v1 - inset, 6)
		c:stroke(p6, ink("violet", if L == DARK then 400 else 300) .. "66", 1, { dash = { 5, 5 } })
		-- A light over the room, seen on its floor.
		glow(p, d.i + 0.5, d.j + 0.5, 6, A * (0.7 + g), ink("violet", 300) .. (if L == DARK then "26" else "30"))
		wall(u0, v0, u1, v0, L.glass)
		wall(u0, v0, u0, v1, L.glass)
		if g > 0 then
			-- On the back walls, the team at a glance: bars on one, lines of news on the other.
			local zb, zt = H * 0.34, H * 0.78
			local a0, a1 = u0 + (u1 - u0) * 0.18, u0 + (u1 - u0) * 0.56
			local ax, ay = at(p, a0, v0 + 0.01, zb)
			local bx, by = at(p, a1, v0 + 0.01, zb)
			c:fill(quad(ax, ay, bx, by, bx, by - (zt - zb), ax, ay - (zt - zb)), L.mon)
			c:stroke(quad(ax, ay, bx, by, bx, by - (zt - zb), ax, ay - (zt - zb)), L.glass_edge, 1)
			for k = 0, 6 do
				local t0 = a0 + (a1 - a0) * (0.08 + k * 0.125)
				local t1 = t0 + (a1 - a0) * 0.07
				local h = (zt - zb) * (0.2 + ((k * 37) % 7) / 10)
				local x1, y1 = at(p, t0, v0 + 0.012, zb + 3)
				local x2, y2 = at(p, t1, v0 + 0.012, zb + 3)
				c:fill(quad(x1, y1, x2, y2, x2, y2 - h, x1, y1 - h), (if k % 3 == 0 then "#5dc496" elseif k % 3 == 1 then "#ad98fe" else "#8bd0f4") .. "cc")
			end
			local b0, b1 = v0 + (v1 - v0) * 0.3, v0 + (v1 - v0) * 0.7
			local cx, cy = at(p, u0 + 0.01, b0, zb)
			local dx, dy = at(p, u0 + 0.01, b1, zb)
			c:fill(quad(cx, cy, dx, dy, dx, dy - (zt - zb), cx, cy - (zt - zb)), L.mon)
			c:stroke(quad(cx, cy, dx, dy, dx, dy - (zt - zb), cx, cy - (zt - zb)), L.glass_edge, 1)
			for row = 0, 4 do
				local z = zt - 6 - row * 5.5
				local len = 0.45 + ((row * 3) % 4) * 0.12
				local x1, y1 = at(p, u0 + 0.012, b0 + (b1 - b0) * 0.1, z)
				local x2, y2 = at(p, u0 + 0.012, b0 + (b1 - b0) * (0.1 + 0.8 * len), z)
				c:line(x1, y1, x2, y2, (if row == 0 then "#f5c283" else "#c6bbfe") .. "bb", 1.6, { cap = "round" })
			end
		end
		return
	end
	if part == "left" then
		wall(u0, v1, u1, v1, L.glass_front, true)
		-- A plaque by the door.
		local px, py = at(p, u0 + (u1 - u0) * 0.72, v1, H * 0.62)
		c:rect(px - 1, py - 1, 3, 10, "#f5c283", 1)
		return
	end
	wall(u1, v0, u1, v1, L.glass_front)
	-- The room's crown: its top edge lit all round.
	local ax, ay = at(p, u0, v0, H)
	local bx, by = at(p, u1, v0, H)
	local cx, cy = at(p, u1, v1, H)
	local dx, dy = at(p, u0, v1, H)
	c:stroke(quad(ax, ay, bx, by, cx, cy, dx, dy), L.glass_edge, if g > 0 then 2 else 1.5, { join = "round" })
end

local function shelf(p: Pen, u: number, v: number, n: number)
	local L = p.look
	block(p, u, v, u + 0.36, v + 0.1, 0, 46, L.wood_t, L.wood_l, L.wood_r, L.desk_edge)
	-- Books on two shelves, seen from the room.
	for row = 0, 1 do
		local z = 8 + row * 20
		local at_u = u + 0.03
		local k = 0
		while at_u < u + 0.32 do
			k += 1
			local w = 0.02 + ((n + k * 7 + row * 3) % 3) * 0.008
			local h = 11 + (n + k * 5) % 5
			local tone = ink(({ "violet", "sky", "amber", "rose", "teal", "indigo" })[(n + k + row) % 6 + 1], if L == DARK then 600 else 400)
			local ax, ay = at(p, at_u, v + 0.1, z)
			local bx, by = at(p, at_u + w, v + 0.1, z)
			p.c:fill(quad(ax, ay, bx, by, bx, by - h, ax, ay - h), tone)
			at_u += w + 0.006
		end
	end
end

local function cooler(p: Pen, u: number, v: number)
	local L = p.look
	block(p, u - 0.05, v - 0.05, u + 0.05, v + 0.05, 0, 34, L.white, L.white_d, L.white_d)
	local x, y = at(p, u, v, 34)
	p.c:rect(x - 9, y - 26, 18, 26, L.cool, 7)
	p.c:fill(ui.path():ellipse(x - 9, y - 30, 18, 8), L.cool)
	glow(p, u, v, 0, 30, ink("sky", 400) .. "30")
end

local function sofa(p: Pen, u: number, v: number)
	local L = p.look
	block(p, u, v, u + 0.42, v + 0.18, 0, 12, L.sofa_t, L.sofa, L.sofa_d)
	block(p, u, v, u + 0.42, v + 0.05, 12, 14, L.sofa_t, L.sofa, L.sofa_d, L.desk_edge)
	block(p, u, v + 0.05, u + 0.05, v + 0.18, 12, 8, L.sofa_t, L.sofa, L.sofa_d)
	block(p, u + 0.37, v + 0.05, u + 0.42, v + 0.18, 12, 8, L.sofa_t, L.sofa, L.sofa_d)
	-- A low table before it.
	block(p, u + 0.1, v + 0.28, u + 0.32, v + 0.4, 0, 9, L.desk_t, L.desk_l, L.desk_r, L.desk_edge)
end

local function rack(p: Pen, u: number, v: number, n: number)
	local L = p.look
	block(p, u, v, u + 0.12, v + 0.12, 0, 58, L.mon, L.mon, L.mon_s, L.desk_edge)
	for k = 0, 4 do
		local ax, ay = at(p, u + 0.02, v + 0.12, 8 + k * 10)
		local bx, by = at(p, u + 0.1, v + 0.12, 8 + k * 10)
		p.c:line(ax, ay, bx, by, L.desk_r, 1)
		local lx, ly = at(p, u + 0.03, v + 0.12, 11 + k * 10)
		p.c:circle(lx, ly, 1.4, if (n + k) % 3 == 0 then "#f5c283" else "#5dc496")
	end
end

-- What stands on a tile no one sits at: a plant, a shelf, a water cooler, a sofa, a rack, picked by the tile so it stays.
local function furnish(p: Pen, key: string, i: number, j: number)
	local n = seed(`{key}:{i}:{j}`)
	local kind = n % 6
	if kind == 0 or kind == 1 then
		plant(p, i + 0.5, j + 0.5, 1.5, n)
	elseif kind == 2 then
		shelf(p, i + 0.32, j + 0.3, n)
	elseif kind == 3 then
		cooler(p, i + 0.5, j + 0.5)
		plant(p, i + 0.25, j + 0.75, 1.1, n)
	elseif kind == 4 then
		sofa(p, i + 0.3, j + 0.3)
	else
		rack(p, i + 0.44, j + 0.36, n)
		plant(p, i + 0.75, j + 0.7, 1, n)
	end
end

-- A round table with two stools, for the chief's room.
local function meeting(p: Pen, u: number, v: number)
	local L = p.look
	local c = p.c
	local sx, sy = at(p, u - 0.13, v + 0.02, 6)
	local tx, ty = at(p, u + 0.02, v + 0.15, 6)
	for _, s in { { sx, sy }, { tx, ty } } do
		c:fill(ui.path():ellipse(s[1] - 7, s[2] - 10, 14, 7), L.chair)
		c:rect(s[1] - 1.5, s[2] - 6, 3, 6, L.chair_d)
	end
	local x, y = at(p, u, v, 6)
	c:fill(ui.path():ellipse(x - 13, y - 4, 26, 10), "#0000002a")
	c:rect(x - 1.5, y - 16, 3, 16, L.desk_r)
	c:fill(ui.path():ellipse(x - 17, y - 22, 34, 14), L.desk_l)
	c:fill(ui.path():ellipse(x - 17, y - 24, 34, 14), L.desk_t)
end

-- What stands where no one sits on an island: a corner to rest on an empty side, a corner's plants, cooler, shelf or rack, and a place to sit in the middle of an island with no chief. Picked by the place, so it stays.
local function furnish_free(p: Pen, f: Plan.Free)
	local n = seed(`{f.kind}:{f.at}`)
	local mu, mv = f.i + f.cols / 2, f.j + f.rows / 2
	if f.kind == "side" then
		-- The long way of the side runs along the chief's room: a sofa, its table, a plant at each end and a cooler or a shelf.
		local along_u = f.cols >= f.rows
		if along_u then
			sofa(p, mu - 0.42, mv - 0.32)
			plant(p, f.i + 0.22, mv, 1.3, n)
			if n % 2 == 0 then
				cooler(p, f.i + f.cols - 0.3, mv - 0.15)
			else
				shelf(p, f.i + f.cols - 0.55, f.j + 0.12, n)
			end
		else
			sofa(p, mu - 0.3, mv - 0.42)
			plant(p, mu, f.j + 0.22, 1.3, n)
			if n % 2 == 0 then
				cooler(p, mu + 0.1, f.j + f.rows - 0.3)
			else
				rack(p, mu - 0.1, f.j + f.rows - 0.4, n)
			end
		end
		return
	elseif f.kind == "middle" then
		meeting(p, mu, mv)
		plant(p, mu - 0.55, mv - 0.55, 1.5, n)
		plant(p, mu + 0.55, mv + 0.5, 1.3, n + 1)
		return
	end
	if f.at == "top" then
		plant(p, mu - 0.1, mv - 0.1, 1.6, n)
		plant(p, mu + 0.3, mv - 0.3, 1.1, n + 2)
	elseif f.at == "right" then
		shelf(p, mu - 0.2, mv - 0.35, n)
		plant(p, mu + 0.25, mv + 0.15, 1.3, n)
	elseif f.at == "bottom" then
		rack(p, mu - 0.15, mv - 0.15, n)
		plant(p, mu + 0.2, mv + 0.25, 1.2, n)
	else
		cooler(p, mu, mv - 0.1)
		plant(p, mu - 0.3, mv + 0.25, 1.4, n)
	end
end

type Thing = { depth: number, draw: () -> () }

-- The whole floor: its shadow, its slab and top with the rule on it, a rug per part, and everything that stands on it in the order of its depth.
function M.draw(c: any, scene: Scene, dark: boolean)
	local L = if dark then DARK else LIGHT
	local b = scene.bounds
	local p: Pen = { c = c, ox = b.x, oy = b.y, look = L }
	local g = scene.grid
	local tx, ty = at(p, g.i0, g.j0)
	local rx, ry = at(p, g.i1, g.j0)
	local bx, by = at(p, g.i1, g.j1)
	local lx, ly = at(p, g.i0, g.j1)
	local S = Plan.SLAB
	local top = quad(tx, ty, rx, ry, bx, by, lx, ly)
	c:shadow(quad(tx, ty + S, rx, ry + S, bx, by + S, lx, ly + S), { y = 28, blur = 70, color = L.shadow })
	c:fill(ui.path():move(lx, ly):line(bx, by):line(bx, by + S):line(lx, ly + S):close(), ui.linear(0, by, 0, by + S, { L.side_l, L.side_l2 }))
	c:fill(ui.path():move(bx, by):line(rx, ry):line(rx, ry + S):line(bx, by + S):close(), ui.linear(0, by, 0, by + S, { L.side_r, L.side_r2 }))
	c:fill(top, L.floor)
	-- A pool of light over the middle of the floor.
	local cx, cy = (lx + rx) / 2, (ty + by) / 2
	c:fill(top, ui.radial(cx, cy, (rx - lx) * 0.5, { L.floor_hi .. (if dark then "66" else "aa"), L.floor_hi .. "00" }, { ry = (by - ty) * 0.5 }))
	-- The rule, every half tile.
	for k = math.ceil(g.i0 * 2) + 1, math.floor(g.i1 * 2) - 1 do
		local ax, ay = at(p, k / 2, g.j0)
		local zx, zy = at(p, k / 2, g.j1)
		c:line(ax, ay, zx, zy, L.grid, 1)
	end
	for k = math.ceil(g.j0 * 2) + 1, math.floor(g.j1 * 2) - 1 do
		local ax, ay = at(p, g.i0, k / 2)
		local zx, zy = at(p, g.i1, k / 2)
		c:line(ax, ay, zx, zy, L.grid, 1)
	end
	-- The rim: the near edges catch the light, and a strip of it runs under them.
	c:stroke(ui.path():move(lx, ly):line(bx, by):line(rx, ry), L.rim, 1.5, { join = "round" })
	c:stroke(ui.path():move(tx, ty):line(rx, ry), L.rim, 1)
	c:stroke(ui.path():move(tx, ty):line(lx, ly), L.rim, 1)
	c:stroke(ui.path():move(lx, ly + S * 0.55):line(bx, by + S * 0.55):line(rx, ry + S * 0.55), L.strip, 1, { join = "round" })
	if scene.island then
		-- An island's edge runs all the way round: a lip just inside its rim, lit on its near sides.
		local e = 0.14
		local ax, ay = at(p, g.i0 + e, g.j0 + e)
		local bx2, by2 = at(p, g.i1 - e, g.j0 + e)
		local cx2, cy2 = at(p, g.i1 - e, g.j1 - e)
		local dx2, dy2 = at(p, g.i0 + e, g.j1 - e)
		c:stroke(quad(ax, ay, bx2, by2, cx2, cy2, dx2, dy2), L.lip, 1.5, { join = "round" })
		c:stroke(ui.path():move(dx2, dy2):line(cx2, cy2):line(bx2, by2), L.strip, 1, { join = "round" })
	end

	-- A rug for each part in its colour, on each side it takes; the chief's room is glass.
	local function spot(i: number, j: number): string
		return string.format("%.2f,%.2f", i, j)
	end
	local taken: { [string]: boolean } = {}
	for _, d in scene.desks do
		taken[spot(d.i, d.j)] = true
	end
	local function floors(r: Room): { { i: number, j: number, cols: number, rows: number } }
		local list = { { i = r.i, j = r.j, cols = r.cols, rows = r.rows } }
		if r.also then
			table.insert(list, r.also)
		end
		return list
	end
	for _, r in scene.rooms do
		if r.kind ~= "head" then
			local tone = if r.kind == "loose" then ink("violet", 400) else ink(r.hue, 500)
			for _, f in floors(r) do
				local rug = flat(p, f.i + 0.03, f.j + 0.03, f.i + f.cols - 0.03, f.j + f.rows - 0.03)
				c:fill(rug, tone .. L.rug)
				c:stroke(rug, tone .. L.rug_edge, 1, { dash = { 8, 6 } })
			end
		end
	end

	-- Everything that stands, back to front.
	local things: { Thing } = {}
	local function add(depth: number, f: () -> ())
		table.insert(things, { depth = depth, draw = f })
	end
	local reach = scene.glass or -0.05
	local wall_h = if scene.island then Plan.WALL else 70
	for _, d in scene.desks do
		if d.chief then
			local u0, u1 = d.i - reach, d.i + 1 + reach
			local v0, v1 = d.j - reach, d.j + 1 + reach
			add(u0 + v0 - 0.01, function()
				glass_room(p, d, "back", reach, wall_h)
			end)
			add(d.i + d.j, function()
				workplace(p, d)
			end)
			if scene.island then
				-- Inside, a table to meet at and a plant in the back corner.
				add(d.i + d.j - 0.005, function()
					plant(p, u0 + 0.22, v0 + 0.22, 1.2, 4)
				end)
				add(d.i + d.j + 0.01, function()
					meeting(p, u0 + 0.36, v1 - 0.4)
				end)
			end
			-- Each front wall in its place: before what stands beyond it, after what stands within.
			add(math.max(d.i + d.j + 0.02, u1 + (v0 + v1) / 2 - 1), function()
				glass_room(p, d, "right", reach, wall_h)
			end)
			add(math.max(d.i + d.j + 0.03, v1 + (u0 + u1) / 2 - 1), function()
				glass_room(p, d, "left", reach, wall_h)
			end)
		else
			add(d.i + d.j, function()
				workplace(p, d)
			end)
		end
	end
	for _, r in scene.rooms do
		if r.kind ~= "head" then
			for _, f in floors(r) do
				-- Counted in whole tiles from the room's corner: a corner like 1.8 plus a tile less one is not quite 1.8 again.
				for a = 0, f.cols - 1 do
					for b2 = 0, f.rows - 1 do
						local ti, tj = f.i + a, f.j + b2
						if not taken[spot(ti, tj)] then
							add(ti + tj, function()
								furnish(p, r.key, ti, tj)
							end)
						end
					end
				end
			end
		end
	end
	if scene.island then
		for _, f in scene.free or {} do
			add(f.i + f.j + (f.cols + f.rows) / 2 - 1, function()
				furnish_free(p, f)
			end)
		end
	else
		-- Beside the chief's office, a corner to sit in and a plant.
		for _, d in scene.desks do
			if d.chief then
				add(d.i + d.j + 1, function()
					sofa(p, d.i + 1.25, d.j + 0.2)
					plant(p, d.i + 1.85, d.j + 0.25, 1.3, 3)
				end)
				add(d.i + d.j + 0.5, function()
					plant(p, d.i - 0.3, d.j + 0.6, 1.4, 5)
				end)
			end
		end
	end
	table.sort(things, function(x: Thing, y: Thing): boolean
		return x.depth < y.depth
	end)
	for _, t in things do
		t.draw()
	end
end

-- What a screen shows, by how its agent is doing: work scrolling in its colour, a question in amber, a failure in red, a check in green, little at rest, nothing while away.
local SCREEN: { [string]: { bg: string, ink: string?, lit: boolean } } = {
	working = { bg = "#0f1a2b", ink = nil, lit = true },
	connecting = { bg = "#0f1a2b", ink = nil, lit = true },
	waiting = { bg = "#0f1a2b", ink = nil, lit = true },
	input = { bg = "#2a1c05", ink = "#f5c283", lit = true },
	approval = { bg = "#2a1c05", ink = "#f5c283", lit = true },
	plan = { bg = "#1c1640", ink = "#c6bbfe", lit = true },
	failed = { bg = "#2d1112", ink = "#f9837b", lit = true },
	limited = { bg = "#2d1112", ink = "#f9837b", lit = true },
	done = { bg = "#06261a", ink = "#5dc496", lit = true },
	woke = { bg = "#17151f", ink = "#aaaab0", lit = false },
	idle = { bg = "#17151f", ink = "#77777d", lit = false },
	asleep = { bg = "#07070a", ink = nil, lit = false },
	offline = { bg = "#07070a", ink = nil, lit = false },
}

export type Lit = { desk: Desk, status: string }

-- Every desk's screens as its agent is doing now.
function M.draw_screens(c: any, list: { Lit }, bounds: Plan.Rect, dark: boolean)
	local L = if dark then DARK else LIGHT
	local p: Pen = { c = c, ox = bounds.x, oy = bounds.y, look = L }
	for _, item in list do
		local d = item.desk
		local look = SCREEN[item.status] or SCREEN.idle
		local line = look.ink or ink(d.hue, 300)
		local n = seed(d.id)
		for k, s in M.screens(d) do
			local inset = 0.008
			local ax, ay = at(p, s.u0 + inset, s.v, s.zb + 2)
			local bx, by = at(p, s.u1 - inset, s.v, s.zb + 2)
			local cx, cy = at(p, s.u1 - inset, s.v, s.zt - 2)
			local dx, dy = at(p, s.u0 + inset, s.v, s.zt - 2)
			local face = quad(ax, ay, bx, by, cx, cy, dx, dy)
			if look.lit then
				local gx, gy = at(p, (s.u0 + s.u1) / 2, s.v + 0.05, 30)
				c:fill(ui.path():ellipse(gx - 34, gy - 10, 68, 20), ui.radial(gx, gy, 34, { line .. "40", line .. "00" }, { ry = 10 }))
			end
			c:fill(face, ui.linear(dx, dy, ax, ay, { look.bg, "#000000" }))
			if look.ink ~= nil or item.status == "working" or item.status == "connecting" or item.status == "waiting" then
				local span = s.u1 - s.u0 - 2 * inset - 0.02
				local alpha = if look.lit then "dd" else "55"
				if k % 2 == 0 and look.lit then
					-- A chart on the second screen: bars rising from its foot.
					for bar = 0, 5 do
						local bu = s.u0 + inset + 0.012 + bar * span / 6
						local h = 5 + ((n + bar * 7) % 6) * 3.2
						local x1, y1 = at(p, bu, s.v, s.zb + 5)
						local x2, y2 = at(p, bu + span / 9, s.v, s.zb + 5)
						c:fill(quad(x1, y1, x2, y2, x2, y2 - h, x1, y1 - h), line .. alpha)
					end
				else
					-- Lines of work, as text runs on a page.
					for row = 0, 5 do
						local z = s.zt - 6 - row * 4.6
						if z <= s.zb + 3 then
							break
						end
						local indent = ((n + row * 3) % 3) * 0.012
						local len = span * (0.35 + ((n + row * 5) % 6) * 0.1)
						local x1, y1 = at(p, s.u0 + inset + 0.01 + indent, s.v, z)
						local x2, y2 = at(p, s.u0 + inset + 0.01 + indent + math.min(len, span - indent), s.v, z)
						c:line(x1, y1, x2, y2, if row == 0 then line else line .. alpha, 1.6, { cap = "round" })
					end
				end
			else
				-- Away or asleep: the screen is off, a standby light on its bezel.
				local x, y = at(p, s.u1 - 0.02, s.v, s.zb + 1)
				c:circle(x, y, 1.3, if item.status == "offline" then "#909097" else "#9579ee")
			end
			c:stroke(face, "#ffffff14", 0.8)
		end
	end
end

-- A card floating over the island, as the light under it shows: its place, its desk's colour, and the point of its desk it belongs to.
export type Halo = { x: number, y: number, w: number, h: number, hue: string?, to: { x: number, y: number }? }

-- The light the cards give: a soft glow of each card's colour around it, and a faint thread down to its desk.
function M.draw_halos(c: any, list: { Halo }, dark: boolean)
	for _, h in list do
		local tone = ink(h.hue, 500)
		c:shadow(ui.path():rect(h.x, h.y, h.w, h.h, 10), { blur = 26, spread = -2, color = tone .. (if dark then "4a" else "30") })
		local to = h.to
		if to then
			local left = to.x < h.x
			local right = to.x > h.x + h.w
			if left or right then
				local fx = if left then h.x else h.x + h.w
				local fy = math.clamp(to.y, h.y + 12, h.y + h.h - 12)
				c:line(fx, fy, to.x, to.y, ink(h.hue, 300) .. (if dark then "55" else "77"), 1, { dash = { 2, 4 }, cap = "round" })
				c:circle(to.x, to.y, 2.5, ink(h.hue, 400) .. (if dark then "aa" else "cc"))
			end
		end
	end
end

-- The room the office sits in: a ground of the floor's violet, deepest at the edges, and a glow of it behind the floor.
function M.draw_backdrop(c: any, w: number, h: number, dark: boolean)
	local L = if dark then DARK else LIGHT
	c:rect(0, 0, w, h, ui.linear(0, 0, 0, h, { L.ground, L.ground_low }))
	c:rect(0, 0, w, h, ui.radial(w * 0.48, h * 0.5, math.max(w, h) * 0.62, { L.back, string.sub(L.back, 1, 7) .. "00" }, { ry = h * 0.6 }))
end

return M
