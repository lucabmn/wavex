local recipe = ui.variants {
	base = {
		items = "center",
		justify = "center",
		gap = "$space.2",
		font = "$font.sans",
		weight = "$font.weight.medium",
		cursor = "pointer",
		-- Disabled is drawn back, not greyed out: the secondary's fill under the
		-- tertiary ink, so a dead primary is quieter than the live ones beside it
		-- (opacity over a near-white fill left a mid-grey block).
		disabled = { bg = "$wavex.secondary.bg", color = "$text.tertiary", cursor = "default" },
	},
	variants = {
		tone = {
			primary = {
				bg = "$wavex.primary.bg",
				color = "$wavex.primary.text",
				hover = { bg = "$wavex.primary.hover" },
				active = { bg = "$wavex.primary.active" },
			},
			secondary = {
				bg = "$wavex.secondary.bg",
				color = "$text.primary",
				hover = { bg = "$wavex.secondary.hover" },
				active = { bg = "$wavex.secondary.active" },
			},
			ghost = {
				bg = "#00000000",
				color = "$text.secondary",
				hover = { bg = "$wavex.secondary.bg", color = "$text.primary" },
				active = { bg = "$wavex.secondary.hover", color = "$text.primary" },
				disabled = { bg = "#00000000", color = "$text.tertiary", cursor = "default" },
			},
			accent = {
				bg = "$accent",
				color = "$accent.text",
				hover = { bg = "$accent.hover" },
				active = { bg = "$wavex.accent.active" },
			},
			danger = {
				bg = "$wavex.destructive.bg",
				color = "$wavex.destructive.text",
				hover = { bg = "$wavex.destructive.hover" },
				active = { bg = "$wavex.destructive.active" },
			},
		},
		size = {
			xs = { h = 24, px = "$wavex.space.tight", rounded = "$radius.lg", text_size = "$font.size.sm" },
			sm = { h = 28, px = "$wavex.space.snug", rounded = "$radius.md", text_size = "$font.size.sm" },
			md = { h = "$control.height", px = "$space.3", rounded = "$radius.lg", text_size = "$font.size.md" },
			lg = { h = 40, px = "$space.5", rounded = "$radius.lg", text_size = "$font.size.lg" },
		},
		shape = { rounded = {}, pill = {} },
		icon = { [true] = {}, [false] = {} },
	},
	compound = {
		{ shape = "pill", rounded = "$radius.full" },
		{ icon = true, size = "xs", w = 24, px = 0 },
		{ icon = true, size = "sm", w = 28, px = 0 },
		{ icon = true, size = "md", w = "$control.height", px = 0 },
		{ icon = true, size = "lg", w = 40, px = 0 },
	},
	defaults = { tone = "primary", size = "md", shape = "rounded", icon = false },
}

export type Tone = "primary" | "secondary" | "ghost" | "accent" | "danger"
export type Size = "xs" | "sm" | "md" | "lg"
export type Shape = "rounded" | "pill"
export type Props = Merge<ContainerProps, {
	tone: Tone?,
	size: Size?,
	shape: Shape?,
	icon: boolean?,
	busy: (State<boolean> | () -> boolean)?,
	-- `flush = "end"` pulls a frameless button's words onto the row's right
	-- edge (`"start"` onto its left): a margin of minus the size's padding,
	-- so the hover fill reaches past the edge and the words line up with
	-- the text above and below. Meant for ghost buttons at a row's end.
	flush: ("start" | "end")?,
	-- A fold's button: whether what it opens is open, said to a screen reader.
	expanded: (State<boolean> | () -> boolean | boolean)?,
	[number]: Child,
}>

local INK: { [string]: string } = {
	primary = "$wavex.primary.text",
	secondary = "$text.primary",
	ghost = "$text.secondary",
	accent = "$accent.text",
	danger = "$wavex.destructive.text",
}
local SPIN: { [string]: number } = { sm = 12, md = 14, lg = 16 }
-- The size recipe's px, as numbers: a flush button's margin cancels it.
local PAD: { [string]: number } = { xs = 6, sm = 10, md = 12, lg = 24 }

local status = require("@self/status")

return function(props: Props): Node
	local p = table.clone(props) :: any
	p.variants = recipe { tone = props.tone, size = props.size, shape = props.shape, icon = props.icon }
	p.tone, p.size, p.shape, p.icon, p.busy, p.flush = nil, nil, nil, nil, nil, nil
	if props.flush ~= nil and not props.icon then
		local pull = ui.raw(-PAD[props.size or "md"], "the words on the row's edge, the hover fill past it")
		if props.flush == "end" then
			p.mr = pull
		else
			p.ml = pull
		end
	end
	local given = props.busy
	if given == nil then
		return ui.button(p)
	end
	local function busy(): boolean
		return if type(given) == "function" then given() == true else (given :: any):get() == true
	end
	local label: { [any]: any } = {
		items = "center",
		gap = "$space.2",
		opacity = function(): number
			return if busy() then 0 else 1
		end,
	}
	for i, child in ipairs(props :: any) do
		label[i] = child
		p[i] = nil
	end
	p.relative = true
	p[1] = ui.row(label)
	p[2] = ui.row {
		absolute = true,
		left = 0,
		right = 0,
		top = 0,
		bottom = 0,
		items = "center",
		justify = "center",
		pointer_events = "none",
		ui.show(busy, status.Spinner { size = SPIN[props.size or "md"], ink = INK[props.tone or "primary"] }),
	}
	local click = props.on_click
	if click then
		p.on_click = function(...)
			if not busy() then
				click(...)
			end
		end
	end
	return ui.button(p)
end
