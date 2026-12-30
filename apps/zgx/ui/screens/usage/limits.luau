-- Plan limits: each provider's accounts on the device shown, every window of each (its share used, a bar, when it resets), what the provider said when it couldn't be asked, the Codex resets kept in the bank, and the cloud's credits when the cloud is on.

local ds = require("@ds")
local locale = require("@ds/locale")
local agents = require("@account/agents")
local cloud = require("@account/cloud")
local route = require("@app/screens/shell/route")
local model = require("@app/screens/usage/model")
local parts = require("@app/screens/usage/parts")

local M = {}

-- A reading is said to be old, and its time shown, from this many seconds on.
M.OLD = 15 * 60

export type Window = { label: string, used: number, resets: number? }
export type Account = {
	id: string,
	email: string,
	plan: string,
	active: boolean,
	key: boolean,
	windows: { Window },
	fetched: number?,
	error: string?,
	banked: number?,
	resets: { any }?,
	reset: any?,
	session: number,
	week: number,
	session_resets: number?,
	week_resets: number?,
}
export type Group = { name: string?, accounts: { Account } }
export type Provider = { harness: string, name: string, mark: string?, groups: { Group }, count: number }

-- The accounts' key in `agents.on_device`: "" for this device, "cloud" for the cloud's.
local function device_key(): string
	return model.device:get()
end

local function windows_of(a: any): { Window }
	local out: { Window } = {}
	if type(a.windows) == "table" then
		for _, w in a.windows do
			table.insert(out, { label = tostring(w.label or ""), used = math.clamp(tonumber(w.used) or 0, 0, 1), resets = tonumber(w.resets) })
		end
		return out
	end
	if a.key == true then
		if a.credit_meter == true then
			table.insert(out, { label = ui.t("usage.limits.credit"):get(), used = a.session or 0 })
		end
		return out
	end
	table.insert(out, { label = ui.t("usage.limits.session"):get(), used = a.session or 0, resets = a.session_resets })
	table.insert(out, { label = ui.t("usage.limits.week"):get(), used = a.week or 0, resets = a.week_resets })
	return out
end

local function account_of(a: any): Account
	return {
		id = tostring(a.id or a.email or ""),
		email = tostring(a.email or ""),
		plan = tostring(a.plan or ""),
		active = a.active == true,
		key = a.key == true,
		windows = windows_of(a),
		fetched = tonumber(a.fetched),
		error = if type(a.error) == "string" and a.error ~= "" then a.error else nil,
		banked = tonumber(a.banked),
		resets = a.resets,
		reset = a.reset,
		session = a.session or 0,
		week = a.week or 0,
		session_resets = a.session_resets,
		week_resets = a.week_resets,
	}
end

local function groups_of(list: { any }, by_group: { any }?): ({ Group }, number)
	local out: { Group } = {}
	local count = 0
	if by_group and #by_group > 0 then
		for _, g in by_group do
			local accounts: { Account } = {}
			for _, a in g.accounts or {} do
				table.insert(accounts, account_of(a))
			end
			if #accounts > 0 then
				table.insert(out, { name = g.name, accounts = accounts })
				count += #accounts
			end
		end
		return out, count
	end
	local accounts: { Account } = {}
	for _, a in list do
		table.insert(accounts, account_of(a))
	end
	if #accounts > 0 then
		table.insert(out, { accounts = accounts })
	end
	return out, #accounts
end

-- The providers with accounts on the device shown, in the order the accounts come.
function M.providers(): { Provider }
	local key = device_key()
	local out: { Provider } = {}
	local list = agents.now:get().list or {}
	if key == "" then
		for _, a in list do
			local groups, count = groups_of(a.accounts or {}, a.groups)
			if count > 0 then
				table.insert(out, { harness = a.id, name = a.name, mark = a.mark, groups = groups, count = count })
			end
		end
		return out
	end
	local on = agents.on_device:get()[key]
	if not on then
		return out
	end
	local names: { [string]: any } = {}
	for _, a in list do
		names[a.id] = a
	end
	local harnesses: { string } = {}
	for harness in on do
		table.insert(harnesses, harness)
	end
	table.sort(harnesses)
	for _, harness in harnesses do
		local rows = on[harness] or {}
		-- Accounts of a harness that signs in to several providers come with the provider's name: one group each.
		local by: { any } = {}
		local index: { [string]: any } = {}
		for _, a in rows do
			local g = a.group
			if type(g) == "string" and g ~= "" then
				if not index[g] then
					index[g] = { name = g, accounts = {} }
					table.insert(by, index[g])
				end
				table.insert(index[g].accounts, a)
			end
		end
		local groups, count = groups_of(rows, if #by > 0 then by else nil)
		if count > 0 then
			local known = names[harness]
			table.insert(out, { harness = harness, name = if known then known.name else harness, mark = if known then known.mark else nil, groups = groups, count = count })
		end
	end
	return out
end

function M.loading(): boolean
	local key = device_key()
	if key == "" then
		return agents.now:get().state == "looking"
	end
	return agents.on_device:get()[key] == nil
end

-- Asks the providers again how much is used: this device's accounts, or the device's shown.
function M.refresh()
	local key = model.device:peek()
	if key == "" then
		agents.load()
	else
		agents.refresh_device(key)
	end
end

-- How full a window is, as a level: below 80% plain (the text's ink: a bar at rest is no accent), from 80% near its limit, from 95% at it.
local function level(used: number): string
	return if used >= 0.95 then "danger" elseif used >= 0.8 then "warning" else "neutral"
end

-- When a window starts over, in words: "Resets in 42 min", "Resets in 3 h · 2:00 pm", "Resets Mon 2:00 pm", "Resets Dec 20".
local function resets_words(at: number?, now: number): string?
	if not at then
		return nil
	end
	local left = at - now
	if left <= 0 then
		return ui.t("usage.limits.resets_now"):get()
	elseif left < 3600 then
		return ui.t("usage.limits.resets_in_minutes", { n = math.max(1, math.floor(left / 60 + 0.5)) }):get()
	elseif left < 22 * 3600 then
		-- Within the day, the time alone: "Resets 8:25 PM".
		return ui.t("usage.limits.resets_on", { when = locale.clock(at) }):get()
	elseif left < 7 * 86400 then
		return ui.t("usage.limits.resets_on", { when = `{locale.weekday(at)} {locale.clock(at)}` }):get()
	end
	return ui.t("usage.limits.resets_on", { when = locale.month_day(at) }):get()
end

local function level_words(used: number): string?
	if used >= 1 then
		return ui.t("usage.limits.at_limit"):get()
	elseif used >= 0.95 then
		return ui.t("usage.limits.almost"):get()
	elseif used >= 0.8 then
		return ui.t("usage.limits.near"):get()
	end
	return nil
end

-- One window. Wide, on one line, in columns every account shares: its name, the bar, the share, and how it stands (near
-- or at its limit, in words) with when it starts over; so down the page the bars, the shares and the times line up and an
-- account running short shows at a glance. Narrow, the same stacked: name and share, the bar, then the words.
local LABEL_W = 128
local SHARE_W = 56
local WHEN_W = 248
local function window_row(w: Window): Node
	local tone = level(w.used)
	local warned = tone ~= "neutral"
	local ink = if warned then `$wavex.tone.{tone}.ink` else "$text.primary"
	local function label(): Node
		return ds.Text { w.label, style = "caption", tone = "secondary", literal = true, truncate = true, min_w = 0, grow = 1 }
	end
	local function share(): Node
		return ui.row {
			shrink = 0,
			gap = "$space.1",
			items = "center",
			-- Near or at its limit, said by the mark and the ink; in words on hover and to a screen reader.
			if warned
				then ui.div {
					color = ink,
					role = "img",
					label = level_words(w.used),
					tooltip = level_words(w.used),
					ds.Icon { name = "danger-triangle", size = 12 },
				}
				else nil,
			ui.text {
				model.percent(w.used),
				literal = true,
				tabular = true,
				shrink = 0,
				text_size = "$font.size.sm",
				weight = "$font.weight.medium",
				color = ink,
			},
		}
	end
	local function bar(): Node
		return parts.bar(function(): number
			return w.used
		end, function(): string
			return tone
		end, ui.t("usage.limits.window_said", { label = w.label, percent = model.percent(w.used) }):get())
	end
	local function when(): Node
		return ui.row {
			w_full = true,
			min_w = 0,
			items = "center",
			gap = "$space.1",
			ui.text {
				function(): string
					return resets_words(w.resets, model.clock:get()) or ""
				end,
				literal = true,
				truncate = true,
				min_w = 0,
				text_size = "$font.size.xs",
				color = "$text.tertiary",
			},
		}
	end
	return ui.presence(function(): string
		return if parts.wide() then "wide" else "narrow"
	end, function(shape: string): Node
		if shape == "wide" then
			return ui.row {
				class = "usage-window",
				w_full = true,
				h = 24,
				items = "center",
				gap = "$space.3",
				ui.row { w = LABEL_W, shrink = 0, min_w = 0, items = "center", label() },
				ui.column { grow = 1, basis = 0, min_w = 0, bar() },
				ui.row { w = SHARE_W, shrink = 0, justify = "end", items = "center", share() },
				ui.row { w = WHEN_W, shrink = 0, min_w = 0, items = "center", when() },
			}
		end
		return ui.column {
			class = "usage-window",
			w_full = true,
			gap = "$space.1",
			ui.row { w_full = true, h = 20, items = "center", gap = "$space.2", label(), share() },
			bar(),
			-- A window that never starts over (a credit) has no line under it.
			ui.show(function(): boolean
				return resets_words(w.resets, model.clock:get()) ~= nil
			end, ui.row { w_full = true, h = 18, items = "center", when() }),
		}
	end, { w_full = true })
end

-- When each account shown was last asked, by its id: a provider asked again moves this, and the line that says so, not the
-- account's block (built again, its bars would fill again from nothing).
local checked = ui.state("usage_limits_checked", {} :: { [string]: number })

-- An account's place among those shown: the same id may stand under two providers.
local function place(harness: string, group: string?, id: string): string
	return `{harness}/{group or ""}/{id}`
end

-- `several`: the provider has more than one account, so which is in use is worth saying.
local function badge_row(a: Account, key: string, several: boolean): Node
	return ui.row {
		w_full = true,
		h = 24,
		items = "center",
		gap = "$space.2",
		-- An email is private (the screen may be shared); a key's name the person gave isn't.
		if a.key
			then ds.Text { a.email, style = "body", weight = "$font.weight.medium", literal = true, truncate = true, min_w = 0, shrink = 1 }
			else ds.PrivateText {
				a.email,
				truncate = true,
				min_w = 0,
				shrink = 1,
				text_size = "$font.size.md",
				weight = "$font.weight.medium",
			},
		if a.plan ~= "" then ds.Badge { a.plan, tone = "neutral" } else nil,
		if a.active and several then ds.Badge { ui.t("usage.limits.in_use") :: any, tone = "neutral" } else nil,
		ui.div { grow = 1 },
		-- When it was asked, once that is old: a fresh reading is what the page shows anyway.
		if a.fetched
			then ui.text {
				function(): string
					local at = checked:get()[key] or (a.fetched :: number)
					local age = model.clock:get() - at
					return if age >= M.OLD then ui.t("usage.limits.checked", { ago = locale.ago(age) }):get() else ""
				end,
				literal = true,
				shrink = 0,
				text_size = "$font.size.xs",
				color = "$text.tertiary",
			}
			else nil,
	}
end

local reset_open = ui.state("usage_reset_open", false)
local reset_for = ui.state("usage_reset_for", nil :: any)
local reset_choice = ui.state("usage_reset_choice", "")

-- The Codex resets kept in the bank: how many, and (at a limit) the way to spend one.
local function banked_row(a: Account): Node?
	local n = a.banked or (if a.resets then #a.resets else 0)
	if n <= 0 then
		return nil
	end
	local at_limit = false
	for _, w in a.windows do
		at_limit = at_limit or w.used >= 1
	end
	return ui.row {
		w_full = true,
		h = 28,
		items = "center",
		gap = "$space.2",
		ui.div { color = if at_limit then "$wavex.tone.warning.ink" else "$text.tertiary", ds.Icon { name = "refresh", size = 14 } },
		ds.Text { ui.t("usage.limits.banked", { n = n }) :: any, style = "caption", tone = "secondary", grow = 1, min_w = 0, truncate = true },
		if at_limit and a.resets and #a.resets > 0
			then ds.Button {
				ui.t("usage.limits.use_reset") :: any,
				tone = "secondary",
				size = "sm",
				on_click = function()
					reset_for:set(a)
					reset_open:set(true)
				end,
			}
			else nil,
	}
end

local function error_row(a: Account): Node
	return ui.row {
		w_full = true,
		min_h = 28,
		items = "center",
		gap = "$space.2",
		ui.div { color = "$wavex.tone.warning.ink", ds.Icon { name = "danger-triangle", size = 14 } },
		ds.Text { a.error or "", style = "caption", tone = "secondary", literal = true, wrap = true, grow = 1, min_w = 0 },
		ds.Button { ui.t("common.try_again") :: any, tone = "ghost", flush = "end", size = "sm", on_click = M.refresh },
	}
end

local function account_block(a: Account, key: string, several: boolean): Node
	local rows: { [any]: any } = {
		class = "usage-account",
		w_full = true,
		gap = "$space.2",
		badge_row(a, key, several),
	}
	if a.error then
		table.insert(rows, error_row(a))
	end
	for _, w in a.windows do
		table.insert(rows, window_row(w))
	end
	if #a.windows == 0 and not a.error then
		table.insert(rows, ds.Text {
			ui.t(if a.key then "usage.limits.pay_as_you_go" else "usage.limits.none_reported") :: any,
			style = "caption",
			tone = "tertiary",
		})
	end
	local bank = banked_row(a)
	if bank then
		table.insert(rows, bank)
	end
	return ui.column(rows)
end

local function provider_block(p: Provider): Node
	local inner: { [any]: any } = {
		w_full = true,
		gap = "$space.3",
		ui.row {
			w_full = true,
			h = 24,
			items = "center",
			gap = "$space.2",
			parts.mark(p.harness, 16),
			ds.Text { p.name, style = "body", weight = "$font.weight.semibold", literal = true, truncate = true, grow = 1, min_w = 0 },
			ds.Text { ui.t("usage.limits.accounts", { n = p.count }) :: any, style = "caption", tone = "tertiary", shrink = 0 },
		},
	}
	local first = true
	for _, g in p.groups do
		local named = g.name ~= nil and g.name ~= ""
		if named then
			-- A provider's own heading, over its accounts: the rule goes above it, not between it and them.
			if not first then
				table.insert(inner, parts.rule())
			end
			table.insert(inner, ds.Text { g.name, style = "label", tone = "tertiary", literal = true })
		end
		for i, a in g.accounts do
			if not first and not (named and i == 1) then
				table.insert(inner, parts.rule())
			end
			first = false
			table.insert(inner, account_block(a, place(p.harness, g.name, a.id), p.count > 1))
		end
	end
	return parts.frame {
		class = "usage-provider",
		id = `usage-provider-{p.harness}`,
		role = "group",
		label = p.name,
		w_full = true,
		p = "$space.4",
		ui.column(inner),
	}
end

-- The cloud's credits: what is left, and what the range used.
local cloud_used = ui.state("usage_cloud_used", nil :: { credits: number, balance: number }?)
local function cloud_block(): Node
	local page: any = require("@app/screens/settings/cloud")
	ui.effect(function()
		local r = model.range:get()
		model.report:get()
		local window = if r == "day" then "7d" elseif r == "month" then "30d" else "7d"
		local from, to = page.days(window, os.time())
		if r == "day" then
			from = to
		end
		cloud.usage(from, to):after(function(u: any)
			if type(u) == "table" and u.available then
				cloud_used:set({ credits = u.credits or 0, balance = u.balance or 0 })
			end
		end, function() end)
	end)
	return parts.frame {
		id = "usage-cloud-credits",
		role = "group",
		label = ui.t("usage.limits.cloud"),
		w_full = true,
		p = "$space.4",
		ui.column {
			w_full = true,
			gap = "$space.3",
			ui.row {
				w_full = true,
				h = 24,
				items = "center",
				gap = "$space.2",
				ui.div { color = "$text.secondary", ds.Icon { name = "cloud", size = 16 } },
				ds.Text { ui.t("usage.limits.cloud") :: any, style = "body", weight = "$font.weight.semibold", grow = 1 },
			},
			ui.text {
				function(): string
					local u = cloud_used:get()
					local balance = if u then u.balance else ((cloud.now:get().status or {}) :: any).credits
					return if balance then page.credits(balance) else "—"
				end,
				literal = true,
				tabular = true,
				text_size = "$font.size.xl",
				line_height = "$font.line.xl",
				weight = "$font.weight.semibold",
			},
			ds.Text {
				function(): string
					local u = cloud_used:get()
					if not u then
						return ui.t("usage.limits.cloud_left"):get()
					end
					local r = model.range:get()
					local key = if r == "day" then "usage.limits.cloud_used_day" elseif r == "month" then "usage.limits.cloud_used_month" else "usage.limits.cloud_used_week"
					return ui.t(key, { credits = page.credits(u.credits) }):get()
				end,
				style = "caption",
				tone = "tertiary",
			},
		},
	}
end

local function signature(list: { Provider }): string
	local out: { string } = {}
	for _, p in list do
		table.insert(out, p.harness)
		for _, g in p.groups do
			table.insert(out, g.name or "")
			for _, a in g.accounts do
				table.insert(out, `{a.id}|{a.email}|{a.plan}|{a.active}|{a.error or ""}|{a.fetched ~= nil}|{a.banked or ""}|{#(a.resets or {})}`)
				for _, w in a.windows do
					table.insert(out, `{w.label}:{w.used}:{w.resets or ""}`)
				end
			end
		end
	end
	return table.concat(out, ";")
end

-- The blocks one under another, each as tall as it is: side by side, two of unlike length left a hole beside the shorter,
-- and the windows' columns line up only in one column.
local function grid(blocks: { () -> Node }): Node
	local rows: { [any]: any } = { w_full = true, gap = "$space.3" }
	for _, block in blocks do
		table.insert(rows, block())
	end
	return ui.column(rows)
end

function M.Section(): Node
	local providers = ui.computed(M.providers)
	ui.effect(function()
		local at: { [string]: number } = {}
		for _, p in providers:get() do
			for _, g in p.groups do
				for _, a in g.accounts do
					if a.fetched then
						at[place(p.harness, g.name, a.id)] = a.fetched
					end
				end
			end
		end
		checked:set(at)
	end)
	ui.effect(function()
		local key = device_key()
		if key ~= "" then
			agents.watch_device(key)
		end
	end)
	return parts.Section {
		id = "usage-limits",
		title = ui.t("usage.limits.title"),
		trail = ds.Button {
			id = "usage-manage-providers",
			ui.t("usage.limits.manage") :: any,
			tone = "ghost",
			flush = "end",
			size = "sm",
			on_click = function()
				route.settings("providers")
			end,
		},
		ui.presence(function(): string
			local list = providers:get()
			if #list == 0 then
				return if M.loading() then "loading" else "none"
			end
			return `list:{cloud.on()}:{signature(list)}`
		end, function(key: string): Node
			if key == "loading" then
				local blocks: { () -> Node } = {}
				for _ = 1, 2 do
					table.insert(blocks, function(): Node
						return parts.frame {
							w_full = true,
							p = "$space.4",
							ui.column {
								w_full = true,
								gap = "$space.3",
								ds.Skeleton { w = 120, h = 14 },
								ds.Skeleton { w_full = true, h = 4 },
								ds.Skeleton { w = 160, h = 10 },
								ds.Skeleton { w_full = true, h = 4 },
								ds.Skeleton { w = 140, h = 10 },
							},
						}
					end)
				end
				return ui.column { w_full = true, label = ui.t("common.loading"), live = "polite", grid(blocks) }
			end
			local blocks: { () -> Node } = {}
			for _, p in (if key == "none" then {} else providers:peek()) do
				table.insert(blocks, function(): Node
					return provider_block(p)
				end)
			end
			if cloud.on() then
				table.insert(blocks, cloud_block)
			end
			if #blocks == 0 then
				return parts.frame {
					id = "usage-limits-none",
					w_full = true,
					p = "$space.4",
					ui.row {
						w_full = true,
						items = "center",
						gap = "$space.3",
						ds.Text { ui.t("usage.limits.none") :: any, style = "caption", tone = "secondary", wrap = true, grow = 1, min_w = 0 },
						ds.Button {
							ui.t("usage.limits.add") :: any,
							tone = "secondary",
							size = "sm",
							on_click = function()
								route.settings("providers")
							end,
						},
					},
				}
			end
			return grid(blocks)
		end, { w_full = true }),
		ds.ProviderCard.ResetsDialog {
			open = reset_open,
			account = function(): any
				return reset_for:get()
			end,
			choice = reset_choice,
			on_use = function(a: any, credit: string)
				if a.id then
					agents.use_reset(a.id, credit)
				end
				reset_open:set(false)
			end,
		},
	}
end

-- For the usage hubs' accounts (screens/usage/hubs.luau): the same window rows, in the same grid.
M.WindowRow = window_row
M.grid = grid

return M
