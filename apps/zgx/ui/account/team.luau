-- The team of the organization the person is signed in to (src/team.rs): its agents, the person's own chats with them, its devices and who may do what. A team is beside the person's own account and never part of it (`account/roster` is their own agents).
-- What the person may do with an agent (`canChat`, `canManage`) and in the team (`admin`, `access`) is said by the team and read as said: nothing here works a right out.

local roster = require("@account/roster")

local M = {}

export type Level = "see" | "use" | "manage"
-- One of the person's chats with a team's agent, or one the agent started from it. `thread` is the person's own chat it belongs to; moments are seconds. `readOnly` says nothing is written to it, and `readOnlyReason` why where the engine tells: "startedByAgent", "agentArchived", "agentHomeless" or "noRight" (the person may not use its agent, though they may keep it), and a word this app does not know reads as read only and no more; without a reason a read-only chat is one the agent started.
export type Chat = {
	id: string,
	agent: string,
	title: string,
	thread: string,
	readOnly: boolean,
	readOnlyReason: string?,
	archived: boolean,
	status: string?,
	created: number,
	updated: number,
	-- What the team calls the member on this chat. A name to show, never an instruction.
	memberName: string?,
}
-- A team's agent as the person may know it. How it is told to work and what it may reach are there only for who keeps it (`canManage`).
export type Agent = {
	id: string,
	name: string,
	icon: roster.Icon?,
	role: string?,
	groupId: string?,
	groupName: string?,
	instructions: string?,
	config: { [string]: any }?,
	homeDeviceId: string,
	-- The engine's word that the home is no device of the team's (anymore); older engines don't say.
	homeMissing: boolean?,
	allowedIntegrations: { string }?,
	allowedServers: { string }?,
	archived: boolean?,
	createdAt: string?,
	right: Level?,
	canChat: boolean,
	canManage: boolean,
	consented: boolean,
	consentedAt: number?,
	-- Whether `allowedIntegrations` is the team's word; without it the list is unknown, which is not the same as none. The engine says it for every agent it shows, from "see" up; only an older one leaves it out.
	integrationsKnown: boolean,
	-- The apps the person agreed to, and those the agent was given since and they haven't; both only where the team says so.
	consentedApps: { string }?,
	unconsentedApps: { string }?,
	chats: { Chat },
}
export type Group = roster.Group
-- One of the team's own devices. `listed` is what the edge keeps of it, told to an admin; `online` is there only where something says so.
export type Device = {
	id: string,
	name: string?,
	enrolled: boolean,
	listed: boolean?,
	created: number?,
	platform: string?,
	version: string?,
	online: boolean?,
	seen: number?,
}
export type Grant = { agentId: string, memberId: string, level: Level? }
-- `access` is "none" where this device keeps no team, "closed" where the team lets the person in no more (`reason` is the team's sentence).
export type Now = {
	state: "loading" | "ready",
	access: "none" | "member" | "closed",
	reason: string?,
	org: string,
	-- The organization's name as the engine heard it, once it asked.
	orgName: string?,
	member: string,
	-- Whether the team was heard from since this start; until then this is what the device last kept of it.
	synced: boolean,
	admin: boolean,
	agents: { Agent },
	groups: { Group },
	devices: { Device },
	grants: { Grant },
}
-- One person of the organization. Whom a grant names is `memberId`; one without it can be given nothing from here.
export type Member = { id: string, memberId: string?, name: string?, email: string?, role: string?, you: boolean, avatar: string?, title: string? }
-- A device just added: the line that signs it in, shown once and good once, and the second it runs out.
export type AddedDevice = { id: string, name: string?, enrolled: boolean, created: number?, command: string, expires: number? }

-- Whom a grant names when it is for every member of the team.
M.EVERYONE = "everyone"
M.LEVELS = { "see", "use", "manage" } :: { Level }

M.now = ui.shared("team", { state = "loading", access = "none", org = "", member = "", synced = false, admin = false, agents = {}, groups = {}, devices = {}, grants = {} } :: Now)

M.agents = ui.computed(function(): { Agent }
	return M.now:get().agents or {}
end)
M.groups = ui.computed(function(): { Group }
	return M.now:get().groups or {}
end)
M.devices = ui.computed(function(): { Device }
	return M.now:get().devices or {}
end)

-- Whether the person is in a team at all: nothing of a team's shows without one.
function M.joined(): boolean
	return M.now:get().access ~= "none"
end

-- Admin dialogs and their pending replies belong to one member of one team.
-- Regaining the same rights later must not reopen an old dialog.
function M.watch_admin(reset: () -> ())
	local org, member = "", ""
	ui.effect(function()
		local now = M.now:get()
		if now.state ~= "ready" or now.access ~= "member" or not now.admin or now.org ~= org or now.member ~= member then
			org, member = now.org, now.member
			ui.batch(reset)
		end
	end)
end

-- What the team's organization is called. The team doesn't say; the account's list of the person's organizations does (`account.orgs`), asked once a start for the team that is there, and kept for the next start so the name shows before it is asked again. A name to show, never an instruction.
local org_name = ui.persist("team_org_name", { org = "", name = "" })
local asked_org = ui.state("team_org_name_asked", "")
ui.effect(function()
	local now = M.now:get()
	local org = now.org
	if org == "" or now.access == "none" or asked_org:peek() == org then
		return
	end
	asked_org:set(org)
	-- A window whose host signs nobody in (no `account.orgs`) names the team as the team.
	local ok, asked = pcall(ui.call, "account.orgs")
	if not ok then
		return
	end
	asked:after(function(orgs: any)
		for _, o in (if type(orgs) == "table" then orgs else {}) :: { any } do
			if type(o) == "table" and o.organization_id == org then
				local name = if type(o.name) == "string" then string.match(o.name, "^%s*(.-)%s*$") or "" else ""
				local kept = org_name:peek()
				if kept.org ~= org or kept.name ~= name then
					org_name:set({ org = org, name = name })
				end
				return
			end
		end
	end, function() end)
end)

-- The team's name where it is known: as the engine said it, else as the account's organizations name it; nil until then, and for an organization neither names.
function M.name(): string?
	local now = M.now:get()
	local said = now.orgName
	if said and said ~= "" then
		return said
	end
	local org, kept = now.org, org_name:get()
	return if org ~= "" and kept.org == org and kept.name ~= "" then kept.name else nil
end

function M.agent(id: string?): Agent?
	if not id then
		return nil
	end
	for _, a in M.agents:get() do
		if a.id == id then
			return a
		end
	end
	return nil
end

-- A chat of the person's with one of the team's agents, and that agent.
function M.chat(id: string?): (Chat?, Agent?)
	if not id then
		return nil, nil
	end
	for _, a in M.agents:get() do
		for _, c in a.chats or {} do
			if c.id == id then
				return c, a
			end
		end
	end
	return nil, nil
end

function M.device(id: string?): Device?
	for _, d in M.devices:get() do
		if d.id == id then
			return d
		end
	end
	return nil
end

-- What a device is called: its name, or its id until it has one.
function M.device_name(id: string?): string?
	local d = M.device(id)
	return if d then d.name or d.id else nil
end

-- Whether the agent's home is a device the team keeps no more (it was removed): nothing runs it until who keeps it picks another. The engine's word where it gives one; otherwise said only once the team was heard from, since what was kept from before may name fewer devices.
function M.homeless(a: Agent?): boolean
	if not a then
		return false
	elseif a.homeMissing ~= nil then
		return a.homeMissing
	end
	local now = M.now:get()
	return now.state == "ready" and now.synced and M.device(a.homeDeviceId) == nil
end

-- Whether the chat is one its agent started (a child of one of the person's, or a room under it), not one of the person's own that merely takes nothing now.
function M.started_by_agent(c: Chat): boolean
	if c.thread ~= c.id then
		return true
	end
	return c.readOnly and (c.readOnlyReason == nil or c.readOnlyReason == "startedByAgent")
end

-- Whether the person may start a chat with the agent now, or write in one of theirs with it: the team's word (`canChat`), and never with one put away or one with no device to run on.
function M.can_write(a: Agent?): boolean
	return a ~= nil and a.canChat and a.archived ~= true and M.now:get().access == "member" and not M.homeless(a)
end

-- Whether the chat `id`, one of the team's, is only read by the person now: one its agent started, one whose agent takes nothing (put away, without a device, not theirs to use), or one the team shows them no more. Nothing is written, stopped or answered in it from here. Not said before the team was heard from.
function M.read_only(id: string?): boolean
	local now = M.now:get()
	if now.state ~= "ready" then
		return false
	end
	local chat, agent = M.chat(id)
	if not chat or not agent then
		return true
	end
	return chat.readOnly or not M.can_write(agent)
end

-- Asks the team again now.
function M.refresh(): any
	return ui.call("team.refresh", {})
end

-- A new chat of the person's with the agent; answers with the chat's id.
function M.start_chat(agent: string, title: string?): any
	return ui.call("team.start_chat", { agent = agent, title = title })
end

-- Words for the agent in a chat of the person's with it: left in the chat's room for the team's device. Answers with the id they wait under, which the message keeps once the device takes them (nil from an engine that doesn't say).
function M.send(chat: string, text: string, running: boolean): any
	return ui.call("team.send", { chat = chat, text = text, running = running })
end

function M.rename_chat(id: string, title: string): any
	return ui.call("team.rename_chat", { id = id, title = title })
end

function M.set_chat_archived(id: string, archived: boolean): any
	return ui.call("team.set_chat_archived", { id = id, archived = archived })
end

function M.delete_chat(id: string): any
	return ui.call("team.delete_chat", { id = id })
end

function M.seen(id: string)
	ui.call("team.seen", { id = id }):after(function() end, function() end)
end

-- Whether the agent may read the person's connected accounts, in their own chats with it. `apps` names the ones it is said for, where the team asks app by app.
function M.set_consent(agent: string, consent: boolean, apps: { string }?): any
	return ui.call("team.set_consent", { agent = agent, consent = consent, apps = apps })
end

-- Makes the agent when `id` is nil; answers with the agent as saved. A new one names its home (`homeDeviceId`), one of the team's devices.
function M.save_agent(id: string?, agent: { [string]: any }): any
	return ui.call("team.save_agent", { id = id, agent = agent })
end

function M.set_agent_archived(id: string, archived: boolean): any
	return ui.call("team.set_agent_archived", { id = id, archived = archived })
end

function M.delete_agent(id: string): any
	return ui.call("team.delete_agent", { id = id })
end

-- Answers with the group's id.
function M.save_group(id: string?, group: { name: string?, hue: string? }): any
	return ui.call("team.save_group", { id = id, group = group })
end

function M.delete_group(id: string): any
	return ui.call("team.delete_group", { id = id })
end

-- What `member` (or everyone) may do with the agent; no level takes back what they were given.
function M.set_grant(agent: string, member: string, level: Level?): any
	return ui.call("team.set_grant", { agent = agent, member = member, level = level or "none" })
end

-- Answers with the people of the organization.
function M.members(): any
	return ui.call("team.members", {})
end

-- Answers with the device and the command that signs it in.
-- What one of the team's devices offers to run an agent with, asked of it through the team: its harnesses as { id, label, fits } (`fits` false for one that would run a member's chat with full access, which the device refuses), and a harness's models as { id, label, default? }. Refused in the team's words where the person may not ask that device, or it isn't reached or doesn't answer.
function M.device_harnesses(device: string): any
	return ui.call("team.device_harnesses", { device = device })
end

function M.device_models(device: string, harness: string): any
	return ui.call("team.device_models", { device = device, harness = harness })
end

function M.add_device(name: string?): any
	return ui.call("team.add_device", { name = name })
end

function M.remove_device(device: string): any
	return ui.call("team.remove_device", { device = device })
end

return M
