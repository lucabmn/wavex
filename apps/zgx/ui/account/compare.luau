--!strict
-- The same task on several models, side by side (target/polish/VERTRAG-ZIELE.md part B, src/compare.rs).
-- A comparison is one prompt sent to 2 to 4 models, each in a chat of its own that works in a copy of the project of its own; the person reads them side by side, may ask a reviewer for a verdict, and goes on with one.
-- A device whose Wavex doesn't compare (`compare` unset) shows nothing of this.

local M = {}

export type Entry = {
	chat: string,
	harness: string?,
	model: string?,
	reasoning: string?,
	state: "starting" | "working" | "needsYou" | "done" | "failed",
	error: string?,
	added: number,
	removed: number,
	files: number,
	minutes: number,
	usd: number?,
	summary: string?,
}
export type Reason = { chat: string, good: string?, bad: string? }
export type Verdict = { state: "running" | "done" | "failed", harness: string?, model: string?, best: string?, reasons: { Reason }, error: string? }
export type Comparison = {
	id: string,
	space: string?,
	title: string?,
	prompt: string?,
	base: string?,
	created_at: number?,
	state: "running" | "ready" | "picked",
	entries: { Entry },
	picked: string?,
	verdict: Verdict?,
	-- The device it runs on, as the list that brought it said.
	device: string?,
}
export type Pick = { harness: string, model: string, reasoning: string? }

M.FEWEST, M.MOST = 2, 4

-- The ways out to the host, one place each for the fixtures to stand in for.
function M.call(action: string, params: { [string]: any }): any
	local ok, answer = pcall(ui.call, action, params)
	return if ok then answer else nil
end

function M.tell(action: string, params: { [string]: any })
	pcall(ui.invoke, action, params)
end

local shared = ui.shared("comparisons", nil :: any)

function M.read(): { [string]: Comparison }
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

-- Whether a device's Wavex compares: nil names this one.
function M.can(device: string?): boolean
	for _, d in M.devices() do
		if d.id == device or (device == nil or device == "") and d.here then
			return d.compare == true
		end
	end
	return false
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

-- Comparisons the lists brought, by id: the sidebar's, before any is watched.
local known = ui.state("compare_known", {} :: { [string]: Comparison })

function M.of(id: string?): Comparison?
	if not id or id == "" then
		return nil
	end
	local c = M.read()[id] or known:get()[id]
	return if type(c) == "table" then c else nil
end

-- Every comparison known, newest first.
function M.all(): { Comparison }
	local by: { [string]: Comparison } = {}
	for id, c in known:get() do
		by[id] = c
	end
	for id, c in M.read() do
		local was = by[id]
		if type(c) == "table" then
			if was and was.device and not c.device then
				c = table.clone(c)
				c.device = was.device
			end
			by[id] = c
		end
	end
	local out: { Comparison } = {}
	for _, c in by do
		table.insert(out, c)
	end
	table.sort(out, function(a: Comparison, b: Comparison): boolean
		local x, y = a.created_at or 0, b.created_at or 0
		if x ~= y then
			return x > y
		end
		return a.id < b.id
	end)
	return out
end

-- The comparison a chat is an entry of, if any.
function M.member(chat: string?): Comparison?
	if not chat or chat == "" then
		return nil
	end
	for _, c in M.all() do
		for _, e in c.entries or {} do
			if e.chat == chat then
				return c
			end
		end
	end
	return nil
end

-- Asks each device that compares for its comparisons; what answers joins those known.
function M.refresh()
	-- What a device that no longer compares (or is gone) brought goes.
	local able: { [string]: boolean } = {}
	for _, d in M.devices() do
		able[d.id] = d.compare == true
	end
	local stale = false
	for _, c in known:peek() do
		stale = stale or not able[c.device or ""]
	end
	if stale then
		local all: { [string]: Comparison } = {}
		for id, c in known:peek() do
			if able[c.device or ""] then
				all[id] = c
			end
		end
		known:set(all)
	end
	for _, d in M.devices() do
		if d.compare == true and (d.here or d.online) then
			local answer = M.call("compare.list", { device = device_param(d.id) })
			if answer then
				answer:after(function(list: any)
					if type(list) ~= "table" then
						return
					end
					local all = table.clone(known:peek())
					for id, c in all do
						if c.device == d.id then
							all[id] = nil
						end
					end
					for _, c in list do
						if type(c) == "table" and type(c.id) == "string" then
							local mine = table.clone(c)
							mine.device = d.id
							all[c.id] = mine
						end
					end
					known:set(all)
				end, function() end)
			end
		end
	end
end

-- Sends one prompt to 2 to 4 models in the project, with the composer's access choice (each provider takes the nearest it allows, never a wider one).
function M.start(space: string, prompt: string, entries: { Pick }, device: string?, attachments: { string }?, access: string?): any
	return M.call("compare.start", { space = space, prompt = prompt, entries = entries, attachments = attachments, access = access, device = device_param(device) })
end

function M.diff(id: string, chat: string, device: string?): any
	return M.call("compare.diff", { id = id, chat = chat, device = device_param(device) })
end

function M.judge(id: string, harness: string, model: string, device: string?): any
	return M.call("compare.judge", { id = id, harness = harness, model = model, device = device_param(device) })
end

function M.pick(id: string, chat: string, others: "keep" | "archive", device: string?): any
	return M.call("compare.pick", { id = id, chat = chat, others = others, device = device_param(device) })
end

-- Watches a comparison for as long as the returned function isn't called.
function M.watch(id: string, device: string?): () -> ()
	M.tell("compare.watch", { id = id, device = device_param(device) })
	local released = false
	return function()
		if not released then
			released = true
			M.tell("compare.unwatch", { id = id })
		end
	end
end

return M
