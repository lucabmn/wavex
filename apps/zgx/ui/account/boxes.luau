-- Boxes: the isolated machines a chat can run in, on this computer or at Cubicle, as the engine keeps them (src/boxes.rs; docs/design/boxes.md).
-- One belongs to one chat or one agent and is the device `sbx-…` its chats are on. Nothing here makes one: a new chat asks for it when it's created (account/sessions `create`).

local sessions = require("@account/sessions")

local M = {}

export type Provider = "local" | "cubicle"
export type State = "creating" | "running" | "stopped" | "failed"
export type Step = "runtime" | "template" | "machine" | "project" | "engine"
export type Box = {
	deviceId: string,
	provider: Provider,
	chatId: string?,
	agentId: string?,
	state: State,
	step: string?,
	-- Why it failed; of one that runs, what it had to do without.
	error: string?,
	createdAt: any?,
}
export type Preparing = { step: string, done: number?, total: number? }
export type Settings = {
	cpus: number,
	memoryMb: number,
	idleMinutes: number,
	carryEnvFiles: boolean,
	carryLoginsToCubicle: boolean,
}
-- `known` is whether this computer's engine has said so yet: until then no Box is offered, and none is started. `outdated` is an engine from before Boxes, which never will.
export type Now = {
	known: boolean,
	outdated: boolean?,
	["local"]: { available: boolean?, reason: string?, prepared: boolean?, preparing: Preparing?, maxCpus: number?, maxMemoryMb: number? },
	cubicle: { connected: boolean?, label: string?, reason: string? },
	settings: any,
	boxes: { Box },
}

M.now = ui.shared("boxes", { known = false, ["local"] = {}, cubicle = {}, settings = {}, boxes = {} } :: Now)
M.PROVIDERS = { "local", "cubicle" } :: { Provider }

-- A Box in a list of devices: the value stands for one that isn't made yet.
local PLACE = "box:"
function M.place(provider: Provider): string
	return PLACE .. provider
end
function M.provider_at(place: string?): Provider?
	for _, provider in M.PROVIDERS do
		if place == PLACE .. provider then
			return provider
		end
	end
	return nil
end

-- The only two names the interface has for it.
function M.name(provider: string?): string
	return ui.t(if provider == "cubicle" then "boxes.name.cubicle" else "boxes.name.box"):get()
end

function M.is_box(device: string?): boolean
	return device ~= nil and string.sub(device, 1, 4) == "sbx-"
end

function M.on_device(device: string?): Box?
	if not M.is_box(device) then
		return nil
	end
	for _, b in M.now:get().boxes do
		if b.deviceId == device then
			return b
		end
	end
	return nil
end

-- The Box made for this chat: deleting the chat deletes it. A side chat in the same Box isn't its owner.
function M.of_chat(chat: string?): Box?
	if chat == nil then
		return nil
	end
	for _, b in M.now:get().boxes do
		if b.chatId == chat then
			return b
		end
	end
	return nil
end

-- What a device that is a Box is called: by its provider, where this computer keeps it.
function M.device_name(device: string?): string
	local b = M.on_device(device)
	return M.name(b and b.provider)
end

-- A device's name as the interface shows it: a Box is never called by the name its machine gave itself.
function M.called(device: { id: string, name: string }): string
	return if M.is_box(device.id) then M.device_name(device.id) else device.name
end

-- The computer that answers for a device about agents, models and logins: this one for a Box it keeps or would make, for the Box gets them from here.
function M.home(device: string?): string?
	if M.provider_at(device) or M.on_device(device) then
		return sessions.here:get()
	end
	return device
end

function M.usable(provider: Provider): boolean
	local now = M.now:get()
	if not now.known then
		return false
	end
	return if provider == "cubicle" then now.cubicle.connected == true else now["local"].available == true
end

-- Why no Box can be made there, in words; nothing when one can.
function M.reason(provider: Provider): string?
	if M.usable(provider) then
		return nil
	end
	local now = M.now:get()
	if not now.known then
		return ui.t(if now.outdated then "boxes.failure.outdated" else "boxes.reason.unknown"):get()
	end
	local said = if provider == "cubicle" then now.cubicle.reason else now["local"].reason
	if said and said ~= "" then
		return said
	end
	return ui.t(if provider == "cubicle" then "boxes.reason.cubicle" else "boxes.reason.local"):get()
end

-- Whether a Box there starts without the person's logins, so an agent can't answer in it until they sign in there.
function M.without_logins(provider: Provider?): boolean
	return provider == "cubicle" and M.usable(provider) and M.now:get().settings.carryLoginsToCubicle ~= true
end

-- The notices put away, by Box and with their words: one comes back only when it says something else.
local put_away = ui.persist("boxes_notices_put_away", {} :: { [string]: string })

-- What a running Box had to do without, such as a Git sign-in. Nothing failed.
function M.notice(b: Box): string?
	if b.state ~= "running" or not b.error or b.error == "" then
		return nil
	end
	return if put_away:get()[b.deviceId] == b.error then nil else b.error
end

function M.put_notice_away(device: string)
	local next = {}
	for _, b in M.now:peek().boxes do
		next[b.deviceId] = if b.deviceId == device then b.error else put_away:peek()[b.deviceId]
	end
	put_away:set(next)
end

-- Whether the next Box there is the first one, which takes minutes and not seconds.
function M.first(provider: string?): boolean
	local now = M.now:get()
	return provider ~= "cubicle" and now.known and now["local"].prepared ~= true
end

-- A session's Box as its chat shows it. From the moment the chat is sent to the moment the engine has written the Box down it is being made.
function M.shown(session: any): { state: string, step: string?, error: string?, notice: string?, provider: string?, first: boolean }?
	if not session then
		return nil
	end
	local b = M.on_device(session.device) or M.of_chat(session.id)
	if b then
		return { state = b.state, step = b.step, error = b.error, notice = M.notice(b), provider = b.provider, first = M.first(b.provider) }
	end
	if session.box and not M.is_box(session.device) then
		return { state = "creating", provider = session.box, first = M.first(session.box) }
	end
	return nil
end

-- What went wrong, as the host said it: a sentence, or a word this page has one for.
function M.failure(error: any): string
	local said: any = if type(error) == "string" then error elseif type(error) == "table" or type(error) == "userdata" then error.message else nil
	if type(said) == "string" and string.find(said, " ", 1, true) then
		return said
	end
	local word = if said == "outdated" or said == "offline" or said == "signed_out" then said else "failed"
	return ui.t(`boxes.failure.{word}`):get()
end

export type Action = "start" | "stop" | "retry" | "delete"
-- What is being done to a Box, or what kept the last thing from happening, for its chat to say. A caller that says it itself gives `failed`.
M.doing = ui.state("boxes_doing", {} :: { [string]: { action: Action, busy: boolean?, failure: string? } })

function M.ask_action(args: { [string]: any }): any
	return ui.call("boxes.action", args)
end

local function set_doing(device: string, doing: any)
	local all = table.clone(M.doing:peek())
	all[device] = doing
	M.doing:set(all)
end

local function busy(device: string): boolean
	local now = M.doing:peek()[device]
	return now ~= nil and now.busy == true
end

local function follow(device: string, action: Action, asked: any, done: (() -> ())?, failed: ((why: string) -> ())?)
	set_doing(device, { action = action, busy = true })
	asked:after(function()
		set_doing(device, nil)
		if done then
			done()
		end
	end, function(error: any)
		local why = M.failure(error)
		set_doing(device, if failed then nil else { action = action, failure = why })
		if failed then
			failed(why)
		end
	end)
end

function M.act(device: string, action: Action, done: (() -> ())?, failed: ((why: string) -> ())?)
	if not busy(device) then
		follow(device, action, M.ask_action({ device = device, action = action }), done, failed)
	end
end

-- Something else starts this Box, such as an action run in it: its chat says that it starts until the returned function is called.
function M.waking(device: string): () -> ()
	if busy(device) then
		return function() end
	end
	set_doing(device, { action = "start", busy = true })
	return function()
		set_doing(device, nil)
	end
end

-- The one thing that helps a Box that doesn't run: what was refused, once more, or making it again, or starting it.
function M.get_going(device: string)
	local doing, box = M.doing:peek()[device], nil
	for _, b in M.now:peek().boxes do
		if b.deviceId == device then
			box = b
		end
	end
	M.act(device, if doing and doing.failure then doing.action elseif box and box.state == "failed" then "retry" else "start")
end

-- Deletes the Box by deleting its chat, which takes the Box with it. `act(…, "delete")` is for one whose chat is gone.
function M.delete_with_chat(device: string, chat: string, failed: (why: string) -> ())
	if not busy(device) then
		follow(device, "delete", sessions.delete(chat), nil, failed)
	end
end

function M.forget_failure(device: string)
	set_doing(device, nil)
end

function M.copy(chat: string): any
	return ui.call("boxes.copy", { chat = chat })
end

function M.prepare(): any
	return ui.call("boxes.prepare", {})
end

function M.set_settings(settings: Settings): any
	return ui.call("boxes.set_settings", settings)
end

function M.set_token(token: string): any
	return ui.call("boxes.set_token", { token = token })
end

function M.remove_token(): any
	return ui.call("boxes.remove_token", {})
end

return M
