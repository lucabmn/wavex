-- What a fresh worktree gets before its agent starts: files copied from the project and
-- commands started in order (src/environment.rs; contract target/polish/VERTRAG-ROUTINEN.md,
-- part B). Kept on the project's computer only. A fixture stands in for the calls by
-- replacing the functions here.

local sessions = require("@account/sessions")

local M = {}

export type Ready = { kind: string, port: number?, text: string? } -- exit | port | output | none
export type Startup = { id: string?, title: string, command: string, ready: Ready }
export type Environment = { copy: { string }, startup: { Startup }, waitForReady: boolean, timeoutSeconds: number }
export type Suggestion = { path: string, bytes: number? }
export type Step = { id: string, title: string, state: string, detail: string?, terminalId: string? }
-- The open chat's preparation; state "none" while the engine says nothing of one.
export type Chat = { chat: string, state: string, steps: { Step } }

M.READY = { "exit", "port", "output", "none" }
M.MAX_FILES = 50
M.MAX_STARTUP = 20
M.MIN_TIMEOUT = 10
M.MAX_TIMEOUT = 3600
M.DEFAULT_TIMEOUT = 300

-- The open chat's preparation, as its computer sends it.
M.chat_now = ui.shared("environment.chat", nil :: Chat?)

-- A call that settles even where the host has no such action: as "unsupported".
local function call(name: string, arg: any): any
	local ok, promise = pcall(ui.call, name, arg)
	if ok then
		return promise
	end
	return {
		after = function(_self: any, _done: any, failed: ((any) -> ())?)
			if failed then
				failed({ message = "unsupported" })
			end
		end,
	}
end

function M.get(space: string, device: string?): any
	return call("environment.get", { space = space, device = device })
end

function M.set(space: string, device: string?, environment: Environment): any
	return call("environment.set", { space = space, device = device, environment = environment })
end

function M.suggest(space: string, device: string?): any
	return call("environment.suggest", { space = space, device = device })
end

function M.resolve(chat: string, device: string?, action: string): any
	return call("environment.resolve", { chat = chat, device = device, action = action })
end

function M.watch(chat: string, device: string?, stop: boolean?)
	pcall(ui.invoke, "environment.watch", { chat = chat, device = device, stop = stop })
end

-- Whether `device` prepares fresh worktrees: it says so.
function M.can(device: string?): boolean
	if not device then
		return false
	end
	for _, d in sessions.devices:get() do
		if d.id == device then
			return (d :: any).environment == true
		end
	end
	return false
end

-- Why `path` can't be copied, as a key; nil when it can. Only paths inside the project.
function M.path_wrong(path: string): string?
	if path == "" then
		return "empty"
	end
	if string.sub(path, 1, 1) == "/" or string.sub(path, 1, 1) == "\\" or string.match(path, "^%a:") then
		return "outside"
	end
	for part in string.gmatch(path, "[^/\\]+") do
		if part == ".." then
			return "outside"
		end
	end
	return nil
end

-- A size in words a person reads: "312 B", "4 KB".
function M.size_words(bytes: number?): string
	if not bytes then
		return ""
	end
	if bytes < 1024 then
		return `{bytes} B`
	elseif bytes < 1024 * 1024 then
		return `{math.max(1, math.floor(bytes / 1024 + 0.5))} KB`
	end
	return `{math.floor(bytes / (1024 * 1024) * 10 + 0.5) / 10} MB`
end

-- Where a preparation is: the step running or failed, and how far along.
function M.progress(c: Chat?): (Step?, number, number)
	if not c then
		return nil, 0, 0
	end
	local done = 0
	local at: Step? = nil
	for _, s in c.steps or {} do
		if s.state == "ready" then
			done += 1
		elseif not at and (s.state == "running" or s.state == "failed") then
			at = s
		end
	end
	if not at then
		for _, s in c.steps or {} do
			if s.state == "waiting" then
				at = s
				break
			end
		end
	end
	return at, done, #(c.steps or {})
end

return M
