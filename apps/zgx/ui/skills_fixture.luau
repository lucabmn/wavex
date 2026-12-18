-- The shell with Settings → Skills answered by a stand-in for the engine's SkillSync (account/skill_sync): skills in every state, two deleted ones, earlier versions, and commands for the states the page can't reach by itself (unavailable, empty, off, unreachable).
-- Each call is noted in the state `skill_calls` ("action:device:key:…"), for tests to read.

local skill_sync = require("@account/skill_sync") :: any
local route = require("@app/screens/shell/route")

local NOW = os.time()
local function ms(seconds_ago: number): number
	return (NOW - seconds_ago) * 1000
end
local LAPTOP = { id = "laptop", name = "laptop" }
local BOX = { id = "box", name = "devbox" }
local HERE = { id = "mac", name = "MacBook Pro" }

local function skill(root: string, path: string, name: string, state: string, extra: { [string]: any }?): any
	local s: { [string]: any } = {
		key = `{root}/{name}`,
		root = root,
		rootPath = path,
		name = name,
		path = `{path}/{name}`,
		state = state,
		detail = nil,
		message = nil,
		size = 14 * 1024,
		files = 3,
		changedAt = ms(300),
		changedOn = LAPTOP,
		versions = 3,
	}
	for k, v in extra or {} do
		s[k] = v
	end
	return s
end

local function fresh(): any
	return {
		enabled = true,
		available = true,
		reason = nil,
		lastSyncAt = ms(120),
		pending = 3,
		skills = {
			skill("claude", "~/.claude/skills", "release-notes", "synced", { changedOn = LAPTOP, changedAt = ms(300) }),
			skill("claude", "~/.claude/skills", "pdf-tools", "uploading", { changedOn = HERE, changedAt = ms(10) }),
			skill("claude", "~/.claude/skills", "brand-voice", "downloading", { changedOn = BOX, changedAt = ms(70) }),
			skill("claude", "~/.claude/skills", "sql-helper", "localOnly", { changedOn = HERE, changedAt = ms(2 * 86400) }),
			skill("claude", "~/.claude/skills", "video-assets", "skipped", { detail = "tooLarge", size = 24 * 1024 * 1024 }),
			skill("codex", "~/.codex/skills", "triage", "waiting", { detail = "toolMissing", changedOn = LAPTOP, changedAt = ms(3600) }),
			skill("codex", "~/.codex/skills", "deploy-checklist", "waiting", { detail = "offline", changedOn = HERE, changedAt = ms(40) }),
			skill("codex", "~/.codex/skills", "lint-fix", "error", { detail = "failed", message = "Upload failed: the connection was reset.", changedOn = HERE, changedAt = ms(900) }),
			skill("agents", "~/.agents/skills", "monorepo-map", "skipped", { detail = "tooManyFiles", files = 2812 }),
			skill("agents", "~/.agents/skills", "shared-kit", "skipped", { detail = "link" }),
			skill("agents", "~/.agents/skills", "linked-kit", "waiting", { detail = "link" }),
			skill("agents", "~/.agents/skills", "private-notes", "skipped", { detail = "unreadable", changedOn = HERE }),
			skill("agents", "~/.agents/skills", "design-system", "skipped", { detail = "quota", changedOn = BOX }),
		},
		removed = {
			{ key = "claude/old-helper", root = "claude", name = "old-helper", removedAt = ms(2 * 86400), removedOn = LAPTOP },
			{ key = "codex/scratch", root = "codex", name = "scratch", removedAt = ms(5 * 3600), removedOn = HERE },
		},
	}
end

local model = fresh()
local broken = false

local said: { string } = {}
local calls = ui.state("skill_calls", "")
local function note(what: string)
	table.insert(said, what)
	calls:set(table.concat(said, ","))
end

local function answer(value: any, refused: string?): any
	return {
		after = function(_, ok: (any) -> (), fail: ((any) -> ())?)
			ui.after(0, function()
				if refused then
					if fail then
						fail(refused)
					end
				else
					ok(value)
				end
			end)
		end,
	}
end

local function copy(v: any): any
	if type(v) ~= "table" then
		return v
	end
	local out = {}
	for k, x in v do
		out[k] = copy(x)
	end
	return out
end

local function find(key: string): (any, number?)
	for i, s in model.skills do
		if s.key == key then
			return s, i
		end
	end
	return nil, nil
end

local VERSIONS = {
	{ id = "v3", savedAt = ms(300), savedOn = LAPTOP, size = 14 * 1024, files = 3, current = true },
	{ id = "v2", savedAt = ms(26 * 3600), savedOn = HERE, size = 13 * 1024, files = 3, current = false },
	{ id = "v1", savedAt = ms(9 * 86400), savedOn = BOX, size = 900, files = 1, current = false },
}

skill_sync.call = function(action: string, params: { [string]: any }?, device: string?): any
	local p = params or {}
	local on = device or skill_sync.here() or ""
	note(`{action}:{on}:{p.key or ""}:{if p.enabled ~= nil then tostring(p.enabled) else ""}{if p.localOnly ~= nil then tostring(p.localOnly) else ""}:{p.version or ""}`)
	if broken then
		return answer(nil, "The engine is restarting.")
	end
	if action == "setEnabled" then
		model.enabled = p.enabled == true
	elseif action == "setLocalOnly" then
		local s = find(p.key)
		if s then
			s.state = if p.localOnly then "localOnly" else "synced"
			s.changedOn, s.changedAt = HERE, os.time() * 1000
		end
	elseif action == "versions" then
		return answer({ versions = copy(VERSIONS) })
	elseif action == "restore" then
		if p.version == "fail" then
			return answer(nil, "That version is no longer kept.")
		end
		for i, r in model.removed do
			if r.key == p.key then
				table.remove(model.removed, i)
				table.insert(model.skills, skill(r.root, if r.root == "claude" then "~/.claude/skills" else "~/.codex/skills", r.name, "synced", { changedOn = HERE, changedAt = os.time() * 1000 }))
				break
			end
		end
		if p.version then
			for _, v in VERSIONS do
				v.current = v.id == p.version
			end
		end
	elseif action == "syncNow" then
		model.pending = 0
		model.lastSyncAt = os.time() * 1000
		for _, s in model.skills do
			if s.state == "uploading" or s.state == "downloading" then
				s.state = "synced"
			end
		end
	end
	return answer(copy(model))
end

local function command(id: string, run: () -> ())
	ui.command { id = id, title = id, menu = "Fixture", run = run }
end
command("skills.open", function()
	route.settings("skills")
end)
for _, reason in { "signedOut", "team", "cloud", "local" } do
	command(`skills.reason.{reason}`, function()
		model.available = false
		model.reason = reason
	end)
end
command("skills.empty", function()
	model.skills = {}
	model.removed = {}
	model.pending = 0
end)
command("skills.off", function()
	model.enabled = false
end)
command("skills.broken", function()
	broken = true
end)
command("skills.mended", function()
	broken = false
end)
command("skills.reset", function()
	model = fresh()
	broken = false
end)

return require("@app/shell_fixture")
