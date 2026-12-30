-- The person's persistent agents and their groups (src/roster.rs), and the changes the agents pages make to them. (`account/agents` is the harnesses.)

local boxes = require("@account/boxes")

local M = {}

export type Place = "host" | "sandbox" | "cloud"
export type Icon = { emoji: string?, image: string?, hue: string? }
export type Agent = {
	id: string,
	name: string,
	icon: Icon?,
	role: string?,
	groupId: string?,
	chief: boolean?,
	instructions: string?,
	config: { [string]: any }?,
	homeDeviceId: string,
	runDeviceId: string?,
	place: Place?,
	voice: string?,
	allowedIntegrations: { string }?,
	-- The MCP servers its chats may call; none named is every one.
	allowedServers: { string }?,
	mainChatId: string?,
	archived: boolean?,
	createdAt: string?,
}
export type Group = { id: string, name: string, hue: string?, leadAgentId: string?, orderKey: string?, createdAt: string? }
export type Now = { state: string, agents: { Agent }, groups: { Group } }
export type Lane = "todo" | "doing" | "waiting" | "blocked" | "done"

-- What a save names is what changes; an empty text clears a field that can be cleared.
export type AgentPatch = {
	name: string?,
	role: string?,
	groupId: string?,
	chief: boolean?,
	instructions: string?,
	-- Where it lives and how it runs there are said once, as it is made.
	homeDeviceId: string?,
	place: Place?,
	icon: Icon?,
	-- What a new chat of its starts with: harness, model, reasoning, access. An empty text is none of its own.
	config: ({ [string]: any } | "")?,
	-- An empty text is the voice device's own.
	voice: string?,
	-- The apps it may use, all of them: an empty list is none.
	allowedIntegrations: { string }?,
	-- The MCP servers it may call, all of them, or "all" for every server there is.
	allowedServers: ({ string } | "all")?,
}

-- What an agent does on a schedule. Its moments are seconds, as `os.time` counts them.
export type Schedule = {
	kind: "every" | "daily" | "at",
	minutes: number?,
	hour: number?,
	minute: number?,
	-- 1 is Monday, 7 Sunday; none is every day.
	weekdays: { number }?,
	at: number?,
}
export type Routine = {
	id: string,
	agentId: string,
	title: string,
	prompt: string,
	schedule: Schedule,
	target: "main" | "task",
	enabled: boolean,
	next: number?,
	last: number?,
	lastError: string?,
}
export type RoutineDraft = {
	id: string?,
	agentId: string,
	title: string,
	prompt: string,
	schedule: Schedule,
	target: "main" | "task",
	enabled: boolean,
}
-- The routines of the one agent a page has open (`watch_routines`), kept by the device its runs happen on.
export type Routines = { agent: string?, state: string, routines: { Routine }, error: string? }

-- What an agent asked to change about the agents, kept by this device until the person answers. `at` is seconds.
export type AgentRequestLine = { field: string, value: string, before: string? }
export type AgentRequest = {
	id: string,
	-- These six are the ones this version knows; a newer engine may send another, which the page only lets the person decline.
	kind: "create" | "update" | "archive" | "allowIntegration" | "allowMcpServer" | "delete",
	agentName: string,
	lines: { AgentRequestLine }?,
	reason: string?,
	chatId: string?,
	byAgentId: string?,
	-- The agent it would change or put away; none for a new one.
	targetId: string?,
	-- The integration or MCP server a request for one more names, by its id.
	reach: string?,
	status: "pending" | "approved" | "declined" | "failed",
	agentId: string?,
	error: string?,
	at: number?,
}
export type AgentRequests = { requests: { AgentRequest } }

M.now = ui.shared("roster", { state = "loading", agents = {}, groups = {} } :: Now)

M.agents = ui.computed(function(): { Agent }
	return M.now:get().agents or {}
end)
M.groups = ui.computed(function(): { Group }
	return M.now:get().groups or {}
end)

M.routines = ui.shared("roster.routines", { state = "idle", routines = {} } :: Routines)

-- The sandbox machines this computer runs for the agents at home on it, and why it can't run one when it can't. `known` is whether its engine has said so yet.
export type Sandbox = { deviceId: string, agentId: string, state: "creating" | "running" | "stopped" | "failed", error: string?, createdAt: number? }
-- `none` is a computer that keeps no machines at all (another one's answer; this one says why in `unavailable`).
export type Sandboxes = { known: boolean?, none: boolean?, unavailable: string?, sandboxes: { Sandbox } }
export type SandboxAction = "start" | "stop" | "retry"

M.sandboxes = ui.shared("roster.sandboxes", { sandboxes = {} } :: Sandboxes)

-- The same for the pages: whether an agent can have a Box here is what account/boxes says, for agents and chats get the same one. An engine from before Boxes says only yes or no, in words of its own that the pages don't use.
function M.boxes_here(): Sandboxes
	local kept, now = M.sandboxes:get(), boxes.now:get()
	if now.known then
		return { known = true, unavailable = boxes.reason("local"), sandboxes = kept.sandboxes }
	end
	return { known = kept.known, none = kept.unavailable ~= nil, sandboxes = kept.sandboxes }
end

export type CloudMachine = {
	agentId: string,
	deviceId: string,
	state: string,
	machine: string?,
	error: string?,
	wakeBlocked: { reason: string?, neededGiB: number? }?,
}
export type CloudMachines = { available: boolean, sessions: { CloudMachine }, unavailable: string? }

function M.cloud_status(): any
	return ui.call("roster.cloud_status", {})
end

function M.cloud_sessions(home: string): any
	return ui.call("roster.cloud_sessions", { home = home })
end

function M.cloud_action(home: string, id: string, action: string, device: string?): any
	return ui.call("roster.cloud_action", { home = home, id = id, action = action, expectedDeviceId = device })
end

-- The voices an agent can be given in a call, by the names a voice device takes.
M.voices = ui.shared("roster.voices", {} :: { string })

-- Starts or stops a machine, or tries again one that failed; answers with it as it stands then.
-- How a device is doing, as its own engine reads it. Sizes are bytes.
export type DeviceStats = { memoryTotal: number?, memoryFree: number?, diskTotal: number?, diskFree: number?, cores: number? }

function M.device_stats(device: string): any
	return ui.call("roster.device_stats", { device = device })
end

-- `home` is the computer that keeps the machine, when it isn't this one.
function M.sandbox_action(device: string, action: SandboxAction, home: string?): any
	return ui.call("roster.sandbox_action", { device = device, action = action, home = home })
end

-- The machines another computer keeps; answers with what `sandboxes` holds for this one.
function M.sandboxes_on(device: string): any
	return ui.call("roster.sandboxes_on", { device = device })
end

-- The person's own servers: computers with no screen to sign in on, let in with a short code. Moments are seconds.
export type Server = { deviceId: string, name: string?, enrolled: boolean, created: number? }
-- One just added: `code` is typed on the server (`wavex login --code`), works once and runs out at `expires`.
export type AddedServer = { deviceId: string, name: string?, enrolled: boolean, created: number?, code: string, expires: number }

local SERVER_PREFIX = "srv-"

-- Whether a device is a server the person added with a code.
function M.is_server(device: string): boolean
	return string.sub(device, 1, #SERVER_PREFIX) == SERVER_PREFIX
end

-- Answers with every server the account keeps, signed in or still expected.
function M.servers(): any
	return ui.call("roster.servers", {})
end

-- Answers with the server and its code.
function M.add_server(name: string?): any
	return ui.call("roster.add_server", { name = name })
end

function M.remove_server(device: string): any
	return ui.call("roster.remove_server", { device = device })
end

M.requests = ui.shared("roster.requests", { requests = {} } :: AgentRequests)

-- The person's yes or no to a request; answers with the request as it ended.
function M.answer_request(id: string, approve: boolean, token: string): any
	return ui.call("roster.answer_request", { id = id, approve = approve, token = token })
end

-- Makes the routine when the draft has no id; answers with it as kept.
function M.save_routine(routine: RoutineDraft | Routine): any
	return ui.call("roster.save_routine", { routine = routine })
end

function M.delete_routine(agent: string, id: string): any
	return ui.call("roster.delete_routine", { agent = agent, id = id })
end

-- One agent's routines, once (the overview of everyone's); `routines` above follows only the agent a page has open.
function M.list_routines(agent: string): any
	return ui.call("roster.list_routines", { agent = agent })
end

-- Fires it now, whatever its schedule says.
function M.run_routine(agent: string, id: string): any
	return ui.call("roster.run_routine", { agent = agent, id = id })
end

-- A reserved main chat alone does not mean the agent has its machine yet.
function M.pending_cloud(a: Agent?): boolean
	return a ~= nil and a.place == "cloud" and (not a.runDeviceId or a.runDeviceId == "")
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

-- Makes the agent when `id` is nil; answers with the agent as saved.
function M.save(id: string?, agent: AgentPatch, home: string?): any
	return ui.call("roster.save", { id = id, agent = agent, home = home })
end

local function cloud_home(id: string): string?
	local a = M.agent(id)
	return if a and a.place == "cloud" then a.homeDeviceId else nil
end

function M.set_archived(id: string, archived: boolean): any
	return ui.call("roster.set_archived", { id = id, archived = archived, home = cloud_home(id) })
end

function M.delete(id: string): any
	return ui.call("roster.delete", { id = id, home = cloud_home(id) })
end

-- Archives the agent's main chat and starts it a new one, which begins with a note of where the old one is; answers with { mainChatId, previousChatId }. A refusal is the engine's own sentence.
function M.archive_and_continue(id: string): any
	return ui.call("roster.archive_and_continue", { id = id })
end

-- Answers with the group's id. An empty hue is no colour of its own.
function M.save_group(id: string?, group: { name: string?, hue: string?, leadAgentId: string?, orderKey: string? }): any
	return ui.call("roster.save_group", { id = id, group = group })
end

function M.delete_group(id: string): any
	return ui.call("roster.delete_group", { id = id })
end

-- A new chat that is one task for the agent; answers with the chat's id.
function M.create_task(agent: string, title: string?): any
	return ui.call("roster.create_task", { agent = agent, title = title })
end

-- Puts away what a chat's agent said it needs the person for, without writing to the chat.
function M.put_away(chat: string): any
	return ui.call("roster.put_away", { chat = chat })
end

-- Puts a task in a lane by hand; no lane lets it follow the chat again. Both are written: a rank left out is a rank taken away.
function M.set_task(chat: string, lane: Lane?, rank: string?): any
	return ui.call("roster.set_task", { chat = chat, lane = lane, rank = rank })
end

return M
