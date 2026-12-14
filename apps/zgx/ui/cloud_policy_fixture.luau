local shell = require("@app/shell_fixture")
local route = require("@app/screens/shell/route")
local sessions = require("@account/sessions")
local auth = require("@account/auth")
local cloud = require("@account/cloud")
local stub = sessions :: any
stub.create = function(params: any): any
	return ui.call("sessions.create", params)
end
local sent = ui.state("policy_creates", {} :: { string })
ui.command { id = "policy.capture", title = "Hold new Cloud chats", run = function()
	stub.create = function(params: any): any
		assert(params.cloud)
		sent:push(params.reach or "unknown")
		return { after = function() end }
	end
end }
ui.command { id = "policy.draft", title = "Cloud draft", run = function()
	route.new_chat("app1", "cloud-m4")
end }
ui.command { id = "policy.switch", title = "Switch account", run = function()
	auth.account:set({ state = "signed_in", env = "staging", user = { id = "other", email = "other@example.test" } })
end }
ui.command { id = "policy.settings", title = "Cloud settings", run = function()
	route.settings("cloud")
end }
local answer: (() -> ())? = nil
ui.command { id = "policy.pending", title = "Waiting for a session grant", run = function()
	local s = { chat = "one", device = "cloud-one", state = "ready", reach = "isolated" }
	cloud.sessions:set({ s })
	local calls = cloud :: any
	calls.ask_set_session_reach = function(chat: string, reach: string)
		assert(chat == "one" and reach == "devices")
		return { after = function(_, done: any)
			answer = function()
				done({ chat = chat, device = s.device, state = s.state, reach = reach })
			end
		end }
	end
	cloud.set_session_reach("one", "devices")
end }
ui.command { id = "policy.reply", title = "Previous account replies", run = function()
	assert(answer)()
end }
return shell
