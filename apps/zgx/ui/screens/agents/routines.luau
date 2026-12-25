-- One agent's routines: what it does on a schedule with nobody asking, and the dialog that sets one.

local ds = require("@ds")
local locale = require("@ds/locale")
local toast = require("@ds/toast")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")

local M = {}

-- How long the routines may take to arrive before the page says they couldn't be read.
M.SLOW_MS = 8000

local MAX_PROMPT = 8000
-- A routine is a model run each time: the engine takes none more often.
local MIN_EVERY = 5
local UNITS: { [string]: number } = { minutes = 1, hours = 60, days = 1440 }
local WIDE = 760

local open = ui.state("agent_routine_open", false)
local editing = ui.state("agent_routine_id", nil :: string?)
local for_agent = ui.state("agent_routine_agent", "")
local title = ui.state("agent_routine_title", "")
local prompt = ui.state("agent_routine_prompt", "")
local kind = ui.state("agent_routine_kind", "daily")
local amount = ui.state("agent_routine_amount", 1)
local unit = ui.state("agent_routine_unit", "hours")
local time = ui.state("agent_routine_time", "09:00")
local days = ui.state("agent_routine_days", {} :: { number })
local moment = ui.state("agent_routine_moment", nil :: number?)
local target = ui.state("agent_routine_target", "main")
local was_on = ui.state("agent_routine_was_on", true)
local busy = ui.state("agent_routine_busy", false)
local tried = ui.state("agent_routine_tried", false)

local removing_open = ui.state("agent_routine_remove_open", false)
local removing = ui.state("agent_routine_remove", nil :: roster.Routine?)
local removing_busy = ui.state("agent_routine_remove_busy", false)

local function trimmed(s: string): string
	return string.match(s, "^%s*(.-)%s*$") or ""
end

local function clock(hour: number, minute: number): string
	return string.format("%02d:%02d", hour, minute)
end

local function time_of(s: string): (number?, number?)
	local h, m = string.match(trimmed(s), "^(%d%d?):(%d%d)$")
	local hour, minute = tonumber(h), tonumber(m)
	if hour and minute and hour <= 23 and minute <= 59 then
		return hour, minute
	end
	return nil, nil
end

-- A routine's weekdays count from Monday; the names are kept from Sunday.
local function day_name(day: number): string
	return locale.s("time.weekday_short", { d = tostring(day % 7 + 1) })
end

-- A schedule in the person's words.
function M.schedule_words(s: roster.Schedule): string
	if s.kind == "every" then
		local n = s.minutes or 0
		if n > 0 and n % UNITS.days == 0 then
			return locale.s("agents.routines.every_days", { n = n // UNITS.days })
		elseif n > 0 and n % UNITS.hours == 0 then
			return locale.s("agents.routines.every_hours", { n = n // UNITS.hours })
		end
		return locale.s("agents.routines.every_minutes", { n = n })
	elseif s.kind == "daily" then
		local at = clock(s.hour or 0, s.minute or 0)
		local on = s.weekdays or {}
		if #on == 0 then
			return locale.s("agents.routines.daily_at", { time = at })
		end
		local names: { string } = {}
		for _, day in on do
			table.insert(names, day_name(day))
		end
		return locale.s("agents.routines.days_at", { days = table.concat(names, ", "), time = at })
	end
	return locale.s("agents.routines.once_at", { time = if s.at then locale.exact(s.at) else "" })
end

-- When it next runs, or why it doesn't.
local function standing(r: roster.Routine): string
	if not r.enabled then
		return if r.schedule.kind == "at" and r.last then locale.s("agents.routines.ran", { time = locale.exact(r.last) }) else locale.s("agents.routines.paused")
	end
	return if r.next then locale.s("agents.routines.next", { time = locale.exact(r.next) }) else ""
end

-- Whether the computer `agent` runs on is known not to keep routines: it is in the list and online, and its Wavex says what it does without routines among it. One that isn't known or is away is taken to keep them, as before.
function M.unable(agent: string): boolean
	local a = roster.agent(agent)
	if not a then
		return false
	end
	local at = a.runDeviceId or a.homeDeviceId
	for _, d in sessions.devices:get() do
		if d.id == at then
			return (d.here or d.online ~= false) and d.routines == false
		end
	end
	return false
end

-- Opens on `routine`, or on a new one for `agent`.
function M.open(agent: string, routine: roster.Routine?, draft: string?, draft_title: string?)
	local s: roster.Schedule? = if routine then routine.schedule else nil
	local minutes = if s and s.kind == "every" then s.minutes or 60 else 60
	local per = if minutes % UNITS.days == 0 then "days" elseif minutes % UNITS.hours == 0 then "hours" else "minutes"
	ui.batch(function()
		editing:set(if routine then routine.id else nil)
		for_agent:set(agent)
		title:set(if routine then routine.title else draft_title or "")
		prompt:set(if routine then routine.prompt else draft or "")
		kind:set(if s then s.kind else "daily")
		amount:set(minutes // UNITS[per])
		unit:set(per)
		time:set(if s and s.kind == "daily" then clock(s.hour or 9, s.minute or 0) else "09:00")
		days:set(if s and s.kind == "daily" and s.weekdays then table.clone(s.weekdays) else {})
		moment:set(if s and s.kind == "at" then s.at else nil)
		target:set(if routine then routine.target elseif draft then "task" else "main")
		was_on:set(routine == nil or routine.enabled)
		busy:set(false)
		tried:set(false)
		open:set(true)
	end)
end

local function every_minutes(): number
	return math.floor(amount:get()) * (UNITS[unit:get()] or 1)
end

local function save()
	if busy:peek() or M.unable(for_agent:peek()) then
		return
	end
	tried:set(true)
	local called, words = trimmed(title:peek()), trimmed(prompt:peek())
	local schedule: roster.Schedule
	local which = kind:peek()
	if which == "every" then
		local minutes = math.floor(amount:peek()) * (UNITS[unit:peek()] or 1)
		if minutes < MIN_EVERY then
			return
		end
		schedule = { kind = "every", minutes = minutes }
	elseif which == "daily" then
		local hour, minute = time_of(time:peek())
		if not hour then
			return
		end
		-- No day named is every day, and an empty list can't be told from an empty record on the way out.
		schedule = { kind = "daily", hour = hour, minute = minute, weekdays = if #days:peek() > 0 then days:peek() else nil }
	else
		local at = moment:peek()
		if not at then
			return
		end
		schedule = { kind = "at", at = at }
	end
	if called == "" or words == "" then
		return
	end
	busy:set(true)
	roster
		.save_routine({
			id = editing:peek(),
			agentId = for_agent:peek(),
			title = called,
			prompt = words,
			schedule = schedule,
			target = target:peek() :: any,
			-- A new moment to fire at means it should fire; anything else stays paused if it was.
			enabled = which == "at" or was_on:peek(),
		})
		:after(function()
			ui.batch(function()
				busy:set(false)
				open:set(false)
			end)
		end, function(err: any)
			busy:set(false)
			toast.show { title = ui.t("agents.routines.save_failed"):get(), body = parts.why(err), tone = "danger" }
		end)
end

local function day_box(day: number): Node
	return ds.Checkbox {
		value = function(): boolean
			return table.find(days:get(), day) ~= nil
		end,
		on_change = function(on: boolean)
			local next: { number } = {}
			for _, each in days:peek() do
				if each ~= day then
					table.insert(next, each)
				end
			end
			if on then
				table.insert(next, day)
			end
			table.sort(next)
			days:set(next)
		end,
		label = day_name(day),
	}
end

local function every_fields(): Node
	return ui.column {
		w_full = true,
		gap = "$space.1",
		ui.row {
			w_full = true,
			items = "end",
			gap = "$space.3",
			ds.NumberStepper { value = amount, min = 1, max = 999, label = ui.t("agents.routines.edit.amount") },
			ds.Select {
				value = unit,
				label = ui.t("agents.routines.edit.unit"),
				w = 160,
				options = {
					{ value = "minutes", label = ui.t("agents.routines.unit.minutes") },
					{ value = "hours", label = ui.t("agents.routines.unit.hours") },
					{ value = "days", label = ui.t("agents.routines.unit.days") },
				},
			},
		},
		ui.show(function(): boolean
			return every_minutes() < MIN_EVERY
		end, ds.Text { ui.t("agents.routines.edit.every_min"), style = "caption", tone = "danger" }),
	}
end

local function daily_fields(): Node
	local boxes: { Node } = {}
	for day = 1, 7 do
		table.insert(boxes, day_box(day))
	end
	return ui.column {
		w_full = true,
		gap = "$space.3",
		ds.TextField {
			value = time,
			label = ui.t("agents.routines.edit.time"),
			placeholder = "09:00",
			hint = ui.t("agents.routines.edit.time_hint"),
			error = function(): string?
				return if tried:get() and time_of(time:get()) == nil then ui.t("agents.routines.edit.time_bad"):get() else nil
			end,
			w = 160,
		},
		ui.column {
			w_full = true,
			gap = "$space.2",
			ds.Text { ui.t("agents.routines.edit.days"), style = "label" },
			ui.row {
				role = "group",
				label = ui.t("agents.routines.edit.days"),
				w_full = true,
				gap = "$space.4",
				flex_wrap = true,
				table.unpack(boxes),
			},
			ds.Text { ui.t("agents.routines.edit.days_hint"), style = "caption", tone = "tertiary" },
		},
	}
end

local function once_fields(): Node
	return ui.column {
		w_full = true,
		gap = "$space.1",
		ds.DatePicker {
			id = "agent-routine-moment",
			value = moment,
			time = true,
			min = function(): number?
				return os.time() + 60
			end,
			label = ui.t("agents.routines.edit.moment") :: any,
		},
		ui.show(function(): boolean
			return tried:get() and moment:get() == nil
		end, ds.Text { ui.t("agents.routines.edit.moment_empty"), style = "caption", tone = "danger" }),
	}
end

local function edit_dialog(): Node
	return ds.Dialog {
		open = open,
		title = (function(): string
			return if editing:get() then ui.t("agents.routines.edit.title_edit"):get() else ui.t("agents.routines.edit.title_new"):get()
		end) :: any,
		size = "md",
		confirm = {
			label = function(): string
				return if editing:get() then ui.t("common.save"):get() else ui.t("agents.routines.edit.create"):get()
			end,
			keep_open = true,
			busy = function(): boolean
				return busy:get()
			end,
			on_click = save,
		},
		ui.column {
			id = "agent-routine-edit",
			w_full = true,
			gap = "$space.4",
			ds.TextField {
				value = title,
				label = ui.t("agents.routines.edit.name"),
				placeholder = function(): string
					return ui.t("agents.routines.edit.name_placeholder"):get()
				end,
				error = function(): string?
					return if tried:get() and trimmed(title:get()) == "" then ui.t("agents.routines.edit.name_empty"):get() else nil
				end,
				autofocus = true,
				w_full = true,
			},
			ds.TextArea {
				value = prompt,
				label = ui.t("agents.routines.edit.prompt"),
				placeholder = ui.t("agents.routines.edit.prompt_placeholder"),
				hint = ui.t("agents.routines.edit.prompt_hint"),
				error = function(): string?
					return if tried:get() and trimmed(prompt:get()) == "" then ui.t("agents.routines.edit.prompt_empty"):get() else nil
				end,
				count = {
					of = function(): number
						return utf8.len(prompt:get()) or #prompt:get()
					end,
					soft = MAX_PROMPT - 1000,
					max = MAX_PROMPT,
				},
				rows = 4,
				max_rows = 10,
				w_full = true,
			},
			ds.Segmented {
				value = kind,
				label = ui.t("agents.routines.edit.when"),
				fill = true,
				options = {
					{ value = "daily", label = ui.t("agents.routines.kind.daily") },
					{ value = "every", label = ui.t("agents.routines.kind.every") },
					{ value = "at", label = ui.t("agents.routines.kind.at") },
				},
			},
			ui.switch(function(): string
				local which = kind:get()
				return if which == "every" or which == "at" then which else "daily"
			end, {
				daily = daily_fields,
				every = every_fields,
				at = once_fields,
			}),
			ui.column {
				w_full = true,
				gap = "$space.2",
				ds.Text { ui.t("agents.routines.edit.target"), style = "label" },
				ds.Segmented {
					value = target,
					label = ui.t("agents.routines.edit.target"),
					fill = true,
					options = {
						{ value = "main", label = ui.t("agents.routines.target.main") },
						{ value = "task", label = ui.t("agents.routines.target.task") },
					},
				},
			},
		},
	}
end

local function remove()
	local r = removing:peek()
	if not r or removing_busy:peek() then
		return
	end
	removing_busy:set(true)
	roster.delete_routine(r.agentId, r.id):after(function()
		ui.batch(function()
			removing_busy:set(false)
			removing_open:set(false)
		end)
	end, function(err: any)
		removing_busy:set(false)
		toast.show { title = ui.t("agents.routines.delete.failed"):get(), body = parts.why(err), tone = "danger" }
	end)
end

local function remove_dialog(): Node
	return ds.Dialog {
		open = removing_open,
		title = (function(): string
			local r = removing:get()
			return ui.t("agents.routines.delete.title", { title = if r then r.title else "" }):get()
		end) :: any,
		body = ui.t("agents.routines.delete.body"),
		tone = "danger",
		size = "sm",
		confirm = {
			label = ui.t("common.delete"),
			keep_open = true,
			busy = function(): boolean
				return removing_busy:get()
			end,
			on_click = remove,
		},
	}
end

-- The dialogs the routines of any agent share: one of each on a page.
function M.Dialogs(): Node
	return ui.column { edit_dialog(), remove_dialog() }
end

local function row(agent: string, locked: () -> boolean)
	return function(_r: roster.Routine, _i: number, now: State<roster.Routine>): Node
		local on = ui.use_state(now:peek().enabled)
		ui.effect(function()
			on:set(now:get().enabled)
		end)
		local function switched(to: boolean)
			if locked() then
				on:set(not to)
				return
			end
			local r = table.clone(now:peek())
			r.enabled = to
			roster.save_routine(r):after(function() end, function(err: any)
				on:set(not to)
				toast.show { title = ui.t("agents.routines.switch_failed"):get(), body = parts.why(err), tone = "danger" }
			end)
		end
		local function run()
			local r = now:peek()
			roster.run_routine(agent, r.id):after(function()
				toast.show { title = ui.t("agents.routines.ran_now"):get(), body = r.title }
			end, function(err: any)
				toast.show { title = ui.t("agents.routines.run_failed"):get(), body = parts.why(err), tone = "danger" }
			end)
		end
		return ds.Surface {
			kind = "raised",
			class = "agent-routine",
			w_full = true,
			px = "$space.3",
			py = "$space.3",
			ui.row {
				w_full = true,
				items = "center",
				gap = "$space.3",
				ui.column {
					grow = 1,
					min_w = 0,
					gap = "$space.1",
					ds.Text {
						function(): string
							return now:get().title
						end,
						style = "body",
						truncate = true,
						literal = true,
					},
					ds.Text {
						function(): string
							local r = now:get()
							return `{M.schedule_words(r.schedule)} · {ui.t(`agents.routines.to.{if r.target == "task" then "task" else "main"}`):get()}`
						end,
						style = "caption",
						tone = "secondary",
						truncate = true,
						literal = true,
					},
					ui.show(
						function(): boolean
							return now:get().lastError ~= nil
						end,
						ds.Text {
							function(): string
								return ui.t("agents.routines.failed", { why = now:get().lastError or "" }):get()
							end,
							style = "caption",
							tone = "danger",
							wrap = true,
							literal = true,
						},
						ds.Text {
							function(): string
								return standing(now:get())
							end,
							style = "caption",
							tone = "tertiary",
							truncate = true,
							literal = true,
						}
					),
				},
				ds.IconButton {
					icon = "action-play",
					label = ui.t("agents.routines.run_now"),
					size = "sm",
					tone = "quiet",
					disabled = locked,
					on_click = run,
				},
				ds.IconButton {
					icon = "pen",
					label = ui.t("common.edit"),
					size = "sm",
					tone = "quiet",
					disabled = locked,
					on_click = function()
						M.open(agent, now:peek())
					end,
				},
				ds.IconButton {
					icon = "trash-bin-minimalistic",
					label = ui.t("common.delete"),
					size = "sm",
					tone = "quiet",
					disabled = locked,
					on_click = function()
						ui.batch(function()
							removing:set(now:peek())
							removing_busy:set(false)
							removing_open:set(true)
						end)
					end,
				},
				-- The switch takes no `disabled`: dimmed, and turned back where it can't be written.
				ui.div { dim = locked, shrink = 0, ds.Switch { value = on, label = ui.t("agents.routines.on"), on_change = switched } },
			},
		}
	end
end

-- The routines of the agent `agent`, kept in step while the section is on the page.
M.Section = ui.component(function(props: { agent: string, disabled: (() -> boolean)? }): Node
	local agent = props.agent
	-- Asked for, and no answer in time (or nobody to ask): the page says it couldn't read them, rather than waiting in silence. An answer that comes later still shows.
	local unheard = ui.use_state(false)
	local alive = true
	local asked = pcall(ui.invoke, "roster.watch_routines", { agent = agent })
	if not asked then
		unheard:set(true)
	else
		ui.after(M.SLOW_MS, function()
			if alive then
				unheard:set(true)
			end
		end)
	end
	ui.on_cleanup(function()
		alive = false
		pcall(ui.invoke, "roster.watch_routines", { agent = agent, stop = true })
	end)
	local function now(): roster.Routines
		local r = roster.routines:get()
		if r.agent == agent and (r.state == "ready" or r.state == "failed") then
			return r
		end
		return { state = if unheard:get() then "failed" else "loading", routines = {} }
	end
	local list = ui.computed(function(): { roster.Routine }
		return now().routines or {}
	end)
	-- Nothing is written to a computer that can't keep it, and the person is told why.
	local function unable(): boolean
		return M.unable(agent)
	end
	local function locked(): boolean
		return unable() or (props.disabled ~= nil and props.disabled())
	end
	return ui.column {
		id = "agent-routines",
		w_full = true,
		grow = 1,
		min_h = 0,
		gap = "$space.3",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.3",
			ds.Text { ui.t("agents.routines.hint"), style = "caption", tone = "tertiary", grow = 1, min_w = 0, wrap = true },
			ds.Button {
				ui.t("agents.routines.new") :: any,
				tone = "secondary",
				size = "sm",
				disabled = locked,
				on_click = function()
					M.open(agent, nil)
				end,
			},
		},
		ui.show(
			unable,
			ui.column {
				id = "agent-routines-unable",
				w_full = true,
				ds.Callout {
					tone = "warning",
					title = ui.t("agents.routines.unable_title") :: any,
					body = function(): string
						local a = roster.agent(agent)
						local name = if a then model.device_name(a.runDeviceId or a.homeDeviceId) else nil
						return ui.t("agents.routines.unable_body", { device = name or ui.t("agents.routines.its_computer"):get() }):get()
					end,
				},
			}
		),
		ui.presence(function(): string
			local r = now()
			if r.state == "failed" then
				return "failed"
			elseif r.state ~= "ready" then
				return "loading"
			end
			return if #r.routines == 0 then "empty" else "list"
		end, function(shown: string): Node
			if shown == "failed" then
				return ds.EmptyState {
					icon = "wifi-off",
					title = ui.t("agents.routines.unread_title") :: any,
					body = ui.t("agents.routines.unread_body") :: any,
					fill = true,
				}
			elseif shown == "loading" then
				return ui.column {
					w_full = true,
					gap = "$space.3",
					label = ui.t("common.loading"),
					live = "polite",
					ds.SkeletonRow { title = 110, line = 180, trail = 28 },
				}
			elseif shown == "empty" then
				return ds.EmptyState {
					icon = "clock-circle",
					title = ui.t("agents.routines.empty_title") :: any,
					body = ui.t("agents.routines.empty_body") :: any,
					fill = true,
				}
			end
			return ui.scroll {
				w_full = true,
				h_full = true,
				min_h = 0,
				ui.each(list, row(agent, locked), {
					key = function(r: roster.Routine): string
						return r.id
					end,
					id = "agent-routines-list",
					w_full = true,
					max_w = WIDE,
					gap = "$space.2",
					pb = "$space.6",
				}),
			}
		end, { w_full = true, grow = 1, min_h = 0 }),
	}
end)

return M
