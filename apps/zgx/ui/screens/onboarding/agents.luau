-- The team to start with: a chief, who is optional, and the agents the person's purpose asks for, each a switch (team.luau decides and makes them). Continue makes what is switched on, and nothing before it. Someone who has agents sees them and is offered no more.

local ds = require("@ds")
local roster = require("@account/roster")
local team = require("./team")
local tick = require("./tick")
local Onboarding = ds.Onboarding

export type Props = { on_back: () -> (), on_continue: () -> () }

local LEAD = 32

local function name(template: team.Template): string
	return ui.t(`agents.templates.{template}.name`):get()
end

-- What the step shows: the roster still on its way, the agents the person had, the ones just made, or the choice.
local function kind(): string
	if team.done() then
		return "made"
	elseif roster.now:get().state ~= "ready" then
		return "loading"
	end
	return if #team.had() > 0 then "have" else "pick"
end

local function choice(template: team.Template): Node
	local on = ui.use_state(team.picked(template))
	local function made(): boolean
		return team.made:get()[template] ~= nil
	end
	return ds.Settings.Row {
		label = ui.t(`agents.templates.{template}.name`),
		description = ui.t(`agents.templates.{template}.role`),
		truncate = true,
		lead = ds.Tile { label = name(template), hue = team.HUES[template], size = LEAD },
		badge = if template == "chief" then ds.Badge { ui.t("onboarding.agents.optional") } else nil,
		-- One that is made stays: asking again makes only the rest.
		control = ui.show(made, function(): Node
			return ui.row { shrink = 0, color = "$wavex.tone.success.ink", aria_hidden = true, ds.Icon { name = "check-circle", size = 16 } }
		end, ds.Switch {
			value = on,
			label = ui.t(`agents.templates.{template}.name`),
			on_change = function(picked: boolean)
				team.pick(template, picked)
			end,
		}),
	}
end

local function pick(): Node
	local rows: { Node } = {}
	for _, template in team.TEMPLATES do
		table.insert(rows, choice(template))
	end
	return ds.Settings.Group(rows :: any)
end

local function made(): Node
	local rows: { Node } = {}
	for _, template in team.TEMPLATES do
		if team.made:peek()[template] then
			table.insert(rows, ds.Settings.Row {
				label = ui.t(`agents.templates.{template}.name`),
				description = ui.t(`agents.templates.{template}.role`),
				truncate = true,
				lead = tick(),
			})
		end
	end
	return ds.Settings.Group(rows :: any)
end

local function by_id(a: roster.Agent): string
	return a.id
end

local function have(): Node
	local live = ui.computed(function(): { roster.Agent }
		local out: { roster.Agent } = {}
		for _, a in team.had() do
			if not a.archived then
				table.insert(out, if a.chief then 1 else #out + 1, a)
			end
		end
		return out
	end)
	return ds.Settings.Each(live, function(_a: roster.Agent, _i: number, now: State<roster.Agent>): Node
		return ds.Settings.Row {
			label = function(): string
				return now:get().name
			end,
			description = function(): string
				return now:get().role or ""
			end,
			truncate = true,
			lead = ds.Tile {
				label = function(): string?
					return now:get().name
				end,
				hue = function(): string?
					local icon = now:get().icon
					return if icon then icon.hue else nil
				end,
				size = LEAD,
			},
			badge = ui.show(function(): boolean
				return now:get().chief == true
			end, function(): Node
				return ds.Badge { ui.t("agents.templates.chief.name") }
			end),
		}
	end, { key = by_id })
end

local function body(k: string): Node
	if k == "loading" then
		return ds.Settings.Group {
			ds.SkeletonRow { lead = LEAD, title = 90, line = 190, trail = 40 },
			ds.SkeletonRow { lead = LEAD, title = 110, line = 220, trail = 40 },
			ds.SkeletonRow { lead = LEAD, title = 100, line = 170, trail = 40 },
		}
	elseif k == "have" then
		return have()
	elseif k == "made" then
		return made()
	end
	return pick()
end

return function(props: Props): Node
	local function settled(): boolean
		local k = kind()
		return k == "have" or k == "made"
	end
	return Onboarding.ScrollStep {
		back = Onboarding.Back { on_click = props.on_back },
		aside = ui.show(function()
			return not settled()
		end, Onboarding.Quiet { label = ui.t("onboarding.skip_for_now") :: any, on_click = props.on_continue }),
		continue = {
			label = function(): string
				if settled() then
					return ui.t("common.continue"):get()
				elseif team.busy:get() then
					return ui.t("onboarding.agents.creating"):get()
				elseif team.failed:get() then
					return ui.t("onboarding.try_again"):get()
				end
				return ui.t("onboarding.agents.create", { n = #team.picks() }):get()
			end,
			max_w = 260,
			disabled = function()
				return not settled() and (kind() == "loading" or team.busy:get() or not team.complete())
			end,
			on_click = function()
				if settled() then
					props.on_continue()
				else
					team.create()
				end
			end,
		},
		form = {
			measure = Onboarding.LIST_MEASURE,
			title = function(): string
				local k = kind()
				return if k == "have"
					then ui.t("onboarding.agents.title_have"):get()
					elseif k == "made" then ui.t("onboarding.agents.title_made"):get()
					else ui.t("onboarding.agents.title"):get()
			end :: any,
			body = function(): string
				local k = kind()
				local failed = team.failed:get()
				if k == "have" then
					return ui.t("onboarding.agents.body_have"):get()
				elseif k == "made" then
					return ui.t("onboarding.agents.body_made"):get()
				elseif k == "loading" then
					return ui.t("onboarding.agents.looking"):get()
				elseif failed then
					return ui.t("onboarding.agents.failed", { name = name(failed.template), says = failed.why }):get()
				end
				return ui.t("onboarding.agents.body"):get()
			end,
			tone = function(): string
				return if kind() == "pick" and team.failed:get() then "$wavex.tone.danger.ink" else "$text.secondary"
			end,
		},
		ui.presence(kind, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 140 }, exit = { opacity = 0, duration = 80 }, mode = "wait" }),
	}
end
