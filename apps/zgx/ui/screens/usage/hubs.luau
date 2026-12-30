-- Usage hubs on the Usage page: for each CLIProxyAPI hub connected on the device shown, its accounts by provider with the same windows, bars and reset times as the plan limits above, the models each account offers, and "Use a reset" for a Codex account with resets in the bank. Without hubs it shows nothing: Settings → Providers is where one is connected.
-- Built from what the hubs said last (account/usage_hubs keeps it per device), and rebuilt only when that changes; the times in it move with the page's clock.

local ds = require("@ds")
local locale = require("@ds/locale")
local toast = require("@ds/toast")
local usage_hubs = require("@account/usage_hubs")
local route = require("@app/screens/shell/route")
local model = require("@app/screens/usage/model")
local parts = require("@app/screens/usage/parts")
local limits = require("@app/screens/usage/limits")
local control = require("@ds/control")

local M = {}

-- How often the page asks the engine again while it is open: the engine keeps reading the hubs while someone asks (at most every 5 min).
local AGAIN_MS = 120000

local function device(): string
	return model.device:peek()
end

-- Asks the hubs of the device shown again now; the page's refresh button.
function M.refresh()
	usage_hubs.list(device(), true)
end

-- Which accounts' models are open, by `hub|account`.
local open_models = ui.state("usage_hubs_models_open", {} :: { [string]: boolean })
-- The accounts a reset is being spent on, by `hub|account`.
local spending = ui.state("usage_hubs_spending", {} :: { [string]: boolean })

local reset_open = ui.state("usage_hubs_reset_open", false)
local reset_for = ui.state("usage_hubs_reset_for", nil :: any)
local reset_choice = ui.state("usage_hubs_reset_choice", "")

local function slot(a: usage_hubs.Account): string
	return `{a.hub}|{a.id}`
end

local function flag(state: State<{ [string]: boolean }>, key: string, on: boolean)
	local was = state:peek()
	if (was[key] == true) == on then
		return
	end
	local next = table.clone(was)
	next[key] = if on then true else nil
	state:set(next)
end

local function spend(a: usage_hubs.Account, credit: string?)
	local key = slot(a)
	flag(spending, key, true)
	usage_hubs.use_reset(device(), a.hub, a.id, credit):after(function()
		flag(spending, key, false)
		toast.show { title = ui.t("usage.hubs.reset_used"):get(), tone = "success" }
	end, function(reason: string)
		flag(spending, key, false)
		toast.show { title = ui.t("usage.hubs.reset_failed"):get(), body = usage_hubs.words(reason), tone = "danger" }
	end)
end

local function provider_mark(provider: string, name: string): Node
	local mark = usage_hubs.provider_mark(provider)
	if mark then
		return ds.AgentMark.Mark { label = name, mark = mark, size = 16, bare = true }
	end
	return ds.AgentMark.Mark { label = name, seed = `own.{provider}`, size = 16, bare = true }
end

-- The account's name (private: the screen may be shared), its plan, whether the hub has it turned off, and when it was read.
local function head_row(a: usage_hubs.Account): Node
	return ui.row {
		w_full = true,
		h = 24,
		items = "center",
		gap = "$space.2",
		ds.PrivateText {
			if a.email ~= "" then a.email else a.id,
			truncate = true,
			min_w = 0,
			shrink = 1,
			text_size = "$font.size.md",
			weight = "$font.weight.medium",
		},
		if a.plan ~= "" then ds.Badge { a.plan, tone = "neutral" } else nil,
		if a.disabled then ds.Badge { ui.t("usage.hubs.off") :: any, tone = "neutral" } else nil,
		ui.div { grow = 1 },
		if a.fetched
			then ui.text {
				function(): string
					local age = model.clock:get() - (a.fetched :: number)
					return if age >= limits.OLD then ui.t("usage.limits.checked", { ago = locale.ago(age) }):get() else ""
				end,
				literal = true,
				shrink = 0,
				text_size = "$font.size.xs",
				color = "$text.tertiary",
			}
			else nil,
	}
end

local function note_row(icon: string, tone: string?, words: any, action: Node?): Node
	return ui.row {
		w_full = true,
		min_h = 28,
		items = "center",
		gap = "$space.2",
		ui.div { color = if tone then `$wavex.tone.{tone}.ink` else "$text.tertiary", ds.Icon { name = icon :: any, size = 14 } },
		ds.Text { words, style = "caption", tone = "secondary", literal = type(words) == "string", wrap = true, grow = 1, min_w = 0 },
		action,
	}
end

-- The Codex resets in the bank, and the way to spend one at the hub.
local function banked_row(a: usage_hubs.Account): Node?
	if a.banked <= 0 or a.disabled then
		return nil
	end
	local at_limit = false
	for _, w in a.windows do
		at_limit = at_limit or w.used >= 1
	end
	local key = slot(a)
	return note_row(
		"refresh",
		if at_limit then "warning" else nil,
		ui.t("usage.limits.banked", { n = a.banked }),
		ds.Button {
			ui.t("usage.limits.use_reset") :: any,
			tone = "secondary",
			size = "sm",
			busy = function(): boolean
				return spending:get()[key] == true
			end,
			on_click = function()
				if #a.resets > 0 then
					reset_for:set(a)
					reset_open:set(true)
				else
					spend(a, nil)
				end
			end,
		}
	)
end

-- The models the account offers at the hub: how many, opened on asking.
local function models_row(a: usage_hubs.Account): Node?
	local n = #a.models
	if n == 0 then
		return nil
	end
	local key = slot(a)
	local function open(): boolean
		return open_models:get()[key] == true
	end
	-- Words with a chevron, flush with the account's other lines: no frame of a button around them.
	return ui.column {
		w_full = true,
		gap = "$space.1",
		ui.row {
			w_full = true,
			h = 24,
			items = "center",
			ui.button {
				label = ui.t("usage.hubs.models", { n = n }),
				expanded = open,
				h = 20,
				px = 0,
				py = 0,
				gap = "$space.1",
				items = "center",
				rounded = "$radius.sm",
				bg = "#00000000",
				color = "$text.secondary",
				hover = { color = "$text.primary" },
				focus = control.ring,
				cursor = "pointer",
				selectable = false,
				on_click = function()
					flag(open_models, key, not open_models:peek()[key])
				end,
				ui.text { ui.t("usage.hubs.models", { n = n }), text_size = "$font.size.xs", weight = "$font.weight.medium" },
				ds.Icon {
					name = function(): any
						return if open() then "alt-arrow-up" else "alt-arrow-down"
					end :: any,
					size = 12,
				},
			},
		},
		ui.show(open, function(): Node
			return ui.text {
				table.concat(a.models, " · "),
				literal = true,
				wrap = true,
				w_full = true,
				font = "$font.mono",
				text_size = "$font.size.xs",
				line_height = "$font.line.sm",
				color = "$text.secondary",
			}
		end),
	}
end

local function account_block(a: usage_hubs.Account, provider: string): Node
	local rows: { [any]: any } = {
		class = "usage-account",
		id = `usage-hub-account-{a.hub}-{a.id}`,
		w_full = true,
		gap = "$space.2",
		opacity = if a.disabled then "$wavex.disabled" else nil,
		head_row(a),
	}
	if a.error then
		table.insert(rows, note_row("danger-triangle", "warning", a.error))
	end
	for _, w in a.windows do
		table.insert(rows, limits.WindowRow(w))
	end
	if #a.windows == 0 and not a.error then
		local words = if a.unsupported
			then ui.t("usage.hubs.unsupported", { provider = usage_hubs.provider_name(provider) })
			elseif a.disabled then ui.t("usage.hubs.off_line")
			else ui.t("usage.limits.none_reported")
		table.insert(rows, ds.Text { words :: any, style = "caption", tone = "tertiary", wrap = true })
	end
	local bank = banked_row(a)
	if bank then
		table.insert(rows, bank)
	end
	local more = models_row(a)
	if more then
		table.insert(rows, more)
	end
	return ui.column(rows)
end

local function provider_block(hub: usage_hubs.Hub, g: usage_hubs.Group): Node
	local inner: { [any]: any } = {
		w_full = true,
		gap = "$space.3",
		ui.row {
			w_full = true,
			h = 24,
			items = "center",
			gap = "$space.2",
			provider_mark(g.provider, g.name),
			ds.Text { g.name, style = "body", weight = "$font.weight.semibold", literal = true, truncate = true, grow = 1, min_w = 0 },
			ds.Text { ui.t("usage.limits.accounts", { n = #g.accounts }) :: any, style = "caption", tone = "tertiary", shrink = 0 },
		},
	}
	for i, a in g.accounts do
		if i > 1 then
			table.insert(inner, parts.rule())
		end
		table.insert(inner, account_block(a, g.provider))
	end
	return parts.frame {
		class = "usage-provider",
		id = `usage-hub-{hub.id}-{g.provider}`,
		role = "group",
		label = g.name,
		w_full = true,
		p = "$space.4",
		ui.column(inner),
	}
end

local function title_of(hub: usage_hubs.Hub): string
	local name = if hub.name ~= "" then hub.name else hub.url
	return ui.t("usage.hubs.title", { name = name }):get()
end

-- What stands under a hub's title: how many accounts and when it was read, that it is being read, or that it couldn't be.
local function line_of(hub: usage_hubs.Hub): () -> string
	return function(): string
		local now = model.clock:get()
		local read = if hub.fetched then locale.ago(now - (hub.fetched :: number)) else nil
		if hub.state == "failed" then
			return if read then ui.t("usage.hubs.failed_since", { ago = read }):get() else ui.t("usage.hubs.failed_line"):get()
		elseif hub.state == "checking" and not read then
			return ui.t("usage.hubs.reading"):get()
		end
		local n = ui.t("usage.limits.accounts", { n = #hub.accounts }):get()
		-- When it was read, once that is old.
		local old = hub.fetched ~= nil and now - (hub.fetched :: number) >= limits.OLD
		return if read and old then ui.t("usage.hubs.line", { accounts = n, ago = read }):get() else n
	end
end

local function hub_section(hub: usage_hubs.Hub): Node
	local body: { Node } = {}
	if hub.state == "failed" then
		table.insert(body, parts.frame {
			id = `usage-hub-{hub.id}-failed`,
			w_full = true,
			p = "$space.4",
			note_row(
				"danger-triangle",
				"warning",
				usage_hubs.words(hub.error, hub.url),
				ui.row {
					shrink = 0,
					gap = "$space.2",
					ds.Button {
						ui.t("usage.hubs.settings") :: any,
						tone = "ghost",
						size = "sm",
						on_click = function()
							route.settings("providers")
						end,
					},
					ds.Button { ui.t("common.try_again") :: any, tone = "secondary", size = "sm", on_click = M.refresh },
				}
			),
		})
	end
	local groups = usage_hubs.groups(hub)
	if #groups > 0 then
		local blocks: { () -> Node } = {}
		for _, g in groups do
			table.insert(blocks, function(): Node
				return provider_block(hub, g)
			end)
		end
		table.insert(body, limits.grid(blocks))
	elseif hub.state ~= "failed" then
		table.insert(body, parts.frame {
			w_full = true,
			p = "$space.4",
			ds.Text {
				ui.t(if hub.state == "checking" then "usage.hubs.reading" else "usage.hubs.no_accounts") :: any,
				style = "caption",
				tone = "secondary",
				wrap = true,
			},
		})
	end
	return parts.Section {
		id = `usage-hub-{hub.id}`,
		title = title_of(hub),
		line = line_of(hub),
		body[1],
		body[2],
	}
end

-- What the blocks are built from, as text: the same text, the same blocks.
local function signature(hubs: { usage_hubs.Hub }): string
	local out: { string } = {}
	for _, h in hubs do
		table.insert(out, `{h.id}|{h.name}|{h.url}|{h.state}|{h.error or ""}|{h.fetched or ""}`)
		for _, a in h.accounts do
			table.insert(
				out,
				`{a.id}|{a.provider}|{a.email}|{a.plan}|{a.disabled}|{a.unsupported}|{a.error or ""}|{a.fetched or ""}|{a.banked}|{#a.resets}|{#a.models}|{table.concat(a.models, ",")}`
			)
			for _, w in a.windows do
				table.insert(out, `{w.label}:{w.used}:{w.resets or ""}`)
			end
		end
	end
	return table.concat(out, ";")
end

function M.Section(): Node
	ui.effect(function()
		usage_hubs.list(model.device:get())
	end)
	local again = ui.every(AGAIN_MS, function()
		usage_hubs.list(device())
	end)
	ui.on_cleanup(function()
		if type(again) == "function" then
			again()
		end
	end)
	local hubs = ui.computed(function(): { usage_hubs.Hub }
		return usage_hubs.hubs(model.device:get())
	end)
	return ui.column {
		id = "usage-hubs",
		w_full = true,
		ui.presence(function(): string
			local list = hubs:get()
			return if #list == 0 then "none" else `{model.device:get()}#{signature(list)}`
		end, function(key: string): Node
			if key == "none" then
				return ui.div {}
			end
			local sections: { [any]: any } = { w_full = true, gap = "$space.6", pt = "$space.6" }
			for _, h in hubs:peek() do
				table.insert(sections, hub_section(h))
			end
			return ui.column(sections)
		end, { w_full = true }),
		ds.ProviderCard.ResetsDialog {
			open = reset_open,
			account = function(): any
				return reset_for:get()
			end,
			choice = reset_choice,
			on_use = function(a: any, credit: string)
				spend(a, credit)
			end,
		},
	}
end

return M
