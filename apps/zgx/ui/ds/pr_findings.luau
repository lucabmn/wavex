--!strict
-- What an agent found reviewing a pull request: a review to start, one that
-- runs, and its findings by severity, each with where it is and what can be
-- done with it (hand it to a chat, post it on GitHub, dismiss it with a
-- reason). The same finding draws in the diff, on its line. Words come from
-- the caller's `say`; nothing here talks to an engine or to GitHub.

local Badge = require("@self/badge")
local Button = require("@self/button")
local TextField = require("@self/text_field")
local Select = require("@self/select")
local Inline = require("@self/inline_block")
local comment = require("@self/comment")
local material = require("@self/material")
local progress = require("@self/progress")

local M = {}

export type Say = (key: string, args: { [string]: any }?) -> string

export type Finding = {
	id: string,
	file: string,
	line: number?,
	end_line: number?,
	side: string?,
	severity: string, -- "high" | "medium" | "low"
	category: string?,
	confidence: string?, -- "confirmed" | "investigate"
	title: string,
	body: string?,
	suggestion: string?,
	state: string, -- "open" | "sent" | "resolved" | "irrelevant"
	reason: string?,
}

export type Review = {
	id: string,
	state: string, -- "running" | "done" | "failed" | "cancelled"
	trigger: string?,
	started_at: number?,
	finished_at: number?,
	summary: string?,
	error: string?,
	head_sha: string?,
	findings: { Finding },
}

export type Actions = {
	-- What runs for a finding now ("send", "post", "dismiss", "reopen"), by id.
	busy: (id: string) -> string?,
	on_send: (f: Finding) -> (),
	-- Nil when it can't be posted (no line on the pull request's diff).
	on_post: ((f: Finding) -> ())?,
	on_dismiss: (f: Finding, reason: string) -> (),
	on_reopen: (f: Finding) -> (),
	-- Show the finding's place in the diff.
	on_show: ((f: Finding) -> ())?,
}

local TONE: { [string]: string } = { high = "danger", medium = "warning", low = "neutral" }
local RANK: { [string]: number } = { high = 1, medium = 2, low = 3 }

function M.where(f: Finding): string
	if f.line and f.end_line and f.end_line ~= f.line then
		return `{f.file}:{f.line}–{f.end_line}`
	end
	return if f.line then `{f.file}:{f.line}` else f.file
end

-- Open findings first, by severity, then the rest in the same order.
function M.sorted(list: { Finding }): { Finding }
	local out = table.clone(list)
	local at: { [string]: number } = {}
	for i, f in list do
		at[f.id] = i
	end
	table.sort(out, function(a: Finding, b: Finding): boolean
		local oa, ob = a.state == "open", b.state == "open"
		if oa ~= ob then
			return oa
		end
		local ra, rb = RANK[a.severity] or 4, RANK[b.severity] or 4
		if ra ~= rb then
			return ra < rb
		end
		return at[a.id] < at[b.id]
	end)
	return out
end

function M.open_high(list: { Finding }): { Finding }
	local out: { Finding } = {}
	for _, f in list do
		if f.state == "open" and f.severity == "high" then
			table.insert(out, f)
		end
	end
	return out
end

local function severity(f: Finding, say: Say): Node
	return Badge.Badge {
		say(`severity.{f.severity}`),
		tone = (TONE[f.severity] or "neutral") :: any,
		icon = if f.severity == "high" then "danger-triangle" elseif f.severity == "medium" then "info-circle" else "minus",
		size = "sm",
	}
end

-- One finding: what, where, why, and its actions; `inline` draws it on its line in a diff.
M.Card = ui.component(function(props: { f: Finding, say: Say, actions: Actions, render: ((text: string) -> Node)?, inline: boolean? }): Node
	local f, say, a = props.f, props.say, props.actions
	local dismissing = ui.use_state(false)
	local why = ui.use_state("")
	local done = f.state ~= "open"
	local meta: { string } = {}
	if f.category and f.category ~= "" then
		table.insert(meta, say(`category.{f.category}`))
	end
	if f.confidence == "investigate" then
		table.insert(meta, say("investigate"))
	end
	local function busy(): string?
		return a.busy(f.id)
	end
	local function act(label: string, what: string, run: () -> (), tone: string?): Node
		return Button {
			function(): string
				return if busy() == what then say(`{what}_busy`) else label
			end,
			tone = (tone or "ghost") :: any,
			size = "sm",
			busy = function(): boolean
				return busy() == what
			end,
			disabled = function(): boolean
				return busy() ~= nil
			end,
			on_click = run,
		}
	end
	local actions: Node = if done
		then ui.row {
			w_full = true,
			gap = "$space.2",
			items = "center",
			ui.text {
				if f.state == "irrelevant" and f.reason and f.reason ~= "" then say("state.irrelevant_why", { why = f.reason }) else say(`state.{f.state}`),
				grow = 1,
				min_w = 0,
				wrap = true,
				text_size = "$font.size.sm",
				color = "$text.tertiary",
			},
			act(say("reopen"), "reopen", function()
				a.on_reopen(f)
			end),
		}
		else ui.presence(function(): string
			return if dismissing:get() then "why" else "act"
		end, function(key: string): Node
			if key == "why" then
				return ui.row {
					w_full = true,
					gap = "$space.2",
					items = "center",
					ui.div {
						grow = 1,
						min_w = 0,
						TextField {
							value = why,
							name = say("dismiss_reason"),
							placeholder = say("dismiss_placeholder"),
							size = "sm",
							w_full = true,
							autofocus = true,
							on_commit = function()
								dismissing:set(false)
								a.on_dismiss(f, why:peek())
							end,
						} :: any,
					},
					Button {
						say("cancel"),
						tone = "ghost",
						size = "sm",
						on_click = function()
							dismissing:set(false)
						end,
					},
					Button {
						say("dismiss"),
						tone = "secondary",
						size = "sm",
						on_click = function()
							dismissing:set(false)
							a.on_dismiss(f, why:peek())
						end,
					},
				}
			end
			local row: { any } = { w_full = true, gap = "$space.1", items = "center", flex_wrap = true, ml = ui.raw(-10, "a small ghost button's padding, so its words line up with the text") }
			table.insert(row, act(say("send"), "send", function()
				a.on_send(f)
			end))
			if a.on_post then
				table.insert(row, act(say("post"), "post", function()
					(a.on_post :: any)(f)
				end))
			end
			table.insert(row, Button {
				say("dismiss"),
				tone = "ghost",
				size = "sm",
				disabled = function(): boolean
					return busy() ~= nil
				end,
				on_click = function()
					why:set("")
					dismissing:set(true)
				end,
			})
			return ui.row(row)
		end, { w_full = true })
	local location = if props.inline
		then nil
		else ui.button {
			p = 0,
			bg = "#00000000",
			hover = { bg = "$hover" },
			active = { bg = "#00000000" },
			rounded = "$radius.sm",
			cursor = if a.on_show then "pointer" else "default",
			label = say("show_in_diff", { where = M.where(f) }),
			disabled = a.on_show == nil,
			on_click = function()
				if a.on_show then
					a.on_show(f)
				end
			end,
			comment.Location(M.where(f)),
		}
	local body: { Node } = {
		ui.row {
			w_full = true,
			gap = "$space.2",
			items = "center",
			severity(f, say),
			ui.text { f.title, literal = true, grow = 1, min_w = 0, wrap = true, weight = "$font.weight.medium", color = if done then "$text.secondary" else "$text.primary" },
		},
	}
	if location or #meta > 0 then
		table.insert(body, ui.row {
			w_full = true,
			gap = "$space.2",
			items = "center",
			flex_wrap = true,
			location,
			if #meta > 0 then ui.text { table.concat(meta, " · "), text_size = "$font.size.sm", color = "$text.tertiary" } else nil,
		})
	end
	if not done and f.body and f.body ~= "" then
		table.insert(body, if props.render then props.render(f.body) else ui.text { f.body, literal = true, wrap = true, text_size = "$font.size.sm", color = "$text.secondary" })
	end
	if not done and f.suggestion and f.suggestion ~= "" then
		table.insert(body, ui.column {
			w_full = true,
			px = "$space.3",
			py = "$space.2",
			rounded = "$radius.md",
			bg = "$wavex.secondary.bg",
			ui.text { f.suggestion, literal = true, font = "$font.mono", text_size = "$font.size.xs", line_height = "$font.line.sm", color = "$text.secondary", wrap = true },
		})
	end
	table.insert(body, actions)
	local card = ui.column {
		class = "pr-finding",
		w_full = true,
		gap = "$space.2",
		role = "group",
		label = say("finding_label", { severity = say(`severity.{f.severity}`), title = f.title }),
		table.unpack(body),
	}
	return card
end)

export type Props = {
	id: string?,
	-- Newest first; the first is shown.
	reviews: () -> { Review },
	say: Say,
	actions: Actions,
	render: ((text: string) -> Node)?,
	-- Nil while a review can't be started (no engine for it on this device).
	on_start: (() -> ())?,
	on_cancel: ((r: Review) -> ())?,
	on_send_high: ((list: { Finding }) -> ())?,
	starting: () -> boolean,
	-- Auto-review for the project: "off" | "once" | "everyPush"; nil hides the choice.
	auto: State<string>?,
	-- "2 minutes ago" for a time in ms.
	ago: (ms: number) -> string,
}

M.Panel = ui.component(function(props: Props): Node
	local say = props.say
	local function latest(): Review?
		return props.reviews()[1]
	end
	local function status(): string
		local r = latest()
		if not r then
			return say("none")
		elseif r.state == "running" then
			return say("running", { when = if r.started_at then props.ago(r.started_at) else "" })
		elseif r.state == "failed" then
			return say("failed", { why = r.error or "" })
		elseif r.state == "cancelled" then
			return say("cancelled")
		end
		local open = 0
		for _, f in r.findings do
			open += if f.state == "open" then 1 else 0
		end
		return say("done", { n = #r.findings, open = open, when = if r.finished_at then props.ago(r.finished_at) else "" })
	end
	local head = ui.row {
		w_full = true,
		gap = "$space.3",
		items = "center",
		ui.column {
			grow = 1,
			min_w = 0,
			gap = "$wavex.space.hair",
			ui.text { say("title"), weight = "$font.weight.medium", color = "$text.primary" },
			ui.row {
				w_full = true,
				gap = "$space.2",
				items = "center",
				ui.show(function(): boolean
					local r = latest()
					return r ~= nil and r.state == "running"
				end, progress.ProgressRing { size = 14, tone = "neutral", label = say("running_label") }),
				ui.text {
					status,
					grow = 1,
					min_w = 0,
					wrap = true,
					text_size = "$font.size.sm",
					color = function(): string
						local r = latest()
						return if r and r.state == "failed" then "$wavex.tone.danger.ink" else "$text.secondary"
					end,
				},
			},
		},
		-- The choice says what it is about: "Auto review  [Once]".
		if props.auto
			then ui.row {
				gap = "$space.2",
				items = "center",
				shrink = 0,
				ui.text { say("auto_label"), text_size = "$font.size.sm", color = "$text.secondary" },
				Select {
					value = props.auto,
					name = say("auto_label"),
					size = "sm",
					options = {
						{ value = "off", label = say("auto.off") },
						{ value = "once", label = say("auto.once") },
						{ value = "everyPush", label = say("auto.everyPush") },
					},
				},
			}
			else nil,
		ui.presence(function(): string
			local r = latest()
			return if r and r.state == "running" then "cancel" else "start"
		end, function(key: string): Node
			if key == "cancel" then
				return Button {
					say("cancel_review"),
					tone = "secondary",
					size = "sm",
					disabled = props.on_cancel == nil,
					on_click = function()
						local r = latest()
						if r and props.on_cancel then
							props.on_cancel(r)
						end
					end,
				}
			end
			return Button {
				function(): string
					return say(if props.starting() then "starting" else if latest() then "review_again" else "review")
				end,
				size = "sm",
				busy = props.starting,
				disabled = function(): boolean
					return props.on_start == nil or props.starting()
				end,
				on_click = function()
					if props.on_start then
						props.on_start()
					end
				end,
			}
		end),
	}
	local findings = ui.presence(function(): string
		local r = latest()
		if not r then
			return ""
		end
		local parts: { string } = { r.id, r.state }
		for _, f in r.findings do
			table.insert(parts, `{f.id}:{f.state}`)
		end
		return table.concat(parts, "|")
	end, function(): Node
		local r = latest()
		if not r then
			return ui.div {}
		end
		local items: { Node } = {}
		if r.summary and r.summary ~= "" and r.state == "done" then
			table.insert(items, ui.text { r.summary, literal = true, wrap = true, text_size = "$font.size.sm", color = "$text.secondary" })
		end
		local high = M.open_high(r.findings)
		if #high > 0 and props.on_send_high then
			table.insert(items, ui.row {
				w_full = true,
				justify = "start",
				Button {
					say("send_high", { n = #high }),
					tone = "secondary",
					size = "sm",
					on_click = function()
						(props.on_send_high :: any)(high)
					end,
				},
			})
		end
		if r.state == "done" and #r.findings == 0 then
			table.insert(items, ui.text { say("clean"), text_size = "$font.size.sm", color = "$text.secondary" })
		end
		for i, f in M.sorted(r.findings) do
			if i > 1 or #items > 0 then
				table.insert(items, ui.div { h = 1, w_full = true, shrink = 0, bg = "$wavex.settings.rule", aria_hidden = true })
			end
			table.insert(items, M.Card { f = f, say = say, actions = props.actions, render = props.render })
		end
		return ui.column { w_full = true, gap = "$space.3", table.unpack(items) }
	end, { w_full = true })
	return ui.column {
		id = props.id,
		class = "pr-findings",
		w_full = true,
		gap = "$space.3",
		px = "$space.4",
		py = "$space.4",
		rounded = "$radius.xl",
		bg = material.pick("$wavex.settings.tint", "$wavex.settings.card"),
		border = 1,
		border_color = "$wavex.settings.edge",
		head,
		ui.show(function(): boolean
			local r = latest()
			return r ~= nil and (r.state == "done" or #r.findings > 0)
		end, findings),
	}
end)

-- A finding on its line in a diff.
function M.Inline(props: { f: Finding, say: Say, actions: Actions, render: ((text: string) -> Node)?, inset: any?, joined: boolean? }): Node
	return Inline.InlineBlock {
		inset = props.inset,
		joined = props.joined,
		M.Card { f = props.f, say = props.say, actions = props.actions, render = props.render, inline = true },
	}
end

return M
