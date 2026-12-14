local ds = require("@ds")
local agents = require("@account/agents")
local state = require("./state")
local card = require("./harness_card")
local Onboarding = ds.Onboarding

export type Props = { on_back: () -> (), on_continue: () -> () }

local function now(): agents.Now
	return agents.now:get() :: agents.Now
end

local function shown(): { agents.Agent }
	local out = {}
	for _, a in now().list do
		if a.mark then
			table.insert(out, a)
		end
	end
	return out
end

local function installed(): { agents.Agent }
	local out = {}
	for _, a in shown() do
		if a.installed then
			table.insert(out, a)
		end
	end
	return out
end

local function by_id(a: agents.Agent): string
	return a.id
end

local function kind(): string
	local s = now().state
	if s == "looking" or s == "unavailable" then
		return s
	end
	return if #installed() == 0 then "install" else "found"
end

local function checked(): boolean
	local k = kind()
	return k == "install" or k == "unavailable"
end

local function cards(): Node
	return ui.column {
		w_full = true,
		gap = "$space.4",
		ui.each(ui.computed(installed), function(_a: agents.Agent, _i: number, row: State<agents.Agent>): Node
			return card(row)
		end, { key = by_id }),
	}
end

local function install(): Node
	local function top(): string?
		local list = shown()
		return if list[1] then list[1].id else nil
	end
	return ds.Settings.Group {
		ui.column {
			w_full = true,
			ui.each(ui.computed(shown), function(_a: agents.Agent, _i: number, row: State<agents.Agent>): Node
				local a = row:peek()
				return ui.column {
					w_full = true,
					ui.show(function()
						return top() ~= a.id
					end, ds.Settings.Rule()),
					ds.ProviderCard.InstallRow({ name = a.name, mark = a.mark :: string, manual = not a.can_install }, function()
						return row:get().installing
					end, function()
						agents.install(a.id)
					end),
				}
			end, { key = by_id }),
		},
	}
end

local function body(k: string): Node
	if k == "looking" then
		return ds.ProviderCard.Loading()
	elseif k == "unavailable" then
		return ds.ProviderCard.Unavailable(function()
			return ui.t("onboarding.providers.this_mac"):get()
		end, agents.load)
	elseif k == "install" then
		return install()
	end
	return cards()
end

return function(props: Props): Node
	state.once_a_visit("agents", agents.load)
	return Onboarding.ScrollStep {
		back = Onboarding.Back { on_click = props.on_back },
		aside = ui.show(checked, Onboarding.Quiet { label = ui.t("onboarding.skip_for_now") :: any, on_click = props.on_continue }),
		continue = {
			label = ui.t("common.continue") :: any,
			disabled = function()
				return kind() == "looking" or checked()
			end,
			on_click = props.on_continue,
		},
		form = {
			measure = Onboarding.LIST_MEASURE,
			title = function()
				local k = kind()
				return if k == "install" then ui.t("onboarding.providers.title_install"):get() else ui.t("onboarding.providers.title"):get()
			end :: any,
			body = function()
				local k = kind()
				if k == "looking" then
					return ui.t("onboarding.providers.looking"):get()
				elseif k == "unavailable" then
					return ui.t("onboarding.providers.unavailable"):get()
				elseif k == "install" then
					return ui.t("onboarding.providers.none"):get()
				end
				return ui.t("onboarding.providers.found", { n = #installed() }):get()
			end,
		},
		ui.presence(kind, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 140 }, exit = { opacity = 0, duration = 80 }, mode = "wait" }),
	}
end
