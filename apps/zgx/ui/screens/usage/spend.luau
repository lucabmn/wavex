-- Where the tokens went: over time (a bar for each hour or day, stacked by provider), by provider, model or account (each with its share and how it moved), and the busiest chats.

local ds = require("@ds")
local locale = require("@ds/locale")
local route = require("@app/screens/shell/route")
local model = require("@app/screens/usage/model")
local parts = require("@app/screens/usage/parts")

local M = {}

local CHART_H = 120
local ROW_H = 36

local function sum(by: { any }?): number
	local n = 0
	for _, b in by or {} do
		n += b.tokens or 0
	end
	return n
end

local function bucket_words(r: any, b: any): string
	if b.label and b.label ~= "" then
		return b.label
	end
	if r.unit == "hour" then
		return locale.clock(b.start)
	end
	return locale.month_day(b.start)
end

-- Which buckets carry a label under the bars: a day's hours every six, a week's days each, a month's every fifth.
local function labelled(r: any, i: number, n: number): boolean
	if r.unit == "hour" then
		return (i - 1) % 6 == 0
	end
	if n <= 7 then
		return true
	end
	return (i - 1) % 5 == 0 or i == n
end

local function tip_words(r: any, b: any): string
	local parts_words: { string } = { `{bucket_words(r, b)} · {ui.t("usage.tokens.n", { n = model.tokens(sum(b.by)) }):get()}` }
	for _, p in r.providers or {} do
		for _, x in b.by or {} do
			if x.harness == p.harness and (x.tokens or 0) > 0 then
				table.insert(parts_words, `{model.harness_name(p.harness)} {model.tokens(x.tokens)}`)
			end
		end
	end
	return table.concat(parts_words, " · ")
end

local function legend(r: any): Node
	local items: { [any]: any } = { w_full = true, items = "center", gap = "$space.4", wrap = true }
	for _, p in r.providers or {} do
		if (p.tokens or 0) > 0 then
			table.insert(items, ui.row {
				items = "center",
				gap = "$space.2",
				shrink = 0,
				parts.swatch(p.harness),
				ds.Text { model.harness_name(p.harness), style = "caption", tone = "secondary", literal = true },
				ui.text { model.tokens(p.tokens), literal = true, tabular = true, text_size = "$font.size.sm", color = "$text.tertiary" },
			})
		end
	end
	return ui.row(items)
end

-- The bars' row's width, as measured: each bar takes its share of it (a bar with no width of its own draws nothing).
local chart_w = ui.state("usage_chart_w", 0)

local function chart(r: any): Node
	local buckets: { any } = r.buckets or {}
	local gap = if #buckets > 12 then 2 else 8
	local function bar_w(): number
		local n = #buckets
		if n == 0 then
			return 0
		end
		return math.max(1, (chart_w:get() - gap * (n - 1)) / n)
	end
	local peak = 0
	for _, b in buckets do
		peak = math.max(peak, sum(b.by))
	end
	local order: { string } = {}
	for _, p in r.providers or {} do
		table.insert(order, p.harness)
	end
	local bars: { [any]: any } = {
		w_full = true,
		h = CHART_H,
		items = "end",
		gap = if #buckets > 12 then "$wavex.space.hair" else "$space.2",
		on_resize = function(size: any)
			if math.abs(chart_w:peek() - size.w) >= 0.5 then
				chart_w:set(size.w)
			end
		end,
	}
	local labels: { [any]: any } = { w_full = true, h = 16, gap = if #buckets > 12 then "$wavex.space.hair" else "$space.2" }
	for i, b in buckets do
		local total = sum(b.by)
		local stack: { [any]: any } = {
			class = "usage-bar",
			w = bar_w,
			shrink = 0,
			h_full = true,
			justify = "end",
			role = "img",
			label = tip_words(r, b),
			tooltip = tip_words(r, b),
			tooltip_delay = 500,
		}
		if total <= 0 then
			table.insert(stack, ui.div { w_full = true, h = 2, rounded = "$radius.sm", bg = "$wavex.secondary.bg" })
		else
			-- The first provider at the foot, as the legend reads from the left.
			for k = #order, 1, -1 do
				for _, x in b.by or {} do
					if x.harness == order[k] and (x.tokens or 0) > 0 then
						table.insert(stack, ui.div {
							w_full = true,
							h = math.max(2, math.floor(CHART_H * x.tokens / peak + 0.5)),
							bg = model.series_of(x.harness),
						})
					end
				end
			end
			stack.rounded = "$radius.sm"
			stack.overflow = "hidden"
		end
		table.insert(bars, ui.column(stack))
		table.insert(labels, ui.text {
			if labelled(r, i, #buckets) then bucket_words(r, b) else "",
			literal = true,
			w = bar_w,
			shrink = 0,
			text_size = "$font.size.xs",
			color = "$text.tertiary",
		})
	end
	return ui.column {
		w_full = true,
		gap = "$space.3",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.3",
			ui.div { grow = 1, min_w = 0, legend(r) },
			ds.Text { ui.t("usage.tokens.peak", { n = model.tokens(peak) }) :: any, style = "caption", tone = "tertiary", shrink = 0 },
		},
		ui.column {
			w_full = true,
			gap = "$space.1",
			ui.row(bars),
			ui.div { h = 1, w_full = true, bg = "$border", aria_hidden = true },
			ui.row(labels),
		},
	}
end

local function untracked(r: any): number
	local n = 0
	for _, p in r.providers or {} do
		n += p.untracked_turns or 0
	end
	return n
end

function M.Chart(): Node
	return parts.Section {
		id = "usage-tokens",
		title = ui.t("usage.tokens.title"),
		line = ui.t("usage.tokens.line"),
		ui.presence(function(): string
			local r = model.report:get()
			return `{tostring(model.fetched:get())}:{if r then "r" else ""}`
		end, function(): Node
			local r = model.report:peek()
			if not r then
				return parts.frame {
					w_full = true,
					p = "$space.4",
					ui.column {
						w_full = true,
						gap = "$space.3",
						label = ui.t("common.loading"),
						live = "polite",
						ds.Skeleton { w = 220, h = 12 },
						ds.Skeleton { w_full = true, h = CHART_H },
					},
				}
			end
			local total = 0
			for _, b in r.buckets or {} do
				total += sum(b.by)
			end
			local body: Node
			if total <= 0 then
				body = ui.column {
					id = "usage-tokens-none",
					w_full = true,
					items = "center",
					py = "$space.4",
					gap = "$space.1",
					ds.Text { ui.t("usage.tokens.none") :: any, style = "body", weight = "$font.weight.medium" },
					ds.Text { ui.t("usage.tokens.none_line") :: any, style = "caption", tone = "tertiary" },
				}
			else
				body = chart(r)
			end
			local lost = untracked(r)
			return ui.column {
				w_full = true,
				gap = "$space.2",
				parts.frame { w_full = true, p = "$space.4", body },
				if r.tracked_since and r.from and r.tracked_since > r.from
					then ds.Text {
						ui.t("usage.tokens.since", { date = locale.month_day(r.tracked_since) }) :: any,
						id = "usage-tracked-since",
						style = "caption",
						tone = "tertiary",
						wrap = true,
					}
					elseif lost > 0 then ds.Text { ui.t("usage.tokens.untracked", { n = lost }) :: any, style = "caption", tone = "tertiary", wrap = true }
					else nil,
			}
		end, { w_full = true }),
	}
end

-- Where it went ----------------------------------------------------------------

M.by = ui.state("usage_by", "providers")

type Row = {
	key: string,
	name: string,
	under: string?,
	harness: string?,
	tokens: number,
	share: number,
	change: model.Change?,
	turns: number,
	active_ms: number,
	note: string?,
}

local function rows_of(r: any, by: string): { Row }
	local out: { Row } = {}
	local total = (r.totals or {}).tokens or 0
	if total <= 0 then
		for _, p in r.providers or {} do
			total += p.tokens or 0
		end
	end
	local function share(n: number): number
		return if total > 0 then n / total else 0
	end
	if by == "models" then
		for _, m in r.models or {} do
			table.insert(out, {
				key = `{m.harness}/{m.model}`,
				name = m.name or m.model,
				under = model.harness_name(m.harness),
				harness = m.harness,
				tokens = m.tokens or 0,
				share = share(m.tokens or 0),
				change = model.change(m.tokens, m.prev_tokens),
				turns = m.turns or 0,
				active_ms = m.active_ms or 0,
			})
		end
	elseif by == "accounts" then
		for _, a in r.accounts or {} do
			table.insert(out, {
				key = `{a.harness}/{a.account or a.label}`,
				name = a.label,
				under = model.harness_name(a.harness),
				harness = a.harness,
				tokens = a.tokens or 0,
				share = share(a.tokens or 0),
				turns = a.turns or 0,
				active_ms = a.active_ms or 0,
			})
		end
	else
		for _, p in r.providers or {} do
			local note: string? = nil
			if (p.tokens or 0) <= 0 and (p.turns or 0) > 0 then
				note = ui.t("usage.by.no_tokens"):get()
			elseif (p.untracked_turns or 0) > 0 then
				note = ui.t("usage.by.untracked", { n = p.untracked_turns }):get()
			end
			table.insert(out, {
				key = p.harness,
				name = model.harness_name(p.harness),
				harness = p.harness,
				tokens = p.tokens or 0,
				share = share(p.tokens or 0),
				change = model.change(p.tokens, p.prev_tokens),
				turns = p.turns or 0,
				active_ms = p.active_ms or 0,
				note = note,
			})
		end
	end
	table.sort(out, function(a: Row, b: Row): boolean
		if a.tokens ~= b.tokens then
			return a.tokens > b.tokens
		end
		return a.turns > b.turns
	end)
	return out
end

local COLS = { tokens = 72, share = 160, change = 72, turns = 64, active = 80 }

local function head_cell(words: any, w: number): Node
	return ds.Text { words, style = "label", tone = "tertiary", w = w, shrink = 0, align = "right" }
end

local function by_row(row: Row, wide: boolean, by: string): Node
	local cells: { [any]: any } = {
		class = "usage-by-row",
		label = row.name,
		w_full = true,
		h = ROW_H,
		items = "center",
		gap = "$space.3",
		ui.row {
			grow = 1,
			min_w = 0,
			items = "center",
			gap = "$space.2",
			if by == "providers" then parts.mark(row.harness, 16) else parts.swatch(row.harness),
			ui.column {
				min_w = 0,
				grow = 1,
				ds.Text { row.name, style = "caption", weight = "$font.weight.medium", literal = true, truncate = true },
				if row.under or row.note
					then ds.Text { row.note or row.under or "", style = "label", tone = "tertiary", literal = true, truncate = true }
					else nil,
			},
		},
		ui.text {
			if row.tokens > 0 then model.tokens(row.tokens) else "—",
			literal = true,
			tabular = true,
			w = COLS.tokens,
			shrink = 0,
			align = "right",
			text_size = "$font.size.sm",
			color = "$text.primary",
		},
		ui.row {
			w = COLS.share,
			shrink = 0,
			items = "center",
			gap = "$space.2",
			ui.div { grow = 1, min_w = 0, parts.bar(function(): number
				return row.share
			end, nil, ui.t("usage.by.share_said", { name = row.name, percent = model.percent(row.share) }):get()) },
			ui.text { model.percent(row.share), literal = true, tabular = true, w = 36, align = "right", text_size = "$font.size.sm", color = "$text.secondary" },
		},
		ui.row {
			w = COLS.change,
			shrink = 0,
			justify = "end",
			parts.change(function(): model.Change?
				return row.change
			end),
		},
	}
	if wide then
		table.insert(cells, ui.text { model.count(row.turns), literal = true, tabular = true, w = COLS.turns, shrink = 0, align = "right", text_size = "$font.size.sm", color = "$text.secondary" })
		table.insert(cells, ui.text { model.duration(row.active_ms), literal = true, tabular = true, w = COLS.active, shrink = 0, align = "right", text_size = "$font.size.sm", color = "$text.secondary" })
	end
	return ui.row(cells)
end

function M.Breakdown(): Node
	return parts.Section {
		id = "usage-by",
		title = ui.t("usage.by.title"),
		line = ui.t("usage.by.line"),
		trail = ds.Segmented {
			id = "usage-by-switch",
			label = ui.t("usage.by.title"),
			value = M.by,
			options = {
				{ value = "providers", label = ui.t("usage.by.providers"), id = "usage-by-providers" },
				{ value = "models", label = ui.t("usage.by.models"), id = "usage-by-models" },
				{ value = "accounts", label = ui.t("usage.by.accounts"), id = "usage-by-accounts" },
			},
		},
		ui.presence(function(): string
			local r = model.report:get()
			return `{tostring(model.fetched:get())}:{M.by:get()}:{parts.wide()}:{if r then "r" else ""}`
		end, function(): Node
			local r = model.report:peek()
			if not r then
				local rows: { [any]: any } = { w_full = true, px = "$space.4", py = "$space.2", gap = "$space.2" }
				for _ = 1, 3 do
					table.insert(rows, ui.row { w_full = true, h = ROW_H - 8, items = "center", gap = "$space.3", ds.Skeleton { w = 160, h = 12 }, ui.div { grow = 1 }, ds.Skeleton { w = 200, h = 8 } })
				end
				return parts.frame { w_full = true, ui.column(rows) }
			end
			local by = M.by:peek()
			local wide = parts.wide()
			local list = rows_of(r, by)
			if #list == 0 then
				return parts.frame {
					w_full = true,
					p = "$space.4",
					ds.Text { ui.t("usage.by.none") :: any, style = "caption", tone = "tertiary" },
				}
			end
			local head: { [any]: any } = {
				w_full = true,
				h = 28,
				items = "center",
				gap = "$space.3",
				ds.Text { ui.t(`usage.by.col.{by}`) :: any, style = "label", tone = "tertiary", grow = 1, min_w = 0 },
				head_cell(ui.t("usage.by.col.tokens"), COLS.tokens),
				head_cell(ui.t("usage.by.col.share"), COLS.share),
				head_cell(ui.t("usage.by.col.change"), COLS.change),
			}
			if wide then
				table.insert(head, head_cell(ui.t("usage.by.col.turns"), COLS.turns))
				table.insert(head, head_cell(ui.t("usage.by.col.active"), COLS.active))
			end
			local body: { [any]: any } = { w_full = true, px = "$space.4", py = "$space.1", ui.row(head) }
			for _, row in list do
				table.insert(body, parts.rule())
				table.insert(body, by_row(row, wide, by))
			end
			return parts.frame { id = "usage-by-table", w_full = true, ui.column(body) }
		end, { w_full = true }),
	}
end

-- The busiest chats ------------------------------------------------------------

local CHAT_COLS = { turns = 56, tokens = 64, active = 72, last = 96 }

local function chat_row(c: any, wide: boolean): Node
	local title = if c.title and c.title ~= "" then c.title else ui.t("usage.chats.untitled"):get()
	local cells: { [any]: any } = {
		w_full = true,
		h = ROW_H,
		items = "center",
		gap = "$space.3",
		ui.column {
			grow = 1,
			min_w = 0,
			ds.Text { title, style = "caption", weight = "$font.weight.medium", literal = true, truncate = true },
			ds.Text {
				`{model.harness_name(c.harness)}{if c.model and c.model ~= "" then ` · {c.model}` else ""}`,
				style = "label",
				tone = "tertiary",
				literal = true,
				truncate = true,
			},
		},
		ui.text { model.count(c.turns), literal = true, tabular = true, w = CHAT_COLS.turns, shrink = 0, align = "right", text_size = "$font.size.sm", color = "$text.secondary" },
		ui.text { if (c.tokens or 0) > 0 then model.tokens(c.tokens) else "—", literal = true, tabular = true, w = CHAT_COLS.tokens, shrink = 0, align = "right", text_size = "$font.size.sm", color = "$text.primary" },
	}
	if wide then
		table.insert(cells, ui.text { model.duration(c.active_ms), literal = true, tabular = true, w = CHAT_COLS.active, shrink = 0, align = "right", text_size = "$font.size.sm", color = "$text.secondary" })
		table.insert(cells, ui.text {
			function(): string
				return if c.last then locale.ago(model.clock:get() - c.last) else ""
			end,
			literal = true,
			w = CHAT_COLS.last,
			shrink = 0,
			align = "right",
			truncate = true,
			text_size = "$font.size.sm",
			color = "$text.tertiary",
		})
	end
	return ds.Surface {
		class = "usage-chat",
		kind = "plain",
		depth = "flat",
		border = 0,
		rounded = "$radius.md",
		w_full = true,
		px = "$space.2",
		mx = ui.raw(-8, "the row's wash reaches past the column's edge by its own padding"),
		label = title,
		on_click = function()
			route.open_session(c.chat)
		end,
		ui.row(cells),
	}
end

function M.Chats(): Node
	return ui.show(function(): boolean
		local r = model.report:get()
		return r ~= nil and #(r.chats or {}) > 0
	end, function(): Node
		return parts.Section {
			id = "usage-chats",
			title = ui.t("usage.chats.title"),
			line = ui.t("usage.chats.line"),
			ui.presence(function(): string
				return `{tostring(model.fetched:get())}:{parts.wide()}`
			end, function(): Node
				local r = model.report:peek()
				local wide = parts.wide()
				local head: { [any]: any } = {
					w_full = true,
					h = 28,
					items = "center",
					gap = "$space.3",
					ds.Text { ui.t("usage.chats.col.chat") :: any, style = "label", tone = "tertiary", grow = 1, min_w = 0 },
					head_cell(ui.t("usage.by.col.turns"), CHAT_COLS.turns),
					head_cell(ui.t("usage.by.col.tokens"), CHAT_COLS.tokens),
				}
				if wide then
					table.insert(head, head_cell(ui.t("usage.by.col.active"), CHAT_COLS.active))
					table.insert(head, head_cell(ui.t("usage.chats.col.last"), CHAT_COLS.last))
				end
				local body: { [any]: any } = { w_full = true, px = "$space.4", py = "$space.1", ui.row(head) }
				for _, c in (if r then r.chats else nil) or {} do
					table.insert(body, parts.rule())
					table.insert(body, chat_row(c, wide))
				end
				return parts.frame { id = "usage-chats-table", w_full = true, ui.column(body) }
			end, { w_full = true }),
		}
	end)
end

return M
