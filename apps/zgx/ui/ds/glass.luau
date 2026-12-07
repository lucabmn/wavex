local material = require("@self/material")

export type Kind = "menu" | "island"

local function frosted(): boolean
	return material.see_through()
end

local M = {}

function M.style(props: { [any]: any }, kind: Kind?): { [any]: any }
	if kind == "island" then
		props.rounded = props.rounded or "$wavex.island.radius"
		props.bg = function()
			return if frosted() then "$wavex.island.tint" else "$wavex.menu.solid"
		end
		props.backdrop_blur = function()
			return if frosted() then "$wavex.island.blur" else 0
		end
		props.shadow = "$wavex.island.shadow"
		props.border = 1
		props.border_color = "$border.subtle"
		return props
	end
	props.rounded = props.rounded or "$radius.lg"
	props.bg = function()
		return if material.menus_see_through() then "$wavex.menu.tint" else "$wavex.menu.solid"
	end
	props.backdrop_blur = function()
		return if material.menus_see_through() then "$wavex.menu.blur" else 0
	end
	props.border = 1
	props.border_color = "$border"
	props.shadow = "$wavex.menu.shadow"
	return props
end

export type Props = Merge<ContainerProps, { kind: Kind?, [number]: Child }>

function M.Panel(props: Props): Node
	local kind = props.kind
	local p: Props = table.clone(props)
	p.kind = nil
	M.style(p, kind)
	return ui.column(p)
end

return M
