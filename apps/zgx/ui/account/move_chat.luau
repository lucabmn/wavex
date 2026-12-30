--!strict
-- Moving a chat to another of the person's devices (target/polish/VERTRAG-UMZUG.md, src/move_chat.rs).
-- A plan says what a move would do; the move itself is watched while it runs, per chat. The chat keeps its id, title, project and history; the device it leaves keeps its files; a failure or cancel leaves it where it was.
-- A device whose Wavex doesn't move chats (`chat_move` unset) is offered with its reason, and a host without the actions shows nothing of them.

local M = {}

export type Skipped = { path: string, why: "tooLarge" | "ignored" | "secret" }
-- What stands in the way, and where: detachedHead, gitOperation, unmerged, submodule, noCommonCommit, tooLarge, unsupportedFile, sourceChanged, noSpace, cloneFailed or other.
export type Reason = { code: string, path: string? }
export type Plan = {
	chat: string,
	from: string?,
	to: string,
	busy: boolean,
	folder: { state: "same" | "found" | "clone" | "none", path: string?, repo: string? },
	changes: { branch: string?, ahead: number, files: number, bytes: number, untracked: number, skipped: { Skipped } },
	agent: { state: "ready" | "missing" | "signedOut" | "modelMissing", label: string? },
	blockers: { string },
	warnings: { string },
	reasons: { Reason }?,
}
-- Bytes as counted; times in milliseconds.
export type Move = {
	chat: string,
	to: string,
	state: "preparing" | "sending" | "applying" | "done" | "failed" | "cancelled",
	sent: number,
	total: number,
	error: string?,
	detail: string?,
	reasons: { Reason }?,
	started_at: number?,
}

-- The ways out to the host, one place each for the fixtures to stand in for.
function M.call(action: string, params: { [string]: any }): any
	local ok, answer = pcall(ui.call, action, params)
	return if ok then answer else nil
end

function M.tell(action: string, params: { [string]: any })
	pcall(ui.invoke, action, params)
end

local shared = ui.shared("chat_moves", nil :: any)

function M.read(): { [string]: Move }
	local all = shared:get()
	return if type(all) == "table" then all else {}
end

-- The person's devices, for the fixtures to stand in for.
function M.devices(): { any }
	local ok, sessions = pcall(require, "@account/sessions")
	if not ok then
		return {}
	end
	local now = (sessions :: any).now:get()
	return if now and now.devices then now.devices else {}
end

-- The device for the host: nil for this one.
local function device_param(device: string?): string?
	if not device or device == "" then
		return nil
	end
	for _, d in M.devices() do
		if d.id == device and d.here then
			return nil
		end
	end
	return device
end

-- Where a chat can go, each with why it can't where it can't: the person's computers and their cloud, not phones or an agent's sandbox, not where the chat is.
export type Place = { id: string, name: string, here: boolean, cloud: boolean, why: string? }
function M.places(from: string?): { Place }
	local out: { Place } = {}
	for _, d in M.devices() do
		local phone = d.platform == "ios" or d.platform == "android"
		-- A chat with no device named is on this one.
		local its = d.id == from or (from == nil or from == "") and d.here == true
		if not phone and not d.sandbox and not its then
			local why: string? = nil
			if d.online ~= true and not d.here then
				why = "offline"
			elseif d.chat_move ~= true then
				why = "oldWavex"
			end
			table.insert(out, { id = d.id, name = d.name, here = d.here == true, cloud = d.cloud == true, why = why })
		end
	end
	-- Those that can take it first, as the devices list them.
	table.sort(out, function(a: Place, b: Place): boolean
		return (a.why == nil) and (b.why ~= nil)
	end)
	return out
end

-- Whether the chat's own device moves chats at all.
function M.can_leave(from: string?): boolean
	for _, d in M.devices() do
		if d.id == from or (from == nil or from == "") and d.here then
			return d.chat_move == true
		end
	end
	return false
end

function M.name_of(device: string?): string?
	for _, d in M.devices() do
		if d.id == device then
			return d.name
		end
	end
	return nil
end

-- Asks the chat's device what moving it to `to` would do.
function M.plan(chat: string, to: string, device: string?): any
	return M.call("move.plan", { chat = chat, to = to, device = device_param(device) })
end

-- `confirm_turn_stop`: the person said the reply under way may stop first.
function M.start(chat: string, to: string, device: string?, folder: string?, take_changes: boolean?, confirm_turn_stop: boolean?): any
	return M.call("move.start", {
		chat = chat,
		to = to,
		device = device_param(device),
		folder = folder,
		take_changes = take_changes,
		confirm_turn_stop = if confirm_turn_stop then true else nil,
	})
end

function M.cancel(chat: string, device: string?): any
	return M.call("move.cancel", { chat = chat, device = device_param(device) })
end

-- The chat's move, while there is one.
function M.of(chat: string?): Move?
	if not chat or chat == "" then
		return nil
	end
	local m = M.read()[chat]
	return if type(m) == "table" then m else nil
end

-- Whether a move is under way: the chat isn't written to meanwhile.
function M.moving(chat: string?): boolean
	local m = M.of(chat)
	return m ~= nil and (m.state == "preparing" or m.state == "sending" or m.state == "applying")
end

-- Watches the chat's move for as long as the returned function isn't called.
function M.watch(chat: string, device: string?): () -> ()
	M.tell("move.watch", { chat = chat, device = device_param(device) })
	local released = false
	return function()
		if not released then
			released = true
			M.tell("move.unwatch", { chat = chat })
		end
	end
end

return M
