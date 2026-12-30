-- A project's worktree environment and a chat's preparation line, made-up data only.
-- Commands: `environment.open`, `environment.open_empty`, `environment.open_unread`,
-- `environment.open_offline`, `environment.preparing`,
-- `environment.unfolded`, `environment.failed`, `environment.ready`, `environment.old_device`,
-- `theme_light`. Every write is only heard (`environment_fixture.heard`); nothing reaches an engine.

local ds = require("@ds")
ds.setup()
local sessions = require("@account/sessions")
local env = require("@account/environment")
local Environment = require("@app/screens/panel/environment")
local Line = require("@app/screens/chat/environment")

local heard = ui.state("environment_fixture.heard", {} :: { string })
local saved = ui.state("environment_fixture.saved", nil :: any)
local width = ui.state("environment_fixture.width", 0)
-- full | empty | unread | offline
local kept = ui.state("environment_fixture.kept", "full")

local function hear(what: string)
	heard:push(what)
end

local function settled(value: any, err: any?): any
	return {
		after = function(_self: any, done: ((any) -> ())?, failed: ((any) -> ())?)
			if err ~= nil then
				if failed then
					failed(err)
				end
			elseif done then
				done(value)
			end
		end,
	}
end

local function devices(on: boolean)
	local now = table.clone(sessions.now:peek()) :: any
	now.devices = {
		{ id = "studio", name = "Studio", platform = "macos", here = true, online = true, environment = on },
	}
	sessions.now:set(now)
end
devices(true)

local KEPT = {
	copy = { ".env", "apps/web/.env.local", "certs/dev.pem" },
	startup = {
		{ id = "s-install", title = "Install", command = "pnpm install --frozen-lockfile", ready = { kind = "exit" } },
		{ id = "s-db", title = "Database", command = "docker compose up db", ready = { kind = "port", port = 5432 } },
		{ id = "s-web", title = "Dev server", command = "pnpm --filter web dev", ready = { kind = "output", text = "ready in" } },
	},
	waitForReady = true,
	timeoutSeconds = 600,
}
local SUGGESTED = {
	{ path = ".env", bytes = 812 },
	{ path = "apps/web/.env.local", bytes = 2310 },
	{ path = "apps/api/.env.test", bytes = 164 },
}

;(env :: any).get = function(space: string): any
	hear(`get:{space}`)
	local k = kept:peek()
	if k == "unread" then
		return settled(nil, { message = "unsupported" })
	elseif k == "offline" then
		return settled(nil, { message = "offline" })
	end
	return settled(if k == "empty" then { copy = {}, startup = {}, waitForReady = true, timeoutSeconds = 300 } else KEPT)
end
;(env :: any).suggest = function(space: string): any
	hear(`suggest:{space}`)
	return settled({ copy = if kept:peek() == "empty" then {} else SUGGESTED })
end
;(env :: any).set = function(space: string, _device: string?, e: any): any
	hear(`set:{space}`)
	saved:set(e)
	return settled(e)
end
;(env :: any).resolve = function(chat: string, _device: string?, action: string): any
	hear(`resolve:{chat}:{action}`)
	return settled(nil)
end
;(env :: any).watch = function(chat: string, _device: string?, stop: boolean?)
	hear(if stop then `unwatch:{chat}` else `watch:{chat}`)
end

local CONTEXT = { space = "atlas", device = "studio", slot = "studio|atlas" }

local function steps(failed: boolean): { any }
	return {
		{ id = "copy", title = "Copy 3 files", state = "ready" },
		{ id = "setup", title = "Setup command", state = "ready", terminalId = "t-setup" },
		{ id = "s-install", title = "Install", state = if failed then "ready" else "running", terminalId = "t-install", detail = if failed then nil else "Resolving packages" },
		{
			id = "s-db",
			title = "Database",
			state = if failed then "failed" else "waiting",
			terminalId = if failed then "t-db" else nil,
			detail = if failed then "Port 5432 didn't open within 10 min" else nil,
		},
		{ id = "s-web", title = "Dev server", state = "waiting" },
	}
end

local function line(state: string?, failed: boolean?)
	if not state then
		env.chat_now:set(nil)
		return
	end
	env.chat_now:set({ chat = "c-fix", state = state, steps = steps(failed == true) } :: any)
end

ui.command { id = "theme_light", title = "Light theme", run = function()
	ui.theme.follow_system(false)
	ui.theme.current:set("wavex-light")
end }
ui.command { id = "environment.open", title = "Open the environment", run = function()
	kept:set("full")
	Environment.open(CONTEXT :: any)
end }
ui.command { id = "environment.open_empty", title = "Open an environment not set up", run = function()
	kept:set("empty")
	Environment.open(CONTEXT :: any)
end }
ui.command { id = "environment.open_unread", title = "Open an environment that can't be read", run = function()
	kept:set("unread")
	Environment.open(CONTEXT :: any)
end }
ui.command { id = "environment.open_offline", title = "Open an environment whose computer is offline", run = function()
	kept:set("offline")
	Environment.open(CONTEXT :: any)
end }
ui.command { id = "environment.preparing", title = "Preparing", run = function()
	line("preparing")
end }
ui.command { id = "environment.unfolded", title = "Preparing, steps shown", run = function()
	line("preparing")
	Line.unfold("c-fix", true)
end }
ui.command { id = "environment.failed", title = "Failed", run = function()
	line("failed", true)
end }
ui.command { id = "environment.ready", title = "Ready", run = function()
	line("ready")
end }
-- Ready, with two steps left out and why.
local function skipped()
	env.chat_now:set({ chat = "c-fix", state = "ready", steps = {
		{ id = "copy", title = "Copy 2 files", state = "skipped", detail = ".env isn't ignored on this branch, so it wasn't copied." },
		{ id = "setup", title = "Setup command", state = "ready", terminalId = "t-setup" },
		{ id = "s-web", title = "Dev server", state = "skipped", detail = "Only a person or an agent with full access can start project commands." },
	} } :: any)
end
-- The chat the composer belongs to: another one, and back.
local open_chat = ui.state("environment_fixture.chat", "c-fix")
ui.command { id = "environment.skipped", title = "Ready, two steps skipped", run = skipped }
ui.command { id = "environment.skipped_unfolded", title = "Ready, two steps skipped, shown", run = function()
	skipped()
	Line.unfold("c-fix", true)
end }
ui.command { id = "environment.other_chat", title = "Another chat", run = function()
	open_chat:set("c-other")
	env.chat_now:set(nil)
end }
ui.command { id = "environment.back", title = "Back to the chat, its steps said again", run = function()
	open_chat:set("c-fix")
	skipped()
end }
ui.command { id = "environment.old_device", title = "A computer that doesn't prepare worktrees", run = function()
	devices(false)
	line(nil)
end }

return ui.presence(function(): string
	return tostring(width:get())
end, function(): Node
	local w = width:peek()
	return ui.column {
		id = "root",
		w_full = true,
		h_full = true,
		items = "center",
		bg = "$wavex.window",
		ui.column {
			w = if w > 0 then ui.raw(w, "a narrow window's page") else nil,
			w_full = w == 0,
			h_full = true,
			max_w = ui.raw(760, "the chat's column"),
			px = "$space.6",
			py = "$space.6",
			gap = "$space.6",
			ui.column {
				id = "fixture-panel",
				w_full = true,
				max_w = ui.raw(320, "the side panel"),
				gap = "$wavex.list.gap",
				Environment.Row { context = function(): any
					return CONTEXT
				end },
			},
			ui.div { grow = 1 },
			ui.column {
				id = "fixture-composer",
				w_full = true,
				Line.Line { chat = function(): string?
					return open_chat:get()
				end, device = function(): string?
					return "studio"
				end },
				ui.row {
					w_full = true,
					h = 96,
					px = "$space.4",
					py = "$space.3",
					rounded = "$wavex.composer.radius",
					border = 1,
					border_color = "$wavex.composer.edge",
					bg = "$surface.raised",
					ds.Text { "Message the agent", style = "body", tone = "tertiary" },
				},
			},
		},
	}
end, { w_full = true, h_full = true })
