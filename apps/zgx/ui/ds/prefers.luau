export type Pref = {
	get: (self: Pref) -> boolean,
	peek: (self: Pref) -> boolean,
}

local system = ui.prefers :: any
-- Fixed for the lifetime of the renderer. Standalone scripts can lack this host signal.
local ok, software = pcall(ui.shared, "system.software_rendering", false)

return {
	software = ok and software:peek() == true,
	reduced_motion = system.reduced_motion :: Pref,
	more_contrast = system.more_contrast :: Pref,
	reduced_transparency = system.reduced_transparency :: Pref,
}
