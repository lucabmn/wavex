--!strict
-- A chat that looks after its pull request: one quiet line above the
-- composer with the pull request's state, the question whether to look
-- after it, what wakes the chat, and a pause with its reason. `status` is
-- the plain part, also used by the sidebar's chip. Words come from `say`.

local Badge = require("@self/badge")
local Button = require("@self/button")
local IconButton = require("@self/icon_button").IconButton
local Icon = require("@self/icon")
local FadeText = require("@self/fade_text")
local Select = require("@self/select")
local Switch = require("@self/switch")
local Tooltip = require("@self/tooltip")
local Glass = require("@self/glass")

local M = {}

export type Say = (key: string, args: { [string]: any }?) -> string

export type Pr = {
	repo: string?,
	number: number,
	title: string?,
	url: string?,
	state: string?, -- "open" | "draft" | "merged" | "closed"
	head_ref: string?,
	base_ref: string?,
	checks: string?, -- "none" | "pending" | "passing" | "failing"
	failing: { string }?,
	merge: string?, -- "clean" | "conflicts" | "behind" | "blocked" | "unknown"
	review: string?, -- "none" | "required" | "approved" | "changesRequested"
	unresolved: number?,
	ready: boolean?,
}

export type Care = {
	chat_id: string,
	pr: Pr?,
	opened_by_chat: boolean?,
	care: string, -- "ask" | "on" | "off"
	reactions: { checks: string, reviews: string, conflicts: string }?,
	last_wake: { at: number, reason: string }?,
	wakes: number?,
	wake_limit: number?,
	paused: string?, -- nil | "limit" | "closed" | "signedOut" | "offline" | "checkoutChanged" | "checkoutUnavailable"
}

-- The pauses with words of their own; any other says only that it is paused ("paused.other").
local PAUSES = { limit = true, closed = true, signedOut = true, offline = true, checkoutChanged = true, checkoutUnavailable = true }
function M.paused_key(reason: string): string
	return if PAUSES[reason] then `paused.{reason}` else "paused.other"
end

-- Where a pull request stands, worst first: a kind, an icon and its words.
-- Kinds: "merged", "closed", "conflicts", "failing", "changes", "comments",
-- "running", "review", "ready", "draft", "open".
function M.status(pr: Pr, say: Say): (string, string, string)
	local state = pr.state or "open"
	if state == "merged" then
		return "merged", "git-merge", say("status.merged")
	elseif state == "closed" then
		return "closed", "close-circle", say("status.closed")
	end
	if pr.merge == "conflicts" then
		return "conflicts", "danger-triangle", say("status.conflicts", { base = pr.base_ref or "main" })
	end
	if pr.checks == "failing" then
		local names = pr.failing or {}
		local words = if #names == 1 then say("status.failing_one", { name = names[1] })
			elseif #names > 1 then say("status.failing_more", { name = names[1], n = #names - 1 })
			else say("status.failing")
		return "failing", "close-circle", words
	end
	if pr.review == "changesRequested" then
		return "changes", "danger-triangle", say("status.changes")
	end
	if (pr.unresolved or 0) > 0 then
		return "comments", "chat-round-line", say("status.comments", { n = pr.unresolved })
	end
	if pr.checks == "pending" then
		return "running", "clock-circle", say("status.running")
	end
	if state == "draft" then
		return "draft", "pen", say("status.draft")
	end
	if pr.ready then
		return "ready", "check-circle", say("status.ready")
	end
	if pr.review == "required" then
		return "review", "clock-circle", say("status.review")
	end
	if pr.merge == "behind" then
		return "review", "clock-circle", say("status.behind", { base = pr.base_ref or "main" })
	end
	return "open", "pull-request", say("status.open")
end

local TONE: { [string]: string } = {
	conflicts = "danger",
	failing = "danger",
	changes = "warning",
	comments = "warning",
	ready = "success",
	merged = "accent",
}

-- The sidebar's chip: failing, ready and waiting differ by icon and word, not only by colour.
function M.Chip(props: { pr: () -> Pr?, say: Say }): Node
	return ui.presence(function(): string
		local pr = props.pr()
		if not pr then
			return ""
		end
		local kind = M.status(pr, props.say)
		return kind
	end, function(kind: string): Node
		if kind == "" or kind == "open" or kind == "closed" then
			return ui.div {}
		end
		local pr = props.pr() :: Pr
		local _, icon, words = M.status(pr, props.say)
		local short = props.say(`chip.{kind}`)
		return Badge.Badge {
			short,
			class = "pr-care-chip",
			icon = icon :: any,
			tone = (TONE[kind] or "neutral") :: any,
			size = "sm",
			label = props.say("chip_label", { number = pr.number, status = words }),
		}
	end, { shrink = 0 })
end

local REACTIONS = { "checks", "reviews", "conflicts" }

local Settings = ui.component(function(props: { care: () -> Care?, say: Say, on_reactions: (r: { [string]: string }) -> (), on_stop: () -> (), on_review: (() -> ())? }): Node
	local say = props.say
	local open = ui.use_state(false)
	local looking = ui.use_state(true)
	local states: { [string]: State<string> } = {}
	-- What the engine last said for each event: the choices follow it, and only a
	-- choice of the person's own that differs from it is sent.
	local said: { [string]: string } = {}
	local function engine(key: string): string
		local c = props.care()
		return ((c and c.reactions) or {} :: any)[key] or "react"
	end
	for _, key in REACTIONS do
		said[key] = engine(key)
		local s = ui.use_state(said[key])
		states[key] = s
		ui.effect(function()
			local now = engine(key)
			if now ~= said[key] then
				said[key] = now
				s:set(now)
			end
		end)
		ui.effect(function()
			local v = s:get()
			if v ~= said[key] then
				said[key] = v
				local all: { [string]: string } = {}
				for _, k in REACTIONS do
					all[k] = states[k] and states[k]:peek() or "react"
				end
				all[key] = v
				props.on_reactions(all)
			end
		end)
	end
	local trigger = IconButton {
		icon = "settings",
		label = say("settings"),
		size = "sm",
		tone = "quiet",
		lit = open,
		on_click = function()
			open:set(true)
		end,
	}
	return ui.popover(Glass.style({
		open = open,
		anchor = trigger,
		label = say("settings"),
		placement = { side = "top", align = "end", offset = 6 },
		w = ui.raw(300, "an event's name and its choice on one line"),
		p = "$space.3",
		gap = "$space.2",
		rounded = "$radius.lg",
		build = function(): Node
			-- One line per event, its choice beside it; the words of a choice say what it does.
			-- First whether it is looked after at all; turning it off closes this.
			local rows: { Node } = {
				ui.row {
					w_full = true,
					h = "$wavex.menu.row",
					gap = "$space.3",
					items = "center",
					ui.text { say("care_switch"), grow = 1, min_w = 0, truncate = true, text_size = "$font.size.sm", weight = "$font.weight.medium", color = "$text.primary" },
					Switch {
						value = looking,
						label = say("care_switch"),
						on_change = function(on: boolean)
							if not on then
								open:set(false)
								props.on_stop()
							end
						end,
					},
				},
				ui.div { h = 1, w_full = true, my = "$space.1", bg = "$wavex.settings.rule", aria_hidden = true },
				ui.text { say("settings_title"), text_size = "$font.size.xs", weight = "$font.weight.medium", color = "$text.tertiary" },
			}
			for _, key in REACTIONS do
				table.insert(rows, ui.row {
					w_full = true,
					h = "$wavex.menu.row",
					gap = "$space.3",
					items = "center",
					ui.text { say(`event.{key}`), grow = 1, min_w = 0, truncate = true, text_size = "$font.size.sm", color = "$text.primary" },
					Select {
						value = states[key],
						name = say(`event.{key}`),
						size = "sm",
						w = 168,
						options = {
							{ value = "react", label = say("react") },
							{ value = "context", label = say("context") },
							{ value = "ignore", label = say("ignore") },
						},
					},
				})
			end
			-- Stopping is on the line itself; here only what the line has no room for.
			if props.on_review then
				table.insert(rows, ui.div { h = 1, w_full = true, my = "$space.1", bg = "$wavex.settings.rule", aria_hidden = true })
				table.insert(rows, ui.row {
					w_full = true,
					Button {
						say("review"),
						id = "pr-care-review-menu",
						tone = "ghost",
						size = "sm",
						flush = "start",
						on_click = function()
							open:set(false)
							local review = props.on_review
							if review then
								review()
							end
						end,
					},
				})
			end
			return ui.column { w_full = true, gap = "$space.1", table.unpack(rows) }
		end,
	}, "menu"))
end)

export type LineProps = {
	care: () -> Care?,
	say: Say,
	-- "on", "always" or "off" for the question; "on"/"off" later.
	on_care: (care: string) -> (),
	on_resume: () -> (),
	on_reactions: (r: { [string]: string }) -> (),
	on_open: () -> (),
	-- Asks an agent to review the pull request (the PR page shows what it finds).
	on_review: (() -> ())?,
	ago: (ms: number) -> string,
}

-- Turning care on acts at once on what is already wrong (failing checks,
-- conflicts, open threads) unless that event is set to anything but React.
local NOW: { [string]: string } = { failing = "checks", conflicts = "conflicts", comments = "reviews" }

function M.acts_at_once(c: Care): boolean
	if not c.pr then
		return false
	end
	local kind = M.status(c.pr, function(): string
		return ""
	end)
	local event = NOW[kind]
	return event ~= nil and ((c.reactions or {} :: any)[event] or "react") == "react"
end

-- The quiet line above a chat's composer.
function M.Line(props: LineProps): Node
	local say = props.say
	return ui.presence(function(): string
		local c = props.care()
		if not c or not c.pr then
			return ""
		end
		local kind = M.status(c.pr, say)
		return `{c.care}|{c.paused or ""}|{kind}|{c.pr.number}|{c.wakes or 0}`
	end, function(key: string): Node
		if key == "" then
			return ui.div {}
		end
		local c = props.care() :: Care
		local pr = c.pr :: Pr
		local kind, icon, words = M.status(pr, say)
		local tone = TONE[kind]
		local lead = ui.row {
			grow = 1,
			min_w = 0,
			gap = "$space.2",
			items = "center",
			ui.div { shrink = 0, color = if tone then `$wavex.tone.{tone}.ink` else "$text.tertiary", Icon { name = icon :: any, size = 14 } },
			ui.button {
				shrink = 0,
				p = 0,
				bg = "#00000000",
				hover = { bg = "$hover" },
				active = { bg = "#00000000" },
				rounded = "$radius.sm",
				label = say("open_pr", { number = pr.number }),
				on_click = props.on_open,
				ui.text { say("number", { number = pr.number }), tabular = true, text_size = "$font.size.sm", weight = "$font.weight.medium", color = "$text.primary" },
			},
			FadeText { words, literal = true, grow = 1, text_size = "$font.size.sm", color = "$text.secondary" },
		}
		local function off()
			props.on_care("off")
		end
				local trail: { Node } = {}
		if c.care == "ask" then
			table.insert(trail, ui.text { say(if M.acts_at_once(c) then "ask_now" else "ask"), shrink = 0, text_size = "$font.size.sm", color = "$text.primary" })
			table.insert(trail, Button {
				say("yes"),
				size = "xs",
				on_click = function()
					props.on_care("on")
				end,
			})
			table.insert(trail, Button {
				say("always"),
				tone = "secondary",
				size = "xs",
				on_click = function()
					props.on_care("always")
				end,
			})
			table.insert(trail, Button {
				say("no"),
				tone = "ghost",
				size = "xs",
				on_click = function()
					props.on_care("off")
				end,
			})
		elseif c.care == "on" and c.paused then
			table.insert(trail, ui.div { id = "pr-care-paused", shrink = 0, color = "$text.tertiary", Icon { name = "pause-circle", size = 14 } })
			table.insert(trail, ui.text {
				say(M.paused_key(c.paused), { n = c.wake_limit or 5 }),
				shrink = 1,
				min_w = 0,
				text_size = "$font.size.sm",
				color = "$text.secondary",
			})
			if c.paused == "limit" then
				table.insert(trail, Button { say("resume"), tone = "secondary", size = "xs", on_click = props.on_resume })
			end
			table.insert(trail, Settings { care = props.care, say = say, on_reactions = props.on_reactions, on_stop = off, on_review = props.on_review })
		elseif c.care == "on" then
			-- When it last woke, in a word; why in the tooltip. Stopping is in the menu.
			local woke = c.last_wake
			table.insert(trail, ui.text {
				if woke then say("woke_short", { when = props.ago(woke.at) }) else say("watching"),
				id = "pr-care-woke",
				shrink = 1,
				min_w = 0,
				text_size = "$font.size.sm",
				color = "$text.tertiary",
				tooltip = if woke then Tooltip { say(`woke.{woke.reason}`, { when = props.ago(woke.at) }) } else nil,
			})
			table.insert(trail, Settings { care = props.care, say = say, on_reactions = props.on_reactions, on_stop = off, on_review = props.on_review })
		else
			if props.on_review then
				table.insert(trail, Button { say("review"), id = "pr-care-review", tone = "ghost", size = "xs", on_click = props.on_review })
			end
			table.insert(trail, Button {
				say("start"),
				tone = "ghost",
				size = "xs",
				on_click = function()
					props.on_care("on")
				end,
			})
		end
		return ui.row {
			id = "pr-care",
			class = "pr-care",
			w_full = true,
			-- 28 for the line, and 4 off what stands under it (the composer, or a card over it): padding, as a margin collapses through the wrapper a placement puts it in.
			h = 32,
			pb = "$space.1",
			gap = "$space.2",
			items = "center",
			role = "status",
			label = say("line_label", { number = pr.number, status = words }),
			lead,
			ui.row { shrink = 0, gap = "$space.1", items = "center", table.unpack(trail) },
		}
	end, { w_full = true })
end

return M
