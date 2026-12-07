local wavex = require("./wavex")("keep-going")

wavex.service():on("continued", function(e)
	local title = e.chat
	local session = wavex.sessions()[e.chat]
	if session and session.title then
		title = session.title
	end
	wavex.toast(`Sent "continue" to {title}.`)
end)
