-- A stand-in for the engine's Boxes (account/boxes): made-up Boxes in every state, commands that move them along, and each call noted in the state `box_calls`. Until a command offers them there are none, as with an engine that doesn't know Boxes.

local boxes = require("@account/boxes") :: any

local M = {}

local said: { string } = {}
local calls = ui.state("box_calls", "")
local function note(what: string)
	table.insert(said, what)
	calls:set(table.concat(said, ","))
end
M.note = note

local refuse_next: string? = nil
local hold_next = false
local held: { ok: (any) -> (), bad: (any) -> (), value: any }? = nil

local function answer(value: any): any
	local refused, hold = refuse_next, hold_next
	refuse_next, hold_next = nil, false
	return {
		after = function(_: any, ok: ((any) -> ())?, bad: ((any) -> ())?)
			if hold then
				held = { ok = ok or function() end, bad = bad or function() end, value = value }
			elseif refused then
				ui.after(0, function()
					if bad then
						bad({ message = refused })
					end
				end)
			else
				ui.after(0, function()
					if ok then
						ok(value)
					end
				end)
			end
		end,
	}
end

M.answer = answer

local SETTINGS = { cpus = 4, memoryMb = 4096, idleMinutes = 30, carryEnvFiles = true, carryLoginsToCubicle = false }

-- `patch` replaces whole fields of what the engine says.
function M.publish(patch: { [string]: any })
	local now = table.clone(boxes.now:peek())
	for k, v in patch do
		now[k] = v
	end
	boxes.now:set(now)
end

function M.offer()
	M.publish {
		known = true,
		["local"] = { available = true, prepared = true },
		cubicle = { connected = true, label = "Example team" },
		settings = SETTINGS,
	}
end

-- A Box's own fields, changed; `state = "gone"` takes it away.
function M.change(device: string, patch: { [string]: any })
	local list = {}
	for _, b in boxes.now:peek().boxes do
		if b.deviceId ~= device then
			table.insert(list, b)
			continue
		end
		if patch.state ~= "gone" then
			local next = table.clone(b)
			next.error = nil
			next.step = nil
			for k, v in patch do
				next[k] = v
			end
			table.insert(list, next)
		end
	end
	M.publish { boxes = list }
end

function M.add(box: any)
	local list = table.clone(boxes.now:peek().boxes)
	table.insert(list, box)
	M.publish { boxes = list }
end

function M.made(chat: string, provider: string): string
	local device = `sbx-{chat}`
	M.add { deviceId = device, provider = provider, chatId = chat, state = "creating", step = "machine", createdAt = 1 }
	return device
end

boxes.ask_action = function(args: any): any
	note(`{args.action}:{args.device}`)
	local reply = answer(nil)
	local after = reply.after
	reply.after = function(self: any, ok: any, bad: any)
		after(self, function(v: any)
			if args.action == "stop" then
				M.change(args.device, { state = "stopped" })
			elseif args.action == "delete" then
				M.change(args.device, { state = "gone" })
			elseif args.action == "retry" then
				M.change(args.device, { state = "creating", step = "machine" })
			else
				M.change(args.device, { state = "running" })
			end
			if ok then
				ok(v)
			end
		end, bad)
	end
	return reply
end
boxes.copy = function(chat: string): any
	note(`copy:{chat}`)
	return answer({ branch = "wavex/fix-the-build", commits = 3 })
end
boxes.prepare = function(): any
	note("prepare")
	M.publish { ["local"] = { available = true, prepared = false, preparing = { step = "template", done = 2, total = 5 } } }
	return answer(nil)
end
boxes.set_settings = function(s: any): any
	note(`settings:{s.cpus}|{s.memoryMb}|{s.idleMinutes}|{s.carryEnvFiles}|{s.carryLoginsToCubicle}`)
	if not refuse_next then
		M.publish { settings = table.clone(s) }
	end
	return answer(nil)
end
boxes.set_token = function(token: string): any
	-- The length and not the words: a token stands nowhere, not in a test's log either.
	note(`token:{#token}`)
	if not refuse_next then
		M.publish { cubicle = { connected = true, label = "Example team" } }
	end
	return answer(nil)
end
boxes.remove_token = function(): any
	note("remove_token")
	M.publish { cubicle = { connected = false } }
	return answer(nil)
end

local function each(run: (b: any) -> ())
	for _, b in table.clone(boxes.now:peek().boxes) do
		run(b)
	end
end
local function command(id: string, title: string, run: () -> ())
	ui.command { id = `boxes.{id}`, title = title, run = run }
end

command("offer", "Boxes: both kinds can be used", M.offer)
command("first", "Boxes: none was made here yet", function()
	M.offer()
	M.publish { ["local"] = { available = true, prepared = false } }
end)
command("unavailable", "Boxes: this computer can't run any", function()
	M.offer()
	M.publish { ["local"] = { available = false, reason = "Turn on virtualization in this computer's firmware settings to use Boxes." } }
end)
command("no_token", "Boxes: no Cubicle token", function()
	M.offer()
	M.publish { cubicle = { connected = false } }
end)
command("token_expired", "Boxes: the Cubicle token ran out", function()
	M.offer()
	M.publish { cubicle = { connected = false, reason = "Cubicle no longer accepts this token. Enter a new one." } }
end)
command("unknown", "Boxes: the engine hasn't said yet", function()
	M.publish { known = false }
end)
command("outdated", "Boxes: the engine is from before them", function()
	M.publish { known = false, outdated = true }
end)
for _, step in { "runtime", "template", "machine", "project", "engine" } do
	command(`step_{step}`, `Boxes: each is at "{step}"`, function()
		each(function(b)
			M.change(b.deviceId, { state = "creating", step = step })
		end)
	end)
end
command("run", "Boxes: each runs", function()
	each(function(b)
		M.change(b.deviceId, { state = "running" })
	end)
end)
command("stop_all", "Boxes: each has stopped", function()
	each(function(b)
		M.change(b.deviceId, { state = "stopped" })
	end)
end)
command("fail", "Boxes: each failed", function()
	each(function(b)
		M.change(b.deviceId, { state = "failed", error = "Not enough memory for another Box. Stop an idle one and try again." })
	end)
end)
local function noticed(words: string): () -> ()
	return function()
		each(function(b)
			M.change(b.deviceId, { state = "running", error = words })
		end)
	end
end
command("notice", "Boxes: each runs, but without a Git sign-in", noticed("Git isn't signed in for git.example.com here, so the Box can't push there."))
command("notice_other", "Boxes: each runs, but without some files", noticed("2 of your personal files were too large to bring along."))
command("limits", "Boxes: this computer has 8 vCPU and 8 GB to give", function()
	M.publish { ["local"] = { available = true, prepared = true, maxCpus = 8, maxMemoryMb = 8192 } }
end)
command("small", "Boxes: this computer has less to give than is set", function()
	M.publish { ["local"] = { available = true, prepared = true, maxCpus = 2, maxMemoryMb = 2048 } }
end)
command("logins", "Boxes: logins go to Cubicle", function()
	local settings = table.clone(boxes.now:peek().settings)
	settings.carryLoginsToCubicle = true
	M.publish { settings = settings }
end)
command("light", "Boxes: the light theme", function()
	local scheme = (require("@ds/palettes") :: any).scheme
	ui.theme.follow_system(false)
	ui.theme.current:set(scheme.light)
end)
command("refuse", "Boxes: the next call is refused", function()
	refuse_next = "Cubicle didn't accept this token."
end)
command("refuse_run", "Boxes: the next one can't be started for an action", function()
	refuse_next = "Wavex couldn't start this Box to run the action."
end)
command("hold", "Boxes: the next call waits", function()
	hold_next = true
end)
command("release", "Boxes: the waiting call is answered", function()
	local h = held
	held = nil
	if h then
		h.ok(h.value)
	end
end)

return M
