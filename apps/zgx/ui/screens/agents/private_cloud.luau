-- The personal home answers for an agent's machine. No project sessions,
-- project settings or repository permissions are used here.
local ds = require("@ds")
local auth = require("@account/auth")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")

local M = {}

function M.blocked(home: string): string?
	if not auth.signed_in:get() then
		return ui.t("agents.cloud.signed_out"):get()
	end
	for _, d in sessions.computers(sessions.devices:get(), true) do
		if d.id == home then
			if not d.here and not d.online then
				return ui.t("agents.cloud.offline"):get()
			end
			if not d.cloud_agents then
				return ui.t("agents.cloud.update"):get()
			end
			return nil
		end
	end
	return ui.t("agents.cloud.missing"):get()
end

function M.failure(err: any): string
	local reason = parts.why(err)
	return if string.find(string.lower(reason), "unknown method", 1, true) then ui.t("agents.cloud.update"):get() else reason
end

function M.unavailable(list: roster.CloudMachines): string?
	if list.available ~= true then
		return list.unavailable or ui.t("agents.cloud.unavailable"):get()
	end
	return nil
end

M.pending = roster.pending_cloud

function M.locked(id: string): boolean
	local a = roster.agent(id)
	return not a or (a.place == "cloud" and M.blocked(a.homeDeviceId) ~= nil)
end

local function matches(a: roster.Agent, s: roster.CloudMachine): boolean
	return s.agentId == a.id and (M.pending(a) or s.deviceId == a.runDeviceId) and string.match(s.deviceId, "^cloud%-agent%-.+") ~= nil
end

local function action(s: roster.CloudMachine?): string
	if not s or s.wakeBlocked then
		return ""
	elseif s.state == "ready" then
		return "sleep"
	elseif s.state == "sleeping" then
		return "wake"
	elseif s.state == "data_expired" then
		return "fresh"
	elseif s.state == "error" then
		return "retry"
	end
	return ""
end

local STATES = { "ready", "sleeping", "starting", "provisioning", "stopping", "deleting", "off", "error", "data_expired" }

local Row = ui.component(function(props: { agent: string, id: string? }): Node
	local id = props.agent
	local machine = ui.use_state(nil :: roster.CloudMachine?)
	local failure = ui.use_state(nil :: string?)
	local busy = ui.use_state(false)
	local confirm = ui.use_state(false)
	local setup = ui.use_state(false)
	local absent = ui.use_state(false)
	local turn = 0

	local function current(): roster.Agent?
		local a = roster.agent(id)
		return if a and a.place == "cloud" then a else nil
	end
	local function key(): string
		local a, user = current(), auth.user:get()
		if not a or not user or M.blocked(a.homeDeviceId) then
			return ""
		end
		local account = auth.account:get()
		return `{account.env}/{user.id}/{account.organization_id or ""}/{a.homeDeviceId}/{a.runDeviceId or ""}/{a.archived == true}`
	end
	local scope = ui.computed(key)
	local agent = ui.computed(current)
	local function refresh(checked: (() -> ())?)
		local a = agent:peek()
		if not a or scope:peek() == "" or busy:peek() then
			return
		end
		turn += 1
		local request = turn
		local previous = machine:peek()
		if checked then
			busy:set(true)
		end
		roster.cloud_sessions(a.homeDeviceId):after(function(list: roster.CloudMachines)
			if request ~= turn then
				return
			end
			local why = M.unavailable(list)
			local found: roster.CloudMachine? = nil
			if not why then
				for _, s in list.sessions or {} do
					if s.agentId == id then
						if matches(a, s) then
							found = s
						else
							why = ui.t("agents.cloud.missing_machine"):get()
						end
						break
					end
				end
				if not found and not M.pending(a) then
					why = ui.t("agents.cloud.missing_machine"):get()
				end
			end
			if why or (if previous then previous.deviceId else nil) ~= (if found then found.deviceId else nil) or action(previous) ~= action(found) then
				confirm:set(false)
				setup:set(false)
			end
			absent:set(not why and not found and M.pending(a))
			machine:set(found)
			failure:set(why)
			if checked then
				busy:set(false)
				checked()
			end
		end, function(err: any)
			if request == turn then
				busy:set(false)
				confirm:set(false)
				setup:set(false)
				absent:set(false)
				machine:set(nil)
				failure:set(M.failure(err))
			end
		end)
	end
	local previous: string? = nil
	ui.effect(function()
		local active = scope:get()
		if previous == active then
			return
		end
		previous = active
		turn += 1
		machine:set(nil)
		failure:set(nil)
		busy:set(false)
		confirm:set(false)
		setup:set(false)
		absent:set(false)
		if active ~= "" then
			refresh()
		end
	end)
	ui.every(20000, function()
		refresh()
		return true
	end)
	ui.on_cleanup(function()
		turn += 1
	end)

	local function offered(): string
		local a = current()
		if not a or M.locked(id) then
			return ""
		end
		if absent:get() and not a.archived then
			return "setup"
		end
		local what = action(machine:get())
		return if a.archived and what ~= "sleep" then "" else what
	end

	local consent: { scope: string, action: string, device: string? }? = nil
	local function request(what: string, confirmed: boolean?)
		local a, s = current(), machine:peek()
		if not a or busy:peek() or key() == "" or key() ~= previous or what ~= offered() or (s and not matches(a, s)) then
			return
		end
		local device = if s then s.deviceId else nil
		local active = key()
		if what == "setup" or what == "fresh" then
			if not confirmed then
				consent = { scope = active, action = what, device = device }
				setup:set(what == "setup")
				confirm:set(what == "fresh")
				return
			end
			local shown = consent
			consent = nil
			if not shown or shown.scope ~= active or shown.action ~= what or shown.device ~= device then
				return
			end
		end
		-- A reservation may have appeared while the dialog was open. Never
		-- reinterpret setup as replacement, or retry as either purchase.
		refresh(function()
			local latest = machine:peek()
			if key() ~= active or offered() ~= what or (if latest then latest.deviceId else nil) ~= device then
				return
			end
			turn += 1
			local asked = turn
			busy:set(true)
			roster.cloud_action(a.homeDeviceId, id, what, device):after(function(reply: roster.CloudMachine)
				if asked == turn then
					busy:set(false)
					absent:set(false)
					if matches(a, reply) then
						machine:set(reply)
						failure:set(nil)
					else
						machine:set(nil)
						failure:set(ui.t("agents.cloud.missing_machine"):get())
					end
				end
			end, function(err: any)
				if asked == turn then
					busy:set(false)
					failure:set(M.failure(err))
				end
			end)
		end)
	end
	local function status(): string
		local a, s = current(), machine:get()
		if not a then
			return ""
		end
		local why = M.blocked(a.homeDeviceId) or failure:get()
		if why then
			return why
		elseif M.pending(a) and not s then
			return ui.t("agents.cloud.waiting"):get()
		elseif not s then
			return ui.t("agents.cloud.checking"):get()
		elseif s.wakeBlocked then
			return ui.t("agents.cloud.blocked"):get()
		end
		local words = if table.find(STATES, s.state) then ui.t(`agents.cloud.states.{s.state}`):get() else ui.t("agents.cloud.missing_machine"):get()
		if M.pending(a) then
			words = `{ui.t("agents.cloud.waiting"):get()} {words}`
		end
		return if s.error then `{words} · {s.error}` else words
	end
	local function button(what: string): Node
		return ds.Button {
			ui.t(`agents.cloud.{if what == "setup" or what == "fresh" then "retry" else what}`) :: any,
			tone = "secondary",
			size = "sm",
			busy = busy,
			on_click = function()
				request(what)
			end,
		}
	end
	return ui.column {
		id = props.id or "agent-cloud",
		w_full = true,
		gap = "$space.1",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.3",
			ds.Icon { name = "cloud", size = 18 },
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$space.1",
				ds.Text {
					function(): string
						local a = current()
						if not a then
							return ""
						end
						local s = machine:get()
						return ui.t("agents.cloud.machine", {
							machine = a.runDeviceId or (if s then s.deviceId else nil) or ui.t("agents.place.cloud"):get(),
							home = model.device_name(a.homeDeviceId) or a.homeDeviceId,
						}):get()
					end,
					literal = true,
					style = "body",
					wrap = true,
				},
				ds.Text { status, literal = true, style = "caption", tone = "secondary", wrap = true },
			},
			ui.switch(offered, { wake = button("wake"), sleep = button("sleep"), retry = button("retry"), fresh = button("fresh"), setup = button("setup") }),
		},
		ds.Text { ui.t("agents.cloud.note"), style = "caption", tone = "tertiary", wrap = true },
		ds.Dialog {
			open = setup,
			size = "sm",
			title = ui.t("agents.cloud.setup_title"),
			body = ui.t("agents.cloud.setup_body"),
			confirm = {
				label = ui.t("agents.cloud.setup"),
				on_click = function()
					request("setup", true)
				end,
			},
		},
		ds.Dialog {
			open = confirm,
			tone = "danger",
			size = "sm",
			title = ui.t("agents.cloud.fresh_title"),
			body = ui.t("agents.cloud.fresh_body"),
			confirm = {
				label = ui.t("agents.cloud.fresh"),
				on_click = function()
					request("fresh", true)
				end,
			},
		},
	}
end)

function M.Row(props: { agent: string, id: string? }): Node
	return ui.show(function(): boolean
		local a = roster.agent(props.agent)
		return a ~= nil and a.place == "cloud"
	end, function(): Node
		return Row(props)
	end)
end

return M
