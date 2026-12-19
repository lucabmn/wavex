local M = {}

export type Chat = {
	id: string,
	title: string,
	project: string?,
	device: string,
	branch: string?,
	cwd: string?,
	status: string?,
	updated: number,
	created: number,
	harness: string?,
	agent: string?,
	model: string?,
	harness_session: string?,
	tool: { kind: "web" | "terminal" | "file" | "search" | "other", name: string, since: number }?,
	running_subagents: number?,
	side_chats: number?,
	working_side_chats: number?,
	waiting: { WaitingOn }?,
	waiting_since: number?,
	sleep_until: number?,
	woke: number?,
	turn: string?,
	turn_fresh: boolean?,
	-- The persistent agent this chat belongs to, and what makes it a task on that agent's board.
	agent_id: string?,
	task_lane: string?,
	task_rank: string?,
	assigned_by: string?,
	-- What its agent said it needs the person for, until they write there or put it away.
	task_needs: string?,
	-- The last thing said in it, one line: what a list of agents shows under a name.
	preview: string?,
}
export type WaitingOn = { id: string, kind: string, label: string, chat: string?, device: string?, harness_name: string?, since: number? }
export type Child = Chat & {
	parent: string,
	child_kind: string?,
	harness_name: string?,
	since: number?,
}
export type ProjectIcon = { emoji: string?, image: string?, hue: string? }
export type Project = { id: string, name: string, device: string, path: string, git: boolean, github: string?, repository: string?, created: number?, icon: ProjectIcon? }
-- `agents` and `sandboxes` are what a device's Wavex says it does for agents: run them at all, and run sandboxes for the ones at home on it. `boxes` is one of the person's own computers where a chat's Box can be started from here, `boxes_outdated` one that keeps Boxes for itself alone until its Wavex is updated (account/boxes).
export type Device = { id: string, name: string, platform: string, here: boolean, online: boolean?, seen: number?, version: string?, cloud: boolean?, sandbox: boolean?, placement: string?, agents: boolean?, cloud_agents: boolean?, sandboxes: boolean?, boxes: boolean?, boxes_outdated: boolean?, routines: boolean? }
export type Section = { id: string, name: string, sessions: { string }, collapsed: boolean? }
export type Places = { pinned: { string }, sections: { Section } }
export type Now = {
	state: string,
	here: string?,
	devices: { Device },
	projects: { Project },
	chats: { Chat },
	archived: { Chat },
	children: { [string]: { Child } }?,
	places: Places,
	places_ready: boolean,
	connection: string?,
}

M.now = ui.shared("sessions", {
	state = "loading",
	devices = {},
	projects = {},
	chats = {},
	archived = {},
	places = { pinned = {}, sections = {} },
	places_ready = false,
} :: Now)

M.projects = ui.computed(function(): { Project }
	return M.now:get().projects
end)
M.devices = ui.computed(function(): { Device }
	return M.now:get().devices
end)
M.places = ui.computed(function(): Places
	return M.now:get().places
end)
M.here = ui.computed(function(): string?
	return M.now:get().here
end)
M.state = ui.computed(function(): string
	return M.now:get().state
end)
M.archived = ui.computed(function(): { Chat }
	return M.now:get().archived or {}
end)
M.connection = ui.computed(function(): string?
	return M.now:get().connection
end)

local function quietly(): (any) -> ()
	return function() end
end

function M.create(req: { [string]: any }): any
	return ui.call("sessions.create", req)
end

function M.fork(source: string, parent: string?, id: string?): any
	return ui.call("sessions.fork", { source = source, parent = parent, id = id })
end

function M.children(id: string?): { Child }
	if id == nil then
		return {}
	end
	return (M.now:get().children or {})[id] or {}
end

function M.ran_on(c: { [string]: any }): string?
	local now = M.now:get()
	local home: string? = nil
	if c.parent then
		for _, p in now.chats do
			if p.id == c.parent then
				home = p.device
				break
			end
		end
	end
	local said: { string } = {}
	if c.harness_name and c.harness_name ~= "" then
		table.insert(said, c.harness_name)
	end
	for _, d in now.devices or {} do
		if d.id == c.device then
			local away = if home then home ~= d.id else not d.here
			if away and d.name and d.name ~= "" then
				table.insert(said, d.name)
			end
			break
		end
	end
	return if #said > 0 then table.concat(said, " · ") else nil
end

function M.archive(id: string)
	ui.call("sessions.archive", id):after(function() end, quietly())
end

function M.unarchive(id: string)
	ui.call("sessions.unarchive", id):after(function() end, quietly())
end

function M.rename(id: string, title: string)
	ui.call("sessions.rename", { id = id, title = title }):after(function() end, quietly())
end

function M.rename_project(id: string, name: string)
	ui.call("sessions.rename_project", { id = id, name = name }):after(function() end, quietly())
end

function M.set_project_icon(id: string, icon: ProjectIcon?): any
	local i = icon or {}
	return ui.call("sessions.set_project_icon", { id = id, emoji = i.emoji, image = i.image, hue = i.hue })
end

function M.rename_device(id: string, name: string): any
	return ui.call("sessions.rename_device", { id = id, name = name })
end

function M.remove_device(id: string): any
	return ui.call("sessions.remove_device", id)
end

function M.rename_project_or_say(id: string, name: string): any
	return ui.call("sessions.rename_project", { id = id, name = name })
end

function M.link(id: string): any
	return ui.call("sessions.link", id)
end
function M.delete(id: string): any
	return ui.call("sessions.delete", id)
end

function M.deleted_with(id: string): any
	return ui.call("sessions.deleted_with", id)
end

function M.collapse(id: string, folded: boolean)
	ui.invoke("sessions.collapse", { id = id, collapsed = folded })
end

function M.seen(id: string)
	ui.invoke("sessions.seen", id)
end

function M.sleep(id: string, until_at: number?): any
	return ui.call("sessions.sleep", { id = id, ["until"] = until_at })
end

function M.stop(id: string): any
	return ui.call("chat.interrupt", id)
end

function M.stop_waiting(id: string): any
	return ui.call("chat.stop_waiting", id)
end

function M.place(places: Places)
	ui.invoke("sessions.places", places)
end

-- How readily a computer is given a new agent nobody placed: lower is sooner, and one the person places on by hand has no rank.
M.PLACEMENTS = { "preferred", "normal", "rare", "manual" }
local RANK: { [string]: number } = { preferred = 0, normal = 1, rare = 2 }

function M.set_device_placement(id: string, placement: string): any
	return ui.call("sessions.set_device_placement", { id = id, placement = placement })
end

-- Where a new agent starts out: the computer the person prefers among those that are on, this one between equals. Nothing when every one of them is the person's to pick.
function M.home_for_new(devices: { Device }?): string?
	local best: Device? = nil
	local best_rank = math.huge
	for _, d in M.computers(devices, true) do
		local rank = RANK[d.placement or "normal"]
		if rank and (d.here or (d.online and d.agents ~= false)) and (rank < best_rank or (rank == best_rank and d.here)) then
			best, best_rank = d, rank
		end
	end
	return if best then best.id else nil
end

-- Whether a device's Wavex runs sandboxes for the agents at home on it. Nothing while that isn't known: before the engine has listed the devices. One the list doesn't hold runs none.
function M.runs_sandboxes(id: string): boolean?
	local devices = M.devices:get()
	for _, d in devices do
		if d.id == id then
			return d.sandboxes
		end
	end
	return if #devices == 0 then nil else false
end

function M.computers(devices: { Device }?, computers_only: boolean?): { Device }
	local out: { Device } = {}
	for _, d in devices or {} do
		local phone = d.platform == "ios" or d.platform == "android"
		-- A sandbox is its agent's machine on one of these, and never one of them.
		if not d.cloud and not d.sandbox and d.platform ~= "cloud" and not (computers_only and phone) then
			table.insert(out, if d.here then 1 else #out + 1, d)
		end
	end
	return out
end

return M
