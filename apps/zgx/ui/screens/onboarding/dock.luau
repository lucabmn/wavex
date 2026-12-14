-- The agent dock, shown and offered: a strip of the person's agents at the edge of the screen (src/dock.rs, ui/dock). It stays off unless the person turns it on here, and it opens with the main window setup ends in. Beside it, where the app can start at sign-in (screens/autostart), whether it does: the dock and the person's routines are there after a restart then. The step is only on a system that has a dock (state.luau).

local ds = require("@ds")
local Onboarding = ds.Onboarding
local state = require("./state")
local team = require("./team")
local autostart = require("@app/screens/autostart")

export type Props = { on_back: () -> (), on_continue: () -> () }

local dock = ui.shared("dock", { on = false, available = false } :: { on: boolean, available: boolean })

local FACE = 28
-- Who stands in the picture, top to bottom, and how each is doing: the team setup offers, in the states the dock tells apart at a glance.
local SHOWN: { { template: team.Template, status: ds.StatusKind } } = {
	{ template = "chief", status = "working" },
	{ template = "research", status = "input" },
	{ template = "developer", status = "idle" },
}

-- The dock as it stands on a screen: a picture, with nothing in it to press.
local function picture(): Node
	local faces: { Node } = {}
	for _, shown in SHOWN do
		table.insert(faces, ds.AgentCard.Face {
			size = FACE,
			name = function(): string
				return ui.t(`agents.templates.{shown.template}.name`):get()
			end,
			hue = function(): string?
				return team.HUES[shown.template]
			end,
			status = function(): ds.StatusKind
				return shown.status
			end,
		})
	end
	return ui.row {
		id = "onboarding-dock-picture",
		w_full = true,
		h = 124,
		shrink = 0,
		items = "center",
		justify = "end",
		rounded = "$radius.xl",
		bg = "$wavex.secondary.bg",
		role = "img",
		label = ui.t("onboarding.dock.picture"),
		ui.column {
			py = "$space.2",
			px = "$space.2",
			gap = "$space.2",
			items = "center",
			rounded = "$radius.xl",
			bg = "$wavex.menu.solid",
			border = 1,
			border_color = "$border",
			table.unpack(faces),
		},
	}
end

return function(props: Props): Node
	state.once_a_visit("dock", autostart.read)
	local shows = ui.use_state(dock:peek().on == true)
	local starts = ui.use_state(autostart.on:peek())
	-- The system wouldn't have the change: the row says so where it said what the switch does, until the next try.
	local refused = ui.use_state(false)
	-- The switches say what the host says: one that couldn't be turned goes back.
	ui.effect(function()
		local on = dock:get().on == true
		if on ~= shows:peek() then
			shows:set(on)
		end
	end)
	ui.effect(function()
		local on = autostart.on:get()
		if on ~= starts:peek() then
			starts:set(on)
		end
	end)
	local rows: { Node } = {
		ds.Settings.Row {
			label = ui.t("settings.general.dock.label"),
			description = ui.t("onboarding.dock.show"),
			control = ds.Switch {
				value = shows,
				label = ui.t("settings.general.dock.label"),
				on_change = function(on: boolean)
					ui.invoke("dock.set", on)
				end,
			},
		},
	}
	if autostart.AVAILABLE then
		table.insert(rows, ds.Settings.Row {
			label = ui.t("settings.general.autostart.label"),
			description = function(): string
				return if refused:get() then ui.t("settings.general.autostart.login_refused"):get() else ui.t("onboarding.dock.autostart"):get()
			end,
			control = ds.Switch {
				value = starts,
				label = ui.t("settings.general.autostart.label"),
				on_change = function(on: boolean)
					refused:set(false)
					autostart.set(on, function()
						refused:set(true)
					end)
				end,
			},
		})
	end
	return Onboarding.Step {
		back = Onboarding.Back { on_click = props.on_back },
		continue = { label = ui.t("common.continue") :: any, on_click = props.on_continue },
		Onboarding.Form {
			wide = true,
			title = ui.t("onboarding.dock.title") :: any,
			body = ui.t("onboarding.dock.body") :: any,
			picture(),
			ds.Settings.Group(rows :: any),
		},
	}
end
