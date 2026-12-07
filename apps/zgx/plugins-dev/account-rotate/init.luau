local wavex = require("./wavex")("account-rotate")

local service = wavex.service()

service:on("rotating", function(e)
	if e.status == "waiting" then
		wavex.toast(`Claude Code is at {e.remaining}% ({e.window}). Switching to {e.to} when its chats finish.`)
	end
end)

service:on("rotated", function(e)
	wavex.toast(`Claude Code switched to {e.to}.`)
end)

service:on("stuck", function(e)
	wavex.toast(`Claude Code is at {e.remaining}% ({e.window}), and no other saved account has more left.`)
end)
