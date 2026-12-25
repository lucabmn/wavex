local Button = require("@self/button")
local Icon = require("@self/icon")
local Text = require("@self/text")
local FadeText = require("@self/fade_text")
local material = require("@self/material")
local look = require("@self/look")
local locale = require("@self/locale")

local M = {}

M.TITLEBAR = 40
M.RAIL = 212
local FOOTER = 64
local ROUTE_ROW = 32
local BRAND = 20
-- Setup's controls are a step taller than the app's, and all of a row's are the same.
M.CONTROL_H = 40

export type Rail = {
	steps: () -> { string },
	current: () -> string?,
	label: (id: string) -> string,
	note: (string | Message | () -> string)?,
}
export type FrameProps = { rail: Rail?, [number]: Child }

local function route_row(id: string, rail: Rail): Node
	local function place(): number
		local list = rail.steps()
		local at = table.find(list, rail.current() or "") or 0
		local mine = table.find(list, id) or 0
		return if mine < at then -1 elseif mine == at then 0 else 1
	end
	local here = ui.computed(function(): number
		return if place() == 0 then 1 else 0
	end)
	local passed = ui.computed(function(): number
		return if place() < 0 then 1 else 0
	end)
	return ui.row {
		class = "route-step",
		w_full = true,
		h = ROUTE_ROW,
		shrink = 0,
		px = "$space.3",
		gap = "$space.3",
		items = "center",
		ui.row {
			w = 16,
			h = 16,
			shrink = 0,
			relative = true,
			items = "center",
			justify = "center",
			aria_hidden = true,
			ui.div {
				w = 6,
				h = 6,
				rounded = "$radius.full",
				bg = function(): string
					return if place() == 0 then "$accent" else "$border.strong"
				end,
				opacity = ui.tween(passed, { from = 1, to = 0, duration = 160 }),
				scale = ui.spring(here, { from = 1, to = 1.5, stiffness = 420, damping = 24 }),
			},
			ui.row {
				absolute = true,
				left = 0,
				right = 0,
				top = 0,
				bottom = 0,
				items = "center",
				justify = "center",
				color = "$text.tertiary",
				opacity = ui.tween(passed, { from = 0, to = 1, duration = 160 }),
				Icon { name = "check", size = 12 },
			},
		},
		FadeText {
			function(): string
				return rail.label(id)
			end,
			text_size = "$font.size.md",
			line_height = "$font.line.md",
			weight = "$font.weight.medium",
			color = function(): string
				local p = place()
				return if p == 0 then "$text.primary" elseif p < 0 then "$text.secondary" else "$text.tertiary"
			end,
		},
	}
end

local function route(rail: Rail): Node
	local function at(): number?
		return table.find(rail.steps(), rail.current() or "")
	end
	local offset = ui.computed(function(): number
		return ((at() or 1) - 1) * ROUTE_ROW
	end)
	local on_route = ui.computed(function(): number
		return if at() then 1 else 0
	end)
	return ui.column {
		id = "route",
		w_full = true,
		relative = true,
		ui.div {
			absolute = true,
			left = 0,
			right = 0,
			top = 0,
			h = ROUTE_ROW,
			rounded = "$radius.lg",
			bg = "$wavex.selected.flat.bg",
			pointer_events = "none",
			aria_hidden = true,
			y = ui.spring(offset, { stiffness = 380, damping = 34 }),
			opacity = ui.tween(on_route, { from = 0, to = 1, duration = 160 }),
		},
		ui.each(ui.computed(rail.steps), function(id: string): Node
			return route_row(id, rail)
		end, {
			key = function(id: string): string
				return id
			end,
			w_full = true,
			animate = { duration = 220, ease = "outCubic" },
			enter = { opacity = { 0, 1 }, duration = 160 },
			exit = { opacity = 0, duration = 100 },
		}),
	}
end

local function rail(props: Rail): Node
	local mac = ui.shared("platform", ""):peek() == "macos"
	return ui.column {
		id = "rail",
		w = M.RAIL,
		h_full = true,
		shrink = 0,
		px = "$space.3",
		pb = "$space.5",
		bg = material.pick("$wavex.sidebar.tint", "$wavex.sidebar.solid"),
		border = 1,
		border_sides = { 0, 1, 0, 0 },
		border_color = "$border.subtle",
		ui.div { h = if mac then M.TITLEBAR else BRAND, w_full = true, shrink = 0 },
		ui.row {
			h = ROUTE_ROW,
			shrink = 0,
			px = "$space.3",
			gap = "$space.2",
			items = "center",
			ui.svg { src = "assets/icons/wavex-mark.svg", w = BRAND, h = BRAND, shrink = 0 },
			Text { "Wavex", style = "heading" },
		},
		ui.div { h = BRAND, w_full = true, shrink = 0 },
		route(props),
		ui.div { grow = 1, min_h = 0 },
		if props.note
			then ui.text {
				props.note,
				px = "$space.3",
				wrap = true,
				text_size = "$font.size.sm",
				line_height = "$font.line.sm",
				color = "$text.tertiary",
			}
			else nil,
	}
end

function M.Frame(props: FrameProps): Node
	local frosted = ui.computed(function(): number
		return if material.see_through() then 1 else 0
	end)
	local pane: { [any]: any } = { id = "pane", grow = 1, min_w = 0, h_full = true, relative = true }
	for _, c in ipairs(props :: any) do
		table.insert(pane, c)
	end
	local parts: { any } = {}
	if props.rail then
		table.insert(parts, rail(props.rail))
	end
	table.insert(parts, ui.column(pane))
	table.insert(parts, ui.div {
		absolute = true,
		left = 0,
		right = 0,
		top = 0,
		h = M.TITLEBAR,
		window_drag = true,
	})
	return ui.row {
		id = "onboarding",
		w_full = true,
		h_full = true,
		relative = true,
		theme = function()
			return look.theme()
		end,
		bg = ui.tween(frosted, { from = "$wavex.window", to = "$background", duration = 320, ease = "outQuad" }),
		table.unpack(parts),
	}
end

export type Forward = {
	label: string | Message | () -> string,
	on_click: (() -> ())?,
	disabled: (boolean | () -> boolean)?,
	choices: ({ string } | () -> { string })?,
	choice: (() -> number)?,
	max_w: number?,
}

export type StepProps = {
	back: Node?,
	lead: Node?,
	aside: Node?,
	continue: Forward?,
	note: Node?,
	center: boolean?,
	middle: Node?,
	[number]: Child,
}

local function footer(props: StepProps): Node
	local left = ui.row {
		gap = "$space.2",
		items = "center",
		props.back,
		props.lead,
		props.note,
	}
	local right = ui.row {
		gap = "$space.2",
		items = "center",
		props.aside,
		if props.continue then M.Forward(props.continue) else nil,
	}
	return ui.row {
		id = "footer",
		h = FOOTER,
		shrink = 0,
		pl = "$space.5",
		pr = "$space.6",
		items = "center",
		justify = "between",
		relative = true,
		border = 1,
		border_sides = { 1, 0, 0, 0 },
		border_color = "$border.subtle",
		left,
		if props.middle
			then ui.row {
				absolute = true,
				left = 0,
				right = 0,
				top = 0,
				bottom = 0,
				items = "center",
				justify = "center",
				pointer_events = "none",
				ui.div { pointer_events = "auto", props.middle },
			}
			else nil,
		right,
	}
end

function M.Step(props: StepProps): Node
	local screen: { [any]: any } = {
		w_full = true,
		grow = 1,
		min_h = 0,
		relative = true,
		items = "start",
		justify = if props.center then "center" else "start",
		px = "$space.6",
		pt = if props.center then nil else "$space.2",
		pb = if props.center then "$space.5" else nil,
	}
	for _, c in ipairs(props :: any) do
		table.insert(screen, c)
	end
	return ui.column {
		w_full = true,
		h_full = true,
		relative = true,
		ui.div { h = M.TITLEBAR, w_full = true, shrink = 0 },
		ui.column(screen),
		footer(props),
	}
end

export type FormProps = {
	title: string | Message | () -> string,
	body: (string | Message | () -> string)?,
	tone: (string | () -> string)?,
	wide: boolean?,
	measure: number?,
	[number]: Child,
}

local function measure_of(props: FormProps): number?
	return props.measure or ui.theme.get(if props.wide then "wavex.form.list" else "wavex.form.measure") :: number?
end

local function heading(props: FormProps): Node
	return ui.column {
		w_full = true,
		gap = "$space.2",
		-- The app's own title, as on every page after setup: no face of its own here.
		Text { props.title, style = "title", wrap = true, heading = 1 },
		if props.body
			then ui.text {
				props.body,
				wrap = true,
				text_size = "$font.size.md",
				line_height = "$font.line.md",
				color = props.tone or "$text.secondary",
			}
			else nil,
	}
end

function M.Form(props: FormProps): Node
	local kids: { [any]: any } = { w_full = true, gap = "$space.4" }
	for _, c in ipairs(props :: any) do
		table.insert(kids, c)
	end
	return ui.column {
		w_full = true,
		max_w = measure_of(props),
		gap = "$space.5",
		heading(props),
		ui.column(kids),
	}
end

export type ScrollStepProps = Merge<StepProps, { form: FormProps }>

function M.ScrollStep(props: ScrollStepProps): Node
	local measure = measure_of(props.form)
	local kids: { [any]: any } = { w_full = true, max_w = measure, gap = "$space.4" }
	for _, c in ipairs(props :: any) do
		table.insert(kids, c)
	end
	return ui.column {
		w_full = true,
		h_full = true,
		relative = true,
		ui.div { h = M.TITLEBAR, w_full = true, shrink = 0 },
		ui.column {
			w_full = true,
			shrink = 0,
			px = "$space.6",
			pt = "$space.2",
			pb = "$space.3",
			ui.column { w_full = true, max_w = measure, heading(props.form) },
		},
		ui.scroll {
			id = "scroll_step",
			w_full = true,
			grow = 1,
			min_h = 0,
			fade = { 12, 24 },
			fade_overflow = true,
			ui.column {
				w_full = true,
				items = "start",
				px = "$space.6",
				pt = "$space.3",
				pb = "$space.5",
				ui.column(kids),
			},
		},
		footer(props),
	}
end

function M.Forward(props: Forward): Node
	local given, choice = props.choices, props.choice
	if given and choice then
		local function choices(): { string }
			return if type(given) == "function" then given() else given
		end
		local places = ui.computed(function(): { number }
			local out: { number } = {}
			for i = 1, #choices() do
				table.insert(out, i)
			end
			return out
		end)
		local stack = ui.each(places, function(i: number): Node
			return ui.div {
				col_start = 1,
				row_start = 1,
				min_w = 0,
				opacity = function()
					return if choice() == i then 1 else 0
				end,
				aria_hidden = true,
				FadeText {
					function(): string
						return choices()[i] or ""
					end,
					text_size = "$font.size.md",
					line_height = "$font.line.md",
					weight = "$font.weight.medium",
				},
			}
		end, {
			key = function(i: number): number
				return i
			end,
			grid = true,
			cols = 1,
			content = "center",
			min_w = 0,
			shrink = 1,
		})
		return Button {
			label = function()
				return choices()[choice()] or ""
			end,
			tone = "primary",
			px = "$space.4",
			size = "lg",
			text_size = "$font.size.md",
			max_w = props.max_w,
			disabled = props.disabled,
			on_click = props.on_click,
			stack,
		}
	end
	return Button {
		props.label,
		tone = "primary",
		px = "$space.4",
		size = "lg",
		text_size = "$font.size.md",
		max_w = props.max_w,
		disabled = props.disabled,
		on_click = props.on_click,
	}
end

export type Quiet = {
	label: string | Message | () -> string,
	on_click: (() -> ())?,
	disabled: (boolean | () -> boolean)?,
}

function M.Quiet(props: Quiet): Node
	return Button {
		props.label,
		tone = "ghost",
		px = "$space.2",
		size = "lg",
		text_size = "$font.size.md",
		disabled = props.disabled,
		on_click = props.on_click,
	}
end

function M.Back(props: { on_click: (() -> ())? }): Node
	return Button {
		Icon { name = "arrow-left", size = 16 },
		locale.t("common.back"),
		tone = "ghost",
		pl = "$space.2",
		size = "lg",
		text_size = "$font.size.md",
		pr = "$space.3",
		on_click = props.on_click,
	}
end

M.LIST_MEASURE = 484

function M.Fact(props: { label: string | Message, value: string | Message | () -> string }): Node
	return ui.row {
		w_full = true,
		px = "$space.4",
		py = "$space.3",
		gap = "$space.4",
		items = "center",
		justify = "between",
		ui.text { props.label, shrink = 0, text_size = "$font.size.md", line_height = "$font.line.md", color = "$text.secondary" },
		FadeText { props.value, text_size = "$font.size.md", line_height = "$font.line.md", color = "$text.primary" },
	}
end

return M
