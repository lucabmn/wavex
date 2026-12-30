--!strict
-- A person's own review of a pull request, gathered before it is sent:
-- a line comment goes out now or waits in the review; the review ends
-- with a summary and Comment, Request changes or Approve. Words come from
-- the caller's `say`; nothing here talks to GitHub.

local Inline = require("@self/inline_block")
local comment = require("@self/comment")
local TextArea = require("@self/text_area")
local Button = require("@self/button")
local RadioGroup = require("@self/radio")
local material = require("@self/material")

local M = {}

export type Say = (key: string, args: { [string]: any }?) -> string

export type LineProps = {
	inset: any?,
	joined: boolean?,
	reveal: any?,
	location: string,
	value: State<string>,
	say: Say,
	-- A review is already under way: then adding to it is the first choice.
	reviewing: () -> boolean,
	on_add: (text: string) -> (),
	on_now: (text: string) -> (),
	on_cancel: () -> (),
}

-- A comment on a line, sent now or kept for the review.
function M.LineComposer(props: LineProps): Node
	local say = props.say
	local function empty(): boolean
		return string.match(props.value:get(), "%S") == nil
	end
	local function take(): string?
		local text = props.value:peek()
		if string.match(text, "%S") == nil then
			return nil
		end
		return text
	end
	local function add()
		local text = take()
		if text then
			props.on_add(text)
		end
	end
	local function now()
		local text = take()
		if text then
			props.on_now(text)
		end
	end
	return Inline.InlineBlock {
		inset = props.inset,
		joined = props.joined,
		reveal = props.reveal,
		ui.row { w_full = true, min_w = 0, comment.Location(props.location) },
		TextArea {
			value = props.value,
			name = say("comment"),
			placeholder = say("placeholder"),
			rows = 3,
			max_rows = 10,
			w_full = true,
			autofocus = true,
			on_submit = function()
				add()
			end,
			on_key = function(e: any): boolean?
				if e.key == "Escape" then
					props.on_cancel()
					return true
				end
				return nil
			end,
		},
		ui.row {
			w_full = true,
			gap = "$space.2",
			items = "center",
			justify = "end",
			flex_wrap = true,
			Button { say("cancel"), tone = "ghost", size = "sm", on_click = props.on_cancel },
			Button { say("comment_now"), tone = "secondary", size = "sm", disabled = empty, on_click = now },
			Button {
				function(): string
					return say(if props.reviewing() then "add_to_review" else "start_review")
				end,
				size = "sm",
				disabled = empty,
				on_click = add,
			},
		},
	}
end

export type FinishProps = {
	id: string?,
	-- Comments waiting in the review.
	count: () -> number,
	body: State<string>,
	event: State<string>,
	-- Approve and Request changes aren't offered on one's own pull request.
	verdicts: boolean,
	busy: () -> boolean,
	said: () -> string?,
	say: Say,
	on_submit: (event: string, body: string) -> (),
	on_discard: () -> (),
	-- Show the whole form at once instead of the one-line summary.
	open: State<boolean>,
}

-- The review in progress: a line that says how many comments wait, and,
-- opened, the summary and the verdict it goes out with.
M.Finish = ui.component(function(props: FinishProps): Node
	local say = props.say
	local confirming = ui.use_state(false)
	local options: { any } = { { value = "COMMENT", label = say("as_comment"), description = say("as_comment_body") } }
	if props.verdicts then
		table.insert(options, { value = "APPROVE", label = say("as_approve"), description = say("as_approve_body") })
		table.insert(options, { value = "REQUEST_CHANGES", label = say("as_changes"), description = say("as_changes_body") })
	end
	local function submit()
		local e = props.event:peek()
		local body = props.body:peek()
		if e == "REQUEST_CHANGES" and string.match(body, "%S") == nil then
			return
		end
		props.on_submit(e, body)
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
			ui.text {
				function(): string
					return say("waiting", { n = props.count() })
				end,
				text_size = "$font.size.sm",
				color = "$text.secondary",
			},
		},
		ui.show(function(): boolean
			return not props.open:get()
		end, Button {
			say("finish"),
			size = "sm",
			on_click = function()
				props.open:set(true)
			end,
		}),
	}
	local form = ui.show(props.open, ui.column {
		w_full = true,
		gap = "$space.3",
		TextArea {
			value = props.body,
			name = say("summary"),
			placeholder = say("summary_placeholder"),
			rows = 3,
			max_rows = 10,
			w_full = true,
		},
		RadioGroup { value = props.event, label = say("verdict"), options = options },
		ui.show(function(): boolean
			return props.said() ~= nil
		end, ui.text {
			function(): string
				return props.said() or ""
			end,
			wrap = true,
			text_size = "$font.size.sm",
			color = "$wavex.tone.danger.ink",
		}),
		ui.presence(function(): string
			return if confirming:get() then "confirm" else "act"
		end, function(key: string): Node
			if key == "confirm" then
				return ui.row {
					w_full = true,
					gap = "$space.2",
					items = "center",
					ui.text { say("discard_ask"), grow = 1, min_w = 0, wrap = true, text_size = "$font.size.sm", color = "$text.secondary" },
					Button {
						say("keep"),
						tone = "ghost",
						size = "sm",
						on_click = function()
							confirming:set(false)
						end,
					},
					Button {
						say("discard"),
						tone = "danger",
						size = "sm",
						on_click = function()
							confirming:set(false)
							props.on_discard()
						end,
					},
				}
			end
			return ui.row {
				w_full = true,
				gap = "$space.2",
				items = "center",
				Button {
					say("discard"),
					tone = "ghost",
					size = "sm",
					flush = "start",
					disabled = props.busy,
					on_click = function()
						confirming:set(true)
					end,
				},
				ui.div { grow = 1 },
				Button {
					say("later"),
					tone = "ghost",
					size = "sm",
					on_click = function()
						props.open:set(false)
					end,
				},
				Button {
					function(): string
						return say(if props.busy() then "submitting" else "submit")
					end,
					size = "sm",
					busy = props.busy,
					disabled = function(): boolean
						if props.busy() then
							return true
						end
						return props.event:get() == "REQUEST_CHANGES" and string.match(props.body:get(), "%S") == nil
					end,
					on_click = submit,
				},
			}
		end, { w_full = true }),
	})
	return ui.column {
		id = props.id,
		class = "pr-review-finish",
		w_full = true,
		gap = "$space.3",
		px = "$space.4",
		py = "$space.3",
		rounded = "$radius.xl",
		bg = material.pick("$wavex.settings.tint", "$wavex.settings.card"),
		border = 1,
		border_color = "$wavex.settings.edge",
		role = "group",
		label = say("title"),
		head,
		form,
	}
end)

return M
