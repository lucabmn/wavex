-- A terminal tab: a shell on the session's device, in its folder, through the engine's terminal calls (src/terminal.rs), drawn by zgx's terminal.

local ds = require("@ds")
local state = require("@app/screens/panel/state")
local api = require("@app/screens/panel/terminal_api")
local files_paths = require("@app/screens/files/paths")
local BoxAway = require("@app/screens/chat/box_away")
local ActionRuns = require("@app/screens/panel/action_runs")

type Tab = state.Tab

local M = {}

local target_of = files_paths.target_of

local function session_of(tab_id: string): any?
	local ok, t = pcall(api.term, tab_id)
	return if ok then t else nil
end

function M.title(tab: Tab): string?
	local t = session_of(tab.id)
	if not t then
		return nil
	end
	local ok, title = pcall(function()
		return t.title
	end)
	return if ok and type(title) == "string" and title ~= "" then title else nil
end

function M.closing(tab: Tab, done: (boolean) -> ())
	if not tab.terminal then
		done(false)
		return
	end
	api.status(tab.terminal, tab.device):after(function(s: any)
		done(s ~= nil and s.busy == true)
	end, function()
		done(true)
	end)
end

function M.close(tab: Tab)
	local t = session_of(tab.id)
	if t then
		pcall(function()
			t:close()
		end)
	end
	if tab.terminal then
		api.close(tab.terminal, tab.device):after(function() end, function() end)
	end
end

export type Props = { key: string, tab: string, project: any?, session: any?, [any]: any }

M.Terminal = ui.component(function(props: Props): Node
	local key, id = props.key, props.tab
	local function tab(): Tab?
		state.of(key)
		return state.find(key, id)
	end
	local failed = ui.use_state(nil :: { key: string?, text: string? }?)
	-- The action this tab was made for, until its terminal is there.
	local function action(): any
		local t = tab()
		return if t and t.run and not t.command then t.run else nil
	end
	-- A shell can't open in a Box that doesn't run; it opens by itself once the Box does.
	local function box_away(): boolean
		local t = tab()
		return t ~= nil and not t.run and not t.command and BoxAway.said(target_of(props.project, props.session)) ~= nil
	end
	local function open()
		local t0 = tab()
		if t0 and not t0.command then
			local target = target_of(props.project, props.session)
			if not target and (string.sub(key, 1, 5) == "page:" or key == state.NO_PROJECT) then
				target = { chat = key }
			end
			if not target then
				failed:set({ key = "panel.terminal.no_session" })
			else
				local function fail(err: any)
					local m = if type(err) == "table" and err.message then tostring(err.message) else tostring(err)
					if m == "offline" then
						failed:set({ key = "panel.terminal.offline" })
					elseif string.find(string.lower(m), "unknown method", 1, true) then
						failed:set({ key = "panel.terminal.update" })
					else
						failed:set({ text = m })
					end
				end
				local known = t0.terminal
				if known then
					api.command(known, target.device):after(function(command: string)
						state.set_terminal(key, id, known, target.device, command)
					end, fail)
				else
					api.start(target):after(function(r: any)
						state.set_terminal(key, id, nil, target.device, r.command, r.claim)
						api.claimed(r.claim):after(function(terminal: string)
							local now = state.find(key, id)
							if now then
								state.set_terminal(key, id, terminal, now.device, now.command)
								api.command(terminal, target.device):after(function(command: string)
									local still = state.find(key, id)
									if still then
										state.set_terminal(key, id, terminal, still.device, command)
									end
								end, function() end)
							else
								api.close(terminal, target.device):after(function() end, function() end)
							end
						end, function() end)
					end, fail)
				end
			end
		end
	end
	local slow = ui.use_state(false)
	if action() then
		ui.after(1000, function()
			slow:set(true)
		end)
	end
	local opened = false
	ui.effect(function()
		if not box_away() and not opened then
			opened = true
			local run = action()
			if run then
				ui.after(0, function()
					ActionRuns.look(key, id, run)
				end)
			else
				ui.after(0, open)
			end
		end
	end)
	local function kind(): string
		local run = action()
		if run then
			return if ActionRuns.failure(id) then "action-failed" elseif ActionRuns.starting(run) then "action-box" else "action"
		elseif box_away() then
			return "box"
		elseif failed:get() then
			return "failed"
		end
		local t = tab()
		return if t and t.command then "ready" else "opening"
	end
	return ui.column {
		id = `panel-terminal-{id}`,
		w_full = true,
		grow = 1,
		min_h = 0,
		ui.presence(kind, function(which: string): Node
			local t0 = tab()
			local name = if t0 then t0.title or "" else ""
			if which == "action" then
				-- Most are there at once; only one that takes longer says what it waits for.
				return ui.column {
					w_full = true,
					grow = 1,
					min_h = 0,
					ui.show(slow, ds.EmptyState {
						icon = "terminal",
						size = "sm",
						fill = true,
						title = ui.t("panel.terminal.action_starting", { name = name }) :: any,
					}),
				}
			elseif which == "action-box" then
				return ds.EmptyState {
					icon = "terminal",
					size = "sm",
					fill = true,
					title = ui.t("chat.box.starting") :: any,
					body = ui.t("panel.terminal.action_then", { name = name }) :: any,
				}
			elseif which == "action-failed" then
				local why = ActionRuns.failure(id)
				return ds.EmptyState {
					icon = "terminal",
					size = "sm",
					fill = true,
					title = ui.t("panel.terminal.action_failed", { name = name }) :: any,
					body = (if why and why ~= "" then why else nil) :: any,
					action = {
						label = ui.t("chat.box.retry") :: any,
						on_click = function()
							local run = action()
							if run then
								ActionRuns.again(key, id, run)
							end
						end,
					},
				}
			elseif which == "box" then
				return BoxAway.View {
					icon = "terminal",
					target = function(): any
						return target_of(props.project, props.session)
					end,
				}
			elseif which == "failed" then
				local why = failed:peek()
				return ds.EmptyState {
					icon = "terminal",
					size = "sm",
					fill = true,
					title = ui.t("panel.terminal.failed") :: any,
					body = (if why and why.key then ui.t(why.key) else (if why then why.text else nil) or "") :: any,
					-- The device may answer again (it was offline, or busy): asking again needs no new tab.
					action = if why and why.key == "panel.terminal.no_session"
						then nil
						else {
							label = ui.t("common.retry") :: any,
							on_click = function()
								failed:set(nil)
								open()
							end,
						},
				}
			elseif which == "opening" then
				return ui.column { w_full = true, grow = 1 }
			end
			local t = tab() :: Tab
			local term = api.term(id, {
				command = t.command,
				cwd = "~",
			})
			ui.on_cleanup(state.focuser(props.key, id, function()
				if term and term.focus then
					term:focus()
				end
			end))
			return ui.column {
				w_full = true,
				grow = 1,
				min_h = 0,
				px = "$space.2",
				pt = "$space.2",
				api.view {
					term = term,
					label = ui.t("panel.terminal.label"),
					relative = true,
					w_full = true,
					grow = 1,
					min_h = 0,
				},
			}
		end, { w_full = true, grow = 1, min_h = 0 }),
	}
end)

return M
