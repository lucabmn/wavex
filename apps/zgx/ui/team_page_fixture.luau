-- The agents pages with a team beside the person's own agents, for the team pages' tests: a research agent the member may use (with a chat, one its agent started, and one put away), a finance agent they may only see, one put away and one whose device is gone, two team devices (one still expected), and three people.

local shell = require("@app/agents_page_fixture")
local integrations = require("@account/integrations")
local team = require("@account/team")
local route = require("@app/screens/shell/route")

local chats = ui.shared("fixture.chats", {} :: { [string]: any })

local NOW = os.time()

local function atlas(manage: boolean): any
	return {
		id = "t-atlas",
		name = "Atlas",
		role = "Research desk",
		groupId = "desk",
		groupName = "Desk",
		icon = { emoji = "🧭", hue = "teal" },
		homeDeviceId = "tdev-1",
		instructions = if manage then "Answer from the team's reports, and say where each number is from." else nil,
		config = if manage then { harness = "claude-code", model = "opus", sandbox = "workspace-write", modelOptions = {} } else nil,
		allowedIntegrations = { "outlook", "sharepoint" },
		allowedServers = if manage then { "linear" } else nil,
		right = if manage then "manage" else "use",
		canChat = true,
		canManage = manage,
		consented = true,
		consentedAt = NOW - 86400,
		integrationsKnown = true,
		chats = {
			{ id = "tc-q3", agent = "t-atlas", title = "Q3 numbers", thread = "tc-q3", readOnly = false, archived = false, status = "working", created = NOW - 900, updated = NOW - 60 },
			{ id = "tc-q3-sources", agent = "t-atlas", title = "Collect the sources", thread = "tc-q3", readOnly = true, readOnlyReason = "startedByAgent", archived = false, status = "done", created = NOW - 800, updated = NOW - 300, memberName = "Mara" },
			{ id = "tc-plan", agent = "t-atlas", title = "Offsite plan", thread = "tc-plan", readOnly = false, archived = false, status = "input", created = NOW - 5000, updated = NOW - 4000 },
			{ id = "tc-old", agent = "t-atlas", title = "Last year's audit", thread = "tc-old", readOnly = false, archived = true, created = NOW - 90000, updated = NOW - 80000 },
		},
	}
end

local LEDGER: any = {
	id = "t-ledger",
	name = "Ledger",
	role = "Finance",
	homeDeviceId = "tdev-1",
	right = "see",
	canChat = false,
	canManage = false,
	consented = false,
	-- Which apps it may read is told to everyone who sees it.
	integrationsKnown = true,
	allowedIntegrations = { "netsuite" },
	chats = {},
}
local RETIRED: any = {
	id = "t-retired",
	name = "Scribe",
	role = "Meeting notes",
	homeDeviceId = "tdev-1",
	archived = true,
	right = "manage",
	canChat = false,
	canManage = true,
	consented = false,
	integrationsKnown = true,
	allowedIntegrations = {},
	-- The person's own chat with it: read only since the agent was put away, and still theirs.
	chats = { { id = "tc-notes", agent = "t-retired", title = "Monday stand-up", thread = "tc-notes", readOnly = true, readOnlyReason = "agentArchived", archived = false, created = NOW - 7000, updated = NOW - 6000 } },
}
local STRANDED: any = {
	id = "t-stranded",
	name = "Courier",
	role = "Sends the weekly digest",
	homeDeviceId = "tdev-gone",
	homeMissing = true,
	right = "manage",
	canChat = false,
	canManage = true,
	consented = false,
	integrationsKnown = true,
	allowedIntegrations = {},
	chats = { { id = "tc-digest", agent = "t-stranded", title = "Weekly digest", thread = "tc-digest", readOnly = true, readOnlyReason = "agentHomeless", archived = false, created = NOW - 9000, updated = NOW - 8000 } },
}

local GROUPS: { any } = { { id = "desk", name = "Desk", createdAt = "2026-02-01T00:00:00Z" } }
local DEVICES: { any } = {
	{ id = "tdev-1", name = "Team box", enrolled = true, listed = true, created = NOW - 400000, platform = "linux", version = "3.0.0", online = true, seen = NOW - 20 },
	{ id = "tdev-2", name = "Build server", enrolled = false, listed = true, created = NOW - 600 },
}
local GRANTS: { any } = {
	{ agentId = "t-atlas", memberId = "everyone", level = "use" },
	{ agentId = "t-atlas", memberId = "u-jonas", level = "manage" },
	{ agentId = "t-ledger", memberId = "u-mara", level = "see" },
}
-- Three people of the organization: the person (an admin), a member, and one the team names by no id.
local MEMBERS: { any } = {
	{ id = "m-mara", memberId = "u-mara", name = "Mara Lindqvist", email = "mara@example.test", role = "admin", you = true },
	{ id = "m-jonas", memberId = "u-jonas", name = "Jonas Petrov", email = "jonas@example.test", role = "member", you = false },
	{ id = "m-ines", name = "Ines Okafor", email = "ines@example.test", role = "member", you = false },
}

local function show(now: { [string]: any })
	local said: { [string]: any } = { state = "ready", access = "member", org = "org-1", member = "u-mara", synced = true, admin = false, agents = {}, groups = {}, devices = {}, grants = {} }
	for key, value in now do
		said[key] = value
	end
	team.now:set(said :: any)
end

local function member()
	show { agents = { atlas(false), LEDGER }, groups = GROUPS, devices = { DEVICES[1] }, grants = { GRANTS[1], GRANTS[3] } }
end
local function admin()
	show { admin = true, agents = { atlas(true), LEDGER, RETIRED, STRANDED }, groups = GROUPS, devices = DEVICES, grants = GRANTS }
end

ui.command { id = "team_page.member", title = "team_page.member", run = member }
ui.command { id = "team_page.admin", title = "team_page.admin", run = admin }
-- A member who keeps Atlas and is no admin.
ui.command {
	id = "team_page.manager",
	title = "team_page.manager",
	run = function()
		show { agents = { atlas(true), LEDGER, RETIRED }, groups = GROUPS, devices = { DEVICES[1] }, grants = GRANTS }
	end,
}
-- An admin of a team that has nothing yet.
ui.command {
	id = "team_page.empty_admin",
	title = "team_page.empty_admin",
	run = function()
		show { admin = true }
	end,
}
-- A member the team shares nothing with.
ui.command {
	id = "team_page.empty_member",
	title = "team_page.empty_member",
	run = function()
		show {}
	end,
}
-- What this device last kept of the team, before the team was heard from.
ui.command {
	id = "team_page.unsynced",
	title = "team_page.unsynced",
	run = function()
		show { synced = false, agents = { atlas(false), LEDGER }, groups = GROUPS, devices = { DEVICES[1] } }
	end,
}
ui.command {
	id = "team_page.unheard",
	title = "team_page.unheard",
	run = function()
		show { synced = false }
	end,
}
ui.command {
	id = "team_page.closed",
	title = "team_page.closed",
	run = function()
		show { access = "closed", reason = "You were removed from this organization", agents = { atlas(false) }, devices = { DEVICES[1] } }
	end,
}
ui.command {
	id = "team_page.none",
	title = "team_page.none",
	run = function()
		show { access = "none", org = "", member = "" }
	end,
}
-- The team shows the member's chat no more.
ui.command {
	id = "team_page.unshared",
	title = "team_page.unshared",
	run = function()
		local a = atlas(false)
		a.chats = {}
		show { agents = { a, LEDGER }, groups = GROUPS, devices = { DEVICES[1] } }
	end,
}
-- Atlas was given another app since the member agreed.
ui.command {
	id = "team_page.pending",
	title = "team_page.pending",
	run = function()
		local a = atlas(false)
		a.allowedIntegrations = { "outlook", "sharepoint", "notion" }
		a.consentedApps = { "outlook", "sharepoint" }
		a.unconsentedApps = { "notion" }
		show { agents = { a, LEDGER }, groups = GROUPS, devices = { DEVICES[1] } }
	end,
}
-- The apps this computer knows by name.
ui.command {
	id = "team_page.apps",
	title = "team_page.apps",
	run = function()
		integrations.now:set({
			state = "ready",
			available = true,
			apps = {
				{ id = "outlook", name = "Outlook", connection = { id = "ca_1", state = "connected" } },
				{ id = "sharepoint", name = "SharePoint" },
				{ id = "notion", name = "Notion" },
			},
		} :: any)
	end,
}

local function answered(value: any): any
	return {
		after = function(_, ok: (any) -> ())
			ui.after(0, function()
				ok(value)
			end)
		end,
	}
end
-- For a picture: the team answers, with nobody to ask. A test asks the app instead and never runs this.
ui.command {
	id = "team_page.answers",
	title = "team_page.answers",
	run = function()
		local stub = team :: any
		-- Which apps this computer knows is the app's to ask: here it stays as the fixture said it.
		local known = integrations :: any
		known.load = function() end
		stub.members = function()
			return answered(MEMBERS)
		end
		stub.device_harnesses = function()
			return answered({
				{ id = "claude-code", label = "Claude Code", fits = true },
				{ id = "codex", label = "Codex", fits = true },
				{ id = "yolo", label = "Yolo", fits = false },
			})
		end
		stub.device_models = function(_, harness: string)
			return answered(if harness == "codex" then { { id = "gpt-5.5", label = "GPT-5.5" } } else { { id = "opus", label = "Opus" }, { id = "sonnet", label = "Sonnet" } })
		end
		stub.add_device = function(name: string?)
			return answered({
				id = "tdev-3",
				name = name,
				enrolled = false,
				created = os.time(),
				command = "wavex login --code org_01HZX4T9.team-org_01HZX4T9.tdev-4f1c9a27-d0b8-4e6f-9a1c-2d3e4f5a6b7c.Qm9vdHN0cmFwLWNvZGUtZm9yLWEtcGljdHVyZQ",
				expires = os.time() + 900,
			})
		end
	end,
}

local function talk(id: string, title: string, messages: { any }, running: boolean, queue: { any }?)
	-- A reply carries the words Copy gives, as the app's rows (src/chat.rs) do.
	for _, m in messages do
		if m.role == "assistant" and m.copy == nil then
			m.copy = m.text
		end
	end
	chats:set_key({ id }, { messages = messages, session = { id = id, state = "ready", title = title, running = running, team = true, queue = queue or {} } })
end
talk("tc-q3", "Q3 numbers", {
	{ id = "q1", role = "user", text = "What did we book in Q3, and how does it compare to the plan?" },
	{ id = "q2", role = "assistant", text = "Bookings came to 4.2M against a plan of 3.9M. The gap is the two renewals that closed early." },
}, true)
talk("tc-q3-sources", "Collect the sources", {
	{ id = "s1", role = "user", text = "Collect the reports the Q3 answer rests on." },
	{ id = "s2", role = "assistant", text = "Three reports: the bookings export, the plan of record, and the renewals list." },
	-- Still at work: a chat the agent started is read while it runs, and never stopped from here.
}, true)
-- The team's device took the words the test sent to Q3 numbers: they are a message of the chat now, under the id they waited under.
ui.command {
	id = "team_page.echo",
	title = "team_page.echo",
	run = function()
		local now = chats:peek()["tc-q3"]
		local messages = table.clone(now.messages)
		table.insert(messages, { id = "q-sent", role = "user", text = "And against last year?" })
		talk("tc-q3", "Q3 numbers", messages, true)
	end,
}
-- The words the test sent wait in the chat's room for the team's device, under the id they were sent under.
ui.command {
	id = "team_page.queued",
	title = "team_page.queued",
	run = function()
		local now = chats:peek()["tc-q3"]
		talk("tc-q3", "Q3 numbers", table.clone(now.messages), false, { { id = "q-sent", text = "And against last year?" } })
	end,
}
-- The run they started failed on the team's device: they left the room, the turn ended in error, and the error is in the chat, as the engine writes a failed run (an error part, shown quoted).
ui.command {
	id = "team_page.failed",
	title = "team_page.failed",
	run = function()
		local now = chats:peek()["tc-q3"]
		local messages = table.clone(now.messages)
		table.insert(messages, { id = "q-sent", role = "user", text = "And against last year?" })
		table.insert(messages, { id = "q-err", role = "assistant", text = "> The harness this agent is set to can't run with the access a team's agent has in a member's chat" })
		talk("tc-q3", "Q3 numbers", messages, false)
	end,
}
-- Atlas lives on a device the team has, but the one Q3 numbers ran on was removed: that chat alone is only read.
ui.command {
	id = "team_page.chat_device_gone",
	title = "team_page.chat_device_gone",
	run = function()
		local a = atlas(false)
		a.chats[1].readOnly = true
		a.chats[1].readOnlyReason = "agentHomeless"
		show { agents = { a, LEDGER }, groups = GROUPS, devices = { DEVICES[1] }, grants = { GRANTS[1], GRANTS[3] } }
	end,
}
-- The engine heard the organization's name from the sign-in, and names it otherwise than the account's list does.
ui.command {
	id = "team_page.org_named",
	title = "team_page.org_named",
	run = function()
		local now = table.clone(team.now:peek()) :: any
		now.orgName = "Northwind Traders"
		team.now:set(now)
	end,
}
-- The run failed before the words were ever shown in the chat's room: the chat's row says it failed, and its messages are as they were.
ui.command {
	id = "team_page.failed_unseen",
	title = "team_page.failed_unseen",
	run = function()
		local a = atlas(false)
		a.chats[1].status = "failed"
		a.chats[1].updated = NOW
		show { agents = { a, LEDGER }, groups = GROUPS, devices = { DEVICES[1] }, grants = { GRANTS[1], GRANTS[3] } }
		local now = chats:peek()["tc-q3"]
		talk("tc-q3", "Q3 numbers", table.clone(now.messages), false)
	end,
}
talk("tc-notes", "Monday stand-up", { { id = "n1", role = "assistant", text = "Notes from Monday are in." } }, false)
talk("tc-digest", "Weekly digest", { { id = "d1", role = "assistant", text = "This week's digest went out to the list." } }, false)

ui.command {
	id = "team_page.open",
	title = "team_page.open",
	run = function()
		route.agents()
	end,
}
for _, agent in { "t-atlas", "t-ledger", "t-retired", "t-stranded", "t-gone" } do
	ui.command {
		id = `team_page.agent.{agent}`,
		title = `team_page.agent.{agent}`,
		run = function()
			route.team_agent(agent)
		end,
	}
end
for chat, agent in { ["tc-q3"] = "t-atlas", ["tc-plan"] = "t-atlas", ["tc-q3-sources"] = "t-atlas", ["tc-notes"] = "t-retired", ["tc-digest"] = "t-stranded" } do
	ui.command {
		id = `team_page.chat.{chat}`,
		title = `team_page.chat.{chat}`,
		run = function()
			route.open_team_chat(chat, agent)
		end,
	}
end
ui.command {
	id = "team_page.devices",
	title = "team_page.devices",
	run = function()
		route.settings("devices")
	end,
}
ui.command {
	id = "team_page.new",
	title = "team_page.new",
	run = function()
		require("@app/screens/agents/editor").open_team(nil)
	end,
}
ui.command {
	id = "team_page.edit",
	title = "team_page.edit",
	run = function()
		require("@app/screens/agents/editor").open_team("t-atlas")
	end,
}
ui.command {
	id = "team_page.edit_stranded",
	title = "team_page.edit_stranded",
	run = function()
		require("@app/screens/agents/editor").open_team("t-stranded")
	end,
}
-- A second team device that signed in, for an agent to be put on instead.
ui.command {
	id = "team_page.two_devices",
	title = "team_page.two_devices",
	run = function()
		local devices = table.clone(DEVICES)
		table.insert(devices, { id = "tdev-4", name = "Mac mini", enrolled = true, listed = true, created = NOW - 300000, platform = "macos", version = "3.0.0", online = false, seen = NOW - 7200 })
		show { admin = true, agents = { atlas(true), LEDGER, RETIRED, STRANDED }, groups = GROUPS, devices = devices, grants = GRANTS }
	end,
}
-- The member may only see Atlas now: the right to use it was taken back, and their chats with it are still listed.
ui.command {
	id = "team_page.demoted",
	title = "team_page.demoted",
	run = function()
		local a = atlas(false)
		a.right = "see"
		a.canChat = false
		show { agents = { a, LEDGER }, groups = GROUPS, devices = { DEVICES[1] }, grants = { GRANTS[3] } }
	end,
}
-- An admin who keeps Atlas and isn't given it to use: the engine says so of their own old chats with it (`noRight`), and the edge gives them none of what was said there.
ui.command {
	id = "team_page.keeper_no_right",
	title = "team_page.keeper_no_right",
	run = function()
		local a = atlas(true)
		a.canChat = false
		for _, c in a.chats do
			if c.readOnlyReason == nil then
				c.readOnly = true
				c.readOnlyReason = "noRight"
			end
		end
		show { admin = true, agents = { a, LEDGER, RETIRED, STRANDED }, groups = GROUPS, devices = DEVICES, grants = GRANTS }
	end,
}
-- A newer engine says why a chat is read only in a word this app doesn't know yet.
ui.command {
	id = "team_page.unknown_reason",
	title = "team_page.unknown_reason",
	run = function()
		local a = atlas(false)
		for _, c in a.chats do
			if c.id == "tc-q3" then
				c.readOnly = true
				c.readOnlyReason = "somethingNewer"
			end
		end
		show { agents = { a, LEDGER }, groups = GROUPS, devices = { DEVICES[1] }, grants = { GRANTS[1], GRANTS[3] } }
	end,
}
-- The engine says Atlas's device is gone, and says nothing of its chats yet: they still read as writable.
ui.command {
	id = "team_page.stranded_open",
	title = "team_page.stranded_open",
	run = function()
		local a = atlas(false)
		a.homeMissing = true
		a.canChat = false
		show { agents = { a, LEDGER }, groups = GROUPS, devices = { DEVICES[1] }, grants = { GRANTS[1], GRANTS[3] } }
	end,
}
ui.command {
	id = "team_page.rights",
	title = "team_page.rights",
	run = function()
		require("@app/screens/agents/team_grants").open("t-atlas")
	end,
}

return shell
