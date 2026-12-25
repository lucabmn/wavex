-- An agent's head: its face, name, role and how it is doing in words, what to do with it (call it, hand it a task, more), and its pages under it (its chat, its tasks, its routines, its profile). It heads the agent's main chat and each of its own pages; the dialogs those actions open are here too, mounted once wherever they are asked for.

local ds = require("@ds")
local Menu = require("@ds/menu")
local toast = require("@ds/toast")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local route = require("@app/screens/shell/route")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local editor = require("@app/screens/agents/editor")
local private = require("@app/screens/agents/private_cloud")

local M = {}

-- Below this width the head's row gives Call only its sign.
local NARROW = 600

local task_open = ui.state("agent_task_open", false)
local task_agent = ui.state("agent_task_agent", "")
local task_title = ui.state("agent_task_title", "")
local task_brief = ui.state("agent_task_brief", "")
local task_busy = ui.state("agent_task_busy", false)
local deleting_open = ui.state("agent_delete_open", false)
local deleting = ui.state("agent_delete_id", "")
local deleting_busy = ui.state("agent_delete_busy", false)
-- The sandbox agent that asks before it is archived: its machine stops with it.
local archiving_open = ui.state("agent_archive_open", false)
local archiving = ui.state("agent_archive_id", "")
-- Archiving an agent's main chat and going on in a new one: asked first, and refused in the engine's words, in the dialog.
local continuing_open = ui.state("agent_continue_open", false)
local continuing = ui.state("agent_continue_id", "")
local continuing_busy = ui.state("agent_continue_busy", false)
local continuing_refused = ui.state("agent_continue_refused", "")

function M.open_chat(id: string)
	for _, chat in sessions.now:get().chats do
		if chat.id == id and private.pending(roster.agent(chat.agent_id)) then
			return
		end
	end
	for parent, children in sessions.now:get().children or {} do
		for _, child in children do
			if child.id == id then
				if private.pending(roster.agent(child.agent_id)) then return end
				route.open_session(parent)
				require("@app/screens/chat/lanes").open(parent, { kind = "side_chat", id = id, title = child.title })
				return
			end
		end
	end
	route.open_session(id)
end

-- Opens the editor on a new agent, from `template` if one is named ("chief": the office's "Create your chief"), and its page once it is saved.
function M.new_agent(template: string?)
	editor.open(nil, function(id: string)
		route.agent(id)
	end, if type(template) == "string" then { template = template } else nil)
end

-- Asks for a new task for the agent `agent`.
function M.hand_over(agent: string, title: string?, brief: string?)
	if private.pending(roster.agent(agent)) then
		return
	end
	ui.batch(function()
		task_agent:set(agent)
		task_title:set(title or "")
		task_brief:set(brief or "")
		task_busy:set(false)
		task_open:set(true)
	end)
end

local function create_task()
	if task_busy:peek() or private.pending(roster.agent(task_agent:peek())) then
		return
	end
	task_busy:set(true)
	local title = string.match(task_title:peek(), "^%s*(.-)%s*$") or ""
	local brief = string.match(task_brief:peek(), "^%s*(.-)%s*$") or ""
	roster.create_task(task_agent:peek(), if title ~= "" then title else nil):after(function(chat: any)
		ui.batch(function()
			task_busy:set(false)
			task_open:set(false)
		end)
		if type(chat) ~= "string" then return end
		if brief == "" then
			M.open_chat(chat)
			return
		end
		-- The task already exists. On a send failure keep the text in
		-- that chat for retry, never create a second task.
		ui.call("chat.send", { session = chat, text = brief }):after(function()
			M.open_chat(chat)
		end, function(err: any)
			require("@app/screens/chat/shared").set_draft_of(chat, "text", brief)
			M.open_chat(chat)
			toast.show { title = ui.t("agents.work.retry"):get(), body = parts.why(err), tone = "danger" }
		end)
	end, function(err: any)
		task_busy:set(false)
		toast.show { title = ui.t("agents.task.failed"):get(), body = parts.why(err), tone = "danger" }
	end)
end

local function delete_agent()
	local id = deleting:peek()
	if id == "" or deleting_busy:peek() or private.locked(id) then
		return
	end
	deleting_busy:set(true)
	roster.delete(id):after(function()
		ui.batch(function()
			deleting_busy:set(false)
			deleting_open:set(false)
		end)
		if route.agent_open:peek() == id then
			route.office()
		end
	end, function(err: any)
		ui.batch(function()
			deleting_busy:set(false)
			deleting_open:set(false)
		end)
		toast.show { title = ui.t("agents.delete.failed"):get(), body = parts.why(err), tone = "danger" }
	end)
end

-- Archives the agent's main chat and opens the new one. A refusal stays in the dialog, in the engine's words.
local function continue_main_chat()
	local id = continuing:peek()
	if id == "" or continuing_busy:peek() or private.pending(roster.agent(id)) then
		return
	end
	ui.batch(function()
		continuing_busy:set(true)
		continuing_refused:set("")
	end)
	roster.archive_and_continue(id):after(function(done: any)
		ui.batch(function()
			continuing_busy:set(false)
			continuing_open:set(false)
		end)
		local main = if type(done) == "table" then done.mainChatId else nil
		if type(main) == "string" and main ~= "" then
			M.open_chat(main)
		end
	end, function(err: any)
		ui.batch(function()
			continuing_busy:set(false)
			continuing_refused:set(parts.why(err))
		end)
	end)
end

local function archive_failed(err: any)
	toast.show { title = ui.t("agents.archive_failed"):get(), body = parts.why(err), tone = "danger" }
end

-- An agent's home computer by name, for a sentence about what happens there.
local function home_of(id: string): string
	local a = roster.agent(id)
	return (if a then model.device_name(a.homeDeviceId) else nil) or ui.t("agents.delete.its_computer"):get()
end

local function in_sandbox(id: string): boolean
	local a = roster.agent(id)
	return a ~= nil and a.place == "sandbox"
end

local function in_cloud(id: string): boolean
	local a = roster.agent(id)
	return a ~= nil and a.place == "cloud"
end

-- Puts the agent away or brings it back; a sandbox's or the cloud's asks first, as its machine stops with it.
function M.set_archived(id: string, to: boolean)
	if private.locked(id) then
		return
	end
	if to and (in_sandbox(id) or in_cloud(id)) then
		ui.batch(function()
			archiving:set(id)
			archiving_open:set(true)
		end)
		return
	end
	roster.set_archived(id, to):after(function() end, archive_failed)
end

function M.ask_delete(id: string)
	ui.batch(function()
		deleting:set(id)
		deleting_busy:set(false)
		deleting_open:set(true)
	end)
end

function M.ask_continue(id: string)
	ui.batch(function()
		continuing:set(id)
		continuing_busy:set(false)
		continuing_refused:set("")
		continuing_open:set(true)
	end)
end

local function dialogs(): Node
	return ui.column {
		editor.Dialog(),
		ds.Dialog {
			open = task_open,
			title = (function(): string
				local a = roster.agent(task_agent:get())
				return ui.t("agents.task.title", { name = if a then a.name else "" }):get()
			end) :: any,
			body = ui.t("agents.work.brief_hint"),
			size = "sm",
			confirm = {
				label = function()
					return if string.match(task_brief:get(), "%S") then ui.t("agents.work.send"):get() else ui.t("agents.task.create"):get()
				end,
				keep_open = true,
				busy = function(): boolean
					return task_busy:get()
				end,
				on_click = create_task,
			},
			ds.TextField {
				value = task_title,
				label = ui.t("agents.task.name"),
				placeholder = function(): string
					return ui.t("agents.task.placeholder"):get()
				end,
				autofocus = true,
				on_key = function(e)
					if e.key ~= "Enter" then return false end
					create_task()
					return true
				end,
				w_full = true,
			},
			ds.TextArea {
				value = task_brief,
				label = ui.t("agents.work.brief"),
				rows = 3,
				max_rows = 6,
				w_full = true,
			},
		},
		ds.Dialog {
			open = deleting_open,
			title = (function(): string
				local a = roster.agent(deleting:get())
				return ui.t("agents.delete.title", { name = if a then a.name else "" }):get()
			end) :: any,
			-- What the home computer's engine does on hearing of it: the sandbox goes with its disk, the folder was never in it.
			body = (function(): string
				local id = deleting:get()
				if in_cloud(id) then
					return ui.t("agents.cloud.delete"):get()
				end
				if in_sandbox(id) then
					return ui.t("agents.delete.body_sandbox", { device = home_of(id) }):get()
				end
				return ui.t("agents.delete.body"):get()
			end) :: any,
			tone = "danger",
			size = "sm",
			confirm = {
				label = ui.t("agents.delete.confirm"),
				disabled = function(): boolean
					return private.locked(deleting:get())
				end,
				keep_open = true,
				busy = function(): boolean
					return deleting_busy:get()
				end,
				on_click = delete_agent,
			},
		},
		ds.Dialog {
			open = archiving_open,
			title = (function(): string
				local a = roster.agent(archiving:get())
				return ui.t("agents.archive.title", { name = if a then a.name else "" }):get()
			end) :: any,
			body = (function(): string
				if in_cloud(archiving:get()) then
					return ui.t("agents.cloud.archive"):get()
				end
				return ui.t("agents.archive.body_sandbox", { device = home_of(archiving:get()) }):get()
			end) :: any,
			size = "sm",
			confirm = {
				label = ui.t("common.archive"),
				disabled = function(): boolean
					return private.locked(archiving:get())
				end,
				on_click = function()
					roster.set_archived(archiving:peek(), true):after(function() end, archive_failed)
				end,
			},
		},
		ds.Dialog {
			open = continuing_open,
			title = (function(): string
				local a = roster.agent(continuing:get())
				return ui.t("agents.continue.title", { name = if a then a.name else "" }):get()
			end) :: any,
			body = (function(): string
				local a = roster.agent(continuing:get())
				return ui.t("agents.continue.body", { name = if a then a.name else "" }):get()
			end) :: any,
			size = "sm",
			confirm = {
				label = ui.t("agents.continue.confirm"),
				keep_open = true,
				busy = function(): boolean
					return continuing_busy:get()
				end,
				on_click = continue_main_chat,
			},
			-- The engine's refusal, word for word: a turn that runs there, or messages that wait.
			ui.show(function(): boolean
				return continuing_refused:get() ~= ""
			end, ds.Text {
				function(): string
					return continuing_refused:get()
				end,
				class = "agent-continue-refused",
				style = "caption",
				tone = "danger",
				wrap = true,
				literal = true,
				selectable = true,
			}),
		},
	}
end

-- The dialogs of an agent (its editor, a new task, archiving, deleting, a new main chat): mounted by whatever wants them (the sidebar, the agents' pages, an agent's chat), and shown by the first of those that is mounted, so none opens twice.
function M.Dialogs(): Node
	return parts.Once("agents.dialogs", dialogs)
end

-- How an agent is doing, in words: what its picture's sign says, and how many of its tasks are open.
function M.says(id: string): string
	local st = model.standing_of(id)
	local words = parts.mood_words(st.mood, st.offline)
	if st.asks > 1 then
		words = ui.t("agents.nav.needs_n", { n = st.asks }):get()
	end
	if st.open > 0 then
		return ui.t("agents.nav.with_open", { words = words, n = st.open }):get()
	end
	return words
end

local function place_words(a: roster.Agent): string
	local where = if private.pending(a) then nil else model.device_name(a.runDeviceId or a.homeDeviceId)
	local place = ui.t(`agents.place.{if a.place == "sandbox" or a.place == "cloud" then a.place else "host"}`):get()
	return if not where then place elseif a.place == "sandbox" or a.place == "cloud" then `{where} · {place}` else where
end
M.place_words = place_words

M.TABS = { "chat", "tasks", "routines", "profile" }

-- The head itself, for the agent `agent` with the page `tab` open.
function M.Head(props: { agent: () -> string?, tab: () -> string }): Node
	local function id(): string
		return props.agent() or ""
	end
	local function agent(): roster.Agent?
		return roster.agent(props.agent())
	end
	local function archived(): boolean
		local a = agent()
		return a ~= nil and a.archived == true
	end
	local function main(): string?
		return route.main_chat_of(props.agent())
	end
	local menu_open = ui.use_state(false)
	local narrow = ui.use_state(false)
	local more = ds.IconButton {
		id = "agent-more",
		icon = "more-horizontal",
		disabled = function(): boolean
			return private.locked(id())
		end,
		label = ui.t("common.more"),
		size = "lg",
		-- As tall as Call and New task beside it: the head's md step, square.
		w = "$control.height",
		h = "$control.height",
		tone = "quiet",
		on_click = function()
			menu_open:set(not menu_open:peek())
		end,
	}
	local menu = ui.menu(Menu.panel {
		open = menu_open,
		anchor = more,
		placement = { side = "bottom", align = "end", offset = 6 },
		w = 240,
		Menu.Group {
			Menu.Row {
				icon = "pen",
				label = ui.t("common.edit"),
				on_click = function()
					menu_open:set(false)
					editor.open(id())
				end,
			},
			-- Its main chat put away, and a new one begun: only an agent of the person's own has one, and one that is put away takes no new chat.
			ui.show(
				function(): boolean
					local a = agent()
					return a ~= nil and a.archived ~= true and a.mainChatId ~= nil and not private.pending(a)
				end,
				Menu.Row {
					icon = "restart",
					label = ui.t("agents.continue.menu"),
					on_click = function()
						menu_open:set(false)
						M.ask_continue(id())
					end,
				}
			),
			ui.show(
				archived,
				Menu.Row {
					icon = "archive-up-minimalistic",
					label = ui.t("agents.detail.unarchive"),
					on_click = function()
						menu_open:set(false)
						M.set_archived(id(), false)
					end,
				},
				Menu.Row {
					icon = "archive-minimalistic",
					label = ui.t("common.archive"),
					on_click = function()
						menu_open:set(false)
						M.set_archived(id(), true)
					end,
				}
			),
		},
		Menu.Rule {},
		Menu.Group {
			Menu.Row {
				icon = "trash-bin-minimalistic",
				label = ui.t("common.delete"),
				danger = true,
				on_click = function()
					menu_open:set(false)
					M.ask_delete(id())
				end,
			},
		},
	})
	-- The pages under the head: choosing one goes there, and Chat to its main chat (which a private cloud still being made, or a put-away agent, hasn't).
	local tab_value = {
		get = function(_): string
			return props.tab()
		end,
		peek = function(_): string
			return props.tab()
		end,
		set = function(_, to: string)
			route.agent(id(), if to == "chat" then nil else to)
		end,
	}
	local function open_tasks(): number
		return model.standing_of(id()).open
	end
	return ui.column {
		id = "agent-head",
		w_full = true,
		shrink = 0,
		px = "$space.6",
		pt = "$space.4",
		gap = "$space.3",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.3",
			on_resize = function(size: any)
				local now = size.w < NARROW
				if narrow:peek() ~= now then
					narrow:set(now)
				end
			end,
			parts.Face { size = 40, agent = agent },
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$wavex.space.hair",
				ui.row {
					items = "center",
					gap = "$space.2",
					min_w = 0,
					ds.Text {
						function(): string
							local a = agent()
							return if a then a.name else ""
						end,
						style = "heading",
						weight = "$font.weight.semibold",
						truncate = true,
						literal = true,
						shrink = 0,
					},
					ui.show(function(): boolean
						local a = agent()
						return a ~= nil and a.role ~= nil and a.role ~= ""
					end, ds.Text {
						function(): string
							local a = agent()
							return if a and a.role then a.role else ""
						end,
						style = "caption", tone = "secondary", truncate = true, literal = true,
					}),
					ui.show(function(): boolean
						local a = agent()
						return a ~= nil and a.chief == true
					end, ds.Badge { ui.t("agents.chief"), size = "md", shape = "pill", icon = "star-bold" }),
					ui.show(archived, ds.Badge { ui.t("agents.detail.archived"), size = "md", shape = "pill" }),
				},
				ui.row {
					items = "center",
					gap = "$space.2",
					min_w = 0,
					ds.StatusIcon {
						kind = function(): ds.StatusKind
							return parts.status(id())
						end,
						size = 14,
					},
					ds.Text {
						function(): string
							local a = agent()
							if not a then
								return ""
							end
							return `{M.says(a.id)} · {place_words(a)}`
						end,
						style = "caption",
						tone = "secondary",
						truncate = true,
						literal = true,
					},
				},
			},
			-- Narrow, Call keeps only its sign, so the name, role and how it is doing keep their words.
			ui.presence(function(): string
				return if narrow:get() then "sign" else "words"
			end, function(shown: string): Node
				return ds.Button {
					id = "agent-call",
					tone = "ghost",
					size = "md",
					icon = shown == "sign",
					label = ui.t("agents.call.label"),
					disabled = function(): boolean
						return main() == nil or archived()
					end,
					on_click = function()
						local voice: any = require("@app/screens/shell/voice")
						if main() then
							voice.call({ agent = id() })
						end
					end,
					ds.Icon { name = "waveform", size = 16 },
					if shown == "sign" then nil else ui.t("agents.call.label") :: any,
				}
			end, { shrink = 0 }),
			ds.Button {
				id = "agent-new-task",
				tone = "secondary",
				size = "md",
				disabled = function(): boolean
					return archived() or private.pending(agent())
				end,
				on_click = function()
					M.hand_over(id())
				end,
				ds.Icon { name = "plus", size = 16 },
				ui.t("agents.detail.new_task") :: any,
			},
			ui.div { menu },
		},
		ds.Tabs {
			value = tab_value :: any,
			size = "sm",
			label = ui.t("agents.detail.tabs"),
			options = {
				{ value = "chat", label = ui.t("agents.nav.tab.chat"), disabled = main() == nil },
				{ value = "tasks", label = ui.t("agents.detail.tasks"), count = open_tasks },
				{ value = "routines", label = ui.t("agents.detail.routines") },
				{ value = "profile", label = ui.t("agents.nav.tab.profile") },
			},
		},
		M.Dialogs(),
	}
end

-- The head over a chat: shown while the chat is an agent's main chat, with its Chat page chosen.
function M.ChatHead(props: { chat: () -> string? }): Node
	local whose = ui.computed(function(): string?
		local chat = props.chat()
		if not chat then
			return nil
		end
		for _, a in roster.agents:get() do
			if a.mainChatId == chat and not a.archived then
				return a.id
			end
		end
		return nil
	end)
	return ui.presence(function(): string
		return whose:get() or ""
	end, function(id: string): Node
		if id == "" then
			return ui.div {}
		end
		return ui.column {
			w_full = true, shrink = 0,
			M.Head {
				agent = function(): string? return id end,
				tab = function(): string return "chat" end,
			},
			require("@app/screens/agents/work").Crew(props.chat),
		}
	end, { w_full = true, shrink = 0 })
end

return M
