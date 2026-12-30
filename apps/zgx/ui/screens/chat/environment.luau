-- Over the composer while a fresh worktree is being prepared: one quiet line, its steps
-- folded under it, a way to the terminal a step runs in, and when a step fails, trying
-- again or starting without it. Gone once everything is ready, unless a step was skipped:
-- then a calm line says so, with each step's reason, until it is closed. Placed by the composer
-- (see target/polish/WUENSCHE.md); shown only where the computer prepares worktrees.

local ds = require("@ds")
local Icon = require("@ds/icon")
local material = require("@ds/material")
local env = require("@account/environment")
local state = require("@app/screens/panel/state")
local terminal_api = require("@app/screens/panel/terminal_api")

local M = {}

export type Props = { chat: () -> string?, device: (() -> string?)? }

-- Which chats have their steps unfolded.
local unfolded = ui.state("chat_environment_unfolded", {} :: { [string]: boolean })
-- What was asked of a failed preparation, per chat, while the engine answers.
local asking = ui.state("chat_environment_asking", {} :: { [string]: string })
-- Lines about skipped steps that were closed: per chat, the steps they were about.
local dismissed = ui.state("chat_environment_dismissed", {} :: { [string]: string })

-- The steps a preparation left out on its way to ready.
function M.skipped(c: env.Chat): { env.Step }
	local out: { env.Step } = {}
	for _, s in c.steps or {} do
		if s.state == "skipped" then
			table.insert(out, s)
		end
	end
	return out
end

local function skipped_ids(c: env.Chat): string
	local ids: { string } = {}
	for _, s in M.skipped(c) do
		table.insert(ids, s.id)
	end
	return table.concat(ids, "|")
end

-- Closes the line about `chat`'s skipped steps; it stays closed until other steps are skipped.
function M.dismiss(chat: string)
	local c = env.chat_now:peek()
	if c and c.chat == chat then
		dismissed:set_key(chat, skipped_ids(c))
	end
end

-- Unfolds or folds `chat`'s steps.
function M.unfold(chat: string, on: boolean)
	unfolded:set_key(chat, on)
end

-- The open chat's preparation, while there is one to show.
function M.shown(chat: string?): env.Chat?
	local c = env.chat_now:get()
	if not chat or not c or c.chat ~= chat then
		return nil
	end
	if c.state == "preparing" or c.state == "failed" then
		return c
	end
	if c.state == "ready" then
		local ids = skipped_ids(c)
		if ids ~= "" and dismissed:get()[chat] ~= ids then
			return c
		end
	end
	return nil
end

-- The line's words: where it is, or what stopped it.
function M.words(c: env.Chat): string
	if c.state == "ready" then
		return ui.t("chat.environment.skipped", { n = #M.skipped(c) }):get()
	end
	local at, done, total = env.progress(c)
	if c.state == "failed" then
		return if at
			then ui.t("chat.environment.failed_at", { step = at.title }):get()
			else ui.t("chat.environment.failed"):get()
	end
	if at and total > 0 then
		return ui.t("chat.environment.preparing_at", { step = at.title, n = done + 1, total = total }):get()
	end
	return ui.t("chat.environment.preparing"):get()
end

-- Opens the terminal a step runs in, beside the chat.
function M.open_terminal(chat: string, device: string?, terminal: string, title: string)
	local key = state.key(chat)
	if not key then
		return
	end
	for _, t in state.of(key).tabs do
		if t.kind == "terminal" and t.terminal == terminal then
			state.activate(key, t.id)
			M.show_panel()
			return
		end
	end
	local tab = state.open(key, "terminal", { title = title })
	state.set_terminal(key, tab, terminal, device, nil)
	terminal_api.command(terminal, device):after(function(command: string)
		if state.find(key, tab) then
			state.set_terminal(key, tab, terminal, device, command)
		end
	end, function() end)
	M.show_panel()
end

function M.show_panel()
	local ok, view = pcall(require, "@app/screens/shell/view")
	if ok and view and view.set_files then
		view.set_files(true)
	end
end

local function resolve(chat: string, device: string?, action: string)
	if asking:peek()[chat] then
		return
	end
	asking:set_key(chat, action)
	env.resolve(chat, device, action):after(function()
		asking:set_key(chat, nil)
	end, function(err: any)
		asking:set_key(chat, nil)
		local said = if type(err) == "table" and err.message then tostring(err.message) else tostring(err)
		local toast = require("@ds/toast")
		toast.show {
			title = ui.t(if action == "retry" then "chat.environment.retry_failed" else "chat.environment.start_failed"):get(),
			body = if said == "unsupported" then ui.t("chat.environment.update"):get() else said,
			tone = "danger",
		}
	end)
end

local function step_glyph(s: env.Step): Node
	if s.state == "running" then
		return ds.ProgressRing { size = 12, tone = "neutral", label = ui.t("chat.environment.step_running") }
	elseif s.state == "ready" then
		return ui.div { color = "$text.tertiary", Icon { name = "check", size = 14 } }
	elseif s.state == "failed" then
		return ui.div { color = "$danger", Icon { name = "danger-triangle", size = 14 } }
	elseif s.state == "skipped" then
		return ui.div { w = 8, h = ui.raw(1.5, "a dash: left out"), rounded = "$radius.full", bg = "$text.tertiary", aria_hidden = true }
	end
	return ui.div { w = 6, h = 6, rounded = "$radius.full", bg = "$text.tertiary", opacity = 0.6 }
end

local function step_row(chat: string, device: string?, s: env.Step): Node
	local terminal = s.terminalId
	-- A step left out says why in full: its reason is the point of the line.
	local skipped = s.state == "skipped"
	return ui.row {
		id = `chat-environment-step-{s.id}`,
		w_full = true,
		min_h = 28,
		py = if skipped then "$space.1" else nil,
		gap = "$space.2",
		items = if skipped then "start" else "center",
		role = "listitem",
		label = if skipped then ui.t("chat.environment.step_skipped", { step = s.title }) else nil,
		ui.row { w = 16, h = if skipped then "$font.line.sm" else nil, justify = "center", items = "center", shrink = 0, step_glyph(s) },
		ds.Text {
			s.title,
			style = "caption",
			tone = if s.state == "waiting" then "tertiary" else "secondary",
			literal = true,
			truncate = true,
			shrink = 0,
			max_w = 220,
		},
		ds.Text {
			s.detail or "",
			style = "caption",
			tone = if s.state == "failed" then "danger" else "tertiary",
			literal = true,
			truncate = not skipped,
			wrap = skipped,
			grow = 1,
			min_w = 0,
		},
		if terminal
			then ds.Button {
				ui.t("chat.environment.open_terminal"),
				size = "sm",
				tone = "ghost",
				shrink = 0,
				on_click = function()
					M.open_terminal(chat, device, terminal, s.title)
				end,
			}
			else nil,
	}
end

function M.Line(p: Props): Node
	local watched: string? = nil
	local function device(): string?
		return if p.device then p.device() else nil
	end
	ui.effect(function()
		local chat = p.chat()
		local d = device()
		if watched == chat then
			return
		end
		if watched then
			env.watch(watched, nil, true)
		end
		watched = chat
		if chat and chat ~= "" and env.can(d) then
			env.watch(chat, d)
		end
	end)
	ui.on_cleanup(function()
		if watched then
			env.watch(watched, nil, true)
			watched = nil
		end
	end)
	return ui.presence(function(): string
		local chat = p.chat()
		local c = M.shown(chat)
		return if c and chat then `{chat}|{c.state}` else ""
	end, function(k: string): Node
		local chat = p.chat()
		local first = M.shown(chat)
		if k == "" or not first or not chat then
			return ui.div {}
		end
		local id = chat :: string
		local failed = first.state == "failed"
		local ready = first.state == "ready"
		local function now(): env.Chat
			return M.shown(id) or first :: env.Chat
		end
		local function open(): boolean
			return unfolded:get()[id] == true
		end
		return ui.column {
			w_full = true,
			pb = "$space.2",
			ui.column {
				id = "chat-environment",
				w_full = true,
				px = "$space.4",
				py = "$space.2",
				gap = "$space.1",
				rounded = "$wavex.composer.radius",
				border = 1,
				border_color = "$wavex.composer.edge",
				bg = material.composer.bg,
				backdrop_blur = material.composer.blur,
				shadow = material.composer.shadow,
				role = "status",
				-- The words first; in a narrow chat the buttons go under them rather than cut them short.
				ui.row {
					w_full = true,
					min_h = 28,
					gap = "$space.2",
					items = "center",
					flex_wrap = true,
					ui.row {
					grow = 1,
					min_w = ui.raw(200, "the words before the buttons wrap under them"),
					gap = "$space.2",
					items = "center",
					ui.row {
						w = 16,
						justify = "center",
						items = "center",
						shrink = 0,
						if failed
							then ui.div { color = "$danger", Icon { name = "danger-triangle", size = 14 } }
							elseif ready then ui.div { color = "$text.tertiary", Icon { name = "info-circle", size = 14 } }
							else ds.ProgressRing { size = 12, tone = "neutral", label = ui.t("chat.environment.preparing") },
					},
					ui.text {
						function(): string
							return M.words(now())
						end,
						id = "chat-environment-words",
						literal = true,
						wrap = true,
						grow = 1,
						min_w = 0,
						text_size = "$font.size.sm",
						line_height = "$font.line.sm",
						color = "$text.primary",
					},
					},
					ui.row {
					gap = "$space.1",
					items = "center",
					shrink = 0,
					ml = "auto",
					ds.Button {
						function(): string
							return ui.t(if open() then "chat.environment.hide_steps" else "chat.environment.show_steps"):get()
						end,
						id = "chat-environment-fold",
						size = "sm",
						tone = "ghost",
						shrink = 0,
						-- Last on the line, its words end on the card's text edge.
						flush = if failed or ready then nil else "end",
						on_click = function()
							unfolded:set_key(id, not open())
						end,
					},
					if failed
						then ui.row {
							gap = "$space.1",
							items = "center",
							shrink = 0,
							ds.Button {
								ui.t("chat.environment.retry"),
								id = "chat-environment-retry",
								size = "sm",
								tone = "secondary",
								tooltip = ui.t("chat.environment.retry_tip"):get(),
								busy = function(): boolean
									return asking:get()[id] == "retry"
								end,
								on_click = function()
									resolve(id, device(), "retry")
								end,
							},
							ds.Button {
								ui.t("chat.environment.start_anyway"),
								id = "chat-environment-start",
								size = "sm",
								tone = "ghost",
								flush = "end",
								tooltip = ui.t("chat.environment.start_tip"):get(),
								busy = function(): boolean
									return asking:get()[id] == "startAnyway"
								end,
								on_click = function()
									resolve(id, device(), "startAnyway")
								end,
							},
						}
						else nil,
					if ready
						then ds.IconButton {
							icon = "close",
							id = "chat-environment-close",
							label = ui.t("chat.environment.close_skipped"),
							size = "sm",
							on_click = function()
								M.dismiss(id)
							end,
						}
						else nil,
					},
				},
				ui.show(open, ui.column {
					id = "chat-environment-steps",
					w_full = true,
					pb = "$space.1",
					role = "list",
					label = ui.t("chat.environment.steps"),
					ui.presence(function(): string
						local parts = {}
						for _, s in now().steps or {} do
							table.insert(parts, `{s.id}:{s.state}:{s.terminalId or ""}:{s.detail or ""}`)
						end
						return table.concat(parts, "|")
					end, function(): Node
						local rows: { Node } = {}
						for _, s in now().steps or {} do
							table.insert(rows, step_row(id, device(), s))
						end
						return ui.column { w_full = true, table.unpack(rows) }
					end, { w_full = true }),
					-- While it prepares, that what's sent waits; after a failure the buttons say in their tooltips what they do.
					if ready or failed then nil else ds.Text {
						ui.t("chat.environment.waits"),
						style = "caption",
						tone = "tertiary",
						wrap = true,
						pt = "$space.1",
					},
				}),
			},
		}
	end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 160 }, exit = { opacity = 0, duration = 120 } })
end

return M
