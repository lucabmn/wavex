local state = require("./state")

local NAMES: { [string]: Message } = {
	signin = ui.t("onboarding.route.signin"),
	appearance = ui.t("onboarding.route.appearance"),
	purpose = ui.t("onboarding.route.purpose"),
	username = ui.t("onboarding.route.username"),
	card = ui.t("onboarding.route.card"),
	org = ui.t("onboarding.route.org"),
	invite = ui.t("onboarding.route.invite"),
	github = ui.t("onboarding.route.github"),
	providers = ui.t("onboarding.route.providers"),
	voice = ui.t("onboarding.route.voice"),
	integrations = ui.t("onboarding.route.integrations"),
	agents = ui.t("onboarding.route.agents"),
	dock = ui.t("onboarding.route.dock"),
	done = ui.t("onboarding.route.done"),
}

return function(): { [string]: any }
	return {
		steps = state.order,
		current = function(): string?
			return state.step:get()
		end,
		label = function(id: string): string
			local name = NAMES[id]
			return if name then name:get() else id
		end,
		note = ui.t("onboarding.route.note"),
	}
end
