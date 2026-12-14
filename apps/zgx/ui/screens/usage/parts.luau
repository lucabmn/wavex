-- What the activity and usage page's sections share: a section with its heading, a quiet frame, a thin rule, a provider's mark, and the words a change in a number takes.

local ds = require("@ds")
local model = require("@app/screens/usage/model")

local M = {}

-- How wide the page's column is, as its sections lay out to it (two columns or one, five numbers in a row or two).
M.width = ui.state("usage_width", 0)
M.WIDE = 720

function M.wide(): boolean
	local w = M.width:get()
	return w == 0 or w >= M.WIDE
end

-- A section: its heading with a line under it, what stands at its end, and what it holds.
function M.Section(props: { id: string, title: any, line: any?, trail: Node?, [number]: Node? }): Node
	local body: { [any]: any } = { w_full = true, gap = "$space.3" }
	for i = 1, 8 do
		local node = props[i]
		if node then
			table.insert(body, node)
		end
	end
	return ui.column {
		id = props.id,
		role = "group",
		label = props.title,
		w_full = true,
		gap = "$space.3",
		ui.row {
			w_full = true,
			min_h = 28,
			items = "end",
			gap = "$space.3",
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$wavex.space.hair",
				ds.Text { props.title, style = "heading", weight = "$font.weight.semibold", role = "heading" },
				if props.line then ds.Text { props.line, style = "caption", tone = "tertiary", wrap = true } else nil,
			},
			props.trail,
		},
		ui.column(body),
	}
end

-- A quiet frame: an edge, no fill of its own.
function M.frame(props: { [any]: any }): Node
	local p = table.clone(props)
	p.kind = p.kind or "plain"
	p.depth = "flat"
	p.border = 1
	p.border_color = "$border"
	p.rounded = "$radius.lg"
	return ds.Surface(p :: any)
end

function M.rule(): Node
	return ui.div { h = 1, w_full = true, shrink = 0, bg = "$border.subtle", aria_hidden = true }
end

-- A provider's mark, by its harness id: its own when known, its initial otherwise.
function M.mark(harness: string?, size: number?): Node
	return ds.AgentMark.Mark {
		label = model.harness_name(harness),
		mark = model.harness_mark(harness),
		seed = harness,
		size = size or 16,
		bare = true,
	}
end

-- A small square in a provider's chart colour, beside its name where a chart shows it.
function M.swatch(harness: string?): Node
	return ui.div {
		w = 8,
		h = 8,
		shrink = 0,
		rounded = "$radius.sm",
		bg = model.series_of(harness),
		aria_hidden = true,
	}
end

-- A change against the period before, as its arrow and amount, read aloud in words. Nothing when there's nothing to hold it against.
function M.change(get: () -> model.Change?, size: string?): Node
	return ui.text {
		function(): string
			local c = get()
			return if c then c.text else ""
		end,
		label = function(): string
			local c = get()
			return if c then c.said else ""
		end,
		literal = true,
		tabular = true,
		shrink = 0,
		text_size = size or "$font.size.sm",
		color = "$text.secondary",
	}
end

-- A thin bar for a share or a limit, with its tone: the ink of a warning or danger past those lines, the accent below.
function M.bar(get: () -> number, tone: (() -> string)?, label: string?): Node
	return ds.ProgressBar {
		value = get,
		tone = (tone or function(): string
			return "accent"
		end) :: any,
		size = "regular",
		w_full = true,
		label = label,
	}
end

return M
