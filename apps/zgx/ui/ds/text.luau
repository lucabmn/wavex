local recipe = ui.variants {
	base = { font = "$font.sans" },
	variants = {
		style = {
			display = {
				text_size = "$wavex.display.size",
				line_height = "$wavex.display.line",
				weight = "$font.weight.semibold",
				letter_spacing = -1,
			},
			title = { text_size = "$font.size.xxl", line_height = "$font.line.xxl", weight = "$font.weight.semibold" },
			serif = {
				font = ui.raw("Instrument Serif", "Wavex's display serif: setup's titles, a face no theme sets"),
				text_size = ui.raw(34, "the serif's own size: it reads a step smaller than the sans at xxl"),
				line_height = 38,
				letter_spacing = -0.4,
			},
			serif_lg = {
				font = ui.raw("Instrument Serif", "Wavex's display serif: setup's welcome"),
				text_size = "$wavex.display.size",
				line_height = "$wavex.display.line",
				letter_spacing = -0.6,
			},
			heading = { text_size = "$font.size.lg", line_height = "$font.line.lg", weight = "$font.weight.medium" },
			body = { text_size = "$font.size.md", line_height = "$font.line.md" },
			caption = { text_size = "$font.size.sm", line_height = "$font.line.sm" },
			label = { text_size = "$font.size.xs", line_height = "$font.line.xs", weight = "$font.weight.medium" },
			mono = { font = "$font.mono", text_size = "$font.size.sm", line_height = "$font.line.sm" },
		},
		tone = {
			primary = { color = "$text.primary" },
			secondary = { color = "$text.secondary" },
			tertiary = { color = "$text.tertiary" },
			accent = { color = "$accent" },
			danger = { color = "$danger" },
		},
	},
	defaults = { style = "body", tone = "primary" },
}

export type Style = "display" | "title" | "serif" | "serif_lg" | "heading" | "body" | "caption" | "label" | "mono"
export type Tone = "primary" | "secondary" | "tertiary" | "accent" | "danger"
export type Props = Merge<TextProps, { style: Style?, tone: Tone? }>

return function(props: Props): Node
	local p = table.clone(props) :: any
	p.variants = recipe { style = props.style, tone = props.tone }
	p.style, p.tone = nil, nil
	return ui.text(p)
end
