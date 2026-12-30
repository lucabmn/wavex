local prefers = require("@self/prefers")

local glass_tint = require("@self/glass_tint")

local M = {}

M.frosted = ui.persist("frosted", true)

M.blur = ui.shared("window.blur", nil :: number?)

function M.glass_theme(): { [string]: any }?
	local keep = glass_tint.clarity(M.blur:get())
	if keep >= 1 then
		return nil
	end
	local tint = ui.theme.get("glass.tint")
	local thicker = if tint == nil then nil else glass_tint.thicker(tostring(tint), keep)
	return if thicker then { background = thicker } else nil
end

function M.solid_theme(): { [string]: any }?
	if M.see_through() then
		return nil
	end
	local out: { [string]: any } = {
		["wavex.island.tint"] = "$wavex.menu.solid",
		["wavex.island.blur"] = 0,
	}
	-- A light theme's muted text, opaque: its own (ds/tokens declares them for
	-- every theme, so it's the theme's kind that decides, not their presence).
	local kind = ui.theme.kind()
	if kind == "light" or kind == "high-contrast-light" then
		out["text.secondary"] = "$wavex.solid.secondary"
		out["text.tertiary"] = "$wavex.solid.tertiary"
	end
	return out
end

local ok, shared = pcall(ui.shared, "system.reduced_transparency", false)
local system_solid: State<boolean>? = if ok then shared :: any else nil

local ok_blur, popups_blur = pcall(ui.shared, "system.popups_blur", true)
local menus_blur: State<boolean>? = if ok_blur then popups_blur :: any else nil

function M.see_through(): boolean
	return M.frosted:get() and not prefers.reduced_transparency:get() and not (system_solid ~= nil and system_solid:get())
end

function M.menus_see_through(): boolean
	return M.see_through() and not (menus_blur ~= nil and menus_blur:get() == false)
end

-- The composer's own surface, for what stands over it (the limit card, a move's line): its tint, blur and shadow, or solid.
M.composer = {
	bg = function(): string
		return if M.see_through() then "$wavex.composer.tint" else "$wavex.composer.solid"
	end,
	blur = function(): number
		return if M.see_through() then 16 else 0
	end,
	shadow = function(): string
		return if M.see_through() then "$wavex.composer.rest" else "$wavex.composer.shadow"
	end,
}

function M.pick(tint: string, solid: string): () -> string
	return function(): string
		return if M.see_through() then tint else solid
	end
end

return M
