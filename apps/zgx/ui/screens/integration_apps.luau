-- The apps a person can connect (SharePoint, Outlook, …), as rows with each one's standing and its way in. Settings → Integrations and setup's Integrations step both list them. Signing in happens in the browser; whoever shows the rows asks for them as it opens (`integrations.load`) and calls `watch` to hear when a sign-in went through.

local ds = require("@ds")
local toast = require("@ds/toast")
local integrations = require("@account/integrations")

local M = {}

-- How long after starting a sign-in the rows keep asking whether it went through.
local WAIT = 300
local ASK_EVERY = 4000

local waiting_until = ui.state("integration_apps_waiting_until", 0)

function M.why(err: any): string
	local word = if type(err) == "string" then err elseif type(err) == "table" or type(err) == "userdata" then err.message else nil
	if word == "offline" or word == "closed" then
		return ui.t("settings.engine.offline"):get()
	elseif type(word) == "string" and word ~= "" then
		return word
	end
	return ui.t("common.something_went_wrong"):get()
end

local function standing(a: integrations.App): string
	return if a.connection then a.connection.state else "none"
end

local function connect(a: integrations.App, busy: State<boolean>)
	if busy:peek() then
		return
	end
	busy:set(true)
	integrations.connect(a.id):after(function(url: string)
		busy:set(false)
		waiting_until:set(os.time() + WAIT)
		ui.invoke("open_url", url)
		integrations.load()
	end, function(err: any)
		busy:set(false)
		toast.show { title = ui.t("settings.integrations.connect_failed"):get(), body = M.why(err), tone = "danger" }
	end)
end

-- What there is to show: the apps, that there are none here, or how asking for them is going.
function M.kind(): string
	local now = integrations.now:get()
	if now.state == "failed" then
		return "failed"
	elseif now.state ~= "ready" then
		return "loading"
	end
	return if now.available then "apps" else "unavailable"
end

-- Asks for the apps again while a sign-in is under way in the browser, and when the person comes back to the window.
function M.watch()
	ui.every(ASK_EVERY, function()
		if os.time() < waiting_until:peek() then
			integrations.load()
		end
		return true
	end)
	-- Coming back is what counts: whoever shows the rows asked for them as it opened.
	local was: boolean? = nil
	ui.effect(function()
		local active = ui.window.active:get()
		if was == false and active and integrations.now:peek().state == "ready" then
			integrations.load()
		end
		was = active
	end)
end

function M.Loading(): Node
	return ui.column {
		w_full = true,
		label = ui.t("common.loading"),
		live = "polite",
		ds.Settings.Group {
			ds.SkeletonRow { title = 110, line = 180, trail = 72 },
			ds.SkeletonRow { title = 90, line = 160, trail = 72 },
		},
	}
end

function M.Failed(): Node
	return ds.Callout {
		tone = "warning",
		title = ui.t("settings.integrations.failed_title") :: any,
		body = function(): string
			return M.why(integrations.now:get().error)
		end,
		action = { label = ui.t("common.retry") :: any, on_click = integrations.load },
	}
end

export type ListProps = {
	-- Offered on a connected app. Without it a connected app only says so.
	on_disconnect: ((app: integrations.App) -> ())?,
}

function M.List(props: ListProps): Node
	local on_disconnect = props.on_disconnect
	local list = ui.computed(function(): { integrations.App }
		return integrations.now:get().apps
	end)
	local function app_row(_a: integrations.App, _i: number, now: State<integrations.App>): Node
		local id = now:peek().id
		local busy = ui.state(`integration_apps_busy_{id}`, false)
		local function state(): string
			return standing(now:get())
		end
		local function start(label: string): Node
			return ds.Button {
				ui.t(`settings.integrations.{label}`) :: any,
				tone = "primary",
				size = "sm",
				busy = busy,
				on_click = function()
					connect(now:peek(), busy)
				end,
			}
		end
		return ds.Settings.Row {
			label = function(): string
				return now:get().name
			end,
			description = function(): string
				return ui.t(`settings.integrations.state.{state()}`):get()
			end,
			control = ui.switch(state, {
				none = start("connect"),
				pending = start("sign_in"),
				broken = start("reconnect"),
				connected = if on_disconnect
					then ds.Button {
						ui.t("settings.integrations.disconnect") :: any,
						tone = "secondary",
						size = "sm",
						on_click = function()
							on_disconnect(now:peek())
						end,
					}
					else ui.row {
						shrink = 0,
						color = "$wavex.tone.success.ink",
						aria_hidden = true,
						ds.Icon { name = "check-circle", size = 16 },
					},
			}),
		}
	end
	return ds.Settings.Each(list, app_row, {
		key = function(a: integrations.App): string
			return a.id
		end,
	})
end

return M
