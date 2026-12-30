--!strict
-- The transcript's switch lines of the screens' own (ds/transcript's `seam` prop). The engine notes both as a `switch` part:
-- an id starting "limit:" is an account changed at its limit (from/to are account names, screens/chat/limit_card),
-- "move:<device id>:" the chat moved to another device (from/to are device names, screens/chat/move), "goal:" the engine went on toward the chat's goal by itself (screens/chat/goal). Any other is the usual change of agent.

local limit_card = require("@app/screens/chat/limit_card")
local move = require("@app/screens/chat/move")
local goal = require("@app/screens/chat/goal")

local M = {}

-- What a switch is, by its id (the part's when the engine sends it, else the message's).
function M.kind(m: any): (string?, string?)
	for _, id in { m.part, m.id } do
		if type(id) == "string" then
			if string.sub(id, 1, 6) == "limit:" then
				return "limit", nil
			elseif string.sub(id, 1, 5) == "goal:" or string.sub(id, 1, 5) == "goal-" then
				return "goal", nil
			end
			local device = string.match(id, "^move:([^:]+):")
			if device then
				return "move", device
			end
		end
	end
	return nil, nil
end

function M.of(m: any): Node?
	local kind, device = M.kind(m)
	if kind == "limit" then
		return limit_card.Seam(m.id, m.from, m.to)
	elseif kind == "move" then
		return move.Line(device, m.to)
	elseif kind == "goal" then
		return goal.Continuation(m)
	end
	return nil
end

return M
