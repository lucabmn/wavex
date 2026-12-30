--!strict
-- A chat's goal with a budget (account/goals, target/polish/VERTRAG-ZIELE.md part A).
-- `M.entries` (the composer's plus menu), `M.palette` (the command palette) and /goal open `M.Dialog`: the goal, an optional command that says it's done, and the turns it may take; time, cost and helpers fold out. Typing the goal and Enter is enough.
-- `M.Line` stands over the composer while the chat has a goal: one quiet row with what it is, how it stands and how many turns are spent, Pause/Resume and End; it unfolds to the last check and the agent's note.
-- `M.Continuation` is the transcript's narrow line where the engine went on by itself (screens/chat/seams).

local ds = require("@ds")
local git = require("@ds/git")
local goals = require("@account/goals")

local M = {}

-- The dialog -----------------------------------------------------------------

type Target = { chat: string, device: string?, editing: boolean }

local open = ui.state("chat_goal_open", false)
local target = ui.state("chat_goal_target", nil :: Target?)
local text = ui.state("chat_goal_text", "")
local command = ui.state("chat_goal_command", "")
local turns = ui.state("chat_goal_turns", goals.TURNS)
local minutes = ui.state("chat_goal_minutes", 0)
local usd = ui.state("chat_goal_usd", 0)
local helpers = ui.state("chat_goal_helpers", 0)
local more = ui.state("chat_goal_more", false)
local saving = ui.state("chat_goal_saving", false)
local failed = ui.state("chat_goal_failed", "")

local function device_of(chat: string): string?
	local ok, sessions = pcall(require, "@account/sessions")
	if not ok then
		return nil
	end
	local now = (sessions :: any).now:get()
	for _, c in (if now then now.chats or {} else {}) do
		if c.id == chat then
			return c.device
		end
	end
	return nil
end

-- Opens the dialog for the chat: its goal to change, or a fresh one with `words` typed in.
function M.open(chat: string, device: string?, words: string?)
	local where = device or device_of(chat)
	local g = goals.of(chat)
	local now = g and g.state ~= "done"
	target:set({ chat = chat, device = where, editing = now == true })
	if g and now then
		local given = (g :: goals.Goal).goal
		text:set(given.text)
		command:set(if given.check then given.check.command else "")
		turns:set(given.budget.turns)
		minutes:set(given.budget.minutes or 0)
		usd:set(given.budget.usd or 0)
		helpers:set(given.helpers or 0)
		more:set((given.budget.minutes or 0) > 0 or (given.budget.usd or 0) > 0 or (given.helpers or 0) > 0)
	else
		text:set(words or "")
		command:set("")
		turns:set(goals.TURNS)
		minutes:set(0)
		usd:set(0)
		helpers:set(0)
		more:set(false)
	end
	saving:set(false)
	failed:set("")
	open:set(true)
end

local function trimmed(s: string): string
	return (string.match(s, "^%s*(.-)%s*$") or "")
end

local function can_save(): boolean
	return trimmed(text:get()) ~= "" and not saving:get()
end

local function save()
	local t = target:peek()
	if not t or saving:peek() or trimmed(text:peek()) == "" then
		return
	end
	saving:set(true)
	failed:set("")
	local cmd = trimmed(command:peek())
	local answer = goals.set(t.chat, {
		text = trimmed(text:peek()),
		command = if cmd ~= "" then cmd else nil,
		turns = turns:peek(),
		minutes = if minutes:peek() > 0 then minutes:peek() else nil,
		usd = if usd:peek() > 0 then usd:peek() else nil,
		helpers = helpers:peek(),
	}, t.device)
	local function refused(why: any)
		saving:set(false)
		local w = if type(why) == "table" then why.message else why
		failed:set(if type(w) == "string" and w ~= "" then w else "failed")
	end
	if not answer then
		refused("unsupported")
		return
	end
	answer:after(function()
		saving:set(false)
		open:set(false)
	end, refused)
end

-- A fold's button: its words and a chevron that points down while open.
local function fold(id: string, words: () -> string, is_open: State<boolean>): Node
	return ds.Button {
		ui.text { words, literal = true },
		git.chevron(function(): number
			return git.fold_angle(is_open:get())
		end, 12),
		id = id,
		label = words,
		expanded = is_open,
		size = "sm",
		tone = "ghost",
		flush = "start",
		gap = "$space.1",
		on_click = function()
			is_open:set(not is_open:peek())
		end,
	}
end

local STEPPER_W = 148

-- A limit as a row: its name on the left, what it does on hover, its stepper on the right.
local function limit_row(id: string, key: string, stepper: { [string]: any }): Node
	local named = ui.t(`chat.goal.{key}_label`)
	stepper.name = named
	-- All four the same width, on the dialog's right edge.
	stepper.w = STEPPER_W
	return ui.row {
		id = id,
		w_full = true,
		gap = "$space.4",
		items = "center",
		ui.column { grow = 1, min_w = 0, ds.Text { named, style = "body", tooltip = ui.t(`chat.goal.{key}_hint`):get() } },
		ds.NumberStepper(stepper :: any),
	}
end

-- The limits in a line, for the fold's button: the turns always, the rest once set.
local function limits_words(): string
	local out = { ui.t("chat.goal.limits"):get(), ui.t("chat.goal.sum_turns", { n = turns:get() }):get() }
	if minutes:get() > 0 then
		table.insert(out, ui.t("chat.goal.sum_minutes", { n = minutes:get() }):get())
	end
	if usd:get() > 0 then
		table.insert(out, ui.t("chat.goal.sum_usd", { n = string.format("%.2f", usd:get()) }):get())
	end
	if helpers:get() > 0 then
		table.insert(out, ui.t("chat.goal.sum_helpers", { n = helpers:get() }):get())
	end
	return table.concat(out, " · ")
end

function M.Dialog(): Node
	return ds.Dialog {
		open = open,
		size = "md",
		hold = function(): boolean
			return saving:get()
		end,
		title = function(): string
			local t = target:get()
			return ui.t(if t and t.editing then "chat.goal.title_change" else "chat.goal.title"):get()
		end,
		confirm = {
			label = function(): string
				local t = target:get()
				return ui.t(if t and t.editing then "chat.goal.save" else "chat.goal.start"):get()
			end,
			keep_open = true,
			busy = function(): boolean
				return saving:get()
			end,
			disabled = function(): boolean
				return not can_save()
			end,
			on_click = save,
		},
		ui.column {
			id = "chat-goal-dialog",
			w_full = true,
			gap = "$space.4",
			ds.TextArea {
				value = text,
				label = ui.t("chat.goal.text_label"),
				placeholder = ui.t("chat.goal.text_placeholder"),
				rows = 2,
				max_rows = 6,
				autofocus = true,
				w_full = true,
				-- Enter sets the goal; Shift+Enter starts a new line.
				on_key = function(e: any): boolean?
					if e.key == "Enter" and not e.shift then
						save()
						return true
					end
					return false
				end,
			},
			ds.TextField {
				value = command,
				label = ui.t("chat.goal.check_label"),
				placeholder = ui.t("chat.goal.check_placeholder"),
				w_full = true,
				-- Enter sets the goal; leaving the field doesn't (on_commit would, on blur too).
				on_key = function(e: any): boolean?
					if e.key == "Enter" then
						save()
						return true
					end
					return false
				end,
			},
			-- The limits, folded under what they are now: the turns, and time, cost and helpers once set.
			ui.column {
				id = "chat-goal-more",
				w_full = true,
				gap = "$space.3",
				ui.row { w_full = true, fold("chat-goal-more-toggle", limits_words, more) },
				ui.show(function(): boolean
					return more:get()
				end, function(): Node
					return ui.column {
						id = "chat-goal-more-fields",
						w_full = true,
						gap = "$space.3",
						limit_row("chat-goal-turns", "turns", { value = turns, min = 1, max = goals.MAX_TURNS, unit = ui.t("chat.goal.turns_unit") }),
						-- A time or cost of 0 is none at all: the stepper says so in words.
						limit_row("chat-goal-minutes", "minutes", { value = minutes, min = 0, max = 24 * 60, step = 15, unit = ui.t("chat.goal.minutes_unit"), none = ui.t("chat.goal.no_limit") }),
						limit_row("chat-goal-usd", "usd", { value = usd, min = 0, max = 1000, step = 1, decimals = 2, unit = "USD", none = ui.t("chat.goal.no_limit") }),
						limit_row("chat-goal-helpers", "helpers", { value = helpers, min = 0, max = goals.MAX_HELPERS }),
					}
				end),
			},
			ui.show(function(): boolean
				return failed:get() ~= ""
			end, function(): Node
				return ds.Text { ui.t("chat.goal.couldnt_set"), id = "chat-goal-error", style = "caption", tone = "danger", wrap = true }
			end),
		},
	}
end

-- Ways in ------------------------------------------------------------------------

-- The composer's plus menu: "Set a goal…", or "Change the goal…" while one is set. Nothing where the chat's device has no goals.
function M.entries(chat: string?, device: string?): { any }
	if not chat or chat == "" or not goals.available(device) then
		return {}
	end
	local g = goals.of(chat)
	local set = g ~= nil and g.state ~= "done"
	return {
		{
			label = ui.t(if set then "chat.goal.menu_change" else "chat.goal.menu"):get(),
			icon = "flag",
			on_select = function()
				M.open(chat :: string, device)
			end,
		},
	}
end

-- The command palette's, for the chat open.
function M.palette(chat: string?, device: string?): { any }
	if not chat or chat == "" or not goals.available(device) then
		return {}
	end
	return {
		{
			id = "a-goal",
			label = ui.t("chat.goal.palette"):get(),
			icon = "flag",
			keywords = "goal target budget turns until done keep going loop autopilot",
			run = function()
				M.open(chat :: string, device)
			end,
		},
	}
end

-- Over the composer ---------------------------------------------------------------

export type LineProps = {
	chat: () -> string?,
	device: (() -> string?)?,
	-- Something else stands over the composer too (the limit card, a move): the line stays one row.
	crowded: (() -> boolean)?,
}

local unfolded = ui.state("chat_goal_unfolded", {} :: { [string]: boolean })
local acting = ui.state("chat_goal_acting", "")

-- How the goal stands, in a word and a sign: each state its own.
local LOOK: { [string]: { icon: string?, status: string?, ink: string, words: string } } = {
	working = { status = "working", ink = "$text.secondary", words = "chat.goal.state.working" },
	checking = { status = "working", ink = "$text.secondary", words = "chat.goal.state.checking" },
	-- Paused, not stopped: its own sign, not the Stop button's square.
	paused = { icon = "pause-circle", ink = "$text.tertiary", words = "chat.goal.state.paused" },
	done = { status = "done", ink = "$text.secondary", words = "chat.goal.state.done" },
	blocked = { icon = "danger-triangle", ink = "$wavex.tone.warning.ink", words = "chat.goal.state.blocked" },
	outOfBudget = { icon = "clock-circle", ink = "$wavex.tone.warning.ink", words = "chat.goal.state.outOfBudget" },
}
M.LOOK = LOOK

-- "Paused · your answer is awaited", "Working · 3 of 10 turns".
function M.state_words(g: goals.Goal): string
	local look = LOOK[g.state] or LOOK.working
	local said = ui.t(look.words):get()
	if g.state == "paused" and g.paused_by and g.paused_by ~= "person" then
		said = ui.t(`chat.goal.paused_by.{g.paused_by}`):get()
	end
	return said
end

function M.turn_words(g: goals.Goal): string
	return ui.t("chat.goal.turns_of", { n = math.floor(g.spent.turns or 0), total = math.floor(g.goal.budget.turns or goals.TURNS) }):get()
end

local function act(g: goals.Goal, device: string?, action: "pause" | "resume" | "clear", more_turns: number?)
	if acting:peek() == g.chat then
		return
	end
	acting:set(g.chat)
	local answer = goals.control(g.chat, action, device, more_turns)
	local function done()
		if acting:peek() == g.chat then
			acting:set("")
		end
	end
	if not answer then
		done()
		return
	end
	answer:after(done, done)
end

-- End goal waits a moment before it goes: the goal pauses at once and leaves the line, a toast offers Undo, and only
-- after it is the goal cleared. Undo resumes what was running. Should Wavex close in between, the goal stays paused.
local ending = ui.state("chat_goal_ending", {} :: { [string]: boolean })
M.END_MS = 5000
local function ending_set(chat: string, on: boolean)
	local now = table.clone(ending:peek())
	now[chat] = if on then true else nil
	ending:set(now)
end
local function end_goal(g: goals.Goal, device: string?)
	local chat = g.chat
	if g.state == "done" or ending:peek()[chat] then
		act(g, device, "clear")
		return
	end
	local was_running = goals.running(g)
	if was_running then
		act(g, device, "pause")
	end
	ending_set(chat, true)
	ds.toast.show {
		title = ui.t("chat.goal.ended"):get(),
		key = `chat-goal-ended-{chat}`,
		duration = M.END_MS,
		action = {
			label = ui.t("chat.goal.undo"):get(),
			run = function()
				if not ending:peek()[chat] then
					return
				end
				ending_set(chat, false)
				if was_running then
					goals.control(chat, "resume", device)
				end
			end,
		},
	}
	ui.after(M.END_MS + 500, function()
		if ending:peek()[chat] then
			ending_set(chat, false)
			goals.control(chat, "clear", device)
		end
	end)
end

local function sign(g: () -> goals.Goal): Node
	return ui.div {
		shrink = 0,
		w = 14,
		h = "$font.line.md",
		items = "center",
		justify = "center",
		ui.presence(function(): string
			return g().state
		end, function(state: string): Node
			local look = LOOK[state] or LOOK.working
			if look.status then
				return ds.StatusIcon { kind = look.status :: any, size = 14 }
			end
			return ui.div { color = look.ink, ds.Icon { name = look.icon :: any, size = 14 } }
		end),
	}
end

-- What the folded-out part says: the note, the last check, what's spent.
local function details(g: () -> goals.Goal): Node
	return ui.column {
		id = "chat-goal-details",
		w_full = true,
		gap = "$space.2",
		pl = ui.raw(22, "under the goal's words: the sign's 14 and the row's gap of 8"),
		pb = "$space.2",
		ui.show(function(): boolean
			return g().note ~= nil
		end, function(): Node
			return ds.Text {
				function(): string
					return ui.t("chat.goal.note", { note = g().note or "" }):get()
				end,
				id = "chat-goal-note",
				style = "caption",
				tone = "secondary",
				wrap = true,
			}
		end),
		ui.show(function(): boolean
			return g().last_check ~= nil
		end, function(): Node
			return ui.column {
				id = "chat-goal-check",
				w_full = true,
				gap = "$space.1",
				ds.Text {
					function(): string
						local c = g().last_check :: any
						local cmd = (g().goal.check or {}).command or ""
						if c.ok then
							return ui.t("chat.goal.check_ok", { command = cmd }):get()
						end
						return ui.t("chat.goal.check_failed", { command = cmd, code = if c.exit_code then tostring(math.floor(c.exit_code)) else "?" }):get()
					end,
					style = "caption",
					tone = "secondary",
					wrap = true,
				},
				ui.show(function(): boolean
					local c = g().last_check
					return c ~= nil and not c.ok and c.tail ~= ""
				end, function(): Node
					return ui.text {
						function(): string
							return (g().last_check :: any).tail
						end,
						id = "chat-goal-tail",
						literal = true,
						wrap = true,
						w_full = true,
						font = "$font.mono",
						text_size = "$font.size.sm",
						line_height = "$font.line.sm",
						color = "$text.secondary",
						px = "$space.2",
						py = "$space.1",
						rounded = "$radius.sm",
						bg = "$wavex.secondary.bg",
						max_h = ui.raw(96, "a few lines of the command's end"),
						overflow = "hidden",
					}
				end),
			}
		end),
		ds.Text {
			function(): string
				local s = g().spent
				local parts = { ui.t("chat.goal.spent_minutes", { n = math.floor(s.minutes or 0) }):get() }
				if s.usd then
					table.insert(parts, string.format("$%.2f", s.usd))
				end
				if (g().helpers_running or 0) > 0 then
					table.insert(parts, ui.t("chat.goal.helpers_running", { n = math.floor(g().helpers_running) }):get())
				end
				return table.concat(parts, " · ")
			end,
			id = "chat-goal-spent",
			style = "caption",
			tone = "tertiary",
			wrap = true,
		},
	}
end

function M.Line(p: LineProps): Node
	local release: (() -> ())? = nil
	ui.effect(function()
		local chat = p.chat()
		local device = if p.device then p.device() else nil
		if release then
			release()
			release = nil
		end
		if chat and chat ~= "" and goals.available(device) then
			release = goals.watch(chat, device)
		end
	end)
	ui.on_cleanup(function()
		if release then
			release()
			release = nil
		end
	end)
	return ui.presence(function(): string
		local g = goals.of(p.chat())
		return if g and not ending:get()[g.chat] then g.chat else ""
	end, function(chat: string): Node
		if chat == "" then
			return ui.div {}
		end
		local last = goals.of(chat) :: goals.Goal
		local function g(): goals.Goal
			local now = goals.of(chat)
			if now then
				last = now
			end
			return last
		end
		local function device(): string?
			return if p.device then p.device() else nil
		end
		local function is_unfolded(): boolean
			return unfolded:get()[chat] == true and not (p.crowded and p.crowded())
		end
		local function button(id: string, words: string, tone: string, run: () -> ()): Node
			return ds.Button {
				ui.t(words),
				id = id,
				size = "sm",
				tone = tone :: any,
				shrink = 0,
				disabled = function(): boolean
					return acting:get() == chat
				end,
				on_click = run,
			}
		end
		return ui.column {
			id = "chat-goal",
			w_full = true,
			pb = "$space.1",
			role = "status",
			label = function(): string
				return `{M.state_words(g())}: {g().goal.text}`
			end,
			ui.row {
				id = "chat-goal-row",
				w_full = true,
				min_h = 28,
				gap = "$space.2",
				items = "center",
				sign(g),
				ui.text {
					function(): string
						return g().goal.text
					end,
					id = "chat-goal-text",
					literal = true,
					truncate = true,
					grow = 1,
					min_w = 0,
					text_size = "$font.size.md",
					line_height = "$font.line.md",
					color = "$text.primary",
				},
				ui.text {
					function(): string
						local gg = g()
						if gg.state == "done" then
							return M.state_words(gg)
						end
						return `{M.state_words(gg)} · {M.turn_words(gg)}`
					end,
					id = "chat-goal-state",
					literal = true,
					shrink = 0,
					text_size = "$font.size.sm",
					line_height = "$font.line.sm",
					color = function(): string
						local look = LOOK[g().state] or LOOK.working
						return if look.ink == "$wavex.tone.warning.ink" then look.ink else "$text.secondary"
					end,
				},
				ui.presence(function(): string
					local gg = g()
					-- Paused at an account limit: the limit card decides, and the goal goes on after; a Resume here would do nothing.
					return if gg.state == "paused" and gg.paused_by == "limit" then "limit" else gg.state
				end, function(state: string): Node
					local acts: { Node } = {}
					if state == "working" or state == "checking" then
						table.insert(acts, button("chat-goal-pause", "chat.goal.pause", "ghost", function()
							act(g(), device(), "pause")
						end))
					elseif state == "paused" or state == "blocked" then
						table.insert(acts, button("chat-goal-resume", "chat.goal.resume", "secondary", function()
							act(g(), device(), "resume")
						end))
					elseif state == "outOfBudget" then
						table.insert(acts, ds.Button {
							ui.t("chat.goal.add_turns", { n = goals.MORE }),
							id = "chat-goal-more-turns",
							size = "sm",
							tone = "secondary",
							shrink = 0,
							disabled = function(): boolean
								return acting:get() == chat
							end,
							on_click = function()
								local gg = g()
								act(gg, device(), "resume", math.min(goals.MAX_TURNS, math.max(gg.goal.budget.turns, gg.spent.turns) + goals.MORE))
							end,
						})
					end
					return ui.row { gap = "$space.1", items = "center", shrink = 0, table.unpack(acts) }
				end),
				ds.IconButton {
					git.chevron(function(): number
						return git.fold_angle(is_unfolded())
					end, 14),
					id = "chat-goal-unfold",
					label = function(): string
						return ui.t(if is_unfolded() then "chat.goal.fold" else "chat.goal.unfold"):get()
					end,
					size = "sm",
					tone = "quiet",
					on_click = function()
						unfolded:set_key({ chat }, not (unfolded:peek()[chat] == true))
					end,
				},
				ds.IconButton {
					icon = "close",
					id = "chat-goal-end",
					label = function(): string
						return ui.t(if g().state == "done" then "chat.goal.dismiss" else "chat.goal.end"):get()
					end,
					size = "sm",
					tone = "quiet",
					on_click = function()
						end_goal(g(), device())
					end,
				},
			},
			ui.show(is_unfolded, function(): Node
				return details(g)
			end),
		}
	end, { w_full = true, enter = { opacity = { 0, 1 }, duration = 160 }, exit = { opacity = 0, duration = 120 } })
end

-- In the transcript ---------------------------------------------------------------

-- The engine's own message that went on toward the goal, as a narrow line (the engine notes it as a switch part whose id starts "goal:"; `to` carries the turn, as "4/10", when it says).
function M.Continuation(m: any): Node
	local n, total = string.match(type(m.to) == "string" and m.to or "", "^(%d+)/(%d+)$")
	local words = if n
		then ui.t("chat.goal.went_on_turn", { n = tonumber(n) :: number, total = tonumber(total) :: number }):get()
		else ui.t("chat.goal.went_on"):get()
	return ui.row {
		id = `chat-goal-went-on-{m.id}`,
		w_full = true,
		gap = "$space.2",
		items = "center",
		color = "$text.tertiary",
		label = if type(m.text) == "string" and m.text ~= "" then `{words} {m.text}` else words,
		ds.Icon { name = "flag", size = 14 },
		ui.text {
			words,
			literal = true,
			wrap = true,
			grow = 1,
			min_w = 0,
			text_size = "$font.size.sm",
			line_height = "$font.line.sm",
			color = "$text.tertiary",
		},
	}
end

-- Whether the goal keeps the chat going by itself: the composer still sends (a message joins the goal's work).
function M.running(chat: string?): boolean
	return goals.running(goals.of(chat))
end

return M
