-- The person's agents as a message mentions them (ds/agent_mentions): who each is (its name, role, device and look, from the roster) and, for a chip clicked in the conversation, its own chat opened. It tells ds who they are as it loads.

local AgentMentions = require("@ds/agent_mentions")
local roster = require("@account/roster")
local sessions = require("@account/sessions")

local M = {}

local function find(id: string): any
	for _, a in roster.agents:peek() do
		if a.id == id then
			return a
		end
	end
	return nil
end

function M.known(id: string): AgentMentions.Agent?
	local a = find(id)
	if not a or a.archived or type(a.name) ~= "string" or a.name == "" then
		return nil
	end
	local device: string? = nil
	local where = a.runDeviceId or a.homeDeviceId
	if where then
		for _, d in sessions.now:peek().devices or {} do
			if d.id == where then
				device = d.name
			end
		end
	end
	local ok, hue = pcall(function(): string?
		return (require("@app/screens/agents/model") :: any).hue(a)
	end)
	return {
		id = a.id,
		name = a.name,
		role = if type(a.role) == "string" and a.role ~= "" then a.role else nil,
		device = device,
		image = if a.icon then a.icon.image else nil,
		emoji = if a.icon then a.icon.emoji else nil,
		hue = if ok then hue else nil,
	}
end

-- The agent whose chat `chat` is, if it is one of an agent's.
function M.of_chat(chat: string?): string?
	if not chat then
		return nil
	end
	for _, c in sessions.now:peek().chats or {} do
		if c.id == chat and type(c.agent_id) == "string" and c.agent_id ~= "" then
			return c.agent_id
		end
	end
	for _, a in roster.agents:peek() do
		if a.mainChatId == chat then
			return a.id
		end
	end
	return nil
end

-- Opens agent `id`'s own chat; false where there is none to open.
function M.open(id: string): boolean
	local a = find(id)
	local main = if a then a.mainChatId else nil
	if type(main) ~= "string" or main == "" then
		return false
	end
	local route = require("@app/screens/shell/route") :: any
	route.open_session(main)
	return true
end

-- Who an agent is, wherever a chip is drawn; how one opens is the window's to say (the main window: completions.luau).
AgentMentions.app.known = M.known

return M
