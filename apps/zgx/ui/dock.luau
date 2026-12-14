-- The agent dock's window (src/dock.rs): the person's agents at the screen's edge, how each is doing and what waits for the person. Its window is transparent, so nothing here paints a background behind the strip.

ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()

-- The dock speaks the language the main window shows; this window has no setting of its own for it.
local shown = ui.shared("dock.locale", "")
ui.effect(function()
	local v = shown:get()
	ui.locale:set(if v == "" then nil else v)
end)

return require("@app/dock/view").Dock()
