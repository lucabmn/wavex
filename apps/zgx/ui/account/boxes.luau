-- Boxes: the isolated machines a chat can run in, on one of the person's computers or at Cubicle, as the engines keep them (src/boxes.rs; docs/design/boxes.md).
-- One belongs to one chat or one agent and is the device `sbx-…` its chats are on. Nothing here makes one: a new chat asks for it when it's created (account/sessions `create`).
-- Each computer keeps its own. Which one that is, is known here and nowhere else: a place names its computer, a Box is found wherever it is kept, and what is done to it goes there.

local sessions = require("@account/sessions")

local M = {}

export type Provider = "local" | "cubicle"
-- `away` and `asking` are never an engine's word: the Box is on another computer, which can't be asked now, or hasn't answered yet.
export type State = "creating" | "running" | "stopped" | "failed" | "away" | "asking"
export type Step = "runtime" | "template" | "machine" | "project" | "engine"
export type Box = {
	deviceId: string,
	provider: Provider?,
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
	-- Of another computer: whether this still stands. Where it doesn't, it is what the computer last said.
	reached: boolean?,
}

local NOTHING: Now = { known = false, ["local"] = {}, cubicle = {}, settings = {}, boxes = {} }
M.now = ui.shared("boxes", NOTHING)
-- The same of the person's other computers that keep Boxes, by computer.
M.elsewhere = ui.shared("boxes_elsewhere", {} :: { [string]: Now })
M.PROVIDERS = { "local", "cubicle" } :: { Provider }

-- A Box in a list of devices: the value stands for one that isn't made yet, `box:local` on this computer and `box:local@<computer>` on another.
local PLACE = "box:"
-- The provider of a place, and the other computer it is on; a provider's own name stands for its place here.
local function parts(place: string?): (Provider?, string?)
	if type(place) ~= "string" then
		return nil, nil
	end
	local said = if string.sub(place, 1, #PLACE) == PLACE then string.sub(place, #PLACE + 1) else place
	local at = string.find(said, "@", 1, true)
	local provider, on = if at then string.sub(said, 1, at - 1) else said, if at then string.sub(said, at + 1) else nil
	if provider ~= "local" and provider ~= "cubicle" then
		return nil, nil
	end
	return provider :: Provider, if on ~= "" and on ~= sessions.here:get() then on else nil
end
function M.place(provider: Provider, computer: string?): string
	return PLACE .. provider .. (if computer and computer ~= sessions.here:get() then `@{computer}` else "")
end
function M.provider_at(place: string?): Provider?
	if type(place) ~= "string" or string.sub(place, 1, #PLACE) ~= PLACE then
		return nil
	end
	return (parts(place))
end
-- The other computer a place is on; nothing for a place on this one.
function M.other_at(place: string?): string?
	local _, on = parts(place)
	return on
end
-- The computer a place is on, this one included.
function M.computer_at(place: string?): string?
	return if M.provider_at(place) then M.other_at(place) or sessions.here:get() else nil
end

local function row(computer: string?): sessions.Device?
	if computer then
		for _, d in sessions.devices:get() do
			if d.id == computer then
				return d
			end
		end
	end
	return nil
end

function M.computer_name(computer: string?): string
	local d = row(computer)
	return if d then d.name else ui.t("boxes.name.computer"):get()
end

-- What a computer says of its Boxes: this one where none is named.
function M.now_on(computer: string?): Now
	if computer == nil or computer == sessions.here:get() then
		return M.now:get()
	end
	return M.elsewhere:get()[computer] or NOTHING
end

-- The other computers that keep Boxes, whether or not they can be asked now.
function M.others(): { sessions.Device }
	local out: { sessions.Device } = {}
	for _, d in sessions.computers(sessions.devices:get(), true) do
		if not d.here and (d.boxes == true or d.boxes_outdated == true) then
			table.insert(out, d)
		end
	end
	return out
end

type Reach = "yes" | "asking" | "offline" | "silent"
local function reach(d: sessions.Device?, said: Now?): Reach
	if not d or d.online ~= true then
		return "offline"
	elseif not said or not said.known then
		return "asking"
	end
	return if said.reached == false then "silent" else "yes"
end

-- What an online computer says whose Wavex keeps Boxes but can't be asked for one from here; nothing for any other.
function M.outdated(computer: string?): string?
	local d = row(computer)
	if not d or d.here or d.online ~= true or d.boxes_outdated ~= true then
		return nil
	end
	return ui.t("boxes.reason.outdated_on", { device = d.name }):get()
end

-- Why a computer can't be asked about its Boxes now, in a few words; nothing when it can, or may be about to answer.
function M.unreached(computer: string?): string?
	if computer == nil or computer == sessions.here:get() then
		return nil
	end
	local how = reach(row(computer), M.elsewhere:get()[computer])
	if how == "offline" or how == "silent" then
		return ui.t(`boxes.reach.{how}`, { device = M.computer_name(computer) }):get()
	end
	return nil
end

-- The only two names the interface has for it, with its computer where that is another one.
function M.name(provider: string?, computer: string?): string
	local name = ui.t(if provider == "cubicle" then "boxes.name.cubicle" else "boxes.name.box"):get()
	if computer == nil or computer == sessions.here:get() or row(computer) == nil then
		return name
	end
	return ui.t("boxes.name.on", { name = name, device = M.computer_name(computer) }):get()
end

function M.is_box(device: string?): boolean
	return device ~= nil and string.sub(device, 1, 4) == "sbx-"
end

-- Every Box there is, and the other computer that keeps it. A Box is kept where its chat's project is: that tells of one whose computer can't be asked.
type Kept = { box: Box, on: string? }
local kept = ui.computed(function(): { of_device: { [string]: Kept }, of_chat: { [string]: Kept } }
	local of_device: { [string]: Kept }, of_chat: { [string]: Kept } = {}, {}
	local function put(box: Box, on: string?)
		if of_device[box.deviceId] then
			return
		end
		local k = { box = box, on = on }
		of_device[box.deviceId] = k
		if box.chatId and not of_chat[box.chatId] then
			of_chat[box.chatId] = k
		end
	end
	for _, b in M.now:get().boxes do
		put(b, nil)
	end
	local now, elsewhere = sessions.now:get(), M.elsewhere:get()
	local rows: { [string]: sessions.Device } = {}
	for _, d in now.devices do
		rows[d.id] = d
	end
	-- One that answers itself runs, whatever its computer last said of it.
	local function stands(b: Box, how: Reach): Box
		if how == "yes" then
			return b
		end
		local d = rows[b.deviceId]
		local out = table.clone(b)
		out.step = nil
		out.error = if b.state == "running" then b.error else nil
		out.state = if d and d.online == true then "running" elseif how == "asking" then "asking" else "away"
		return out
	end
	for computer, said in elsewhere do
		if computer ~= now.here then
			local how = reach(rows[computer], said)
			for _, b in said.boxes do
				put(stands(b, how), computer)
			end
		end
	end
	local on_computer: { [string]: string } = {}
	for _, p in now.projects do
		on_computer[p.id] = p.device
	end
	for _, list in { now.chats, now.archived or {} } do
		for _, c in list do
			local on = if c.project and M.is_box(c.device) and not c.agent_id then on_computer[c.project] else nil
			if on and on ~= now.here and rows[on] and not of_device[c.device] then
				local how = reach(rows[on], elsewhere[on])
				if how ~= "yes" then
					put(stands({ deviceId = c.device, chatId = c.id, state = "away" }, how), on)
				end
			end
		end
	end
	return { of_device = of_device, of_chat = of_chat }
end)

function M.on_device(device: string?): Box?
	local k = if M.is_box(device) then kept:get().of_device[device :: string] else nil
	return if k then k.box else nil
end

-- The Box made for this chat: deleting the chat deletes it. A side chat in the same Box isn't its owner.
function M.of_chat(chat: string?): Box?
	local k = if chat then kept:get().of_chat[chat] else nil
	return if k then k.box else nil
end

-- The other computer that keeps a Box; nothing for this one's, or where nobody knows.
function M.keeper(device: string?): string?
	local k = if device then kept:get().of_device[device] else nil
	return if k then k.on else nil
end

-- What a device that is a Box is called: by its provider, and its computer where that is another one. An agent's is its own and never among others.
function M.device_name(device: string?): string
	local k = if device then kept:get().of_device[device] else nil
	if not k then
		return M.name(nil)
	end
	return M.name(k.box.provider, if k.box.agentId and not k.box.chatId then nil else k.on)
end

-- The place whose Boxes go by this name. Where two computers are called the same it is the one the project is on.
function M.place_named(name: string, project: string?): string?
	local computers: { string | false } = { false }
	for _, d in M.others() do
		local first = false
		for _, p in sessions.projects:get() do
			first = first or (p.id == project and p.device == d.id)
		end
		table.insert(computers, if first then 2 else #computers + 1, d.id)
	end
	for _, on in computers do
		for _, provider in M.PROVIDERS do
			if name == M.name(provider, on or nil) then
				return M.place(provider, on or nil)
			end
		end
	end
	return nil
end

-- Where a new Box goes beside this one: the same kind, on the same computer. Nothing for an agent's, which is made for it alone.
function M.place_beside(device: string?): string?
	local k = if device then kept:get().of_device[device] else nil
	if not k or (k.box.agentId and not k.box.chatId) then
		return nil
	end
	return M.place(k.box.provider or "local", k.on)
end

-- A device's name as the interface shows it: a Box is never called by the name its machine gave itself.
function M.called(device: { id: string, name: string }): string
	return if M.is_box(device.id) then M.device_name(device.id) else device.name
end

-- The computer that answers for a device about agents, models and logins: for a Box the one that keeps it or would make it, for the Box gets them from there.
function M.home(device: string?): string?
	if M.provider_at(device) then
		return M.computer_at(device)
	elseif M.on_device(device) then
		return M.keeper(device) or sessions.here:get()
	end
	return device
end

-- What follows takes a place, or a provider for the place it has on this computer.

local function offers(provider: Provider, now: Now): boolean
	return if provider == "cubicle" then now.cubicle.connected == true else now["local"].available == true
end

function M.usable(place: string?): boolean
	local provider, on = parts(place)
	local now = M.now_on(on)
	if not provider or not now.known or (on and (reach(row(on), now) ~= "yes" or M.outdated(on) ~= nil)) then
		return false
	end
	return offers(provider, now)
end

-- Whether what keeps a Box from being made there is put right in Settings, Boxes.
function M.fixable(place: string?): boolean
	local provider, on = parts(place)
	local now = M.now_on(on)
	return provider ~= nil and now.known and (on == nil or (reach(row(on), now) == "yes" and M.outdated(on) == nil)) and not offers(provider, now)
end

-- Why no Box can be made there, in words; nothing when one can. `beside_name` leaves the computer out of what it said itself, for a line under its name.
function M.reason(place: string?, beside_name: boolean?): string?
	local provider, on = parts(place)
	if not provider or M.usable(place) then
		return nil
	end
	local now = M.now_on(on)
	local said: string? = if not now.known then nil elseif provider == "cubicle" then now.cubicle.reason else now["local"].reason
	if not on then
		if not now.known then
			return ui.t(if now.outdated then "boxes.failure.outdated" else "boxes.reason.unknown"):get()
		elseif said and said ~= "" then
			return said
		end
		return ui.t(if provider == "cubicle" then "boxes.reason.cubicle" else "boxes.reason.local"):get()
	end
	local args = { device = M.computer_name(on) }
	local d, how = row(on), reach(row(on), now)
	if how ~= "offline" and (now.outdated or (d and d.boxes ~= true)) then
		return ui.t("boxes.reason.outdated_on", args):get()
	elseif how == "offline" or how == "silent" then
		return ui.t(`boxes.reach.{how}`, args):get()
	elseif how == "asking" then
		return ui.t("boxes.reason.unknown_on", args):get()
	elseif said and said ~= "" then
		return if beside_name then said else ui.t("boxes.reason.said_on", { device = args.device, reason = said }):get()
	end
	return ui.t(if provider == "cubicle" then "boxes.reason.cubicle_on" else "boxes.reason.local_on", args):get()
end

-- Whether a Box there starts without the person's logins, so an agent can't answer in it until they sign in there.
function M.without_logins(place: string?): boolean
	local provider, on = parts(place)
	return provider == "cubicle" and M.usable(place) and M.now_on(on).settings.carryLoginsToCubicle ~= true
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
	local all, every_one = kept:peek().of_device, true
	for _, now in M.elsewhere:peek() do
		every_one = every_one and now.known
	end
	local next = {}
	for id, words in put_away:peek() do
		-- One nobody tells of is gone, once everybody has been heard.
		next[id] = if all[id] or not every_one then words else nil
	end
	next[device] = if all[device] then all[device].box.error else nil
	put_away:set(next)
end

-- Whether the next Box there is the first one, which takes minutes and not seconds.
function M.first(place: string?): boolean
	local provider, on = parts(place)
	local now = M.now_on(on)
	return provider ~= "cubicle" and now.known and now["local"].prepared ~= true
end

-- `name` is what it's called, `keeper` the name of the computer that keeps it where that is another one, and `unreached` why that one can't be asked.
export type Shown = {
	state: string,
	step: string?,
	error: string?,
	notice: string?,
	provider: string?,
	first: boolean,
	name: string,
	keeper: string?,
	unreached: string?,
}

-- A session's Box as its chat shows it. From the moment the chat is sent to the moment the engine has written the Box down it is being made.
function M.shown(session: any): Shown?
	if not session then
		return nil
	end
	local b = M.on_device(session.device) or M.of_chat(session.id)
	if b then
		local on = M.keeper(b.deviceId)
		return {
			state = b.state,
			step = b.step,
			error = b.error,
			notice = M.notice(b),
			provider = b.provider,
			first = M.first(M.place(b.provider or "local", on)),
			name = M.device_name(b.deviceId),
			keeper = if on then M.computer_name(on) else nil,
			unreached = M.unreached(on),
		}
	end
	if session.box and not M.is_box(session.device) then
		-- Made where its project is.
		local on: string? = nil
		for _, p in sessions.projects:get() do
			if p.id == session.project and p.device ~= sessions.here:get() then
				on = p.device
			end
		end
		return {
			state = "creating",
			provider = session.box,
			first = M.first(M.place(session.box, on)),
			name = M.name(session.box, on),
			keeper = if on then M.computer_name(on) else nil,
		}
	end
	return nil
end

-- What went wrong, as the host said it: a sentence, or a word this page has one for. `computer` is the other one that was asked.
function M.failure(error: any, computer: string?): string
	local said: any = if type(error) == "string" then error elseif type(error) == "table" or type(error) == "userdata" then error.message else nil
	if type(said) == "string" and string.find(said, " ", 1, true) then
		return said
	end
	local there = computer ~= nil and computer ~= sessions.here:get()
	if said == "outdated_there" or (there and said == "outdated") then
		return ui.t("boxes.failure.outdated_there", { device = M.computer_name(computer) }):get()
	elseif there and said == "offline" then
		return M.unreached(computer) or ui.t("boxes.reach.silent", { device = M.computer_name(computer) }):get()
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
		local why = M.failure(error, M.keeper(device))
		set_doing(device, if failed then nil else { action = action, failure = why })
		if failed then
			failed(why)
		end
	end)
end

function M.act(device: string, action: Action, done: (() -> ())?, failed: ((why: string) -> ())?)
	if not busy(device) then
		follow(device, action, M.ask_action({ device = device, action = action, on = M.keeper(device) }), done, failed)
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
	local doing, k = M.doing:peek()[device], kept:peek().of_device[device]
	local box = if k then k.box else nil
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

-- Its branch goes into the project on the computer that keeps it.
function M.copy(chat: string): any
	local k = kept:peek().of_chat[chat]
	return M.ask_copy({ chat = chat, on = if k then k.on else nil })
end

function M.ask_copy(args: { [string]: any }): any
	return ui.call("boxes.copy", args)
end

-- `on` is the other computer these are for.

function M.prepare(on: string?): any
	return ui.call("boxes.prepare", { on = on })
end

function M.set_settings(settings: Settings, on: string?): any
	local args: any = table.clone(settings)
	args.on = on
	return ui.call("boxes.set_settings", args)
end

function M.set_token(token: string, on: string?): any
	return ui.call("boxes.set_token", { token = token, on = on })
end

function M.remove_token(on: string?): any
	return ui.call("boxes.remove_token", { on = on })
end

-- The other computer Settings, Boxes shows; nothing for this one.
M.looking_at = ui.state("boxes_looking_at", nil :: string?)
function M.look_at(computer: string?)
	M.looking_at:set(if computer ~= sessions.here:peek() then computer else nil)
end

return M
