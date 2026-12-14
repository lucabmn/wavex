-- The dock with a team in it, for its tests (src/dock.rs) and for looking at it: a chief who isn't first in the list, a researcher stopped on the person, a release agent whose task failed on a computer that is off, and one put away. Run as `fixture=dock_fixture.luau`, a development build shows it in the dock's real window too.

ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()

local roster = require("@account/roster")
local sessions = require("@account/sessions")
local dock = require("@app/dock/model")

local NOW = os.time()

local AGENTS: { any } = {
	{ id = "scout", name = "Scout", role = "Research", homeDeviceId = "mac", mainChatId = "scout-main", createdAt = "2026-01-01T00:00:00Z" },
	{ id = "otto", name = "Otto", role = "Releases", homeDeviceId = "box", mainChatId = "otto-main", createdAt = "2026-01-02T00:00:00Z" },
	{ id = "ada", name = "Ada", role = "Chief of staff", chief = true, homeDeviceId = "mac", mainChatId = "ada-main", createdAt = "2026-01-03T00:00:00Z" },
	{ id = "old", name = "Retired", homeDeviceId = "mac", archived = true, createdAt = "2026-01-04T00:00:00Z" },
}
local DEVICES: { any } = {
	{ id = "mac", name = "This computer", platform = "windows", here = true, online = true },
	{ id = "box", name = "Build box", platform = "linux", here = false, online = false },
}
local MAINS: { any } = {
	{ id = "ada-main", title = "Ada", device = "mac", agent_id = "ada", updated = NOW - 500, created = NOW - 9000 },
	{ id = "scout-main", title = "Scout", device = "mac", agent_id = "scout", updated = NOW - 60, created = NOW - 8000 },
	{ id = "otto-main", title = "Otto", device = "box", agent_id = "otto", updated = NOW - 700, created = NOW - 7000 },
}
local TASKS: { any } = {
	{ id = "t-report", title = "Read the Q3 report", device = "mac", agent_id = "scout", status = "input", updated = NOW - 120, created = NOW - 600 },
	{ id = "t-release", title = "Cut the release", device = "box", agent_id = "otto", status = "failed", updated = NOW - 200, created = NOW - 400 },
	{ id = "t-notes", title = "Write the notes", device = "mac", agent_id = "ada", status = "working", updated = NOW - 30, created = NOW - 300 },
}

local function show(agents: { any }, chats: { any })
	roster.now:set({ state = "ready", agents = agents, groups = {} } :: any)
	local now = table.clone(sessions.now:peek()) :: any
	now.state = "ready"
	now.here = "mac"
	now.devices = DEVICES
	now.chats = chats
	sessions.now:set(now)
end

local function both(a: { any }, b: { any }): { any }
	local out = table.clone(a)
	for _, v in b do
		table.insert(out, v)
	end
	return out
end

ui.command {
	id = "dock_fixture.team",
	title = "dock_fixture.team",
	run = function()
		show(AGENTS, both(MAINS, TASKS))
	end,
}
-- Everyone at rest: nothing waits for the person.
ui.command {
	id = "dock_fixture.calm",
	title = "dock_fixture.calm",
	run = function()
		show(AGENTS, MAINS)
	end,
}
ui.command {
	id = "dock_fixture.none",
	title = "dock_fixture.none",
	run = function()
		show({}, {})
	end,
}
-- The dock at the other edge, cut to its content or not.
local function window(edge: string, shaped: boolean)
	local w = table.clone(dock.window:peek())
	w.edge = edge
	w.shaped = shaped
	dock.window:set(w)
end
-- A call with Ada, as the app says it stands, and the call over.
ui.command {
	id = "dock_fixture.in_call",
	title = "dock_fixture.in_call",
	run = function()
		dock.call:set({ phase = "active", agent = "ada", orb = "speaking" } :: any)
	end,
}
ui.command {
	id = "dock_fixture.call_over",
	title = "dock_fixture.call_over",
	run = function()
		dock.call:set({ phase = "idle" } :: any)
	end,
}
-- Nobody to call: the chief has no chat of its own yet, and neither has anyone else.
ui.command {
	id = "dock_fixture.nobody_to_call",
	title = "dock_fixture.nobody_to_call",
	run = function()
		local agents: { any } = {}
		for _, a in AGENTS do
			local copy = table.clone(a)
			copy.mainChatId = nil
			table.insert(agents, copy)
		end
		show(agents, both(MAINS, TASKS))
	end,
}
ui.command {
	id = "dock_fixture.left",
	title = "dock_fixture.left",
	run = function()
		window("left", true)
	end,
}
ui.command {
	id = "dock_fixture.whole",
	title = "dock_fixture.whole",
	run = function()
		window("right", false)
	end,
}

if ui.shared("window", ""):peek() == "dock" then
	-- In the dock's own window the team arrives a moment after it opens, as it does from the engine: the window shows itself then.
	ui.after(1500, function()
		show(AGENTS, both(MAINS, TASKS))
	end)
else
	show(AGENTS, both(MAINS, TASKS))
	if ui.shared("dock.previewable", false):peek() then
		pcall(ui.invoke, "dock.preview")
	end
end

return require("@app/dock/view").Dock()
