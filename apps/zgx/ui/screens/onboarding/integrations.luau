-- The accounts in other services the person can connect for their agents, right from setup. The rows are the ones Settings → Integrations shows. Where there are none (signed out, or a server without them) the step says so and lets the person on.

local ds = require("@ds")
local integrations = require("@account/integrations")
local apps = require("@app/screens/integration_apps")
local state = require("./state")
local Onboarding = ds.Onboarding

export type Props = { on_back: () -> (), on_continue: () -> () }

local function connected(): boolean
	for _, a in integrations.now:get().apps do
		if a.connection and a.connection.state == "connected" then
			return true
		end
	end
	return false
end

-- Nothing is left to do here: an app is connected, or there is none to connect.
local function settled(): boolean
	return apps.kind() == "unavailable" or connected()
end

local function body(kind: string): Node
	if kind == "loading" then
		return apps.Loading()
	elseif kind == "failed" then
		return apps.Failed()
	elseif kind == "unavailable" then
		local signed_out = state.path:peek() ~= "signed_in"
		return ds.Callout {
			tone = "neutral",
			title = (if signed_out then ui.t("onboarding.integrations.signed_out.title") else ui.t("onboarding.integrations.none.title")) :: any,
			body = (if signed_out then ui.t("onboarding.integrations.signed_out.body") else ui.t("onboarding.integrations.none.body")) :: any,
		}
	end
	-- Disconnecting is Settings' to offer: here a connected app only says so.
	return apps.List {}
end

return function(props: Props): Node
	-- Once a visit, so a reload of the window asks for nothing again.
	state.once_a_visit("integrations", integrations.load)
	apps.watch()
	return Onboarding.ScrollStep {
		back = Onboarding.Back { on_click = props.on_back },
		aside = ui.show(function()
			return not settled()
		end, Onboarding.Quiet { label = ui.t("onboarding.skip_for_now") :: any, on_click = props.on_continue }),
		continue = {
			label = ui.t("common.continue") :: any,
			disabled = function()
				return not settled()
			end,
			on_click = props.on_continue,
		},
		form = {
			measure = Onboarding.LIST_MEASURE,
			title = ui.t("onboarding.integrations.title") :: any,
			body = ui.t("onboarding.integrations.body") :: any,
		},
		ui.presence(apps.kind, body, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" }),
	}
end
