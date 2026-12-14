-- How an agent is doing, as one status: what the agents pages work out per agent (a mood, whether its device is away, whether its machine sleeps) said in the statuses every list and header shows.

local Status = require("@self/status")

local M = {}

-- By the chat of its that most wants attention.
export type Mood = "needs" | "failed" | "working" | "done" | "idle"

-- What wants the person comes first, then that the agent can't be reached or is asleep, and only then what it was doing: an agent away isn't working, whatever its last chat said.
function M.status(mood: Mood, offline: boolean?, asleep: boolean?): Status.Kind
	if mood == "needs" then
		return "input"
	elseif mood == "failed" then
		return "failed"
	elseif offline then
		return "offline"
	elseif asleep then
		return "asleep"
	elseif mood == "working" then
		return "working"
	elseif mood == "done" then
		return "done"
	end
	return "idle"
end

-- Whether a status is worth a dot of its own: an idle agent shows none.
function M.marked(kind: Status.Kind): boolean
	return kind ~= "idle"
end

return M
