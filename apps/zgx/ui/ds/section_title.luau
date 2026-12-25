local Text = require("@self/text")

export type Props = Merge<TextProps, { trail: Node?, [number]: string | Message | () -> string }>

return function(props: Props): Node
	local p = table.clone(props) :: any
	local trail = p.trail
	p.trail = nil
	-- A group's heading: a description's size in the medium weight and the
	-- muted ink, read as a heading by weight, not by a smaller face.
	p.style = "caption"
	p.tone = "secondary"
	p.weight = p.weight or "$font.weight.medium"
	if not trail then
		return Text(p)
	end
	local title = p[1]
	p[1] = nil
	p.items = p.items or "center"
	p.gap = p.gap or "$space.2"
	return ui.row {
		w_full = true,
		items = p.items,
		gap = p.gap,
		Text { title, style = "caption", tone = "secondary", weight = p.weight, grow = 1 },
		trail,
	}
end
