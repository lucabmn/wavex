-- A project action on its way to its terminal. It is kept apart from the tab's view: a view comes and goes as the person looks elsewhere, and each coming would run the action once more.

local boxes = require("@account/boxes")
local state = require("@app/screens/panel/state")
local home_api = require("@app/screens/panel/home_api")
local api = require("@app/screens/panel/terminal_api")

local M = {}

-- `device` is the computer that keeps the project's actions; `box` is where one runs when the chat is in a Box.
export type Run = { space: string, device: string?, box: string?, chat: string, action: string }
type OnWay = { key: string, tab: string, starting: boolean }

local on_way = ui.state("panel_action_runs", {} :: { [string]: OnWay })
local failed = ui.state("panel_action_failures", {} :: { [string]: string })
-- What this script itself asked for; after a reload nobody hears the answers of what was asked before.
local asked: { [string]: boolean } = {}

local function what(run: any): string
	return `{run.chat}|{run.action}`
end

local function box_runs(device: string?, all: { any }): boolean?
	for _, b in all do
		if b.deviceId == device then
			return b.state == "running"
		end
	end
	return nil
end

-- What went wrong, in words.
function M.why(err: any, box: string?): string
	local said = if type(err) == "table" and err.message then tostring(err.message) else tostring(err)
	if box then
		return boxes.failure(if said == "unsupported" then "outdated" else said)
	elseif said == "offline" then
		return ui.t("panel.terminal.offline"):get()
	elseif said == "unsupported" then
		return ui.t("panel.terminal.update"):get()
	end
	return said
end

function M.failure(tab: string): string?
	return failed:get()[tab]
end

-- Whether it waits for its Box to start.
function M.starting(run: any): boolean
	local now = on_way:get()[what(run)]
	return now ~= nil and now.starting and box_runs(run.box, boxes.now:get().boxes) == false
end

-- The tab's terminal is there; what draws it needs its command.
local function attach(key: string, tab: string, run: any, terminal: string, done: () -> ())
	-- A Box's terminal is asked of the Box itself, not of the computer it is on.
	local device = run.box or run.device
	state.set_terminal(key, tab, terminal, device, nil)
	api.command(terminal, device):after(function(command: string)
		if state.find(key, tab) then
			state.set_terminal(key, tab, terminal, device, command)
		end
		done()
	end, function(err: any)
		failed:set_key(tab, M.why(err, run.box))
		done()
	end)
end

local function go(key: string, tab: string, run: any)
	local id = what(run)
	local starting = run.box ~= nil and box_runs(run.box, boxes.now:peek().boxes) == false
	asked[id] = true
	failed:set_key(tab, nil)
	on_way:set_key(id, { key = key, tab = tab, starting = starting })
	local woken = if starting then boxes.waking(run.box) else function() end
	local function ended()
		asked[id] = nil
		on_way:set_key(id, nil)
	end
	home_api.run_action(run.space, run.chat, run.device, run.action, run.box):after(function(terminal: string)
		woken()
		local now = on_way:peek()[id]
		if now and state.find(now.key, now.tab) then
			attach(now.key, now.tab, run, terminal, ended)
		else
			ended()
			api.close(terminal, run.box or run.device):after(function() end, function() end)
		end
	end, function(err: any)
		woken()
		local now = on_way:peek()[id]
		if now then
			failed:set_key(now.tab, M.why(err, run.box))
		end
		ended()
	end)
end

-- Runs it in a tab of its own. While it is on its way, pressing it again shows that tab; one closed meanwhile is made anew for the same run.
function M.open(key: string, title: string, run: Run)
	local id = what(run)
	local now = on_way:peek()[id]
	if now and asked[id] then
		if state.find(now.key, now.tab) then
			state.activate(now.key, now.tab)
		else
			local tab = state.open(key, "terminal", { title = title, run = run })
			on_way:set_key(id, { key = key, tab = tab, starting = now.starting })
		end
		return
	end
	go(key, state.open(key, "terminal", { title = title, run = run }), run)
end

function M.again(key: string, tab: string, run: Run)
	local t = state.find(key, tab)
	if asked[what(run)] or not t then
		return
	elseif t.terminal then
		failed:set_key(tab, nil)
		attach(key, tab, run, t.terminal, function() end)
	else
		go(key, tab, run)
	end
end

-- For a tab that comes into view without its terminal. One whose action nobody waits for any more says so: running it unasked could do it twice.
function M.look(key: string, tab: string, run: any)
	if asked[what(run)] or failed:peek()[tab] then
		return
	end
	local t = state.find(key, tab)
	if t and t.terminal then
		attach(key, tab, run, t.terminal, function() end)
	else
		failed:set_key(tab, "")
	end
end

return M
