local Icon = require("@self/icon")
local IconButton = require("@self/icon_button").IconButton
local Badge = require("@self/badge").Badge
local control = require("@self/control")
local SelectionMenu = require("@self/selection_menu")
local locale = require("@self/locale")

local M = {}

export type Option = { value: string, label: string, detail: string?, recommended: boolean? }
export type Question = {
	header: string?,
	text: string,
	options: { Option },
	multi: boolean?,
	page: number?,
	pages: number?,
	-- The card over everything a chat waits on (screens/chat/asks): saved answers, what's left, the person's own words saved for this one.
	card: boolean?,
	saved: number?,
	left: number?,
	done: boolean?,
	own: string?,
	steps: boolean?,
	-- Asked by a subagent, through the agent.
	subagent: boolean?,
}
export type QuestionProps = {
	question: Question,
	chosen: State<{ [string]: boolean }>,
	on_pick: ((value: string) -> ())?,
	on_close: (() -> ())?,
	closes_on_escape: (() -> boolean)?,
	-- The option the arrow keys are on, by its place.
	at: State<number>?,
	on_step: ((by: number) -> ())?,
	-- Laid on a card of a page (Needs you) rather than in the composer: no inset of its own.
	bare: boolean?,
}

export type Approval = {
	title: string,
	command: string?,
	cwd: string?,
	detail: string?,
	page: number?,
	pages: number?,
	subagent: boolean?,
}
export type ApprovalProps = { approval: Approval, on_step: ((by: number) -> ())?, bare: boolean? }

export type Plan = { title: string, text: string?, page: number?, pages: number?, subagent: boolean? }
export type PlanProps = { plan: Plan, on_step: ((by: number) -> ())?, bare: boolean? }

-- Which of how many, said as words: "2 of 5".
local function page_of(page: number?, pages: number?): string?
	if not pages or pages <= 1 then
		return nil
	end
	return locale.s("ds.composer_ask.page", { n = page or 1, total = pages })
end

-- Back and on through what's asked, beside the count, where there is more than one.
local function steps(on_step: ((by: number) -> ())?): Node?
	if not on_step then
		return nil
	end
	local function step(icon: string, key: string, by: number): Node
		return IconButton {
			icon = icon,
			label = locale.t(key),
			tooltip = locale.s(key),
			size = "md",
			tone = "quiet",
			on_click = function()
				on_step(by)
			end,
		}
	end
	return ui.row {
		gap = 0,
		shrink = 0,
		items = "center",
		step("alt-arrow-left", "ds.composer_ask.previous", -1),
		step("alt-arrow-right", "ds.composer_ask.next", 1),
	}
end

-- The ask's own words lead: no label over them, the question or the approval's title is the heading.
local function head(title: string, page: string?, on_close: (() -> ())?, close_hint: (() -> string)?, done: boolean?, on_step: ((by: number) -> ())?, subagent: boolean?): Node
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
		-- An answer saved for this one, said by a check and its word.
		if done
			then ui.row {
				gap = "$space.1",
				items = "center",
				shrink = 0,
				h = 24,
				color = "$text.secondary",
				Icon { name = "check", size = 14, color = "$accent" },
				ui.text { locale.t("ds.composer_ask.saved"), text_size = "$font.size.sm", line_height = "$font.line.sm", color = "$text.secondary" },
			}
			else nil,
		if subagent then ui.div { h = 24, items = "center", justify = "center", shrink = 0, Badge { locale.t("ds.composer_ask.subagent"), size = "sm" } } else nil,
		if page then ui.div { h = 24, items = "center", justify = "center", shrink = 0, Badge { page, size = "sm", tabular = true } } else nil,
		if page then steps(on_step) else nil,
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
		local function here(): boolean
			return props.at ~= nil and props.at:get() == i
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
				label = if o.recommended then `{o.label}, {locale.s("ds.composer_ask.recommended")}` else o.label,
				focusable = true,
				cursor = "pointer",
				-- Where the arrow keys are, as the pointer's hover would show it.
				bg = function(): string
					return if here() then "$hover" else "#00000000"
				end,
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
					ui.row {
						w_full = true,
						gap = "$space.2",
						items = "start",
						ui.text {
							o.label,
							wrap = true,
							shrink = 1,
							min_w = 0,
							text_size = "$font.size.md",
							line_height = "$font.line.md",
							color = "$text.primary",
						},
						-- What the agent itself would pick, as it said.
						if o.recommended
							then ui.div {
								shrink = 0,
								h = "$font.line.md",
								items = "center",
								aria_hidden = true,
								Badge { locale.t("ds.composer_ask.recommended"), size = "sm" },
							}
							else nil,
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
	-- The person's own words, saved for this question: one more row, picked, that says them.
	if q.own and q.own ~= "" then
		table.insert(
			rows,
			ui.row {
				w_full = true,
				px = "$space.2",
				py = "$wavex.space.tight",
				gap = "$space.2",
				items = "start",
				rounded = "$wavex.composer.option.radius",
				border = 1,
				border_over = true,
				border_color = "$wavex.composer.option.ring",
				role = "group",
				label = locale.s("ds.composer_ask.own", { text = q.own }),
				ui.div { w = "$wavex.composer.option.key", h = "$wavex.composer.option.key", shrink = 0, items = "center", justify = "center", color = "$text.secondary", Icon { name = "pen", size = 14 } },
				ui.text { q.own, wrap = true, literal = true, grow = 1, min_w = 0, text_size = "$font.size.md", line_height = "$font.line.md", color = "$text.primary" },
				ui.div { w = 14, h = "$wavex.composer.option.key", shrink = 0, items = "center", justify = "center", color = "$accent", Icon { name = "check", size = 14 } },
			}
		)
	end
	local page = if q.card then page_of(q.page, q.pages) elseif q.pages and q.pages > 1 then `{q.page or 1}/{q.pages}` else nil
	return ui.column {
		hook = false,
		w_full = true,
		px = if props.bare then nil else "$space.4",
		pt = if props.bare then nil else "$space.3",
		gap = "$space.2",
		head(q.text, page, props.on_close, if props.closes_on_escape
			then function()
				return locale.s(if (props.closes_on_escape :: () -> boolean)() then "ds.composer_ask.close_esc" else "ds.composer_ask.close")
			end
			else nil, q.card and q.done, if q.card then props.on_step else nil, q.subagent),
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
		px = if props.bare then nil else "$space.4",
		pt = if props.bare then nil else "$space.3",
		gap = "$space.2",
		head(a.title, page_of(a.page, a.pages), nil, nil, nil, props.on_step, a.subagent),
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

-- A plan the agent finished and wants to start on: the plan itself to read, in its own words, above the choice.
M.Plan = ui.component(function(props: PlanProps): Node
	local p = props.plan
	local Markdown = require("@self/markdown")
	return ui.column {
		hook = false,
		w_full = true,
		px = if props.bare then nil else "$space.4",
		pt = if props.bare then nil else "$space.3",
		gap = "$space.2",
		head(p.title, page_of(p.page, p.pages), nil, nil, nil, props.on_step, p.subagent),
		if p.text
			then (function(): Node
				local text = p.text :: string
				local body = ui.column {
					w_full = true,
					px = "$space.3",
					py = "$space.2",
					SelectionMenu { w_full = true, Markdown { text = text, small = true } },
				}
				local frame = {
					id = if props.bare then nil else "composer-plan",
					w_full = true,
					rounded = "$radius.md",
					bg = "$wavex.code.wash",
					border = 1,
					border_color = "$wavex.prose.code.edge",
					role = "group",
					label = p.title,
					body,
				}
				-- A plan of about twelve lines stands whole; a longer one scrolls in that much room, as a select's list does.
				local _, breaks = string.gsub(text, "\n", "")
				if breaks + #text // 90 <= 12 then
					return ui.column(frame)
				end
				frame.h = ui.raw(240, "about twelve lines of a plan, then it scrolls")
				return ui.scroll(frame)
			end)()
			else ui.text {
				locale.t("ds.composer_ask.plan_unsent"),
				wrap = true,
				w_full = true,
				text_size = "$font.size.sm",
				line_height = "$font.line.sm",
				color = "$text.secondary",
			},
		if props.bare
			then nil
			else ui.text {
				locale.t("ds.composer_ask.plan_changes"),
				wrap = true,
				w_full = true,
				text_size = "$font.size.sm",
				line_height = "$font.line.sm",
				color = "$text.secondary",
			},
	}
end)

return M
