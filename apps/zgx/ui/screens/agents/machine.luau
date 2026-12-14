-- The sandbox machine of an agent that runs in one: how it stands, and starting, stopping or trying it again. A computer's engine keeps the machines of the agents at home on it: this computer's are published to the pages, and another's are asked of it through this one's engine while a row shows one.

local ds = require("@ds")
local toast = require("@ds/toast")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")

local M = {}

-- What another computer said of the machines it keeps, by that computer's id: nothing until it was asked, then its answer, or why it couldn't be asked.
type Elsewhere = { said: roster.Sandboxes?, failed: string? }
local elsewhere = ui.state("agent_machines_elsewhere", {} :: { [string]: Elsewhere })
local REFRESH = 20000

local function ask_computer(device: string)
	roster.sandboxes_on(device):after(function(said: any)
		elsewhere:set_key({ device }, { said = said })
	end, function(err: any)
		-- What it said before stands while it can't be reached again.
		local had = elsewhere:peek()[device]
		elsewhere:set_key({ device }, { said = if had then had.said else nil, failed = parts.why(err) })
	end)
end

-- The computer that keeps the agent's machine when it isn't this one.
local function away(a: roster.Agent): string?
	return if a.homeDeviceId ~= sessions.here:get() then a.homeDeviceId else nil
end

-- What the agent's home computer keeps, as far as it is known here.
local function kept_for(a: roster.Agent): roster.Sandboxes?
	local home = away(a)
	if not home then
		return roster.sandboxes:get()
	end
	-- A computer whose Wavex runs no sandboxes says so of itself, and is asked nothing.
	if sessions.runs_sandboxes(home) == false then
		return { known = true, none = true, sandboxes = {} }
	end
	local heard = elsewhere:get()[home]
	return if heard then heard.said else nil
end

local function machine(agent: string): roster.Sandbox?
	local a = roster.agent(agent)
	local kept = if a then kept_for(a) else nil
	for _, s in (if kept then kept.sandboxes else nil) or {} do
		if s.agentId == agent then
			return s
		end
	end
	return nil
end

-- How the agent's machine stands: its state, `waiting` before its computer has made it, `unavailable` when that computer can't make one, `elsewhere` while another computer that keeps it hasn't answered, `unreachable` when it couldn't be asked, and `none` for an agent that runs in no sandbox.
local function standing(agent: string): string
	local a = roster.agent(agent)
	if not a or a.place ~= "sandbox" then
		return "none"
	end
	local kept = kept_for(a)
	if not kept then
		local heard = elsewhere:get()[away(a) or ""]
		return if heard and heard.failed then "unreachable" else "elsewhere"
	end
	local made = machine(agent)
	if made then
		return made.state
	end
	return if kept.unavailable or kept.none then "unavailable" else "waiting"
end

-- `id` names the row where a page shows more than one.
function M.Row(props: { agent: string, id: string? }): Node
	local id = props.agent
	local busy = ui.state(`agent_machine_busy_{id}`, false)
	local function state(): string
		return standing(id)
	end
	local function ask(action: roster.SandboxAction)
		local kept = machine(id)
		if not kept or busy:peek() then
			return
		end
		busy:set(true)
		local a = roster.agent(id)
		local home = if a then away(a) else nil
		roster.sandbox_action(kept.deviceId, action, home):after(function()
			busy:set(false)
			-- Another computer's machines aren't published here: it is asked again how they stand.
			if home then
				ask_computer(home)
			end
		end, function(err: any)
			busy:set(false)
			toast.show { title = ui.t("agents.machine.action_failed"):get(), body = parts.why(err), tone = "danger" }
		end)
	end
	local function words(): string
		local now = state()
		if now == "none" then
			return ""
		elseif now == "elsewhere" or now == "unreachable" then
			local a = roster.agent(id)
			return ui.t("agents.machine.elsewhere", { device = model.device_name(if a then a.homeDeviceId else nil) or "" }):get()
		end
		return ui.t(`agents.machine.{now}`):get()
	end
	-- Why it failed, or why this computer makes none, in the engine's own words.
	local function why(): string
		local now = state()
		if now == "failed" then
			local kept = machine(id)
			return if kept and kept.error then kept.error else ""
		elseif now == "unavailable" then
			local a = roster.agent(id)
			local kept = if a then kept_for(a) else nil
			if kept and kept.unavailable then
				return kept.unavailable
			end
			-- A computer that keeps no machines has no sentence of its own for it.
			return ui.t("agents.edit.place_why.no_sandboxes", { device = model.device_name(if a then a.homeDeviceId else nil) or "" }):get()
		elseif now == "unreachable" then
			local a = roster.agent(id)
			return ui.t("agents.machine.unreachable", { device = model.device_name(if a then a.homeDeviceId else nil) or "" }):get()
		end
		return ""
	end
	-- While the row shows a machine another computer keeps, that computer is asked how it stands, now and again.
	ui.effect(function()
		local a = roster.agent(id)
		local home = if a and a.place == "sandbox" then away(a) else nil
		if not home or sessions.runs_sandboxes(home) == false then
			return
		end
		ask_computer(home)
		ui.every(REFRESH, function()
			ask_computer(home)
		end)
	end)
	local function action(does: roster.SandboxAction, tone: "primary" | "secondary"): Node
		return ds.Button {
			ui.t(`agents.machine.{does}`) :: any,
			tone = tone,
			size = "sm",
			busy = busy,
			on_click = function()
				ask(does)
			end,
		}
	end
	return ui.show(
		function(): boolean
			return state() ~= "none"
		end,
		ds.Surface {
			kind = "sunken",
			id = props.id or "agent-machine",
			w_full = true,
			px = "$space.3",
			py = "$space.2",
			ui.row {
				w_full = true,
				items = "center",
				gap = "$space.3",
				ui.column {
					grow = 1,
					min_w = 0,
					gap = "$space.1",
					ds.Text { words, style = "body", truncate = true, literal = true },
					ui.show(function(): boolean
						return why() ~= ""
					end, ds.Text { why, style = "caption", tone = "tertiary", wrap = true, truncate = true, lines = 3, literal = true }),
				},
				ui.switch(state, {
					running = action("stop", "secondary"),
					stopped = action("start", "primary"),
					failed = action("retry", "primary"),
				}),
			},
		}
	)
end

return M
