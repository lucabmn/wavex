-- The shell with Boxes in every state (ui/boxes_stub.luau) beside their chats, and Settings → Boxes to open: names and words are made up.

local shell = require("@app/shell_fixture")
local stub = require("@app/boxes_stub")
local boxes = require("@account/boxes")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local route = require("@app/screens/shell/route")

local HOUR = 3600
local function chat(id: string, title: string, device: string, project: string, extra: { [string]: any }?): any
	local c: any = { id = id, title = title, project = project, device = device, updated = os.time() - HOUR, created = os.time() - HOUR, agent = "claude", branch = "main" }
	for k, v in extra or {} do
		c[k] = v
	end
	return c
end

local function fill()
	stub.offer()
	local now = table.clone(sessions.now:peek() :: any)
	now.state = "ready"
	now.here = "mac"
	now.devices = {
		{ id = "mac", name = "MacBook Pro", platform = "macos", here = true, online = true },
		{ id = "sbx-b1", name = "wavex-b1", platform = "linux", here = false, online = true, sandbox = true },
	}
	now.projects = {
		{ id = "atlas", name = "Atlas", device = "mac", path = "/tmp/atlas", git = true },
		{ id = "harbor", name = "Harbor", device = "mac", path = "/tmp/harbor", git = true },
	}
	now.chats = {
		chat("b1", "Fix the flaky login test", "sbx-b1", "atlas", { status = "working", branch = "wavex/login-test" }),
		chat("b2", "Upgrade the date library", "sbx-b2", "atlas"),
		chat("p1", "Write the release notes", "mac", "atlas"),
		chat("b3", "Try the new search index and measure how much memory it needs", "sbx-b3", "harbor"),
		chat("b4", "Draft the import page", "sbx-b4", "harbor"),
	}
	now.archived = {}
	sessions.now:set(now)
	ui.shared("fixture.chats", {} :: { [string]: any }):set({
		b2 = { session = { id = "b2", state = "ready", device = "sbx-b2", project = "atlas", cwd = "/work/atlas", title = "Upgrade the date library" } },
	})
	stub.publish {
		boxes = {
			{ deviceId = "sbx-b1", provider = "local", chatId = "b1", state = "running", createdAt = 4 },
			{ deviceId = "sbx-b2", provider = "local", chatId = "b2", state = "stopped", createdAt = 3 },
			{ deviceId = "sbx-b3", provider = "cubicle", chatId = "b3", state = "failed", error = "Cubicle has no room for another Box on your plan. Stop one and try again.", createdAt = 2 },
			{ deviceId = "sbx-b4", provider = "cubicle", chatId = "b4", state = "creating", step = "project", createdAt = 1 },
		},
	}
end

-- Studio keeps Boxes too: one that runs, one that has stopped, one at Cubicle, and one of an agent.
local function fill_two()
	fill()
	stub.two()
	stub.publish_on("studio", {
		cubicle = { connected = true, label = "Example team" },
		boxes = {
			{ deviceId = "sbx-r1", provider = "local", chatId = "r1", state = "running", createdAt = 4 },
			{ deviceId = "sbx-r2", provider = "local", chatId = "r2", state = "stopped", createdAt = 3 },
			{ deviceId = "sbx-r3", provider = "cubicle", chatId = "r3", state = "stopped", createdAt = 2 },
			{ deviceId = "sbx-agent", provider = "local", agentId = "scout", state = "running", createdAt = 1 },
		},
	})
	local now = table.clone(sessions.now:peek() :: any)
	now.chats = table.clone(now.chats)
	for _, c in {
		chat("r1", "Render the new map tiles", "sbx-r1", "quarry"),
		chat("r2", "Tidy the import script", "sbx-r2", "atlas-studio"),
		chat("r3", "Compare two search engines", "sbx-r3", "quarry"),
	} do
		table.insert(now.chats, c)
	end
	now.projects = table.clone(now.projects)
	now.projects[1] = table.clone(now.projects[1])
	now.projects[1].github = "acme/atlas"
	sessions.now:set(now)
	local chats = table.clone(ui.shared("fixture.chats", {} :: { [string]: any }):peek())
	for id, at in { r1 = "quarry", r2 = "atlas-studio", r3 = "quarry" } do
		chats[id] = { session = { id = id, state = "ready", device = `sbx-{id}`, project = at, cwd = `/work/{at}`, title = "A chat in a Box on Studio" } }
	end
	ui.shared("fixture.chats", {} :: { [string]: any }):set(chats)
end

-- A Box that doesn't run answers for no files, as the engine says it.
local files_api = require("@app/screens/files/api") :: any
local list_files = files_api.list
files_api.list = function(target: any, dir: string): any
	local all = table.clone(boxes.now:peek().boxes)
	for _, now in boxes.elsewhere:peek() do
		for _, b in now.boxes do
			table.insert(all, b)
		end
	end
	for _, b in all do
		if b.deviceId == target.device and b.state ~= "running" then
			return {
				after = function(_: any, _ok: any, bad: (any) -> ())
					ui.after(0, function()
						bad({ message = "offline" })
					end)
				end,
			}
		end
	end
	return list_files(target, dir)
end

-- A project's actions, which a chat in a Box shares with its computer. Every call is noted as it would go out; one that runs starts its Box, and waits where `hold` was said.
local home_api = require("@app/screens/panel/home_api") :: any
local snapshot = { actions = { { id = "a1", name = "Tests", command = "npm test", icon = "test", setup = false } }, importable = {} }
home_api.actions = function(space: string, device: string?, box: string?): any
	stub.note(`actions:{space}:{device}:{box}`)
	return stub.answer(table.clone(snapshot))
end
home_api.save_action = function(space: string, device: string?, draft: any, box: string?): any
	stub.note(`save:{space}:{device}:{box}:{draft.id or "new"}:{draft.name}`)
	local list = {}
	for _, a in snapshot.actions do
		table.insert(list, if a.id == draft.id then { id = a.id, name = draft.name, command = draft.command, icon = draft.icon, setup = draft.setup } else a)
	end
	if not draft.id then
		table.insert(list, { id = `a{#list + 1}`, name = draft.name, command = draft.command, icon = draft.icon, setup = draft.setup })
	end
	snapshot = { actions = list, importable = {} }
	return stub.answer(table.clone(snapshot))
end
home_api.delete_action = function(space: string, device: string?, id: string, box: string?): any
	stub.note(`delete_action:{space}:{device}:{box}:{id}`)
	local list = {}
	for _, a in snapshot.actions do
		if a.id ~= id then
			table.insert(list, a)
		end
	end
	snapshot = { actions = list, importable = {} }
	return stub.answer(table.clone(snapshot))
end
home_api.run_action = function(space: string, chat: string, device: string?, id: string, box: string?): any
	stub.note(`run:{space}:{chat}:{device}:{box}:{id}`)
	local reply = stub.answer("term-action")
	return {
		after = function(_: any, ok: (any) -> (), bad: (any) -> ())
			reply:after(function(terminal: any)
				if box then
					stub.change(box, { state = "running" })
				end
				ok(terminal)
			end, bad)
		end,
	}
end
local tapi = require("@app/screens/panel/terminal_api") :: any
for _, name in { "command", "close" } do
	local before = tapi[name]
	tapi[name] = function(id: string, device: string?): any
		if id == "term-action" then
			stub.note(`terminal_{name}:{id}:{device}`)
		end
		return before(id, device)
	end
end

-- As the engine does it: the chat goes and takes its Box along.
local function without(list: { any }, key: string, value: string): { any }
	local out = {}
	for _, x in list do
		if x[key] ~= value then
			table.insert(out, x)
		end
	end
	return out
end
local function drop_chat(id: string)
	local now = table.clone(sessions.now:peek() :: any)
	now.chats = without(now.chats, "id", id)
	sessions.now:set(now)
end
(sessions :: any).delete = function(id: string): any
	stub.note(`delete_chat:{id}`)
	return {
		after = function(_: any, ok: (any) -> (), _bad: any)
			ui.after(0, function()
				drop_chat(id)
				stub.publish { boxes = without(boxes.now:peek().boxes, "chatId", id) }
				for computer, now in boxes.elsewhere:peek() do
					stub.publish_on(computer, { boxes = without(now.boxes, "chatId", id) })
				end
				ok(nil)
			end)
		end,
	}
end

-- What other pages make of a Box, for a test to read: the devices usage can show, what plugins are told, an agent's machine, and which devices the agents page asks how they are doing.
local places = ui.state("box_places", {} :: { [string]: any })
local function agent_in_box()
	local now = table.clone(sessions.now:peek() :: any)
	now.devices = table.clone(now.devices)
	table.insert(now.devices, { id = "box", name = "Build box", platform = "linux", here = false, online = true })
	sessions.now:set(now)
	roster.now:set({ state = "ready", groups = {}, agents = {
		{ id = "scout", name = "Scout", role = "Research", homeDeviceId = "mac", runDeviceId = "sbx-b1", createdAt = "2026-01-02T00:00:00Z" },
	} } :: any)
end
(roster :: any).device_stats = function(id: string): any
	stub.note(`stats:{id}`)
	return { after = function() end }
end
local function look()
	local usage_devices, told = {}, {}
	for _, d in require("@app/screens/usage/model").devices() do
		table.insert(usage_devices, d.label)
	end
	for _, d in ui.shared("wavex.devices", {} :: { any }):peek() do
		table.insert(told, d.name)
	end
	local paths = require("@app/screens/files/paths")
	local atlas = { id = "atlas", device = "mac", path = "/tmp/atlas" }
	places:set({
		asked = paths.target_of(atlas, { id = "c1", project = "atlas", box = "local" }),
		made = paths.target_of(atlas, { id = "c1", project = "atlas", box = "local", device = "sbx-c1", cwd = "/work/atlas" }),
		usage = table.concat(usage_devices, ","),
		plugins = table.concat(told, ","),
		agent = require("@app/screens/agents/model").device_name("sbx-b1"),
	})
end

for _, c in {
	{ "agent_in_box", "Boxes: an agent has one, and there is another computer", agent_in_box },
	{ "devices_off", "Boxes: none of their machines was heard from", function()
		local now = table.clone(sessions.now:peek() :: any)
		now.devices = {
			now.devices[1],
			{ id = "sbx-b2", name = "wavex-b2", platform = "linux", here = false, online = false, sandbox = true },
		}
		sessions.now:set(now)
	end },
	{ "archive", "Boxes: a chat in one is put away", function()
		local now = table.clone(sessions.now:peek() :: any)
		now.chats = without(now.chats, "id", "b2")
		now.archived = { chat("b2", "Upgrade the date library", "sbx-b2", "atlas") }
		sessions.now:set(now)
	end },
	{ "look", "Boxes: say what other pages make of them", look },
	{ "agents_devices", "Boxes: the agents page's devices", function()
		route.devices()
	end },
	{ "orphan", "Boxes: one whose chat is gone", function()
		drop_chat("b2")
	end },
	{ "fill", "Boxes: chats in Boxes of every state", fill },
	{ "none", "Boxes: there are none", function()
		stub.publish { boxes = {} }
	end },
	{ "fill_two", "Boxes: chats in Boxes here and on Studio", fill_two },
	{ "studio_box_up", "Boxes: the Box at Cubicle that Studio keeps answers itself", function()
		local now = table.clone(sessions.now:peek() :: any)
		now.devices = table.clone(now.devices)
		table.insert(now.devices, { id = "sbx-r3", name = "wavex-r3", platform = "linux", here = false, online = true, sandbox = true })
		sessions.now:set(now)
	end },
	{ "studio_unheard", "Boxes: Studio is off and never answered", function()
		stub.off("studio")
		stub.publish_on("studio", { known = false, boxes = {} })
	end },
	{ "new_beside", "Boxes: a new chat beside one on Studio, from the sidebar's group", function()
		route.new_chat("atlas", boxes.place_named("Box · Studio", "atlas-studio"))
		ui.state("box_new", ""):set(`{route.current:peek().project or "-"}|{route.take_device() or "-"}`)
	end },
	{ "copy_names", "Boxes: how they are called and which place each name is", function()
		local out = {}
		for _, id in { "sbx-b1", "sbx-r1", "sbx-r3", "sbx-agent" } do
			local name = boxes.device_name(id)
			table.insert(out, `{name}={boxes.place_named(name) or "-"}={boxes.home(id) or "-"}`)
		end
		ui.state("box_names", ""):set(table.concat(out, ";"))
	end },
	{ "settings", "Boxes: their page in Settings", function()
		route.settings("boxes")
	end },
	{ "by_device", "Boxes: the sidebar by device", function()
		local options = require("@app/screens/shell/sidebar").options
		options.organize:set("device")
	end },
} do
	ui.command { id = `boxes.{c[1]}`, title = c[2] :: string, run = c[3] :: any }
end

return shell
