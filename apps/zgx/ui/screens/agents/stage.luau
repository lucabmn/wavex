-- The office: every agent at a desk, a pod per group around the chief's glass office. This page says who sits there, what they are on and what just happened; the stage and what floats and flies over it are the design system's (ds/office). Along its foot floats a bar to talk to the chief, the next routine due, and the way to hire one more.

local Office = require("@ds/office")
local Plan = require("@ds/office_plan")
local State = require("@ds/agent_state")
local Status = require("@ds/status")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local private = require("@app/screens/agents/private_cloud")
local voice = require("@app/screens/shell/voice")
local agent_text = require("@app/screens/settings/agent_text")
local ds = require("@ds")

-- The office's own measures and inks, after dontbemichael's studio and GESTALTUNG: kept as they are, off the spacing scale on purpose.
local function R(v: any): any
	return ui.raw(v, "the office's own measure, after its reference")
end

local M = {}

local signals = ui.state("agents_stage_signals", { seq = 0, list = {} } :: Office.Signals)
M.signals = signals
-- What the person is writing to the chief, kept while the window runs.
local draft = ui.state("agents_stage_talk", "")

-- An agent sleeps while the machine it runs in is stopped, or while its own chat is put to sleep until later.
local asleep = ui.computed(function(): { [string]: boolean }
	local out: { [string]: boolean } = {}
	for _, box in roster.sandboxes:get().sandboxes or {} do
		if box.state == "stopped" then
			out[box.agentId] = true
		end
	end
	local own: { [string]: string } = {}
	for _, a in model.live:get() do
		if a.mainChatId then
			own[a.mainChatId] = a.id
		end
	end
	local now = os.time()
	for _, c in sessions.now:get().chats do
		local agent = own[c.id]
		if agent and c.sleep_until and c.sleep_until > now then
			out[agent] = true
		end
	end
	return out
end)

-- How an agent is doing, as the one status its desk shows.
function M.status(id: string): Status.Kind
	local s = model.standing_of(id)
	return State.status(s.mood, s.offline, asleep:get()[id] == true and s.mood ~= "working")
end

local function words(id: string): string
	local s = model.standing_of(id)
	return if M.status(id) == "asleep" then ui.t("agents.mood.asleep"):get() else parts.mood_words(s.mood, s.offline)
end

-- The short word a pill says it in.
local function pill(status: Status.Kind): string
	if status == "input" then
		return ui.t("agents.mood.needs"):get()
	end
	return Status.KINDS[status].label
end

-- What an agent is on now: its newest task at work or waiting on the person; else what its own chat is at, which is newer than any task it left: what it says it needs the person for, or that chat while it works or is stopped on the person, by its title, or as its main chat where its title is only the agent's name; else its newest task still open, or finished and not yet looked at; else that it has nothing.
function M.on_now(a: roster.Agent): string
	local s = model.standing_of(a.id)
	local open: string? = nil
	local finished: string? = nil
	for _, c in s.tasks do
		local lane = model.lane(c)
		if lane == "doing" or lane == "waiting" then
			return c.title
		elseif (lane == "todo" or lane == "blocked") and open == nil then
			open = c.title
		elseif c.status == "done" and finished == nil then
			finished = c.title
		end
	end
	for _, c in sessions.now:get().chats do
		if c.id == a.mainChatId then
			local note = model.note(c)
			if note then
				return agent_text.shown(note)
			elseif c.status == "working" or c.status == "waiting" or c.status == "input" then
				return if c.title ~= "" and c.title ~= a.name then c.title else ui.t("agents.inbox.main"):get()
			end
		end
	end
	if open or finished then
		return (open or finished) :: string
	end
	return ui.t("agents.office.nothing_now"):get()
end

-- How much of what was handed to it is done, or nothing when nothing was.
local function progress(id: string): number?
	local tasks = model.standing_of(id).tasks
	if #tasks == 0 then
		return nil
	end
	local done = 0
	for _, c in tasks do
		if model.lane(c) == "done" then
			done += 1
		end
	end
	return done / #tasks
end

-- How many of its tasks run now.
local function doing(id: string): number
	local n = 0
	for _, c in model.standing_of(id).tasks do
		if model.lane(c) == "doing" then
			n += 1
		end
	end
	return n
end

local function seated(): { Office.Person }
	local calling = if voice.live() then voice.callee() else nil
	local out: { Office.Person } = {}
	for _, a in model.live:get() do
		local s = model.standing_of(a.id)
		local status = M.status(a.id)
		table.insert(out, {
			id = a.id,
			name = a.name,
			group = a.groupId,
			chief = a.chief == true,
			hue = model.hue(a),
			emoji = if a.icon then a.icon.emoji else nil,
			status = status,
			words = words(a.id),
			pill = pill(status),
			line = a.role or "",
			task = M.on_now(a),
			progress = progress(a.id),
			needs = s.needs,
			doing = doing(a.id),
			call = if a.mainChatId == nil or private.pending(a) then "none" elseif calling and calling.id == a.id then "live" else "ready",
		})
	end
	return out
end

-- The groups in their own order: each a pod on the ring, in that order.
local groups = ui.computed(function(): { Office.Group }
	local sorted = table.clone(roster.groups:get())
	table.sort(sorted, function(x: roster.Group, y: roster.Group): boolean
		local a, b = x.orderKey or x.createdAt or "", y.orderKey or y.createdAt or ""
		if a ~= b then
			return a < b
		end
		return x.id < y.id
	end)
	local out: { Office.Group } = {}
	for _, g in sorted do
		table.insert(out, { id = g.id, name = g.name, hue = g.hue })
	end
	return out
end)

-- Every task by its lane, for the board on the chief's wall.
local board = ui.computed(function(): any
	local out = { todo = 0, doing = 0, waiting = 0, blocked = 0, done = 0 }
	for _, card in model.tasks:get() do
		local lane = model.lane(card.chat)
		out[lane] = (out[lane] or 0) + 1
	end
	return out
end)

-- The chief: the first agent named one, whose office is ready.
function M.chief(): roster.Agent?
	for _, a in model.live:get() do
		if a.chief and not private.pending(a) then
			return a
		end
	end
	return nil
end

-- The chief's own numbers: tasks it handed out today, what waits on the person, and its own work still open.
local stats = ui.computed(function(): any
	local c = M.chief()
	if not c then
		return nil
	end
	local start = os.time() - (function(): number
		local t = os.date("*t") :: any
		return t.hour * 3600 + t.min * 60 + t.sec
	end)()
	local delegated = 0
	for _, chat in sessions.now:get().chats do
		if c.mainChatId and chat.assigned_by == c.mainChatId and (chat.created or 0) >= start then
			delegated += 1
		end
	end
	local kept = 0
	for _, t in model.standing_of(c.id).tasks do
		if model.lane(t) ~= "done" then
			kept += 1
		end
	end
	return { delegated = delegated, to_you = model.needing:get(), kept = kept }
end)

-- Every chat of an agent in use, as the stage compares two moments; nothing until both the agents and the chats are known.
function M.look(): Plan.Look?
	local now = sessions.now:get()
	if roster.now:get().state ~= "ready" or now.state ~= "ready" then
		return nil
	end
	local main: { [string]: boolean } = {}
	local seated_ids: { [string]: boolean } = {}
	for _, a in model.live:get() do
		seated_ids[a.id] = true
		if a.mainChatId then
			main[a.mainChatId] = true
		end
	end
	local owner: { [string]: string } = {}
	for _, c in now.chats do
		if c.agent_id and seated_ids[c.agent_id] then
			owner[c.id] = c.agent_id
		end
	end
	local chats: { [string]: Plan.Chat } = {}
	for _, c in now.chats do
		local agent = owner[c.id]
		if agent then
			chats[c.id] = {
				agent = agent,
				by = if c.assigned_by then owner[c.assigned_by] else nil,
				task = not main[c.id],
				state = if model.asks(c) then "needs" elseif c.status == "done" then "done" else "other",
				created = c.created,
			}
		end
	end
	return { chats = chats }
end

-- How long two stay shown at work together once the last task between them went quiet, in seconds.
M.LINK_QUIET = 60

-- Who works with whom now, from the chats themselves: a task one agent handed another (its chat's `assigned_by` is a chat of the first), still at work, or quiet less than `LINK_QUIET`. Each pair once, with how many such tasks are between them. `at` is now, in seconds.
function M.links(at: number?): { Office.Link }
	local now = sessions.now:get()
	local out: { Office.Link } = {}
	if roster.now:get().state ~= "ready" or now.state ~= "ready" then
		return out
	end
	local seated_ids: { [string]: boolean } = {}
	for _, a in model.live:get() do
		seated_ids[a.id] = true
	end
	local owner: { [string]: string } = {}
	for _, c in now.chats do
		if c.agent_id and seated_ids[c.agent_id] then
			owner[c.id] = c.agent_id
		end
	end
	local t = at or os.time()
	local by_pair: { [string]: Office.Link } = {}
	local order: { string } = {}
	for _, c in now.chats do
		local agent = owner[c.id]
		local by = if c.assigned_by then owner[c.assigned_by] else nil
		if agent and by and by ~= agent then
			local updated = c.updated or 0
			-- Seconds, as the list gives them; milliseconds, should a list give those.
			if updated > 1e12 then
				updated = updated / 1000
			end
			local running = c.status == "working" or c.status == "waiting" or c.status == "connecting"
			if running or t - updated < M.LINK_QUIET then
				local key = `{by}>{agent}`
				local l = by_pair[key]
				if not l then
					l = { from = by, to = agent, n = 0 }
					by_pair[key] = l
					table.insert(order, key)
				end
				l.n += 1
			end
		end
	end
	for _, key in order do
		table.insert(out, by_pair[key])
	end
	return out
end

-- How the office stands, for the bar: how many sit in it, how many work, how many need the person.
function M.tally(): { all: number, working: number, needs: number }
	local all, working, needs = 0, 0, 0
	for _, a in model.live:get() do
		all += 1
		local s = M.status(a.id)
		if s == "working" or s == "connecting" or s == "waiting" then
			working += 1
		end
		if s == "input" or s == "approval" or s == "plan" or (model.standing_of(a.id).needs or 0) > 0 then
			needs += 1
		end
	end
	return { all = all, working = working, needs = needs }
end

-- The routine due next, of those this device knows: when, whose, and what.
function M.next_routine(): { at: number, agent: string, title: string }?
	local now = os.time()
	local best: roster.Routine? = nil
	for _, r in roster.routines:get().routines or {} do
		if r.enabled and r.next and r.next > now and (best == nil or r.next < (best :: roster.Routine).next :: number) then
			best = r
		end
	end
	if not best then
		return nil
	end
	local a = roster.agent(best.agentId)
	if not a or a.archived then
		return nil
	end
	return { at = best.next :: number, agent = a.name, title = best.title }
end

-- What the person last said to the chief from the bar, and what the chief's chat said just before: what the bubble over the glass office follows. `phase` is "said" for a moment after sending, then "wait".
type Talk = { chat: string, said: string, before: string?, seq: number, phase: string }
local talk = ui.state("agents_stage_said", nil :: Talk?)
M.talk = talk
-- Why the last send failed, for the words it failed with; gone once they change.
local failed = ui.state("agents_stage_talk_failed", nil :: { why: string, text: string }?)
local said_seq = 0
-- How long the bubble shows what was sent, and how long it keeps the chief's answer.
local SAID_MS = 2200
local SHOWN_MS = 15000

local function chat_of(id: string): sessions.Chat?
	for _, c in sessions.now:get().chats do
		if c.id == id then
			return c
		end
	end
	return nil
end

-- Whether a chat's last line is the person's own words, as a list cuts them to a line.
local function own(said: string, line: string): boolean
	local cut = string.gsub(line, "…$", "")
	return cut == said or (#cut > 0 and string.sub(said, 1, #cut) == cut)
end

-- What the bubble over the glass office says: what was just sent, then the dots while the chief writes, then the last thing its own chat says, once that is new and not the person's.
function M.bubble(): Office.Bubble?
	local t = talk:get()
	if not t then
		return nil
	end
	if t.phase == "said" then
		return { kind = "said", text = t.said }
	end
	local c = chat_of(t.chat)
	if not c then
		return nil
	end
	local line = c.preview
	local running = c.status == "working" or c.status == "waiting"
	if not running and line and line ~= "" and line ~= t.before and not own(t.said, line) then
		return { kind = "reply", text = line }
	end
	return { kind = "typing", text = "" }
end

-- What the office invites the person to do while it has no team: hire one more beside the chief alone, or make a chief where there is none.
function M.invite(): string?
	local live = model.live:get()
	if #live == 0 then
		return nil
	end
	if M.chief() == nil then
		return "chief"
	end
	return if #live == 1 then "hire" else nil
end

-- The bar along the stage's foot: talk to the chief, what runs next, and hire one more; over it, while there is no team, what to do first.
local function foot(on_hire: () -> ()): Node
	local sending = ui.state("agents_stage_sending", false)
	local function send()
		local c = M.chief()
		local text = string.gsub(draft:peek(), "^%s+", "")
		text = string.gsub(text, "%s+$", "")
		if not c or not c.mainChatId or text == "" or sending:peek() then
			return
		end
		local chat = c.mainChatId :: string
		local before = chat_of(chat)
		sending:set(true)
		failed:set(nil)
		-- What the chat screen sends a message with (`store.send`), into the chief's own chat.
		ui.call("chat.send", { session = chat, text = text }):after(function()
			sending:set(false)
			draft:set("")
			said_seq += 1
			local seq = said_seq
			talk:set({ chat = chat, said = text, before = if before then before.preview else nil, seq = seq, phase = "said" })
			ui.after(SAID_MS, function()
				local t = talk:peek()
				if t and t.seq == seq then
					talk:set({ chat = t.chat, said = t.said, before = t.before, seq = seq, phase = "wait" })
				end
			end)
		end, function(err: any)
			sending:set(false)
			-- The words stay, and why they didn't go stands quietly at the field.
			failed:set({ why = parts.why(err), text = draft:peek() })
		end)
	end
	local function chief_name(): string
		local c = M.chief()
		return if c then c.name else ""
	end
	local function why(): string?
		local f = failed:get()
		return if f and f.text == draft:get() then f.why else nil
	end

	-- What fits along the bar, measured: its width, the Hire button's, the next routine's, and the tally's in each of its three forms. The talk field narrows to its least first; then the routine due next gives way; then the tally says less: its numbers with their signs, then only what needs the person.
	local bar_w = ui.state("agents_stage_bar_w", 0)
	local hire_w = ui.state("agents_stage_hire_w", 0)
	local next_w = ui.state("agents_stage_next_w", 0)
	local tally_w = ui.state("agents_stage_tally_w", { full = 0, mid = 0, narrow = 0 })
	-- The talk field keeps 280 beside the routine due next, and narrows to 220 before the tally says less.
	local BAR_GAP, TALK_BESIDE_NEXT, TALK_LEAST = 12, 280, 220
	local function room(with_next: boolean): number
		local c = M.chief()
		local least = if with_next then TALK_BESIDE_NEXT else TALK_LEAST
		local talk = if c and c.mainChatId then least + BAR_GAP else 0
		local hire = if M.invite() == nil then hire_w:get() + BAR_GAP else 0
		local nxt = if with_next then next_w:get() + BAR_GAP else 0
		return bar_w:get() - talk - hire - nxt
	end
	-- Everything the bar decides by is measured: until then nothing is shown that might have to go again.
	local function known(): boolean
		return bar_w:get() > 0
			and tally_w:get().full > 0
			and (M.invite() ~= nil or hire_w:get() > 0)
			and (M.next_routine() == nil or next_w:get() > 0)
	end
	local function tally_form(): string
		local t = tally_w:get()
		if not known() or t.full <= room(false) then
			return "full"
		end
		return if t.mid <= room(false) then "mid" else "narrow"
	end
	local function next_fits(): boolean
		return known() and tally_form() == "full" and tally_w:get().full <= room(true)
	end
	local function tally_words(): string
		local t = M.tally()
		local said = { ui.t("ds.office.count", { n = t.all }):get() }
		if t.working > 0 then
			table.insert(said, ui.t("agents.office.count.working", { n = t.working }):get())
		end
		if t.needs > 0 then
			table.insert(said, ui.t("agents.office.count.needs", { n = t.needs }):get())
		end
		return table.concat(said, " · ")
	end
	-- A number with its sign, for the shorter forms.
	local function counted(sign: Node, n: () -> number): Node
		return ui.row {
			gap = "$space.1",
			items = "center",
			shrink = 0,
			sign,
			ui.text {
				function(): string
					return tostring(n())
				end,
				literal = true,
				tabular = true,
				text_size = "$font.size.md",
				color = "$text.secondary",
			},
		}
	end
	-- The tally in one of its forms: "full" in words, "mid" as numbers with their signs, "narrow" only what needs the person (or, with nothing waiting, how many sit there).
	local function tally_row(form: string, measured: ((w: number) -> ())?): Node
		local people = ds.Icon { name = "users-group-rounded", size = 14, color = "$text.tertiary" }
		local body: { Node } = {}
		if form == "full" then
			body = {
				people,
				ui.text {
					tally_words,
					literal = true,
					tabular = true,
					wrap = false,
					-- 40 high as the bar, its words at 13: at 15 the routine due next no longer finds room at 1440 beside Needs you.
					text_size = "$font.size.md",
					color = "$text.secondary",
				},
			}
		elseif form == "mid" then
			body = {
				counted(people, function(): number
					return M.tally().all
				end),
				ui.show(function(): boolean
					return M.tally().working > 0
				end, counted(Status.StatusDot { kind = "working", size = 8 }, function(): number
					return M.tally().working
				end)),
				ui.show(function(): boolean
					return M.tally().needs > 0
				end, counted(Status.StatusDot { kind = "input", size = 8 }, function(): number
					return M.tally().needs
				end)),
			}
		else
			body = {
				ui.show(function(): boolean
					return M.tally().needs > 0
				end, counted(Status.StatusDot { kind = "input", size = 8 }, function(): number
					return M.tally().needs
				end)),
				ui.show(function(): boolean
					return M.tally().needs == 0
				end, counted(people, function(): number
					return M.tally().all
				end)),
			}
		end
		return ui.row {
			h = 40,
			px = "$space.3",
			gap = "$space.3",
			items = "center",
			shrink = 0,
			rounded = "$radius.lg",
			bg = "$popover.bg",
			border = 1,
			border_color = "$border",
			shadow = "$shadow.sm",
			aria_hidden = measured ~= nil,
			on_resize = if measured
				then function(to: Size)
					measured(to.w)
				end
				else nil,
			table.unpack(body),
		}
	end
	-- The routine due next, whole; `measured` hears its width, for the probe out of sight.
	local function next_row(measured: ((w: number) -> ())?): Node
		return ui.row {
			class = if measured then nil else "agents-office-next",
			h = 40,
			px = "$space.3",
			gap = "$space.2",
			items = "center",
			shrink = 0,
			aria_hidden = measured ~= nil,
			on_resize = if measured
				then function(to: Size)
					measured(to.w)
				end
				else nil,
			rounded = "$radius.lg",
			bg = "$popover.bg",
			border = 1,
			border_color = "$border",
			shadow = "$shadow.sm",
			pointer_events = if measured then "none" else "auto",
			ds.Icon { name = "calendar", size = 14, color = "$text.tertiary" },
			-- 40 high as the bar, its words at 13 as the tally's.
			ui.text { ui.t("agents.office.next"), text_size = "$font.size.md", color = "$text.secondary", shrink = 0 },
			ui.text {
				function(): string
					local r = M.next_routine()
					return if r then os.date("%H:%M", r.at) :: string else ""
				end,
				literal = true,
				tabular = true,
				text_size = "$font.size.md",
				weight = "$font.weight.semibold",
				shrink = 0,
			},
			ui.text {
				function(): string
					local r = M.next_routine()
					return if r then `{agent_text.shown(r.agent)}, {agent_text.shown(r.title)}` else ""
				end,
				literal = true,
				text_size = "$font.size.md",
				color = "$text.secondary",
				wrap = false,
				shrink = 0,
			},
		}
	end
	-- Each form of the tally at its own width, out of sight and out of the way.
	local function measure(form: string): (number) -> ()
		return function(w: number)
			if tally_w:peek()[form] ~= w then
				tally_w:set_key({ form }, w)
			end
		end
	end
	local probes = ui.column {
		absolute = true,
		left = 0,
		top = 0,
		w = 0,
		h = 0,
		items = "start",
		opacity = 0,
		pointer_events = "none",
		aria_hidden = true,
		tally_row("full", measure("full")),
		tally_row("mid", measure("mid")),
		tally_row("narrow", measure("narrow")),
		ui.show(function(): boolean
			return M.next_routine() ~= nil
		end, function(): Node
			return next_row(function(w: number)
				if next_w:peek() ~= w then
					next_w:set(w)
				end
			end)
		end),
	}
	return ui.column {
		w_full = true,
		min_w = 0,
		gap = "$space.3",
		pointer_events = "none",
		-- No team yet: one calm line, with the way to start one.
		ui.show(function(): boolean
			return M.invite() ~= nil
		end, function(): Node
			return ui.row {
				w_full = true,
				justify = "center",
				pointer_events = "none",
				ui.row {
					id = "agents-office-invite",
					-- The lg step round its md button, 4 from its top, foot and right edge with the edge's 1.
					h = 40,
					pl = "$space.4",
					pr = R(3),
					gap = "$space.3",
					items = "center",
					min_w = 0,
					rounded = "$radius.xl",
					bg = "$popover.bg",
					border = 1,
					border_color = "$border",
					shadow = "$shadow.sm",
					pointer_events = "auto",
					ui.text {
						function(): string
							if M.invite() == "chief" then
								return ui.t("agents.office.invite_chief"):get()
							end
							return ui.t("agents.office.invite_hire", { name = chief_name() }):get()
						end,
						literal = true,
						text_size = "$font.size.sm",
						color = "$text.secondary",
						truncate = true,
						min_w = 0,
					},
					ds.Button {
						function(): string
							return if M.invite() == "chief" then ui.t("agents.office.create_chief"):get() else ui.t("agents.office.hire"):get()
						end :: any,
						id = "agents-office-invite-go",
						tone = "primary",
						size = "md",
						on_click = function() if M.invite() == "chief" then require("@app/screens/agents/head").new_agent("chief") else on_hire() end end,
					},
				},
			}
		end),
		ui.row {
			id = "agents-office-bar",
			w_full = true,
			min_w = 0,
			gap = "$space.3",
			items = "end",
			pointer_events = "none",
			relative = true,
			on_resize = function(to: Size)
				if bar_w:peek() ~= to.w then
					bar_w:set(to.w)
				end
			end,
			probes,
			-- Talk to the chief: what is sent goes into the chief's own chat.
			ui.show(function(): boolean
				local c = M.chief()
				return c ~= nil and c.mainChatId ~= nil
			end, function(): Node
				return ui.column {
					w = 380,
					shrink = 1,
					min_w = function(): number
						return if M.next_routine() ~= nil and next_fits() then TALK_BESIDE_NEXT else TALK_LEAST
					end,
					gap = "$space.1",
					pointer_events = "none",
					ui.show(function(): boolean
						return why() ~= nil
					end, function(): Node
						return ui.row {
							id = "agents-office-talk-failed",
							gap = "$space.1",
							items = "center",
							px = "$space.2",
							pointer_events = "auto",
							role = "status",
							ds.Icon { name = "danger-circle", size = 12, color = "$wavex.tone.danger.ink" },
							ui.text {
								function(): string
									local w = why()
									return if w and w ~= "" then `{ui.t("agents.office.talk_failed"):get()}: {w}` else ui.t("agents.office.talk_failed"):get()
								end,
								literal = true,
								text_size = "$font.size.xs",
								color = "$wavex.tone.danger.ink",
								truncate = true,
								min_w = 0,
							},
						}
					end),
					ui.row {
						class = "agents-office-talk",
						w_full = true,
						-- The page's main field: the bar's lg step, as tall and round as everything beside it; its sm Send 6 from its top, foot and right edge with the edge's 1, as in the dock and the chat.
						h = 40,
						pl = "$space.3",
						pr = R(5),
						gap = "$space.2",
						items = "center",
						rounded = "$radius.lg",
						bg = "$popover.bg",
						border = 1,
						border_color = function(): string
							return if why() then "$wavex.tone.danger.ink" else "$border"
						end,
						shadow = "$shadow.md",
						pointer_events = "auto",
						ds.TextField {
							value = draft,
							placeholder = function(): string
								return ui.t("agents.office.talk", { name = chief_name() }):get()
							end,
							name = function(): string
								return ui.t("agents.office.talk_label", { name = chief_name() }):get()
							end,
							quiet = true,
							size = "lg",
							grow = 1,
							on_commit = function()
								send()
							end,
						},
						ds.Button {
							ui.t("agents.office.send") :: any,
							id = "agents-office-send",
							tone = "secondary",
							size = "sm",
							busy = sending,
							disabled = function(): boolean
								return string.match(draft:get(), "%S") == nil
							end,
							on_click = send,
							ds.Icon { name = "arrow-right", size = 14 },
						},
					},
				}
			end),
			-- How the office stands: how many sit in it, how many work, how many need the person; said in fewer words as the bar narrows, never cut.
			ui.row {
				id = "agents-office-tally",
				shrink = 0,
				pointer_events = "auto",
				hidden = function(): boolean
					return M.tally().all == 0
				end,
				label = tally_words,
				ui.switch(tally_form, {
					full = function(): Node
						return tally_row("full")
					end,
					mid = function(): Node
						return tally_row("mid")
					end,
					narrow = function(): Node
						return tally_row("narrow")
					end,
				}),
			},
			-- The routine due next: the first to give way where the bar is short of room, and shown only where it is known to fit.
			ui.show(function(): boolean
				return M.next_routine() ~= nil and next_fits()
			end, function(): Node
				return next_row()
			end),
			-- Hire one more; while the office invites the person to start a team, that line holds the way.
			ui.show(function(): boolean
				return M.invite() == nil
			end, function(): Node
				return ui.div {
					pointer_events = "auto",
					shrink = 0,
					on_resize = function(to: Size)
						if hire_w:peek() ~= to.w then
							hire_w:set(to.w)
						end
					end,
					-- Floats over the floor or the list: on a surface of its own, so nothing shows through.
					rounded = "$radius.lg",
					bg = "$popover.bg",
					shadow = "$shadow.sm",
					ds.Button {
						ds.Icon { name = "plus", size = 14 },
						ui.t("agents.office.hire") :: any,
						id = "agents-office-hire",
						tone = "secondary",
						-- The bar's lg step: no taller than the field beside it.
						size = "lg",
						on_click = on_hire,
					},
				}
			end),
		},
	}
end

export type Props = {
	on_open: (id: string) -> (),
	-- Kept for the page that hands the chief a task from elsewhere; the stage itself talks to the chief.
	on_task: ((id: string) -> ())?,
	-- Hire one more agent; the agent editor without it.
	on_hire: (() -> ())?,
}

local Stage = ui.component(function(props: Props): Node
	local people = ui.computed(seated)
	-- The chief's answer stays a while over its office, then goes; a new message to it replaces it at once.
	ui.effect(function()
		local b = M.bubble()
		local t = talk:peek()
		if b and b.kind == "reply" and t then
			local seq = t.seq
			ui.after(SHOWN_MS, function()
				local now = talk:peek()
				if now and now.seq == seq then
					talk:set(nil)
				end
			end)
		end
	end)
	-- Who works with whom; looked at again every 15 seconds as well, so two go apart a minute after their work went quiet, with nothing else changing.
	local beat = ui.use_state(0)
	local alive = true
	ui.on_cleanup(function()
		alive = false
	end)
	local function again()
		if alive then
			beat:set(beat:peek() + 1)
			ui.after(15000, again)
		end
	end
	ui.after(15000, again)
	local links = ui.computed(function(): { Office.Link }
		local _ = beat:get()
		return M.links(os.time())
	end)
	-- What is new is what changed while the office was open: the first look is where it starts from.
	local last: Plan.Look? = nil
	ui.effect(function()
		local now = M.look()
		local news = Plan.news(last, now, os.time())
		last = now
		if #news > 0 then
			signals:set({ seq = signals:peek().seq + 1, list = news })
		end
	end)
	return Office.Office {
		id = "agents-stage",
		people = function(): { Office.Person }
			return people:get()
		end,
		groups = function(): { Office.Group }
			return groups:get()
		end,
		board = function(): any
			return board:get()
		end,
		stats = function(): any
			return stats:get()
		end,
		signals = signals,
		bubble = M.bubble,
		links = function(): { Office.Link }
			return links:get()
		end,
		on_open = props.on_open,
		on_call = function(id: string)
			if not private.pending(roster.agent(id)) then
				voice.call({ agent = id })
			end
		end,
		call_label = function(name: string): string
			return ui.t("agents.call.tooltip", { name = name }):get()
		end,
		face = function(id: string, size: number): Node
			return parts.Face {
				size = size,
				mood = false,
				agent = function(): roster.Agent?
					return roster.agent(id)
				end,
			}
		end,
		needs_words = function(n: number): string
			return ui.t("agents.office.for_you_n", { n = n }):get()
		end,
		doing_words = function(n: number): string
			return ui.t("agents.office.doing", { n = n }):get()
		end,
		bar = foot(props.on_hire or function()
			require("@app/screens/agents/editor").open(nil)
		end),
		empty = { title = ui.t("agents.empty.title"), body = ui.t("agents.empty.body") },
	}
end)

function M.Stage(props: Props): Node
	return Stage(props)
end

return M
