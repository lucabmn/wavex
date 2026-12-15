-- The dock with a team in it, for its tests (src/dock.rs) and for looking at it: a chief who isn't first in the list, a researcher stopped on the person, a release agent whose task failed on a computer that is off, and one put away; and each agent's own conversation, served to the chat panel as the host serves it (src/chat.rs). Run as `fixture=dock_fixture.luau`, a development build shows it in the dock's real window too.

ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()

local roster = require("@account/roster")
local sessions = require("@account/sessions")
local dock = require("@app/dock/model")
local AgentMentions = require("@ds/agent_mentions")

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

-- Each agent's own conversation, as the host would serve it.
local HISTORY: { [string]: { any } } = {
	["ada-main"] = {
		{ id = "a1", role = "user", text = "Morning! What's on for today?" },
		{
			id = "a2",
			role = "assistant",
			text = "Morning. Three things:\n\n1. **Scout** needs your call on the Q3 report.\n2. Otto's release failed on the build box, which is off.\n3. I'm writing the notes from yesterday's review.",
		},
		{ id = "a3", role = "user", text = "Start with the notes, I'll look at Scout's question." },
		{ id = "a4", role = "assistant", text = "On it. I'll put them in `notes/2026-12-13.md` and tell you when they're ready." },
		-- Otto mentioned as the composer sends it: a chip in the words, and under them the lines for Ada about him (ds/agent_mentions).
		{
			id = "a5",
			role = "user",
			text = AgentMentions.refer("And remind [Otto](wavex-agent:otto) to retry once the box is back.", function(id: string): any
				return if id == "otto" then { id = "otto", name = "Otto", role = "Releases", device = "Build box" } else nil
			end),
		},
		{ id = "a6", role = "assistant", text = "Done: Otto retries the release as soon as the build box comes online." },
	},
	["scout-main"] = {
		{ id = "s1", role = "user", text = "Can you read the Q3 report and pull out what changed since Q2?" },
		{ id = "s2", role = "assistant", text = "Reading it now. It's long, so I'll start with the summary tables." },
	},
	["otto-main"] = {},
}
-- Ada at work on the office: what she read, a picture of it, what she changed, and the test she runs now.
local AT_WORK: { any } = {
	{
		id = "w1",
		role = "user",
		text = "The office looks cramped. Can you give the desks more room?",
		attachments = { { kind = "image", name = "The office", src = "assets/composer/shell.png" } },
	},
	{
		id = "w2",
		role = "assistant",
		streaming = true,
		blocks = {
			{ id = "b1", kind = "text", text = "Sure. I'll look at how the floor is laid out first." },
			{
				id = "b2",
				kind = "tools",
				tools = {
					{ id = "t1", kind = "read", verb = "Read", target = "ui/ds/office.luau" },
					{ id = "t2", kind = "read", verb = "Read", target = "ui/ds/office_draw.luau" },
					{ id = "t3", kind = "search", verb = "Searched", target = "desk pitch" },
				},
			},
			{ id = "b3", kind = "text", text = "The desks sit at a fixed **96 pt** pitch. This is how the floor looks now:" },
			{ id = "b4", kind = "images", images = { { id = "i1", path = "C:\\Users\\ada\\office\\before.png", name = "The office now" } } },
			{ id = "b5", kind = "tools", tools = { { id = "t4", kind = "edit", verb = "Edited", target = "office_draw.luau", added = 12, removed = 4 } } },
			{ id = "b6", kind = "text", text = "Desks now get 120 pt each. Checking that nothing else moved:" },
			{
				id = "b7",
				kind = "tools",
				live = true,
				tools = {
					{ id = "t5", kind = "exec", verb = "Ran", target = "cargo fmt --check" },
					{ id = "t6", kind = "exec", verb = "Running", target = "cargo test office", live = true },
				},
			},
		},
	},
}
-- A long conversation, to scroll in.
local LONG: { any } = {}
for i = 1, 12 do
	table.insert(LONG, { id = `l{i}u`, role = "user", text = `Where are we with step {i}?` })
	table.insert(LONG, { id = `l{i}a`, role = "assistant", text = `Step {i} is done. I checked it twice and wrote down what changed in the notes.` })
end
local SESSIONS: { [string]: any } = {}
local SHOWN: { [string]: { any } } = {}

-- Pictures come from the files the fixture has: the host would read them from the chat's device.
do
	local pictures = require("@app/screens/chat/reply_images") :: any
	pictures.read = function(_target: any, _path: string): any
		return { after = function(_self: any, ok: (any) -> ()) ok({ src = "assets/composer/shell.png" }) end }
	end
end

local chat_session = ui.shared("chat.session", nil :: any)
local chat_messages = ui.shared("chat.messages", {} :: { any })

-- The chat the panel asks for, served: what its agent's conversation holds.
local function serve()
	local id = dock.open_chat()
	if not id then
		return
	end
	local s = table.clone(SESSIONS[id] or {})
	s.id = id
	s.state = "ready"
	s.device = s.device or "mac"
	s.cwd = s.cwd or "C:\\Users\\ada\\office"
	chat_session:set(s)
	chat_messages:set(SHOWN[id] or HISTORY[id] or {})
end
ui.effect(function()
	dock.opened:get()
	dock.task:get()
	ui.after(0, serve)
end)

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

local function command(id: string, run: () -> ())
	ui.command { id = `dock_fixture.{id}`, title = `dock_fixture.{id}`, run = run }
end

command("team", function()
	show(AGENTS, both(MAINS, TASKS))
end)
-- Everyone at rest: nothing waits for the person.
command("calm", function()
	show(AGENTS, MAINS)
end)
command("none", function()
	show({}, {})
end)
-- The dock at the other edge, cut to its content or not.
local function window(edge: string, shaped: boolean)
	local w = table.clone(dock.window:peek())
	w.edge = edge
	w.shaped = shaped
	dock.window:set(w)
end
-- A call with Ada, as the app says it stands, and the call over.
command("in_call", function()
	dock.call:set({ phase = "active", agent = "ada", orb = "speaking" } :: any)
end)
command("call_over", function()
	dock.call:set({ phase = "idle" } :: any)
end)
-- Nobody to call: the chief has no chat of its own yet, and neither has anyone else.
command("nobody_to_call", function()
	local agents: { any } = {}
	for _, a in AGENTS do
		local copy = table.clone(a)
		copy.mainChatId = nil
		table.insert(agents, copy)
	end
	show(agents, both(MAINS, TASKS))
end)
command("left", function()
	window("left", true)
end)
-- The sidebar as the person left it: folded to its rail, or made small.
command("collapsed", function()
	dock.window:patch({ collapsed = true })
end)
command("primary", function()
	dock.window:patch({ primary = true })
end)
command("small", function()
	dock.window:patch({ width = 100, height = 100 })
end)
command("mac", function()
	window("right", false)
	dock.window:patch({ resizable = true })
end)
command("whole", function()
	window("right", false)
end)
command("light", function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-light")
end)
command("dark", function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-dark")
end)

local function open(agent: string, chat: string, session: { [string]: any }?, messages: { any }?)
	SESSIONS[chat] = session or {}
	SHOWN[chat] = messages
	ui.batch(function()
		dock.opened:set("")
		dock.opened:set(agent)
	end)
	serve()
end

-- Ada's chat open beside the strip, with what was said in it.
command("open", function()
	open("ada", "ada-main")
end)
-- Ada at work on a reply: its dots.
command("open_working", function()
	open("ada", "ada-main", { running = true })
end)
-- Ada at work with tools: her steps as quiet lines, the one under way shimmering, and the pictures in the conversation.
command("open_tools", function()
	open("ada", "ada-main", { running = true }, AT_WORK)
end)
-- A long conversation scrolled up from its end: both cut edges fade, and a button goes back down.
command("open_long", function()
	open("ada", "ada-main", {}, LONG)
end)
-- A call with Scout while Ada's chat is open, and one with Ada herself.
command("call_other", function()
	dock.call:set({ phase = "active", agent = "scout", orb = "speaking" } :: any)
	open("ada", "ada-main")
end)
command("call_this", function()
	dock.call:set({ phase = "active", agent = "ada", orb = "listening" } :: any)
	open("ada", "ada-main")
end)
-- Scout stopped on the person: a command to approve.
command("open_approval", function()
	open("scout", "scout-main", {
		ask = {
			request = "r1",
			kind = "approval",
			approval = { title = "Run this command?", command = "curl -o q3.pdf https://reports.example.com/q3.pdf", cwd = "~/research" },
		},
	})
end)
-- Scout asking which way to go.
command("open_question", function()
	open("scout", "scout-main", {
		ask = {
			request = "q1",
			kind = "question",
			question = {
				header = "Question",
				text = "Which quarter should I compare Q3 with?",
				options = {
					{ value = "q2", label = "Q2 2026", detail = "The quarter before." },
					{ value = "q3-25", label = "Q3 2025", detail = "The same quarter a year ago." },
				},
			},
		},
	})
end)
-- Otto, whose conversation has nothing in it yet.
command("open_empty", function()
	open("otto", "otto-main")
end)
command("pinned", function()
	open("ada", "ada-main")
	dock.pinned:set(true)
end)
command("close", function()
	dock.opened:set("")
end)
-- A dozen agents: more than the strip shows, so it scrolls.
command("twelve", function()
	local names = { "Ada", "Scout", "Otto", "Mira", "Juno", "Felix", "Iris", "Theo", "Nova", "Remy", "Lena", "Kai" }
	local agents: { any } = {}
	local chats: { any } = {}
	for i, name in names do
		local id = string.lower(name)
		table.insert(agents, {
			id = id,
			name = name,
			role = "Agent",
			chief = i == 1,
			homeDeviceId = "mac",
			mainChatId = `{id}-main`,
			createdAt = `2026-01-{string.format("%02d", i)}T00:00:00Z`,
		})
		table.insert(chats, { id = `{id}-main`, title = name, device = "mac", agent_id = id, updated = NOW - i * 60, created = NOW - 9000 })
	end
	table.insert(chats, { id = "t-mira", title = "Sort the inbox", device = "mac", agent_id = "mira", status = "working", updated = NOW - 30, created = NOW - 300 })
	table.insert(chats, { id = "t-juno", title = "Check the invoices", device = "mac", agent_id = "juno", status = "input", updated = NOW - 40, created = NOW - 300 })
	show(agents, chats)
end)

if ui.shared("window", ""):peek() == "dock" then
	-- In the dock's own window the team arrives a moment after it opens, as it does from the engine: the window shows itself then.
	ui.after(1500, function()
		show(AGENTS, both(MAINS, TASKS))
	end)
else
	show(AGENTS, both(MAINS, TASKS))
	-- Seen without the app (a picture of it): the window as it is on Windows, on a screen with room for the panel.
	if not dock.window:peek().available then
		dock.window:set({ on = true, available = true, edge = "right", shaped = true, room = 680, top = 120 } :: any)
	end
	if ui.shared("dock.previewable", false):peek() then
		pcall(ui.invoke, "dock.preview")
	end
end

return require("@app/dock/view").Dock()
