-- One agent's routines: what it does on a schedule with nobody asking, and the dialog that sets one.

local ds = require("@ds")
local locale = require("@ds/locale")
local toast = require("@ds/toast")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local routines = require("@account/routines")
local links = require("@ds/links")
local route = require("@app/screens/shell/route")
local field_label = require("@ds/field").label
local Menu = require("@ds/menu")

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

-- What starts it: "schedule", or "github" where the computer that keeps it can watch GitHub.
local starts = ui.state("agent_routine_starts", "schedule")
local repo = ui.state("agent_routine_repo", "")
local events = ui.state("agent_routine_events", {} :: { string })
local branch = ui.state("agent_routine_branch", "")
local labels = ui.state("agent_routine_labels", "")
local from = ui.state("agent_routine_from", "collaborators")
local look = ui.state("agent_routine_look", routines.MIN_LOOK)
local cap = ui.state("agent_routine_cap", routines.DEFAULT_CAP)
local overlap = ui.state("agent_routine_overlap", "skip")
-- The routine as it was: what this dialog doesn't show goes back as it came.
local kept = ui.state("agent_routine_kept", nil :: any)
-- The last check of the trigger: what it was for, and what GitHub said.
local checked = ui.state("agent_routine_checked", nil :: any)

-- Counts each routine saved or deleted here: the overview of every agent's reads them again.
M.changed = ui.state("agent_routine_changed", 0)

local history_open = ui.state("agent_routine_history_open", false)
local history_of = ui.state("agent_routine_history", nil :: roster.Routine?)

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
	local t = (r :: any).trigger
	if t and r.enabled then
		return locale.s("agents.routines.looks", { n = if r.schedule.kind == "every" then r.schedule.minutes or routines.MIN_LOOK else routines.MIN_LOOK })
	end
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
		local t: any = if routine then (routine :: any).trigger else nil
		starts:set(if t then "github" else "schedule")
		repo:set(if t then t.repo or "" else "")
		events:set(if t and t.events then table.clone(t.events) else { "prOpened" })
		branch:set(if t then t.branch or "" else "")
		labels:set(if t and t.labels then table.concat(t.labels, ", ") else "")
		from:set(if t and t.from == "anyone" then "anyone" else "collaborators")
		look:set(if t and s and s.kind == "every" then math.max(routines.MIN_LOOK, s.minutes or routines.MIN_LOOK) else routines.MIN_LOOK)
		cap:set(if routine and (routine :: any).maxRunsPerDay then (routine :: any).maxRunsPerDay else routines.DEFAULT_CAP)
		overlap:set(if routine and (routine :: any).overlap == "queue" then "queue" else "skip")
		kept:set(routine)
		checked:set(nil)
		busy:set(false)
		tried:set(false)
		open:set(true)
	end)
end

local function every_minutes(): number
	return math.floor(amount:get()) * (UNITS[unit:get()] or 1)
end

-- The trigger as the fields say it.
local function trigger_now(): routines.Trigger
	local said: { string } = {}
	for word in string.gmatch(labels:get(), "[^,]+") do
		local l = trimmed(word)
		if l ~= "" and not table.find(said, l) then
			table.insert(said, l)
		end
	end
	local chosen = events:get()
	local branched, labelled = false, false
	for _, e in chosen do
		branched = branched or routines.BRANCHED[e] == true
		labelled = labelled or routines.LABELLED[e] == true
	end
	local b = trimmed(branch:get())
	return {
		kind = "github",
		repo = trimmed(repo:get()),
		events = table.clone(chosen),
		branch = if branched and b ~= "" then b else nil,
		labels = if labelled and #said > 0 then said else nil,
		from = if from:get() == "anyone" then "anyone" else "collaborators",
	}
end

-- What the trigger lacks before it can be saved, if anything.
local function trigger_wrong(): string?
	if not routines.repo_ok(trimmed(repo:get())) then
		return "repo"
	elseif #events:get() == 0 then
		return "events"
	end
	return nil
end

local function save()
	if busy:peek() or M.unable(for_agent:peek()) then
		return
	end
	tried:set(true)
	local called, words = trimmed(title:peek()), trimmed(prompt:peek())
	local schedule: roster.Schedule
	local which = kind:peek()
	local by_github = starts:peek() == "github"
	local trigger: routines.Trigger? = nil
	if by_github then
		if trigger_wrong() then
			return
		end
		trigger = trigger_now()
		-- With a trigger the schedule is how often its computer looks.
		schedule = { kind = "every", minutes = math.max(routines.MIN_LOOK, math.floor(look:peek())) }
	elseif which == "every" then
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
	local draft: any = {
		id = editing:peek(),
		agentId = for_agent:peek(),
		title = called,
		prompt = words,
		schedule = schedule,
		target = target:peek() :: any,
		-- A new moment to fire at means it should fire; anything else stays paused if it was.
		enabled = (not by_github and which == "at") or was_on:peek(),
	}
	local was: any = kept:peek()
	if trigger then
		draft.trigger = trigger
		draft.maxRunsPerDay = math.clamp(math.floor(cap:peek()), 1, routines.MAX_CAP)
		draft.overlap = overlap:peek()
	elseif was and not was.trigger then
		-- A schedule's own limit and overlap, set elsewhere, stay.
		draft.maxRunsPerDay, draft.overlap = was.maxRunsPerDay, was.overlap
	end
	roster
		.save_routine(draft)
		:after(function()
			ui.batch(function()
				busy:set(false)
				open:set(false)
				M.changed:set(M.changed:peek() + 1)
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
			gap = "$wavex.space.tight",
			field_label(ui.t("agents.routines.edit.days")),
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

local function event_box(e: string): Node
	return ds.Checkbox {
		value = function(): boolean
			return table.find(events:get(), e) ~= nil
		end,
		on_change = function(on: boolean)
			local next: { string } = {}
			for _, each in routines.EVENTS do
				if (each == e and on) or (each ~= e and table.find(events:peek(), each)) then
					table.insert(next, each)
				end
			end
			events:set(next)
		end,
		label = ui.t(`agents.routines.trigger.event.{e}`),
	}
end

local function any_of(set: { [string]: boolean }): boolean
	for _, e in events:get() do
		if set[e] then
			return true
		end
	end
	return false
end

-- What GitHub says of the trigger as it stands, a moment after the person stops typing.
local Check = ui.component(function(): Node
	local asked = 0
	local function key(): string?
		if not open:get() or starts:get() ~= "github" or trigger_wrong() then
			return nil
		end
		local t = trigger_now()
		return `{t.repo}|{table.concat(t.events, ",")}|{t.branch or ""}|{table.concat(t.labels or {}, ",")}|{t.from}`
	end
	local function ask(k: string)
		asked += 1
		local mine = asked
		checked:set({ key = k, state = "checking" })
		routines.check_trigger(trigger_now(), for_agent:peek()):after(function(result: any)
			if mine == asked then
				checked:set({ key = k, state = "done", result = result })
			end
		end, function(err: any)
			if mine == asked then
				local why = parts.why(err)
				checked:set({ key = k, state = if why == "unsupported" then "unsupported" else "failed", why = why })
			end
		end)
	end
	ui.effect(function()
		local k = key()
		asked += 1
		if not k then
			return
		end
		local now = checked:peek()
		if now and now.key == k and now.state ~= "checking" then
			return
		end
		local mine = asked
		ui.after(600, function()
			if mine == asked then
				ask(k)
			end
		end)
	end)
	local function said(): (string?, boolean)
		local c = checked:get()
		local k = key()
		if not c or c.key ~= k or k == nil then
			return nil, false
		end
		if c.state == "checking" then
			return ui.t("agents.routines.check.checking", { repo = trimmed(repo:get()) }):get(), false
		elseif c.state == "failed" then
			return ui.t("agents.routines.check.failed", { why = c.why or "" }):get(), true
		elseif c.state ~= "done" then
			return nil, false
		end
		return routines.check_words(c.result, trimmed(repo:get()), routines.keeper_name(for_agent:get()))
	end
	return ui.show(function(): boolean
		return (said()) ~= nil
	end, ui.row {
		id = "agent-routine-check",
		w_full = true,
		gap = "$space.2",
		items = "start",
		role = "status",
		live = "polite",
		ds.Text {
			function(): string
				return (said()) or ""
			end,
			style = "caption",
			tone = function(): string
				local _, problem = said()
				-- A problem reads a step brighter than a count: calm, but not to be missed.
				return if problem then "secondary" else "tertiary"
			end :: any,
			wrap = true,
			grow = 1,
			min_w = 0,
			literal = true,
		},
		ui.show(function(): boolean
			local _, problem = said()
			return problem
		end, ds.Button {
			ui.t("agents.routines.check.again") :: any,
			tone = "ghost",
			size = "xs",
			on_click = function()
				local k = key()
				if k then
					ask(k)
				end
			end,
		}),
	})
end)

local function labelled(label: any, child: Node, hint: Node?): Node
	-- Labelled as the text fields are, so every field in the dialog reads alike.
	return ui.column {
		w_full = true,
		gap = "$wavex.space.tight",
		field_label(label),
		child,
		hint,
	}
end

local function trigger_fields(): Node
	-- Two even columns, one in a narrow dialog; each box on a row of 28, as the other boxes stand.
	local boxes: { Node } = {}
	for _, e in routines.EVENTS do
		table.insert(boxes, ui.row { h = 28, items = "center", min_w = 0, event_box(e) })
	end
	local grid = ui.ref()
	return ui.column {
		id = "agent-routine-trigger",
		w_full = true,
		gap = "$space.4",
		ds.TextField {
			value = repo,
			label = ui.t("agents.routines.trigger.repo"),
			placeholder = "owner/name",
			font = "$font.mono",
			error = function(): string?
				return if tried:get() and trigger_wrong() == "repo" then ui.t("agents.routines.trigger.repo_bad"):get() else nil
			end,
			w_full = true,
		},
		labelled(
			ui.t("agents.routines.trigger.events"),
			ui.div {
				id = "agent-routine-events",
				ref = grid,
				role = "group",
				label = ui.t("agents.routines.trigger.events"),
				w_full = true,
				grid = true,
				cols = function(): number
					-- The dialog's text column is 410 wide in a wide window and narrower below it.
					return if (grid.width or 410) < 400 then 1 else 2
				end,
				table.unpack(boxes),
			},
			ui.show(function(): boolean
				return tried:get() and trigger_wrong() == "events"
			end, ds.Text { ui.t("agents.routines.trigger.events_none"), style = "caption", tone = "danger" })
		),
		ui.show(function(): boolean
			return any_of(routines.BRANCHED)
		end, ds.TextField {
			value = branch,
			label = ui.t("agents.routines.trigger.branch"),
			placeholder = function(): string
				return ui.t("agents.routines.trigger.branch_any"):get()
			end,
			hint = ui.t("agents.routines.trigger.branch_hint"),
			font = "$font.mono",
			w_full = true,
		}),
		ui.show(function(): boolean
			return any_of(routines.LABELLED)
		end, ds.TextField {
			value = labels,
			label = ui.t("agents.routines.trigger.labels"),
			placeholder = function(): string
				return ui.t("agents.routines.trigger.labels_any"):get()
			end,
			hint = ui.t("agents.routines.trigger.labels_hint"),
			w_full = true,
		}),
		-- Who may start it, each choice with what it means: "anyone" says honestly what it opens.
		ui.column {
			id = "agent-routine-from",
			w_full = true,
			labelled(ui.t("agents.routines.trigger.from"), ds.RadioGroup {
				value = from,
				label = ui.t("agents.routines.trigger.from"),
				options = {
					{ value = "collaborators", label = ui.t("agents.routines.trigger.from_collaborators"), description = ui.t("agents.routines.trigger.collaborators_means") },
					{ value = "anyone", label = ui.t("agents.routines.trigger.from_anyone_choice"), description = ui.t("agents.routines.trigger.anyone_means") },
				},
			}),
		},
		ui.row {
			w_full = true,
			items = "end",
			gap = "$space.4",
			flex_wrap = true,
			-- The unit stands in the field, so the number can't be read as anything else.
			ds.NumberStepper { value = look, min = routines.MIN_LOOK, max = 1440, label = ui.t("agents.routines.trigger.look"), unit = ui.t("agents.routines.trigger.look_unit") },
			ds.NumberStepper { value = cap, min = 1, max = routines.MAX_CAP, label = ui.t("agents.routines.trigger.cap"), unit = ui.t("agents.routines.trigger.cap_unit") },
		},
		labelled(
			ui.t("agents.routines.trigger.overlap"),
			ds.Segmented {
				value = overlap,
				label = ui.t("agents.routines.trigger.overlap"),
				fill = true,
				options = {
					{ value = "skip", label = ui.t("agents.routines.trigger.overlap_skip") },
					{ value = "queue", label = ui.t("agents.routines.trigger.overlap_queue") },
				},
			}
		),
		Check {},
	}
end

local function schedule_fields(): Node
	return ui.column {
		w_full = true,
		gap = "$space.4",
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
			-- First what starts it, where GitHub can: the rest of the dialog follows from it.
			ui.show(function(): boolean
				return routines.can_trigger(for_agent:get()) or starts:get() == "github"
			end, ui.column {
				id = "agent-routine-starts",
				w_full = true,
				labelled(ui.t("agents.routines.starts.label"), ds.RadioGroup {
					value = starts,
					label = ui.t("agents.routines.starts.label"),
					options = {
						{ value = "schedule", label = ui.t("agents.routines.starts.schedule"), description = ui.t("agents.routines.starts.schedule_hint") },
						{ value = "github", label = ui.t("agents.routines.starts.github"), description = ui.t("agents.routines.starts.github_hint") },
					},
				}),
			}),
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
			ui.switch(function(): string
				return if starts:get() == "github" then "github" else "schedule"
			end, {
				schedule = schedule_fields,
				github = trigger_fields,
			}),
			ui.column {
				w_full = true,
				gap = "$wavex.space.tight",
				field_label(ui.t("agents.routines.edit.target")),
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
			M.changed:set(M.changed:peek() + 1)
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

-- One run in a routine's history: what started it, when, how it went, and the ways to the chat and the event.
local function run_row(r: routines.Run): Node
	local skipped = r.status == "skipped"
	local when = if r.at then locale.exact(r.at) else ""
	local tone = if r.status == "failed" then "danger" elseif skipped then "tertiary" else "secondary"
	if skipped then
		-- Skipped runs stay quiet: one line, why, and when.
		return ui.row {
			class = "agent-routine-run",
			w_full = true,
			h = 28,
			gap = "$space.3",
			items = "center",
			ds.Text { routines.result_words(r), style = "caption", tone = "tertiary", grow = 1, min_w = 0, truncate = true, literal = true },
			ds.Text { when, style = "caption", tone = "tertiary", tabular = true, shrink = 0, literal = true },
		}
	end
	local ways: { Node } = {}
	if r.chatId then
		table.insert(ways, ds.Button {
			ui.t("agents.routines.runs.open_chat") :: any,
			tone = "ghost",
			size = "xs",
			flush = if #ways == 0 then "start" else nil,
			on_click = function()
				history_open:set(false)
				route.open_session(r.chatId :: string)
			end,
		})
	end
	if r.event and r.event.url then
		table.insert(ways, ds.Button {
			ui.t("agents.routines.runs.open_event") :: any,
			tone = "ghost",
			size = "xs",
			flush = if #ways == 0 then "start" else nil,
			on_click = function()
				links.open(r.event.url :: string)
			end,
		})
	end
	return ui.column {
		class = "agent-routine-run",
		w_full = true,
		py = "$space.2",
		gap = "$space.1",
		ui.row {
			w_full = true,
			gap = "$space.3",
			items = "center",
			ds.Text { routines.cause_words(r), style = "body", grow = 1, min_w = 0, truncate = true, literal = true },
			ds.Text { when, style = "caption", tone = "tertiary", tabular = true, shrink = 0, literal = true },
		},
		ui.row {
			w_full = true,
			gap = "$space.2",
			items = "center",
			ui.show(r.status == "running", ds.ProgressRing { size = 12, tone = "neutral", label = ui.t("agents.routines.runs.running") }),
			ds.Text { routines.result_words(r), style = "caption", tone = tone :: any, grow = 1, min_w = 0, wrap = true, literal = true },
		},
		if #ways > 0 then ui.row { w_full = true, gap = "$space.2", items = "center", table.unpack(ways) } else nil,
	}
end

-- A routine's history while it is open: its runs as they come, older ones on asking.
local History = ui.component(function(props: { routine: roster.Routine }): Node
	local id = props.routine.id
	local older = ui.use_state({} :: { routines.Run })
	local more = ui.use_state("idle")
	routines.watch_runs(id, props.routine.agentId)
	ui.on_cleanup(function()
		routines.watch_runs(id, props.routine.agentId, true)
	end)
	local function now(): routines.Runs
		local r = routines.runs_now:get()
		return if r.routine == id then r else { state = "loading", runs = {} }
	end
	local function all(): { routines.Run }
		local out = table.clone(now().runs or {})
		for _, r in older:get() do
			table.insert(out, r)
		end
		return out
	end
	local function load_older()
		local list = all()
		local last = list[#list]
		if not last or more:peek() == "loading" then
			return
		end
		more:set("loading")
		routines.older(id, last.at, props.routine.agentId):after(function(got: any)
			local next = table.clone(older:peek())
			for _, r in got or {} do
				table.insert(next, r)
			end
			older:set(next)
			more:set(if #(got or {}) < 50 then "end" else "idle")
		end, function(err: any)
			more:set("failed")
			toast.show { title = ui.t("agents.routines.runs.older_failed"):get(), body = parts.why(err), tone = "danger" }
		end)
	end
	return ui.presence(function(): string
		local r = now()
		if r.state == "failed" then
			return "failed"
		elseif r.state ~= "ready" then
			return "loading"
		end
		return if #r.runs == 0 then "empty" else `list:{#all()}`
	end, function(shown: string): Node
		if shown == "failed" then
			return ds.EmptyState {
				icon = "wifi-off",
				title = ui.t("agents.routines.runs.unread_title") :: any,
				body = (now().error or ui.t("agents.routines.runs.unread_body"):get()) :: any,
				size = "sm",
			}
		elseif shown == "loading" then
			return ui.column {
				w_full = true,
				gap = "$space.3",
				label = ui.t("common.loading"),
				live = "polite",
				ds.SkeletonRow { title = 160, line = 120 },
				ds.SkeletonRow { title = 120, line = 180 },
			}
		elseif shown == "empty" then
			return ds.EmptyState {
				icon = "clock-circle",
				title = ui.t("agents.routines.runs.empty_title") :: any,
				body = ui.t("agents.routines.runs.empty_body") :: any,
				size = "sm",
			}
		end
		local rows: { Node } = {}
		for i, r in all() do
			if i > 1 then
				table.insert(rows, ds.Divider {})
			end
			table.insert(rows, run_row(r))
		end
		-- The older-runs button goes last, after every row (unpack only spreads at the end of a list).
		table.insert(rows, ui.show(function(): boolean
				return #all() >= 50 and more:get() ~= "end"
			end, ui.row {
				w_full = true,
				pt = "$space.2",
				ds.Button {
					ui.t("agents.routines.runs.older") :: any,
					tone = "ghost",
					size = "sm",
					flush = "start",
					busy = function(): boolean
						return more:get() == "loading"
					end,
					on_click = load_older,
				},
			}))
		return ui.column {
			id = "agent-routine-runs",
			w_full = true,
			role = "list",
			label = ui.t("agents.routines.runs.title", { title = props.routine.title }),
			table.unpack(rows),
		}
	end, { w_full = true })
end)

local function history_dialog(): Node
	return ds.Dialog {
		open = history_open,
		title = function(): string
			local r = history_of:get()
			return ui.t("agents.routines.runs.title", { title = if r then r.title else "" }):get()
		end,
		size = "md",
		cancel = ui.t("common.close") :: any,
		ui.presence(function(): string
			local r = history_of:get()
			return if r and history_open:get() then `{r.agentId}:{r.id}` else ""
		end, function(key: string): Node
			local r = history_of:peek()
			if key == "" or not r then
				return ui.div {}
			end
			return ui.column {
				w_full = true,
				gap = "$space.3",
				ds.Text {
					if (r :: any).trigger then routines.trigger_words((r :: any).trigger) else M.schedule_words(r.schedule),
					style = "caption",
					tone = "tertiary",
					wrap = true,
					literal = true,
				},
				History { routine = r },
			}
		end, { w_full = true }),
	}
end

-- Opens the history of `routine`.
function M.open_history(routine: roster.Routine)
	ui.batch(function()
		history_of:set(routine)
		history_open:set(true)
	end)
end

-- The dialogs the routines of any agent share: one of each on a page.
function M.Dialogs(): Node
	return ui.column { edit_dialog(), remove_dialog(), history_dialog() }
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
							local t = (r :: any).trigger
							local when = if t then routines.trigger_words(t) else M.schedule_words(r.schedule)
							return `{when} · {ui.t(`agents.routines.to.{if r.target == "task" then "task" else "main"}`):get()}`
						end,
						style = "caption",
						tone = "secondary",
						wrap = true,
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
				-- What it did lately, where its computer keeps a history.
				ui.show(function(): boolean
					return routines.can_trigger(agent)
				end, ds.IconButton {
					icon = "clock-circle",
					label = ui.t("agents.routines.runs.open"),
					size = "sm",
					tone = "quiet",
					on_click = function()
						M.open_history(now:peek())
					end,
				}),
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

-- Every agent's routines on one page, on whichever device each agent runs (route "routines", the palette's Routines):
-- what failed last time, then what was skipped, then the rest. A row opens the routine's editor; Run now and the switch
-- are the agent tab's. Each agent's are read once when the page opens (roster.list_routines), and again after a change.
type Shown = { r: roster.Routine, agent: roster.Agent, last: routines.Run?, sorted: string }
type Read = { state: string, rows: { Shown }, unread: { string } }

local function where_words(a: roster.Agent): string
	local device = model.device_name(a.runDeviceId or a.homeDeviceId)
	return if device then `{a.name} · {device}` else a.name
end

-- How it went last: from the run history where its computer keeps one, else from what the routine itself says.
local function last_words(s: Shown): string?
	local run = s.last
	if run then
		local said = routines.result_words(run)
		return if run.at then locale.s("agents.routines.overview.last", { time = locale.exact(run.at), result = said }) else said
	end
	if s.r.lastError then
		return ui.t("agents.routines.failed", { why = s.r.lastError }):get()
	end
	if s.r.last then
		return locale.s("agents.routines.ran", { time = locale.exact(s.r.last) })
	end
	return nil
end

local function sorted_as(r: roster.Routine, last: routines.Run?): string
	if (last and last.status == "failed") or (not last and r.lastError ~= nil) then
		return "failed"
	elseif last and last.status == "skipped" then
		return "skipped"
	end
	return "rest"
end

local function overview_row(on_change: () -> ())
	return function(_s: Shown, _i: number, now: State<Shown>): Node
		local s0 = now:peek()
		local agent = s0.agent.id
		local function locked(): boolean
			return M.unable(agent)
		end
		local on = ui.use_state(s0.r.enabled)
		ui.effect(function()
			on:set(now:get().r.enabled)
		end)
		local function switched(to: boolean)
			if locked() then
				on:set(not to)
				return
			end
			local r = table.clone(now:peek().r)
			r.enabled = to
			roster.save_routine(r):after(on_change, function(err: any)
				on:set(not to)
				toast.show { title = ui.t("agents.routines.switch_failed"):get(), body = parts.why(err), tone = "danger" }
			end)
		end
		local function run()
			local r = now:peek().r
			roster.run_routine(agent, r.id):after(function()
				toast.show { title = ui.t("agents.routines.ran_now"):get(), body = r.title }
				on_change()
			end, function(err: any)
				toast.show { title = ui.t("agents.routines.run_failed"):get(), body = parts.why(err), tone = "danger" }
			end)
		end
		return ds.Surface {
			kind = "raised",
			class = "routine-overview-row",
			w_full = true,
			px = "$space.3",
			py = "$space.3",
			ui.row {
				w_full = true,
				items = "center",
				gap = "$space.3",
				ui.button {
					grow = 1,
					min_w = 0,
					p = 0,
					bg = "#00000000",
					rounded = "$radius.sm",
					label = function(): string
						return ui.t("agents.routines.overview.edit", { title = now:get().r.title }):get()
					end,
					on_click = function()
						local s = now:peek()
						M.open(s.agent.id, s.r)
					end,
					ui.column {
						w_full = true,
						min_w = 0,
						gap = "$space.1",
						ds.Text {
							function(): string
								return now:get().r.title
							end,
							style = "body",
							truncate = true,
							literal = true,
						},
						ds.Text {
							function(): string
								return where_words(now:get().agent)
							end,
							style = "caption",
							tone = "secondary",
							truncate = true,
							literal = true,
						},
						ds.Text {
							function(): string
								local r = now:get().r
								local t = (r :: any).trigger
								local when = if t then routines.trigger_words(t) else M.schedule_words(r.schedule)
								local ahead = standing(r)
								return if ahead ~= "" then `{when} · {ahead}` else when
							end,
							style = "caption",
							tone = "secondary",
							wrap = true,
							literal = true,
						},
						-- How it went last time: red when it failed, amber when it was skipped.
						ui.show(function(): boolean
							return last_words(now:get()) ~= nil
						end, ui.text {
							function(): string
								return last_words(now:get()) or ""
							end,
							text_size = "$font.size.sm",
							line_height = "$font.line.sm",
							color = function(): string
								local sorted = now:get().sorted
								return if sorted == "failed" then "$danger" elseif sorted == "skipped" then "$wavex.tone.warning.ink" else "$text.tertiary"
							end,
							wrap = true,
							literal = true,
						}),
					},
				},
				ds.IconButton {
					icon = "action-play",
					label = ui.t("agents.routines.run_now"),
					size = "sm",
					tone = "quiet",
					disabled = locked,
					on_click = run,
				},
				ui.div { dim = locked, shrink = 0, ds.Switch { value = on, label = ui.t("agents.routines.on"), on_change = switched } },
			},
		}
	end
end

M.Overview = ui.component(function(): Node
	local read = ui.use_state({ state = "loading", rows = {}, unread = {} } :: Read)
	local alive = true
	ui.on_cleanup(function()
		alive = false
	end)
	local round = 0
	local function load()
		round += 1
		local mine = round
		local agents: { roster.Agent } = {}
		for _, a in model.live:peek() do
			table.insert(agents, a)
		end
		if #agents == 0 then
			read:set({ state = "ready", rows = {}, unread = {} })
			return
		end
		local rows: { Shown } = {}
		local unread: { string } = {}
		local left = #agents
		local function settle()
			left -= 1
			if left > 0 or not alive or mine ~= round then
				return
			end
			local rank = { failed = 1, skipped = 2, rest = 3 }
			table.sort(rows, function(a: Shown, b: Shown): boolean
				if a.sorted ~= b.sorted then
					return rank[a.sorted] < rank[b.sorted]
				end
				if a.agent.name ~= b.agent.name then
					return a.agent.name < b.agent.name
				end
				return a.r.title < b.r.title
			end)
			read:set({ state = if #rows == 0 and #unread == #agents then "failed" else "ready", rows = rows, unread = unread })
		end
		for _, a in agents do
			local asked, promise = pcall(roster.list_routines, a.id)
			if not asked then
				table.insert(unread, a.name)
				settle()
				continue
			end
			promise:after(function(list: any)
				local mine_list: { roster.Routine } = if type(list) == "table" then list else {}
				if #mine_list == 0 then
					settle()
					return
				end
				-- The newest run of each, where the computer keeps a history; a routine waits for its own.
				local waiting = #mine_list
				for _, r in mine_list do
					local function put(last: routines.Run?)
						table.insert(rows, { r = r, agent = a, last = last, sorted = sorted_as(r, last) })
						waiting -= 1
						if waiting == 0 then
							settle()
						end
					end
					if routines.can_trigger(a.id) then
						routines.last_run(r.id, a.id):after(function(runs: any)
							put(if type(runs) == "table" and type(runs[1]) == "table" then runs[1] else nil)
						end, function()
							put(nil)
						end)
					else
						put(nil)
					end
				end
			end, function()
				table.insert(unread, a.name)
				settle()
			end)
		end
	end
	-- Read again after a change made here, and when the agents change.
	local seen = ""
	ui.effect(function()
		local ids: { string } = {}
		for _, a in model.live:get() do
			table.insert(ids, a.id)
		end
		local key = `{M.changed:get()}|{table.concat(ids, ",")}`
		if key ~= seen then
			seen = key
			load()
		end
	end)
	local list = ui.computed(function(): { Shown }
		return read:get().rows
	end)
	local function count(which: string): number
		local n = 0
		for _, s in read:get().rows do
			if s.sorted == which then
				n += 1
			end
		end
		return n
	end
	-- New routine: for the one agent there is, else for the one picked.
	local menu_open = ui.use_state(false)
	local function new_routine()
		local live = model.live:peek()
		if #live == 1 then
			M.open(live[1].id, nil)
		else
			menu_open:set(not menu_open:peek())
		end
	end
	local new_button = ds.Button {
		ui.t("agents.routines.new") :: any,
		id = "routines-overview-new",
		tone = "secondary",
		size = "sm",
		disabled = function(): boolean
			return #model.live:get() == 0
		end,
		on_click = new_routine,
	}
	local new_menu = ui.menu(Menu.panel {
		open = menu_open,
		anchor = new_button,
		placement = { side = "bottom", align = "end", offset = 6 },
		w = 240,
		Menu.Group {
			heading = ui.t("agents.routines.overview.for_whom"),
			ui.each(model.live, function(_a: roster.Agent, _i: number, a: State<roster.Agent>): Node
				return Menu.Row {
					label = function(): string
						return where_words(a:get())
					end,
					on_click = function()
						menu_open:set(false)
						M.open(a:peek().id, nil)
					end,
				}
			end, {
				key = function(a: roster.Agent): string
					return a.id
				end,
			}),
		},
	})
	local function section(which: string, words: string): Node
		return ui.show(function(): boolean
			return count(which) > 0
		end, ui.column {
			id = `routines-overview-{which}`,
			w_full = true,
			gap = "$space.2",
			ds.Text {
				function(): string
					return ui.t(words, { n = count(which) }):get()
				end,
				style = "caption",
				tone = "tertiary",
			},
			ui.each(
				ui.computed(function(): { Shown }
					local out: { Shown } = {}
					for _, s in list:get() do
						if s.sorted == which then
							table.insert(out, s)
						end
					end
					return out
				end),
				overview_row(load),
				{
					key = function(s: Shown): string
						return `{s.agent.id}:{s.r.id}`
					end,
					w_full = true,
					gap = "$space.2",
				}
			),
		})
	end
	return ui.column {
		id = "routines-overview",
		w_full = true,
		grow = 1,
		min_h = 0,
		gap = "$space.3",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.3",
			ds.Text {
				ui.t("agents.routines.overview.line") :: any,
				style = "caption",
				tone = "tertiary",
				grow = 1,
				min_w = 0,
				wrap = true,
			},
			new_menu,
		},
		ui.presence(function(): string
			local r = read:get()
			return if r.state == "ready" then table.concat(r.unread, ", ") else ""
		end, function(names: string): Node
			if names == "" then
				return ui.div {}
			end
			return ds.Callout { tone = "warning", title = ui.t("agents.routines.overview.unread", { names = names }) :: any }
		end, { w_full = true }),
		ui.presence(function(): string
			local r = read:get()
			if r.state ~= "ready" then
				return r.state
			end
			return if #r.rows == 0 then "empty" else "list"
		end, function(shown: string): Node
			if shown == "failed" then
				return ds.EmptyState {
					icon = "wifi-off",
					title = ui.t("agents.routines.unread_title") :: any,
					body = ui.t("agents.routines.overview.unread_all") :: any,
					fill = true,
				}
			elseif shown == "loading" then
				return ui.column {
					w_full = true,
					gap = "$space.3",
					label = ui.t("common.loading"),
					live = "polite",
					ds.SkeletonRow { title = 110, line = 180, trail = 28 },
					ds.SkeletonRow { title = 140, line = 220, trail = 28 },
				}
			elseif shown == "empty" then
				return ds.EmptyState {
					icon = "calendar",
					title = ui.t("agents.routines.overview.empty") :: any,
					fill = true,
				}
			end
			return ui.scroll {
				w_full = true,
				h_full = true,
				min_h = 0,
				ui.column {
					id = "routines-overview-list",
					w_full = true,
					max_w = WIDE,
					gap = "$space.5",
					pb = "$space.6",
					section("failed", "agents.routines.overview.failed"),
					section("skipped", "agents.routines.overview.skipped"),
					section("rest", "agents.routines.overview.rest"),
				},
			}
		end, { w_full = true, grow = 1, min_h = 0 }),
	}
end)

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
			ds.Text {
				function(): string
					return locale.s(if routines.can_trigger(agent) then "agents.routines.hint_github" else "agents.routines.hint")
				end,
				style = "caption",
				tone = "tertiary",
				grow = 1,
				min_w = 0,
				wrap = true,
			},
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
