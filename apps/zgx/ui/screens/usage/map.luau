-- The activity map: a day, one row per agent (or provider, for work no agent did), one square per half hour, shaded by how much of it was at work, with the numbers beside each row and under the map for the square pointed at. The current half hour fills as it goes. Arrows move between squares, Home and End to a row's ends, Escape lets go. Over a week or a month, the rhythm under it: weekday by hour.

local ds = require("@ds")
local locale = require("@ds/locale")
local roster = require("@account/roster")
local model = require("@app/screens/usage/model")
local parts = require("@app/screens/usage/parts")

local M = {}

local HALF = 1800
local CELLS = 48
local GAP = 2
local LABEL_W = 152
local RIGHT_W = 128
local ROW_H = 24
local SHADES = { 0.28, 0.5, 0.74, 1 }

-- How much of a half hour (or of the most of any) was at work, as one of four shades, or none.
local function shade(fraction: number): number
	if fraction <= 0 then
		return 0
	end
	return if fraction < 0.25 then 1 elseif fraction < 0.5 then 2 elseif fraction < 0.75 then 3 else 4
end

-- A square's side for the room there is: between 6 and 18 points.
local function side_for(width: number, label: number, right: number, n: number): number
	if width <= 0 then
		return 12
	end
	-- The frame's padding and border (2 × 16 + 2), and the row's three gaps (3 × 12).
	local room = width - label - right - 34 - 3 * 12 - (n - 1) * GAP
	return math.clamp(math.floor(room / n), 6, 18)
end

-- The map's columns for the room there is: the names' width, the squares' side and the totals' width. Where the squares would not fit between the names and the totals, both go over each row (0 and 0) and the squares take the whole width.
local function fit(width: number): (number, number, number)
	local side = side_for(width, LABEL_W, RIGHT_W, CELLS)
	if width <= 0 or width - LABEL_W - RIGHT_W - 34 - 3 * 12 >= CELLS * side + (CELLS - 1) * GAP then
		return LABEL_W, side, RIGHT_W
	end
	local room = width - 34 - (CELLS - 1) * GAP
	return 0, math.clamp(math.floor(room / CELLS), 4, 18), 0
end

local function square(level: number, size: number, extra: { [any]: any }?, elapsed: (() -> number)?, active_ms: number?): Node
	local p: { [any]: any } = {
		w = size,
		h = size,
		shrink = 0,
		relative = true,
		rounded = "$radius.sm",
		bg = "$wavex.secondary.bg",
	}
	if level > 0 then
		table.insert(p, ui.div {
			absolute = true,
			left = 0,
			top = 0,
			bottom = 0,
			w = if elapsed then function()
				return `{math.clamp(math.floor(elapsed() / HALF * 100 + 0.5), 8, 100)}%`
			end else "100%",
			rounded = "$radius.sm",
			bg = "$accent",
			opacity = if elapsed and active_ms then function()
				return SHADES[shade(active_ms / math.max(1, elapsed()) / 1000)] or 0
			end else SHADES[level],
		})
	end
	for k, v in extra or {} do
		p[k] = v
	end
	return ui.div(p)
end

-- A lane's face: the agent's picture, or the provider's mark.
local function face(lane: any): Node
	if lane.kind == "agent" and lane.agent and roster.agent(lane.agent) then
		local parts_agents = require("@app/screens/agents/parts")
		return parts_agents.Face {
			agent = function(): any
				return roster.agent(lane.agent)
			end,
			size = 16,
			mood = false,
		}
	end
	return parts.mark(lane.harness, 16)
end

type Selected = { lane: number, cell: number }

local function busiest_hour(lanes: { any }): (number?, number)
	local best, most = nil, 0
	for h = 0, 23 do
		local sum = 0
		for _, l in lanes do
			sum += (l.cells[h * 2 + 1] or 0) + (l.cells[h * 2 + 2] or 0)
		end
		if sum > most then
			best, most = h, sum
		end
	end
	return best, most
end

local function day_words(): string
	if model.is_today() then
		return ui.t("usage.map.today"):get()
	end
	local at = model.day_at()
	return `{locale.weekday(at)}, {locale.month_day(at)}`
end

local function stepper(): Node
	return ui.row {
		id = "usage-day",
		items = "center",
		gap = "$space.1",
		shrink = 0,
		ds.IconButton {
			id = "usage-day-back",
			icon = "alt-arrow-left",
			label = ui.t("usage.map.day_before"),
			size = "md",
			tone = "quiet",
			on_click = function()
				model.step_day(-1)
			end,
		},
		ui.text {
			day_words,
			literal = true,
			tabular = true,
			w = 112,
			align = "center",
			text_size = "$font.size.sm",
			weight = "$font.weight.medium",
			color = "$text.secondary",
		},
		ds.IconButton {
			id = "usage-day-next",
			icon = "alt-arrow-right",
			label = ui.t("usage.map.day_after"),
			size = "md",
			tone = "quiet",
			disabled = function(): boolean
				return model.is_today()
			end,
			on_click = function()
				model.step_day(1)
			end,
		},
	}
end

local function legend(): Node
	local items: { [any]: any } = { items = "center", gap = "$space.1", shrink = 0 }
	table.insert(items, ds.Text { ui.t("usage.map.less") :: any, style = "caption", tone = "tertiary", pr = "$space.1" })
	for level = 0, 4 do
		table.insert(items, square(level, 10))
	end
	table.insert(items, ds.Text { ui.t("usage.map.more") :: any, style = "caption", tone = "tertiary", pl = "$space.1" })
	return ui.row(items)
end

-- The hours along the foot of a grid of `n` squares a side of `size`: 0, 6, 12, 18 (and 24 for a day's halves).
local function ticks(size: number, per_hour: number, n: number, last: boolean): Node
	local w = n * size + (n - 1) * GAP
	local labels: { [any]: any } = { relative = true, w = w, h = 16, shrink = 0 }
	for _, h in { 0, 6, 12, 18, 24 } do
		if h < 24 or last then
			local x = h * per_hour * (size + GAP) - (if h == 24 then GAP else 0)
			table.insert(labels, ui.text {
				tostring(h),
				literal = true,
				tabular = true,
				absolute = true,
				top = 0,
				left = ui.raw(math.max(0, math.min(x - 12, w - 24)), "an hour's tick over its square"),
				w = 24,
				align = if h == 0 then "left" elseif h == 24 then "right" else "center",
				text_size = "$font.size.xs",
				color = "$text.tertiary",
			})
		end
	end
	return ui.div(labels)
end

local function the_map(map: any, side: number, label_w: number, right_w: number): Node
	local lanes: { any } = map.lanes or {}
	local selected = ui.use_state(nil :: Selected?)
	local start: number = map.start or 0
	local now_at: number? = map.now
	local current = if now_at and now_at >= start and now_at < start + CELLS * HALF then math.floor((now_at - start) / HALF) + 1 else nil
	local function size(): number
		return side
	end
	local function readout(): string
		local s = selected:get()
		if not s then
			return ui.t("usage.map.hint"):get()
		end
		local lane = lanes[s.lane]
		if not lane then
			return ""
		end
		local at = start + (s.cell - 1) * HALF
		local ms = lane.cells[s.cell] or 0
		if current and s.cell > current then
			return ui.t("usage.map.readout_later", { name = lane.name, span = model.half_hour(at) }):get()
		end
		return ui.t("usage.map.readout", { name = lane.name, span = model.half_hour(at), active = model.duration(ms) }):get()
	end
	local function move(dl: number, dc: number)
		local s = selected:peek() or { lane = 1, cell = current or 1 }
		local lane = math.clamp(s.lane + dl, 1, #lanes)
		local cell = math.clamp(s.cell + dc, 1, CELLS)
		selected:set({ lane = lane, cell = cell })
	end
	-- What every lane's squares share, written once a map and not once a square: each half hour's span by the clock,
	-- and a square's words for the time it held (most squares of most lanes hold none).
	local spans: { string } = {}
	for ci = 1, CELLS do
		spans[ci] = model.half_hour(start + (ci - 1) * HALF)
	end
	local tips: { [string]: string } = {}
	local function tip_for(ci: number, ms: number, later: boolean): string
		local key = if later then `{ci}:later` else `{ci}:{ms}`
		local tip = tips[key]
		if not tip then
			tip = if later
				then ui.t("usage.map.tip_later", { span = spans[ci] }):get()
				else ui.t("usage.map.tip", { span = spans[ci], active = model.duration(ms) }):get()
			tips[key] = tip
		end
		return tip
	end
	local rows: { [any]: any } = { w_full = true, gap = "$wavex.space.hair" }
	for li, lane in lanes do
		local cells: { [any]: any } = { relative = true, items = "center", gap = "$wavex.space.hair", shrink = 0 }
		-- The square chosen in this lane (0: none here). Each square follows its lane's, not the choice itself: a pointer
		-- moving over the map wakes the squares of the lanes it touches, not every square of every lane.
		local chosen = ui.computed(function(): number
			local s = selected:get()
			return if s ~= nil and s.lane == li then s.cell else 0
		end)
		for ci = 1, CELLS do
			local ms = lane.cells[ci] or 0
			local at = start + (ci - 1) * HALF
			local later = current ~= nil and ci > current
			local level = shade(ms / HALF / 1000)
			local elapsed: (() -> number)? = nil
			local extra: { [any]: any } = {
				tooltip = tip_for(ci, ms, later),
				tooltip_delay = 500,
				opacity = if later then 0.45 else nil,
				on_hover = function(inside: boolean)
					if inside then
						selected:set({ lane = li, cell = ci })
					end
				end,
			}
			if ci == current then
				-- The half hour now: its shade as far as it has gone, by what it held so far, under an edge.
				elapsed = function() return (model.map_now:get() or now_at or at) - at end
				extra.border = 1
				extra.border_color = "$text.tertiary"
			end
			table.insert(cells, square(level, size(), extra, elapsed, ms))
		end
		-- The edge round the chosen square: one a lane, over the square it moves to (squares a side apart, `GAP` between),
		-- not one built into each of hundreds of squares.
		local step = size() + GAP
		table.insert(cells, ui.show(function(): boolean
			return chosen:get() > 0
		end, function(): Node
			return ui.div {
				absolute = true,
				left = function(): number
					return (chosen:get() - 1) * step - 2
				end,
				top = -2,
				w = size() + 4,
				h = size() + 4,
				rounded = "$radius.sm",
				border = 1,
				border_color = "$text.primary",
				pointer_events = "none",
			}
		end))
		local name = ui.row {
			w = if label_w > 0 then label_w else nil,
			grow = if label_w > 0 then nil else 1,
			shrink = 0,
			min_w = 0,
			items = "center",
			gap = "$space.2",
			face(lane),
			ds.Text { lane.name, style = "caption", tone = "secondary", literal = true, truncate = true, min_w = 0 },
		}
		local total = ui.text {
			ui.t("usage.map.row_total", { active = model.duration(lane.active_ms), n = lane.turns or 0 }):get(),
			literal = true,
			tabular = true,
			w = if right_w > 0 then right_w else nil,
			shrink = 0,
			align = "right",
			truncate = true,
			text_size = "$font.size.xs",
			color = "$text.tertiary",
		}
		if label_w > 0 then
			table.insert(rows, ui.row {
				id = `usage-lane-{li}`,
				label = lane.name,
				w_full = true,
				h = ROW_H,
				items = "center",
				gap = "$space.3",
				name,
				ui.row(cells),
				ui.div { grow = 1 },
				total,
			})
		else
			-- Narrow: the name and the total over the row, the squares the whole width under them.
			table.insert(rows, ui.column {
				id = `usage-lane-{li}`,
				label = lane.name,
				w_full = true,
				h = ROW_H + side + 4,
				gap = "$space.1",
				ui.row { w_full = true, h = ROW_H, items = "center", gap = "$space.3", name, total },
				ui.row(cells),
			})
		end
	end
	local best, most = busiest_hour(lanes)
	return ui.column {
		w_full = true,
		gap = "$space.3",
		ui.column {
			id = "usage-map-grid",
			role = "grid",
			label = ui.t("usage.map.title"),
			w_full = true,
			gap = "$space.1",
			focusable = true,
			focus = { outline = 0 },
			on_hover = function(inside: boolean)
				if not inside then
					selected:set(nil)
				end
			end,
			on_key = function(e: any): boolean
				if e.key == "ArrowRight" then
					move(0, 1)
				elseif e.key == "ArrowLeft" then
					move(0, -1)
				elseif e.key == "ArrowDown" then
					move(1, 0)
				elseif e.key == "ArrowUp" then
					move(-1, 0)
				elseif e.key == "Home" then
					move(0, -CELLS)
				elseif e.key == "End" then
					move(0, CELLS)
				elseif e.key == "Escape" and selected:peek() ~= nil then
					selected:set(nil)
				else
					return false
				end
				return true
			end,
			ui.column(rows),
			if label_w > 0
				then ui.row {
					w_full = true,
					gap = "$space.3",
					ui.div { w = label_w, shrink = 0 },
					ticks(size(), 2, CELLS, true),
				}
				else ticks(size(), 2, CELLS, true),
		},
		ui.row {
			w_full = true,
			h = 20,
			items = "center",
			gap = "$space.3",
			ui.text {
				readout,
				id = "usage-map-readout",
				live = "polite",
				literal = true,
				truncate = true,
				grow = 1,
				min_w = 0,
				text_size = "$font.size.sm",
				color = "$text.secondary",
			},
			legend(),
		},
		parts.rule(),
		ui.column {
			w_full = true,
			gap = "$space.1",
			ui.row {
				w_full = true,
				h = 22,
				items = "center",
				gap = "$space.2",
				ds.Text {
					function(): string
						return ui.t(if model.is_today() then "usage.map.busiest" else "usage.map.busiest_that_day"):get()
					end,
					style = "caption",
					tone = "tertiary",
					w = LABEL_W,
					shrink = 0,
				},
				ds.Text {
					if best
						then ui.t("usage.map.busiest_words", {
							span = `{locale.clock(start + best * 3600)}–{locale.clock(start + (best + 1) * 3600)}`,
							active = model.duration(most),
						}):get()
						else "—",
					style = "caption",
					tone = "secondary",
					literal = true,
					truncate = true,
					min_w = 0,
				},
			},
			-- The engine can't tell a wait on the user from an idle chat yet:
			-- the row only shows when the report carries one.
			ui.show(function(): boolean
				local r = model.report:get()
				return r ~= nil and r.waiting ~= nil
			end, ui.row {
				w_full = true,
				h = 22,
				items = "center",
				gap = "$space.2",
				ds.Text { ui.t("usage.map.longest_wait") :: any, style = "caption", tone = "tertiary", w = LABEL_W, shrink = 0 },
				ds.Text {
					function(): string
						local r = model.report:get()
						local w = if r then r.waiting else nil
						if not w then
							return ui.t("usage.map.no_wait"):get()
						end
						-- Over the range, not the day: said so past today, with the day it waited.
						local range = model.range:get()
						local at = if range == "day" then locale.clock(w.start) else `{locale.weekday(w.start)} {locale.clock(w.start)}`
						local words = ui.t("usage.map.wait_words", { time = model.duration(w.ms), title = w.title or "", at = at }):get()
						if range == "day" then
							return words
						end
						return `{words} · {ui.t(if range == "month" then "usage.map.over_month" else "usage.map.over_week"):get()}`
					end,
					style = "caption",
					tone = "secondary",
					literal = true,
					truncate = true,
					min_w = 0,
				},
			}),
		},
	}
end

local function ran(map: any): boolean
	for _, l in (if map then map.lanes else nil) or {} do
		if (l.active_ms or 0) > 0 or (l.turns or 0) > 0 then
			return true
		end
	end
	return false
end

function M.Section(): Node
	return parts.Section {
		id = "usage-map",
		title = ui.t("usage.map.title"),
		line = ui.t("usage.map.line"),
		trail = stepper(),
		ui.presence(function(): string
			local r = model.report:get()
			-- Loading again keeps the last map, as the numbers keep theirs, till the new one comes.
			if not r then
				return "loading"
			end
			if not ran(r.map) then
				return "empty"
			end
			-- The squares' side follows the room: the map is built again as it changes, and only once the room is known
			-- (the page's first frame ever), not for a guess and again for the room.
			local width = parts.width:get()
			if width <= 0 then
				return "loading"
			end
			local label, side, right = fit(width)
			return `map:{tostring(model.grid:get())}:{label}:{right}:{side}`
		end, function(key: string): Node
			if key == "loading" then
				local rows: { [any]: any } = { w_full = true, gap = "$space.2", p = "$space.4", label = ui.t("common.loading"), live = "polite" }
				for _ = 1, 3 do
					table.insert(rows, ui.row {
						w_full = true,
						h = ROW_H,
						items = "center",
						gap = "$space.3",
						ds.Skeleton { w = LABEL_W - 24, h = 12 },
						ds.Skeleton { grow = 1, h = 12 },
					})
				end
				return parts.frame { w_full = true, ui.column(rows) }
			elseif key == "empty" then
				return parts.frame {
					id = "usage-map-empty",
					w_full = true,
					p = "$space.5",
					ui.column {
						w_full = true,
						items = "center",
						gap = "$space.1",
						ds.Text { ui.t("usage.map.empty") :: any, style = "body", weight = "$font.weight.medium" },
						ds.Text { ui.t("usage.map.empty_line") :: any, style = "caption", tone = "tertiary" },
					},
				}
			end
			local label, right, side = string.match(key, ":(%d+):(%d+):(%d+)$")
			return parts.frame { w_full = true, p = "$space.4", ui.component(function(): Node
				return the_map((model.report:peek() :: any).map, tonumber(side) or 12, tonumber(label) or LABEL_W, tonumber(right) or RIGHT_W)
			end)() }
		end, { w_full = true }),
	}
end

-- Weekday by hour, over the range: when the agents work.
local function the_rhythm(rhythm: { { number } }): Node
	local most = 0
	for _, day in rhythm do
		for _, v in day do
			most = math.max(most, v)
		end
	end
	return ui.presence(function(): string
		-- The map's columns: an hour here spans the map's two half hours, so the hours line up down the page.
		local width = parts.width:get()
		if width <= 0 then
			return nil :: any
		end
		local label, side = fit(width)
		if label == 0 then
			-- Narrow: short weekdays, and the squares in what is left.
			label = 32
			side = math.clamp(math.floor((width - 34 - label - 12 - (CELLS - 1) * GAP) / CELLS), 3, 18)
		end
		return `{label}:{side}`
	end, function(key: string): Node
		local label_w, side = string.match(key, "^(%d+):(%d+)$")
		local s = tonumber(side) or 12
		local lw = tonumber(label_w) or LABEL_W
		local rows: { [any]: any } = { w_full = true, gap = "$wavex.space.hair" }
		for d = 1, 7 do
			local wd = (d % 7) + 1
			local name = locale.s("time.weekday_short", { d = tostring(wd) })
			local cells: { [any]: any } = { items = "center", gap = "$wavex.space.hair", shrink = 0 }
			for h = 1, 24 do
				local v = (rhythm[d] or {})[h] or 0
				table.insert(cells, square(if most > 0 then shade(v / most) else 0, s, {
					w = 2 * s + GAP,
					tooltip = ui.t("usage.rhythm.tip", { day = name, hour = tostring(h - 1), active = model.duration(v) }):get(),
					tooltip_delay = 500,
				}))
			end
			table.insert(rows, ui.row {
				w_full = true,
				items = "center",
				gap = "$space.3",
				ds.Text { name, style = "caption", tone = "tertiary", literal = true, w = lw, shrink = 0 },
				ui.row(cells),
			})
		end
		table.insert(rows, ui.row {
			w_full = true,
			gap = "$space.3",
			pt = "$space.1",
			ui.div { w = lw, shrink = 0 },
			ticks(s, 2, CELLS, true),
		})
		return ui.column(rows)
	end, { w_full = true })
end

function M.Rhythm(): Node
	return ui.show(function(): boolean
		local r = model.report:get()
		if model.range:get() == "day" or r == nil or r.rhythm == nil then
			return false
		end
		for _, day in r.rhythm :: { { number } } do
			for _, v in day do
				if v > 0 then
					return true
				end
			end
		end
		return false
	end, function(): Node
		return parts.Section {
			id = "usage-rhythm",
			title = ui.t("usage.rhythm.title"),
			line = ui.t("usage.rhythm.line"),
			ui.presence(function(): string
				return tostring(model.rhythm:get())
			end, function(): Node
				local r = model.report:peek()
				return parts.frame { w_full = true, p = "$space.4", the_rhythm((if r then r.rhythm else nil) or {}) }
			end, { w_full = true }),
		}
	end)
end

return M
