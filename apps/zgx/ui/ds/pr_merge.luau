--!strict
-- The merge control of a pull request: one button that merges the way last
-- used, a menu with the other ways and what else GitHub allows (update the
-- branch, auto-merge, a merge past the rules), and, while GitHub blocks the
-- merge, the reason on the button itself. Words come from the caller's `say`.

local Button = require("@self/button")
local Icon = require("@self/icon")
local Menu = require("@self/menu")
local Glass = require("@self/glass")
local progress = require("@self/progress")

local M = {}

export type Say = (key: string, args: { [string]: any }?) -> string

export type Method = { value: string, label: string, description: string? }

-- What GitHub says of a pull request, in the shape `reason` reads.
export type State = {
	mergeStateStatus: string?,
	mergeable: string?,
	reviewDecision: string?,
	draft: boolean?,
	checks: string?, -- "passing" | "failing" | "pending" | "none"
	base: string?,
	required: number?, -- approving reviews the base branch asks for, when known
	approvals: number?,
}

-- Why GitHub won't merge it yet, worst first, as a word for the button and a
-- kind for the caller: "conflicts", "draft", "changes", "review", "failing",
-- "checks", "behind", "rules", "unknown". Nil when it can merge.
function M.reason(s: State, say: Say): (string?, string?)
	local m = string.upper(s.mergeStateStatus or "")
	local review = string.upper(s.reviewDecision or "")
	local base = s.base or "main"
	if string.upper(s.mergeable or "") == "CONFLICTING" or m == "DIRTY" then
		return say("conflicts", { base = base }), "conflicts"
	end
	if s.draft or m == "DRAFT" then
		return say("draft"), "draft"
	end
	if m == "CLEAN" or m == "UNSTABLE" or m == "HAS_HOOKS" then
		return nil, nil
	end
	if m == "UNKNOWN" or m == "" then
		return say("unknown"), "unknown"
	end
	if review == "CHANGES_REQUESTED" then
		return say("changes"), "changes"
	end
	if review == "REVIEW_REQUIRED" then
		local missing = if s.required and s.required > 0 then math.max(1, s.required - (s.approvals or 0)) else nil
		return if missing then say("reviews_required", { n = missing }) else say("review_required"), "review"
	end
	if s.checks == "failing" then
		return say("failing"), "failing"
	end
	if s.checks == "pending" then
		return say("waiting"), "checks"
	end
	if m == "BEHIND" then
		return say("behind", { base = base }), "behind"
	end
	return say("rules"), "rules"
end

export type Props = {
	methods: { Method },
	method: State<string>,
	-- Why it can't merge now and its kind (both from `reason`), or nil.
	blocked: () -> (string?, string?),
	-- What runs now: "merge", "update", "auto", "force", or nil.
	busy: () -> string?,
	-- GitHub lets this person update the branch from its base.
	update: (boolean | () -> boolean)?,
	-- Auto-merge: "off" when it can be turned on, "on" while on, nil when not offered.
	auto: (() -> string?)?,
	-- This person may merge past the base branch's rules.
	force: boolean?,
	say: Say,
	on_merge: (method: string, force: boolean) -> (),
	on_update: (() -> ())?,
	on_auto: ((enable: boolean, method: string) -> ())?,
	-- Stretch the button to the row (narrow panes).
	stretch: boolean?,
	id: string?,
}

local function read(v: any): any
	return if type(v) == "function" then v() else v
end

M.Merge = ui.component(function(props: Props): Node
	local say = props.say
	local open = ui.use_state(false)
	local confirming = ui.use_state(false)
	local function label_of(value: string): string
		for _, m in props.methods do
			if m.value == value then
				return m.label
			end
		end
		return if props.methods[1] then props.methods[1].label else say("merge")
	end
	local function auto_now(): string?
		return if props.auto then props.auto() else nil
	end
	local function busy(): string?
		return props.busy()
	end
	local function tone(): string
		return if props.blocked() or auto_now() == "on" then "secondary" else "primary"
	end
	local function face_of(t: string): Node
	return Button {
		id = "pr-merge-main",
		tone = t :: any,
		size = "md",
		grow = if props.stretch then 1 else nil,
		rounded = 0,
		disabled = function(): boolean
			return busy() ~= nil or props.blocked() ~= nil
		end,
		busy = function(): boolean
			local b = busy()
			return b == "merge" or b == "force"
		end,
		label = function(): string
			local why = props.blocked()
			if why then
				return say("blocked_label", { why = why })
			end
			return label_of(props.method:get())
		end,
		on_click = function()
			if props.blocked() or busy() then
				return
			end
			confirming:set(false)
			props.on_merge(props.method:peek(), false)
		end,
		ui.show(function(): boolean
			return props.blocked() ~= nil and busy() == nil
		end, Icon {
			name = function(): any
				local _, kind = props.blocked()
				return if kind == "conflicts" or kind == "failing" or kind == "changes" then "danger-triangle" else "clock-circle"
			end,
			size = 16,
		}),
		ui.text {
			function(): string
				local b = busy()
				if b == "merge" or b == "force" then
					return say("merging")
				end
				if b == "update" then
					return say("updating")
				end
				local why = props.blocked()
				if why then
					return if auto_now() == "on" then say("auto_waiting", { why = why }) else why
				end
				return label_of(props.method:get())
			end,
		},
	}
	end
	local function row(o: { label: string, description: string?, icon: string?, danger: boolean?, checked: (() -> boolean)?, run: () -> () }): Node
		return Menu.Row {
			label = o.label,
			description = o.description,
			icon = o.icon :: any,
			danger = o.danger,
			checked = o.checked,
			bare = o.icon == nil,
			role = if o.checked then "menuitemradio" else "menuitem",
			on_click = function()
				open:set(false)
				o.run()
			end,
		}
	end
	local function split_of(t: string): Node
	local chevron = Button {
		id = "pr-merge-more",
		tone = t :: any,
		size = "md",
		icon = true,
		rounded = 0,
		label = say("more"),
		expanded = open,
		disabled = function(): boolean
			return busy() ~= nil
		end,
		on_click = function()
			open:set(not open:peek())
		end,
		Icon { name = "alt-arrow-down", size = 14 },
	}
	local menu = ui.popover(Glass.style({
		open = open,
		anchor = chevron,
		label = say("more"),
		placement = { side = "bottom", align = "end", offset = 4 },
		w = ui.raw(300, "room for a merge way's one-line description"),
		p = 0,
		gap = 0,
		rounded = "$radius.lg",
		build = function(): Node
			local rows: { Node } = {}
			for _, m in props.methods do
				local value = m.value
				table.insert(rows, row {
					label = m.label,
					description = m.description,
					checked = function(): boolean
						return props.method:get() == value
					end,
					run = function()
						props.method:set(value)
					end,
				})
			end
			local extra: { Node } = {}
			if read(props.update) and props.on_update then
				table.insert(extra, row {
					label = say("update"),
					description = say("update_body"),
					run = function()
						(props.on_update :: () -> ())()
					end,
				})
			end
			local auto = auto_now()
			if auto and props.on_auto and (auto == "on" or props.blocked() ~= nil) then
				table.insert(extra, row {
					label = if auto == "on" then say("auto_off") else say("auto_on"),
					description = if auto == "on" then say("auto_off_body") else say("auto_on_body", { method = label_of(props.method:peek()) }),
					run = function()
						(props.on_auto :: any)(auto ~= "on", props.method:peek())
					end,
				})
			end
			if props.force and props.blocked() ~= nil then
				table.insert(extra, row {
					label = say("force"),
					description = say("force_body"),
					danger = true,
					run = function()
						confirming:set(true)
					end,
				})
			end
			local groups: { Node } = { Menu.Group(rows :: any) }
			if #extra > 0 then
				table.insert(groups, Menu.Rule())
				table.insert(groups, Menu.Group(extra :: any))
			end
			return ui.column { w_full = true, table.unpack(groups) }
		end,
	}, "menu"))
	return ui.row {
		class = "pr-merge-split",
		grow = if props.stretch then 1 else nil,
		shrink = 0,
		items = "center",
		rounded = "$radius.lg",
		overflow = "hidden",
		face_of(t),
		ui.div {
			w = 1,
			h = 32,
			shrink = 0,
			py = "$space.2",
			aria_hidden = true,
			bg = if t == "primary" then "$wavex.primary.bg" else "$wavex.secondary.bg",
			ui.div { w = 1, h_full = true, opacity = 0.25, bg = if t == "primary" then "$wavex.primary.text" else "$text.primary" },
		},
		menu,
	}
	end
	local confirm = ui.show(confirming, ui.column {
		id = "pr-merge-confirm",
		w_full = true,
		gap = "$space.2",
		px = "$space.4",
		py = "$space.3",
		rounded = "$radius.lg",
		bg = "$wavex.tone.danger.wash",
		role = "group",
		label = say("force_title"),
		ui.row {
			w_full = true,
			gap = "$space.2",
			items = "start",
			ui.div { pt = 2, color = "$wavex.tone.danger.ink", Icon { name = "danger-triangle", size = 16 } },
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$wavex.space.hair",
				ui.text { say("force_title"), weight = "$font.weight.medium", color = "$text.primary", wrap = true },
				ui.text {
					function(): string
						return say("force_ask", { why = props.blocked() or "", method = label_of(props.method:get()) })
					end,
					text_size = "$font.size.sm",
					color = "$text.secondary",
					wrap = true,
				},
			},
		},
		ui.row {
			w_full = true,
			gap = "$space.2",
			justify = "end",
			Button {
				say("cancel"),
				tone = "ghost",
				size = "sm",
				on_click = function()
					confirming:set(false)
				end,
			},
			Button {
				say("force_yes"),
				tone = "danger",
				size = "sm",
				autofocus = true,
				disabled = function(): boolean
					return busy() ~= nil
				end,
				on_click = function()
					confirming:set(false)
					props.on_merge(props.method:peek(), true)
				end,
			},
		},
	})
	return ui.column {
		id = props.id,
		class = "pr-merge",
		w_full = props.stretch,
		items = if props.stretch then "stretch" else "end",
		gap = "$space.3",
		confirm,
		ui.row {
			w_full = props.stretch,
			gap = "$space.2",
			items = "center",
			justify = "end",
			ui.show(function(): boolean
				return busy() == "update" or busy() == "auto"
			end, progress.ProgressRing { size = 16, tone = "neutral", label = say("working") }),
			ui.presence(tone, split_of, { grow = if props.stretch then 1 else nil, shrink = 0 }),
		},
	}
end)

return M
