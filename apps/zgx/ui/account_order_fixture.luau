-- Settings → Providers with a stand-in for the `limits.*` host actions (account/limits, target/polish/VERTRAG-LIMITS.md): Claude Code with two accounts of its own and one through a CLIProxyAPI hub, Codex with one, Grok with none.
-- Commands set how the device answers: `order.old` an engine without these actions (nothing of them shows), `order.refuse` the next change refused, `order.saved` a saved order and choice. Every call is noted in the state `order_calls`.

ui.theme.strict("warn")
local ds = require("@ds")
ds.setup()
ds.PrivateText.hidden:set(false)
require("./settings_stub")
local agents = require("@account/agents")
local registry = require("@account/registry") :: any
registry.load = function() end
local limits = require("@account/limits") :: any
local providers = require("@app/screens/settings/providers")

local function agent(id: string, name: string, mark: string, accounts: { any }): any
	return {
		id = id,
		name = name,
		mark = mark,
		installed = true,
		can_install = true,
		enabled = true,
		version = "1.0.0",
		installing = false,
		login = "idle",
		accounts = accounts,
	}
end

local model: { any } = {
	agent("claude-code", "Claude Code", "claude", {
		{ id = "cl-work", email = "ada@example.com", plan = "Max", session = 0.4, week = 0.7, active = true },
		{ id = "cl-home", email = "bo@example.com", plan = "Pro", session = 0.1, week = 0.2 },
		{
			id = "hub-claude-code-hub-home",
			email = "CLIProxyAPI · Home hub",
			plan = "",
			key = true,
			switchable = true,
			session = 0,
			week = 0,
		},
	}),
	agent("codex", "Codex", "openai", {
		{ id = "cx1", email = "ada@example.com", plan = "Plus", session = 0.2, week = 0.5, active = true },
	}),
	agent("grok", "Grok", "grok", {}),
}

local function publish()
	local list = {}
	for _, a in model do
		local item = table.clone(a)
		local accounts = {}
		for _, acc in a.accounts do
			table.insert(accounts, table.clone(acc))
		end
		item.accounts = accounts
		table.insert(list, item)
	end
	agents.now:set({ state = "ready", list = list } :: any)
end

local stub = agents :: any
stub.load = function() end
stub.target = function() end
stub.switch = function() end
stub.remove = function() end
stub.install = function() end

local said: { string } = {}
local calls = ui.state("order_calls", "")
local function note(what: string)
	table.insert(said, what)
	calls:set(table.concat(said, ","))
end

-- The device's policies as it keeps them.
local kept: { [string]: any } = {}
local old = false
local refuse_next = false

-- An answer as the host gives one: `after(ok, failed)`, answered at once.
local function answer(ok: boolean, value: any): any
	return {
		after = function(_self: any, on_ok: ((any) -> ())?, on_failed: ((any) -> ())?)
			if ok and on_ok then
				on_ok(value)
			elseif not ok and on_failed then
				on_failed({ message = value })
			end
		end,
	}
end

limits.call = function(action: string, params: any): any
	if old then
		note(`{action}:unknown`)
		return answer(false, "unknown method")
	end
	if action == "limits.policies" then
		note(`policies:{params.device or ""}`)
		local list = {}
		for _, p in kept do
			table.insert(list, table.clone(p))
		end
		return answer(true, { policies = list })
	elseif action == "limits.set" then
		local order = if params.order then table.concat(params.order, "+") else "-"
		note(`set:{params.harness}:{order}:{params.on_limit or "-"}`)
		if refuse_next then
			refuse_next = false
			return answer(false, "refused")
		end
		local p = kept[params.harness] or { harness = params.harness, order = {}, on_limit = "ask" }
		p = table.clone(p)
		if params.order then
			p.order = params.order
		end
		if params.on_limit then
			p.on_limit = params.on_limit
		end
		kept[params.harness] = p
		return answer(true, table.clone(p))
	end
	return nil
end

local function again()
	limits.by_device:set({})
	limits.load("", true)
end

ui.command { id = "order.old", title = "order.old", run = function()
	old = true
	again()
end }
ui.command { id = "order.refuse", title = "order.refuse", run = function()
	refuse_next = true
end }
ui.command { id = "order.saved", title = "order.saved", run = function()
	kept["claude-code"] = { harness = "claude-code", order = { "hub-claude-code-hub-home", "cl-work" }, on_limit = "switch" }
	again()
end }
-- An account its provider meters by credit, not by windows (as Cursor's).
ui.command { id = "order.credit", title = "order.credit", run = function()
	table.insert(model, agent("cursor", "Cursor", "cursor", {
		{ id = "cu1", email = "ada@example.com", plan = "Pro", session = 0.34, week = 0, credit_meter = true, key = true, active = true },
	}))
	publish()
end }
ui.command { id = "theme_light", title = "Light", run = function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-light")
end }

publish()

return ui.column {
	w_full = true,
	h_full = true,
	ds.toast.Host {},
	ui.scroll {
		id = "page",
		w_full = true,
		h_full = true,
		bg = "$wavex.window",
		ui.column { w_full = true, px = "$space.6", py = "$space.6", providers.view() },
	},
}
