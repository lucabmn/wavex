--!strict
-- A pull request's checks in the app: one summary that opens into the
-- checks, failing ones first; a check with a log opens to where it failed,
-- then the end of its log, with a way to run the failed ones again and to
-- see it on GitHub. `excerpt` is the plain part: a log in, those two out.

local git = require("@self/git")
local Button = require("@self/button")
local FadeText = require("@self/fade_text")
local material = require("@self/material")
local progress = require("@self/progress")
local layout = require("@self/layout")
local locale = require("@self/locale")

local M = {}

export type Say = (key: string, args: { [string]: any }?) -> string

local CONTEXT_BEFORE, CONTEXT_AFTER, TAIL = 3, 14, 24

-- Words a failure leaves in a log, checked lower-cased on each line.
local FAILS = { "##[error]", "panicked at", "error[e", "error:", "failed", "failure", "traceback", "assertionerror", "✗", "✕", "not ok " }

local function clean(line: string): string
	local s = string.gsub(line, "\27%[[%d;]*[A-Za-z]", "")
	s = string.gsub(s, "^%d%d%d%d%-%d%d%-%d%dT[%d:%.]+Z ?", "")
	s = string.gsub(s, "^##%[group%]", "")
	s = string.gsub(s, "^##%[endgroup%]", "")
	s = string.gsub(s, "\r$", "")
	return s
end

local function failing(line: string): boolean
	local lower = string.lower(line)
	if string.find(lower, "0 failed", 1, true) or string.find(lower, "failed: 0", 1, true) then
		return false
	end
	for _, word in FAILS do
		if string.find(lower, word, 1, true) then
			return true
		end
	end
	return false
end

export type Excerpt = { fail: { lines: { string }, first: number }?, tail: { string }, total: number }

-- Where a log first says something failed (a few lines before it and the
-- lines after), and its last lines. A tail that would repeat the failure's
-- lines starts after them.
function M.excerpt(log: string): Excerpt
	local lines: { string } = {}
	for raw in string.gmatch(log .. "\n", "([^\n]*)\n") do
		table.insert(lines, clean(raw))
	end
	while #lines > 0 and string.match(lines[#lines], "^%s*$") do
		table.remove(lines)
	end
	local at: number? = nil
	for i, line in lines do
		if failing(line) then
			at = i
			break
		end
	end
	local fail = nil
	local last_shown = 0
	if at then
		local from, to = math.max(1, at - CONTEXT_BEFORE), math.min(#lines, at + CONTEXT_AFTER)
		local part: { string } = {}
		for i = from, to do
			table.insert(part, lines[i])
		end
		fail = { lines = part, first = from }
		last_shown = to
	end
	local tail: { string } = {}
	for i = math.max(last_shown + 1, #lines - TAIL + 1), #lines do
		table.insert(tail, lines[i])
	end
	return { fail = fail, tail = tail, total = #lines }
end

-- Failing first, then running, then the rest, each kept in GitHub's order.
function M.order(list: { git.Check }): { git.Check }
	local rank = { failing = 1, running = 2 }
	local out = table.clone(list)
	local at: { [any]: number } = {}
	for i, c in list do
		at[c] = i
	end
	table.sort(out, function(a: git.Check, b: git.Check): boolean
		local ra, rb = rank[a.state] or 3, rank[b.state] or 3
		if ra ~= rb then
			return ra < rb
		end
		return at[a] < at[b]
	end)
	return out
end

export type Check = git.Check & { id: string?, log: boolean? }
export type Log = { state: string, text: string?, why: string? } -- state: "loading" | "ready" | "failed"

export type Props = {
	list: { Check },
	open: State<boolean>,
	-- The check opened to its log, by id.
	shown: State<string>,
	summary: string?,
	empty: string?,
	say: Say,
	-- A check's log as it loads; asked for when the check opens.
	log: ((c: Check) -> Log)?,
	load: ((c: Check) -> ())?,
	-- Run the failed checks again; nil when this person can't.
	rerun: (() -> ())?,
	rerunning: (() -> boolean)?,
	id: string?,
}

local function mono(lines: { string }, first: number?, hot: boolean?): Node
	local rows: { Node } = {}
	for i, s in lines do
		local bad = hot and failing(s)
		table.insert(rows, ui.row {
			w_full = true,
			gap = "$space.3",
			items = "start",
			if first
				then ui.row {
					shrink = 0,
					w = ui.raw(32, "a log's line numbers, up to 4 digits"),
					justify = "end",
					aria_hidden = true,
					ui.text {
						tostring(first + i - 1),
						literal = true,
						font = "$font.mono",
						text_size = "$font.size.xs",
						line_height = "$font.line.sm",
						color = "$text.tertiary",
						tabular = true,
					},
				}
				else nil,
			ui.text {
				if s == "" then " " else s,
				literal = true,
				font = "$font.mono",
				text_size = "$font.size.xs",
				line_height = "$font.line.sm",
				color = if bad then "$wavex.tone.danger.ink" else "$text.secondary",
				wrap = true,
				grow = 1,
				min_w = 0,
			},
		})
	end
	return ui.column {
		w_full = true,
		px = "$space.3",
		py = "$space.2",
		rounded = "$radius.md",
		bg = "$wavex.secondary.bg",
		selectable = true,
		table.unpack(rows),
	}
end

local function heading(text: string): Node
	return ui.text { text, text_size = "$font.size.sm", weight = "$font.weight.medium", color = "$text.secondary" }
end

local LogBody = ui.component(function(props: { c: Check, say: Say, log: (c: Check) -> Log }): Node
	return ui.presence(function(): string
		return props.log(props.c).state
	end, function(state: string): Node
		local now = props.log(props.c)
		if state == "loading" then
			return ui.row {
				gap = "$space.2",
				items = "center",
				progress.ProgressRing { size = 14, tone = "neutral", label = props.say("loading") },
				ui.text { props.say("loading"), text_size = "$font.size.sm", color = "$text.tertiary" },
			}
		elseif state == "failed" then
			return ui.text { props.say("log_failed", { why = now.why or "" }), text_size = "$font.size.sm", color = "$wavex.tone.danger.ink", wrap = true }
		end
		local e = M.excerpt(now.text or "")
		local parts: { Node } = {}
		if e.fail then
			table.insert(parts, heading(props.say("where_failed")))
			table.insert(parts, mono(e.fail.lines, e.fail.first, true))
		end
		if #e.tail > 0 then
			table.insert(parts, heading(props.say(if e.fail then "log_end" else "log_end_only")))
			table.insert(parts, mono(e.tail, e.total - #e.tail + 1, false))
		elseif not e.fail then
			table.insert(parts, ui.text { props.say("log_empty"), text_size = "$font.size.sm", color = "$text.tertiary" })
		end
		return ui.column { w_full = true, gap = "$space.2", table.unpack(parts) }
	end, { w_full = true })
end)

local CheckRow = ui.component(function(props: { c: Check, shown: State<string>, say: Say, log: ((c: Check) -> Log)?, load: ((c: Check) -> ())? }): Node
	local c = props.c
	local key = c.id or c.name
	local can_open = c.log == true and props.log ~= nil
	local function is_open(): boolean
		return props.shown:get() == key
	end
	local link = if c.on_open
		then layout.Link {
			props.say(if c.state == "failing" then "on_github_failed" else "on_github"),
			tone = "quiet",
			size = "sm",
			on_click = c.on_open,
		}
		else nil
	if not can_open then
		return git.check_row(c)
	end
	local word = git.check_word(c)
	-- One line: symbol, name, a word where it differs, and the fold at the edge.
	local head = ui.button {
		class = "pr-check",
		w_full = true,
		h = "$wavex.settings.line",
		px = "$space.3",
		gap = "$space.3",
		items = "center",
		bg = "#00000000",
		hover = { bg = "$hover" },
		active = { bg = "#00000000" },
		cursor = "pointer",
		label = function(): string
			return props.say(if is_open() then "hide_log" else "show_log", { name = c.name })
		end,
		expanded = is_open,
		on_click = function()
			if is_open() then
				props.shown:set("")
			else
				props.shown:set(key)
				if props.load then
					props.load(c)
				end
			end
		end,
		git.check_glyph(c),
		FadeText { c.name, literal = true, grow = 1, min_w = 0, text_size = "$font.size.md", line_height = "$font.line.md", color = "$text.primary" },
		if word then ui.text { word, literal = true, shrink = 0, text_size = "$font.size.sm", color = "$text.tertiary" } else nil,
		git.chevron(function(): number
			return git.fold_angle(is_open())
		end, 16, 200),
	}
	return ui.column {
		w_full = true,
		head,
		ui.column {
			w_full = true,
			overflow = "hidden",
			layout = "height",
			layout_clip = true,
			layout_duration = 160,
			layout_ease = "outQuart",
			ui.show(is_open, ui.column {
				w_full = true,
				px = "$space.3",
				pb = "$space.3",
				gap = "$space.3",
				LogBody { c = c, say = props.say, log = props.log :: any },
				if link then ui.row { w_full = true, justify = "end", link } else nil,
			}),
		},
	}
end)

function M.Block(props: Props): Node
	local list = M.order(props.list)
	local summary, called, outcome = git.checks_summary(list)
	if props.summary then
		summary, called, outcome = props.summary, nil, if #list == 0 then "none" else outcome
	end
	local open = props.open
	local lead: Node
	if outcome == "danger" then
		lead = git.glyph("close-circle", "danger")
	elseif outcome == "neutral" then
		lead = git.glyph(progress.ProgressRing { size = 16, tone = "neutral", label = locale.s("ds.git.running") }, nil)
	elseif outcome == "none" then
		lead = git.glyph("minus", nil)
	else
		lead = git.glyph("check-circle", "success")
	end
	local rows: { Node } = {}
	local function rule()
		table.insert(rows, ui.div { h = 1, w_full = true, shrink = 0, bg = "$wavex.settings.rule", aria_hidden = true })
	end
	for _, c in list do
		rule()
		table.insert(rows, CheckRow { c = c, shown = props.shown, say = props.say, log = props.log, load = props.load })
	end
	if #list == 0 and props.empty then
		rule()
		table.insert(rows, ui.div { w_full = true, px = "$space.3", py = "$space.3", ui.text { props.empty, wrap = true, text_size = "$font.size.sm", color = "$text.secondary" } })
	end
	local header = ui.button {
		id = "checks-head",
		label = if called
			then locale.t("ds.git.checks_label_called", { summary = summary, called = called })
			else locale.t("ds.git.checks_label", { summary = summary }),
		expanded = open,
		grow = 1,
		min_w = 0,
		h = "$wavex.settings.row",
		pl = "$space.3",
		pr = "$space.3",
		gap = "$space.3",
		items = "center",
		cursor = "pointer",
		bg = "#00000000",
		hover = { bg = "$hover" },
		active = { bg = "#00000000" },
		focus = { border = 0 },
		on_click = function()
			open:set(not open:peek())
		end,
		lead,
		ui.column {
			grow = 1,
			min_w = 0,
			items = "start",
			gap = "$wavex.space.hair",
			ui.text { locale.t("ds.git.checks"), text_size = "$font.size.md", line_height = "$font.line.md", weight = "$font.weight.medium", color = "$text.primary" },
			FadeText {
				if called then `{summary} · {called}` else summary,
				literal = true,
				w_full = true,
				text_size = "$font.size.sm",
				line_height = "$font.line.sm",
				color = "$text.secondary",
			},
		},
	}
	-- The fold sits on the right edge, as in the rows under it; Re-run stands before it.
	local fold = ui.row {
		shrink = 0,
		h = "$wavex.settings.row",
		pl = "$space.3",
		pr = "$space.3",
		items = "center",
		cursor = "pointer",
		aria_hidden = true,
		on_click = function()
			open:set(not open:peek())
		end,
		git.chevron(function(): number
			return git.fold_angle(open:get())
		end, 16, 200),
	}
	local rerun = if props.rerun and outcome == "danger"
		then ui.div {
			shrink = 0,
			Button {
				function(): string
					return props.say(if props.rerunning and props.rerunning() then "rerunning" else "rerun")
				end,
				tone = "secondary",
				size = "sm",
				busy = props.rerunning,
				disabled = props.rerunning,
				on_click = props.rerun,
			},
		}
		else nil
	return ui.column {
		id = props.id,
		w_full = true,
		rounded = git.RADIUS,
		bg = material.pick("$wavex.settings.tint", "$wavex.settings.card"),
		border = git.EDGE,
		border_color = "$wavex.settings.edge",
		overflow = "hidden",
		ui.row { w_full = true, items = "center", header, rerun, fold },
		ui.column {
			id = "checks-body",
			w_full = true,
			overflow = "hidden",
			layout = "height",
			layout_clip = true,
			layout_duration = 200,
			layout_ease = "outQuart",
			ui.show(open, ui.column { w_full = true, table.unpack(rows) }),
		},
	}
end

return M
