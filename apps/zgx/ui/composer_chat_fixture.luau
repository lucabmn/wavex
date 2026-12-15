-- The chat page's composer as `chat_fixture` shows it, with a team of agents to mention and a file search that can be left hanging: for the composer's own tests and pictures.
local root = require("./chat_fixture")
local files = require("@app/screens/files/api")
local roster = require("@account/roster")

roster.now:set {
	state = "ready",
	agents = {
		{ id = "maya", name = "Maya", role = "Frontend", homeDeviceId = "mac" },
		-- Jonas's own chat is the fixture's first ("Long chat").
		{ id = "jonas", name = "Jonas", role = "Backend", homeDeviceId = "box", mainChatId = "s1" },
		{ id = "ida", name = "Ida", role = "Reviews", homeDeviceId = "mac" },
	},
	groups = {},
}

ui.command {
	id = "composer.agent_arrives",
	title = "Another teammate comes online",
	run = function()
		local now = table.clone(roster.now:peek())
		now.agents = table.clone(now.agents)
		table.insert(now.agents, 1, { id = "ada", name = "Ada", role = "Design", homeDeviceId = "mac" })
		roster.now:set(now)
	end,
}

local search = (files :: any).search
ui.command {
	id = "composer.search_hangs",
	title = "The file search answers nothing yet",
	run = function()
		(files :: any).search = function(): any
			return { after = function() end }
		end
	end,
}
ui.command {
	id = "composer.search_answers",
	title = "The file search answers again",
	run = function()
		(files :: any).search = search
	end,
}
-- A crowd as the agents' studio may hold: thirty, a chief, groups for some, some with no role, no device or no icon, and one with no name yet.
ui.command {
	id = "composer.crowd",
	title = "Thirty agents, some with little said of them",
	run = function()
		local agents = {}
		for i = 1, 30 do
			local a: { [string]: any } = { id = `c{i}`, name = `Agent {string.char(64 + ((i - 1) % 26) + 1)}{i}` }
			if i % 3 ~= 0 then
				a.role = if i == 1 then "Chief of staff" else "Teammate"
			end
			if i % 4 ~= 0 then
				a.homeDeviceId = if i % 2 == 0 then "mac" else "box"
			end
			if i % 5 == 0 then
				a.groupId = "eng"
			end
			if i % 7 ~= 0 then
				a.icon = { hue = "blue" }
			end
			a.chief = if i == 1 then true else nil
			table.insert(agents, a)
		end
		-- And one still being made: nothing said of it but its id.
		table.insert(agents, { id = "c31" })
		roster.now:set { state = "ready", agents = agents, groups = { { id = "eng", name = "Engineering" } } }
	end,
}
ui.command {
	id = "composer.no_agents",
	title = "No agents in the team",
	run = function()
		roster.now:set { state = "ready", agents = {}, groups = {} }
	end,
}

return root
