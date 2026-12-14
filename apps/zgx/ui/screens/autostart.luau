-- Whether Wavex starts when the person signs in to the computer (src/autostart.rs). The system keeps the answer itself and it can change outside Wavex, so nothing here remembers it: a page asks how it stands when it is visited, and the switch says what the host says back.

local host = require("@app/screens/settings/host")

local M = {}

local said = ui.shared("autostart", { available = false, on = false } :: { available: boolean, on: boolean })

-- Whether this build can start at sign-in at all. Where it can't, nothing offers it.
M.AVAILABLE = said:peek().available == true

-- How it stood when last asked.
M.on = ui.state("autostart_on", said:peek().on == true)

function M.read()
	if not M.AVAILABLE then
		return
	end
	host.call("autostart.read"):after(function(on: any)
		M.on:set(on == true)
	end, function() end)
end

-- Turns it on or off, and hears from `failed` when the system wouldn't have it: the switch is back where it was then.
function M.set(on: boolean, failed: (() -> ())?)
	local before = M.on:peek()
	M.on:set(on)
	host.call("autostart.set", on):after(function(now: any)
		M.on:set(now == true)
	end, function()
		M.on:set(before)
		if failed then
			failed()
		end
	end)
end

return M
