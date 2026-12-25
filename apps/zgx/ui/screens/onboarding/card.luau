local ds = require("@ds")
local Onboarding = ds.Onboarding
local CardActions = require("@ds/card_actions")
local api = require("@account/api")
local state = require("./state")

export type Props = {
	on_back: () -> (),
	on_continue: () -> (),
}

local Z = 0.6
local CARD_W, CARD_H = 300 * Z, 420 * Z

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
	-- It arrives once, then holds still: no drift for as long as the step is open, and no glow behind it.
	face.still = true
	state.card_dealt:set(true)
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
		h = Onboarding.CONTROL_H,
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
		-- A card that won't come is no reason to stay: the person goes on without it (on the welcome way there is no Back either).
		aside = ui.show(function(): boolean
			return failed:get() ~= nil
		end, Onboarding.Quiet { label = ui.t("onboarding.skip_for_now") :: any, on_click = props.on_continue }),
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
