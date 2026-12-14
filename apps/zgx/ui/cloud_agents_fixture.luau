-- Personal homes, Cloud catalog and registry changes for the headless agents page.
local shell = require("@app/agents_page_fixture")
local sessions = require("@account/sessions")
local roster = require("@account/roster")
local route = require("@app/screens/shell/route")

local function command(id: string, run: () -> ())
	ui.command { id = "agents_page." .. id, title = id, run = run }
end

command("signed_out", function()
	ui.shared("account", {} :: any):set({ state = "signed_out", env = "test" })
end)

for _, kind in { "capable", "legacy", "away", "old_version", "old_engine", "gone" } do
	command(kind, function()
		local now = table.clone(sessions.now:peek())
		local list: { any } = {}
		for _, d in now.devices do
			local copy: any = table.clone(d)
			copy.agents = true
			copy.cloud_agents = kind ~= "legacy" and kind ~= "old_engine"
			copy.version = if kind == "old_version" or kind == "old_engine" then "2.1.0" else "3.0.0"
			copy.online = kind ~= "away"
			if kind ~= "gone" or d.id ~= "box" then
				table.insert(list, copy)
			end
		end
		now.devices = list
		sessions.now:set(now)
	end)
end

for _, kind in { "cloud_catalog", "empty_catalog", "local_catalog" } do
	command(kind, function()
		ui.shared("chat.catalog", {} :: any):set({
			state = "ready",
			device = if kind == "local_catalog" then "mac" else "cloud",
			complete = true,
			harnesses = { { id = "codex", label = "Codex", mark = "openai" } },
			models = if kind == "empty_catalog" then {} else { { value = "codex/gpt", label = "GPT", harness = "codex" } },
		})
	end)
end

for _, kind in { "private", "pending" } do
	command(kind, function()
		local agent = {
			id = "nova", name = "Nova", homeDeviceId = "box", place = "cloud", mainChatId = "nova-main",
			runDeviceId = if kind == "private" then "cloud-agent-12345678-1234-4abc-8def-123456789abc" else nil,
		}
		roster.now:set({ state = "ready", agents = { agent }, groups = {} } :: any)
		route.agent("nova")
	end)
end

for _, kind in { "delete", "archive", "allowIntegration" } do
	command("cloud_request_" .. kind, function()
		roster.requests:set({ requests = {
			{ id = "ask-" .. kind, kind = kind, agentName = "Nova", targetId = "nova", status = "pending", reach = "mail" },
		} } :: any)
	end)
end

return shell
