--!strict
-- Settings → Providers, in each agent's card: its accounts in the order they are tried in (own and hub accounts together, the first preferred), moved by dragging a row or with Alt+↑ and Alt+↓; and under them, what a chat does when its account is at its limit: ask, use the next account, or wait for the reset.
-- Only where the device's engine knows this (account/limits): elsewhere the card stays as it was. The choice needs an account, and "Use the next account" a second one.

local ds = require("@ds")
local limits = require("@account/limits")
local toast = require("@ds/toast")

local M = {}

export type Props = {
	-- The device the page manages: "" this one.
	device: () -> string,
	harness: string,
	name: string,
	-- The agent's accounts as the engine lists them.
	accounts: () -> { any },
}

local function id_of(a: any): string?
	return a.id or a.email
end

-- The accounts in the agent's order, where the device keeps one.
function M.sorted(p: Props): { any }
	local d = p.device()
	local accounts = p.accounts()
	if not limits.supported(d) then
		return accounts
	end
	return limits.sorted(accounts, limits.policy(d, p.harness).order, id_of)
end

-- Moves an account (positions as shown, from 1), and keeps the whole order.
function M.reorder(p: Props): (from: number, to: number) -> ()
	return function(from: number, to: number)
		local d = p.device()
		local ids: { string } = {}
		for _, a in M.sorted(p) do
			local id = id_of(a)
			if id then
				table.insert(ids, id)
			end
		end
		limits.set(d, p.harness, { order = limits.moved(ids, from, to) }, function(ok: boolean)
			if not ok then
				toast.show { title = ui.t("settings.providers.limits.couldnt_order", { name = p.name }):get(), tone = "danger" }
			end
		end)
	end
end

local CHOICES = { ask = true, switch = true, wait = true }

-- "At a limit", under the accounts.
function M.Row(p: Props): Node
	local function count(): number
		return #p.accounts()
	end
	local choice = ui.use_state("ask")
	ui.effect(function()
		local on = limits.policy(p.device(), p.harness).on_limit
		if choice:peek() ~= on then
			choice:set(on)
		end
	end)
	return ui.show(function(): boolean
		return limits.supported(p.device()) and count() > 0
	end, function(): Node
		return ui.column {
			id = `settings-at-limit-{p.harness}`,
			w_full = true,
			ds.Settings.Rule(),
			ds.Settings.Row {
				lead = ds.ProviderCard.disc(ds.Icon { name = "clock-circle", size = 16 }),
				label = ui.t("settings.providers.limits.label"),
				-- One sentence: what the choice does, and with more than one account, how to order them.
				description = function(): string
					local c = choice:get()
					local said = if CHOICES[c] then c else "ask"
					return ui.t(`settings.providers.limits.{said}_{if count() > 1 then "more" else "one"}`):get()
				end,
				control = ds.Select {
					value = choice,
					name = ui.t("settings.providers.limits.named", { name = p.name }),
					size = "sm",
					options = function(): { any }
						local out: { any } = {
							{ value = "ask", label = ui.t("settings.providers.limits.ask"):get() },
						}
						-- The next account needs one; a choice made before stays readable.
						if count() > 1 or choice:get() == "switch" then
							table.insert(out, { value = "switch", label = ui.t("settings.providers.limits.switch"):get() })
						end
						table.insert(out, { value = "wait", label = ui.t("settings.providers.limits.wait"):get() })
						return out
					end,
					on_change = function(v: any)
						local before = limits.policy(p.device(), p.harness).on_limit
						if v == before then
							return
						end
						limits.set(p.device(), p.harness, { on_limit = v }, function(ok: boolean)
							if not ok then
								choice:set(before)
								toast.show { title = ui.t("settings.providers.limits.couldnt_save", { name = p.name }):get(), tone = "danger" }
							end
						end)
					end,
				},
			},
		}
	end)
end

return M
