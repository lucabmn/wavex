-- What the agents pages share: an agent's face with how it is doing (the design system's picture, ds/agent_card, drawn for an agent of the roster), a pressable card, and the words for a mood.

local ds = require("@ds")
local State = require("@ds/agent_state")
local roster = require("@account/roster")
local model = require("@app/screens/agents/model")

local M = {}

-- A card or seat that acts on a click, and on Enter or Space when it has the focus.
function M.pressable(props: { [any]: any }): Node
	local p = table.clone(props)
	local on_click = p.on_click
	local on_key = p.on_key
	p.role = p.role or "button"
	p.focusable = true
	p.on_key = function(e: any): boolean?
		if on_key and on_key(e) then
			return true
		end
		if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
			on_click()
			return true
		end
		return nil
	end
	return ds.Surface(p :: any)
end

function M.mood_words(mood: model.Mood, offline: boolean): string
	if offline and mood ~= "needs" and mood ~= "failed" then
		return ui.t("agents.mood.offline"):get()
	end
	return ui.t(`agents.mood.{mood}`):get()
end

-- How an agent is doing, as the one status a list shows at its picture: by its chats alone, as these lists always have. (The office's seats also say when an agent is away or asleep: stage.luau.)
function M.status(id: string): ds.StatusKind
	return State.status(model.standing_of(id).mood)
end

-- An agent's face: its tile, with its status at the corner unless `mood` is false.
function M.Face(props: { agent: () -> roster.Agent?, size: number?, mood: boolean? }): Node
	local function agent(): roster.Agent?
		return props.agent()
	end
	return ds.AgentCard.Face {
		size = props.size or 40,
		-- An agent that is gone has no name to draw a letter from.
		name = (function(): string?
			local a = agent()
			return if a then a.name else nil
		end) :: any,
		hue = function(): string?
			local a = agent()
			return if a then model.hue(a) else nil
		end,
		emoji = function(): string?
			local a = agent()
			return if a and a.icon then a.icon.emoji else nil
		end,
		status = if props.mood == false
			then nil
			else function(): ds.StatusKind
				local a = agent()
				return if a then M.status(a.id) else "idle"
			end,
	}
end

-- What went wrong, in words a toast can carry: the engine's own sentence, or why it couldn't be asked.
function M.why(err: any): string
	local word = if type(err) == "string" then err elseif type(err) == "table" or type(err) == "userdata" then err.message else nil
	if word == "offline" or word == "closed" then
		return ui.t("settings.engine.offline"):get()
	elseif type(word) == "string" and word ~= "" then
		return word
	end
	return ui.t("common.something_went_wrong"):get()
end

return M
