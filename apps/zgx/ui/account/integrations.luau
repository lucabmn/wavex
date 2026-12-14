-- The person's accounts in other services (src/integrations.rs): what can be connected and what is, and the tool runs that wait for their yes.

local M = {}

export type Connection = { id: string, state: "connected" | "pending" | "broken" }
export type App = { id: string, name: string, connection: Connection?, allowed: boolean? }
-- `available` is false where there are no integrations at all: signed out, a local workspace, a server without them.
export type Now = { state: "idle" | "loading" | "ready" | "failed", available: boolean, apps: { App }, error: string? }

export type Line = { field: string, value: string }
-- A tool that changes something, waiting for the person. `at` is seconds, as `os.time` counts them.
export type Request = {
	id: string,
	app: string,
	appName: string,
	tool: string,
	title: string,
	lines: { Line },
	reason: string?,
	chatId: string?,
	byAgentId: string?,
	status: "pending" | "approved" | "declined" | "failed",
	error: string?,
	at: number?,
}
export type Requests = { requests: { Request } }

M.requests = ui.shared("integrations.requests", { requests = {} } :: Requests)
M.now = ui.state("integrations_now", { state = "idle", available = false, apps = {} } :: Now)

-- Asks the engine again. What is shown stays until the answer is in, so a page doesn't blink while it waits.
function M.load()
	local was = M.now:peek()
	if was.state == "idle" or was.state == "failed" then
		M.now:set { state = "loading", available = false, apps = {} }
	end
	ui.call("integrations.list"):after(function(listed: any)
		M.now:set { state = "ready", available = listed.available == true, apps = listed.apps or {} }
	end, function(err: any)
		M.now:set { state = "failed", available = false, apps = {}, error = tostring(err) }
	end)
end

function M.app(id: string): App?
	for _, a in M.now:get().apps do
		if a.id == id then
			return a
		end
	end
	return nil
end

-- Starts connecting; the answer is the page the person signs in on.
function M.connect(app: string): any
	return ui.call("integrations.connect", { app = app })
end

function M.disconnect(id: string): any
	return ui.call("integrations.disconnect", { id = id })
end

function M.answer(id: string, approve: boolean): any
	return ui.call("integrations.answer", { id = id, approve = approve })
end

return M
