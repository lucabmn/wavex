-- The range in five numbers: turns, tokens (in and out under them), time at work, the busiest hour and the longest turn, each with how it moved against the period before. One row when wide, two by two when narrow.

local ds = require("@ds")
local locale = require("@ds/locale")
local model = require("@app/screens/usage/model")
local parts = require("@app/screens/usage/parts")

local M = {}

type Tile = {
	id: string,
	label: string,
	value: string,
	sub: string?,
	change: model.Change?,
	note: string?,
}

-- A tile follows its place in the list as the report changes: its words change in place, nothing is built again (the period before slides with the clock, so the totals change on nearly every refresh).
local function tile(first: Tile, now: () -> Tile): Node
	return ui.column {
		id = `usage-number-{first.id}`,
		class = "usage-number",
		role = "group",
		label = first.label,
		grow = 1,
		basis = 0,
		min_w = 0,
		px = "$space.4",
		py = "$space.3",
		gap = "$wavex.space.hair",
		ds.Text { first.label, style = "caption", tone = "tertiary", literal = true, truncate = true, h = 18 },
		ui.text {
			function(): string
				return now().value
			end,
			literal = true,
			tabular = true,
			truncate = true,
			h = 30,
			text_size = "$font.size.xl",
			line_height = "$font.line.xl",
			weight = "$font.weight.semibold",
			color = "$text.primary",
		},
		ds.Text {
			function(): string
				return now().sub or " "
			end,
			style = "caption",
			tone = "tertiary",
			literal = true,
			truncate = true,
			h = 18,
		},
		ui.row {
			h = 18,
			items = "center",
			gap = "$space.1",
			min_w = 0,
			ui.show(function(): boolean
				return now().change ~= nil
			end, function(): Node
				return ui.text {
					function(): string
						local c = now().change
						return if c then c.text else ""
					end,
					label = function(): string
						local c = now().change
						return if c then c.said else ""
					end,
					literal = true,
					tabular = true,
					shrink = 0,
					text_size = "$font.size.sm",
					weight = "$font.weight.medium",
					color = "$text.secondary",
				}
			end),
			ds.Text {
				function(): string
					local t = now()
					return if t.change then model.before_words() elseif t.note then t.note else " "
				end,
				style = "caption",
				tone = "tertiary",
				literal = true,
				truncate = true,
				min_w = 0,
			},
		},
	}
end

local function tiles(r: any): { Tile }
	local t = r.totals or {}
	local prev = t.prev or {}
	local out: { Tile } = {}
	table.insert(out, {
		id = "turns",
		label = ui.t("usage.numbers.turns"):get(),
		value = model.count(t.turns),
		sub = ui.t("usage.numbers.in_chats", { n = t.chats or 0 }):get(),
		change = model.change(t.turns, prev.turns),
	})
	local since: string? = nil
	if r.tracked_since and r.from and r.tracked_since > r.from then
		since = ui.t("usage.numbers.since", { date = locale.month_day(r.tracked_since) }):get()
	end
	table.insert(out, {
		id = "tokens",
		label = ui.t("usage.numbers.tokens"):get(),
		value = model.tokens(t.tokens),
		sub = ui.t("usage.numbers.in_out", { input = model.tokens(t.input), output = model.tokens(t.output) }):get(),
		change = if since then nil else model.change(t.tokens, prev.tokens),
		note = since,
	})
	table.insert(out, {
		id = "active",
		label = ui.t("usage.numbers.active"):get(),
		value = model.duration(t.active_ms),
		sub = ui.t("usage.numbers.active_sub"):get(),
		change = model.change(t.active_ms, prev.active_ms),
	})
	local b = r.busiest
	table.insert(out, {
		id = "busiest",
		label = ui.t("usage.numbers.busiest"):get(),
		value = if b then `{locale.clock(b.start)}` else "—",
		sub = if b then ui.t("usage.numbers.busiest_sub", { time = model.duration(b.active_ms), n = b.turns or 0 }):get() else nil,
		note = if b and r.range ~= "day" then locale.month_day(b.start) else nil,
	})
	local l = r.longest
	table.insert(out, {
		id = "longest",
		label = ui.t("usage.numbers.longest"):get(),
		value = if l then model.duration(l.ms) else "—",
		sub = if l then (l.title or "") else nil,
		note = if l then `{model.harness_name(l.harness)}{if l.model then ` · {l.model}` else ""}` else nil,
	})
	return out
end

local function vrule(): Node
	return ui.div { w = 1, shrink = 0, bg = "$border.subtle", my = "$space.3", aria_hidden = true }
end

function M.Numbers(): Node
	-- The tiles of the report shown, made again as it changes; the tiles themselves stay.
	local current = ui.computed(function(): { Tile }?
		local r = model.report:get()
		return if r then tiles(r) else nil
	end)
	return ui.presence(function(): string
		local r = model.report:get()
		return `{if parts.wide() then "wide" else "narrow"}:{if r then "r" else ""}`
	end, function(key: string): Node
		local r = model.report:peek()
		if not r then
			return ui.div {}
		end
		local list = tiles(r)
		local wide = string.sub(key, 1, 4) == "wide"
		local per = if wide then #list else 2
		local rows: { [any]: any } = { w_full = true }
		local i = 1
		while i <= #list do
			if i > 1 then
				table.insert(rows, ui.div { h = 1, w_full = true, bg = "$border.subtle", aria_hidden = true })
			end
			local row: { [any]: any } = { w_full = true, items = "stretch" }
			for j = i, i + per - 1 do
				if j > i then
					table.insert(row, vrule())
				end
				if list[j] then
					local at = j
					local last = list[j]
					table.insert(row, tile(list[j], function(): Tile
						local now = current:get()
						-- Kept while a report without the tiles stands (the section shows something else then).
						if now and now[at] then
							last = now[at]
						end
						return last
					end))
				else
					table.insert(row, ui.div { grow = 1, basis = 0, min_w = 0 })
				end
			end
			table.insert(rows, ui.row(row))
			i += per
		end
		return parts.frame { id = "usage-numbers", w_full = true, ui.column(rows) }
	end, { w_full = true })
end

-- While the report comes: the same frame, its numbers as bars.
function M.Skeleton(): Node
	local row: { [any]: any } = { w_full = true, items = "stretch" }
	for i = 1, 5 do
		if i > 1 then
			table.insert(row, vrule())
		end
		table.insert(row, ui.column {
			grow = 1,
			basis = 0,
			min_w = 0,
			px = "$space.4",
			py = "$space.3",
			gap = "$space.2",
			ds.Skeleton { w = 64, h = 12 },
			ds.Skeleton { w = 90, h = 22 },
			ds.Skeleton { w = 110, h = 10 },
			ds.Skeleton { w = 80, h = 10 },
		})
	end
	return parts.frame { w_full = true, ui.row(row) }
end

return M
