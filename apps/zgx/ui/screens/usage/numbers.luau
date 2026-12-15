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

local function tile(t: Tile): Node
	return ui.column {
		id = `usage-number-{t.id}`,
		class = "usage-number",
		role = "group",
		label = t.label,
		grow = 1,
		basis = 0,
		min_w = 0,
		px = "$space.4",
		py = "$space.3",
		gap = "$wavex.space.hair",
		ds.Text { t.label, style = "caption", tone = "tertiary", literal = true, truncate = true, h = 18 },
		ui.text {
			t.value,
			literal = true,
			tabular = true,
			truncate = true,
			h = 30,
			text_size = "$font.size.xl",
			line_height = "$font.line.xl",
			weight = "$font.weight.semibold",
			color = "$text.primary",
		},
		ds.Text { t.sub or " ", style = "caption", tone = "tertiary", literal = true, truncate = true, h = 18 },
		ui.row {
			h = 18,
			items = "center",
			gap = "$space.1",
			min_w = 0,
			if t.change
				then ui.text {
					t.change.text,
					label = t.change.said,
					literal = true,
					tabular = true,
					shrink = 0,
					text_size = "$font.size.sm",
					weight = "$font.weight.medium",
					color = "$text.secondary",
				}
				else nil,
			ds.Text {
				if t.change then model.before_words() elseif t.note then t.note else " ",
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
	return ui.presence(function(): string
		local r = model.report:get()
		return `{if parts.wide() then "wide" else "narrow"}:{tostring(model.figures:get())}:{model.range:get()}:{if r then "r" else ""}`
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
					table.insert(row, tile(list[j]))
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
