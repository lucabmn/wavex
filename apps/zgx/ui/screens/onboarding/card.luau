local ds = require("@ds")
local Onboarding = ds.Onboarding
local CardActions = require("@ds/card_actions")
local card_scenes = require("@ds/card_scenes")
local api = require("@account/api")
local state = require("./state")

export type Props = {
	on_back: () -> (),
	on_continue: () -> (),
}

local Z = 0.6
local CARD_W, CARD_H = 300 * Z, 420 * Z

local GLOW_BLUR = 36
local GLOW_OUT = 40
local function glow(sky: string, w: number): Node
	local h = CARD_H + 2 * GLOW_OUT
	return ui.div {
		absolute = true,
		left = 0,
		right = 0,
		top = -GLOW_OUT,
		h = h,
		overflow = "hidden",
		fade_sides = { h / 2, w / 2, h / 2, w / 2 },
		pointer_events = "none",
		ui.div {
			w_full = true,
			h_full = true,
			blur = GLOW_BLUR,
			opacity = "$wavex.card.glow",
			ui.image { src = sky, w_full = true, h_full = true, fit = "cover" },
		},
	}
end

local function escape(s: string): string
	return (string.gsub(s, "[^%w%-%._~]", function(ch: string): string
		return string.format("%%%02X", string.byte(ch))
	end))
end

local function draft(card: api.Card): string
	local line = ui.t("onboarding.card.draft"):get()
	return `https://x.com/intent/post?text={escape(line)}&url={escape(api.link(card.username))}`
end

local function stage(card: api.Card): Node
	local face = api.member(card)
	face.arrive = not state.card_dealt:peek()
	state.card_dealt:set(true)
	local w = ui.theme.get("wavex.form.list") :: number
	return Onboarding.Form {
		wide = true,
		title = ui.t("onboarding.card.title") :: any,
		body = function()
			return ui.t("onboarding.card.body", { address = api.address(card.username) }):get()
		end,
		ui.row {
			w_full = true,
			h = CARD_H,
			relative = true,
			justify = "center",
			glow(card_scenes.layers(card.scene)[1].src, w),
			ui.div { zoom = Z, shrink = 0, ds.MemberCard(face :: any) },
		},
	}
end

return function(props: Props): Node
	local card = state.card
	local failed = ui.use_state(nil :: string?)
	local shared = ui.use_state("ready")
	local have = ui.computed(function(): boolean
		return card:get() ~= nil
	end)

	local asked = 0
	ui.on_cleanup(function()
		asked += 1
	end)
	local function load()
		asked += 1
		local this = asked
		failed:set(nil)
		local function fail(why: string?)
			if this == asked then
				failed:set(why or "failed")
			end
		end
		api.username():after(function(name: string?)
			if this ~= asked then
				return
			end
			if not name then
				fail("failed")
				return
			end
			api.card(name):after(function(c: api.Card?)
				if this ~= asked then
					return
				end
				if c then
					card:set(c)
				else
					fail("failed")
				end
			end, function(err: any)
				fail(err.message)
			end)
		end, function(err: any)
			fail(err.message)
		end)
	end
	if not card:peek() then
		load()
	end

	local share = ui.show(have, CardActions {
		state = shared,
		form = "glyphs",
		w = 156,
		h = ui.theme.get("control.height") :: number?,
		on_share = function()
			local c = card:peek()
			if c then
				ui.invoke("open_url", draft(c))
			end
		end,
		on_copy = function()
			local c = card:peek()
			if c then
				ui.clipboard.write(api.link(c.username))
			end
		end,
	})

	return Onboarding.Step {
		back = if state.welcome then nil else Onboarding.Back { on_click = props.on_back },
		middle = share,
		continue = {
			label = function()
				return if failed:get() then ui.t("onboarding.try_again"):get() else ui.t("common.continue"):get()
			end,
			on_click = function()
				if failed:peek() then
					load()
				else
					props.on_continue()
				end
			end,
		},
		ui.presence(have, function(there: boolean): Node
			local c = card:peek()
			if there and c then
				return stage(c)
			end
			return ui.show(function()
				return failed:get() ~= nil
			end, Onboarding.Form {
				title = ui.t("onboarding.card.failed_title") :: any,
				body = function()
					return ui.t("onboarding.card.failed_body", { says = api.says(failed:get()) }):get()
				end,
			})
		end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 240 }, exit = { opacity = 0, duration = 160 } }),
	}
end
