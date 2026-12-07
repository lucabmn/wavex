local wavex = require("./wavex")("account-pin")

local service = wavex.service()

service:on("pinned", function(e)
	wavex.toast(`A new Claude Code chat is running on {e.to}.`)
end)

service:on("lost", function(e)
	wavex.toast(`A saved account was removed; its chats run on the active account now.`)
end)
