-- The office's arithmetic: where everyone sits on the floor, where each card floats, how the camera moves over it, and what changed between two looks at who is doing what. Nothing here draws, reads state or knows an agent beyond its id.
--
-- A small team stands on an island of its own: the chief's glass office in the middle, a part of the floor per group on each of its four sides, the corners furnished, the cards floating beside the desks in a column per group, left or right, so every desk, screen and chair shows. The floor of a small team is drawn smaller than its cards (`FLOOR`), which read near life size. A team too large for the island sits on the open floor, a part per group in rows and columns, each card over its desk.

local M = {}

-- A floor tile seen from above and to the side: twice as wide as it is deep. A tile is one workplace; on the open floor, with room around it for its card, so the cards of two desks side by side never meet.
M.TILE_W, M.TILE_H = 240, 144
-- How thick the floor's slab shows under its front edges.
M.SLAB = 22
-- The card that floats over a desk: its size, and how far its foot stands above the middle of the desk's tile. It is at most half a tile high, so the cards of two desks next to each other stay apart.
M.CARD_W, M.CARD_H = 176, 70
M.CARD_LIFT = 52
-- A part's name, on a tag over the card of its first desk.
M.TAG_H = 24
-- How far the drawing of a desk (its platform, its desk and screens) reaches above and below the middle of its tile.
M.DESK_UP, M.DESK_DOWN = 62, 62
-- The row the chief's desk is in and the walk behind it: the groups start after them.
M.HEAD = 1.5
-- The walk between two areas, in tiles, and the floor left free around them all.
M.AISLE = 0.5
M.MARGIN = 1
-- How far down each column of areas starts, for every tile of floor to its left: the columns step down the floor as well as across it, so a few parts fill a window rather than a strip of it. Columns never share a tile, so this moves no one into anyone.
M.STAGGER = 0.5
-- The least an area is, so a room with one desk still reads as a room and its first desks move no one.
M.LEAST = 2
M.LOOSE = "::none"
M.CHIEF = "::chief"

-- The island. How large its floor is drawn against the cards: a card reads at the camera's zoom, the floor at this much of it.
M.FLOOR = 0.55
-- The chief's square in the middle (tiles from `PLAZA0` to `PLAZA1`, its desk the tile at 0, 0), the walk around it, and the floor's rim.
M.PLAZA0, M.PLAZA1 = -0.5, 1.5
M.GAP = 0.3
M.RIM = 0.45
-- How far the glass office reaches past its desk's tile on every side, and how high its walls stand.
M.GLASS = 0.4
M.WALL = 84
-- The most parts (the groups and the agents in none) the island has sides for, and the most desks a side holds: two to a row, three rows out.
M.SIDES = 4
M.ROOM_MOST = 6
-- Between two cards of a column, and between two columns.
M.STACK = 6
M.CLEAR = 10

export type Group = { id: string, name: string?, hue: string? }
export type Person = { id: string, group: string?, chief: boolean? }
export type Area = { key: string, kind: "head" | "group" | "loose", i: number, j: number, cols: number, rows: number, hue: string?, count: number, also: { i: number, j: number, cols: number, rows: number }? }
export type Seat = { id: string, area: string, i: number, j: number, x: number, y: number }
export type Rect = { x: number, y: number, w: number, h: number }
export type Grid = { i0: number, j0: number, i1: number, j1: number }
-- A stretch of floor no one sits at, furnished: an empty side, a corner between two sides, or the middle of an island with no chief.
export type Free = { kind: "side" | "corner" | "middle", at: string, i: number, j: number, cols: number, rows: number }
-- `bounds` holds everything, `content` is what the camera fits. `floor` is where the floor shows among them, `ground` the same in the floor's own drawing, which is `scale` the size of everything else. `cards` and `tags` are where each card and each part's name float.
export type Plan = {
	areas: { Area },
	seats: { Seat },
	at: { [string]: Seat },
	grid: Grid,
	bounds: Rect,
	content: Rect,
	floor: Rect,
	ground: Rect,
	scale: number,
	cards: { [string]: Rect },
	tags: { [string]: Rect },
	free: { Free },
	glass: number?,
	island: boolean,
}

-- The top corner of tile (`i`, `j`): `i` runs down to the right, `j` down to the left.
function M.corner(i: number, j: number): (number, number)
	return (i - j) * M.TILE_W / 2, (i + j) * M.TILE_H / 2
end

function M.centre(i: number, j: number): (number, number)
	return (i - j) * M.TILE_W / 2, (i + j + 1) * M.TILE_H / 2
end

-- Where the card of the desk whose tile's middle is (`x`, `y`) floats on the open floor.
function M.card_at(x: number, y: number): Rect
	return { x = x - M.CARD_W / 2, y = y - M.CARD_LIFT - M.CARD_H, w = M.CARD_W, h = M.CARD_H }
end

-- Where a part's name stands on the open floor: over the card of its first desk, or on the floor of a part with no one in it yet.
function M.tag_at(a: { i: number, j: number, count: number }): Rect
	local x, y = M.centre(a.i, a.j)
	if a.count > 0 then
		local card = M.card_at(x, y)
		return { x = card.x, y = card.y - M.TAG_H - 6, w = M.CARD_W, h = M.TAG_H }
	end
	return { x = x - M.CARD_W / 2, y = y - M.TAG_H / 2, w = M.CARD_W, h = M.TAG_H }
end

-- What of a workplace must stay in sight, its tile's middle at (`x`, `y`) on a floor drawn `scale` large: the desk, its screens and the chair before it.
function M.workplace(x: number, y: number, scale: number): Rect
	local w, h = M.TILE_W * scale, M.TILE_H * scale
	return { x = x - 0.31 * w, y = y - 0.74 * h, w = 0.62 * w, h = 0.86 * h }
end

-- The desk the `k`th of a room takes (from 0), whoever else is there: the room grows a column, then a row, around the desks it has, so no one moves for a newcomer.
function M.desk(k: number): (number, number)
	local s = math.floor(math.sqrt(k))
	local r = k - s * s
	if r < s then
		return s, r
	end
	return r - s, s
end

-- How many columns and rows a room of `n` takes.
function M.extent(n: number): (number, number)
	if n < 1 then
		return M.LEAST, M.LEAST
	end
	local i, j = M.desk(n - 1)
	local s = math.max(i, j)
	return math.max(M.LEAST, s + 1), math.max(M.LEAST, if j == s then s + 1 else s)
end

local function union(a: Rect?, b: Rect): Rect
	if not a then
		return table.clone(b)
	end
	local x0, y0 = math.min(a.x, b.x), math.min(a.y, b.y)
	return { x = x0, y = y0, w = math.max(a.x + a.w, b.x + b.w) - x0, h = math.max(a.y + a.h, b.y + b.h) - y0 }
end

local function meet(a: Rect, b: Rect, gap: number): boolean
	return math.min(a.x + a.w, b.x + b.w) - math.max(a.x, b.x) > -gap and math.min(a.y + a.h, b.y + b.h) - math.max(a.y, b.y) > -gap
end

local function overlap(a: Rect, b: Rect): number
	return math.max(0, math.min(a.x + a.w, b.x + b.w) - math.max(a.x, b.x)) * math.max(0, math.min(a.y + a.h, b.y + b.h) - math.max(a.y, b.y))
end

-- The floor's rectangle as drawn, from its grid: its four corners, and its slab under the front.
local function ground_of(g: Grid): Rect
	local left = M.corner(g.i0, g.j1)
	local right = M.corner(g.i1, g.j0)
	local _, top = M.corner(g.i0, g.j0)
	local _, bottom = M.corner(g.i1, g.j1)
	return { x = left, y = top, w = right - left, h = bottom - top + M.SLAB }
end

-- Who sits in which part: the chief alone, each group's own, and those in no group or in one that is gone together.
local function sort(groups: { Group }, people: { Person }): ({ [string]: { string } }, string?)
	local members: { [string]: { string } } = {}
	local known: { [string]: boolean } = {}
	for _, g in groups do
		known[g.id] = true
		members[g.id] = {}
	end
	members[M.LOOSE] = {}
	local chief: string? = nil
	for _, p in people do
		if p.chief and not chief then
			chief = p.id
		else
			local key = if p.group and known[p.group] then p.group else M.LOOSE
			table.insert(members[key], p.id)
		end
	end
	return members, chief
end

-- The open floor: the chief's desk at its head, the groups after it in as many columns as rows, with the agents in no group last. A column's width and an area's place come from the areas before it alone, and a desk from how many of its room came before, so a newcomer or a leaver moves only who must make room.
local function open_floor(groups: { Group }, members: { [string]: { string } }, chief: string?): Plan
	-- The loose room keeps its slot whether anyone is in it, so the first agent without a group moves no group.
	local slots = #groups + 1
	local across = math.max(1, math.ceil(math.sqrt(slots)))
	local widths: { number } = table.create(across, 0)
	local sizes: { { cols: number, rows: number }? } = table.create(slots)
	local function key_of(t: number): string
		return if t <= #groups then groups[t].id else M.LOOSE
	end
	for t = 1, slots do
		local key = key_of(t)
		if key ~= M.LOOSE or #members[key] > 0 then
			local cols, rows = M.extent(#members[key])
			sizes[t] = { cols = cols, rows = rows }
			local c = (t - 1) % across + 1
			widths[c] = math.max(widths[c], cols)
		end
	end
	local lefts: { number } = table.create(across, 0)
	local at_i = 0
	for c = 1, across do
		lefts[c] = at_i
		if widths[c] > 0 then
			at_i += widths[c] + M.AISLE
		end
	end
	local depths: { number } = table.create(across, M.HEAD)
	for c = 1, across do
		depths[c] = M.HEAD + lefts[c] * M.STAGGER
	end

	local areas: { Area } = {}
	local seats: { Seat } = {}
	local at: { [string]: Seat } = {}
	local grid: Grid? = nil
	local function cover(i0: number, j0: number, i1: number, j1: number)
		if grid then
			grid.i0, grid.j0 = math.min(grid.i0, i0), math.min(grid.j0, j0)
			grid.i1, grid.j1 = math.max(grid.i1, i1), math.max(grid.j1, j1)
		else
			grid = { i0 = i0, j0 = j0, i1 = i1, j1 = j1 }
		end
	end
	local function seat(id: string, area: string, i: number, j: number)
		local x, y = M.centre(i, j)
		local s: Seat = { id = id, area = area, i = i, j = j, x = x, y = y }
		table.insert(seats, s)
		at[id] = s
	end

	if chief then
		table.insert(areas, { key = M.CHIEF, kind = "head", i = 0, j = 0, cols = 1, rows = 1, count = 1 })
		seat(chief, M.CHIEF, 0, 0)
		cover(0, 0, 1, 1)
	end
	for t = 1, slots do
		local size = sizes[t]
		if size then
			local key = key_of(t)
			local c = (t - 1) % across + 1
			local i, j = lefts[c], depths[c]
			depths[c] = j + size.rows + M.AISLE
			local group = if t <= #groups then groups[t] else nil
			table.insert(areas, {
				key = key,
				kind = if group then "group" else "loose",
				i = i,
				j = j,
				cols = size.cols,
				rows = size.rows,
				hue = if group then group.hue else nil,
				count = #members[key],
			})
			cover(i, j, i + size.cols, j + size.rows)
			for k, id in members[key] do
				local di, dj = M.desk(k - 1)
				seat(id, key, i + di, j + dj)
			end
		end
	end

	local g: Grid = grid or { i0 = 0, j0 = 0, i1 = 1, j1 = 1 }
	g = { i0 = g.i0 - M.MARGIN, j0 = g.j0 - M.MARGIN, i1 = g.i1 + M.MARGIN, j1 = g.j1 + M.MARGIN }
	local bounds = ground_of(g)
	local cards: { [string]: Rect } = {}
	local tags: { [string]: Rect } = {}
	-- What there is to see: every desk with its card, and every part's name. A room's empty corners, and the floor around the rooms, may run past the edge.
	local content: Rect? = nil
	for _, s in seats do
		cards[s.id] = M.card_at(s.x, s.y)
		content = union(content, cards[s.id])
		content = union(content, { x = s.x - M.TILE_W * 0.42, y = s.y - M.DESK_UP, w = M.TILE_W * 0.84, h = M.DESK_UP + M.DESK_DOWN })
	end
	for _, a in areas do
		tags[a.key] = M.tag_at(a)
		content = union(content, tags[a.key])
	end
	return {
		areas = areas,
		seats = seats,
		at = at,
		grid = g,
		bounds = bounds,
		content = content or bounds,
		floor = bounds,
		ground = bounds,
		scale = 1,
		cards = cards,
		tags = tags,
		free = {},
		glass = nil,
		island = false,
	}
end

-- The island's sides: west and north are its upper left and upper right, east and south its lower right and lower left, as the floor is seen.
type Side = "w" | "n" | "e" | "s"
local SIDES: { Side } = { "w", "n", "e", "s" }
-- Which sides each part takes, by how many parts there are: the parts face each other across the chief, and a lone part takes two sides.
local TAKES: { { { Side } } } = {
	{ { "w", "e" } },
	{ { "w" }, { "e" } },
	{ { "w" }, { "n" }, { "e" } },
	{ { "w" }, { "n" }, { "e" }, { "s" } },
}
-- Which way the cards of a side's desks float.
local LEFT: { [Side]: boolean } = { w = true, s = true, n = false, e = false }

-- The tile the `k`th desk of a side takes (from 0): two to a row along the chief's square, each row further out. Upper sides fill from the end away from the top, so the floor above the glass office stays clear the longest.
local function side_desk(side: Side, k: number): (number, number)
	local r, c = k // 2, k % 2
	local near0, out0 = M.PLAZA0 - M.GAP - 1 - r, M.PLAZA1 + M.GAP + r
	if side == "w" then
		return near0, M.PLAZA0 + 1 - c
	elseif side == "n" then
		return M.PLAZA0 + 1 - c, near0
	elseif side == "e" then
		return out0, M.PLAZA0 + c
	end
	return M.PLAZA0 + c, out0
end

-- The floor a side's room takes, `depth` rows out.
local function side_room(side: Side, depth: number): (number, number, number, number)
	if side == "w" then
		return M.PLAZA0 - M.GAP - depth, M.PLAZA0, depth, 2
	elseif side == "n" then
		return M.PLAZA0, M.PLAZA0 - M.GAP - depth, 2, depth
	elseif side == "e" then
		return M.PLAZA1 + M.GAP, M.PLAZA0, depth, 2
	end
	return M.PLAZA0, M.PLAZA1 + M.GAP, 2, depth
end

-- Whether a team stands on an island: as many parts as it has sides, and no side fuller than it holds.
local function fits_island(groups: { Group }, members: { [string]: { string } }): boolean
	local slots = #groups + 1
	if slots > M.SIDES then
		return false
	end
	local most = M.ROOM_MOST * (if slots == 1 then 2 else 1)
	for _, list in members do
		if #list > most then
			return false
		end
	end
	return true
end

-- The island, or none when its cards can't all float clear of every desk and of each other.
local function island(groups: { Group }, members: { [string]: { string } }, chief: string?): Plan?
	local S = M.FLOOR
	local slots = #groups + 1
	local takes = TAKES[slots]
	local function key_of(t: number): string
		return if t <= #groups then groups[t].id else M.LOOSE
	end
	-- Each side's desks, and how many rows out its room reaches: one at least, so the island keeps its shape.
	local on: { [Side]: { { id: string, key: string } } } = { w = {}, n = {}, e = {}, s = {} }
	local desks: { [string]: { side: Side, k: number } } = {}
	for t = 1, slots do
		local key = key_of(t)
		local sides = takes[t]
		for k, id in members[key] do
			local side = sides[(k - 1) % #sides + 1]
			local list = on[side]
			desks[id] = { side = side, k = #list }
			table.insert(list, { id = id, key = key })
		end
	end
	local depth: { [Side]: number } = {}
	for _, side in SIDES do
		depth[side] = math.max(1, math.ceil(#on[side] / 2))
	end

	local areas: { Area } = {}
	local seats: { Seat } = {}
	local at: { [string]: Seat } = {}
	local function seat(id: string, area: string, i: number, j: number)
		local x, y = M.centre(i, j)
		local s: Seat = { id = id, area = area, i = i, j = j, x = x * S, y = y * S }
		table.insert(seats, s)
		at[id] = s
	end
	if chief then
		table.insert(areas, { key = M.CHIEF, kind = "head", i = M.PLAZA0, j = M.PLAZA0, cols = M.PLAZA1 - M.PLAZA0, rows = M.PLAZA1 - M.PLAZA0, count = 1 })
		seat(chief, M.CHIEF, 0, 0)
	end
	for t = 1, slots do
		local key = key_of(t)
		local list = members[key]
		if key ~= M.LOOSE or #list > 0 then
			local sides = takes[t]
			local i, j, cols, rows = side_room(sides[1], depth[sides[1]])
			local also = nil
			if sides[2] and #on[sides[2]] > 0 then
				local ai, aj, ac, ar = side_room(sides[2], depth[sides[2]])
				also = { i = ai, j = aj, cols = ac, rows = ar }
			end
			local group = if t <= #groups then groups[t] else nil
			table.insert(areas, {
				key = key,
				kind = if group then "group" else "loose",
				i = i,
				j = j,
				cols = cols,
				rows = rows,
				hue = if group then group.hue else nil,
				count = #list,
				also = also,
			})
			for _, id in list do
				local d = desks[id]
				local di, dj = side_desk(d.side, d.k)
				seat(id, key, di, dj)
			end
		end
	end

	-- What no one sits at is furnished: an empty side, the four corners between the sides, and the middle when there is no chief.
	local free: { Free } = {}
	for _, side in SIDES do
		if #on[side] == 0 then
			local i, j, cols, rows = side_room(side, 1)
			table.insert(free, { kind = "side", at = side, i = i, j = j, cols = cols, rows = rows })
		end
	end
	local wi, ni = M.PLAZA0 - M.GAP - depth.w, M.PLAZA0 - M.GAP - depth.n
	local ei, si = M.PLAZA1 + M.GAP, M.PLAZA1 + M.GAP
	table.insert(free, { kind = "corner", at = "top", i = wi, j = ni, cols = depth.w, rows = depth.n })
	table.insert(free, { kind = "corner", at = "right", i = ei, j = ni, cols = depth.e, rows = depth.n })
	table.insert(free, { kind = "corner", at = "bottom", i = ei, j = si, cols = depth.e, rows = depth.s })
	table.insert(free, { kind = "corner", at = "left", i = wi, j = si, cols = depth.w, rows = depth.s })
	if not chief then
		table.insert(free, { kind = "middle", at = "middle", i = M.PLAZA0, j = M.PLAZA0, cols = M.PLAZA1 - M.PLAZA0, rows = M.PLAZA1 - M.PLAZA0 })
	end

	local g: Grid = {
		i0 = wi - M.RIM,
		j0 = ni - M.RIM,
		i1 = ei + depth.e + M.RIM,
		j1 = si + depth.s + M.RIM,
	}
	local ground = ground_of(g)
	local floor: Rect = { x = ground.x * S, y = ground.y * S, w = ground.w * S, h = ground.h * S }

	-- What must stay in sight: every workplace, and the glass office.
	local keep: { Rect } = {}
	for _, s in seats do
		table.insert(keep, M.workplace(s.x, s.y, S))
	end
	local cards: { [string]: Rect } = {}
	local tags: { [string]: Rect } = {}
	local placed: { Rect } = {}
	local top = -math.huge
	if chief then
		local g0, g1 = -M.GLASS, 1 + M.GLASS
		local lx = M.corner(g0, g1)
		local rx = M.corner(g1, g0)
		local _, ty = M.corner(g0, g0)
		local _, by = M.corner(g1, g1)
		local glass: Rect = { x = lx * S, y = (ty - M.WALL) * S, w = (rx - lx) * S, h = (by - ty + M.WALL) * S }
		table.insert(keep, glass)
		-- The chief's card floats over its office, as low as leaves every desk in sight; its name over it.
		local s = at[chief]
		local card: Rect = { x = s.x - M.CARD_W / 2, y = glass.y - M.CLEAR - M.CARD_H, w = M.CARD_W, h = M.CARD_H }
		local function clear(): boolean
			for _, k in keep do
				if meet(card, k, 0) then
					return false
				end
			end
			return true
		end
		for _ = 1, 80 do
			if clear() then
				break
			end
			card.y -= 4
		end
		if not clear() then
			return nil
		end
		cards[chief] = card
		tags[M.CHIEF] = { x = card.x, y = card.y - M.TAG_H - M.STACK, w = M.CARD_W, h = M.TAG_H }
		top = card.y
		table.insert(placed, union(card, tags[M.CHIEF]))
	end

	-- Each part's cards float in a column beside its desks, on its side of the floor, its name over the first: as close as leaves every desk and every other column clear, and lower than the chief's.
	for t = 1, slots do
		local key = key_of(t)
		local named = false
		for _, side in takes[t] do
			local ids: { string } = {}
			for _, d in on[side] do
				table.insert(ids, d.id)
			end
			-- Top to bottom as their desks stand, so no two threads cross.
			table.sort(ids, function(x: string, y: string): boolean
				local a, b = at[x], at[y]
				if a.y ~= b.y then
					return a.y < b.y
				end
				return a.x < b.x
			end)
			if #ids > 0 then
				local head = if named then 0 else M.TAG_H + M.STACK
				named = true
				local w, h = M.CARD_W, head + #ids * M.CARD_H + (#ids - 1) * M.STACK
				local near: Rect? = nil
				for _, id in ids do
					local s = at[id]
					near = union(near, M.workplace(s.x, s.y, S))
				end
				local a = near :: Rect
				local mid = a.y + a.h / 2
				local best: Rect? = nil
				local best_cost, best_hit = math.huge, math.huge
				-- Its own side first; the other side only when its own has no room left.
				for _, left in { LEFT[side], not LEFT[side] } do
					local away = if left == LEFT[side] then 0 else 400
					for dx = 0, 300, 12 do
						if best_hit == 0 and away + dx > best_cost then
							-- Nothing further out can be nearer than the clear place found.
							break
						end
						for n = 0, 70 do
							local dy = (if n % 2 == 0 then 1 else -1) * (n + 1) // 2 * 8
							local block: Rect = {
								x = if left then a.x - M.CLEAR - dx - w else a.x + a.w + M.CLEAR + dx,
								y = mid - h / 2 + dy,
								w = w,
								h = h,
							}
							local hit = 0
							if block.y <= top then
								hit += 1e6
							end
							for _, k in keep do
								hit += overlap(block, k)
							end
							for _, p in placed do
								if meet(block, p, M.CLEAR) then
									hit += 1e3 + overlap(block, p)
								end
							end
							local cost = away + dx + math.abs(dy) * 0.7
							if hit < best_hit or (hit == best_hit and cost < best_cost) then
								best, best_cost, best_hit = block, cost, hit
							end
						end
					end
				end
				if best_hit > 0 then
					-- No column for this part floats clear of every desk and every other card: the island can't hold this team.
					return nil
				end
				local block = best :: Rect
				table.insert(placed, block)
				if head > 0 then
					tags[key] = { x = block.x, y = block.y, w = M.CARD_W, h = M.TAG_H }
				end
				for n, id in ids do
					cards[id] = { x = block.x, y = block.y + head + (n - 1) * (M.CARD_H + M.STACK), w = M.CARD_W, h = M.CARD_H }
				end
			end
		end
	end
	-- A part with no one in it yet shows its name on its floor, or as near it as no card is.
	for _, a in areas do
		if not tags[a.key] then
			local x, y = M.centre(a.i + a.cols / 2 - 0.5, a.j + a.rows / 2 - 0.5)
			local found: Rect? = nil
			for n = 0, 60 do
				local dy = (if n % 2 == 0 then 1 else -1) * (n + 1) // 2 * 8
				local tag: Rect = { x = x * S - M.CARD_W / 2, y = y * S - M.TAG_H / 2 + dy, w = M.CARD_W, h = M.TAG_H }
				local clear = tag.y > top
				for _, p in placed do
					clear = clear and not meet(tag, p, M.STACK)
				end
				if clear then
					found = tag
					break
				end
			end
			if not found then
				return nil
			end
			tags[a.key] = found :: Rect
			table.insert(placed, found :: Rect)
		end
	end

	local bounds: Rect = floor
	for _, r in cards do
		bounds = union(bounds, r)
	end
	for _, r in tags do
		bounds = union(bounds, r)
	end
	return {
		areas = areas,
		seats = seats,
		at = at,
		grid = g,
		bounds = bounds,
		content = bounds,
		floor = floor,
		ground = ground,
		scale = S,
		cards = cards,
		tags = tags,
		free = free,
		glass = if chief then M.GLASS else nil,
		island = true,
	}
end

-- Everyone's place. A small team stands on an island around its chief; a larger one, or one whose cards the island can't float clear of each other and of every desk, on the open floor. Within either, a desk comes from how many of its part came before, so a newcomer or a leaver moves only who must make room, and the chief being named or an agent joining no group moves no one.
function M.arrange(groups: { Group }, people: { Person }): Plan
	local members, chief = sort(groups, people)
	local made = if fits_island(groups, members) then island(groups, members, chief) else nil
	return made or open_floor(groups, members, chief)
end

-- The camera: a point of the floor shows at `x + scale * its x`, `y + scale * its y` in the view. `fitted` says it is following everything there is to see, as it does until the person moves it.
export type View = { x: number, y: number, scale: number, fitted: boolean }

M.ZOOM_MIN, M.ZOOM_MAX = 0.5, 2
-- Everything shown is never drawn larger than this, so two desks don't fill a window.
M.FIT_MAX = 1.25
M.PAD = 28
-- How much of the floor stays in view however far it is moved.
M.KEEP = 120
-- The largest floor, in square points as shown, the stage magnifies: past it a zoom would paint more than it shows.
M.BUDGET = 7_000_000
M.STEPS = { 0.25, 0.33, 0.5, 0.67, 0.8, 1, 1.25, 1.5, 2 }

function M.fit_zoom(b: Rect, vw: number, vh: number): number
	if b.w <= 0 or b.h <= 0 or vw <= 0 or vh <= 0 then
		return 1
	end
	local z = math.min((vw - 2 * M.PAD) / b.w, (vh - 2 * M.PAD) / b.h)
	return math.clamp(z, 0.05, M.FIT_MAX)
end

-- The least and the most the floor zooms: out as far as it takes to show all of it, in as far as its size lets it be drawn.
function M.limits(b: Rect, vw: number, vh: number): (number, number)
	local fit = M.fit_zoom(b, vw, vh)
	local most = math.clamp(math.sqrt(M.BUDGET / math.max(1, b.w * b.h)), 1, M.ZOOM_MAX)
	return math.min(M.ZOOM_MIN, fit), math.max(most, fit)
end

function M.fit(b: Rect, vw: number, vh: number): View
	local z = M.fit_zoom(b, vw, vh)
	return { x = (vw - b.w * z) / 2 - b.x * z, y = (vh - b.h * z) / 2 - b.y * z, scale = z, fitted = true }
end

local function hold(at: number, origin: number, extent: number, span: number): number
	local keep = math.min(M.KEEP, extent, span)
	local lo, hi = keep - extent - origin, span - keep - origin
	return math.clamp(at, math.min(lo, hi), math.max(lo, hi))
end

-- The view kept within its zoom and with some of the floor in sight.
function M.clamp(v: View, b: Rect, vw: number, vh: number): View
	local lo, hi = M.limits(b, vw, vh)
	local z = math.clamp(v.scale, lo, hi)
	return {
		x = hold(v.x, b.x * z, b.w * z, vw),
		y = hold(v.y, b.y * z, b.h * z, vh),
		scale = z,
		fitted = v.fitted,
	}
end

-- Zooms by `factor` about a point of the view, which keeps what is under it.
function M.zoom_at(v: View, factor: number, px: number, py: number, b: Rect, vw: number, vh: number): View
	local lo, hi = M.limits(b, vw, vh)
	local z = math.clamp(v.scale * factor, lo, hi)
	local k = z / v.scale
	return M.clamp({ x = px - (px - v.x) * k, y = py - (py - v.y) * k, scale = z, fitted = false }, b, vw, vh)
end

function M.pan(v: View, dx: number, dy: number, b: Rect, vw: number, vh: number): View
	return M.clamp({ x = v.x + dx, y = v.y + dy, scale = v.scale, fitted = false }, b, vw, vh)
end

-- The zoom a step in (`dir` above 0) or out from `zoom`, within `lo` and `hi`.
function M.step(zoom: number, dir: number, lo: number, hi: number): number
	local to = zoom
	if dir > 0 then
		to = hi
		for _, s in M.STEPS do
			if s > zoom + 0.001 then
				to = s
				break
			end
		end
	else
		to = lo
		for n = #M.STEPS, 1, -1 do
			if M.STEPS[n] < zoom - 0.001 then
				to = M.STEPS[n]
				break
			end
		end
	end
	return math.clamp(to, lo, hi)
end

-- The view moved the least that brings a part of the floor into it, as focus arriving on a desk out of sight does.
function M.reveal(v: View, r: Rect, b: Rect, vw: number, vh: number): View
	local function axis(at: number, from: number, extent: number, span: number): number
		local pad = math.min(M.PAD / 2, math.max(0, (span - extent) / 2))
		local lo, hi = at + from, at + from + extent
		if lo < pad then
			return at + pad - lo
		elseif hi > span - pad then
			return at - (hi - (span - pad))
		end
		return at
	end
	local x = axis(v.x, r.x * v.scale, r.w * v.scale, vw)
	local y = axis(v.y, r.y * v.scale, r.h * v.scale, vh)
	if x == v.x and y == v.y then
		return v
	end
	return M.clamp({ x = x, y = y, scale = v.scale, fitted = false }, b, vw, vh)
end

-- A look at who is doing what: every chat of an agent in use, by its id. `by` is the agent that handed it over, none when the person did; `state` what the stage shows a change of.
export type Chat = { agent: string, by: string?, task: boolean, state: "needs" | "done" | "other", created: number? }
export type Look = { chats: { [string]: Chat } }
export type News = { kind: "handoff" | "needs" | "done", to: string, from: string?, chat: string }

-- How old a task may be and still be news when it first shows: a list that arrives late brings no flight for last week's work.
M.FRESH = 600
-- The most that shows at once: a burst is a few marks, not a swarm.
M.MOST = 6

-- What is new in `after`: a task handed to an agent, an agent that now needs the person, and one that finished. Nothing without a look before (the first load), nothing for a task older than `FRESH` seconds at `now`, and an agent says each thing once however many of its chats changed.
function M.news(before: Look?, after: Look?, now: number?): { News }
	local out: { News } = {}
	if not before or not after then
		return out
	end
	local ids: { string } = {}
	for id in after.chats do
		table.insert(ids, id)
	end
	table.sort(ids)
	local said: { [string]: boolean } = {}
	local function say(kind: "needs" | "done", chat: string, agent: string)
		local key = `{kind}:{agent}`
		if not said[key] then
			said[key] = true
			table.insert(out, { kind = kind, to = agent, chat = chat })
		end
	end
	for _, id in ids do
		local c = after.chats[id]
		local was = before.chats[id]
		if not was then
			local fresh = now == nil or c.created == nil or c.created >= now - M.FRESH
			if c.task and fresh then
				table.insert(out, { kind = "handoff", to = c.agent, from = if c.by ~= c.agent then c.by else nil, chat = id })
			end
			if c.state == "needs" and fresh then
				say("needs", id, c.agent)
			end
		elseif c.state ~= was.state and c.state ~= "other" then
			say(c.state :: any, id, c.agent)
		end
	end
	return out
end

export type Point = { x: number, y: number }

-- Where a task the person handed over comes in from: the front of the floor, below the desk it goes to.
function M.entry(b: Rect, to: Point): Point
	return { x = to.x, y = math.max(b.y + b.h, to.y + 160) }
end

-- The path a mark flies, as SVG path data: an arc lifted over the desks between.
function M.arc(from: Point, to: Point): string
	local dx, dy = to.x - from.x, to.y - from.y
	local lift = math.min(140, 24 + math.sqrt(dx * dx + dy * dy) * 0.22)
	local cx, cy = (from.x + to.x) / 2, math.min(from.y, to.y) - lift
	return string.format("M%.1f %.1f Q%.1f %.1f %.1f %.1f", from.x, from.y, cx, cy, to.x, to.y)
end

-- How long a flight of that length takes, in milliseconds: a short one isn't a flick and a long one isn't a wait.
function M.flight_ms(from: Point, to: Point): number
	local dx, dy = to.x - from.x, to.y - from.y
	return math.clamp(360 + math.sqrt(dx * dx + dy * dy) * 0.6, 450, 900)
end

return M
