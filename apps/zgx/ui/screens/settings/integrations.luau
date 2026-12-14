-- Settings → Integrations: the person's accounts in other services (SharePoint, Outlook, …), connected here so their agents can work there as them. Signing in happens in the browser; this page waits for it.

local ds = require("@ds")
local toast = require("@ds/toast")
local integrations = require("@account/integrations")
local apps = require("@app/screens/integration_apps")
local search = require("@app/screens/settings/search")

local M = {}

M.ID = "integrations"
M.TITLE = "Integrations"

search.index(M.ID, ui.t("settings.integrations.title"), ui.t("settings.integrations.terms"), {
	{ key = "apps", title = ui.t("settings.integrations.apps"), terms = ui.t("settings.integrations.terms") },
})

local removing = ui.state("settings_integrations_removing", nil :: integrations.App?)
local removing_open = ui.state("settings_integrations_removing_open", false)
local removing_busy = ui.state("settings_integrations_removing_busy", false)

local function disconnect()
	local a = removing:peek()
	if not a or not a.connection or removing_busy:peek() then
		return
	end
	removing_busy:set(true)
	integrations.disconnect(a.connection.id):after(function()
		removing_busy:set(false)
		removing_open:set(false)
		integrations.load()
	end, function(err: any)
		removing_busy:set(false)
		removing_open:set(false)
		toast.show { title = ui.t("settings.integrations.disconnect_failed"):get(), body = apps.why(err), tone = "danger" }
	end)
end

function M.view(): Node
	ui.on_mount(integrations.load)
	apps.watch()
	return ui.column {
		w_full = true,
		items = "center",
		ds.Settings.Page {
			title = ui.t("settings.integrations.title"),
			description = ui.t("settings.integrations.description"),
			search.anchor(
				"apps",
				ds.Settings.Section {
					title = ui.t("settings.integrations.apps"),
					description = ui.t("settings.integrations.agents_note"),
					ui.presence(apps.kind, function(shown: string): Node
						if shown == "loading" then
							return apps.Loading()
						elseif shown == "failed" then
							return apps.Failed()
						elseif shown == "unavailable" then
							return ds.EmptyState {
								icon = "plug-circle",
								title = ui.t("settings.integrations.unavailable_title"),
								body = ui.t("settings.integrations.unavailable_body"),
								size = "sm",
							}
						end
						return apps.List {
							on_disconnect = function(a: integrations.App)
								removing:set(a)
								removing_open:set(true)
							end,
						}
					end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 120 }, exit = { opacity = 0, duration = 60 }, mode = "wait" }),
				}
			),
		},
		ds.Dialog {
			open = removing_open,
			title = (function(): string
				local a = removing:get()
				return ui.t("settings.integrations.disconnect_title", { name = if a then a.name else "" }):get()
			end) :: any,
			body = ui.t("settings.integrations.disconnect_body"),
			tone = "danger",
			size = "sm",
			confirm = {
				label = ui.t("settings.integrations.disconnect"),
				keep_open = true,
				busy = function(): boolean
					return removing_busy:get()
				end,
				on_click = disconnect,
			},
		},
	}
end

return M
