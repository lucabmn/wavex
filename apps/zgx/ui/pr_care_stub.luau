-- The host's pull request settings (pr_care.* and reviews.*, VERTRAG-PR.md) for the shell fixture:
-- absent until a command says otherwise, as on a computer without `pr-care-v1`, so pages that don't
-- look at them stay as they were. Required by settings_stub.

local sessions = require("@account/sessions")
local pull_requests = require("@app/screens/settings/pull_requests") :: any

local M = {}

-- "absent" | "ok" | "failed" | "slow": what get_settings does; "refuse_set" makes the next set fail.
local mode = ui.state("pr_care_stub_mode", "absent")
local refuse_set = ui.state("pr_care_stub_refuse_set", false)
local values = ui.state("pr_care_stub_values", {
	default = "ask",
	reactions = { checks = "react", reviews = "context", conflicts = "react" },
	wake_limit = 5,
} :: any)
local autos = ui.state("pr_care_stub_autos", { atlas = "once" } :: { [string]: string })
-- Projects whose automatic review fails to load.
local auto_fails = ui.state("pr_care_stub_auto_fails", {} :: { [string]: boolean })
M.calls = ui.state("pr_care_stub_calls", {} :: { string })

local function settled(value: any, word: string?): any
	local p = {}
	function p.after(_self: any, ok: ((any) -> ())?, bad: ((any) -> ())?)
		if word then
			if bad then
				bad({ message = word })
			end
		elseif ok then
			ok(value)
		end
	end
	return p
end

local function never(): any
	local p = {}
	function p.after(_self: any, _ok: any, _bad: any) end
	return p
end

pull_requests.call = function(name: string, arg: any?): any
	M.calls:push(`{name}:{ui.json.encode(arg or {})}`)
	local m = mode:peek()
	if m == "absent" then
		error(`no host action "{name}"`, 0)
	end
	if name == "pr_care.get_settings" then
		if m == "failed" then
			return settled(nil, "offline: Wavex isn't running")
		elseif m == "slow" then
			return never()
		end
		return settled(values:peek())
	elseif name == "pr_care.set_settings" then
		if refuse_set:peek() then
			refuse_set:set(false)
			return settled(nil, "refused")
		end
		local now = table.clone(values:peek())
		if arg.default then
			now.default = arg.default
		end
		if arg.wake_limit then
			now.wake_limit = arg.wake_limit
		end
		if arg.reactions then
			local r = table.clone(now.reactions)
			for k, v in arg.reactions do
				r[k] = v
			end
			now.reactions = r
		end
		values:set(now)
		return settled(now)
	elseif name == "reviews.get_settings" then
		if auto_fails:peek()[arg.project_id] then
			return settled(nil, "offline")
		end
		return settled({ auto = autos:peek()[arg.project_id] or "off" })
	elseif name == "reviews.set_settings" then
		if refuse_set:peek() then
			refuse_set:set(false)
			return settled(nil, "refused")
		end
		local now = table.clone(autos:peek())
		now[arg.project_id] = arg.auto
		autos:set(now)
		return settled({ auto = arg.auto })
	end
	return settled(nil, "not supported")
end

-- This computer says it has pull request care, and two of its projects are on GitHub.
local function has_it(say: boolean?)
	local now = table.clone(sessions.now:peek()) :: any
	local devices = {}
	for _, d in now.devices or {} do
		local c = table.clone(d)
		if c.here then
			c.pr_care = say
		end
		table.insert(devices, c)
	end
	now.devices = devices
	local projects = {}
	local quarry = false
	for _, p in now.projects or {} do
		local c = table.clone(p)
		if c.id == "atlas" then
			c.github = "acme/atlas"
		end
		quarry = quarry or c.id == "quarry"
		table.insert(projects, c)
	end
	if not quarry then
		table.insert(projects, { id = "quarry", name = "Quarry", device = now.here, path = "/work/quarry", git = true, github = "acme/quarry" })
	end
	now.projects = projects
	sessions.now:set(now)
end

local function command(id: string, title: string, run: () -> ())
	ui.command { id = id, title = title, run = run }
end

command("pr_care_stub.ok", "Pull request settings: this computer has them", function()
	mode:set("ok")
	has_it(true)
end)
command("pr_care_stub.failed", "Pull request settings: they fail to load", function()
	mode:set("failed")
	has_it(true)
end)
command("pr_care_stub.slow", "Pull request settings: still loading", function()
	mode:set("slow")
	has_it(true)
end)
command("pr_care_stub.quiet_device", "Pull request settings: answered, though this computer said nothing of them", function()
	mode:set("ok")
	has_it(nil)
end)
command("pr_care_stub.says_no", "Pull request settings: this computer says it lacks them", function()
	mode:set("ok")
	has_it(false)
end)
command("pr_care_stub.refuse_set", "Pull request settings: the next change fails", function()
	refuse_set:set(true)
end)
command("pr_care_stub.quarry_fails", "Pull request settings: Quarry's automatic review fails to load", function()
	auto_fails:set({ quarry = true })
end)
command("pr_care_stub.no_projects", "Pull request settings: no GitHub projects here", function()
	local now = table.clone(sessions.now:peek()) :: any
	local projects = {}
	for _, p in now.projects or {} do
		local c = table.clone(p)
		c.github = nil
		if c.id ~= "quarry" then
			table.insert(projects, c)
		end
	end
	now.projects = projects
	sessions.now:set(now)
end)

return M
