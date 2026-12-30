-- What a chat's composer shows of its session beyond its draft, and what's done with it, for one chat by its id: what the agent asks (a question, an approval), th

local store = require("@app/screens/chat/store")
local keys = require("@app/screens/shell/keys")
local Carried = require("@app/screens/chat/carried")
local ComposerAtoms = require("@ds/composer_atoms")
local T = require("@ds/transcript")

local M = {}

export type Edits = {
	id: () -> string?,
	text: State<string>,
	atoms: State<{ any }>?,
	editing: State<{ item: string, chat: string?, aside: string, aside_cargo: { any }?, aside_atoms: { any }?, queued: string?, queued_files: string? }?>,
	focus: () -> (),
	say: (tone: string, key: string) -> (),
	cargo: (() -> { any })?,
	set_cargo: (({ any }) -> ())?,
	-- Hands an edit that wasn't saved back to the draft of the chat it was made in (screens/chat/shared give_back).
	give_back: ((id: string, d: { text: string, atoms: { any }?, cargo: { any }? }) -> ())?,
}

local chips = 0
local function chips_of(attachments: { any }?): { any }
	local out = {}
	for _, a in attachments or {} do
		chips += 1
		table.insert(out, {
			id = `queued-file-{chips}`,
			kind = a.kind,
			name = a.name,
			src = a.src,
			path = a.path,
			on_host = true,
		})
	end
	return out
end

-- Which files a list of chips stands for, to tell an edited list from the queued one.
-- How long a request on its way keeps another send of it back, when its host doesn't answer.
M.HOLD_MS = 15000

-- Edits of queued messages left for another chat, by chat: taken up again on the way back (queue_edits park, unpark).
M.parked = {} :: { [string]: { now: any, d: any } }

local function files_key(list: { any }?): string
	local out = {}
	for _, c in list or {} do
		table.insert(out, tostring(c.path or c.name))
	end
	return table.concat(out, "\n")
end

function M.queue_edits(e: Edits): { [string]: any }
	-- What the field held before the edit goes back into it.
	local function put_back(now: any)
		ui.batch(function()
			e.editing:set(nil)
			if e.atoms then
				ComposerAtoms.apply(e.text, e.atoms, now.aside, now.aside_atoms or {}, nil, #now.aside)
			else
				e.text:set(now.aside)
			end
			if e.set_cargo and now.aside_cargo then
				e.set_cargo(now.aside_cargo)
			end
		end)
	end
	-- The edit as it stands, and what hands it back when it isn't saved. The queue still holds the message as it was,
	-- so only what was changed comes back.
	local function edited(id: string, now: any): ({ text: string, atoms: { any }, cargo: { any }? }, () -> boolean)
		local d = {
			text = e.text:peek(),
			atoms = if e.atoms then ComposerAtoms.live(e.atoms) else {},
			cargo = if e.cargo then e.cargo() else nil,
		}
		return d, function(): boolean
			if e.give_back and (d.text ~= now.queued or files_key(d.cargo) ~= now.queued_files) then
				e.give_back(id, d)
				return true
			end
			return false
		end
	end
	-- An edit is its chat's: ended, saved or lost there, whichever chat is open by then.
	local function finish(action: string)
		local now = e.editing:peek()
		local id = if now then now.chat or e.id() else nil
		if not now or not id then
			return
		end
		local d, unsaved = edited(id, now)
		local words = if e.atoms then ComposerAtoms.encode(d.text, d.atoms) else d.text
		local files = if d.cargo then Carried.pack(d.cargo, "", "").attachments else nil
		put_back(now)
		store.queue_finish(id, now.item, action, if action == "commit" then words else nil, if action == "commit" then files else nil):after(function() end, function(err: any)
			local why = err and err.message
			e.say("danger", if why == "conflict" then "chat.composer.edit_conflict" else "chat.composer.edit_not_saved")
			if action == "commit" then
				unsaved()
			end
		end)
	end
	-- The queue let go of the message being edited (its hold ran out, or another device took it).
	local function lost()
		local now = e.editing:peek()
		local id = if now then now.chat or e.id() else nil
		if not now or not id then
			return
		end
		local _, unsaved = edited(id, now)
		put_back(now)
		if unsaved() then
			e.say("danger", "chat.composer.edit_not_saved")
		end
	end
	-- Left for another chat mid-edit: the edit waits for its chat, the field holds what it held before, and the queue keeps the message as it was meanwhile.
	local function park()
		local now = e.editing:peek()
		local id = if now then now.chat or e.id() else nil
		if not now or not id then
			return
		end
		local d = edited(id, now)
		M.parked[id] = { now = now, d = d }
		put_back(now)
	end
	-- Back in a chat left mid-edit: the edit as it was left, over the draft the chat holds now.
	local function unpark(id: string?)
		local p = if id then M.parked[id] else nil
		if not p or not id or e.editing:peek() then
			return
		end
		M.parked[id] = nil
		local now = table.clone(p.now)
		now.aside = e.text:peek()
		now.aside_atoms = if e.atoms then ComposerAtoms.live(e.atoms) else nil
		now.aside_cargo = if e.cargo then e.cargo() else nil
		ui.batch(function()
			e.editing:set(now)
			if e.atoms then
				ComposerAtoms.apply(e.text, e.atoms, p.d.text, p.d.atoms or {}, nil, #p.d.text)
			else
				e.text:set(p.d.text)
			end
			if e.set_cargo and p.d.cargo then
				e.set_cargo(p.d.cargo)
			end
		end)
	end
	return {
		finish = finish,
		lost = lost,
		park = park,
		unpark = unpark,
		on_queue_edit = function(item: string)
			local id = e.id()
			if not id or e.editing:peek() then
				return
			end
			store.queue_edit(id, item):after(function(got: any)
				local queued = if got and type(got.text) == "string" then got.text else ""
				local queued_cargo = chips_of(if got then got.attachments else nil)
				ui.batch(function()
					e.editing:set {
						item = item,
						chat = id,
						queued = queued,
						queued_files = files_key(queued_cargo),
						aside = e.text:peek(),
						aside_cargo = if e.cargo then e.cargo() else nil,
						aside_atoms = if e.atoms then ComposerAtoms.live(e.atoms) else nil,
					}
					-- The queued words to change, the caret at their end.
					if e.atoms then
						ComposerAtoms.apply(e.text, e.atoms, queued, {}, nil, #queued)
					else
						e.text:set(queued)
					end
					if e.atoms then
						e.atoms:set({})
					end
					if e.set_cargo then
						e.set_cargo(queued_cargo)
					end
				end)
				e.focus()
			end, function(err: any)
				e.say("warning", if err and err.message == "locked" then "chat.composer.edit_locked" else "chat.composer.edit_unavailable")
			end)
		end,
		on_queue_save = function()
			finish("commit")
		end,
		on_queue_cancel = function()
			finish("cancel")
		end,
	}
end

export type Bind = {
	id: () -> string?,
	session: () -> any,
	chosen: State<{ [string]: boolean }>,
	asked: State<any>,
	say: ((tone: string, key: string) -> ())?,
	name: (string | () -> string?)?,
}

-- One thing the agent waits on, as the host lists them (src/chat.rs ask_items): a question of a request, an approval, or a plan.
export type Item = {
	key: string,
	request: string,
	question_id: string?,
	kind: string,
	question: any?,
	approval: any?,
	plan: any?,
	-- From an older host that says only the newest ask: answered page by page as before.
	legacy: boolean?,
	-- Asked by a subagent through the agent (the engine's `parentToolUseId`).
	subagent: boolean?,
}
export type Saved = { values: { string }, text: string }

-- Answers kept until they are sent, by chat and by item: kept across chats and launches, let go once the agent no longer asks.
M.saved = ui.persist("chat_asks_saved", {} :: { [string]: { [string]: Saved } })
-- Which item each chat's card shows, once the person stepped to one.
local at_key = ui.state("chat_asks_at", {} :: { [string]: string })

function M.items_of(s: any): { Item }
	if type(s) ~= "table" then
		return {}
	end
	if type(s.asks) == "table" and #s.asks > 0 then
		return s.asks
	end
	local a = s.ask
	if type(a) == "table" and a.request then
		return { { key = a.request, request = a.request, kind = a.kind, question = a.question, approval = a.approval, plan = a.plan, legacy = true } }
	end
	return {}
end

-- Where the card is: the item stepped to, else the first nothing is kept for, else the first.
function M.current(items: { Item }, saved: { [string]: Saved }, want: string?): (Item?, number)
	if want then
		for i, it in items do
			if it.key == want then
				return it, i
			end
		end
	end
	for i, it in items do
		if not saved[it.key] then
			return it, i
		end
	end
	return items[1], 1
end

local function answered(a: any): Saved?
	if type(a) ~= "table" then
		return nil
	end
	local values: { string } = {}
	for _, v in a.values or {} do
		table.insert(values, v)
	end
	local text = string.match(tostring(a.text or ""), "^%s*(.-)%s*$") or ""
	if #values == 0 and text == "" then
		return nil
	end
	return { values = values, text = text }
end

-- How a message goes while the agent works (steer, queue, interrupt), as the person's shortcuts say: for the composer's send menu and keys.
M.ways = {
	send_how = keys.send_how,
	send_default = keys.send_default,
	send_keys = function(): { [string]: string }
		local out: { [string]: string } = {}
		for how, id in keys.SENDS do
			out[how] = keys.combo(id)
		end
		return out
	end,
	enter_steers = keys.enter_steers,
	on_enter_steers = keys.set_enter_steers,
}

-- The way a message sent now goes, for the host (src/chat.rs send: `deliver`): nil while queueing, which is what it does without one.
function M.deliver(how: string?): string?
	local way = how or keys.send_default()
	return if way == "queue" then nil else way
end

function M.bind(b: Bind): { [string]: any }
	local items = ui.computed(function(): { Item }
		return M.items_of(b.session())
	end)
	local function kept(): { [string]: Saved }
		local id = b.id()
		return if id then M.saved:get()[id] or {} else {}
	end
	local now = ui.computed(function(): { item: Item?, at: number }
		local id = b.id()
		local list = items:get()
		local item, at = M.current(list, kept(), if id then at_key:get()[id] else nil)
		return { item = item, at = at }
	end)
	local ask = ui.computed(function(): store.Ask?
		local s = b.session()
		return if s then s.ask else nil
	end)
	-- What the agent no longer asks isn't kept: once the chat is heard, its kept answers are those of what it still asks.
	ui.effect(function()
		local s = b.session()
		local id = b.id()
		if not id or type(s) ~= "table" or s.id ~= id or s.state ~= "ready" or type(s.asks) ~= "table" then
			return
		end
		local live: { [string]: boolean } = {}
		for _, it in s.asks do
			live[it.key] = true
		end
		local mine = M.saved:peek()[id]
		if not mine then
			return
		end
		local left: { [string]: Saved } = {}
		local dropped = false
		for k, v in mine do
			if live[k] then
				left[k] = v
			else
				dropped = true
			end
		end
		if dropped then
			M.saved:set_key({ id }, if next(left) then left else nil)
		end
	end)
	local function card(): boolean
		local it = now:get().item
		return it ~= nil and not it.legacy
	end
	local question = ui.computed(function(): any
		local n = now:get()
		local it = n.item
		if not it or it.kind ~= "question" or not it.question then
			return nil
		end
		if it.legacy then
			return it.question
		end
		local q = table.clone(it.question)
		local mine = kept()
		local saved, left = 0, 0
		for _, other in items:get() do
			if mine[other.key] then
				saved += 1
			elseif other.key ~= it.key and other.kind == "question" then
				left += 1
			end
		end
		q.card = true
		q.subagent = it.subagent
		q.page = n.at
		q.pages = #items:get()
		q.saved = saved
		q.left = left
		q.done = mine[it.key] ~= nil
		q.own = if mine[it.key] and mine[it.key].text ~= "" then mine[it.key].text else nil
		return q
	end)
	local approval = ui.computed(function(): any
		local n = now:get()
		local it = n.item
		if not it or it.kind ~= "approval" or not it.approval then
			return nil
		end
		if it.legacy or (#items:get() <= 1 and not it.subagent) then
			return it.approval
		end
		local a = table.clone(it.approval)
		a.subagent = it.subagent
		a.page = n.at
		a.pages = #items:get()
		return a
	end)
	local plan = ui.computed(function(): any
		local n = now:get()
		local it = n.item
		if not it or it.kind ~= "plan" then
			return nil
		end
		local p = table.clone(it.plan or { title = "" })
		p.subagent = it.subagent
		if #items:get() > 1 then
			p.page = n.at
			p.pages = #items:get()
		end
		return p
	end)
	-- The picks shown are the item's: what was kept for it, or none, each time the card moves to another item.
	ui.effect(function()
		local it = now:get().item
		local id = b.id()
		local key = if it then (if it.legacy then it.request else it.key) else nil
		local was = b.asked:peek()
		if type(was) == "table" and was.id == id and was.request == key then
			return
		end
		b.asked:set({ id = id, request = key })
		if type(was) ~= "table" or was.id ~= id or not it or it.legacy then
			if type(was) == "table" and was.id == id then
				b.chosen:set({})
			end
			return
		end
		local mine = kept()[it.key]
		local picked: { [string]: boolean } = {}
		for _, v in if mine then mine.values else {} do
			picked[v] = true
		end
		b.chosen:set(picked)
	end)
	local function say(key: string)
		if b.say then
			b.say("danger", key)
		end
	end
	local function keep(id: string, key: string, a: Saved?)
		local mine = table.clone(M.saved:peek()[id] or {})
		mine[key] = a
		M.saved:set_key({ id }, if next(mine) then mine else nil)
	end
	local function step_to(id: string, key: string?)
		local all = table.clone(at_key:peek())
		all[id] = key
		at_key:set(all)
	end
	-- The next question after this one that nothing is kept for, going round: an approval or a plan is answered by its own buttons, not stepped onto.
	local function next_open(id: string, from: number): string?
		local list = items:peek()
		local mine = M.saved:peek()[id] or {}
		for k = 1, #list - 1 do
			local it = list[(from - 1 + k) % #list + 1]
			if it.kind == "question" and not mine[it.key] then
				return it.key
			end
		end
		return nil
	end
	-- Requests on their way, so a second Enter or click while one goes doesn't send it again.
	local sending: { [string]: boolean } = {}
	-- One request's answers, from what is kept for its questions, sent as one: a question nothing is kept for goes back unanswered.
	local function send_request(id: string, request: string)
		local flight = `{id}|{request}`
		if sending[flight] then
			return
		end
		sending[flight] = true
		-- A host that never answers (the connection went) doesn't keep it from going again.
		ui.after(M.HOLD_MS, function()
			sending[flight] = nil
		end)
		local list: { any } = {}
		local keys: { string } = {}
		local mine = M.saved:peek()[id] or {}
		for _, it in items:peek() do
			if it.request == request and it.kind == "question" then
				local a = mine[it.key]
				table.insert(list, { question = it.question_id, values = if a then a.values else {}, text = if a then a.text else "" })
				table.insert(keys, it.key)
			end
		end
		store.answers(id, request, list):after(function()
			sending[flight] = nil
			for _, k in keys do
				keep(id, k, nil)
			end
		end, function()
			sending[flight] = nil
			say("chat.composer.answers_not_sent")
		end)
	end
	local function on_answer_now(a: any)
		local id, n = b.id(), now:peek()
		local it = n.item
		if not id or not it or it.kind ~= "question" then
			return
		end
		local got = answered(a)
		if got then
			keep(id, it.key, got)
		end
	end
	local function send_all(a: any?)
		local id = b.id()
		if not id then
			return
		end
		on_answer_now(a)
		local mine = M.saved:peek()[id] or {}
		local seen: { [string]: boolean } = {}
		for _, it in items:peek() do
			if mine[it.key] and not seen[it.request] then
				seen[it.request] = true
				send_request(id, it.request)
			end
		end
	end
	local function list(key: string): any
		return ui.computed(function(): { any }
			local s = b.session()
			return if s and s[key] then s[key] else {}
		end)
	end
	local queue = list("queue")
	local function on_item(f: (id: string, it: Item) -> ())
		return function(...)
			local id, it = b.id(), now:peek().item
			if id and it then
				f(id, it)
			end
		end
	end
	return {
		ask = ask,
		items = items,
		question = question,
		approval = approval,
		plan = plan,
		chosen = b.chosen,
		on_pick = function(value: string)
			local q = question:peek()
			local now = table.clone(b.chosen:peek())
			if q and q.multi then
				now[value] = not now[value] or nil
			else
				now = { [value] = true }
			end
			b.chosen:set(now)
		end,
		-- Enter: on the card, the answer is kept and the next open item shows, or with none left every kept answer goes; else answered as before.
		on_answer = function(a: any)
			local id, n = b.id(), now:peek()
			local it = n.item
			if not id or not it then
				return
			end
			if it.legacy then
				store.answer(id, it.request, a)
				return
			end
			on_answer_now(a)
			local to = next_open(id, n.at)
			if to then
				step_to(id, to)
			else
				send_all(nil)
			end
		end,
		on_send_now = function(a: any?)
			local id, it = b.id(), now:peek().item
			if not id or not it or it.legacy then
				return
			end
			on_answer_now(a)
			send_request(id, it.request)
		end,
		on_send_all = function(a: any?)
			send_all(a)
		end,
		on_step = function(by: number, a: any?)
			local id, n = b.id(), now:peek()
			local list = items:peek()
			if not id or #list < 2 then
				return
			end
			on_answer_now(a)
			local to = list[(n.at - 1 + by) % #list + 1]
			step_to(id, to.key)
		end,
		-- Put aside without an answer: the whole request it belongs to, as the agent asked it.
		on_close_question = on_item(function(id: string, it: Item)
			store.deny(id, it.request)
			for _, other in items:peek() do
				if other.request == it.request then
					keep(id, other.key, nil)
				end
			end
		end),
		on_back = on_item(function(id: string, it: Item)
			store.question_back(id, it.request):after(function(picked: any)
				local now: { [string]: boolean } = {}
				for _, v in picked or {} do
					now[v] = true
				end
				b.chosen:set(now)
			end, function() end)
		end),
		-- Only where the agent can be told so (the host says it per approval).
		can_always = function(): boolean
			local it = now:get().item
			return it ~= nil and it.kind == "approval" and type(it.approval) == "table" and it.approval.can_always == true
		end,
		on_approve = function(scope: string)
			local id, it = b.id(), now:peek().item
			if id and it then
				store.approve(id, it.request, scope)
			end
		end,
		on_deny = on_item(function(id: string, it: Item)
			store.deny(id, it.request)
		end),
		on_plan = function(what: string, text: string?)
			local id, it = b.id(), now:peek().item
			if not id or not it or it.kind ~= "plan" then
				return
			end
			if what == "approve" then
				store.approve(id, it.request, "once")
			elseif what == "changes" and text and string.find(text, "%S") then
				store.deny(id, it.request, text)
			else
				store.deny(id, it.request)
			end
		end,
		card = card,
		queue = queue,
		on_queue_send = function(item: string)
			local id = b.id()
			if id then
				T.steer(function()
					store.queue(id, { op = "send", item = item }, function()
						if b.say then
							b.say("danger", "chat.composer.didnt_send_waits")
						end
					end)
				end, item, if type(b.name) == "function" then b.name() else b.name)
			end
		end,
		on_queue_remove = function(item: string)
			local id = b.id()
			if id then
				store.queue(id, { op = "remove", item = item })
			end
		end,
		on_queue_reorder = function(from: number, to: number)
			local id = b.id()
			local items = queue:peek()
			if id and items[from] then
				store.queue(id, { op = "move", item = items[from].id, to = to })
			end
		end,
		todos = list("todos"),
		tasks = list("tasks"),
	}
end

return M
