local M = {}

export type Metrics = { radius: number, inset: number, pad: number, control: number, gap: number, group: number, blur: number }

local function n(token: string, fallback: number): number
	return (ui.theme.get(token) :: number?) or fallback
end

function M.metrics(): Metrics
	return {
		radius = n("wavex.island.radius", 12),
		inset = n("wavex.island.inset", 6),
		pad = n("wavex.island.pad", 4),
		control = n("wavex.island.control", 24),
		gap = n("wavex.island.gap", 2),
		group = n("wavex.island.group", 8),
		blur = n("wavex.island.blur", 20),
	}
end

function M.thickness(): number
	local m = M.metrics()
	return m.control + m.pad * 2
end

function M.glass(props: { [any]: any }): { [any]: any }
	props.rounded = "$wavex.island.radius"
	props.bg = "$wavex.island.tint"
	props.backdrop_blur = "$wavex.island.blur"
	props.shadow = "$wavex.island.shadow"
	return props
end

return M
