-- Where everyone sits in the office, and where its pictures go. The office is one fixed stage, 1060 by 1000-less-184 points (1060 x 816), seen from above at a 2:1 slant: a floor of grid cells, the chief's glass office in the middle and a ring of nine places around it. Each group of agents is a pod on that ring; those in no group sit in the pod for the team. A pod holds four desks, a group with more takes a second pod, and an office too big for the ring (more than nine pods or 28 agents) is shown as a grid of cards instead. The stage's geometry is ported from dontbemichael's studio (MIT, see THIRD_PARTY_NOTICES.md).

local M = {}

-- One grid unit, half a cell's width, in stage points; the stage's size; where grid (0, 0), the chief's office, falls on it.
M.S = 50
M.W, M.H = 1060, 816
M.CX, M.CY = 545, 425

-- A grid point at height `z` on the stage.
function M.P(gx: number, gy: number, z: number?): (number, number)
	return M.CX + (gx - gy) * M.S, M.CY + (gx + gy) * M.S / 2 - (z or 0)
end

-- A point of the stage back on the floor's grid.
function M.G(x: number, y: number): (number, number)
	local u = (x - M.CX) / M.S
	local v = (y - M.CY) / (M.S / 2)
	return (u + v) / 2, (v - u) / 2
end

export type Rect = { x: number, y: number, w: number, h: number }
export type Group = { id: string, name: string?, hue: string? }
export type Person = { id: string, group: string?, chief: boolean? }

-- A place on the ring: the middle of its pod on the stage, whether its card floats above or below it, how far across, and how far from the pod.
export type Slot = { x: number, y: number, mode: "above" | "below", dx: number, gap: number }

M.SLOTS = {
	{ x = 400, y = 335, mode = "above", dx = -34, gap = 100 }, -- left, near
	{ x = 490, y = 245, mode = "above", dx = -30, gap = 88 }, -- back left
	{ x = 660, y = 270, mode = "above", dx = 84, gap = 92 }, -- back
	{ x = 765, y = 335, mode = "above", dx = 66, gap = 74 }, -- back right
	{ x = 900, y = 460, mode = "below", dx = -10, gap = 42 }, -- right
	{ x = 730, y = 540, mode = "below", dx = 24, gap = 42 }, -- front right
	{ x = 270, y = 385, mode = "above", dx = -30, gap = 80 }, -- far left
	{ x = 470, y = 590, mode = "below", dx = -70, gap = 42 }, -- front left
	{ x = 615, y = 615, mode = "above", dx = -40, gap = 60 }, -- front, its card toward the chief: the team's
} :: { Slot }

-- The order groups take the ring in, the first group first; the last place is the team's.
-- Spread so that a few groups already sit around the chief, not all along the back.
local FILL = { 1, 4, 6, 8, 3, 5, 2, 7, 9 }
M.TEAM_SLOT = 9
M.MOST_PODS = #M.SLOTS
M.MOST_PEOPLE = 28
M.PER_POD = 4
-- Those in no group, or in a group the office doesn't have.
M.LOOSE = "::none"

export type Pod = {
	key: string,
	-- The group it is part of; none for the team.
	group: string?,
	-- Which of its group's pods it is, from 1.
	part: number,
	members: { string },
	slot: Slot,
	slot_i: number,
	gx: number,
	gy: number,
}
export type Plan = {
	pods: { Pod },
	-- Too many for the ring: the office is a grid of cards.
	compact: boolean,
	-- Everyone but the chief, by group in the office's order, the team last.
	groups: { { key: string, group: string?, members: { string } } },
	chief: string?,
	-- Where each agent sits: its pod's place in `pods` and its desk in the pod.
	at: { [string]: { pod: number, desk: number } },
}

function M.arrange(groups: { Group }, people: { Person }): Plan
	local known: { [string]: boolean } = {}
	for _, g in groups do
		known[g.id] = true
	end
	local chief: string? = nil
	local by: { [string]: { string } } = {}
	for _, p in people do
		if p.chief and chief == nil then
			chief = p.id
		else
			local key = if p.group and known[p.group] then p.group else M.LOOSE
			by[key] = by[key] or {}
			table.insert(by[key], p.id)
		end
	end
	local list: { { key: string, group: string?, members: { string } } } = {}
	local team = 0
	for _, g in groups do
		if by[g.id] then
			table.insert(list, { key = g.id, group = g.id, members = by[g.id] })
			team += #by[g.id]
		end
	end
	if by[M.LOOSE] then
		table.insert(list, { key = M.LOOSE, members = by[M.LOOSE] })
		team += #by[M.LOOSE]
	end
	-- Four to a pod.
	local units: { { key: string, group: string?, part: number, members: { string } } } = {}
	for _, g in list do
		local part = 0
		for i = 1, #g.members, M.PER_POD do
			part += 1
			local some: { string } = {}
			for k = i, math.min(i + M.PER_POD - 1, #g.members) do
				table.insert(some, g.members[k])
			end
			table.insert(units, { key = g.key, group = g.group, part = part, members = some })
		end
	end
	local plan: Plan = { pods = {}, compact = #units > M.MOST_PODS or team > M.MOST_PEOPLE, groups = list, chief = chief, at = {} }
	if plan.compact then
		return plan
	end
	-- The team keeps its own place in front while it is free; every group takes the next place in the ring's order.
	local taken: { [number]: boolean } = {}
	local placed: { [number]: number } = {}
	for n, u in units do
		if u.key == M.LOOSE and u.part == 1 then
			placed[n] = M.TEAM_SLOT
			taken[M.TEAM_SLOT] = true
		end
	end
	for n, u in units do
		if not placed[n] then
			for _, i in FILL do
				if not taken[i] and (i ~= M.TEAM_SLOT or not by[M.LOOSE] or u.key == M.LOOSE or #units >= M.MOST_PODS) then
					placed[n] = i
					taken[i] = true
					break
				end
			end
		end
	end
	for n, u in units do
		local i = placed[n] :: number
		local slot = M.SLOTS[i]
		local gx, gy = M.G(slot.x, slot.y)
		table.insert(plan.pods, { key = u.key, group = u.group, part = u.part, members = u.members, slot = slot, slot_i = i, gx = gx, gy = gy })
		for d, id in u.members do
			plan.at[id] = { pod = #plan.pods, desk = d }
		end
	end
	return plan
end

-- Where the desks of a pod of one to four stand, from its middle, and how big.
export type Spot = { dx: number, dy: number, sc: number }
function M.desk_spots(n: number): { Spot }
	if n <= 1 then
		return { { dx = 0, dy = 0, sc = 1 } }
	elseif n == 2 then
		return { { dx = -0.48, dy = 0, sc = 0.9 }, { dx = 0.48, dy = 0, sc = 0.9 } }
	end
	local out = { { dx = -0.48, dy = -0.5, sc = 0.9 }, { dx = 0.48, dy = -0.5, sc = 0.9 } }
	if n == 3 then
		table.insert(out, { dx = 0, dy = 0.62, sc = 0.9 })
	else
		table.insert(out, { dx = -0.48, dy = 0.62, sc = 0.9 })
		table.insert(out, { dx = 0.48, dy = 0.62, sc = 0.9 })
	end
	return out
end

-- How far past its desk a chair's back reaches, and where the front row of a pod of three or four sits.
M.CHAIR_END = 0.53
M.FRONT_ROW = 0.62

-- A group's plate on its pod: its name in capitals where its letters allow, and how wide that is.
function M.plate_size(label: string): (string, number, boolean)
	local latin = string.match(label, "^[%w%s%p]*$") ~= nil
	local word = if latin then string.upper(label) else label
	return word, math.floor(10 + utf8.len(word) :: number * 4.6 + 0.5), latin
end

-- A pod's pad: half its width and depth in grid units, how much it reaches forward for its plate, and where the plate lies.
export type Pad = { hw: number, hd: number, front: number, plate: number, word: string?, plate_w: number }
function M.pad(n: number, label: string?): Pad
	local word, w = nil :: string?, 0
	if label and label ~= "" then
		local plate_word, plate_w = M.plate_size(label)
		word, w = plate_word, plate_w
	end
	local hw = math.max(if n == 1 then 0.65 else 1.0, if word then w / (2 * M.S) + 0.06 else 0)
	local hd = if n <= 2 then 0.65 else 1.2
	local plate = (if n <= 2 then M.CHAIR_END else M.FRONT_ROW + M.CHAIR_END) + 0.1
	local front = if word then math.max(0, plate + 0.12 - hd) else 0
	return { hw = hw, hd = hd, front = front, plate = plate, word = word, plate_w = w }
end

-- The cards that float over the pods.
M.CARD_W, M.CARD_W_WIDE = 186, 200
-- A card with one row: 11 over it, the row of 56 (picture and name, its task, its bar), 8 under it; 66 from the card's top to the end of its first bar, as the reference has it. Each row more adds its dashed rule and the row: 78 from bar to bar.
M.CARD_PT, M.CARD_PB = 11, 8
M.CARD_H, M.CARD_ROW_H = 75, 78
-- The one flat line those at rest share on a card where others work: its rule, then their faces and how many.
M.REST_H = 44
-- How far a card's group tab reaches over its top.
M.TAB = 9
M.CHIP_H = 28
-- From a pod's place up to the foot of its chip: just over its screens.
M.CHIP_LIFT = 80
-- A card rolled out of its chip starts this far over the chip's foot, so its tab lands where the chip was.
M.ROLL_TOP = 14
-- The room kept over the highest card above a pod.
M.CARD_ROOM = 18

-- A card's size with `members` rows, `rest` of them folded into the one line those at rest share.
function M.card_size(members: number, rest: number?): (number, number)
	-- Every card is as wide as the reference's wider one, so a name has the room before its pill gives way.
	local r = rest or 0
	local full = math.max(1, members - r)
	return M.CARD_W_WIDE, M.CARD_H + M.CARD_ROW_H * (full - 1) + (if r > 0 then M.REST_H else 0)
end

-- Where a pod's card goes on the stage, its top left, and the dashed stem from it down to the pod; `tall`, how tall the card is, in place of one with a full row each.
export type CardRect = { left: number, top: number, w: number, h: number, stem: { x: number, y1: number, y2: number } }
function M.card_rect(slot: Slot, members: number, tall: number?): CardRect
	local w, full = M.card_size(members)
	local h = tall or full
	local left = slot.x + slot.dx - w / 2
	local top = if slot.mode == "above" then slot.y - slot.gap - h else slot.y + slot.gap
	local sx = math.min(math.max(slot.x, left + 16), left + w - 16)
	local stem = if slot.mode == "above" then { x = sx, y1 = top + h, y2 = slot.y - 76 } else { x = sx, y1 = top, y2 = slot.y + 36 }
	return { left = left, top = top, w = w, h = h, stem = stem }
end

-- How the stage fits a box `w` by `h`: its scale and its corner. It is as large as the width and the height less the bar allow, never past 125%, centred across; and no card above its pod rises past the top.
export type Fit = { k: number, x: number, y: number }
-- The cards lifted over their pods, as tall as `talls` says by the pod's place in the plan: none where it is 0, a full row each where it says nothing.
local function lifted_cards(plan: Plan?, talls: { [number]: number }?): { CardRect }
	local out: { CardRect } = {}
	for i, pod in if plan then plan.pods else {} do
		local tall = if talls then talls[i] else nil
		if pod.slot.mode == "above" and tall ~= 0 then
			table.insert(out, M.card_rect(pod.slot, #pod.members, tall))
		end
	end
	return out
end
function M.fit(w: number, h: number, plan: Plan?, foot: number?, talls: { [number]: number }?): Fit
	-- With the height of what floats along the stage's foot, the stage keeps clear of it: nothing of it, no card either, goes under the bar.
	if foot then
		return M.fit_over(w, h, plan, foot, talls)
	end
	local fw = math.max(200, w)
	local k = math.min(fw / M.W, (h - 40) / M.H, 1.25)
	local lifted = lifted_cards(plan, talls)
	for _, r in lifted do
		local room = M.H - r.top - r.h
		if room > 0 then
			k = math.min(k, (h - 40 - M.CARD_ROOM - r.h) / room)
		end
	end
	k = math.max(k, 0.2)
	local y = math.max(0, (h - 70 - M.H * k) / 2)
	for _, r in lifted do
		y = math.max(y, M.CARD_ROOM + r.h - (r.top + r.h) * k)
	end
	return { k = k, x = (fw - M.W * k) / 2, y = y }
end

-- The stage over the room above a foot `foot` tall: as large as fits there, the cards lifted over pods included, and centred in it.
-- How wide the chief's speech bubble grows at most.
M.BUBBLE_W = 240

function M.fit_over(w: number, h: number, plan: Plan?, foot: number, talls: { [number]: number }?): Fit
	local fw = math.max(200, w)
	local room = math.max(1, h - foot)
	local k = math.min(fw / M.W, room / M.H, 1.25)
	local lifted = lifted_cards(plan, talls)
	for _, r in lifted do
		local under = M.H - r.top - r.h
		if under > 0 then
			k = math.min(k, (room - M.CARD_ROOM - r.h) / under)
		end
	end
	k = math.max(k, 0.2)
	local y = math.max(0, (room - M.H * k) / 2)
	for _, r in lifted do
		y = math.max(y, M.CARD_ROOM + r.h - (r.top + r.h) * k)
	end
	return { k = k, x = (fw - M.W * k) / 2, y = y }
end

-- The chief's name on the plate by the door of the glass office: cut to fit the glass.
function M.plate_name(name: string): string
	if utf8.len(name) :: number <= 12 then
		return name
	end
	local cut = utf8.offset(name, 12) :: number
	return string.sub(name, 1, cut - 1) .. "…"
end
function M.plate_width(name: string): number
	return math.floor(16 + (utf8.len(M.plate_name(name)) :: number) * 4.7 + 0.5)
end
-- Where the plate sits (grid x, y and height): on the front glass, right of the door, ending before the corner.
function M.plate_at(name: string): (number, number, number)
	return math.min(0.6, 0.97 - M.plate_width(name) / 100), 1.06, 44
end
-- The plate's box on the stage: drawn in the glass's plane, so taller than the plate.
function M.plate_box(name: string): Rect
	local x, y = M.P(M.plate_at(name))
	local w = M.plate_width(name)
	return { x = x - w / 2, y = y - 6 - w / 4, w = w, h = 12 + w / 2 }
end

-- Plants and the water cooler, on floor clear of every place on the ring and of the chief's office.
export type Decor = { kind: "plant" | "cooler", gx: number, gy: number }
M.DECOR = {
	{ kind = "cooler", gx = 4.45, gy = -4.45 },
	{ kind = "plant", gx = 2.1, gy = -1.9 },
	{ kind = "plant", gx = -1.95, gy = 2.15 },
	{ kind = "plant", gx = -4.55, gy = -4.55 },
} :: { Decor }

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

-- Where a task the person handed over comes in from: the front of the stage, below the desk it goes to.
function M.entry(to: Point): Point
	return { x = to.x, y = math.max(M.H - 40, to.y + 160) }
end

-- The path an envelope flies, as SVG path data: an arc lifted over the desks between.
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

-- Where the chief's work leaves from: above the desk in the glass office.
function M.hub_top(): Point
	local x, y = M.P(0, -0.2, 100)
	return { x = x, y = y }
end

-- Where a desk's envelope lands: just over its screens.
function M.desk_top(plan: Plan, id: string): Point?
	if id == plan.chief then
		return M.hub_top()
	end
	local at = plan.at[id]
	if not at then
		return nil
	end
	local pod = plan.pods[at.pod]
	local sp = M.desk_spots(#pod.members)[at.desk]
	local x, y = M.P(pod.gx + sp.dx, pod.gy + sp.dy, 66)
	return { x = x, y = y }
end

-- A point `z` over a desk; the chief's in the middle of the glass office.
function M.desk_at(plan: Plan, id: string, z: number): Point?
	if id == plan.chief then
		local x, y = M.P(0, -0.2, z)
		return { x = x, y = y }
	end
	local at = plan.at[id]
	if not at then
		return nil
	end
	local pod = plan.pods[at.pod]
	local sp = M.desk_spots(#pod.members)[at.desk]
	local x, y = M.P(pod.gx + sp.dx, pod.gy + sp.dy, z)
	return { x = x, y = y }
end
-- Where a desk stands on the floor, for the light under it.
function M.desk_floor(plan: Plan, id: string): Point?
	return M.desk_at(plan, id, 0)
end
-- Where the arc between two at work together meets a desk: over the desk, under its screens' tops, so the cards over the pods leave it in sight. Two of one pod are joined lower, over the floor between their desks.
M.LINK_Z = 40
M.FLOOR_Z = 4
-- Whether two sit at the same pod.
function M.same_pod(plan: Plan, a: string, b: string): boolean
	local x, y = plan.at[a], plan.at[b]
	return x ~= nil and y ~= nil and x.pod == y.pod
end

-- Where the chief's light leaves from, over its desk, and the floor of the pod it lands on, after dontbemichael's beam.
function M.beam_from(): Point
	local x, y = M.P(0, -0.2, 70)
	return { x = x, y = y }
end
function M.pod_floor(plan: Plan, id: string): Point?
	local at = plan.at[id]
	if not at then
		return nil
	end
	local pod = plan.pods[at.pod]
	local x, y = M.P(pod.gx, pod.gy, 2)
	return { x = x, y = y }
end

-- The arc between two desks at work together: lifted over the floor between them, as a quadratic from `a` to `b` through its control `c`; `mid` is its highest point, where the count sits.
export type Hop = { a: Point, b: Point, c: Point, mid: Point }
-- `flat`: a straight line instead, for two desks of one pod, across the floor between them.
function M.hop(a: Point, b: Point, flat: boolean?): Hop
	local dx, dy = b.x - a.x, b.y - a.y
	local lift = if flat then 0 else math.min(70, 22 + math.sqrt(dx * dx + dy * dy) * 0.1)
	local c = { x = (a.x + b.x) / 2, y = math.min(a.y, b.y) - lift }
	-- A quadratic's point at its middle: a quarter of each end and half its control.
	local mid = { x = (a.x + 2 * c.x + b.x) / 4, y = (a.y + 2 * c.y + b.y) / 4 }
	return { a = a, b = b, c = c, mid = mid }
end

return M
