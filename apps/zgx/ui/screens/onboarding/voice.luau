-- Whether a call can be answered on this computer. Voice is Codex's realtime model, which Codex reaches with a ChatGPT sign-in and not with a key: the step says which of the two is missing and offers it. It starts no call.

local ds = require("@ds")
local agents = require("@account/agents")
local state = require("./state")
local card = require("./harness_card")
local tick = require("./tick")
local Onboarding = ds.Onboarding

export type Props = { on_back: () -> (), on_continue: () -> () }

local CODEX = "codex"

local function now(): agents.Now
	return agents.now:get() :: agents.Now
end

local function codex(): agents.Agent?
	for _, a in now().list do
		if a.id == CODEX then
			return a
		end
	end
	return nil
end

local function chatgpt(a: agents.Agent): agents.Account?
	for _, account in a.accounts do
		if not (account :: any).key then
			return account
		end
	end
	return nil
end

local function kind(): string
	local s = now().state
	if s == "looking" or s == "unavailable" then
		return s
	end
	local a = codex()
	if not a or not a.installed then
		return "install"
	end
	return if chatgpt(a) then "ready" else "sign_in"
end

local function ready(): boolean
	return kind() == "ready"
end

local function by_id(a: agents.Agent): string
	return a.id
end

-- Codex alone, as a list: a card and an install row each follow the one row they are given.
local function codex_rows(): { agents.Agent }
	local a = codex()
	return if a then { a } else {}
end

local function body(k: string): Node
	if k == "looking" then
		return ds.ProviderCard.Loading()
	elseif k == "unavailable" then
		return ds.ProviderCard.Unavailable(function()
			return ui.t("onboarding.providers.this_mac"):get()
		end, agents.load)
	elseif k == "ready" then
		return ds.Settings.Group {
			ds.Settings.Row {
				label = ui.t("onboarding.voice.ready.label"),
				description = function(): string
					local a = codex()
					local account = if a then chatgpt(a) else nil
					return ui.t("onboarding.voice.ready.description", { account = if account then account.email else "" }):get()
				end,
				truncate = true,
				lead = tick(),
			},
		}
	elseif k == "install" then
		-- No Codex known here, not even one to install: the line above says so, and no empty list sits under it.
		return ui.show(function(): boolean
			return #codex_rows() > 0
		end, ds.Settings.Group {
			ui.each(ui.computed(codex_rows), function(_a: agents.Agent, _i: number, row: State<agents.Agent>): Node
				local a = row:peek()
				return ds.ProviderCard.InstallRow({ name = a.name, mark = a.mark or "", manual = not a.can_install }, function()
					return row:get().installing
				end, function()
					agents.install(a.id)
				end)
			end, { key = by_id, w_full = true }),
		})
	end
	return ui.each(ui.computed(codex_rows), function(_a: agents.Agent, _i: number, row: State<agents.Agent>): Node
		return card(row)
	end, { key = by_id, w_full = true })
end

return function(props: Props): Node
	state.once_a_visit("voice", agents.load)
	return Onboarding.ScrollStep {
		back = Onboarding.Back { on_click = props.on_back },
		aside = ui.show(function()
			return not ready()
		end, Onboarding.Quiet { label = ui.t("onboarding.skip_for_now") :: any, on_click = props.on_continue }),
		continue = {
			label = ui.t("common.continue") :: any,
			disabled = function()
				return not ready()
			end,
			on_click = props.on_continue,
		},
		form = {
			measure = Onboarding.LIST_MEASURE,
			title = ui.t("onboarding.voice.title") :: any,
			body = function(): string
				return ui.t(`onboarding.voice.body.{kind()}`):get()
			end,
		},
		ui.presence(kind, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 140 }, exit = { opacity = 0, duration = 80 }, mode = "wait" }),
	}
end
