local control = require("@self/control")

export type Props = {
	value: State<boolean>,
	label: Label?,
	disabled: (boolean | () -> boolean)?,
	on_change: ((on: boolean) -> ())?,
}

local motion = require("@self/motion")

local W, H, KNOB, INSET = 40, 24, 18, 3

return function(props: Props): Node
	local value = props.value
	local function flip()
		if control.value(props.disabled) then
			return
		end
		value:toggle()
		if props.on_change then
			props.on_change(value:peek())
		end
	end
	return ui.div {
		role = "switch",
		checked = value,
		label = props.label,
		focusable = true,
		disabled = props.disabled,
		opacity = if props.disabled
			then function(): any
				return if control.value(props.disabled) then "$wavex.disabled" else nil
			end
			else nil,
		cursor = if props.disabled
			then function(): string
				return if control.value(props.disabled) then "default" else "pointer"
			end
			else "pointer",
		focus = { outline = 1, outline_offset = 1, outline_color = "$focus.ring" },
		on_click = flip,
		on_key = function(e)
			if e.key == " " or e.key == "Enter" then
				flip()
				return true
			end
			return false
		end,
		w = W,
		h = H,
		shrink = 0,
		relative = true,
		rounded = "$radius.full",
		bg = ui.tween(value, { from = "$wavex.switch.track", to = "$wavex.switch.on", duration = 180 }),
		ui.div {
			id = "switch-knob",
			absolute = true,
			left = INSET,
			top = INSET,
			w = KNOB,
			h = KNOB,
			rounded = "$radius.full",
			bg = "$wavex.switch.knob",
			shadow = "$wavex.switch.knob_lift",
			x = motion.spring(value, { from = 0, to = W - KNOB - INSET * 2, stiffness = 420, damping = 30 }),
		},
	}
end
