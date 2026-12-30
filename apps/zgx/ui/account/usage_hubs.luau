-- Usage hubs: CLIProxyAPI hubs a person already runs, connected by URL and management key, whose accounts' plan limits the Usage page shows (as T3 Code does). Wavex starts no hub and signs nothing in at one.
-- A hub can also run Claude Code and Codex chats (`use_for_chats`): the engine then lists it as an account of each, `hub-{harness}-{hub id}`, whose models come from the hub.
-- Hubs belong to a device. What each device's hubs said last stays here, so the Usage page and Settings show it at once and ask again behind it.
-- The host actions are `usage_hubs.*` (target/wavex-tools/hubs/CONTRACT.md). The management and client keys go out with `add` and `update` and never come back.

local M = {}

export type Window = { label: string, used: number, resets: number? }
export type Reset = { id: string, title: string, scope: string?, expires: number? }
export type Account = {
	id: string,
	hub: string,
	email: string,
	plan: string,
	provider: string,
	harness: string?,
	disabled: boolean,
	unsupported: boolean,
	windows: { Window },
	fetched: number?,
	error: string?,
	banked: number,
	resets: { Reset },
	models: { string },
}
export type Hub = {
	id: string,
	name: string,
	url: string,
	api: string?,
	use_for_chats: boolean,
	-- Why chats don't run through it now, though they are meant to (a code such as `no_client_key`, or the engine's words).
	chat_error: string?,
	-- The agents whose chats it can run.
	chat_harnesses: { string },
	-- The device it runs on when that's another of the person's: its address is that device's, and Wavex goes there for it.
	via: string?,
	state: string,
	error: string?,
	fetched: number?,
	accounts: { Account },
}
-- One device's hubs: `loading` until its first answer, then `ready`; `failed` when it couldn't be asked (the hubs it said before stay).
export type Entry = { status: string, hubs: { Hub }, error: string? }

-- By device: "" this one, "cloud" the cloud's, otherwise a device's id (as `model.device` on the Usage page).
M.by_device = ui.state("usage_hubs_by_device", {} :: { [string]: Entry })

-- The way out to the host, one place for the fixtures to stand in for. A host without the action answers nothing, and the asker takes that as a failed ask.
function M.call(action: string, params: { [string]: any }): any
	local ok, answer = pcall(ui.call, action, params)
	return if ok then answer else nil
end

local function key_of(device: string?): string
	return device or ""
end

-- The device for the host: nil for this one; the cloud by its own id where it is known (as the Usage page asks its report).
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

local function text(v: any): string
	return if type(v) == "string" then v elseif type(v) == "number" then tostring(v) else ""
end

-- A time, in seconds since 1970: the host's times come in seconds, an engine's in milliseconds.
local function seconds(v: any): number?
	local n = tonumber(v)
	if not n or n <= 0 then
		return nil
	end
	return if n > 1e11 then math.floor(n / 1000) else n
end

local function windows_of(a: any): { Window }
	local out: { Window } = {}
	if type(a.windows) == "table" then
		for _, w in a.windows do
			if type(w) == "table" then
				table.insert(out, { label = text(w.label), used = math.clamp(tonumber(w.used) or 0, 0, 1), resets = seconds(w.resets) })
			end
		end
	end
	return out
end

local function resets_of(a: any): { Reset }
	local out: { Reset } = {}
	if type(a.resets) == "table" then
		for _, r in a.resets do
			if type(r) == "table" and r.id then
				table.insert(out, { id = text(r.id), title = text(r.title), scope = r.scope, expires = seconds(r.expires) })
			end
		end
	end
	return out
end

local function models_of(a: any): { string }
	local out: { string } = {}
	if type(a.models) == "table" then
		for _, m in a.models do
			local name = if type(m) == "table" then text(m.id or m.name) else text(m)
			if name ~= "" then
				table.insert(out, name)
			end
		end
	end
	return out
end

local function account_of(hub: string, a: any): Account
	local resets = resets_of(a)
	local err = a.error
	return {
		id = text(a.id),
		hub = hub,
		email = text(a.email),
		plan = text(a.plan),
		provider = string.lower(text(a.provider)),
		harness = if type(a.harness) == "string" and a.harness ~= "" then a.harness else nil,
		disabled = a.disabled == true,
		unsupported = a.unsupported == true,
		windows = windows_of(a),
		fetched = seconds(a.fetched),
		error = if type(err) == "string" and err ~= "" then err else nil,
		banked = math.max(tonumber(a.banked) or 0, #resets),
		resets = resets,
		models = models_of(a),
	}
end

-- A hub as the host sends it, made safe to read: every field there, of its kind.
function M.hub_of(h: any): Hub?
	if type(h) ~= "table" or h.id == nil then
		return nil
	end
	local id = text(h.id)
	local accounts: { Account } = {}
	for _, a in (if type(h.accounts) == "table" then h.accounts else {}) do
		if type(a) == "table" then
			table.insert(accounts, account_of(id, a))
		end
	end
	local state = text(h.state)
	local err = h.error
	local harnesses: { string } = {}
	for _, x in (if type(h.chat_harnesses) == "table" then h.chat_harnesses else {}) :: { any } do
		if type(x) == "string" and x ~= "" then
			table.insert(harnesses, x)
		end
	end
	return {
		id = id,
		name = text(h.name),
		url = text(h.url),
		api = if type(h.api) == "string" then h.api else nil,
		use_for_chats = h.use_for_chats == true,
		chat_error = if type(h.chat_error) == "string" and h.chat_error ~= "" then h.chat_error else nil,
		chat_harnesses = harnesses,
		via = if type(h.via) == "string" and h.via ~= "" then h.via else nil,
		state = if state == "" then "ok" else state,
		error = if type(err) == "string" and err ~= "" then err else nil,
		fetched = seconds(h.fetched),
		accounts = accounts,
	}
end

local function hubs_of(v: any): { Hub }
	local out: { Hub } = {}
	local list = if type(v) == "table" then (v.hubs or v) else {}
	if type(list) ~= "table" then
		return out
	end
	for _, h in list do
		local hub = M.hub_of(h)
		if hub then
			table.insert(out, hub)
		end
	end
	return out
end

local function equal(a: any, b: any): boolean
	if a == b then
		return true
	end
	if type(a) ~= "table" or type(b) ~= "table" then
		return false
	end
	for k, v in a do
		if not equal(v, b[k]) then
			return false
		end
	end
	for k in b do
		if a[k] == nil then
			return false
		end
	end
	return true
end

-- Writes one device's entry, and only when it says something new: the pages built from it stay as they are otherwise.
local function put(device: string, entry: Entry)
	local all = M.by_device:peek()
	if equal(all[device], entry) then
		return
	end
	local next = table.clone(all)
	next[device] = entry
	M.by_device:set(next)
end

-- One device's hubs as last said; nil before anything was asked there.
function M.entry(device: string?): Entry?
	return M.by_device:get()[key_of(device)]
end

function M.hubs(device: string?): { Hub }
	local e = M.entry(device)
	return if e then e.hubs else {}
end

-- A short word out of a failed call: its code (`unreachable`, `unauthorized`, `not_a_hub`) or its message.
function M.reason(err: any): string
	local word = if type(err) == "string" then err elseif type(err) == "table" or type(err) == "userdata" then (err :: any).message else nil
	return if type(word) == "string" and word ~= "" then word else "failed"
end

-- The reasons Wavex has its own words for; any other is the engine's, said as it is.
local KNOWN: { [string]: boolean } = {
	unreachable = true,
	unauthorized = true,
	not_a_hub = true,
	offline = true,
	timeout = true,
	no_client_key = true,
	client_key_refused = true,
	no_models = true,
	unsupported = true,
}

-- What a reason means, in words a person can act on. `via`: the name of the device the hub runs on, when that's another one.
function M.words(reason: string?, url: string?, via: string?): string
	if reason == nil or reason == "" or reason == "failed" then
		return ui.t("usage_hubs.error.failed"):get()
	elseif reason == "unreachable" and via then
		return ui.t("usage_hubs.error.unreachable_via", { device = via }):get()
	elseif reason == "offline" and via then
		return ui.t("usage_hubs.error.offline_via", { device = via }):get()
	elseif KNOWN[reason] then
		return ui.t(`usage_hubs.error.{reason}`):get()
	end
	local _ = url
	return reason
end

-- What a person does about a reason: change the management key (`key`), give a client key (`client_key`), or try again (`retry`).
function M.fix(reason: string?): string
	if reason == "unauthorized" then
		return "key"
	elseif reason == "no_client_key" or reason == "client_key_refused" then
		return "client_key"
	end
	return "retry"
end

-- A management key copied out of the hub's config: the hub keeps only a bcrypt hash of it there, and the hash is no key.
function M.is_hash(key: string): boolean
	return string.match(key, "^%s*%$2[abxy]?%$%d%d%$") ~= nil
end

-- Asks seen through, by device: a later answer wins, an earlier one that comes after it is dropped; a quiet ask while one is out is not sent again.
local asked: { [string]: number } = {}
local out: { [string]: boolean } = {}
local count = 0

-- Asks a device's hubs. `force` has the engine read the hubs again now (it allows that every 30 s per hub); otherwise it answers what it read last.
function M.list(device: string?, force: boolean?)
	local d = key_of(device)
	if out[d] and not force then
		return
	end
	count += 1
	local mine = count
	asked[d] = mine
	out[d] = true
	local before = M.by_device:peek()[d]
	if not before then
		put(d, { status = "loading", hubs = {} })
	end
	local answer = M.call("usage_hubs.list", { device = device_param(d), force = force == true })
	if type(answer) ~= "table" and type(answer) ~= "userdata" then
		out[d] = false
		return
	end
	answer:after(function(v: any)
		if asked[d] ~= mine then
			return
		end
		out[d] = false
		put(d, { status = "ready", hubs = hubs_of(v) })
	end, function(err: any)
		if asked[d] ~= mine then
			return
		end
		out[d] = false
		local was = M.by_device:peek()[d]
		put(d, { status = "failed", hubs = if was then was.hubs else {}, error = M.reason(err) })
	end)
end

-- Puts a hub the host answered with in its device's list: in its place when there, at the end when new.
local function keep(device: string, v: any): Hub?
	local hub = M.hub_of(v)
	if not hub then
		return nil
	end
	local was = M.by_device:peek()[device]
	local hubs = if was then table.clone(was.hubs) else {}
	local found = false
	for i, h in hubs do
		if h.id == hub.id then
			hubs[i] = hub
			found = true
		end
	end
	if not found then
		table.insert(hubs, hub)
	end
	put(device, { status = if was and was.status ~= "loading" then was.status else "ready", hubs = hubs, error = if was then was.error else nil })
	return hub
end

-- Answers `:after(ok, failed)` like a host call, with what the host said already kept: `ok` gets the hub, `failed` the reason.
local function settle(answer: any, then_do: (any) -> any): any
	return {
		after = function(_, ok: ((any) -> ())?, bad: ((string) -> ())?)
			if type(answer) ~= "table" and type(answer) ~= "userdata" then
				if bad then
					bad("failed")
				end
				return
			end
			answer:after(function(v: any)
				local kept = then_do(v)
				if ok then
					ok(kept)
				end
			end, function(err: any)
				if bad then
					bad(M.reason(err))
				end
			end)
		end,
	}
end

-- A hub's chat accounts come and go with it: the device's accounts are asked again after every change, for Settings and the model picker alike.
function M.accounts_changed(device: string)
	pcall(function()
		local agents = require("@account/agents")
		agents.load()
		agents.refresh_device(device)
	end)
end

-- What a hub's chats are set to in a change. `client_key` nil keeps the key the engine has (or has it read the key from the hub when chats turn on); "" has it read the key from the hub again.
export type Chats = { on: boolean, client_key: string? }

-- Connects a hub. The host reads it once first and keeps it only when its limits read; a hub whose chats can't run yet is kept, and says why in `chat_error`.
-- `via`: another of the person's devices the hub runs on, whose address `url` is.
function M.add(device: string?, name: string, url: string, key: string, chats: Chats?, via: string?): any
	local d = key_of(device)
	return settle(M.call("usage_hubs.add", {
		name = if name ~= "" then name else nil,
		url = url,
		key = key,
		use_for_chats = if chats then chats.on else nil,
		client_key = if chats and chats.on then chats.client_key else nil,
		via = if via and via ~= "" then via else nil,
		device = device_param(d),
	}), function(v: any)
		M.accounts_changed(d)
		return keep(d, v)
	end)
end

-- Changes a hub; an empty key keeps the one it has.
function M.update(device: string?, id: string, name: string, url: string, key: string?, chats: Chats?): any
	local d = key_of(device)
	return settle(M.call("usage_hubs.update", {
		id = id,
		name = name,
		url = url,
		key = if key and key ~= "" then key else nil,
		use_for_chats = if chats then chats.on else nil,
		client_key = if chats and chats.on then chats.client_key else nil,
		device = device_param(d),
	}), function(v: any)
		M.accounts_changed(d)
		return keep(d, v)
	end)
end

-- A model a hub offers, as the model picker takes it: `value` is `{harness}/{id}`.
export type Model = {
	value: string,
	label: string,
	harness: string,
	provider: { id: string, name: string }?,
	efforts: { { value: string, label: string } }?,
	effort: string?,
	fast: boolean?,
	options: { any }?,
	default: boolean?,
}

-- One model row made safe to read; a bare id (an engine before whole rows) is named by itself.
local function model_of(harness: string, m: any): Model?
	if type(m) == "string" then
		return if m ~= "" then { value = `{harness}/{m}`, label = m, harness = harness } else nil
	elseif type(m) ~= "table" then
		return nil
	end
	local value = text(m.value)
	if value == "" then
		local id = text(m.id)
		if id == "" then
			return nil
		end
		value = `{harness}/{id}`
	end
	local provider: { id: string, name: string }? = nil
	if type(m.provider) == "table" and text(m.provider.id) ~= "" then
		local pid = string.lower(text(m.provider.id))
		local name = text(m.provider.name)
		-- A provider named by its id alone gets the name Wavex knows it by.
		provider = { id = pid, name = if name == "" or string.lower(name) == pid then M.provider_name(pid) else name }
	end
	return {
		value = value,
		label = if text(m.label) ~= "" then text(m.label) else (string.match(value, "^[^/]+/(.+)$") or value),
		harness = harness,
		provider = provider,
		efforts = if type(m.efforts) == "table" and #m.efforts > 0 then m.efforts else nil,
		effort = if type(m.effort) == "string" then m.effort else nil,
		fast = m.fast == true,
		options = if type(m.options) == "table" and #m.options > 0 then m.options else nil,
		default = m.default == true,
	}
end

-- The models a hub account offers its agent, live from the hub: `{ harness, account?, chat?, device? }`. Answers `:after(ok, failed)`; `ok` gets the models, whole.
function M.models(device: string?, harness: string, account: string?, chat: string?): any
	local d = key_of(device)
	return settle(M.call("usage_hubs.models", {
		harness = harness,
		account = account,
		chat = chat,
		device = device_param(d),
	}), function(v: any): { Model }
		local out: { Model } = {}
		for _, m in (if type(v) == "table" then v else {}) :: { any } do
			local model = model_of(harness, m)
			if model then
				table.insert(out, model)
			end
		end
		return out
	end)
end

-- The hub an agent's hub account (`hub-{harness}-{hub id}`) belongs to, among a device's hubs.
function M.hub_of_account(device: string?, harness: string, account: string?): Hub?
	if not M.is_account(account) then
		return nil
	end
	local id = string.sub(account :: string, #`hub-{harness}-` + 1)
	for _, h in M.hubs(device) do
		if h.id == id then
			return h
		end
	end
	return nil
end

-- Sets a device's hub up on another of the person's devices, keys and all: asked of the hub's device (`device`), answered with the hub as `to` has it.
-- `to_key`: where the copy is kept here, "" when `to` is this device.
function M.share(device: string?, id: string, to: string, to_key: string): any
	local d = key_of(device)
	return settle(M.call("usage_hubs.share", { id = id, to = to, device = device_param(d) }), function(v: any)
		M.accounts_changed(to_key)
		return keep(to_key, v)
	end)
end

-- Where a hub really is, the same on every device that uses it: the device it runs on and its address there.
function M.origin(h: Hub, owner: string): string
	return `{h.via or owner}|{h.url}`
end

-- Whether an agent account is a hub's.
function M.is_account(id: string?): boolean
	return type(id) == "string" and string.sub(id, 1, 4) == "hub-"
end

function M.remove(device: string?, id: string): any
	local d = key_of(device)
	return settle(M.call("usage_hubs.remove", { id = id, device = device_param(d) }), function()
		M.accounts_changed(d)
		local was = M.by_device:peek()[d]
		if was then
			local hubs = {}
			for _, h in was.hubs do
				if h.id ~= id then
					table.insert(hubs, h)
				end
			end
			put(d, { status = was.status, hubs = hubs, error = was.error })
		end
		return true
	end)
end

-- Spends one of a Codex account's banked resets at its hub; `credit` names which, the soonest to lapse otherwise.
function M.use_reset(device: string?, hub: string, account: string, credit: string?): any
	local d = key_of(device)
	return settle(M.call("usage_hubs.use_reset", {
		hub = hub,
		account = account,
		credit = if credit and credit ~= "" then credit else nil,
		device = device_param(d),
	}), function(v: any)
		return keep(d, v)
	end)
end

-- A provider's name for a hub's provider id: the ones Wavex knows by their own names, the rest with a capital.
local NAMES: { [string]: string } = {
	codex = "Codex",
	claude = "Claude",
	gemini = "Gemini",
	["gemini-cli"] = "Gemini CLI",
	aistudio = "AI Studio",
	vertex = "Vertex AI",
	grok = "Grok",
	xai = "xAI",
	qwen = "Qwen",
	iflow = "iFlow",
	antigravity = "Antigravity",
	kimi = "Kimi",
	openai = "OpenAI",
	anthropic = "Anthropic",
	openrouter = "OpenRouter",
	deepseek = "DeepSeek",
}
local MARKS: { [string]: string } = {
	codex = "openai",
	openai = "provider-openai",
	claude = "claude",
	anthropic = "provider-anthropic",
	grok = "grok",
	xai = "provider-xai",
	gemini = "provider-gemini",
	["gemini-cli"] = "provider-gemini",
	aistudio = "provider-gemini",
	vertex = "provider-gemini",
	antigravity = "antigravity",
	openrouter = "provider-openrouter",
	deepseek = "provider-deepseek",
}
-- The order providers come in: the ones with limits to show first.
local ORDER: { [string]: number } = { codex = 1, claude = 2, grok = 3, gemini = 4, ["gemini-cli"] = 5, antigravity = 6 }

function M.provider_name(provider: string): string
	local known = NAMES[provider]
	if known then
		return known
	elseif provider == "" then
		return ui.t("usage_hubs.unknown_provider"):get()
	end
	return string.upper(string.sub(provider, 1, 1)) .. string.sub(provider, 2)
end

function M.provider_mark(provider: string): string?
	return MARKS[provider]
end

export type Group = { provider: string, name: string, accounts: { Account } }

-- A hub's accounts by provider: the providers with limits first, then the rest by name; in each, the accounts in use before those turned off at the hub.
function M.groups(hub: Hub): { Group }
	local index: { [string]: Group } = {}
	local out: { Group } = {}
	for _, a in hub.accounts do
		local g = index[a.provider]
		if not g then
			g = { provider = a.provider, name = M.provider_name(a.provider), accounts = {} }
			index[a.provider] = g
			table.insert(out, g)
		end
		table.insert(g.accounts, a)
	end
	table.sort(out, function(a: Group, b: Group): boolean
		local x, y = ORDER[a.provider] or 99, ORDER[b.provider] or 99
		if x ~= y then
			return x < y
		end
		return a.name < b.name
	end)
	for _, g in out do
		local on: { Account } = {}
		local off: { Account } = {}
		for _, a in g.accounts do
			table.insert(if a.disabled then off else on, a)
		end
		for _, a in off do
			table.insert(on, a)
		end
		g.accounts = on
	end
	return out
end

return M
