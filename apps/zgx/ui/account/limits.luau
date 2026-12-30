--!strict
-- Accounts in order, and what happens at a plan limit (target/polish/VERTRAG-LIMITS.md, src/limits.rs).
--
-- Per device and agent (harness): the order its accounts are tried in, own and hub accounts together, the first preferred; and what a chat does when its account is at its limit: "ask", "switch" (go on with the next account that has room) or "wait" (for the reset).
-- Per chat: the limit its run ended on, while it has one: which account, when it resets, the next account, and whether the chat asks, waits or has switched.
-- A device whose engine doesn't know these says so by refusing: nothing of them is shown for it.

local M = {}

export type OnLimit = "ask" | "switch" | "wait"
export type Policy = { harness: string, order: { string }, on_limit: OnLimit }
-- `loading` until the first answer, then `ready`; `unsupported` when the device can't say (an older engine, or out of reach): its page shows nothing of this.
export type Entry = { status: string, policies: { [string]: Policy } }

export type Next = { account: string, label: string?, model: string? }
-- Times in milliseconds, as the engine gives them.
export type ChatLimit = {
	chat: string,
	harness: string?,
	account: string?,
	account_label: string?,
	resets_at: number?,
	next: Next?,
	state: "asking" | "waiting" | "switched",
	wait_until: number?,
	unsent: boolean?,
}

-- By device: "" this one, otherwise its id (as `agents.now.target`).
M.by_device = ui.state("limits_by_device", {} :: { [string]: Entry })

-- The ways out to the host, one place each for the fixtures to stand in for. A host without the action answers nothing: the asker takes that as unsupported.
function M.call(action: string, params: { [string]: any }): any
	local ok, answer = pcall(ui.call, action, params)
	return if ok then answer else nil
end

function M.tell(action: string, params: { [string]: any })
	pcall(ui.invoke, action, params)
end

local shared = ui.shared("chat_limits", nil :: any)

-- Every chat's limit the host watches, by chat id.
function M.read(): { [string]: ChatLimit }
	local all = shared:get()
	return if type(all) == "table" then all else {}
end

local function key_of(device: string?): string
	return device or ""
end

-- The device for the host: nil for this one; the cloud by its own id where it is known.
local function device_param(device: string?): string?
	local d = key_of(device)
	if d == "" then
		return nil
	elseif d == "cloud" then
		local ok, id = pcall(function(): string?
			return require("@account/cloud").device()
		end)
		return if ok and type(id) == "string" and id ~= "" then id else d
	end
	return d
end

local function put(device: string, entry: Entry)
	local all = table.clone(M.by_device:peek())
	all[device] = entry
	M.by_device:set(all)
end

local function policy_of(p: any): Policy?
	if type(p) ~= "table" or type(p.harness) ~= "string" or p.harness == "" then
		return nil
	end
	local order: { string } = {}
	for _, id in (if type(p.order) == "table" then p.order else {}) do
		if type(id) == "string" and id ~= "" then
			table.insert(order, id)
		end
	end
	local on = p.on_limit
	return {
		harness = p.harness,
		order = order,
		on_limit = if on == "switch" or on == "wait" then on else "ask",
	}
end

-- Asks the device for its policies once (again with `force`).
function M.load(device: string?, force: boolean?)
	local d = key_of(device)
	local had = M.by_device:peek()[d]
	if had and not force and had.status ~= "unsupported" then
		return
	end
	if not had then
		put(d, { status = "loading", policies = {} })
	end
	local answer = M.call("limits.policies", { device = device_param(d) })
	if not answer then
		put(d, { status = "unsupported", policies = {} })
		return
	end
	answer:after(function(data: any)
		local policies: { [string]: Policy } = {}
		for _, p in (if type(data) == "table" and type(data.policies) == "table" then data.policies else {}) do
			local one = policy_of(p)
			if one then
				policies[one.harness] = one
			end
		end
		put(d, { status = "ready", policies = policies })
	end, function()
		-- Not known there, or not reachable now: shown as nothing rather than as a fault.
		local before = M.by_device:peek()[d]
		if not before or before.status ~= "ready" then
			put(d, { status = "unsupported", policies = {} })
		end
	end)
end

-- Whether the device takes an order and a choice for limits.
function M.supported(device: string?): boolean
	local e = M.by_device:get()[key_of(device)]
	return e ~= nil and e.status == "ready"
end

-- The agent's policy on the device; the default where it set none.
function M.policy(device: string?, harness: string): Policy
	local e = M.by_device:get()[key_of(device)]
	local p = if e then e.policies[harness] else nil
	return p or { harness = harness, order = {}, on_limit = "ask" }
end

-- Accounts in the order: those it lists first, as listed; the rest after, as they came.
function M.sorted<T>(accounts: { T }, order: { string }, id: (T) -> string?): { T }
	local rank: { [string]: number } = {}
	for i, a in order do
		rank[a] = i
	end
	local out = table.clone(accounts)
	local was: { [T]: number } = {}
	for i, a in accounts do
		was[a] = i
	end
	table.sort(out, function(a: T, b: T): boolean
		local ra, rb = rank[id(a) or ""], rank[id(b) or ""]
		if ra and rb then
			return ra < rb
		elseif ra or rb then
			return ra ~= nil
		end
		return was[a] < was[b]
	end)
	return out
end

-- The ids in their new order after one moves from `from` to `to` (positions from 1).
function M.moved(ids: { string }, from: number, to: number): { string }
	local out = table.clone(ids)
	if from < 1 or from > #out or to < 1 or to > #out or from == to then
		return out
	end
	local id = table.remove(out, from) :: string
	table.insert(out, to, id)
	return out
end

-- Changes the agent's order or choice at once and tells the device; a refusal puts it back. `done(ok, reason)` hears how it went.
function M.set(device: string?, harness: string, change: { order: { string }?, on_limit: OnLimit? }, done: ((ok: boolean, reason: string?) -> ())?)
	local d = key_of(device)
	local entry = M.by_device:peek()[d]
	if not entry or entry.status ~= "ready" then
		if done then
			done(false, "unsupported")
		end
		return
	end
	local before = entry.policies[harness]
	local now = table.clone(before or { harness = harness, order = {}, on_limit = "ask" }) :: Policy
	if change.order then
		now.order = change.order
	end
	if change.on_limit then
		now.on_limit = change.on_limit
	end
	local function keep(p: Policy?)
		local e = M.by_device:peek()[d]
		if not e then
			return
		end
		local policies = table.clone(e.policies)
		policies[harness] = p :: any
		put(d, { status = e.status, policies = policies })
	end
	keep(now)
	local answer = M.call("limits.set", { device = device_param(d), harness = harness, order = change.order, on_limit = change.on_limit })
	local function refused(reason: any)
		keep(before)
		if done then
			done(false, if type(reason) == "table" then reason.message else reason)
		end
	end
	if not answer then
		refused("unsupported")
		return
	end
	answer:after(function(data: any)
		keep(policy_of(data) or now)
		if done then
			done(true, nil)
		end
	end, refused)
end

-- Chats ----------------------------------------------------------------------

-- The chat's limit, while it has one.
function M.of(chat: string?): ChatLimit?
	if not chat or chat == "" then
		return nil
	end
	local l = M.read()[chat]
	return if type(l) == "table" then l else nil
end

-- Watches the chat's limit for as long as the returned function isn't called; `device` is the chat's, nil for this one.
function M.watch(chat: string, device: string?): () -> ()
	M.tell("limits.watch", { chat = chat, device = device_param(device) })
	local released = false
	return function()
		if not released then
			released = true
			M.tell("limits.unwatch", { chat = chat })
		end
	end
end

-- Answers the chat's limit: "switch" to `account`, "wait" for the reset, or "cancel" the waiting.
function M.resolve(chat: string, action: "switch" | "wait" | "cancel", account: string?, device: string?): any
	return M.call("limits.resolve", { chat = chat, action = action, account = account, device = device_param(device) })
end

return M
