--!strict
-- Editing a sent message, the chat going back to it (target/polish/VERTRAG-ZURUECK.md, src/rewind.rs).
-- A plan says what the edit would replace: the replies after it, the files that go back and those that stay, and what stands in the way.
-- The edit keeps the chat as it was as an archived chat ("<Title>, before the edit"), named in its answer; undo goes back to that until the person sends again.
-- A device whose Wavex doesn't say `chat_rewind` keeps "Edit as a new message", and a host without the actions shows nothing of this.

local M = {}

export type Changed = { path: string, kind: "restore" | "remove" | "recreate" }
export type Kept = { path: string, reason: "changedSince" | "otherChat" | "tooBig" | "notRecorded" }
export type Plan = {
	messages: number,
	turns: number,
	running: boolean,
	session: "exact" | "text",
	files: { state: "available" | "none" | "unavailable", changed: { Changed }, kept: { Kept } },
	children: number,
	commits: number,
	blockers: { string },
}
export type Done = { earlier: string?, restored: number, kept: number }
-- An undo's answer: where the edit's reply went, if it had one; how many files went back; the files it left as they are now, and why.
export type Undone = { taken_back: string?, restored: number?, kept: { Kept }? }

-- The chat an undo answer names, if any.
function M.taken_back(answer: any): string?
	local id = if type(answer) == "table" then answer.taken_back else nil
	return if type(id) == "string" and id ~= "" then id else nil
end
-- The files an undo left as they are now (changed since, another chat's, ...), each with why: none where it left none, or the host says nothing of them.
function M.undo_kept(answer: any): { Kept }
	local out: { Kept } = {}
	local list = if type(answer) == "table" then answer.kept else nil
	if type(list) ~= "table" then
		return out
	end
	for _, k in list do
		if type(k) == "table" and type(k.path) == "string" and k.path ~= "" then
			table.insert(out, { path = k.path, reason = if type(k.reason) == "string" then k.reason else "notRecorded" } :: any)
		end
	end
	return out
end
-- A file the edited message sends: one the chat's device has (`on_host`), or one of this computer, sent there first.
export type File = { kind: "image" | "file", name: string, path: string, on_host: boolean? }

-- The way out to the host, one place for the fixtures to stand in for: a promise (`:after(done, failed)`), or nil where the host has no such action.
function M.call(action: string, params: { [string]: any }): any
	local ok, answer = pcall(ui.call, action, params)
	return if ok then answer else nil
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

local function of(device: string?): any
	for _, d in M.devices() do
		if (device ~= nil and device ~= "" and d.id == device) or ((device == nil or device == "") and d.here) then
			return d
		end
	end
	return nil
end

-- The device for the host: nil for this one.
local function device_param(device: string?): string?
	local d = of(device)
	if not device or device == "" or (d and d.here) then
		return nil
	end
	return device
end

-- Whether the chat's device edits sent messages in place.
function M.can(device: string?): boolean
	local d = of(device)
	return d ~= nil and d.chat_rewind == true
end

function M.plan(chat: string, message: string, device: string?): any
	return M.call("rewind.plan", { chat = chat, message = message, device = device_param(device) })
end

-- `files`: "restore" or "keep". `attachments` nil keeps the message's own.
function M.start(chat: string, message: string, device: string?, text: string, files: string, attachments: { File }?): any
	return M.call("rewind.start", {
		chat = chat,
		message = message,
		device = device_param(device),
		text = text,
		files = files,
		attachments = attachments,
	})
end

-- Its answer: `true` (an older host), or `Undone`: `taken_back` where the edit had a reply by then, kept there as an archived chat, and `kept`, the files it left as they are now.
function M.undo(chat: string, earlier: string, device: string?): any
	return M.call("rewind.undo", { chat = chat, earlier = earlier, device = device_param(device) })
end

-- Whether the plan's files go back by default: where they can, and none would stay behind.
function M.restores_by_default(p: Plan): boolean
	return p.files.state == "available" and #p.files.changed > 0 and #p.files.kept == 0
end

return M
