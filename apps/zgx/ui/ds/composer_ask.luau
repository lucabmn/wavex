local Icon = require("@self/icon")
local IconButton = require("@self/icon_button").IconButton
local Badge = require("@self/badge").Badge
local control = require("@self/control")
local SelectionMenu = require("@self/selection_menu")
local locale = require("@self/locale")

local M = {}

export type Option = { value: string, label: string, detail: string? }
export type Question = {
	header: string?,
	text: string,
	options: { Option },
	multi: boolean?,
	page: number?,
	pages: number?,
}
export type QuestionProps = {
	question: Question,
	chosen: State<{ [string]: boolean }>,
	on_pick: ((value: string) -> ())?,
	on_close: (() -> ())?,
	closes_on_escape: (() -> boolean)?,
}

export type Approval = {
	title: string,
	command: string?,
	cwd: string?,
	detail: string?,
}
export type ApprovalProps = { approval: Approval }

-- The ask's own words lead: no label over them, the question or the approval's title is the heading.
local function head(title: string, page: string?, on_close: (() -> ())?, close_hint: (() -> string)?): Node
	return ui.row {
		w_full = true,
		min_h = 24,
		items = "start",
		gap = "$space.2",
		ui.text {
			title,
			wrap = true,
			grow = 1,
			min_w = 0,
			py = ui.raw(1, "the heading's line centred on the 24 of the × beside it"),
			text_size = "$font.size.md",
			line_height = "$font.line.md",
			weight = "$font.weight.medium",
			color = "$text.primary",
		},
		if page then Badge { page, size = "sm", tabular = true } else nil,
		if on_close
			then IconButton {
				icon = "close",
				label = locale.t("ds.composer_ask.close"),
				tooltip = if close_hint then close_hint() else locale.s("ds.composer_ask.close"),
				-- The xs step, 24 square.
				size = "md",
				tone = "quiet",
				mr = ui.raw(-4, "the ×'s glyph sits on the text's edge, its box past it"),
				on_click = on_close,
			}
			else nil,
	}
end

local function key(n: number): Node
	return ui.div {
		w = "$wavex.composer.option.key",
		h = "$wavex.composer.option.key",
		shrink = 0,
		items = "center",
		justify = "center",
		rounded = "$wavex.composer.option.key_radius",
		bg = "$wavex.secondary.bg",
		aria_hidden = true,
		ui.text {
			tostring(n),
			text_size = "$font.size.xs",
			weight = "$font.weight.medium",
			tabular = true,
			color = "$text.secondary",
		},
	}
end

M.Question = ui.component(function(props: QuestionProps): Node
	local q = props.question
	local chosen = props.chosen
	local function picked(v: string): boolean
		return chosen:get()[v] == true
	end
	local rows: { Node } = {}
	for i, o in q.options do
		local function on(): boolean
			return picked(o.value)
		end
		table.insert(
			rows,
			-- Each option is a row with its own edge, so where a click lands is plain before the pointer is there.
			ui.row {
				w_full = true,
				px = "$space.2",
				py = "$wavex.space.tight",
				gap = "$space.2",
				items = if o.detail then "start" else "center",
				rounded = "$wavex.composer.option.radius",
				role = if q.multi then "checkbox" else "radio",
				checked = on,
				label = o.label,
				focusable = true,
				cursor = "pointer",
				bg = "#00000000",
				border = 1,
				border_over = true,
				border_color = function()
					return if on() then "$wavex.composer.option.ring" else "$border"
				end,
				hover = { bg = "$hover" },
				active = { bg = "$pressed" },
				focus = control.ring,
				on_click = function()
					if props.on_pick then
						props.on_pick(o.value)
					end
				end,
				on_key = function(e)
					if e.key == " " or e.key == "Enter" then
						if props.on_pick then
							props.on_pick(o.value)
						end
						return true
					end
					return false
				end,
				if i <= 9 then key(i) else ui.div { w = "$wavex.composer.option.key", shrink = 0 },
				ui.column {
					grow = 1,
					min_w = 0,
					gap = 0,
					ui.text {
						o.label,
						wrap = true,
						text_size = "$font.size.md",
						line_height = "$font.line.md",
						color = "$text.primary",
					},
					if o.detail
						then ui.text {
							o.detail,
							wrap = true,
							text_size = "$font.size.sm",
							line_height = "$font.line.sm",
							color = "$text.secondary",
						}
						else nil,
				},
				ui.div {
					w = 14,
					h = "$wavex.composer.option.key",
					shrink = 0,
					items = "center",
					justify = "center",
					color = "$accent",
					ui.show(on, Icon { name = "check", size = 14 }),
				},
			}
		)
	end
	local page = if q.pages and q.pages > 1 then `{q.page or 1}/{q.pages}` else nil
	return ui.column {
		hook = false,
		w_full = true,
		px = "$space.4",
		pt = "$space.3",
		gap = "$space.2",
		head(q.text, page, props.on_close, if props.closes_on_escape
			then function()
				return locale.s(if (props.closes_on_escape :: () -> boolean)() then "ds.composer_ask.close_esc" else "ds.composer_ask.close")
			end
			else nil),
		if q.multi
			then ui.text {
				locale.t("ds.composer_ask.multi"),
				mt = ui.raw(-4, "a note to the heading, under it"),
				text_size = "$font.size.sm",
				line_height = "$font.line.sm",
				color = "$text.secondary",
			}
			else nil,
		ui.column {
			w_full = true,
			gap = "$space.1",
			role = if q.multi then "group" else "radiogroup",
			label = q.text,
			table.unpack(rows),
		},
	}
end)

M.Approval = ui.component(function(props: ApprovalProps): Node
	local a = props.approval
	return ui.column {
		hook = false,
		w_full = true,
		px = "$space.4",
		pt = "$space.3",
		gap = "$space.2",
		head(a.title, nil, nil, nil),
		if a.command
			then ui.column {
				w_full = true,
				px = "$space.3",
				py = "$space.2",
				rounded = "$radius.md",
				bg = "$wavex.code.wash",
				border = 1,
				border_color = "$wavex.prose.code.edge",
				SelectionMenu { w_full = true, ui.text {
					a.command,
					literal = true,
					wrap = true,
					font = "$font.mono",
					text_size = "$wavex.prose.code.size",
					line_height = "$wavex.prose.code.line",
					color = "$text.primary",
				} },
			}
			else nil,
		-- Where it runs, and what Allow does: before the choice, in a line.
		if a.cwd or a.command
			then ui.row {
				w_full = true,
				gap = "$space.1",
				items = "center",
				min_w = 0,
				if a.cwd
					then ui.row {
						gap = "$space.1",
						items = "center",
						shrink = 1,
						min_w = 0,
						color = "$text.secondary",
						Icon { name = "folder", size = 14 },
						ui.text { a.cwd, literal = true, truncate = true, shrink = 1, min_w = 0, font = "$font.mono", text_size = "$font.size.sm", line_height = "$font.line.sm", color = "$text.secondary" },
					}
					else nil,
				if a.command
					then ui.text {
						locale.t(if a.cwd then "ds.composer_ask.allow_runs_there" else "ds.composer_ask.allow_runs"),
						shrink = 0,
						text_size = "$font.size.sm",
						line_height = "$font.line.sm",
						color = "$text.secondary",
					}
					else nil,
			}
			else nil,
		if a.detail
			then ui.text { a.detail, wrap = true, w_full = true, text_size = "$font.size.sm", line_height = "$font.line.sm", color = "$text.secondary" }
			else nil,
	}
end)

return M
