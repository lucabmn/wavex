--!strict
-- What the person can do about one of a chat's subagents from the chat that started it. The dock's Subagents tray lists them by state (asking, running, then finished with the failed first, see lanes.tasks); a row unfolds into this: its latest words or its final result, a follow-up to it, and the moves the host takes for it (open it, try it again, copy what it said). Stopping stays on the row itself, where the tray already offers it.
-- Two kinds stand in that list. A child chat (`chat:<id>`) is a chat of its own: it takes messages (chat.send) and says its last line; the row's own Stop interrupts it (chat.interrupt). A harness's own subagent (its tool's ref) lives inside the parent's turn: it can be opened and its tool's output is its result, but nothing is sent to it and only the parent's turn stops it (StopBackgroundTask knows background processes, not subagents).

local ds = require("@ds")
local locale = require("@ds/locale")
local sessions = require("@account/sessions")
local store = require("@app/screens/chat/store")
local lanes = require("@app/screens/chat/lanes")

local M = {}

export type Kind = "child" | "native" | "task"
export type Item = {
	id: string,
	kind: Kind,
	target: string,
	name: string,
	state: string,
	active: boolean,
	words: string?,
	words_are: ("result" | "latest" | "stopped")?,
	can_open: boolean,
	can_message: boolean,
	can_stop: boolean,
	can_retry: boolean,
	nested: number,
	nested_running: number,
}
export type Promise = { after: (self: any, done: (any) -> (), failed: ((any) -> ())?) -> () }
export type Source = {
	item: (id: string, row: any) -> Item?,
	open: (id: string) -> (),
	send: (item: Item, text: string) -> Promise,
	retry: (item: Item) -> Promise,
	copy: ((text: string) -> ())?,
}

local CHILD = "chat:"
-- How much of a result shows unfolded: past this it is the chat's to show (open it) or the clipboard's (copy it).
local WORDS_MAX = 600

local function running(status: string?): boolean
	return status == "working" or status == "waiting" or status == "input"
end

function M.clip(text: string, max: number?): string
	local limit = max or WORDS_MAX
	local s = string.match(text, "^%s*(.-)%s*$") or ""
	if #s <= limit then
		return s
	end
	-- Cut on a whole UTF-8 character, never inside one.
	local cut = limit
	while cut > 0 do
		local b = string.byte(s, cut + 1)
		if b == nil or b < 0x80 or b >= 0xC0 then
			break
		end
		cut -= 1
	end
	return (string.match(string.sub(s, 1, cut), "^(.-)%s*$") or "") .. "…"
end

-- The output of the tool that ran the harness subagent `ref`, wherever in the transcript it sits.
function M.output_of(messages: { any }, ref: string): string?
	local found: string? = nil
	local function walk(tools: { any }?)
		for _, t in tools or {} do
			local sub = t.subagent
			if sub and sub.ref == ref and type(t.output) == "string" and t.output ~= "" then
				found = t.output
			end
		end
	end
	local function blocks(list: { any }?)
		for _, b in list or {} do
			walk(b.tools)
			blocks(b.blocks)
		end
	end
	for _, m in messages do
		walk(m.tools)
		blocks(m.blocks)
	end
	return found
end

-- One row of the tray as what can be done with it. `children` are the parent's child chats, `of` gives a child chat's own children, `subagents` the harness subagents the open transcript names, `messages` that transcript, `row` the tray's own row.
function M.describe(id: string, ctx: { children: { any }, of: ((id: string) -> { any })?, subagents: { any }, messages: { any }, row: any? }): Item?
	local row = ctx.row or {}
	if string.sub(id, 1, #CHILD) == CHILD then
		local target = string.sub(id, #CHILD + 1)
		for _, c in ctx.children do
			if c.id == target then
				local st = c.status
				local active = running(st)
				local state = if active then (row.state or st) elseif st == "failed" then "failed" else "done"
				local words = if type(c.preview) == "string" and c.preview ~= "" then c.preview else nil
				local nested, nested_running = 0, 0
				for _, k in (if ctx.of then ctx.of(target) else {}) do
					if k.child_kind ~= nil then
						nested += 1
						if running(k.status) then
							nested_running += 1
						end
					end
				end
				return {
					id = id,
					kind = "child",
					target = target,
					name = c.title or row.name or "",
					state = state,
					active = active,
					words = words,
					words_are = if words == nil then nil elseif active then "latest" elseif state == "failed" then "stopped" else "result",
					can_open = true,
					can_message = true,
					can_stop = active,
					can_retry = state == "failed",
					nested = nested,
					nested_running = nested_running,
				}
			end
		end
		return nil
	end
	for _, s in ctx.subagents do
		if s.ref == id then
			local ended = s.status == "done" or s.status == "failed"
			local state = if s.status == "failed" then "failed" elseif ended then "done" else (row.state or "working")
			local out = M.output_of(ctx.messages, id)
			return {
				id = id,
				kind = "native",
				target = id,
				name = s.title or row.name or "",
				state = state,
				active = not ended,
				words = out,
				words_are = if out == nil then nil elseif not ended then "latest" elseif state == "failed" then "stopped" else "result",
				can_open = true,
				can_message = false,
				can_stop = false,
				can_retry = false,
				nested = 0,
				nested_running = 0,
			}
		end
	end
	if row.id == id then
		-- A background task the session itself reports: its row stops it, and that is all the host does for it.
		local ended = row.ended ~= nil
		return {
			id = id,
			kind = "task",
			target = id,
			name = row.name or "",
			state = if row.failed then "failed" elseif ended then "done" else (row.state or "working"),
			active = not ended,
			words = row.detail,
			words_are = if row.detail then (if ended then "result" else "latest") else nil,
			can_open = false,
			can_message = false,
			can_stop = not ended and row.stops == true,
			can_retry = false,
			nested = 0,
			nested_running = 0,
		}
	end
	return nil
end

-- The host's own: what `session`'s tray rows are and what the moves do.
function M.live(session: () -> string?): Source
	return {
		item = function(id: string, row: any): Item?
			local s = session()
			local shown = store.session:get()
			local here = s ~= nil and shown ~= nil and shown.id == s
			return M.describe(id, {
				children = sessions.children(s),
				of = sessions.children,
				subagents = if here then lanes.subagents() else {},
				messages = if here and string.sub(id, 1, #CHILD) ~= CHILD then store.messages:get() else {},
				row = if row then row:get() else nil,
			})
		end,
		open = function(id: string)
			local s = session()
			if s then
				lanes.open_task(s, id)
			end
		end,
		send = function(item: Item, text: string): Promise
			return store.send { session = item.target, text = text }
		end,
		retry = function(item: Item): Promise
			return store.send { session = item.target, text = locale.s("chat.subagents.retry_prompt") }
		end,
		copy = function(text: string)
			ui.clipboard.write(text)
		end,
	}
end

local function say_failed(key: string)
	return function(_err: any)
		ds.toast.show { title = locale.s(key), tone = "danger" }
	end
end

-- One move, as a small pill: `text` on it, `named` what a screen reader hears (it names the subagent, so two unfolded rows don't share it).
local function action(text: string, named: () -> string, icon: string, tone: string, on_click: () -> (), busy: (() -> boolean)?): Node
	return ds.Button {
		ui.row { items = "center", gap = "$space.1", ds.Icon { name = icon :: any, size = 12 }, ui.text { text, literal = true } },
		size = "xs",
		shape = "pill",
		tone = tone :: any,
		label = named,
		text_size = "$font.size.xs",
		busy = busy,
		disabled = busy,
		on_click = on_click,
	}
end

-- What a tray row shows unfolded: `id` is the row's, `row` the tray's live copy of it.
function M.Detail(props: { id: string, row: any, source: Source }): Node
	local source = props.source
	local id = props.id
	local item = ui.computed(function(): Item?
		return source.item(id, props.row)
	end)
	local first = item:peek()
	local draft = ui.use_state("")
	local sending = ui.use_state(false)
	local retrying = ui.use_state(false)
	local function name(): string
		local it = item:get()
		return if it then it.name else ""
	end
	local function words(): string
		local it = item:get()
		return if it and it.words then M.clip(it.words) else ""
	end
	local function send()
		local it = item:peek()
		local text = string.match(draft:peek(), "^%s*(.-)%s*$") or ""
		if not it or not it.can_message or text == "" or sending:peek() then
			return
		end
		sending:set(true)
		source.send(it, text):after(function()
			ui.batch(function()
				sending:set(false)
				draft:set("")
			end)
		end, function(err: any)
			sending:set(false)
			say_failed("chat.subagents.send_failed")(err)
		end)
	end
	local function named(key: string): () -> string
		return function(): string
			return locale.s(key, { name = name() })
		end
	end
	local function retry()
		local it = item:peek()
		if not it or not it.can_retry or retrying:peek() then
			return
		end
		retrying:set(true)
		source.retry(it):after(function()
			retrying:set(false)
		end, function(err: any)
			retrying:set(false)
			say_failed("chat.subagents.retry_failed")(err)
		end)
	end
	local function has(field: string): () -> boolean
		return function(): boolean
			local it: any = item:get()
			return it ~= nil and it[field] == true
		end
	end
	local function says(): boolean
		local it = item:get()
		return it ~= nil and it.words ~= nil
	end
	local function nests(): boolean
		local it = item:get()
		return it ~= nil and it.nested > 0
	end
	return ui.column {
		hook = false,
		id = `subagent-detail-{id}`,
		role = "group",
		label = function(): string
			return locale.s("chat.subagents.details", { name = name() })
		end,
		w_full = true,
		pl = ui.raw(34, "under the row's words: its inset, the glyph and the gap"),
		pr = "$space.2",
		pb = "$space.2",
		gap = "$space.2",
		ui.show(function(): boolean
			return item:get() == nil
		end, function(): Node
			return ds.Text { ui.t("chat.subagents.gone"), style = "caption", tone = "tertiary" }
		end),
		ui.show(says, function(): Node
			return ui.column {
				w_full = true,
				gap = "$wavex.space.hair",
				ds.Text {
					function(): string
						local it = item:get()
						local are = if it then it.words_are else nil
						return locale.s(if are == "result" then "chat.subagents.result" elseif are == "stopped" then "chat.subagents.stopped" else "chat.subagents.latest")
					end,
					style = "label",
					tone = "tertiary",
					literal = true,
				},
				ds.Text { words, style = "caption", wrap = true, truncate = true, lines = 6, literal = true },
			}
		end),
		ui.show(nests, function(): Node
			return ds.Text {
				function(): string
					local it = item:get()
					if not it then
						return ""
					end
					if it.nested_running > 0 then
						return locale.s("chat.subagents.nested_running", { n = it.nested, running = it.nested_running })
					end
					return locale.s("chat.subagents.nested", { n = it.nested })
				end,
				style = "caption",
				tone = "tertiary",
				literal = true,
			}
		end),
		if first == nil or first.can_message
			then ui.show(has("can_message"), function(): Node
				return ui.row {
					w_full = true,
					items = "center",
					gap = "$space.1",
					ds.TextField {
						value = draft,
						placeholder = function(): string
							return locale.s("chat.subagents.message_named", { name = name() })
						end,
						size = "sm",
						grow = 1,
						disabled = function(): boolean
							return sending:get()
						end,
						on_commit = function()
							send()
						end,
					},
					ds.IconButton {
						icon = "arrow-up",
						label = function(): string
							return locale.s("chat.subagents.send_named", { name = name() })
						end,
						size = "sm",
						tone = "quiet",
						on_click = send,
					},
				}
			end)
			else nil,
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.1",
			wrap = true,
			ui.show(has("can_retry"), function(): Node
				return action(locale.s("chat.subagents.retry"), named("chat.subagents.retry_named"), "restart", "secondary", retry, function(): boolean
					return retrying:get()
				end)
			end),
			ui.show(has("can_open"), function(): Node
				return action(locale.s("chat.subagents.open"), named("chat.subagents.open_named"), "side-chat", "ghost", function()
					source.open(id)
				end)
			end),
			ui.show(function(): boolean
				return says() and source.copy ~= nil
			end, function(): Node
				return action(locale.s("chat.subagents.copy"), named("chat.subagents.copy_named"), "copy", "ghost", function()
					local it = item:peek()
					if it and it.words and source.copy then
						source.copy(it.words)
						ds.toast.show { title = locale.s("chat.subagents.copied"), tone = "success" }
					end
				end)
			end),
		},
	}
end

return M
