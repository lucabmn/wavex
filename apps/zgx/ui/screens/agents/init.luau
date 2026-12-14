-- The agents pages: everyone at work in the office, the board of what was handed to them, what needs the person, and one agent's own page.

local ds = require("@ds")
local Menu = require("@ds/menu")
local toast = require("@ds/toast")
local roster = require("@account/roster")
local sessions = require("@account/sessions")
local route = require("@app/screens/shell/route")
local model = require("@app/screens/agents/model")
local parts = require("@app/screens/agents/parts")
local stage = require("@app/screens/agents/stage")
local voice = require("@app/screens/shell/voice")
local board = require("@app/screens/agents/board")
local inbox = require("@app/screens/agents/inbox")
local needs = require("@app/screens/agents/needs")
local editor = require("@app/screens/agents/editor")
local groups = require("@app/screens/agents/groups")
local routines = require("@app/screens/agents/routines")
local machine = require("@app/screens/agents/machine")
local private = require("@app/screens/agents/private_cloud")
local devices = require("@app/screens/agents/devices")
local team_pages = require("@app/screens/agents/team")

local M = {}

local tab = ui.persist("agents_tab", "stage")
-- What an agent's own page shows under its instructions: its tasks, or its routines.
local detail_tab = ui.state("agent_detail_tab", "tasks")

local task_open = ui.state("agent_task_open", false)
local task_agent = ui.state("agent_task_agent", "")
local task_title = ui.state("agent_task_title", "")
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

local function open_chat(id: string)
	for _, chat in sessions.now:get().chats do
		if chat.id == id and private.pending(roster.agent(chat.agent_id)) then
			return
		end
	end
	route.open_session(id)
end

local function new_agent()
	editor.open(nil, function(id: string)
		route.agent(id)
	end)
end

local function hand_over(agent: string)
	if private.pending(roster.agent(agent)) then
		return
	end
	ui.batch(function()
		task_agent:set(agent)
		task_title:set("")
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
	roster.create_task(task_agent:peek(), if title ~= "" then title else nil):after(function(chat: any)
		ui.batch(function()
			task_busy:set(false)
			task_open:set(false)
		end)
		if type(chat) == "string" then
			open_chat(chat)
		end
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
		route.agents()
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
			open_chat(main)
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

-- The dialogs both pages open: the editor, the groups, a new task, and archiving or deleting an agent.
local function dialogs(): Node
	return ui.column {
		editor.Dialog(),
		groups.Dialog(),
		routines.Dialogs(),
		team_pages.Dialogs(),
		ds.Dialog {
			open = task_open,
			title = (function(): string
				local a = roster.agent(task_agent:get())
				return ui.t("agents.task.title", { name = if a then a.name else "" }):get()
			end) :: any,
			body = ui.t("agents.task.hint"),
			size = "sm",
			confirm = {
				label = ui.t("agents.task.create"),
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
				on_commit = create_task,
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

local function page_kind(): string
	if roster.now:get().state ~= "ready" then
		return if sessions.state:get() == "offline" then "offline" else "loading"
	end
	return if #model.live:get() == 0 then "empty" else "ready"
end

local function waiting_view(kind: string): Node
	if kind == "offline" then
		return ds.Callout {
			tone = "danger",
			title = ui.t("agents.offline_title") :: any,
			body = ui.t("settings.engine.offline") :: any,
		}
	end
	return ui.column {
		w_full = true,
		gap = "$space.3",
		label = ui.t("common.loading"),
		live = "polite",
		ds.SkeletonRow { trail = 28 },
		ds.SkeletonRow { title = 110, line = 180, trail = 28 },
	}
end

function M.Page(): Node
	local function shown_tab(): string
		local t = tab:get()
		return if t == "board" or t == "inbox" or t == "devices" then t else "stage"
	end
	-- One compact head: the page's name, its views, and what makes agents and groups, so the office below has the room.
	return ui.column {
		id = "agents-page",
		w_full = true,
		h_full = true,
		min_h = 0,
		px = "$space.5",
		pt = "$space.3",
		pb = "$space.3",
		gap = "$space.3",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.4",
			ds.Text { ui.t("agents.title"), style = "heading", weight = "$font.weight.semibold", shrink = 0 },
			ui.show(
				function(): boolean
					return page_kind() == "ready"
				end,
				ds.Tabs {
					value = tab,
					look = "pill",
					size = "sm",
					rule = false,
					label = ui.t("agents.tabs.label"),
					options = {
						{ value = "stage", label = ui.t("agents.tabs.stage") },
						{ value = "board", label = ui.t("agents.tabs.board") },
						{
							value = "inbox",
							label = ui.t("agents.tabs.inbox"),
							count = function(): number
								return model.needing:get()
							end,
						},
						{ value = "devices", label = ui.t("agents.tabs.devices") },
					},
				}
			),
			ui.div { grow = 1 },
			ui.show(function(): boolean
				return roster.now:get().state == "ready" and #model.live:get() > 0
			end, ds.Button { ui.t("agents.groups.manage") :: any, tone = "secondary", size = "sm", on_click = groups.open }),
			ui.show(function(): boolean
				return roster.now:get().state == "ready"
			end, ds.Button { ui.t("agents.new") :: any, tone = "primary", size = "sm", on_click = new_agent }),
		},
		ui.presence(page_kind, function(kind: string): Node
			if kind == "empty" then
				return ds.EmptyState {
					icon = "users-group-rounded",
					title = ui.t("agents.empty.title"),
					body = ui.t("agents.empty.body"),
					action = { label = ui.t("agents.empty.action"), on_click = new_agent, icon = "plus" },
					fill = true,
				}
			elseif kind ~= "ready" then
				return waiting_view(kind)
			end
			return ui.column {
				w_full = true,
				h_full = true,
				min_h = 0,
				gap = "$space.4",
				ui.switch(shown_tab, {
					stage = function(): Node
						return needs.Beside {
							office = stage.Stage { on_open = route.agent, on_task = hand_over },
							on_review = function()
								tab:set("inbox")
							end,
							on_open = open_chat,
						}
					end,
					board = board.Board { on_open = open_chat },
					inbox = inbox.Inbox { on_open = open_chat },
					-- Built when it shows: it asks the devices how they are doing while it is open, and only then.
					devices = function(): Node
						return devices.Devices { on_open = route.agent }
					end,
				}),
			}
		end, { w_full = true, grow = 1, min_h = 0 }),
		-- The team's agents, under the person's own: beside the office and the devices, where agents are looked at, and wherever the person has none of their own yet.
		ui.show(function(): boolean
			local t = shown_tab()
			return page_kind() ~= "ready" or t == "stage" or t == "devices"
		end, team_pages.Section()),
		dialogs(),
	}
end

local function place_words(a: roster.Agent): string
	local where = if private.pending(a) then nil else model.device_name(a.runDeviceId or a.homeDeviceId)
	local place = ui.t(`agents.place.{if a.place == "sandbox" or a.place == "cloud" then a.place else "host"}`):get()
	return if where then `{where} · {place}` else place
end

local function found(id: string): Node
	local function agent(): roster.Agent?
		return roster.agent(id)
	end
	local menu_open = ui.use_state(false)
	local more = ds.IconButton {
		icon = "more-horizontal",
		disabled = function(): boolean
			return private.locked(id)
		end,
		label = ui.t("common.more"),
		size = "md",
		tone = "quiet",
		on_click = function()
			menu_open:set(not menu_open:peek())
		end,
	}
	local function archived(): boolean
		local a = agent()
		return a ~= nil and a.archived == true
	end
	local function set_archived(to: boolean)
		menu_open:set(false)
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
	local menu = ui.menu(Menu.panel {
		open = menu_open,
		anchor = more,
		placement = { side = "bottom", align = "end", offset = 4 },
		w = 220,
		Menu.Group {
			Menu.Row {
				icon = "pen",
				label = ui.t("common.edit"),
				on_click = function()
					menu_open:set(false)
					editor.open(id)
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
						ui.batch(function()
							continuing:set(id)
							continuing_busy:set(false)
							continuing_refused:set("")
							continuing_open:set(true)
						end)
					end,
				}
			),
			ui.show(
				archived,
				Menu.Row {
					icon = "archive-up-minimalistic",
					label = ui.t("agents.detail.unarchive"),
					on_click = function()
						set_archived(false)
					end,
				},
				Menu.Row {
					icon = "archive-minimalistic",
					label = ui.t("common.archive"),
					on_click = function()
						set_archived(true)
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
					ui.batch(function()
						deleting:set(id)
						deleting_busy:set(false)
						deleting_open:set(true)
					end)
				end,
			},
		},
	})
	return ui.column {
		w_full = true,
		h_full = true,
		min_h = 0,
		gap = "$space.5",
		ui.row {
			w_full = true,
			items = "center",
			gap = "$space.4",
			ds.IconButton {
				icon = "alt-arrow-left",
				label = ui.t("agents.detail.back"),
				size = "md",
				tone = "quiet",
				on_click = route.agents,
			},
			parts.Face { size = 52, agent = agent },
			ui.column {
				grow = 1,
				min_w = 0,
				gap = "$space.1",
				ui.row {
					items = "center",
					gap = "$space.2",
					ds.Text {
						function(): string
							local a = agent()
							return if a then a.name else ""
						end,
						style = "title",
						truncate = true,
						literal = true,
					},
					ui.show(function(): boolean
						local a = agent()
						return a ~= nil and a.chief == true
					end, ds.Badge { ui.t("agents.chief"), tone = "accent", size = "sm", icon = "star-bold" }),
					ui.show(archived, ds.Badge { ui.t("agents.detail.archived"), size = "sm" }),
				},
				ds.Text {
					function(): string
						local a = agent()
						if not a then
							return ""
						end
						return if a.role and a.role ~= "" then `{a.role} · {place_words(a)}` else place_words(a)
					end,
					style = "caption",
					tone = "tertiary",
					truncate = true,
					literal = true,
				},
			},
			ds.Button {
				ui.t("agents.detail.new_task") :: any,
				tone = "secondary",
				size = "sm",
				disabled = function(): boolean
					return archived() or private.pending(agent())
				end,
				on_click = function()
					hand_over(id)
				end,
			},
			ds.Button {
				id = "agent-call",
				tone = "secondary",
				size = "sm",
				disabled = function(): boolean
					local a = agent()
					return a == nil or a.archived == true or a.mainChatId == nil or private.pending(a)
				end,
				on_click = function()
					if not private.pending(agent()) then
						voice.call({ agent = id })
					end
				end,
				ds.Icon { name = "waveform", size = 16 },
				ui.t("agents.call.label") :: any,
			},
			ds.Button {
				ui.t("agents.detail.open_chat") :: any,
				tone = "primary",
				size = "sm",
				disabled = function(): boolean
					local a = agent()
					return a == nil or a.mainChatId == nil or private.pending(a)
				end,
				on_click = function()
					local a = agent()
					if a and a.mainChatId and not private.pending(a) then
						open_chat(a.mainChatId)
					end
				end,
			},
			ui.div { menu },
		},
		machine.Row { agent = id },
		private.Row { agent = id },
		ui.column {
			w_full = true,
			gap = "$space.2",
			ds.SectionTitle { ui.t("agents.detail.instructions") },
			ds.Surface {
				kind = "sunken",
				w_full = true,
				p = "$space.3",
				max_h = 132,
				overflow = "hidden",
				ds.Text {
					function(): string
						local a = agent()
						local words = if a then a.instructions or "" else ""
						return if words ~= "" then words else ui.t("agents.detail.no_instructions"):get()
					end,
					style = "body",
					tone = "secondary",
					wrap = true,
					literal = true,
					w_full = true,
				},
			},
		},
		ui.column {
			w_full = true,
			grow = 1,
			min_h = 0,
			gap = "$space.3",
			ds.Tabs {
				value = detail_tab,
				label = ui.t("agents.detail.tabs"),
				options = {
					{ value = "tasks", label = ui.t("agents.detail.tasks") },
					{ value = "routines", label = ui.t("agents.detail.routines") },
				},
			},
			ui.switch(function(): string
				return if detail_tab:get() == "routines" then "routines" else "tasks"
			end, {
				tasks = function(): Node
					return board.Board {
						agent = function(): string?
							return id
						end,
						on_open = open_chat,
					}
				end,
				routines = function(): Node
					return routines.Section { agent = id, disabled = function(): boolean
						return archived() or private.pending(agent())
					end }
				end,
			}),
		},
	}
end

-- One agent's own page.
function M.Detail(props: { id: string }): Node
	local id = props.id
	return ui.column {
		id = "agent-page",
		w_full = true,
		h_full = true,
		min_h = 0,
		px = "$space.6",
		pt = "$space.4",
		ui.presence(function(): string
			if roster.agent(id) then
				return "found"
			end
			return if roster.now:get().state == "ready" then "missing" elseif sessions.state:get() == "offline" then "offline" else "loading"
		end, function(kind: string): Node
			if kind == "found" then
				return found(id)
			elseif kind == "missing" then
				return ds.EmptyState {
					icon = "users-group-rounded",
					title = ui.t("agents.detail.missing_title"),
					body = ui.t("agents.detail.missing_body"),
					action = { label = ui.t("agents.detail.back"), on_click = route.agents },
					fill = true,
				}
			end
			return waiting_view(kind)
		end, { w_full = true, grow = 1, min_h = 0 }),
		dialogs(),
	}
end

-- The page of one of the team's agents.
function M.TeamDetail(props: { id: string }): Node
	return ui.column {
		id = "team-agent-page",
		w_full = true,
		h_full = true,
		min_h = 0,
		px = "$space.6",
		pt = "$space.4",
		team_pages.Detail { id = props.id, waiting = waiting_view },
		dialogs(),
	}
end

return M
