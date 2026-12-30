-- The window's one composer, wired: it travels between a new chat (lifted to a little over the page's middle, opened out, its menus below) and a session (docked a

local ds = require("@ds")
local Draft = require("@ds/draft_text")
local Dictation = require("@app/screens/chat/dictation")
local motion = require("@ds/motion")
local Placement = require("@app/screens/chat/composer_place")
local T = require("@ds/transcript")
local prefs = require("@app/screens/settings/prefs")
local store = require("@app/screens/chat/store")
local lanes = require("@app/screens/chat/lanes")
local Subagents = require("@app/screens/chat/subagents")
local route = require("@app/screens/shell/route")
local art = require("@app/screens/shell/art")
local shared = require("@app/screens/chat/shared")
local sessions = require("@account/sessions")
local team = require("@account/team")
local cloud = require("@account/cloud")
local boxes = require("@account/boxes")
local LinkNotice = require("@app/screens/chat/link_notice")
local CloudTray = require("@app/screens/chat/cloud_tray")
local Held = require("@app/screens/chat/held")
local CloudMachine = require("@app/screens/chat/cloud_machine")
local Where = require("@app/screens/chat/where")
local Warm = require("@app/screens/chat/warm")
local DropOverlay = require("@ds/drop_overlay")
local Asks = require("@app/screens/chat/asks")
local Invocations = require("@app/screens/chat/invocations")
local WavexCommands = require("@app/screens/chat/wavex_commands")
local Appshots = require("@app/screens/chat/appshots")
local Carried = require("@app/screens/chat/carried")
local ComposerAtoms = require("@ds/composer_atoms")
local Completions = require("@app/screens/chat/completions")
local AgentMentions = require("@ds/agent_mentions")
local AgentRefs = require("@app/screens/chat/agent_refs")
local History = require("@app/screens/chat/history")

local DOCK: SpringOptions = { stiffness = 730, damping = 54 }
local Dock = require("@app/screens/chat/dock")
local limit_card = require("@app/screens/chat/limit_card")
local Rewind = require("@app/screens/chat/rewind")
local move = require("@app/screens/chat/move")
local Environment = require("@app/screens/chat/environment")
local Goal = require("@app/screens/chat/goal")
local ComparePick = require("@app/screens/chat/compare_pick")
local FOOT = Dock.GAP
-- How long words sent to a team's agent are shown waiting before the chat shows them under their id.
local TEAM_PENDING_MS = 20000

local defaults = ui.persist("chat_new_defaults", {
	model = nil :: string?,
	effort = nil :: string?,
	fast = false,
	options = nil :: { [string]: string }?,
	access = "full" :: string?,
	plan = false,
	checkout = "worktree" :: string?,
	device = nil :: string?,
	project = nil :: string?,
	branch = nil :: string?,
})
local NONE: { [string]: any } = { fast = false, options = {}, plan = false }

local plugin_default_seen = ui.persist("chat_new_defaults_plugin", 0)
-- The model a new chat has because its agent recommends it, not because the person chose it: it moves on with the recommendation.
local recommended = ui.persist("chat_new_model_recommended", nil :: string?)

local FIELDS = { "model", "effort", "fast", "options", "access", "plan" }
local WHERE = { "checkout", "device", "project", "branch" }
local DRAFTED: { [string]: boolean } = { model = true, effort = true, fast = true, options = true }
local function default_of(models: { any }, harness: string?): any
	local first = nil
	local newest = nil
	for _, m in models do
		local h = harness or m.harness
		harness = h
		if m.harness == h then
			if m.default then
				return m
			end
			first = first or m
			newest = newest or (if m.old then nil else m)
		end
	end
	return newest or first
end
local function equal(a: any, b: any): boolean
	if type(a) == "table" or type(b) == "table" then
		local x: { [string]: any } = if type(a) == "table" then a else {}
		local y: { [string]: any } = if type(b) == "table" then b else {}
		for k, v in x do
			if y[k] ~= v then
				return false
			end
		end
		for k, v in y do
			if x[k] ~= v then
				return false
			end
		end
		return true
	end
	return a == b
end
local function same_pick(a: { [string]: any }?, b: { [string]: any }?): boolean
	if a == nil or b == nil then
		return a == b
	end
	for k in DRAFTED do
		if not equal(a[k], b[k]) then
			return false
		end
	end
	return true
end
local TRAY = ui.state("chat_tray", nil :: ("todos" | "tasks" | "queue")?)

local function Composer(): Node
	local session_id = ui.computed(function(): string?
		local now = route.current:get()
		return if now.name == "session" then now.session else nil
	end)
	local function new_chat(): boolean
		return session_id:get() == nil
	end
	local rewind_props = Rewind.props_for(function(): string?
		return session_id:peek()
	end)
	local slide_to: string? = nil
	local asides = 0
	local form_new = ui.state("chat_composer_form_new", session_id:peek() == nil)
	form_new:set(session_id:peek() == nil)
	local snap = ui.state("chat_composer_snap", 0)
	local place_snap = ui.state("chat_composer_place_snap", true)
	local model_open = ui.state("chat_model_open", false)
	local function shown_new(): boolean
		return form_new:get()
	end
	local function open(): store.Session?
		local s = store.session:get()
		local id = session_id:get()
		if s and id and s.id == id and s.state == "ready" then
			return s
		end
		return nil
	end

	local model = ui.state("chat_model", nil :: string?)
	local effort = ui.state("chat_effort", nil :: string?)
	local fast = ui.state("chat_fast", false)
	local options = ui.state("chat_options", {} :: { [string]: string })
	local access = ui.state("chat_access", "full" :: string?)
	local plan = ui.state("chat_plan", false)
	local device = ui.state("chat_device", nil :: string?)
	local checkout = ui.state("chat_checkout", "worktree" :: string?)
	local branch = ui.state("chat_branch", nil :: string?)
	local carry = ui.state("chat_box_carry", true)
	local project = ui.state("chat_project", nil :: string?)
	local reach, take_reach = Where.draft_reach(device, project)
	local locals: { [string]: State<any> } =
		{ model = model, effort = effort, fast = fast, options = options, access = access, plan = plan }

	local applied: { [string]: any } = {}
	local was = ui.state("chat_composer_was", "?" :: string?)
	ui.effect(function()
		local id = session_id:get()
		local s = open()
		ui.batch(function()
			if id == nil then
				if was:peek() ~= nil then
					local d = defaults:peek()
					for _, k in FIELDS do
						local v = (d :: any)[k]
						if v == nil then
							v = NONE[k]
						end
						if not equal(locals[k]:peek(), v) then
							locals[k]:set(v)
						end
					end
					checkout:set(d.checkout)
					branch:set(d.branch)
					carry:set(true)
					device:set(route.take_device() or d.device)
					local asked = route.take_project()
					project:set(if asked then asked.project elseif d.project ~= nil then d.project else route.current:peek().project)
				end
			elseif s then
				local all_picks = shared.picks:peek()
				local raw_pick = all_picks[id]
				if raw_pick then
					local any_kept = false
					for k in DRAFTED do
						local pv = raw_pick[k]
						if pv ~= nil then
							local own = (s :: any)[k]
							if not equal(own, pv) and not (pv == false and own == nil) then
								any_kept = true
								break
							end
						end
					end
					if not any_kept then
						local next = table.clone(all_picks)
						next[id] = nil
						shared.picks:set(next)
						raw_pick = nil
					end
				end
				local pick = raw_pick or {}
				for _, k in FIELDS do
					local v = (s :: any)[k]
					if DRAFTED[k] and pick[k] ~= nil then
						v = pick[k]
					end
					if v ~= nil and not equal(locals[k]:peek(), v) then
						locals[k]:set(v)
					elseif v == nil and (k == "model" or k == "effort") and locals[k]:peek() ~= nil then
						locals[k]:set(nil)
					end
					applied[k] = if v ~= nil then v else locals[k]:peek()
				end
				if s.device and device:peek() ~= s.device then
					device:set(s.device)
				end
				if s.project and project:peek() ~= s.project then
					project:set(s.project)
				end
			end
		end)
		if was:peek() ~= id then
			was:set(id)
		end
	end)
	local plugin_default = ui.shared("plugins.new_chat_model", nil :: any)
	ui.effect(function()
		local asked = plugin_default:get()
		if type(asked) ~= "table" or type(asked.model) ~= "string" then
			return
		end
		local seq = tonumber(asked.seq) or 0
		if seq <= plugin_default_seen:peek() then
			return
		end
		plugin_default_seen:set(seq)
		local d = table.clone(defaults:peek()) :: any
		d.model = asked.model
		d.effort = asked.effort
		defaults:set(d)
		recommended:set(nil)
		if session_id:peek() == nil then
			ui.batch(function()
				locals.model:set(asked.model)
				if asked.effort ~= nil then
					locals.effort:set(asked.effort)
				end
			end)
		end
	end)
	ui.effect(function()
		local pick = route.project_pick:get()
		if pick == nil or session_id:peek() ~= nil or was:peek() ~= nil then
			return
		end
		local asked = route.take_project()
		if asked and project:peek() ~= asked.project then
			project:set(asked.project)
		end
	end)
	ui.effect(function()
		local pick = route.device_pick:get()
		if pick == nil or session_id:peek() ~= nil or was:peek() ~= nil then
			return
		end
		local d = route.take_device()
		ui.batch(function()
			local p = route.current:peek().project
			if project:peek() ~= p then
				project:set(p)
			end
			if d and device:peek() ~= d then
				device:set(d)
			end
		end)
	end)
	ui.effect(function()
		local picked: { [string]: any } = {}
		for _, k in FIELDS do
			picked[k] = locals[k]:get()
		end
		local where: { [string]: any } = {
			checkout = checkout:get(),
			device = device:get(),
			project = project:get(),
			branch = branch:get(),
		}
		local id = session_id:peek()
		if id == nil then
			if was:peek() ~= nil then
				return
			end
			local d = table.clone(defaults:peek()) :: any
			local changed = false
			for _, k in FIELDS do
				local v = picked[k]
				if not equal(d[k], v) then
					d[k] = v
					changed = true
				end
			end
			for _, k in WHERE do
				if d[k] ~= where[k] then
					d[k] = where[k]
					changed = true
				end
			end
			if changed then
				defaults:set(d)
			end
			if recommended:peek() ~= nil and recommended:peek() ~= picked.model then
				recommended:set(nil)
			end
			return
		end
		local s = store.session:peek()
		if not s or s.id ~= id or s.state ~= "ready" then
			return
		end
		local pick: { [string]: any } = {}
		local picking = false
		for k in DRAFTED do
			local v = picked[k]
			local own = (s :: any)[k]
			if v ~= nil and not equal(own, v) and not (v == false and own == nil) then
				pick[k] = v
				picking = true
			end
		end
		local all = shared.picks:peek()
		local was_pick = all[id]
		local same = (was_pick == nil) == not picking
		if same and was_pick then
			for k in DRAFTED do
				if not equal(was_pick[k], pick[k]) then
					same = false
				end
			end
		end
		if not same then
			local next = table.clone(all)
			next[id] = if picking then pick else nil
			shared.picks:set(next)
		end
		local patch: { [string]: any } = {}
		local any_change = false
		for k, v in picked do
			if not DRAFTED[k] and v ~= nil and applied[k] ~= v and (s :: any)[k] ~= v then
				patch[k] = v
				applied[k] = v
				any_change = true
			end
		end
		if any_change then
			if patch.model then
				for _, m in store.catalog:peek().models do
					if m.value == patch.model then
						patch.harness = m.harness
					end
				end
			end
			store.configure(id, patch)
		end
	end)

	local catalog_device = ui.state("chat_catalog_device", nil :: string?)
	local function run_device(): string?
		local d = device:get()
		if d == nil and session_id:get() == nil then
			local p = route.project:get()
			d = if p then p.device else nil
		end
		return boxes.home(d)
	end
	local function shows_catalog_of(d: string?): boolean
		local shown = (store.catalog:get() :: any).device
		return shown == d or (shown == nil and (d == nil or d == sessions.now:get().here))
	end
	ui.effect(function()
		local d = run_device()
		if d ~= catalog_device:peek() then
			catalog_device:set(d)
			store.catalog_on(d)
		end
	end)
	ui.effect(function()
		local cat = store.catalog:get()
		if session_id:get() ~= nil then
			return
		end
		local d = run_device()
		if d == Where.CLOUD then
			if (cat :: any).device ~= Where.CLOUD then
				return
			end
		elseif (cat :: any).complete ~= true or not shows_catalog_of(d) then
			return
		end
		local picked = model:peek()
		for _, m in cat.models do
			if m.value == picked then
				local now = if recommended:peek() == picked then default_of(cat.models, m.harness) else m
				if now.value ~= picked then
					ui.batch(function()
						recommended:set(now.value)
						model:set(now.value)
						if now.effort and effort:peek() == m.effort then
							effort:set(now.effort)
						end
					end)
				end
				return
			end
		end
		local first = default_of(cat.models)
		if first then
			ui.batch(function()
				recommended:set(first.value)
				model:set(first.value)
				if first.effort then
					effort:set(first.effort)
				end
			end)
		end
	end)
	local where = Where.bind {
		device = device,
		project = project,
		checkout = checkout,
		branch = branch,
		carry = carry,
		active = new_chat,
	}
	local warm = Warm.bind {
		session = function(): string?
			return session_id:get()
		end,
		text = shared.text,
		owner = shared.owner,
		request = function(): any?
			if not new_chat() then
				return nil
			end
			local req = {
				model = model:get(),
				effort = effort:get(),
				fast = fast:get(),
				options = options:get(),
				access = access:get(),
				plan = plan:get(),
			}
			device:get()
			project:get()
			checkout:get()
			branch:get()
			if where.blocked:peek() then
				return nil
			end
			local p = where.plan()
			if p.cloud or p.box or p.worktree then
				return nil
			end
			local here = (sessions.now:peek() :: any).here
			if p.device ~= nil and p.device ~= here then
				return nil
			end
			for _, m in store.catalog:get().models do
				if m.value == req.model then
					(req :: any).harness = m.harness
				end
			end
			if (req :: any).harness == nil then
				return nil
			end
			(req :: any).cwd = p.cwd;
			(req :: any).device = p.device
			return req
		end,
	}
	ui.effect(function()
		if new_chat() then
			local id = project:get()
			if route.new_chat_project:peek() ~= id then
				route.new_chat_project:set(id)
			end
		end
	end)

	local running = ui.computed(function(): boolean
		local s = open()
		return s ~= nil and s.running == true
	end)
	local own_notice = ui.state("chat_own_notice", nil :: any)
	-- A chat with one of the team's agents (account/team) runs on the team's device: it takes words alone, and nothing of the run (its model, its access, its files) is this computer's to say.
	local function team_chat(): boolean
		return route.team_chat(session_id:get()) ~= nil
	end
	-- Why nothing can be written in the team's chat on the page, in place of the composer: "" where the page itself says it (the team shows the chat no more), nothing where it can be written to.
	local team_note = ui.computed(function(): string?
		local id = session_id:get()
		if route.team_chat(id) == nil then
			return nil
		end
		local now = team.now:get()
		if now.state ~= "ready" then
			return nil
		elseif now.access == "closed" then
			return ui.t("agents.team.closed_title"):get()
		end
		local chat, agent = team.chat(id)
		if not chat or not agent then
			return if now.synced or now.access ~= "member" then "" else nil
		elseif team.started_by_agent(chat) then
			return ui.t("agents.team.chat.read_only", { name = agent.name }):get()
		elseif agent.archived or chat.readOnlyReason == "agentArchived" then
			return ui.t("agents.team.chat.agent_archived"):get()
		elseif team.homeless(agent) then
			return ui.t("agents.team.chat.no_device"):get()
		elseif chat.readOnlyReason == "agentHomeless" then
			-- The device this chat ran on is gone, while its agent lives on: the chat's own, not every chat's.
			return ui.t("agents.team.chat.chat_device_gone", { name = agent.name }):get()
		elseif not agent.canChat then
			return ui.t("agents.team.detail.no_right"):get()
		elseif chat.readOnly then
			-- A reason this app doesn't know yet: the plain fact.
			return ui.t("agents.team.chat.read_only_plain"):get()
		end
		return nil
	end)
	local function foot_lane(id: string?): string?
		local lane = string.match(shared.at_foot:peek(), "^lane%.(.+)$")
		return if lane and id and lane == `split-{id}` then lane else nil
	end
	local asks = Asks.bind {
		id = function(): string?
			return session_id:peek()
		end,
		name = function(): string?
			local lane = foot_lane(session_id:peek())
			return if lane then `lane.{lane}` else nil
		end,
		session = open,
		chosen = shared.chosen,
		asked = ui.state("chat_asked_by", nil :: any),
		say = function(tone: string, key: string)
			own_notice:set { tone = tone, key = key, dismissable = true }
		end,
	}
	local ask, queue = asks.ask, asks.queue
	local subagent_source = Subagents.live(function(): string?
		return session_id:get()
	end)
	local tasks = ui.computed(function(): { any }
		local out: { any } = {}
		local shown = store.session:get()
		local id = session_id:get()
		if shown and id and shown.id == id then
			out = lanes.tasks(id)
		end
		local first_ended = #out + 1
		for i, t in out do
			if t.ended then
				first_ended = i
				break
			end
		end
		for _, t in asks.tasks:get() do
			table.insert(out, first_ended, t)
			first_ended += 1
		end
		return out
	end)
	local notice_for = ui.state("chat_notice_for", "?")
	-- What a chat has to say while another is open (a send of its that didn't go): said when it's opened again.
	local notices_kept = ui.state("chat_notices_kept", {} :: { [string]: any })
	ui.effect(function()
		local id = session_id:get() or ""
		if notice_for:peek() ~= id then
			notice_for:set(id)
			local kept = notices_kept:peek()[id]
			if kept then
				notices_kept:set_key(id, nil)
			end
			own_notice:set(kept)
		end
	end)
	-- A notice for the chat `id` ("" the new chat): shown now if it's open, else kept for it.
	local function say_for(id: string, notice: any)
		if (session_id:peek() or "") == id then
			own_notice:set(notice)
		else
			notices_kept:set_key(id, notice)
		end
	end
	local machine = CloudTray.bind {
		chat = function(): string?
			return session_id:get()
		end,
		device = function(): string?
			local s = open()
			return s and s.device
		end,
		running = function(): boolean
			return running:get()
		end,
		queue = function(): { any }
			return queue:get()
		end,
		waiting = function(): { any }?
			local s = open()
			return s and s.waiting
		end,
		retry = function(message: string?)
			local id = session_id:peek()
			if id and message then
				store.retry(id, message)
			end
		end,
		sending = function(): boolean
			return CloudMachine.sending_last(store.messages)
		end,
		row = open,
	}
	local outbox = ui.computed(function(): { any }?
		local s = open()
		return s and s.waiting
	end)
	-- Words sent to a team's agent that the chat doesn't show yet: `id` is the one they wait under, once the engine said it.
	local team_pending = ui.state("chat_team_pending", {} :: { { key: number, chat: string, text: string, id: string?, failed_before: boolean?, moved: boolean? } })
	local team_pending_made = ui.state("chat_team_pending_made", 0)
	local removes_held = ui.state("chat_removes_held", nil :: { chat: string, can: boolean }?)
	ui.effect(function()
		local chat = session_id:get()
		if not chat or not CloudMachine.has_outbox(outbox:get()) then
			return
		end
		local known = removes_held:peek()
		if known and known.chat == chat then
			return
		end
		removes_held:set({ chat = chat, can = false })
		store.remove_held(chat, "zgx-asks-whether-it-can"):after(function()
			if session_id:peek() == chat then
				removes_held:set({ chat = chat, can = true })
			end
		end, function(err: any)
			local m = if type(err) == "table" and err.message then tostring(err.message) else tostring(err)
			if m ~= "unsupported" and session_id:peek() == chat then
				removes_held:set(nil)
			end
		end)
	end)
	local function can_remove_held(): boolean
		local known = removes_held:get()
		return known ~= nil and known.chat == session_id:get() and known.can
	end
	-- Whether the chat on the page shows the message `id` already, waiting or taken.
	local function team_shows(id: string): boolean
		for _, q in queue:get() do
			if q.id == id then
				return true
			end
		end
		for _, m in store.messages:get() do
			if m.id == id then
				return true
			end
		end
		return false
	end
	-- Pending words for a team's chat leave once the chat shows them under their id, or once the chat shows that the run they started failed: one that failed before it was sent counts once it was at something else since.
	ui.effect(function()
		local list = team_pending:get()
		if #list == 0 then
			return
		end
		local here = session_id:get()
		local keep: { any } = {}
		local changed = false
		for _, p in list do
			local row = team.chat(p.chat)
			local failed = row ~= nil and row.status == "failed"
			if p.id and p.chat == here and team_shows(p.id) then
				changed = true
			elseif p.id and failed and not (p.failed_before and not p.moved) then
				changed = true
			elseif p.failed_before and not p.moved and not failed then
				local next = table.clone(p)
				next.moved = true
				table.insert(keep, next)
				changed = true
			else
				table.insert(keep, p)
			end
		end
		if changed then
			team_pending:set(keep)
		end
	end)
	local shown_queue = ui.computed(function(): { any }
		local out: { any } = {}
		-- What waits in a team's chat is with the team's device: it is shown, and can't be changed or taken back from here.
		if team_chat() then
			local waits = ui.t("agents.team.chat.queued"):get()
			local texts: { [string]: boolean } = {}
			for _, q in queue:get() do
				texts[q.text] = true
				table.insert(out, { id = q.id, text = q.text, waiting = waits, removable = false })
			end
			-- Words just sent, from the click on, until the chat shows them: before the engine named their id, one the chat already shows by its words isn't shown twice.
			local here = session_id:get()
			for _, p in team_pending:get() do
				if p.chat == here and not (if p.id then team_shows(p.id) else texts[p.text]) then
					table.insert(out, { id = `team-pending-{p.key}`, text = p.text, waiting = waits, removable = false })
				end
			end
			return out
		end
		local now = machine.now()
		for _, q in queue:get() do
			if q.at and now - q.at > CloudMachine.LONG_WAIT then
				local row = table.clone(q)
				row.age = CloudMachine.age_words(now - q.at)
				table.insert(out, row)
			else
				table.insert(out, q)
			end
		end
		local reason = machine.hold_reason()
		for _, h in Held.of(session_id:get()) do
			table.insert(out, {
				id = Held.PREFIX .. h.id,
				text = h.text,
				waiting = if h.refused and not reason then nil else CloudMachine.held_label(reason),
			})
		end
		for _, row in CloudMachine.outbox_rows(outbox:get(), can_remove_held()) do
			table.insert(out, row)
		end
		return out
	end)
	local function release(chat: string, id: string)
		local e = Held.remove(chat, id)
		if not e then
			return
		end
		store.send(e.req :: any):after(function() end, function()
			local back = table.clone(e)
			back.refused = true
			Held.add(chat, back)
			own_notice:set { tone = "danger", key = "chat.composer.didnt_send_waits", dismissable = true }
		end)
	end
	ui.effect(function()
		local chat = session_id:get()
		if not chat or machine.hold_reason() ~= nil or machine.session() == nil then
			return
		end
		for _, e in Held.of(chat) do
			if not e.refused then
				release(chat, e.id)
			end
		end
	end)
	-- Of a Box, over the words and not in the pill: why this new chat can't have one, or what the open chat's is doing.
	local banner = ui.computed(function(): any
		if session_id:get() ~= nil then
			return machine.banner:get()
		end
		if not boxes.provider_at(device:get()) then
			return nil
		end
		local mine, why = own_notice:get(), where.blocked:get()
		if mine and mine.box then
			return { text = ui.t("chat.box.failed"):get(), detail = mine.text, tone = "danger", dismissable = true }
		elseif why then
			return { text = why, tone = "warning", action = if where.fixable:get() then ui.t("chat.where.box.open_settings"):get() else nil }
		elseif boxes.without_logins(device:get()) then
			return { text = ui.t("chat.where.box.no_logins"):get(), action = ui.t("chat.where.box.open_settings"):get() }
		end
		return nil
	end)
	local notice = ui.computed(function(): any
		local mine = own_notice:get()
		if mine and not mine.box then
			if mine.key then
				local said = table.clone(mine)
				said.text = ui.t(mine.key):get()
				return said
			end
			return mine
		end
		local why = where.blocked:get()
		if why and not boxes.provider_at(device:get()) then
			return { tone = "warning", text = why }
		end
		local s = open()
		if s and s.notice then
			return s.notice
		end
		local host_unreachable, host = false, nil
		if s and s.device and s.device ~= sessions.here:get() then
			for _, d in sessions.devices:get() or {} do
				if d.id == s.device then
					-- One that is stopped or being made isn't out of reach: a send gets it going.
					local box = boxes.on_device(d.id)
					host_unreachable, host = d.online == false and (box == nil or box.state == "running"), boxes.called(d)
				end
			end
		end
		return LinkNotice.of {
			connection = sessions.connection:get(),
			cloud = machine.cloud_link(Draft.has_text(shared.text) or #shared.cargo:get() > 0 or #queue:get() > 0),
			host_unreachable = host_unreachable,
			host = host,
			intent = Draft.has_text(shared.text) or #shared.cargo:get() > 0 or #queue:get() > 0,
		}
	end)

	local looked_up = ui.state("chat_catalog_asked", false)
	ui.on_mount(function()
		if store.catalog:peek().state ~= "ready" and not looked_up:peek() then
			looked_up:set(true)
			store.load_catalog()
		end
	end)
	ui.effect(function()
		local c = store.catalog:get()
		if session_id:get() == nil and c.state == "ready" and model:get() == nil and #c.models > 0 then
			local first = default_of(c.models)
			ui.batch(function()
				recommended:set(first.value)
				model:set(first.value)
				effort:set(first.effort)
			end)
		end
	end)

	local function agent(): string?
		return Completions.agent_of(model:get(), if session_id:get() then open() else nil)
	end
	local function invocation_target(): Invocations.Target?
		local id = session_id:get()
		if id then
			local s = store.session:get()
			return { chat = id, device = if s and s.id == id then s.device else nil }
		end
		local p = route.project:get()
		if not p then
			return nil
		end
		local target: Invocations.Target = { space = p.id :: string, device = p.device :: string? }
		return target
	end
	local completions = Completions.bind {
		key = "chat",
		text = shared.text,
		agent = agent,
		target = invocation_target,
		files = function(): any
			local id = session_id:peek()
			if id then
				local s = store.session:peek()
				return { chat = id, device = if s and s.id == id then s.device else nil }
			end
			local p = route.project:peek()
			return if p then { space = p.id, device = p.device } else nil
		end,
		in_chat = function(): boolean
			return session_id:get() ~= nil
		end,
		run = function(name: string)
			WavexCommands.run(name, session_id:peek())
		end,
		cargo = function(): { any }
			return shared.cargo:get()
		end,
		chat = function(): string?
			return session_id:get()
		end,
	}

	local editing = ui.state("chat_editing", nil :: { item: string, aside: string, aside_cargo: { any }?, aside_atoms: { any }? }?)
	local edits = Asks.queue_edits {
		id = function(): string?
			return session_id:peek()
		end,
		text = shared.text,
		atoms = shared.atoms,
		editing = editing,
		focus = function()
			shared.focus:add(1)
		end,
		say = function(tone: string, key: string)
			own_notice:set { tone = tone, key = key, dismissable = true }
		end,
		cargo = function(): { any }
			return shared.cargo:peek()
		end,
		set_cargo = function(list: { any })
			shared.cargo:set(list)
		end,
		give_back = shared.give_back,
	}
	local end_edit = edits.finish
	local recall = History.cursor()
	ui.effect(function()
		local key = session_id:get() or ""
		if shared.showing() == key then
			return
		end
		-- An edit of a queued message is the chat's it was begun in: it waits there, and comes back with that chat.
		if editing:peek() then
			edits.park()
		end
		shared.show(key)
		edits.unpark(session_id:peek())
	end)

	local arrived = ui.state("chat_composer_arrived", "?")
	ui.effect(function()
		local now = route.current:get()
		local pane = route.chat:get().session
		local chat = now.name == "session" or now.name == "home"
		local project = if now.name == "home" then now.project or "" else ""
		local at = `{now.name}|{now.session or ""}|{project}|{pane or ""}`
		if arrived:peek() == at then
			return
		end
		if route.take_keys_kept() or not chat then
			arrived:set(at)
			return
		end
		ui.after(0, function()
			if arrived:peek() == at then
				return
			end
			arrived:set(at)
			shared.focus:add(1)
		end)
	end)

	-- Words for a team's agent: left in the chat's room for the team's device, where they wait until it takes them. Nothing is attached and nothing of the run is said; what the team refuses is shown in its own words.
	local function send_team(id: string, text: string)
		local key, said_quotes = shared.showing(), shared.quotes:peek()
		local typed, carried, raw_draft, raw_atoms = shared.take()
		History.record(raw_draft, raw_atoms)
		local pack = Carried.pack(carried, typed, text)
		local words = Carried.settle(if pack.typed ~= "" then pack.typed else text, carried)
		local text_out = Carried.text(words, pack)
		own_notice:set(nil)
		-- Shown as waiting from the click on, until the chat shows it, and gone again if the team refuses it.
		local key = team_pending_made:peek() + 1
		team_pending_made:set(key)
		local row = team.chat(id)
		team_pending:push({ key = key, chat = id, text = text_out, failed_before = row ~= nil and row.status == "failed" })
		local function settle(named: string?)
			local next: { any } = {}
			for _, p in team_pending:peek() do
				if p.key ~= key then
					table.insert(next, p)
				elseif named then
					local said = table.clone(p)
					said.id = named
					table.insert(next, said)
				end
			end
			team_pending:set(next)
		end
		team.send(id, text_out, running:peek()):after(function(named: any)
			if type(named) == "string" and named ~= "" then
				settle(named)
				-- Under its id the chat shows it moments later; should it never, it isn't shown waiting forever.
				ui.after(TEAM_PENDING_MS, function()
					settle(nil)
				end)
			else
				-- An engine that names no id: the chat shows the words when it has them.
				settle(nil)
			end
		end, function(e: any)
			settle(nil)
			local why = if type(e) == "string" then e elseif type(e) == "table" or type(e) == "userdata" then e.message else nil
			local said = type(why) == "string" and string.find(why, " ", 1, true) ~= nil
			say_for(id, { tone = "danger", text = if said then why else nil, key = if said then nil else "chat.composer.didnt_send", dismissable = true })
			shared.give_back(key, { text = raw_draft, atoms = raw_atoms, cargo = carried, quotes = said_quotes })
		end)
	end

	local function send(text: string, aside: boolean?, how: string?): boolean?
		local at = session_id:peek()
		if at and route.team_chat(at) ~= nil then
			send_team(at, text)
			return
		end
		if editing:peek() then
			end_edit("commit")
			return
		end
		if at == nil and where.blocked:peek() and not completions.command_of(shared.text:peek()) then
			-- What stands over the words says why.
			return false
		end
		local wavex = completions.command_of(shared.text:peek())
		if wavex then
			ui.batch(function()
				shared.text:set("")
				shared.atoms:set({})
			end)
			WavexCommands.run(wavex, session_id:peek())
			return
		end
		-- Whose words these are, so a send that doesn't go gives them back to that chat's draft (shared.give_back).
		local key, said_quotes = shared.showing(), shared.quotes:peek()
		local typed, carried, raw_draft, raw_atoms = shared.take()
		History.record(raw_draft, raw_atoms)
		local given = { text = raw_draft, atoms = raw_atoms, cargo = carried, quotes = said_quotes }
		local pack = Carried.pack(carried, typed, text)
		local attachments = pack.attachments
		local words = Carried.settle(Invocations.encode(if pack.typed ~= "" then pack.typed else text), carried)
		-- Under the words, for the agent receiving them: who each agent mentioned is and how to give it work (ds/agent_mentions).
		words = AgentMentions.refer(words, AgentRefs.known)
		local text_out = Carried.text(words, pack)
		local id = session_id:peek()
		own_notice:set(nil)
		if id then
			local pick = shared.picks:peek()[id]
			local req: { [string]: any } = { session = id, text = text_out, attachments = attachments, appshots = Appshots.of_cargo(carried) }
			if pick then
				for k, v in pick do
					req[k] = v
				end
				if pick.model then
					for _, m in store.catalog:peek().models do
						if m.value == pick.model then
							req.harness = m.harness
						end
					end
					if not req.harness then
						req.harness = string.match(pick.model, "^([^/]+)/")
					end
				end
			end
			local function deliver(message_id: string?)
				local queued = message_id == nil
				req.message_id = message_id
				store.send(req :: any):after(function()
					if not queued and (req.model or req.effort or req.fast ~= nil or req.options) then
						local all = table.clone(shared.picks:peek())
						if same_pick(all[id], pick) then
							all[id] = nil
							shared.picks:set(all)
						end
					end
				end, function(e: any)
					say_for(id, { tone = "danger", key = "chat.composer.didnt_send", dismissable = true })
					-- It didn't go: its words come back to its chat's draft, so it doesn't also wait in the transcript as sending.
					if message_id then
						local lane = foot_lane(id)
						for _, list in { store.messages, if lane then lanes.view(lane).messages else nil } do
							local at = list and list:index_of("id", message_id)
							if at then
								list:remove(at)
							end
						end
					end
					shared.give_back(key, given)
				end)
			end
			if machine.hold_reason() then
				Held.add(id, { id = store.new_id(), at = os.time(), text = words, req = req, draft = given })
				return
			end
			if running:peek() then
				-- Steered into the turn, queued for after it, or sent in its place, as chosen (the send menu, its keys) or as Enter does.
				req.deliver = Asks.deliver(how)
				deliver(nil)
				return
			end
			local mid = store.new_id()
			local catalog = store.catalog:peek()
			local from_h = T.session_harness(catalog, store.session:peek())
			local sw = T.switch_row(catalog, from_h, req.harness, mid)
			local lane = foot_lane(id)
			local lists = { store.messages }
			if lane then
				table.insert(lists, lanes.view(lane).messages)
			end
			T.send(function()
				for _, list in lists do
					if list:index_of("id", mid) == nil then
						if sw and list:len() > 0 then
							local tail = list:at(list:len())
							if (not tail or tail.role ~= "switch") and list:index_of("id", sw.id) == nil then
								list:push(sw)
							end
						end
						list:push {
							id = mid,
							role = "user",
							text = words,
							attachments = Carried.shown(pack),
							waiting = "sending",
						}
					end
				end
				deliver(mid)
			end, mid, if lane then `lane.{lane}` else nil)
			return
		end
		local req: store.Request = {
			text = text_out,
			attachments = attachments,
			appshots = Appshots.of_cargo(carried),
			project = project:peek(),
			device = device:peek(),
			checkout = checkout:peek(),
			branch = branch:peek(),
			model = model:peek(),
			effort = effort:peek(),
			fast = fast:peek(),
			options = options:peek(),
			access = access:peek(),
			plan = plan:peek(),
		}
		for _, m in store.catalog:peek().models do
			if m.value == req.model then
				req.harness = m.harness
			end
		end
		local plan = where.plan()
		-- The chat didn't start: its words go back to the new chat's draft, wherever one is now, and it says so there.
		local failed = function(why: string?)
			say_for("", { tone = "danger", text = why, key = if why then nil else "chat.composer.didnt_start", box = plan.box ~= nil, dismissable = true })
			shared.give_back(key, given)
		end
		-- Sent aside (⌘↩): the chat starts and shows in the sidebar, and the new chat stays here for the next one. A message that fails waits in that chat.
		-- Several models ticked: a comparison starts in place of one chat (screens/chat/compare_pick); a start that doesn't go gives the words back.
		if not aside and ComparePick.active() then
			local paths: { string } = {}
			for _, a in attachments or {} do
				if type(a) == "table" and type(a.path) == "string" then
					table.insert(paths, a.path)
				end
			end
			local started = ComparePick.send(plan.project or req.project or "", text_out, plan.device, if #paths > 0 then paths else nil, function(compared: string)
				route.compare(compared)
			end, access:peek(), function()
				-- After the composer has emptied its field (a start refused at once comes back before it does).
				ui.after(0, function()
					shared.give_back(key, given)
				end)
			end)
			if started ~= nil then
				return
			end
		end
		local function aside_unsent(_e: any)
			if session_id:peek() == nil then
				own_notice:set { tone = "danger", key = "chat.composer.didnt_send_waits", dismissable = true }
			end
		end
		if plan.cloud or plan.box then
			-- Its machine is made after the chat is: the chat opens now, with the words in it, and says what is happening.
			local grant = if plan.cloud then take_reach() else nil
			warm.stop()
			local chat_id = store.new_id()
			req.project = plan.project
			req.device = plan.device
			req.branch = plan.branch
			req.session = chat_id
			req.fresh = true
			req.message_id = store.new_id()
			req.worktree = plan.worktree
			req.box = plan.box
			own_notice:set(nil)
			if aside then
				store.creating(req)
			else
				T.sent_here(req.message_id :: string)
				store.creating(req)
				store.open(chat_id)
				slide_to = chat_id
				route.open_session(chat_id)
			end
			sessions
				.create({ id = chat_id, project = plan.project, branch = plan.branch, cloud = plan.cloud, reach = grant, box = plan.box })
				:after(function(made: any)
					local cwd = if type(made) == "table" then made.cwd else nil
					req.cwd = if type(cwd) == "string" and cwd ~= "" then cwd else nil
					store.created(chat_id)
					store.send(req):after(function() end, if aside then aside_unsent else function(_e: any) end)
				end, function(e: any)
					local why = if plan.box
						then boxes.failure(e, plan.box.on)
						elseif type(e) == "table" and type(e.message) == "string" and string.find(e.message, " ", 1, true) then e.message
						else nil
					store.create_failed(chat_id)
					if aside then
						failed(why)
					elseif route.current:peek().name == "session" and route.current:peek().session == chat_id then
						route.new_chat(plan.project)
						ui.after(0, function()
							failed(why)
						end)
					else
						failed(why)
					end
				end)
			return
		end
		own_notice:set { key = "chat.composer.starting", spinner = true }
		if aside then
			asides += 1
		end
		local function aside_settled()
			asides -= 1
			local n = own_notice:peek()
			if asides == 0 and n and n.key == "chat.composer.starting" then
				own_notice:set(nil)
			end
		end
		req.project = plan.project
		req.device = plan.device
		req.branch = plan.branch
		local warmed = warm.take()
		sessions
			.create({
				id = warmed,
				project = plan.project,
				device = if plan.project then nil else plan.device,
				branch = plan.branch,
				cwd = if plan.worktree then nil else plan.cwd,
				cloud = plan.cloud,
			})
			:after(function(made: any)
				local id = if plan.cloud and type(made) == "table" then made.id else made
				if type(id) ~= "string" then
					if warmed then
						store.unwarm(warmed)
					end
					if aside then
						aside_settled()
					end
					failed()
					return
				end
				if plan.cloud then
					plan.cwd = if type(made.cwd) == "string" and made.cwd ~= "" then made.cwd else nil
				end
				req.session = id
				req.fresh = true
				req.message_id = store.new_id()
				req.cwd = plan.cwd
				req.worktree = plan.worktree
				if aside then
					aside_settled()
					store.send(req):after(function() end, aside_unsent)
					return
				end
				T.sent_here(req.message_id :: string)
				own_notice:set(nil)
				store.open(id)
				slide_to = id
				route.open_session(id)
				store.send(req):after(function() end, function(_e: any) end)
			end, function(e: any)
				if warmed then
					store.unwarm(warmed)
				end
				if aside then
					aside_settled()
				end
				local why = if plan.cloud and type(e) == "table" and type(e.message) == "string" and string.find(e.message, " ", 1, true)
					then e.message
					else nil
				failed(why)
			end)
	end

	local live_branch = ui.state("chat_live_branch", { key = "", name = nil :: string? })
	ui.effect(function()
		local s = open()
		if not s or not s.cwd then
			return
		end
		local key = `{s.id}|{s.cwd}|{if s.running then "run" else "idle"}`
		if live_branch:peek().key == key then
			return
		end
		local cwd, id = s.cwd, s.id
		local known = if live_branch:peek().key:sub(1, #id + 1) == `{id}|` then live_branch:peek().name else nil
		live_branch:set { key = key, name = known or (s :: any).branch }
		local here = sessions.now:peek().here
		local ok, answer = pcall(store.refs, cwd, if s.device ~= here then s.device else nil)
		if not ok or answer == nil then
			return
		end
		answer:after(function(list: any)
			if live_branch:peek().key ~= key then
				return
			end
			for _, ref in list or {} do
				if ref.current then
					live_branch:set { key = key, name = ref.name }
				end
			end
		end, function() end)
	end)
	local accounts = shared.model_accounts(run_device, function(): string?
		local s = open()
		return if s then s.id else nil
	end)
	-- "Try on several models", for a new chat (screens/chat/compare_pick).
	local compare_props: ComparePick.Props = {
		models = function(): { ds.Model }
			return accounts.models(store.catalog:get().models)
		end,
		harnesses = function(): { ds.Harness }
			return store.catalog:get().harnesses
		end,
		device = function(): string?
			return device:get()
		end,
		current = function(): string?
			return model:get()
		end,
	}
	-- The palette's "Try on several models" (screens/shell/palette): offered while this composer can, and asked by a count.
	local compare_offered = shared.compare_offered
	local compare_ask = shared.compare_ask
	local compare_seen = compare_ask:peek()
	ui.effect(function()
		local can = new_chat() and ComparePick.can(compare_props)
		if compare_offered:peek() ~= can then
			compare_offered:set(can)
		end
	end)
	ui.effect(function()
		local n = compare_ask:get()
		if n ~= compare_seen then
			compare_seen = n
			if new_chat() and ComparePick.can(compare_props) then
				ComparePick.open(compare_props)
			end
		end
	end)
	local function branch_fixed(): ds.ComposerFixed?
		local s = open()
		if not s then
			return nil
		end
		local path: string?, project: string? = nil, nil
		for _, p in sessions.projects:get() do
			if p.id == s.project then
				path, project = p.path, p.name
			end
		end
		local lb = live_branch:get()
		local name = if lb.key:sub(1, #s.id + 1) == `{s.id}|` then lb.name else (s :: any).branch
		local on: string? = nil
		for _, d in sessions.devices:get() do
			if d.id == (s :: any).device then
				on = d.name
			end
		end
		local box = boxes.shown(s)
		if box or boxes.is_box((s :: any).device) then
			on = if box then box.name else boxes.device_name((s :: any).device)
		end
		local machine = cloud.project_session(s.id, (s :: any).device)
		return {
			device = on,
			name = name,
			cloud = cloud.on_device((s :: any).device),
			box = box ~= nil or boxes.is_box((s :: any).device),
			reach = if machine then machine.reach else nil,
			worktree = path ~= nil and s.cwd ~= nil and s.cwd ~= path,
			project = project,
			hue = if project and s.project then (route.look(s.project) or { hue = route.hue(s.project) }).hue else nil,
			src = if project and s.project then (route.look(s.project) or {}).src else nil,
			emoji = if project and s.project then (route.look(s.project) or {}).emoji else nil,
		}
	end

	local dictation = Dictation.bind(shared.text, function(): string
		return `{session_id:get() or ""}|{if editing:get() then editing:get().item else ""}|{route.current:get().name}`
	end, function(): boolean
		return asks.question:get() ~= nil or asks.approval:get() ~= nil or asks.plan:get() ~= nil or route.current:get().name == "settings" or route.on_page()
	end, "main")

	local composer_sizes = ui.state("chat_composer_sizes", nil :: ds.ComposerSizes?)
	-- The dock is measured whole: what stands over the composer (the limit card, a plugin's line placed before it) counts in the room the transcript keeps at its foot.
	-- Only the frame calls back as it resizes, and the composer's height is read beside it: a slide of the composer costs no second call per frame, and what stands over it holds still meanwhile.
	local over_h = ui.state("chat_composer_over_h", 0)
	local box = ui.ref()
	-- What stands over the composer, one box at a time (target/polish/WUENSCHE.md): a move, else a worktree being prepared, else a plan limit.
	-- A goal's line and a plugin's line aren't boxes: they stay, the goal's one row while a box stands.
	local function chat_device(): string?
		local s = open()
		return if s then (s :: any).device else nil
	end
	local function over_chat(): boolean
		return session_id:get() ~= nil and not route.needs_project:get() and not route.on_page() and team_note:get() == nil
	end
	local function moving_box(): boolean
		return move.shown(session_id:get()) ~= nil
	end
	local function preparing_box(): boolean
		return not moving_box() and Environment.shown(session_id:get()) ~= nil
	end
	local limit_props = {
		chat = function(): string?
			return session_id:get()
		end,
		device = chat_device,
		harness = function(): string?
			return string.match(model:get() or "", "^([^/]+)/")
		end,
		on_switch_model = function()
			model_open:set(true)
		end,
	}
	-- The limit card waits while a box above it stands, or the chat asks something (its card is the composer's own).
	local function limit_room(): boolean
		return not moving_box() and not preparing_box() and asks.question:get() == nil and asks.approval:get() == nil and asks.plan:get() == nil
	end
	local function crowded(): boolean
		return moving_box() or preparing_box() or (limit_room() and limit_card.limit(limit_props) ~= nil)
	end
	local function tell_dock()
		local sizes = composer_sizes:peek()
		if not sizes then
			return
		end
		local over = over_h:peek()
		local h, goal = sizes.presented + over, sizes.target + over
		if math.abs(shared.dock_h:peek() - h) > 0.01 then
			shared.dock_h:set(h)
		end
		if math.abs(shared.dock_target:peek() - goal) > 0.01 then
			shared.dock_target:set(goal)
		end
	end
	local function measured(size: { w: number, h: number })
		local shown = not route.needs_project:peek() and not route.on_page() and team_note:peek() == nil
		local over = math.max(0, size.h - (if shown then box.height or 0 else 0))
		if math.abs(over_h:peek() - over) >= 0.5 then
			over_h:set(over)
			tell_dock()
		end
	end
	local function composer(): Node
		return ds.Composer {
			dictation = dictation,
			on_sizes = function(sizes: ds.ComposerSizes)
				composer_sizes:set(sizes)
				if sizes.context == snap:peek() and sizes.ready and not sizes.settling then
					place_snap:set(false)
				end
				tell_dock()
			end,
			-- The limit card's keys, while it stands and nothing is typed; Shift+↑ edits your last message where it stands.
			on_key = function(e: any): boolean
				return limit_card.keys(e, false) or Rewind.keys(e, rewind_props)
			end,
			keep = "chat",
			toolbar_id = "composer-toolbar",
			open_model = shared.open_model,
			model_open = model_open,
			tray = TRAY,
			aside = function(): number?
				return shared.pill_width_of("jump", shared.at_foot:get()):get()
			end,
			on_pill_width = shared.pill_teller("waiting", "window"),
			value = shared.text,
			atoms = shared.atoms,
			-- A team's chat takes words alone: nothing in it is mentioned.
			placeholder = ui.computed(function(): string
				local _, of_team = team.chat(session_id:get())
				if of_team and team_chat() then
					return ui.t("agents.team.chat.placeholder", { name = of_team.name }):get()
				end
				return ui.t("chat.composer.placeholder"):get()
			end) :: any,
			expanded = shown_new,
			snap = snap,
			menus_below = shown_new,
			running = running,
			access = access,
			access_auto = function(): boolean
				return store.offers_auto(model:get())
			end,
			plan = plan,
			model = model,
			effort = effort,
			fast = fast,
			options = options,
			harnesses = function(): { ds.Harness }
				return store.catalog:get().harnesses
			end,
			models_loading = function(): boolean
				return store.catalog:get().complete ~= true
			end,
			model_label = function(): string?
				local s = open()
				if s and s.model == model:get() then
					return s.model_label
				end
				return nil
			end,
			default_model = function(): string?
				local s = open()
				if not s or s.model ~= nil or s.harness == nil then
					return nil
				end
				local m = default_of(store.catalog:get().models, s.harness)
				return m and m.value
			end,
			models = function(): { ds.Model }
				return accounts.models(store.catalog:get().models)
			end,
			models_refreshing = accounts.refreshing,
			accounts = accounts.accounts,
			account_group = accounts.account_group,
			on_account = accounts.on_account,
			on_accounts_open = accounts.on_accounts_open,
			-- A new chat can be tried on several models: the row in the picker's foot, and the model button saying how many.
			model_after = function(): Node
				return ComparePick.Row(compare_props)
			end,
			model_after_when = function(): boolean
				return new_chat() and ComparePick.can(compare_props)
			end,
			model_over = function(): string?
				return if new_chat() then ComparePick.button_words() else nil
			end,
			-- The plus holds more than files where the chat's device has goals.
			plus_items = function(): { any }
				if new_chat() or team_chat() then
					return {}
				end
				return Goal.entries(session_id:peek(), chat_device())
			end,
			usage = function(): ds.ComposerUsage?
				local s = open()
				if not s or (s.context_tokens == nil and s.context_window == nil) then
					return nil
				end
				return { tokens = s.context_tokens, window = s.context_window }
			end,
			over_art = function(): boolean
				return shown_new() and art.showing:get()
			end,
			project = project,
			projects = where.projects,
			on_new_project = function()
				local add: any = require("@app/screens/shell/boundary").load("@app/screens/shell/add_project")
				if add then
					add.open()
				end
			end,
			device = device,
			devices = where.devices,
			checkout = checkout,
			carry = carry,
			can_carry = where.can_carry,
			on_fix_device = where.fix,
			branch = branch,
			branches = where.branches,
			branches_empty = where.branches_empty,
			branch_fixed = branch_fixed,
			-- Moving the chat to another device, where there is one it can go to.
			place_actions = {
				{
					label = ui.t("chat.move.menu"),
					icon = "arrow-right",
					shown = function(): boolean
						local id = session_id:get()
						local s = open()
						return id ~= nil and #move.entries(id, if s then (s :: any).device else nil) > 0
					end,
					on_click = function()
						local id = session_id:peek()
						if id then
							move.open(id)
						end
					end,
				},
			},
			on_reach = function(r: string)
				local s = open()
				local machine = if s then cloud.project_session(s.id, (s :: any).device) else nil
				if machine then
					cloud.set_session_reach(machine.chat, r)
				end
			end,
			reach = reach,
			reach_default = cloud.reach,
			cargo = shared.cargo,
			on_remove_cargo = shared.remove_cargo,
			cargo_chip = Carried.chip_spec,
			plain = team_chat,
			on_attach = function()
				if team_chat() then
					return
				end
				ui.open_files({ title = ui.t("chat.composer.attach_files"):get(), multiple = true }):after(function(files: any)
					if files and #files > 0 then
						shared.attach_files(files)
					end
				end, function() end)
			end,
			on_files = function(files: { any })
				shared.dropping:set({})
				if not team_chat() then
					shared.drop_files(files)
				end
			end,
			on_paste_image = function(): boolean
				if team_chat() then
					return true
				end
				store.paste_image():after(function(path: string?)
					if type(path) == "string" and path ~= "" then
						shared.attach_pasted_image(path)
					end
				end, function() end)
				return true
			end,
			drop_overlay = false,
			on_send = send,
			on_history = function(dir: number): boolean
				if editing:peek() then
					return false
				end
				local entry = recall.step(dir, shared.text:peek())
				if not entry then
					return false
				end
				History.show(shared.text, shared.atoms, entry)
				return true
			end,
			send_aside = function(): boolean
				return session_id:peek() == nil
			end,
			on_stop = function()
				local id = session_id:peek()
				if id then
					store.interrupt(id)
				end
			end,
			send_with = function(): string
				return prefs.send_with:get()
			end,
			on_escape = store.escape,
			queue = shown_queue,
			can_steer = function(): boolean
				local s = open()
				return running:get() and s ~= nil and s.steers == true and not team_chat()
			end,
			own_placeholder = team_chat,
			turn_running = function(): boolean
				return running:get()
			end,
			on_queue_send = function(row: string)
				local held, chat = Held.id_of(row), session_id:peek()
				if CloudMachine.outbox_id(row) or team_chat() then
					return
				elseif not held then
					asks.on_queue_send(row)
				elseif chat and not machine.hold_reason() then
					release(chat, held)
				end
			end,
			on_queue_edit = function(row: string)
				local held, chat = Held.id_of(row), session_id:peek()
				if CloudMachine.outbox_id(row) or team_chat() then
					return
				elseif not held then
					edits.on_queue_edit(row)
					return
				end
				local e = if chat then Held.remove(chat, held) else nil
				if e then
					-- Taken back to be changed: after what's typed there, the caret where it was (or at its end).
					shared.give_back(chat :: string, e.draft or { text = e.req.text or e.text })
				end
			end,
			on_queue_save = edits.on_queue_save,
			on_queue_cancel = edits.on_queue_cancel,
			on_queue_remove = function(row: string)
				local held, chat = Held.id_of(row), session_id:peek()
				if team_chat() then
					return
				end
				if held then
					if chat then
						Held.remove(chat, held)
					end
					return
				end
				local sent = CloudMachine.outbox_id(row)
				if sent then
					if chat and can_remove_held() then
						local message = nil
						for _, w in outbox:peek() or {} do
							if w.id == sent then
								message = w.message
							end
						end
						store.remove_held(chat, sent, message):after(function() end, function()
							own_notice:set { tone = "danger", key = "chat.composer.didnt_remove", dismissable = true }
						end)
					end
					return
				end
				asks.on_queue_remove(row)
			end,
			on_queue_reorder = function(from: number, to: number)
				local own = #queue:peek()
				if from <= own and to <= own and not team_chat() then
					asks.on_queue_reorder(from, to)
				end
			end,
			todos = asks.todos,
			tasks = tasks,
			on_open_task = function(ref: string)
				local id = session_id:peek()
				if id then
					lanes.open_task(id, ref)
				end
			end,
			task_detail = function(ref: string, row: any): Node
				return Subagents.Detail { id = ref, row = row, source = subagent_source }
			end,
			on_answer_task = function(ref: string, answer: string)
				local id = session_id:peek()
				if id then
					lanes.answer_task(id, ref, answer, function()
						own_notice:set { tone = "danger", key = "chat.delegates.failed", dismissable = true }
					end)
				end
			end,
			on_stop_task = function(task: string)
				local id = session_id:peek()
				if not id then
					return
				end
				local child = lanes.child_of(task)
				if child then
					sessions.stop(child):after(function() end, function()
						own_notice:set { tone = "danger", key = "chat.delegates.stop_failed", dismissable = true }
					end)
					return
				end
				store.stop_task(id, task):after(function() end, function()
					own_notice:set { tone = "danger", key = "chat.composer.couldnt_stop_task", dismissable = true }
				end)
			end,
			question = asks.question,
			chosen = asks.chosen,
			on_pick = asks.on_pick,
			on_answer = asks.on_answer,
			on_close_question = asks.on_close_question,
			on_back = asks.on_back,
			approval = asks.approval,
			can_always = asks.can_always,
			on_approve = asks.on_approve,
			on_deny = asks.on_deny,
			on_send_now = asks.on_send_now,
			on_send_all = asks.on_send_all,
			on_step = asks.on_step,
			plan_ask = asks.plan,
			on_plan = asks.on_plan,
			send_how = Asks.ways.send_how,
			send_default = Asks.ways.send_default,
			send_keys = Asks.ways.send_keys,
			enter_steers = Asks.ways.enter_steers,
			on_enter_steers = Asks.ways.on_enter_steers,
			notice = notice,
			on_dismiss_notice = function()
				own_notice:set(nil)
			end,
			on_notice_action = machine.wake,
			banner = function(): any
				return banner:get()
			end,
			on_banner = function()
				if session_id:peek() == nil then
					where.fix()
				else
					machine.on_banner()
				end
			end,
			on_dismiss_banner = function()
				if session_id:peek() == nil then
					own_notice:set(nil)
				else
					machine.dismiss_banner()
				end
			end,
			alerts = machine.alerts,
			on_alert_action = machine.on_alert,
			on_dismiss_alert = machine.dismiss,
			disabled = function(): boolean
				local s = store.session:get()
				local id = session_id:get()
				-- A chat moving to another device is held, its draft kept.
				return id ~= nil and ((s ~= nil and s.id == id and (s.state == "missing" or s.state == "offline")) or move.holds(id))
			end,
			focus = shared.focus,
			mentions = completions.lists,
			on_mention = completions.on_mention,
			on_mention_token = completions.on_token,
			mention_face = completions.face,
			-- Nothing of this computer is named to a team's agent: no file, no chat, no command of Wavex's.
			mention_enabled = function(trigger: string): boolean
				return not team_chat() and completions.enabled(trigger)
			end,
			mention_empty = completions.empty,
			mention_sections = completions.sections,
			draft_key = function(): any
				return session_id:get() or ""
			end,
		}
	end

	local page = ui.ref()
	local page_h = ui.state("chat_page_h", 0)
	local composer_zone = shared.drop_zone("composer")
	local counted = false
	ui.on_mount(function()
		if not counted then
			counted = true
			shared.composer_mounted()
		end
	end)
	ui.on_cleanup(function()
		if counted then
			counted = false
			shared.composer_gone()
		end
	end)
	local rest_tall = ui.computed(function(): number?
		local sizes = composer_sizes:get()
		return if sizes then sizes.rest else nil
	end)
	local function presented_height(): number
		local sizes = composer_sizes:get()
		return if sizes then sizes.presented else shared.dock_h:get()
	end
	local function target_y(): number
		if not new_chat() then
			return 0
		end
		local h = page.height or 0
		if h <= 0 then
			h = page_h:get()
		end
		local tall = presented_height()
		if tall <= 0 then
			tall = shared.dock_h:get()
		end
		local rest = rest_tall:get() or tall
		return Placement.dock_offset(h, rest, tall, FOOT, Dock.hero_offset())
	end
	local GLIDE = { duration = 260, ease = "out(3)" }
	local place = ui.state("chat_composer_place", 0)
	local was_new: boolean? = nil
	local hold = ui.state("chat_composer_hold", 0)
	local held_tall: number? = nil
	local gliding, holding: any = nil, nil
	local glide_goal: number? = nil
	local function cancel_glide()
		if gliding then gliding:cancel(); gliding = nil end
		glide_goal = nil
	end
	local function cancel_hold()
		if holding then holding:cancel(); holding = nil end
	end
	local function glide_to(y: number)
		local immediate = motion.reduced() or place_snap:get()
		if not immediate and gliding and glide_goal == y then return end
		cancel_glide()
		if immediate or math.abs(place:peek() - y) < 0.5 then
			place:set(y)
			return
		end
		glide_goal = y
		gliding = anime.animate(place, { value = y, duration = GLIDE.duration, ease = GLIDE.ease })
	end
	ui.on_cleanup(function()
		cancel_glide()
		cancel_hold()
	end)
	ui.effect(function()
		local y = target_y()
		local nc = new_chat()
		local switched = was_new ~= nil and nc ~= was_new
		was_new = nc
		local sent = switched and not nc and slide_to ~= nil
		if switched and nc then
			slide_to = nil
		end
		if switched and not sent then
			ui.batch(function()
				place_snap:set(true)
				form_new:set(nc)
				snap:set(snap:peek() + 1)
			end)
		elseif sent then
			ui.batch(function()
				place_snap:set(false)
				form_new:set(nc)
			end)
		else
			form_new:set(nc)
		end
		if nc then
			cancel_glide()
			place:set(y)
			local tall = presented_height()
			if model_open:get() then
				cancel_hold()
				held_tall = held_tall or tall
				hold:set(held_tall - tall)
			elseif held_tall then
				held_tall = nil
				cancel_hold()
				if motion.reduced() then hold:set(0)
				else holding = anime.animate(hold, { value = 0, duration = GLIDE.duration, ease = GLIDE.ease }) end
			end
			return
		end
		cancel_hold()
		held_tall = nil
		hold:set(0)
		glide_to(y)
	end)
	local chat_was: string? = route.chat:peek().session
	ui.effect(function()
		local now = route.chat:get().session
		if now ~= chat_was then
			chat_was = now
			if slide_to ~= nil and now == slide_to then
				place_snap:set(false)
				return
			end
			slide_to = nil
			ui.batch(function()
				place_snap:set(true)
				snap:set(snap:peek() + 1)
			end)
		end
	end)
	return ui.overlay {
		ref = page,
		opacity = function(): number
			return if route.on_page() then 0 else 1
		end,
		on_resize = function(size: { w: number, h: number })
			if size.h >= 1 and math.abs(page_h:peek() - size.h) >= 1 then
				page_h:set(size.h)
			end
		end,
		absolute = true,
		left = 0,
		right = 0,
		top = 0,
		bottom = 0,
		pointer_events = "none",
		ui.row {
			absolute = true,
			pointer_events = "none",
			left = 0,
			right = 0,
			top = function(): any
				return if new_chat() then "50%" else nil
			end,
			bottom = function(): any
				return if new_chat() then nil else FOOT
			end,
			px = require("@app/screens/chat/dock").SIDES,
			justify = "center",
			id = "chat-composer-dock",
			y = function(): number
				if not new_chat() then
					return place:get()
				end
				local tall = presented_height()
				if tall <= 0 then
					tall = shared.dock_h:get()
				end
				local rest = rest_tall:get() or tall
				local at = Placement.new_offset(page.height or 0, rest, tall, FOOT, Dock.hero_offset())
				return at + hold:get()
			end,
			ui.column {
				id = "chat-composer-frame",
				provide = { session = session_id },
				w_full = true,
				pointer_events = "auto",
				max_w = ui.spring(
					ui.computed(function(): number
						return prefs.conversation_width:get()
					end),
					DOCK
				),
				on_resize = measured,
				ui.div {
					id = "chat-composer-stack",
					provide = { session = session_id },
					w_full = true,
					pointer_events = "auto",

					on_file_hover = composer_zone.on_file_hover,
					on_file_drop = composer_zone.on_file_drop,
					drop_when = composer_zone.drop_when,
					on_drag_over = composer_zone.on_drag_over,
					on_drag_leave = composer_zone.on_drag_leave,
					on_hover = composer_zone.on_hover,
					on_drop = composer_zone.on_drop,
					-- A chat moving to another device says so first, and how it ended (with the way on).
					ui.show(over_chat, function(): Node
						return move.Status {
							chat = function(): string?
								return session_id:get()
							end,
							device = chat_device,
						}
					end),
					-- A fresh worktree being prepared: one quiet line, its steps folded under it. Not beside a move.
					ui.show(function(): boolean
						return over_chat() and not moving_box()
					end, function(): Node
						return Environment.Line {
							chat = function(): string?
								return session_id:get()
							end,
							device = chat_device,
						}
					end),
					-- A plan limit, said calmly over the composer. One large card at a time: it waits while the chat moves or asks something.
					ui.show(function(): boolean
						return over_chat() and limit_room()
					end, function(): Node
						return limit_card.Card(limit_props)
					end),
					-- A new chat tried on several models names them (only a new chat: the boxes above are a chat's).
					ui.show(function(): boolean
						return new_chat() and not route.needs_project:get() and not route.on_page()
					end, function(): Node
						return ComparePick.Chip(compare_props)
					end),
					-- The chat's goal: one quiet row, which stays one row while a box stands over it.
					ui.show(over_chat, function(): Node
						return Goal.Line {
							chat = function(): string?
								return session_id:get()
							end,
							device = chat_device,
							crowded = crowded,
						}
					end),
					-- The composer itself: what stands over it (the rows above, and a plugin's line placed before it, which lands right here) is the frame's height past its sizes.
					ui.div {
						id = "chat-composer",
						hook = "chat.composer",
						provide = { session = session_id },
						w_full = true,
						ref = box,
						ui.show(function(): boolean
							return not route.needs_project:get() and not route.on_page() and team_note:get() == nil
						end, composer()),
					},
					-- A team's chat that is read and not written to says so where the composer would stand.
					ui.show(
						function(): boolean
							local note = team_note:get()
							return note ~= nil and note ~= "" and not route.on_page()
						end,
						ui.column {
							id = "chat-team-note",
							w_full = true,
							-- As far off the foot as the composer's own footer line keeps it.
							pb = "$space.6",
							ds.Callout {
								tone = "neutral",
								icon = "eye",
								title = function(): string
									return team_note:get() or ""
								end,
							},
						}
					),
				},
			},
		},
		DropOverlay { shown = shared.carrying, id = "chat-drop" },
		-- The models a new chat is tried on, ticked here.
		ComparePick.Dialog(compare_props),
		DropOverlay { shown = shared.carrying_session, id = "chat-drop-mention", label = ui.t("chat.composer.drop_to_mention") :: any },
	}
end

return Composer
