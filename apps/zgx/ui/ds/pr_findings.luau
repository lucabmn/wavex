--!strict
-- What an agent found reviewing a pull request: a review to start, one that
-- runs, and its findings by severity, each with where it is and what can be
-- done with it (hand it to a chat, post it on GitHub, dismiss it with a
-- reason). The same finding draws in the diff, on its line. Words come from
-- the caller's `say`; nothing here talks to an engine or to GitHub.

local Icon = require("@self/icon")
local IconButton = require("@self/icon_button").IconButton
local Menu = require("@self/menu")
local Tooltip = require("@self/tooltip")
local Button = require("@self/button")
local TextField = require("@self/text_field")
local Inline = require("@self/inline_block")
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

local GLYPH: { [string]: string } = { high = "danger-triangle", medium = "info-circle", low = "minus" }

-- The severity as a glyph in its tone; the word is its name and tooltip.
local function severity(f: Finding, say: Say): Node
	local word = say(`severity.{f.severity}`)
	return ui.div {
		shrink = 0,
		items = "center",
		justify = "center",
		label = word,
		role = "img",
		tooltip = Tooltip { word },
		Icon {
			name = (GLYPH[f.severity] or "minus") :: any,
			size = 14,
			color = `$wavex.tone.{TONE[f.severity] or "neutral"}.ink`,
		},
	}
end

-- One finding on one line: severity, title, where. A click unfolds why and a
-- suggestion; what can be done with it is in its "⋯" menu. `inline` draws it
-- on its line in a diff, unfolded and without the place.
M.Card = ui.component(function(props: { f: Finding, say: Say, actions: Actions, render: ((text: string) -> Node)?, inline: boolean? }): Node
	local f, say, a = props.f, props.say, props.actions
	local unfolded = ui.use_state(props.inline == true)
	local dismissing = ui.use_state(false)
	local menu = ui.use_state(false)
	local why = ui.use_state("")
	local done = f.state ~= "open"
	local function busy(): string?
		return a.busy(f.id)
	end
	local function pick(run: () -> ()): () -> ()
		return function()
			menu:set(false)
			run()
		end
	end
	local meta: { string } = {}
	if f.category and f.category ~= "" then
		table.insert(meta, say(`category.{f.category}`))
	end
	if f.confidence == "investigate" then
		table.insert(meta, say("investigate"))
	end
	local entries: { Node } = {}
	if done then
		table.insert(entries, Menu.Row { role = "menuitem", icon = "restart", label = say("reopen"), on_click = pick(function()
			a.on_reopen(f)
		end) })
	else
		table.insert(entries, Menu.Row { role = "menuitem", icon = "chat-round-line", label = say("send"), on_click = pick(function()
			a.on_send(f)
		end) })
		if a.on_post then
			table.insert(entries, Menu.Row { role = "menuitem", icon = "upload-minimalistic", label = say("post"), on_click = pick(function()
				(a.on_post :: any)(f)
			end) })
		end
	end
	if a.on_show and not props.inline then
		table.insert(entries, Menu.Row { role = "menuitem", icon = "file-diff", label = say("show"), on_click = pick(function()
			(a.on_show :: any)(f)
		end) })
	end
	if not done then
		table.insert(entries, Menu.Row { role = "menuitem", icon = "close-circle", label = say("dismiss_more"), on_click = pick(function()
			why:set("")
			unfolded:set(true)
			dismissing:set(true)
		end) })
	end
	local trigger = IconButton {
		icon = "more-horizontal",
		label = say("more", { title = f.title }),
		tooltip = say("more_tip"),
		size = "md",
		tone = "quiet",
		lit = function(): boolean
			return menu:get()
		end,
		disabled = function(): boolean
			return busy() ~= nil
		end,
		on_click = function()
			menu:set(not menu:peek())
		end,
	}
	-- Where it is, or what became of it; a reason stays for the unfolded part.
	local detail = if done then say(`state.{f.state}`) elseif props.inline then nil else M.where(f)
	local line = ui.row {
		w_full = true,
		h = "$wavex.settings.line",
		px = if props.inline then 0 else "$space.3",
		gap = "$space.2",
		items = "center",
		shrink = 0,
		ui.button {
			grow = 1,
			min_w = 0,
			h = "100%",
			p = 0,
			bg = "#00000000",
			hover = { bg = "#00000000" },
			active = { bg = "#00000000" },
			cursor = "pointer",
			gap = "$space.2",
			items = "center",
			label = say("finding_label", { severity = say(`severity.{f.severity}`), title = f.title }),
			expanded = function(): boolean
				return unfolded:get()
			end,
			on_click = function()
				unfolded:set(not unfolded:peek())
				if not unfolded:peek() then
					dismissing:set(false)
				end
			end,
			severity(f, say),
			ui.text {
				f.title,
				literal = true,
				grow = 1,
				min_w = 0,
				truncate = true,
				weight = "$font.weight.medium",
				color = if done then "$text.tertiary" else "$text.primary",
			},
			if detail
				then ui.text {
					detail,
					literal = not done,
					shrink = 1,
					min_w = 0,
					max_w = "45%",
					truncate = true,
					font = if done then nil else "$font.mono",
					text_size = "$font.size.sm",
					color = "$text.tertiary",
				}
				else nil,
		},
		ui.show(function(): boolean
			return busy() ~= nil
		end, function(): Node
			return progress.ProgressRing {
				size = 14,
				tone = "neutral",
				label = function(): string
					local what = busy()
					return if what then say(`{what}_busy`) else ""
				end,
			}
		end),
		ui.menu(Menu.panel {
			open = menu,
			anchor = trigger,
			placement = { side = "bottom", align = "end", offset = 4 },
			w = 220,
			ui.column { w_full = true, p = "$space.1", gap = "$wavex.list.gap", table.unpack(entries) },
		}),
	}
	local function folded(): Node
		local inner: { Node } = {}
		if done and f.state == "irrelevant" and f.reason and f.reason ~= "" then
			table.insert(inner, ui.text { say("state.irrelevant_why", { why = f.reason }), wrap = true, text_size = "$font.size.sm", color = "$text.tertiary" })
		end
		if f.body and f.body ~= "" then
			table.insert(inner, if props.render then props.render(f.body) else ui.text { f.body, literal = true, wrap = true, text_size = "$font.size.sm", color = "$text.secondary" })
		end
		if f.suggestion and f.suggestion ~= "" and not done then
			table.insert(inner, ui.column {
				w_full = true,
				px = "$space.3",
				py = "$space.2",
				rounded = "$radius.md",
				bg = "$wavex.secondary.bg",
				ui.text { f.suggestion, literal = true, font = "$font.mono", text_size = "$font.size.xs", line_height = "$font.line.sm", color = "$text.secondary", wrap = true },
			})
		end
		if #meta > 0 then
			table.insert(inner, ui.text { table.concat(meta, " · "), text_size = "$font.size.sm", color = "$text.tertiary" })
		end
		table.insert(inner, ui.show(function(): boolean
			return dismissing:get()
		end, ui.row {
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
		}))
		return ui.column {
			w_full = true,
			gap = "$space.2",
			-- Under the title, past the glyph.
			pl = if props.inline then "$space.6" else ui.raw(12 + 14 + 8, "the row's side, the glyph and its gap, so it starts under the title"),
			pr = if props.inline then 0 else "$space.3",
			pb = "$space.3",
			table.unpack(inner),
		}
	end
	return ui.column {
		class = "pr-finding",
		w_full = true,
		role = "group",
		label = say("finding_label", { severity = say(`severity.{f.severity}`), title = f.title }),
		line,
		ui.show(function(): boolean
			return unfolded:get()
		end, folded),
	}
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

-- The "⋯" beside Review again: whether the project's pull requests are reviewed on their own.
local AutoMenu = ui.component(function(props: { auto: State<string>, say: Say }): Node
	local say = props.say
	local open = ui.use_state(false)
	local trigger = IconButton {
		icon = "more-horizontal",
		label = say("review_more"),
		tooltip = say("review_more"),
		size = "md",
		tone = "quiet",
		lit = function(): boolean
			return open:get()
		end,
		on_click = function()
			open:set(not open:peek())
		end,
	}
	local rows: { Node } = { Menu.Heading { say("auto_label"), first = true } }
	for _, v in { "off", "once", "everyPush" } do
		table.insert(rows, Menu.Row {
			role = "menuitemradio",
			label = say(`auto.{v}`),
			checked = function(): boolean
				return props.auto:get() == v
			end,
			on_click = function()
				open:set(false)
				props.auto:set(v)
			end,
		})
	end
	return ui.row {
		shrink = 0,
		ui.menu(Menu.panel {
			open = open,
			anchor = trigger,
			placement = { side = "bottom", align = "end", offset = 4 },
			w = 200,
			ui.column { w_full = true, p = "$space.1", gap = "$wavex.list.gap", table.unpack(rows) },
		}),
	}
end)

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
		min_h = "$wavex.settings.row",
		px = "$space.3",
		py = "$space.2",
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
		-- Sending the high findings, when there are any, then reviewing again.
		ui.presence(function(): string
			local r = latest()
			local n = if r and props.on_send_high then #M.open_high(r.findings) else 0
			return tostring(n)
		end, function(key: string): Node
			local n = tonumber(key) or 0
			if n == 0 then
				return ui.div {}
			end
			return Button {
				say("send_high", { n = n }),
				tone = "secondary",
				size = "sm",
				on_click = function()
					local r = latest()
					if r and props.on_send_high then
						props.on_send_high(M.open_high(r.findings))
					end
				end,
			}
		end, { shrink = 0 }),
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
				tone = "secondary",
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
		end, { shrink = 0 }),
		-- Reviewing on its own is a choice of the project's, in the menu.
		if props.auto then AutoMenu { auto = props.auto, say = say } else nil,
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
		local said = r.summary and r.summary ~= "" and r.state == "done"
		local clean = r.state == "done" and #r.findings == 0
		-- What the agent thought, on one line; the whole of it in the tooltip.
		if said or clean then
			local words = if said then r.summary :: string else say("clean")
			table.insert(items, ui.row {
				w_full = true,
				px = "$space.3",
				pb = "$space.3",
				ui.text {
					words,
					literal = said,
					grow = 1,
					min_w = 0,
					truncate = true,
					text_size = "$font.size.sm",
					color = "$text.secondary",
					tooltip = if said then Tooltip { words } else nil,
				},
			})
		end
		for _, f in M.sorted(r.findings) do
			table.insert(items, ui.div { h = 1, w_full = true, shrink = 0, bg = "$wavex.settings.rule", aria_hidden = true })
			table.insert(items, M.Card { f = f, say = say, actions = props.actions, render = props.render })
		end
		return ui.column { w_full = true, table.unpack(items) }
	end, { w_full = true })
	return ui.column {
		id = props.id,
		class = "pr-findings",
		w_full = true,
		overflow = "hidden",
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
