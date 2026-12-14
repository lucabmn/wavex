-- The team setup offers to start with: a chief and up to three agents from the built-in templates (screens/agents/editor has the same four), picked by what the person uses Wavex for. Nothing is made until the person says so, each agent is made once, and someone who has agents already is offered no second set.

local roster = require("@account/roster")
local sessions = require("@account/sessions")
local parts = require("@app/screens/agents/parts")
local state = require("./state")

local M = {}

export type Template = "chief" | "research" | "developer" | "office"
-- The chief first: it is made first, so the others arrive to one.
M.TEMPLATES = { "chief", "research", "developer", "office" } :: { Template }

M.HUES = { chief = "violet", research = "sky", developer = "emerald", office = "amber" } :: { [Template]: string }

-- Who a purpose asks for. Without an answer it is the team for building software, which is what Wavex was first for.
function M.suggested(purpose: { [string]: boolean }): { [string]: boolean }
	local unanswered = next(purpose) == nil
	return {
		chief = true,
		research = true,
		developer = unanswered or purpose.develop == true,
		office = purpose.assistants == true or purpose.team == true,
	}
end

-- What the person switched by hand; the rest follows their purpose.
M.switched = ui.state("onboarding_team_switched", {} :: { [string]: boolean })
-- The agents this run made, by template: asking again makes only the ones still missing.
M.made = ui.state("onboarding_team_made", {} :: { [string]: string })
M.busy = ui.state("onboarding_team_busy", false)
-- The agent that couldn't be made, and why in the words the agents pages use.
export type Failure = { template: Template, why: string }
M.failed = ui.state("onboarding_team_failed", nil :: Failure?)

function M.picked(template: Template): boolean
	local by_hand = M.switched:get()[template]
	if by_hand ~= nil then
		return by_hand
	end
	return M.suggested(state.purpose:get())[template] == true
end

function M.pick(template: Template, on: boolean)
	M.switched:set_key(template, on)
end

-- The templates picked, in the order they are made.
function M.picks(): { Template }
	local out: { Template } = {}
	for _, template in M.TEMPLATES do
		if M.picked(template) then
			table.insert(out, template)
		end
	end
	return out
end

-- A chief alone has no one to hand work to: a team is at least one agent beside it.
function M.complete(): boolean
	for _, template in M.picks() do
		if template ~= "chief" then
			return true
		end
	end
	return false
end

-- The agents the person had before this run, the ones put away too: having had any, they know their way to more.
function M.had(): { roster.Agent }
	local ours: { [string]: boolean } = {}
	for _, id in M.made:get() do
		ours[id] = true
	end
	local out: { roster.Agent } = {}
	for _, a in roster.agents:get() do
		if not ours[a.id] then
			table.insert(out, a)
		end
	end
	return out
end

-- Whether this run made every agent it was asked for.
function M.done(): boolean
	local made = M.made:get()
	if next(made) == nil then
		return false
	end
	for _, template in M.picks() do
		if not made[template] then
			return false
		end
	end
	return true
end

local function patch(template: Template, home: string?): roster.AgentPatch
	return {
		name = ui.t(`agents.templates.{template}.name`):get(),
		role = ui.t(`agents.templates.{template}.role`):get(),
		instructions = ui.t(`agents.templates.{template}.instructions`):get(),
		chief = template == "chief",
		icon = { hue = M.HUES[template] },
		homeDeviceId = home,
	}
end

-- Makes the picked agents that aren't made yet, one after the other: a failure stops there, with what was made kept and the rest not asked for.
function M.create()
	if M.busy:peek() or roster.now:peek().state ~= "ready" or #M.had() > 0 or not M.complete() then
		return
	end
	local wanted: { Template } = {}
	for _, template in M.picks() do
		if not M.made:peek()[template] then
			table.insert(wanted, template)
		end
	end
	-- Where the agents pages would put a new agent: the computer the person prefers, else this one.
	local home = sessions.home_for_new(sessions.devices:peek()) or sessions.now:peek().here
	if home == "" then
		home = nil
	end
	M.busy:set(true)
	M.failed:set(nil)
	local function make(i: number)
		local template = wanted[i]
		if not template then
			M.busy:set(false)
			return
		end
		roster.save(nil, patch(template, home)):after(function(agent: any)
			M.made:set_key(template, if type(agent) == "table" and type(agent.id) == "string" then agent.id else template)
			make(i + 1)
		end, function(err: any)
			M.busy:set(false)
			M.failed:set { template = template, why = parts.why(err) }
		end)
	end
	make(1)
end

return M
