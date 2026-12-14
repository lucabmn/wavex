-- What the person uses Wavex for. The answer leaves out the steps they don't need and picks the team setup offers them.

local ds = require("@ds")
local Onboarding = ds.Onboarding
local state = require("./state")
local actions = require("./actions")

export type Props = { on_back: () -> (), on_continue: () -> () }

local ICONS: { [state.Purpose]: string } = {
	develop = "terminal",
	assistants = "inbox",
	team = "users-group-rounded",
}

local function unanswered(): boolean
	return next(state.purpose:get()) == nil
end

return function(props: Props): Node
	local rows: { Node } = {}
	for _, purpose in state.PURPOSES do
		local on = ui.use_state(state.purpose:peek()[purpose] == true)
		table.insert(rows, ds.Settings.Row {
			icon = ICONS[purpose] :: any,
			label = ui.t(`onboarding.purpose.{purpose}.label`),
			description = ui.t(`onboarding.purpose.{purpose}.description`),
			control = ds.Switch {
				value = on,
				label = ui.t(`onboarding.purpose.{purpose}.label`),
				on_change = function(chosen: boolean)
					state.set_purpose(purpose, chosen)
				end,
			},
		})
	end
	return Onboarding.Step {
		-- The first step of a run has nowhere to go back to.
		back = if actions.behind("purpose") then Onboarding.Back { on_click = props.on_back } else nil,
		aside = ui.show(unanswered, Onboarding.Quiet { label = ui.t("onboarding.skip_for_now") :: any, on_click = props.on_continue }),
		continue = {
			label = ui.t("common.continue") :: any,
			disabled = unanswered,
			on_click = props.on_continue,
		},
		Onboarding.Form {
			wide = true,
			title = ui.t("onboarding.purpose.title") :: any,
			body = ui.t("onboarding.purpose.body") :: any,
			ds.Settings.Group(rows :: any),
		},
	}
end
