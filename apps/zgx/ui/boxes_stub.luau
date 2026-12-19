-- A stand-in for the engines' Boxes (account/boxes): made-up Boxes in every state, commands that move them along, and each call noted in the state `box_calls`, with `@` and the computer where it went to another one. Until a command offers them there are none, as with an engine that doesn't know Boxes.

local boxes = require("@account/boxes") :: any
local sessions = require("@account/sessions") :: any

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

-- The same of another computer.
function M.publish_on(computer: string, patch: { [string]: any })
	local all = table.clone(boxes.elsewhere:peek())
	local now = table.clone(all[computer] or { known = false, reached = false, ["local"] = {}, cubicle = {}, settings = {}, boxes = {} })
	for k, v in patch do
		now[k] = v
	end
	all[computer] = now
	boxes.elsewhere:set(all)
end

-- The computer that keeps a Box, where it is another one.
local function kept_on(device: string): string?
	for computer, now in boxes.elsewhere:peek() do
		for _, b in now.boxes do
			if b.deviceId == device then
				return computer
			end
		end
	end
	return nil
end

-- A Box's own fields, changed; `state = "gone"` takes it away.
function M.change(device: string, patch: { [string]: any })
	local list = {}
	local on = kept_on(device)
	for _, b in (if on then boxes.elsewhere:peek()[on] else boxes.now:peek()).boxes do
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
	if on then
		M.publish_on(on, { boxes = list })
	else
		M.publish { boxes = list }
	end
end

function M.add(box: any, on: string?)
	local list = table.clone((if on then boxes.elsewhere:peek()[on] else boxes.now:peek()).boxes)
	table.insert(list, box)
	if on then
		M.publish_on(on, { boxes = list })
	else
		M.publish { boxes = list }
	end
end

function M.made(chat: string, provider: string, on: string?): string
	local device = `sbx-{chat}`
	M.add({ deviceId = device, provider = provider, chatId = chat, state = "creating", step = "machine", createdAt = 1 }, on)
	return device
end

-- The person's other computers, where a command brought them: Studio and Loft keep Boxes and are online, Cabin laptop keeps some and is off. What has no `boxes` is from before them.
local SOON = 86400
local others: { any } = {}
local projects: { any } = {}
local function computer(id: string, name: string, online: boolean): any
	return { id = id, name = name, platform = "linux", here = false, online = online, boxes = true, seen = ui.now() / 1000 + (if online then SOON else -2 * 3600) }
end
-- A fixture that makes its list of devices anew says so here, or they'd be gone.
function M.with_computers(now: any): any
	local next = table.clone(now)
	for field, more in { devices = others, projects = projects } :: { [string]: any } do
		local mine: { [string]: boolean } = {}
		for _, x in more do
			mine[x.id] = true
		end
		local list = {}
		for _, x in now[field] do
			if not mine[x.id] then
				table.insert(list, x)
			end
		end
		for _, x in more do
			table.insert(list, x)
		end
		next[field] = list
	end
	return next
end
local function show_computers()
	sessions.now:set(M.with_computers(sessions.now:peek()))
end
function M.patch_computer(id: string, patch: { [string]: any })
	local next = {}
	for _, d in others do
		local c = table.clone(d)
		if d.id == id then
			for k, v in patch do
				c[k] = v
			end
		end
		table.insert(next, c)
	end
	others = next
	show_computers()
end
local THERE = { cpus = 8, memoryMb = 16384, idleMinutes = 60, carryEnvFiles = false, carryLoginsToCubicle = false }
local function ready(id: string)
	M.publish_on(id, { known = true, reached = true, ["local"] = { available = true, prepared = true }, cubicle = { connected = false }, settings = THERE })
end
function M.two()
	M.offer()
	others = { computer("studio", "Studio", true) }
	projects = {
		{ id = "quarry", name = "Quarry", device = "studio", path = "/srv/quarry", git = true, github = "acme/quarry" },
		{ id = "atlas-studio", name = "Atlas", device = "studio", path = "/srv/atlas", git = true, github = "acme/atlas" },
		{ id = "sketches", name = "Sketches", device = "studio", path = "/srv/sketches", git = false },
	}
	show_computers()
	ready("studio")
end
function M.four()
	M.two()
	others = { others[1], computer("loft", "Loft", true), computer("cabin", "Cabin laptop", false) }
	show_computers()
	ready("loft")
	M.publish_on("cabin", { known = true, reached = false, ["local"] = { available = true, prepared = true }, cubicle = { connected = false }, settings = THERE })
end
function M.off(id: string)
	M.patch_computer(id, { online = false, seen = ui.now() / 1000 - 300 })
	M.publish_on(id, { reached = false })
end

local function to(on: string?): string
	return if on then `@{on}` else ""
end

boxes.ask_action = function(args: any): any
	note(`{args.action}:{args.device}{to(args.on)}`)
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
boxes.ask_copy = function(args: any): any
	note(`copy:{args.chat}{to(args.on)}`)
	return answer({ branch = "wavex/fix-the-build", commits = 3 })
end
local function said_by(on: string?, patch: { [string]: any })
	if on then
		M.publish_on(on, patch)
	else
		M.publish(patch)
	end
end
boxes.prepare = function(on: string?): any
	note(`prepare{to(on)}`)
	said_by(on, { ["local"] = { available = true, prepared = false, preparing = { step = "template", done = 2, total = 5 } } })
	return answer(nil)
end
boxes.set_settings = function(s: any, on: string?): any
	note(`settings:{s.cpus}|{s.memoryMb}|{s.idleMinutes}|{s.carryEnvFiles}|{s.carryLoginsToCubicle}{to(on)}`)
	if not refuse_next and not hold_next then
		said_by(on, { settings = table.clone(s) })
	end
	return answer(nil)
end
boxes.set_token = function(token: string, on: string?): any
	-- The length and not the words: a token stands nowhere, not in a test's log either.
	note(`token:{#token}{to(on)}`)
	if not refuse_next then
		said_by(on, { cubicle = { connected = true, label = "Example team" } })
	end
	return answer(nil)
end
boxes.remove_token = function(on: string?): any
	note(`remove_token{to(on)}`)
	said_by(on, { cubicle = { connected = false } })
	return answer(nil)
end

local function each(run: (b: any) -> ())
	local all = table.clone(boxes.now:peek().boxes)
	for _, now in boxes.elsewhere:peek() do
		for _, b in now.boxes do
			table.insert(all, b)
		end
	end
	for _, b in all do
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
command("two", "Boxes: another computer, Studio, keeps some too", M.two)
command("four", "Boxes: Studio and Loft keep some, and Cabin laptop, which is off", M.four)
command("studio_off", "Boxes: Studio goes offline", function()
	M.off("studio")
end)
command("studio_on", "Boxes: Studio is online again", function()
	M.patch_computer("studio", { online = true, seen = ui.now() / 1000 + SOON })
	M.publish_on("studio", { reached = true })
end)
command("studio_silent", "Boxes: Studio is online and can't be asked", function()
	M.publish_on("studio", { reached = false })
end)
command("studio_asking", "Boxes: Studio hasn't answered yet", function()
	M.publish_on("studio", { known = false, reached = false, ["local"] = {}, cubicle = {}, settings = {}, boxes = {} })
end)
command("studio_unavailable", "Boxes: Studio can't run any", function()
	M.publish_on("studio", { ["local"] = { available = false, reason = "Turn on virtualization in this computer's firmware settings to use Boxes." } })
end)
command("studio_old", "Boxes: Studio has a Wavex from before them", function()
	M.patch_computer("studio", { boxes = false })
	local all = table.clone(boxes.elsewhere:peek())
	all.studio = nil
	boxes.elsewhere:set(all)
end)
command("studio_outdated", "Boxes: Studio keeps Boxes for itself alone", function()
	M.patch_computer("studio", { boxes = false, boxes_outdated = true })
end)
command("studio_cubicle", "Boxes: Cubicle is connected on Studio", function()
	M.publish_on("studio", { cubicle = { connected = true, label = "Example team" } })
end)
command("studio_first", "Boxes: none was made on Studio yet", function()
	M.publish_on("studio", { ["local"] = { available = true, prepared = false } })
end)
command("studio_empty", "Boxes: Studio has no copy of Atlas", function()
	local next = {}
	for _, p in projects do
		if p.id ~= "atlas-studio" then
			table.insert(next, p)
		end
	end
	local now = table.clone(sessions.now:peek())
	local list = {}
	for _, p in now.projects do
		if p.id ~= "atlas-studio" then
			table.insert(list, p)
		end
	end
	projects, now.projects = next, list
	sessions.now:set(now)
end)
command("studio_gone", "Boxes: Studio was removed", function()
	local now = table.clone(sessions.now:peek())
	local list = {}
	for _, d in now.devices do
		if d.id ~= "studio" then
			table.insert(list, d)
		end
	end
	others, now.devices = {}, list
	sessions.now:set(now)
	boxes.elsewhere:set({})
end)
command("long_names", "Boxes: Studio has a very long name", function()
	M.patch_computer("studio", { name = "Workstation in the upstairs office by the window" })
end)
command("refuse_outdated", "Boxes: the next call finds a Wavex that is too old", function()
	refuse_next = "outdated"
end)
command("refuse_offline", "Boxes: the next call doesn't get there", function()
	refuse_next = "offline"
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
