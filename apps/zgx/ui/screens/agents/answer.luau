-- What a chat stopped on the person asks, answered where it is listed (Needs you) without opening it: one thing at a time, as the chat's own card shows it (ds/composer_ask), each sent once it is answered and the next shown after it. A request of several questions goes as one, once its last is answered. A chat on a device that is off takes the answer when it is back, and says so.

local ds = require("@ds")
local ask = require("@ds/composer_ask")
local control = require("@ds/control")
local toast = require("@ds/toast")
local sessions = require("@account/sessions")
local store = require("@app/screens/chat/store")
local model = require("@app/screens/agents/model")

local M = {}

-- What the host knows each asking chat waits on (src/chat.rs ask_details_value): its newest request, and every open one as items.
local details = ui.shared("chat.ask_details", {} :: { [string]: any })

export type Item = { key: string, request: string, question_id: string?, kind: string, question: any?, approval: any?, plan: any?, subagent: boolean? }

-- The items one chat waits on, from what the host said of it: an older host that lists none says its newest request alone.
function M.items_of(d: any): { Item }
	if type(d) ~= "table" then
		return {}
	end
	if type(d.items) == "table" and #d.items > 0 then
		return d.items
	end
	if not d.request then
		return {}
	end
	if d.kind == "approval" then
		return { { key = d.request, request = d.request, kind = "approval", approval = { title = ui.t("agents.answer.allow_this"):get(), command = d.command, detail = if d.command then nil else d.detail } } }
	end
	local options: { any } = {}
	for _, o in d.options or {} do
		table.insert(options, { value = o, label = o })
	end
	return { { key = d.request, request = d.request, kind = "question", question = { text = d.detail or "", options = options } } }
end

-- Whether the host said what the chat waits on, so it can be answered here and not only in the chat.
function M.answerable(chat: string): boolean
	return #M.items_of(details:get()[chat]) > 0
end

local function chat_row(id: string): sessions.Chat?
	local now = sessions.now:get()
	for _, c in now.chats do
		if c.id == id then
			return c
		end
	end
	for _, list in now.children or {} do
		for _, c in list do
			if c.id == id then
				return c
			end
		end
	end
	return nil
end

-- That the device of `chat` is off, and what that means for an answer.
function M.offline_words(chat: string): string
	local c = chat_row(chat)
	local name = if c then model.device_name(c.device) else nil
	return if name then ui.t("agents.answer.offline", { device = name }):get() else ui.t("agents.answer.offline_unnamed"):get()
end

-- The answer for one question as the host takes it (src/chat.rs answers_for).
type Kept = { values: { string }, text: string }

-- `quiet`: the card around it says itself that the device is off and that nothing can be answered here (Card does).
export type Props = { chat: string, quiet: boolean? }

M.Answer = ui.component(function(props: Props): Node
	local id = props.chat
	-- What was sent from here, kept out of sight at once, until the host says the chat no longer asks it.
	local sent = ui.use_state({} :: { [string]: boolean })
	-- Answers to the questions of a request not yet sent, by item.
	local kept = ui.use_state({} :: { [string]: Kept })
	local chosen = ui.use_state({} :: { [string]: boolean })
	local typed = ui.use_state("")
	local busy = ui.use_state(false)
	local all = ui.computed(function(): { Item }
		return M.items_of(details:get()[id])
	end)
	local open = ui.computed(function(): { Item }
		local out: { Item } = {}
		local gone = sent:get()
		for _, it in all:get() do
			if not gone[it.key] then
				table.insert(out, it)
			end
		end
		return out
	end)
	local function current(): Item?
		return open:get()[1]
	end
	-- Each time another item shows, what was kept for it, or nothing.
	ui.effect(function()
		local it = current()
		local k = if it then kept:peek()[it.key] else nil
		local picked: { [string]: boolean } = {}
		for _, v in if k then k.values else {} do
			picked[v] = true
		end
		chosen:set(picked)
		typed:set(if k then k.text else "")
	end)
	local function offline(): boolean
		local c = chat_row(id)
		return c ~= nil and model.chat_offline(c)
	end
	local function hide(keys: { string }, on: boolean)
		local now = table.clone(sent:peek())
		for _, k in keys do
			now[k] = if on then true else nil
		end
		sent:set(now)
	end
	-- Sent: out of sight at once, and back with a word if it doesn't go.
	local function respond(keys: { string }, request: string, decision: string, more: any?)
		if busy:peek() then
			return
		end
		busy:set(true)
		hide(keys, true)
		local heard = false
		local function failed()
			busy:set(false)
			hide(keys, false)
			toast.show { title = ui.t("agents.answer.failed"):get(), tone = "danger" }
		end
		-- A host that never answers (the connection went): what was sent shows again, to be answered once more.
		ui.after(15000, function()
			if not heard then
				heard = true
				failed()
			end
		end)
		store.respond_child(id, request, decision, nil, more):after(function()
			if not heard then
				heard = true
				busy:set(false)
			end
		end, function()
			if not heard then
				heard = true
				failed()
			end
		end)
	end
	local function picked_values(it: Item): { string }
		local out: { string } = {}
		for _, o in (it.question and it.question.options) or {} do
			if chosen:peek()[o.value] then
				table.insert(out, o.value)
			end
		end
		return out
	end
	-- The request's other questions still to answer, after this one.
	local function rest_of(it: Item): { Item }
		local out: { Item } = {}
		for _, other in open:peek() do
			if other.request == it.request and other.key ~= it.key and other.kind == "question" then
				table.insert(out, other)
			end
		end
		return out
	end
	local function answer_question()
		local it = current()
		if not it or it.kind ~= "question" then
			return
		end
		local mine = { values = picked_values(it), text = string.match(typed:peek(), "^%s*(.-)%s*$") or "" }
		if #mine.values == 0 and mine.text == "" then
			return
		end
		local all_kept = table.clone(kept:peek())
		all_kept[it.key] = mine
		kept:set(all_kept)
		if #rest_of(it) > 0 then
			-- Kept for now; the next question of the request shows.
			hide({ it.key }, true)
			return
		end
		local answers: { any } = {}
		local keys: { string } = {}
		for _, other in all:peek() do
			if other.request == it.request and other.kind == "question" then
				local k = all_kept[other.key]
				table.insert(answers, { question = other.question_id, values = if k then k.values else {}, text = if k then k.text else "" })
				table.insert(keys, other.key)
			end
		end
		respond(keys, it.request, "answers", { answers = answers })
	end
	local function keys_of(request: string): { string }
		local out: { string } = {}
		for _, other in all:peek() do
			if other.request == request then
				table.insert(out, other.key)
			end
		end
		return out
	end
	local function on_pick(value: string)
		local it = current()
		local now = table.clone(chosen:peek())
		if it and it.question and it.question.multi then
			now[value] = not now[value] or nil
		else
			now = { [value] = true }
		end
		chosen:set(now)
	end
	local function has_text(): boolean
		return string.find(typed:get(), "%S") ~= nil
	end
	local function can_send(): boolean
		if has_text() then
			return true
		end
		for _, on in chosen:get() do
			if on then
				return true
			end
		end
		return false
	end
	local function page(it: Item, n: number): any
		local list = open:peek()
		local shown = table.clone(it.question or it.approval or it.plan or {})
		shown.subagent = it.subagent
		if #list > 1 then
			shown.page, shown.pages, shown.card = n, #list, it.kind == "question" or nil
		end
		return shown
	end
	local function button(word: string, tone: string, on_click: () -> (), enabled: (() -> boolean)?, tip: string?): Node
		return ds.Button {
			ui.t(word) :: any,
			tone = tone,
			size = "sm",
			tooltip = if tip then ui.t(tip):get() else nil,
			disabled = function(): boolean
				return busy:get() or (enabled ~= nil and not enabled())
			end,
			on_click = on_click,
		}
	end
	local function field(placeholder: string, on_commit: () -> ()): Node
		return ds.TextField {
			value = typed,
			placeholder = ui.t(placeholder),
			size = "sm",
			w_full = true,
			on_commit = function()
				on_commit()
			end,
		}
	end
	local function body(it: Item): Node
		if it.kind == "approval" then
			return ui.column {
				w_full = true,
				gap = "$space.3",
				ask.Approval { approval = page(it, 1), bare = true },
				ui.row {
					w_full = true,
					justify = "end",
					gap = "$space.2",
					button("agents.answer.deny", "secondary", function()
						respond({ it.key }, it.request, "deny")
					end),
					if it.approval and it.approval.can_always
						then button("agents.answer.always", "secondary", function()
							respond({ it.key }, it.request, "always")
						end)
						else nil,
					-- What Allow means, as in the chat's own card: in its tooltip.
					button("agents.answer.allow", "primary", function()
						respond({ it.key }, it.request, "once")
					end, nil, "ds.composer.allow_once"),
				},
			}
		elseif it.kind == "plan" then
			return ui.column {
				w_full = true,
				gap = "$space.3",
				ask.Plan { plan = page(it, 1), bare = true },
				field("agents.answer.changes_placeholder", function()
					if has_text() then
						respond({ it.key }, it.request, "deny", { text = typed:peek() })
					end
				end),
				ui.row {
					w_full = true,
					justify = "end",
					gap = "$space.2",
					button("agents.answer.reject", "ghost", function()
						respond({ it.key }, it.request, "deny")
					end),
					button("agents.answer.ask_changes", "secondary", function()
						respond({ it.key }, it.request, "deny", { text = typed:peek() })
					end, has_text),
					button("agents.answer.approve", "primary", function()
						respond({ it.key }, it.request, "once")
					end),
				},
			}
		end
		return ui.column {
			w_full = true,
			gap = "$space.3",
			ask.Question { question = page(it, 1), chosen = chosen, on_pick = on_pick, bare = true },
			field("agents.answer.own_placeholder", answer_question),
			ui.row {
				w_full = true,
				justify = "end",
				gap = "$space.2",
				-- Put aside without an answer: the whole request it belongs to, as the agent asked it.
				button("agents.answer.dismiss", "ghost", function()
					respond(keys_of(it.request), it.request, "deny")
				end),
				button(if #rest_of(it) > 0 then "agents.answer.next" else "agents.answer.send", "primary", answer_question, can_send),
			},
		}
	end
	return ui.column {
		w_full = true,
		gap = "$space.2",
		-- Said before anything is answered: a device that is off takes the answer once it is back.
		ui.show(function(): boolean
			return not props.quiet and #open:get() > 0 and offline()
		end, function(): Node
			return ui.row {
				w_full = true,
				gap = "$space.1",
				items = "center",
				ds.Icon { name = "wifi-off", size = 14, color = "$text.secondary" },
				ds.Text {
					function(): string
						return M.offline_words(id)
					end,
					style = "label",
					tone = "secondary",
					wrap = true,
					literal = true,
					grow = 1,
					min_w = 0,
				},
			}
		end),
		ui.presence(function(): string?
			local it = current()
			if not it then
				return nil
			end
			-- Keyed by the item and where it stands among the rest, so the count over it follows.
			return `{it.key}|{#open:get()}`
		end, function(key: string): Node
			local it = current() :: Item
			return body(it)
		end, {
			w_full = true,
			enter = { opacity = { 0, 1 }, duration = 160, ease = "outCubic" },
			exit = { opacity = 0, duration = 100 },
		}),
		-- Nothing to answer from here: the host hasn't heard what this chat asks (another device's chat it doesn't follow).
		ui.show(function(): boolean
			return not props.quiet and #all:get() == 0
		end, function(): Node
			return ds.Text { ui.t("agents.answer.open_to_answer"), style = "label", tone = "secondary", wrap = true, w_full = true }
		end),
	}
end)

-- Where a chat of no agent is: its project's folder and the device it runs on.
local function where(c: sessions.Chat): string
	local out: { string } = {}
	local project = c.project
	if project and project ~= "" then
		local named: string? = nil
		for _, p in sessions.projects:get() do
			if p.id == project then
				named = p.name
			end
		end
		table.insert(out, named or string.match(project, "([^/\\]+)[/\\]*$") or project)
	end
	local device = model.device_name(c.device)
	if device then
		table.insert(out, device)
	end
	return table.concat(out, " · ")
end

export type CardProps = {
	chat: string,
	-- Whose it is, under the title: the agent's name, else where the chat is.
	from: (() -> string)?,
	face: Node?,
	on_open: (chat: string) -> (),
	max_w: number?,
}

-- One chat stopped on the person, as a card of Needs you: its name, which opens it, whose it is beside it, and what it
-- asks, answered in place. A device that is off says so in a word at the end; the whole of it is in its tooltip.
M.Card = ui.component(function(props: CardProps): Node
	local id = props.chat
	local function row(): sessions.Chat?
		return chat_row(id)
	end
	local function title(): string
		local c = row()
		return if c and c.title ~= "" then c.title else ui.t("agents.answer.from_chat"):get()
	end
	local function offline(): boolean
		local c = row()
		return c ~= nil and model.chat_offline(c)
	end
	-- Nothing to answer here: the name is the way, and says so.
	local function opens(): string
		return if M.answerable(id) then ui.t("agents.detail.open_chat"):get() else ui.t("agents.answer.open_to_answer"):get()
	end
	return ui.column {
		class = "needs-ask",
		w_full = true,
		max_w = props.max_w,
		gap = "$space.2",
		px = "$space.3",
		-- Nothing to answer here: one line, 44 high, with the way to the chat at its end.
		py = function(): any
			return if M.answerable(id) then "$space.3" else ui.raw(7, "a one-line card 44 high: the 28 of its button and a border of 1 above and below")
		end,
		rounded = "$radius.xl",
		bg = "$surface.raised",
		border = 1,
		border_color = "$border.subtle",
		role = "group",
		label = function(): string
			local c = row()
			return if c then c.title else ""
		end,
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.2",
			props.face,
			ui.row {
				grow = 1,
				basis = 0,
				min_w = 0,
				gap = "$space.2",
				items = "center",
				ui.row {
					shrink = 1,
					min_w = 0,
					ui.button {
						class = "needs-ask-open",
						w_full = true,
						-- Beside the button of a one-line card: as tall as it.
						h = function(): any
							return if M.answerable(id) then nil else control.H.sm
						end,
						p = 0,
						bg = "#00000000",
						rounded = "$radius.sm",
						cursor = "pointer",
						label = function(): string
							return `{title()}: {opens()}`
						end,
						tooltip = ds.Tooltip { opens },
						on_click = function()
							props.on_open(id)
						end,
						ds.Text { title, style = "body", weight = "$font.weight.medium", truncate = true, literal = true, min_w = 0 },
					},
				},
				ds.Text {
					function(): string
						if props.from then
							return props.from()
						end
						local c = row()
						return if c then where(c) else ""
					end,
					style = "caption",
					tone = "tertiary",
					truncate = true,
					literal = true,
					grow = 1,
					basis = 0,
					min_w = 0,
				},
			},
			-- Off: the answer waits for the device. One word here, the whole of it in the tooltip and to a reader.
			ui.show(offline, function(): Node
				return ui.row {
					class = "needs-ask-offline",
					shrink = 0,
					gap = "$space.1",
					items = "center",
					role = "img",
					label = function(): string
						return M.offline_words(id)
					end,
					tooltip = ds.Tooltip { function(): string
						return M.offline_words(id)
					end },
					ds.Icon { name = "wifi-off", size = 14, color = "$text.tertiary" },
					ds.Text { ui.t("agents.answer.offline_short"), style = "caption", tone = "tertiary" },
				}
			end),
			ui.show(function(): boolean
				return not M.answerable(id)
			end, function(): Node
				return ds.Button {
					ui.t("agents.detail.open_chat"),
					class = "needs-ask-open-chat",
					size = "sm",
					tone = "secondary",
					on_click = function()
						props.on_open(id)
					end,
				}
			end),
		},
		ui.show(function(): boolean
			return M.answerable(id)
		end, function(): Node
			return M.Answer { chat = id, quiet = true }
		end),
	}
end)

return M
