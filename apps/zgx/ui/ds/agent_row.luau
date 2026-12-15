-- The agents in the sidebar: a row for each, as a messenger lists the people one writes to (its round picture with how it is doing at the corner, its name and role, when it was last at work, and what it is on or said last), the chats it has open under it when it is unfolded, and the section that holds them all. Its words come from its caller.

local AgentCard = require("@self/agent_card")
local Badge = require("@self/badge")
local ContextMenu = require("@self/context_menu")
local FadeText = require("@self/fade_text")
local Icon = require("@self/icon")
local IconButton = require("@self/icon_button").IconButton
local SessionRow = require("@self/session_row")
local Status = require("@self/status")
local Surface = require("@self/surface")

local M = {}

export type Task = { id: string, title: string, status: Status.Kind?, time: number? }
export type Agent = {
	id: string,
	name: string,
	role: string?,
	hue: string?,
	emoji: string?,
	image: string?,
	chief: boolean?,
	status: Status.Kind,
	-- When it was last at work, in seconds as `os.time` counts them.
	time: number?,
	-- What it is on, or the last it said: one line.
	line: string?,
	-- The last it said, or how it is: its line while its tasks show under it, which already say what it is on.
	said: string?,
	-- How many of its things wait for the person.
	needs: number?,
	-- Its chats open beside its main one, newest first.
	tasks: { Task }?,
}
export type Group = { key: string, title: string?, agents: { Agent } }

-- A row's height, whatever its status: nothing jumps when it changes.
M.H = 52
M.H_COMPACT = 44
M.TASK_H = 30
M.FACE, M.FACE_COMPACT = 32, 28

export type RowProps = {
	agent: () -> Agent,
	selected: (() -> boolean)?,
	compact: (() -> boolean)?,
	open: (() -> boolean)?,
	on_click: () -> (),
	on_toggle: (() -> ())?,
	-- The surface it stands on, for the ring round the sign at its picture.
	ring: string?,
	-- What a reader hears after its name: how it is doing, in words.
	says: ((a: Agent) -> string)?,
	w: any?,
}

local function ago(t: number?): string
	if not t or t <= 0 then
		return ""
	end
	return Status.ago(Status.since(t))
end

-- The role is secondary text alongside the name.
local function role_label(text: () -> string): Node
	return ui.show(
		function(): boolean
			return text() ~= ""
		end,
		ui.div {
			class = "agent-role",
			shrink = 1,
			min_w = 0,
			ui.text { text, literal = true, text_size = "$font.size.xs", color = "$text.tertiary", truncate = true, min_w = 0, max_w = 112 },
		}
	)
end

function M.Row(props: RowProps): Node
	local function a(): Agent
		return props.agent()
	end
	local function compact(): boolean
		return props.compact ~= nil and props.compact()
	end
	local hovered = ui.use_state(false)
	local function has_tasks(): boolean
		local t = a().tasks
		return props.on_toggle ~= nil and t ~= nil and #t > 0
	end
	local function unfolded(): boolean
		return props.open ~= nil and props.open()
	end
	local function needs(): number
		return a().needs or 0
	end
	local function status(): Status.Kind
		return a().status
	end
	local fold = IconButton {
		icon = function(): any
			return if unfolded() then "alt-arrow-down" else "alt-arrow-right"
		end,
		label = function(): string
			return a().name
		end,
		size = "sm",
		tone = "quiet",
		on_click = function()
			if props.on_toggle then
				props.on_toggle()
			end
		end,
	}
	-- At the end of its first line: its fold while the pointer is over it (or it is open), else when it was last at work.
	local function trail(): Node
		return ui.row {
			shrink = 0,
			items = "center",
			ui.show(function(): boolean
				return has_tasks() and (hovered:get() or unfolded())
			end, ui.div { shrink = 0, fold }, SessionRow.hint(function(): string
				return ago(a().time)
			end)),
		}
	end
	local function name(): Node
		return ui.row {
			grow = 1,
			min_w = 0,
			gap = "$space.2",
			items = "center",
			FadeText {
				function(): string
					return a().name
				end,
				shrink = 0,
				max_w = "70%",
				text_size = "$font.size.md",
				weight = "$font.weight.medium",
				color = "$text.primary",
			},
			role_label(function(): string
				return a().role or ""
			end),
			-- The chief's star after its role, so every name starts at one line.
			ui.show(function(): boolean
				return a().chief == true
			end, ui.div { class = "agent-chief", color = "$text.tertiary", shrink = 0, aria_hidden = true, Icon { name = "star-bold", size = 11 } }),
			ui.div { grow = 1 },
		}
	end
	local function count(): Node
		return ui.show(function(): boolean
			return needs() > 0
		end, ui.div { shrink = 0, Badge.Count { n = needs, tone = "warning", solid = true } })
	end
	local function face(size: number): Node
		return AgentCard.Face {
			size = size,
			ring = props.ring,
			name = function(): string
				return a().name
			end,
			seed = function(): string?
				return a().id
			end,
			hue = function(): string?
				return a().hue
			end,
			emoji = function(): string?
				return a().emoji
			end,
			image = function(): string?
				return a().image
			end,
			status = status,
		}
	end
	-- Two lines however dense the sidebar is: its name over what it is on. Dense, the picture is smaller and the lines sit closer.
	local function laid(size: number, dense: boolean): Node
		return ui.row {
			w_full = true,
			h_full = true,
			px = "$space.2",
			gap = if dense then "$space.2" else "$space.3",
			items = "center",
			face(size),
			ui.column {
				grow = 1,
				min_w = 0,
				gap = if dense then 0 else "$wavex.space.hair",
				ui.row { w_full = true, h = ui.raw(20, "the name's line"), items = "center", gap = "$space.2", name(), trail() },
				ui.row {
					w_full = true,
					h = ui.raw(18, "the line under the name"),
					items = "center",
					gap = "$space.2",
					FadeText {
						function(): string
							local said = a().said
							return if unfolded() and said and said ~= "" then said else a().line or ""
						end,
						grow = 1,
						text_size = "$font.size.sm",
						color = "$text.tertiary",
					},
					count(),
				},
			},
		}
	end
	local full = laid(M.FACE, false)
	local small = laid(M.FACE_COMPACT, true)
	local surface: { [any]: any } = {
		id = `agent-row-{props.agent().id}`,
		class = "agent-row",
		depth = "flat",
		interactive = true,
		selected = function(): boolean
			return props.selected ~= nil and props.selected()
		end,
		on_click = props.on_click,
		on_hover = function(inside: boolean)
			hovered:set(inside)
		end,
		role = "button",
		focusable = true,
		on_key = function(e: KeyEvent): boolean?
			if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
				props.on_click()
				return true
			elseif e.key == "ArrowRight" and has_tasks() and not unfolded() and props.on_toggle then
				props.on_toggle()
				return true
			elseif e.key == "ArrowLeft" and unfolded() and props.on_toggle then
				props.on_toggle()
				return true
			end
			return nil
		end,
		label = function(): string
			local says = if props.says then props.says(a()) else Status.KINDS[status()].long
			local role = a().role
			local who = if role and role ~= "" then `{a().name}, {role}` else a().name
			return if says ~= "" then `{who}, {says}` else who
		end,
		w = props.w or "100%",
		h = function(): number
			return if compact() then M.H_COMPACT else M.H
		end,
		shrink = 0,
		border = 0,
		overflow = "hidden",
		ui.switch(function(): string
			return if compact() then "small" else "full"
		end, { full = full, small = small }),
	}
	return Surface(surface :: any)
end

-- A chat the agent has open, under its row as a project's chats are under it.
function M.TaskRow(props: { task: () -> Task, selected: (() -> boolean)?, on_click: () -> (), indent: number?, w: any? }): Node
	local function t(): Task
		return props.task()
	end
	return Surface {
		class = "agent-task-row",
		depth = "flat",
		interactive = true,
		selected = function(): boolean
			return props.selected ~= nil and props.selected()
		end,
		on_click = props.on_click,
		role = "button",
		focusable = true,
		on_key = function(e: KeyEvent): boolean?
			if (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
				props.on_click()
				return true
			end
			return nil
		end,
		label = function(): string
			return t().title
		end,
		w = props.w or "100%",
		h = M.TASK_H,
		shrink = 0,
		border = 0,
		ui.row {
			w_full = true,
			h_full = true,
			pl = ui.raw(props.indent or (8 + M.FACE + 12 - 18), "under the name, its status where the picture's edge is"),
			pr = "$space.2",
			gap = "$space.2",
			items = "center",
			ui.row {
				w = 14,
				shrink = 0,
				justify = "center",
				ui.presence(function(): string
					return t().status or "idle"
				end, function(kind: string): Node
					if kind == "idle" then
						return ui.div { w = 6, h = 6, rounded = "$radius.full", bg = "$border.strong" }
					end
					return Status.StatusIcon { kind = kind :: Status.Kind, size = 14 }
				end),
			},
			FadeText {
				function(): string
					return t().title
				end,
				grow = 1,
				text_size = "$font.size.sm",
				color = "$text.secondary",
			},
			SessionRow.hint(function(): string
				return ago(t().time)
			end),
		},
	}
end

export type ListProps = {
	groups: () -> { Group },
	-- The section's words: its title, the new agent's button, and the quiet invitation while there are none.
	words: { title: () -> string, new: () -> string, empty: () -> string, create: () -> string, says: ((a: Agent) -> string)? },
	-- The agent open now, and the chat open now (for the tasks under a row).
	selected: () -> string?,
	chat: (() -> string?)?,
	compact: (() -> boolean)?,
	expanded: State<{ [string]: boolean }>,
	-- What is folded: the whole section under `M.ALL`, a group under its key. Without it nothing folds.
	folded: State<{ [string]: boolean }>?,
	on_open: (id: string) -> (),
	on_task: (chat: string) -> (),
	on_new: (() -> ())?,
	menu: ((id: string) -> { any }?)?,
	ring: string?,
	loading: (() -> boolean)?,
	-- A second list of agents (the team's) names its own parts: the section, its heading, its rows' list, its "+".
	ids: { root: string, head: string, list: string?, empty: string?, new: string? }?,
	-- The key the whole section folds under in `folded` (`M.ALL` without one).
	all: string?,
	-- How the section stands, said after its title in the heading's line (as "Showing the last saved state").
	note: (() -> string?)?,
	-- What the heading holds at its end in place of the "+" `on_new` makes.
	trail: Node?,
	-- What shows in place of the rows while there are none and it isn't loading, in place of the invitation `words.empty` makes.
	message: (() -> { title: string?, body: string? }?)?,
	-- The section itself stays open (its title only heads it); its groups still fold.
	fixed: boolean?,
}

local function count_of(groups: { Group }): number
	local n = 0
	for _, g in groups do
		n += #g.agents
	end
	return n
end

-- The gaps it keeps: between rows as the sidebar's lists do, between groups a little more.
M.EMPTY_H = 48
local function row_gap(): number
	return (ui.theme.get("wavex.list.gap") :: number?) or 2
end
local function group_gap(): number
	return (ui.theme.get("space.1") :: number?) or 4
end

-- The key the whole section folds under in `folded`; a group folds under its own key.
M.ALL = "*"

-- A title that folds what is under it: a click or Enter on it folds or unfolds, its arrow shows while the pointer is over it, and folded it says how many it holds. `trail` stays at its end.
function M.Heading(props: { id: string?, title: () -> string, open: () -> boolean, on_toggle: (() -> ())?, count: (() -> number)?, trail: Node?, note: (() -> string?)? }): Node
	local over = ui.use_state(false)
	-- Without `on_toggle` it only heads what is under it: no button, no arrow.
	local folds = props.on_toggle ~= nil
	local function arrow(name: string): Node
		return ui.div { shrink = 0, color = "$text.tertiary", aria_hidden = true, Icon { name = name, size = 12 } }
	end
	return ui.row {
		id = props.id,
		class = "agent-heading",
		w_full = true,
		h = SessionRow.TITLE,
		shrink = 0,
		pr = if props.trail then "$space.1" else nil,
		items = "center",
		on_hover = function(inside: boolean)
			over:set(inside)
		end,
		ui.row {
			role = if folds then "button" else nil,
			focusable = folds,
			label = props.title,
			expanded = if folds then props.open else nil,
			grow = 1,
			min_w = 0,
			h_full = true,
			pl = "$space.2",
			pr = "$space.2",
			gap = "$space.1",
			items = "center",
			cursor = if folds then "pointer" else nil,
			color = "$text.tertiary",
			hover = if folds then { color = "$text.secondary" } else nil,
			on_click = props.on_toggle,
			on_key = function(e: KeyEvent): boolean?
				if folds and (e.key == "Enter" or e.key == " " or e.key == "Space") and not (e.cmd or e.ctrl or e.alt) then
					(props.on_toggle :: () -> ())()
					return true
				end
				return nil
			end,
			FadeText {
				props.title,
				shrink = 1,
				min_w = 0,
				text_size = "$font.size.xs",
				weight = "$font.weight.medium",
			},
			ui.show(function(): boolean
				return folds and over:get()
			end, function(): Node
				return ui.show(props.open, arrow("alt-arrow-down"), arrow("alt-arrow-right"))
			end),
			if props.note
				then ui.show(function(): boolean
					local n = (props.note :: () -> string?)()
					return n ~= nil and n ~= ""
				end, function(): Node
					return ui.row {
						class = "agent-heading-note",
						shrink = 1,
						min_w = 0,
						gap = "$space.1",
						items = "center",
						color = "$text.tertiary",
						ui.div { shrink = 0, aria_hidden = true, Icon { name = "clock-circle", size = 11 } },
						FadeText {
							function(): string
								return (props.note :: () -> string?)() or ""
							end,
							shrink = 1,
							min_w = 0,
							text_size = "$font.size.xs",
						},
					}
				end)
				else nil,
			ui.div { grow = 1 },
			if props.count
				then ui.show(function(): boolean
					return not props.open() and (props.count :: () -> number)() > 0
				end, function(): Node
					return SessionRow.hint(function(): string
						return tostring((props.count :: () -> number)())
					end)
				end)
				else nil,
		},
		props.trail,
	}
end

-- How tall the section stands, worked out rather than measured: every part of it has a fixed height, so a list that lays it out in advance (the sidebar's) knows it before it is built. `all` false: the section itself doesn't fold (`fixed`).
function M.height(groups: { Group }, compact: boolean, expanded: { [string]: boolean }, loading: boolean?, folded: { [string]: boolean }?, all: (string | false)?): number
	local h = SessionRow.TITLE
	local shut = folded or {}
	local n = count_of(groups)
	if n == 0 then
		return if loading then h else h + M.EMPTY_H
	end
	if all ~= false and shut[all or M.ALL] then
		return h
	end
	local row_h = if compact then M.H_COMPACT else M.H
	local gap = row_gap()
	for i, g in groups do
		if i > 1 then
			h += group_gap()
		end
		local titled = g.title ~= nil and g.title ~= ""
		if titled then
			h += SessionRow.TITLE
		end
		for j, a in if titled and shut[g.key] then {} else g.agents do
			if j > 1 then
				h += gap
			end
			h += row_h
			local tasks = a.tasks or {}
			if expanded[a.id] and #tasks > 0 then
				h += #tasks * M.TASK_H + #tasks * gap
			end
		end
	end
	return h
end

-- Where the row of agent `id` stands in the section, from its top, and how tall it is; nothing while it isn't shown (folded away, or not in it). Worked out as `height` is.
function M.place_of(groups: { Group }, compact: boolean, expanded: { [string]: boolean }, folded: { [string]: boolean }?, all: (string | false)?, id: string): (number?, number)
	local shut = folded or {}
	local row_h = if compact then M.H_COMPACT else M.H
	if count_of(groups) == 0 or (all ~= false and shut[all or M.ALL]) then
		return nil, row_h
	end
	local y = SessionRow.TITLE
	local gap = row_gap()
	for i, g in groups do
		if i > 1 then
			y += group_gap()
		end
		local titled = g.title ~= nil and g.title ~= ""
		if titled then
			y += SessionRow.TITLE
		end
		for j, a in if titled and shut[g.key] then {} else g.agents do
			if j > 1 then
				y += gap
			end
			if a.id == id then
				return y, row_h
			end
			y += row_h
			local tasks = a.tasks or {}
			if expanded[a.id] and #tasks > 0 then
				y += #tasks * M.TASK_H + #tasks * gap
			end
		end
	end
	return nil, row_h
end

-- The section the sidebar shows over its projects: a row per agent, the chief first, then each group, the team's under their own title; an invitation while there are none.
function M.List(props: ListProps): Node
	local groups = ui.computed(props.groups)
	local ids = props.ids or { root = "sidebar-agents", head = "sidebar-agents-head", empty = "sidebar-agents-empty", new = "sidebar-new-agent" }
	local ALL = props.all or M.ALL
	local fixed = props.fixed == true
	local function none(): boolean
		return count_of(groups:get()) == 0 and not (props.loading and props.loading())
	end
	local function open(id: string): boolean
		return props.expanded:get()[id] == true
	end
	local function toggle(id: string)
		local next = table.clone(props.expanded:peek())
		next[id] = if next[id] then nil else true
		props.expanded:set(next)
	end
	local folded = props.folded
	local function shut(key: string): boolean
		if fixed and key == ALL then
			return false
		end
		return folded ~= nil and folded:get()[key] == true
	end
	local function fold(key: string)
		if folded then
			local next = table.clone(folded:peek())
			next[key] = if next[key] then nil else true
			folded:set(next)
		end
	end
	local function row(_: Agent, _i: number, now: State<Agent>): Node
		local id = now:peek().id
		local tasks = ui.computed(function(): { Task }
			return now:get().tasks or {}
		end)
		local the_row = M.Row {
				agent = function(): Agent
					return now:get()
				end,
				selected = function(): boolean
					return props.selected() == id
				end,
				compact = props.compact,
				open = function(): boolean
					return open(id)
				end,
				on_click = function()
					props.on_open(id)
				end,
				on_toggle = function()
					toggle(id)
				end,
				ring = props.ring,
				says = props.words.says,
			}
		if props.menu then
			local menu = props.menu
			the_row = ContextMenu {
				w_full = true,
				items = function(): { any }?
					return menu(id)
				end,
				the_row,
			}
		end
		return ui.column {
			w_full = true,
			shrink = 0,
			the_row,
			ui.show(
				function(): boolean
					return open(id) and #tasks:get() > 0
				end,
				ui.each(tasks :: any, function(_: Task, _j: number, task: State<Task>): Node
					return M.TaskRow {
						task = function(): Task
							return task:get()
						end,
						selected = function(): boolean
							return props.chat ~= nil and props.chat() == task:get().id
						end,
						on_click = function()
							props.on_task(task:peek().id)
						end,
					}
				end, {
					key = function(t: Task): string
						return t.id
					end,
					w_full = true,
					pt = "$wavex.list.gap",
					gap = "$wavex.list.gap",
				})
			),
		}
	end
	local new = if props.on_new
		then IconButton {
			id = ids.new,
			icon = "plus",
			label = props.words.new,
			tooltip = props.words.new(),
			size = "md",
			tone = "quiet",
			on_click = props.on_new,
		}
		else nil
	local trail = props.trail or new
	local head = if folded
		then M.Heading {
			id = ids.head,
			title = props.words.title,
			open = function(): boolean
				return not shut(ALL)
			end,
			on_toggle = if fixed
				then nil
				else function()
					fold(ALL)
				end,
			count = if fixed
				then nil
				else function(): number
					return count_of(groups:get())
				end,
			trail = trail,
			note = props.note,
		}
		else SessionRow.Section {
			id = ids.head,
			title = props.words.title :: any,
			trail = trail,
			trail_shown = function(): boolean
				return true
			end,
		}
	return ui.column {
		id = ids.root,
		w_full = true,
		shrink = 0,
		head,
		if props.message
			then ui.show(none, function(): Node
				local said = props.message :: () -> { title: string?, body: string? }?
				return ui.column {
					id = ids.empty,
					w_full = true,
					h = M.EMPTY_H,
					shrink = 0,
					px = "$space.2",
					justify = "center",
					gap = "$wavex.space.hair",
					live = "polite",
					ui.show(function(): boolean
						local m = said()
						return m ~= nil and m.title ~= nil and m.title ~= ""
					end, function(): Node
						return FadeText {
							function(): string
								local m = said()
								return if m then m.title or "" else ""
							end,
							w_full = true,
							text_size = "$font.size.sm",
							weight = "$font.weight.medium",
							color = "$text.secondary",
						}
					end),
					FadeText {
						function(): string
							local m = said()
							return if m then m.body or "" else ""
						end,
						w_full = true,
						text_size = "$font.size.sm",
						color = "$text.tertiary",
					},
				}
			end)
			else ui.show(
			none,
			ui.column {
				id = ids.empty,
				w_full = true,
				h = M.EMPTY_H,
				shrink = 0,
				px = "$space.2",
				justify = "center",
				gap = "$space.1",
				FadeText { props.words.empty, w_full = true, text_size = "$font.size.sm", color = "$text.tertiary" },
				if props.on_new
					then ui.row {
						role = "button",
						focusable = true,
						label = props.words.create,
						cursor = "pointer",
						color = "$text.secondary",
						hover = { color = "$text.primary" },
						gap = "$space.1",
						items = "center",
						on_click = props.on_new,
						Icon { name = "plus", size = 12 },
						ui.text { props.words.create, text_size = "$font.size.sm", weight = "$font.weight.medium" },
					}
					else nil,
			}
		),
		ui.show(function(): boolean
			return not shut(ALL) and count_of(groups:get()) > 0
		end, function(): Node
			return ui.each(groups :: any, function(_: Group, _i: number, g: State<Group>): Node
				local key = g:peek().key
				local agents = ui.computed(function(): { Agent }
					return g:get().agents
				end)
				local function titled(): boolean
					local t = g:get().title
					return t ~= nil and t ~= ""
				end
				local function title(): string
					return g:get().title or ""
				end
				return ui.column {
					w_full = true,
					shrink = 0,
					ui.show(titled, function(): Node
						return if folded
							then M.Heading {
								id = `sidebar-agents-group-{(string.gsub(key, "[^%w_-]", "-"))}`,
								title = title,
								open = function(): boolean
									return not shut(key)
								end,
								on_toggle = function()
									fold(key)
								end,
								count = function(): number
									return #agents:get()
								end,
							}
							else SessionRow.Section { title = title :: any }
					end),
					ui.show(function(): boolean
						return not (titled() and shut(key))
					end, function(): Node
						return ui.each(agents :: any, row, {
							key = function(a: Agent): string
								return a.id
							end,
							w_full = true,
							gap = "$wavex.list.gap",
						})
					end),
				}
			end, {
				key = function(g: Group): string
					return g.key
				end,
				id = ids.list,
				w_full = true,
				gap = "$space.1",
			})
		end),
	}
end

-- The agents in the folded sidebar's rail: their faces, one above the other, each opening its agent.
function M.Rail(props: { groups: () -> { Group }, selected: () -> string?, on_open: (id: string) -> (), size: number?, ring: string?, says: ((a: Agent) -> string)? }): Node
	local size = props.size or 28
	local flat = ui.computed(function(): { Agent }
		local out: { Agent } = {}
		for _, g in props.groups() do
			for _, a in g.agents do
				table.insert(out, a)
			end
		end
		return out
	end)
	return ui.each(flat :: any, function(_: Agent, _i: number, now: State<Agent>): Node
		local id = now:peek().id
		return Surface {
			class = "agent-rail-face",
			depth = "flat",
			interactive = true,
			selected = function(): boolean
				return props.selected() == id
			end,
			role = "button",
			focusable = true,
			label = function(): string
				local a = now:get()
				local says = if props.says then props.says(a) else ""
				return if says ~= "" then `{a.name}, {says}` else a.name
			end,
			tooltip = now:peek().name,
			on_click = function()
				props.on_open(id)
			end,
			w = size + 8,
			h = size + 8,
			border = 0,
			rounded = "$radius.md",
			items = "center",
			justify = "center",
			AgentCard.Face {
				size = size,
				ring = props.ring,
				name = function(): string
					return now:get().name
				end,
				seed = function(): string?
					return id
				end,
				hue = function(): string?
					return now:get().hue
				end,
				emoji = function(): string?
					return now:get().emoji
				end,
				image = function(): string?
					return now:get().image
				end,
				status = function(): Status.Kind
					return now:get().status
				end,
			},
		}
	end, {
		key = function(a: Agent): string
			return a.id
		end,
		items = "center",
		gap = "$wavex.island.gap",
	})
end

return M
