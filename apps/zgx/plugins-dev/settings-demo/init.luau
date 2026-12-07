local wavex = require("./wavex")("settings-demo")

local show = wavex.setting("show")
local words = wavex.setting("words")
local tone = wavex.setting("tone")

wavex.on_setting(function(id: string, value: any, _was: any)
	wavex.toast(`Greeter: {id} is now {tostring(value)}`)
end)

local function check_words()
	local said = words:peek() or ""
	if string.match(said, "^%s*$") then
		wavex.set_status("words", { badge = "Empty", tone = "warning", text = "Say something, or it greets with nothing." })
	else
		wavex.set_status("words", nil)
	end
end
check_words()
wavex.on_setting(function(id: string)
	if id == "words" then
		check_words()
	end
end)

wavex.place {
	at = "#titlebar-actions",
	after = function(): Node
		return ui.text {
			id = "greeter",
			function(): string
				if not show:get() then
					return ""
				end
				local said = words:get() or ""
				return if tone:get() == "excited" then `{said}!` else said
			end,
			text_size = "$font.size.sm",
			color = "$text.secondary",
		}
	end,
}
